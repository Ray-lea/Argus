//! Keep the driver in control of frame generation. Before allowing it into
//! the host, exercise the same executable, adapter and HWND renderer in a
//! process with no settings, sampler, instance lock or visible windows.
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use gpui_kit::gpui::{self, WindowsGraphicsRequest};
use windows::Win32::System::{
    Diagnostics::Debug::{SEM_FAILCRITICALERRORS, SEM_NOGPFAULTERRORBOX, SetErrorMode},
    Threading::CREATE_NO_WINDOW,
};

const MODE: &str = "--probe-hwnd-presentation";
// A driver terminating the process with a normal exit code is not success.
const SUCCESS: i32 = 37;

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

fn probe(luid: u64) -> std::io::Result<bool> {
    let mut child = Command::new(std::env::current_exe()?)
        .args([MODE, &luid.to_string()])
        .creation_flags(CREATE_NO_WINDOW.0)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let ok = status.code() == Some(SUCCESS);
                if !ok {
                    log::warn!(target: "argus::graphics", "HWND presentation probe exited; code=0x{:08X}", status.code().unwrap_or(-1) as u32);
                }
                return Ok(ok);
            }
            Ok(None) if start.elapsed() < Duration::from_secs(3) => {
                std::thread::sleep(Duration::from_millis(15));
            }
            _ => {
                let _ = child.kill();
                log::warn!(target: "argus::graphics", "HWND presentation probe timed out or could not be polled");
                return Ok(false);
            }
        }
    }
}

pub(crate) fn allowed(vendor: u32, device: u32, luid: u64) -> bool {
    if !argus_core::hardware::smooth_motion_enabled(vendor) {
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
        let ok = probe(luid).unwrap_or(false) && gpui::request_windows_opaque_window();
        log::info!(target: "argus::graphics", "Smooth Motion HWND presentation probe; accepted={ok}");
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
    fn recovery_only_reuses_the_adapter_that_passed_the_probe() {
        for passed in [false, true] {
            let cache = OnceLock::new();
            assert_eq!(verified_adapter(&cache, 1, || passed), passed);
            assert_eq!(verified_adapter(&cache, 1, || unreachable!()), passed);
            assert!(!verified_adapter(&cache, 2, || unreachable!()));
        }
    }
}
