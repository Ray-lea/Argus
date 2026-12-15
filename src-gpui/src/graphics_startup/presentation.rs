//! Keep the driver in control of frame generation. Before allowing it into
//! the host, exercise the same executable, adapter and HWND renderer in a
//! process with no settings, sampler, instance lock or visible windows.
mod job;

use std::sync::{Mutex, OnceLock, mpsc};
use std::time::{Duration, Instant};

use gpui_kit::gpui::{self, WindowsGraphicsRequest};
use windows::Win32::Foundation::WAIT_OBJECT_0;
use windows::Win32::System::{
    Diagnostics::Debug::{SEM_FAILCRITICALERRORS, SEM_NOGPFAULTERRORBOX, SetErrorMode},
    Threading::{GetExitCodeProcess, WaitForSingleObject},
};

const MODE: &str = "--probe-hwnd-presentation";
// A driver terminating the process with a normal exit code is not success.
const SUCCESS: i32 = 37;
const BUDGET: Duration = Duration::from_secs(3);
const NVIDIA: u32 = 0x10de;

pub(crate) fn run_mode() -> Option<i32> {
    let mut args = std::env::args_os().skip(1);
    if args.next()? != MODE {
        return None;
    }
    let Some(luid) = args.next().and_then(|arg| arg.to_str()?.parse().ok()) else {
        return Some(1);
    };
    unsafe { SetErrorMode(SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX) };
    Some(if gpui_windows::probe_hwnd_presentation(luid).is_ok() {
        SUCCESS
    } else {
        1
    })
}

fn probe(luid: u64, started: Instant) -> std::io::Result<bool> {
    if started.elapsed() >= BUDGET {
        return Ok(false);
    }
    let (job, child) = job::spawn(&format!("{MODE} {luid}"))?;
    let remaining = BUDGET.saturating_sub(started.elapsed());
    if unsafe { WaitForSingleObject(*child, remaining.as_millis() as u32) } != WAIT_OBJECT_0 {
        drop(job);
        log::warn!(target: "argus::graphics", "HWND presentation probe timed out or could not be polled");
        return Ok(false);
    }
    let mut code = 0;
    unsafe { GetExitCodeProcess(*child, &mut code) }?;
    let ok = code == SUCCESS as u32;
    if !ok {
        log::warn!(target: "argus::graphics", "HWND presentation probe exited; code=0x{code:08X}");
    }
    Ok(ok)
}

struct Trial {
    luid: u64,
    started: Instant,
    result: Mutex<mpsc::Receiver<(bool, Duration)>>,
}

impl Trial {
    fn prepare(luid: u64) -> (Self, impl FnOnce() + Send + 'static) {
        let (send, result) = mpsc::sync_channel(1);
        let started = Instant::now();
        let run = move || {
            let passed = probe(luid, started).unwrap_or(false);
            let _ = send.send((passed, started.elapsed()));
        };
        (
            Self {
                luid,
                started,
                result: Mutex::new(result),
            },
            run,
        )
    }

    fn wait(&self) -> (bool, Duration) {
        let remaining = BUDGET.saturating_sub(self.started.elapsed());
        self.result
            .lock()
            .unwrap()
            .recv_timeout(remaining)
            .unwrap_or_else(|_| (false, self.started.elapsed()))
    }
}

// The filter wins a race with an unfinished lookup by reserving None. The
// worker never calls the filter or commits the process to opaque windows.
static EARLY: OnceLock<Option<Trial>> = OnceLock::new();
static PROFILE: OnceLock<bool> = OnceLock::new();

fn profile() -> bool {
    argus_core::hardware::smooth_motion_enabled(NVIDIA)
}

fn worker<T: Send + 'static>(
    run: impl FnOnce() -> T + Send + 'static,
) -> std::io::Result<std::thread::JoinHandle<T>> {
    std::thread::Builder::new()
        .name("argus-presentation".into())
        .spawn(run)
}

fn enabled(vendor: u32) -> bool {
    if vendor != NVIDIA {
        return false;
    }
    // Selection may race enumeration, or reach NVIDIA only after another
    // adapter failed. Keep the first driver read off the selecting thread
    // even then. If thread creation fails, retain the original profile check.
    *PROFILE.get_or_init(|| match worker(profile) {
        Ok(thread) => thread.join().unwrap_or(false),
        Err(_) => profile(),
    })
}

