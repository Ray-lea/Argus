//! Argus: makes the devices of a requested change of renderer on a thread of
//! its own, while the windows keep drawing with the ones they have.
//!
//! Making a device takes a graphics card about 0.2 s. The frame clock did it
//! itself, and until it was done no window drew a frame (#662). A lost device
//! is still replaced on the clock's thread: nothing can be drawn meanwhile.
use crate::frame_clock::FrameWake;
use anyhow::{Context as _, Result};
use gpui::WindowsGraphicsRequest;
use parking_lot::Mutex;
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

struct Pending<T> {
    request: WindowsGraphicsRequest,
    /// Filled once, by the thread that makes the devices.
    made: Arc<Mutex<Option<Result<Prepared<T>>>>>,
}

pub(crate) struct Prepared<T> {
    pub devices: T,
    pub started: Instant,
    pub took: Duration,
}

pub(crate) struct DeviceChange<T>(Option<Pending<T>>);

impl<T> Default for DeviceChange<T> {
    fn default() -> Self {
        Self(None)
    }
}

impl<T: Send + 'static> DeviceChange<T> {
    /// Has the devices for `request` made, and wakes the clock when they are.
    /// Whether that is still going on. One set is made at a time: a request
    /// that changes meanwhile waits for the outdated one, which is dropped.
    pub(crate) fn prepare(
        &mut self,
        request: WindowsGraphicsRequest,
        wake: &Arc<FrameWake>,
        make: impl FnOnce() -> Result<T> + Send + 'static,
    ) -> bool {
        if let Some(pending) = &self.0 {
            if !self.finished() {
                return true;
            }
            if pending.request == request {
                return false;
            }
        }
        let made = Arc::new(Mutex::new(None));
        let (slot, wake) = (made.clone(), wake.clone());
        let started = Instant::now();
        let spawned = std::thread::Builder::new()
            .name("DeviceChange".to_owned())
            .spawn(move || {
                let result = make().map(|devices| Prepared {
                    devices,
                    started,
                    took: started.elapsed(),
                });
                *slot.lock() = Some(result);
                wake.wake();
            });
        if let Err(error) = spawned {
            *made.lock() = Some(Err(error).context("Starting the device thread"));
        }
        self.0 = Some(Pending { request, made });
        !self.finished()
    }

    pub(crate) fn finished(&self) -> bool {
        self.0
            .as_ref()
            .is_some_and(|pending| pending.made.lock().is_some())
    }

    /// The devices, if they were made. Forgets the change in any case; the
    /// caller makes devices itself when there are none, and reports why.
    pub(crate) fn take(&mut self) -> Option<Prepared<T>> {
        let made = self.0.take()?.made.lock().take()?;
        made.inspect_err(|error| log::warn!("Preparing replacement devices: {error:#}"))
            .ok()
    }
}

#[cfg(test)]
mod tests {
    use super::{DeviceChange, FrameWake};
    use gpui::WindowsGraphicsRequest::{Auto, Software};
    use std::sync::{Arc, atomic::AtomicBool, mpsc::channel};
    use std::time::Duration;

    fn wait(change: &DeviceChange<u32>, wake: &FrameWake) {
        let stop = AtomicBool::new(false);
        loop {
            let epoch = wake.epoch();
            if change.finished() {
                return;
            }
            assert!(wake.wait_since(epoch, &stop, Duration::from_secs(10)));
        }
    }

    #[test]
    fn the_clock_runs_on_until_the_devices_are_made_and_is_woken_then() {
        let wake = Arc::new(FrameWake::default());
        let mut change = DeviceChange::default();
        let (go, gate) = channel::<()>();
        assert!(change.prepare(Auto, &wake, move || {
            gate.recv()?;
            Ok(7)
        }));
        assert!(change.prepare(Auto, &wake, || unreachable!("made twice")));
        go.send(()).unwrap();
        wait(&change, &wake);
        assert!(!change.prepare(Auto, &wake, || unreachable!("made twice")));
        assert_eq!(change.take().unwrap().devices, 7);
        assert!(change.take().is_none());
    }

    #[test]
    fn a_later_request_replaces_the_devices_of_an_earlier_one() {
        let wake = Arc::new(FrameWake::default());
        let mut change = DeviceChange::default();
        let (go, gate) = channel::<()>();
        change.prepare(Auto, &wake, move || {
            gate.recv()?;
            Ok(1)
        });
        assert!(change.prepare(Software, &wake, || unreachable!("two at a time")));
        go.send(()).unwrap();
        wait(&change, &wake);
        change.prepare(Software, &wake, || Ok(2));
        wait(&change, &wake);
        assert_eq!(change.take().unwrap().devices, 2);
    }

    #[test]
    fn a_failure_leaves_making_the_devices_to_the_clock() {
        let wake = Arc::new(FrameWake::default());
        let mut change = DeviceChange::<u32>::default();
        change.prepare(Auto, &wake, || anyhow::bail!("no device"));
        wait(&change, &wake);
        assert!(!change.prepare(Auto, &wake, || unreachable!("made again")));
        assert!(change.take().is_none());
        // Dropping an unfinished change does not wait for it.
        let (_go, gate) = channel::<()>();
        change.prepare(Auto, &wake, move || {
            gate.recv()?;
            Ok(3)
        });
        assert!(change.take().is_none());
        assert!(!change.finished());
    }
}
