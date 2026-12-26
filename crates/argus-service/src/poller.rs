//! Shared non-blocking worker and double-buffered cache for host-side
//! snapshot pollers (`NetworkClient`, `DiskClient`, `SensorClient`).

use std::sync::{Arc, Mutex, mpsc};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

mod cadence;

#[derive(Clone)]
pub(crate) struct CachedSnapshot<T> {
    pub value: T,
    pub received: Instant,
}

enum Signal {
    Trigger(mpsc::SyncSender<()>),
    Cadence(mpsc::Sender<Option<Duration>>),
}

pub(crate) struct HostSnapshotPoller<T> {
    signal: Option<Signal>,
    cache: Arc<Mutex<Option<CachedSnapshot<T>>>>,
    last: Option<CachedSnapshot<T>>,
    cleared: Option<Instant>,
    thread: Option<JoinHandle<()>>,
}

impl<T: Send + 'static> HostSnapshotPoller<T> {
    pub(crate) fn spawn_triggered(
        name: &'static str,
        mut read: impl FnMut() -> T + Send + 'static,
    ) -> Self {
        Self::spawn_filtered(name, move || Some(read()))
    }

    /// A cancelled or coalesced trigger must not replace or redate the cache.
    pub(crate) fn spawn_filtered(
        name: &'static str,
        mut read: impl FnMut() -> Option<T> + Send + 'static,
    ) -> Self {
        let (tx, rx) = mpsc::sync_channel(1);
        let cache: Arc<Mutex<Option<CachedSnapshot<T>>>> = Arc::default();
        let shared = cache.clone();
        let thread = std::thread::Builder::new()
            .name(name.into())
            .spawn(move || {
                while rx.recv().is_ok() {
                    let Some(value) = argus_core::standby::read(&mut read).flatten() else {
                        continue;
                    };
                    *shared.lock().unwrap_or_else(|p| p.into_inner()) = Some(CachedSnapshot {
                        value,
                        received: Instant::now(),
                    });
                }
            })
            .inspect_err(|error| {
                argus_core::diagnostics::warn(
                    "snapshot poller worker creation",
                    argus_core::diagnostics::io(error),
                );
            })
            .ok();
        Self {
            signal: thread.is_some().then_some(Signal::Trigger(tx)),
            cache,
            last: None,
            cleared: None,
            thread,
        }
    }

    pub(crate) fn spawn_cadence(
        name: &'static str,
        mut read: impl FnMut() -> T + Send + 'static,
    ) -> Self {
        let (tx, rx) = mpsc::channel();
        let cache: Arc<Mutex<Option<CachedSnapshot<T>>>> = Arc::default();
        let shared = cache.clone();
        let thread = std::thread::Builder::new()
            .name(name.into())
            .spawn(move || {
                cadence::run(rx, || {
                    // The host sampler can still be blocked in a driver when
                    // the window receives the suspend notification.
                    let Some(value) = argus_core::standby::read(&mut read) else {
                        return;
                    };
                    if let Ok(mut guard) = shared.lock() {
                        *guard = Some(CachedSnapshot {
                            value,
                            received: Instant::now(),
                        });
                    }
                });
            })
            .inspect_err(|error| {
                argus_core::diagnostics::warn(
                    "snapshot poller worker creation",
                    argus_core::diagnostics::io(error),
                );
            })
            .ok();
        Self {
            signal: thread.is_some().then_some(Signal::Cadence(tx)),
            cache,
            last: None,
            cleared: None,
            thread,
        }
    }
}

impl<T> HostSnapshotPoller<T> {
    pub(crate) fn trigger(&self) {
        if let Some(Signal::Trigger(tx)) = &self.signal {
            let _ = tx.try_send(());
        }
    }

    pub(crate) fn set_cadence(&self, cadence: Option<Duration>) -> bool {
        match &self.signal {
            Some(Signal::Cadence(tx)) => tx.send(cadence).is_ok(),
            _ => false,
        }
    }

    pub(crate) fn poll_latest(&mut self) -> Option<&CachedSnapshot<T>>
    where
        T: Clone,
    {
        if let Ok(guard) = self.cache.try_lock()
            && let Some(snapshot) = guard.as_ref()
            && self.cleared.is_none_or(|at| snapshot.received >= at)
        {
            self.last = Some(snapshot.clone());
        }
        self.last.as_ref()
    }

    pub(crate) fn clear_last(&mut self) {
        self.last = None;
        self.cleared = Some(Instant::now());
    }

    #[cfg(test)]
    pub(crate) fn cache(&self) -> &Arc<Mutex<Option<CachedSnapshot<T>>>> {
        &self.cache
    }

    #[cfg(test)]
    pub(crate) fn last_mut(&mut self) -> &mut Option<CachedSnapshot<T>> {
        &mut self.last
    }
}

impl<T> Drop for HostSnapshotPoller<T> {
    fn drop(&mut self) {
        self.signal = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::snapshot::tests::PATIENCE;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    #[test]
    fn triggered_poller_never_blocks_and_joins_on_drop() {
        let (entered, started) = mpsc::channel();
        let (release, gate) = mpsc::channel();
        let finished = Arc::new(AtomicBool::new(false));
        struct DropFlag(Arc<AtomicBool>);
        impl Drop for DropFlag {
            fn drop(&mut self) {
                self.0.store(true, Ordering::SeqCst);
            }
        }
        let guard = DropFlag(finished.clone());
        let mut gate = Some(gate);
        let mut poller = HostSnapshotPoller::spawn_triggered("test-triggered", move || {
            let _keep = &guard;
            if let Some(g) = gate.take() {
                let _ = entered.send(());
                let _ = g.recv_timeout(PATIENCE);
            }
            42u32
        });
        poller.trigger();
        started.recv_timeout(PATIENCE).unwrap();
        assert!(poller.poll_latest().is_none());
        release.send(()).unwrap();
        let deadline = Instant::now() + PATIENCE;
        while Instant::now() < deadline {
            if let Some(frame) = poller.poll_latest() {
                assert_eq!(frame.value, 42);
                break;
            }
            std::thread::yield_now();
        }
        assert_eq!(poller.poll_latest().unwrap().value, 42);
        drop(poller);
        assert!(finished.load(Ordering::SeqCst));
    }

    #[test]
    fn cadence_poller_runs_periodically_and_joins_on_drop() {
        let count = Arc::new(AtomicUsize::new(0));
        let finished = Arc::new(AtomicBool::new(false));
        struct DropFlag(Arc<AtomicBool>);
        impl Drop for DropFlag {
            fn drop(&mut self) {
                self.0.store(true, Ordering::SeqCst);
            }
        }
        let guard = DropFlag(finished.clone());
        let counter = count.clone();
        let poller = HostSnapshotPoller::spawn_cadence("test-cadence", move || {
            let _keep = &guard;
            counter.fetch_add(1, Ordering::SeqCst) + 1
        });
        assert!(poller.set_cadence(Some(Duration::from_millis(10))));
        let deadline = Instant::now() + PATIENCE;
        while count.load(Ordering::SeqCst) < 2 {
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(poller.set_cadence(None));
        drop(poller);
        assert!(finished.load(Ordering::SeqCst));
    }
}