pub(crate) fn register(dir: &std::path::Path) {
    gpui::register_windows_graphics_filter(allowed);
    let request = gpui::windows_graphics_request();
    if matches!(request, WindowsGraphicsRequest::Software)
        || matches!(request, WindowsGraphicsRequest::Adapter(target) if target.vendor_id != NVIDIA)
    {
        return;
    }
    // Snapshot the previous run's marker before begin() can create ours.
    if super::marker_path(dir).exists() {
        return;
    }
    let _ = worker(move || {
        if super::recovering() {
            return;
        }
        let Some((vendor, luid)) = gpui_windows::presentation_candidate(request) else {
            return;
        };
        if vendor == NVIDIA && *PROFILE.get_or_init(profile) {
            let (trial, run) = Trial::prepare(luid);
            if EARLY.set(Some(trial)).is_ok() {
                run();
            }
        }
    });
}

fn result_for(luid: u64) -> (bool, Duration) {
    if let Some(trial) = EARLY.get_or_init(|| None)
        && trial.luid == luid
    {
        return trial.wait();
    }
    // Selection overtook enumeration, the preferred device went away, or
    // the first adapter failed. Only test the adapter actually requested.
    let (trial, run) = Trial::prepare(luid);
    if worker(run).is_err() {
        // Resource exhaustion must not change adapter eligibility.
        return (
            probe(luid, trial.started).unwrap_or(false),
            trial.started.elapsed(),
        );
    }
    trial.wait()
}

pub(crate) fn allowed(vendor: u32, device: u32, luid: u64) -> bool {
    if !enabled(vendor) {
        return true;
    }
    if super::recovering() {
        return false;
    }
    match gpui::windows_graphics_request() {
        WindowsGraphicsRequest::Software => return false,
        WindowsGraphicsRequest::Adapter(target)
            if (target.vendor_id, target.device_id) != (vendor, device) =>
        {
            return false;
        }
        _ => {}
    }
    static VERIFIED: OnceLock<Option<u64>> = OnceLock::new();
    verified_adapter(&VERIFIED, luid, || {
        let (passed, elapsed) = result_for(luid);
        let ok = passed && gpui::request_windows_opaque_window();
        crate::startup_timeline::presentation(ok);
        log::info!(target: "argus::graphics", "Smooth Motion HWND presentation probe; accepted={ok}; elapsed_ms={}", elapsed.as_millis());
        ok
    })
}

fn verified_adapter(
    cache: &OnceLock<Option<u64>>,
    luid: u64,
    check: impl FnOnce() -> bool,
) -> bool {
    *cache.get_or_init(|| check().then_some(luid)) == Some(luid)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_worker_the_ui_waits_for_runs_at_normal_priority() {
        use windows::Win32::System::Threading::{
            GetCurrentThread, GetThreadPriority, THREAD_PRIORITY_NORMAL,
        };
        let priority = worker(|| unsafe { GetThreadPriority(GetCurrentThread()) })
            .unwrap()
            .join()
            .unwrap();
        assert_eq!(priority, THREAD_PRIORITY_NORMAL.0);
    }

    #[test]
    fn completed_work_is_reused_and_a_late_wait_has_no_new_budget() {
        let (send, result) = mpsc::sync_channel(1);
        let trial = Trial {
            luid: 1,
            started: Instant::now() - BUDGET,
            result: Mutex::new(result),
        };
        send.send((true, Duration::from_millis(20))).unwrap();
        assert_eq!(trial.wait(), (true, Duration::from_millis(20)));
        let started = Instant::now();
        assert!(!trial.wait().0);
        assert!(started.elapsed() < Duration::from_secs(1));
    }

    #[test]
    fn recovery_only_reuses_the_adapter_that_passed_the_probe() {
        for passed in [false, true] {
            let cache = OnceLock::new();
            assert_eq!(verified_adapter(&cache, 1, || passed), passed);
            assert_eq!(verified_adapter(&cache, 1, || unreachable!()), passed);
            assert!(!verified_adapter(&cache, 2, || unreachable!()));
        }
    }
}
