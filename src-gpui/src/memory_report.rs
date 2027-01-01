//! A single background reader for process memory and owner-published gauges.
pub(crate) mod allocator;
mod format;
mod native;
mod policy;
mod state;

use argus_core::diagnostics::memory::{self, Estimate};
use gpui_windows::memory_stats::{self, DeviceEvent};
use policy::{Batch, MINUTE, Periodic, Policy, Reading};
pub(crate) use state::{follow, message, monitors, page, recording_changed, window};
use std::{
    sync::{
        Arc, Condvar, Mutex, OnceLock,
        mpsc::{self, Receiver},
    },
    time::{Duration, Instant},
};

const MIB: usize = 1 << 20;

type UiSizes = [(&'static str, Option<Estimate>); 10];
static UI: Mutex<Option<(Instant, UiSizes)>> = Mutex::new(None);

pub(crate) fn publish_ui(sizes: UiSizes) {
    if let Ok(mut values) = UI.try_lock() {
        *values = Some((Instant::now(), sizes));
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Event {
    Show,
    Hide,
    Minimize,
    Restore,
    Lock,
    Unlock,
    ConsoleConnect,
    ConsoleDisconnect,
    RemoteConnect,
    RemoteDisconnect,
    ScreenOff,
    ScreenOn,
    Dim,
    Sleep,
    Resume,
    Displays,
    DeviceLost,
    DeviceRebuilt,
    DeviceSwitched,
}

impl Event {
    fn label(self) -> &'static str {
        match self {
            Self::Show => "show",
            Self::Hide => "hide",
            Self::Minimize => "minimize",
            Self::Restore => "restore",
            Self::Lock => "lock",
            Self::Unlock => "unlock",
            Self::ConsoleConnect => "console_connect",
            Self::ConsoleDisconnect => "console_disconnect",
            Self::RemoteConnect => "remote_connect",
            Self::RemoteDisconnect => "remote_disconnect",
            Self::ScreenOff => "screen_off",
            Self::ScreenOn => "screen_on",
            Self::Dim => "dim",
            Self::Sleep => "sleep",
            Self::Resume => "resume",
            Self::Displays => "displays",
            Self::DeviceLost => "device_lost",
            Self::DeviceRebuilt => "device_rebuilt",
            Self::DeviceSwitched => "device_switched",
        }
    }
}

#[derive(Default)]
struct Pending {
    batch: Option<Batch>,
    exiting: bool,
}

// One slot per distinct reason in the batch. The worker never holds the
// pending lock while reading counters, formatting or writing the log.
struct Worker {
    started: Instant,
    pending: Mutex<Pending>,
    wake: Condvar,
    done: Mutex<Receiver<()>>,
}

impl Worker {
    fn wait(&self, next: Duration) -> Pending {
        let mut pending = self.pending.lock().unwrap();
        loop {
            let now = self.started.elapsed();
            let deadline = pending.batch.as_ref().map_or(next, |b| b.due.min(next));
            if pending.exiting || now >= deadline {
                let exiting = pending.exiting;
                let batch = pending.batch.take_if(|b| exiting || now >= b.due);
                return Pending { batch, exiting };
            }
            (pending, _) = self.wake.wait_timeout(pending, deadline - now).unwrap();
        }
    }
}

static WORKER: OnceLock<Arc<Worker>> = OnceLock::new();

fn notify(event: Event) {
    // Runs inside window procedures: never panic here, even after a worker panic.
    if let Some(worker) = WORKER.get()
        && let Ok(mut pending) = worker.pending.lock()
    {
        if pending.exiting {
            return;
        }
        if let Some(batch) = &mut pending.batch {
            batch.push(event);
        } else {
            pending.batch = Some(Batch::new(worker.started.elapsed(), event));
            worker.wake.notify_one();
        }
    }
}

pub(crate) fn start(started: Instant, host: impl Fn() -> HostStats + Send + 'static) {
    let (tx, done) = mpsc::channel();
    let worker = Arc::new(Worker {
        started,
        pending: Mutex::default(),
        wake: Condvar::new(),
        done: Mutex::new(done),
    });
    let reader = worker.clone();
    let result = std::thread::Builder::new()
        .name("argus-memory".into())
        .spawn(move || {
            run(&reader, host);
            let _ = tx.send(());
        });
    if let Err(error) = result {
        argus_core::diagnostics::warn("memory worker", argus_core::diagnostics::io(&error));
        return;
    }
    let _ = WORKER.set(worker);
    memory_stats::on_device_event(|event| {
        notify(match event {
            DeviceEvent::Lost => Event::DeviceLost,
            DeviceEvent::Rebuilt => Event::DeviceRebuilt,
            DeviceEvent::Switched => Event::DeviceSwitched,
        })
    });
}

pub(crate) fn finish() {
    if let Some(worker) = WORKER.get()
        && let Ok(mut pending) = worker.pending.lock()
    {
        if std::mem::replace(&mut pending.exiting, true) {
            return;
        }
        drop(pending);
        worker.wake.notify_one();
        // A stuck display driver must not keep Windows from ending the session.
        if let Ok(done) = worker.done.lock() {
            let _ = done.recv_timeout(Duration::from_secs(1));
        }
    }
}

#[derive(Default)]
pub(crate) struct HostStats {
    pub metadata: Option<[Estimate; 2]>,
    pub services: Option<Estimate>,
    pub taskbar: Option<u8>,
}

fn run(worker: &Worker, host: impl Fn() -> HostStats) {
    let mut policy = Policy::default();
    let mut previous = format::Totals::default();
    let mut video = native::Video::default();
    let mut next = MINUTE;
    loop {
        let Pending { batch, exiting } = worker.wait(next);
        let now = worker.started.elapsed();
        let process = native::process();
        let rust = allocator::live();
        let short = |reason: &str, suppressed| {
            let line = format::event(
                reason,
                now.as_secs(),
                suppressed,
                process.as_ref(),
                rust.as_ref(),
                state::current(),
                memory_stats::frame_counts(),
            );
            log::info!(target: "argus_diagnostics", "{line}");
        };
        if let Some(batch) = batch
            && let Some(suppressed) = policy.short(now)
        {
            short(&batch.reason(), suppressed);
        }
        let reason = if exiting {
            "exit"
        } else if now >= next {
            next = now + MINUTE;
            let reading = Reading {
                commit: process.as_ref().map(|p| p.commit),
                rust: rust.as_ref().map(|r| r.bytes),
            };
            match policy.periodic(now, reading) {
                Some(Periodic::Full(reason)) => reason,
                Some(Periodic::Heartbeat) => {
                    if let Some(suppressed) = policy.short(now) {
                        short("hourly", suppressed);
                    }
                    continue;
                }
                None => continue,
            }
        } else {
            continue;
        };
        let record = format::Record::collect(process, rust, state::current(), &mut video, host());
        for line in record.lines(reason, now.as_secs(), &previous, policy.take_suppressed()) {
            log::info!(target: "argus_diagnostics", "{line}");
        }
        previous = record.totals;
        if exiting {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Event, MIB};

    #[test]
    #[ignore = "uses the process logger and worker; run this test alone"]
    fn worker_writes_baseline_transition_and_exit_to_a_temporary_log() {
        use super::{Estimate, HostStats, finish, message, notify, publish_ui, start, window};
        use argus_app::sampler::WindowState;
        use std::{
            sync::atomic::{AtomicUsize, Ordering::Relaxed},
            time::{Duration, Instant},
        };
        use windows::Win32::{
            Foundation::{HWND, LPARAM, WPARAM},
            UI::WindowsAndMessaging::{
                WM_WTSSESSION_CHANGE, WTS_CONSOLE_CONNECT, WTS_CONSOLE_DISCONNECT,
                WTS_REMOTE_CONNECT, WTS_REMOTE_DISCONNECT, WTS_SESSION_LOCK, WTS_SESSION_UNLOCK,
            },
        };

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("argus.log");
        crate::logging::init(dir.path().to_owned(), false).unwrap();
        let data = [
            ("connections", 300, 1),
            ("rows", 400, 2),
            ("icons", 120, 3),
            ("cells", 860, 4),
            ("shapes", 340, 5),
            ("timeline", 8000, 6),
            ("history", 300, 7),
            ("tables", 200, 8),
            ("sparks", 60, 9),
            ("rasters", 25, 10),
        ];
        publish_ui(data.map(|(key, n, mb)| (key, Some(Estimate::new(n, mb * MIB)))));
        static FULL_READS: AtomicUsize = AtomicUsize::new(0);
        start(Instant::now() - Duration::from_secs(56), || {
            FULL_READS.fetch_add(1, Relaxed);
            HostStats::default()
        });
        let wait_for = |needle: &str| {
            let deadline = Instant::now() + Duration::from_secs(8);
            loop {
                let data = std::fs::read_to_string(&path).unwrap();
                if data.contains(needle) {
                    return data;
                }
                assert!(Instant::now() < deadline);
                std::thread::sleep(Duration::from_millis(10));
            }
        };
        let session = |code: u32| {
            message(
                HWND::default(),
                WM_WTSSESSION_CHANGE,
                WPARAM(code as usize),
                LPARAM(0),
            )
        };
        window(WindowState::Shown);
        for _ in 0..100 {
            notify(Event::Displays);
        }
        session(WTS_REMOTE_CONNECT);
        let initial = wait_for("memory: event ");
        assert!(initial.contains("reason=show+displays+remote_connect "));
        assert!(initial.contains("session=remote"));
        assert!(!initial.contains("memory: process "));
        wait_for("memory: app reason=baseline ");
        session(WTS_REMOTE_DISCONNECT);
        session(WTS_CONSOLE_CONNECT);
        session(WTS_SESSION_LOCK);
        wait_for("reason=remote_disconnect+console_connect+lock ");
        session(WTS_SESSION_UNLOCK);
        wait_for("reason=unlock ");
        session(WTS_SESSION_LOCK);
        wait_for("reason=lock ");
        session(WTS_CONSOLE_DISCONNECT);
        notify(Event::Displays);
        finish();
        finish();
        let data = wait_for("memory: app reason=exit ");
        assert_eq!(FULL_READS.load(Relaxed), 2);
        assert_eq!(data.matches("memory: ").count(), 11);
        assert_eq!(data.matches("memory: event ").count(), 5);
        assert_eq!(data.matches("locked=1 session=console").count(), 2);
        assert_eq!(data.matches("locked=0 session=console").count(), 1);
        assert!(data.contains("reason=console_disconnect+displays "));
        assert_eq!(data.matches("session=disconnected").count(), 2);
        for reason in ["baseline", "exit"] {
            assert_eq!(data.matches(&format!("reason={reason} ")).count(), 3);
        }
        assert_eq!(data.matches("rasters=25/10.0").count(), 2);
        println!("{data}");
    }
}
