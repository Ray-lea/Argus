//! Says which input was running when the process faults (an access violation
//! or an exhausted stack), which no panic hook sees.

use super::{Running, shown};
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

static CURRENT: OnceLock<(Arc<Running>, Option<PathBuf>)> = OnceLock::new();

unsafe extern "system" {
    fn SetUnhandledExceptionFilter(
        filter: Option<unsafe extern "system" fn(*const *const u32) -> i32>,
    ) -> *mut std::ffi::c_void;
}

unsafe extern "system" fn report(pointers: *const *const u32) -> i32 {
    // EXCEPTION_POINTERS starts with the record, and that with the code.
    let code = unsafe { **pointers };
    if let Some((running, out)) = CURRENT.get()
        && let Ok(input) = running.input.try_lock()
    {
        if let Some(out) = out {
            let _ = std::fs::write(out.join("crash.bin"), &*input);
        }
        eprintln!(
            "fuzz: exception {code:#x} on an input of {} bytes: {}\n{}",
            input.len(),
            shown(&input),
            super::trace(),
        );
    }
    0
}

/// For a process that runs one target.
pub(crate) fn watch(running: &Arc<Running>, out: Option<PathBuf>) {
    if CURRENT.set((running.clone(), out)).is_ok() {
        unsafe { SetUnhandledExceptionFilter(Some(report)) };
    }
}
