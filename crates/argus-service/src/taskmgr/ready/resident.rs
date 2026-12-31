//! Forward a show request to the current session's Argus before creating an
//! interface process. Probes must still exercise the installed executable.
use super::{Activation, Handle, Result, launch};
use crate::instance;
use windows::Win32::{
    Foundation::{ERROR_ACCESS_DENIED, WAIT_ABANDONED, WAIT_OBJECT_0, WAIT_TIMEOUT},
    System::Threading::{
        OpenMutexW, ReleaseMutex, SYNCHRONIZATION_SYNCHRONIZE, WaitForSingleObject,
    },
    UI::WindowsAndMessaging::GetWindowThreadProcessId,
};
use windows::core::PCWSTR;

#[cfg(test)]
mod tests;

fn held(id: &str) -> bool {
    let name = instance::mutex_name(id);
    let Ok(mutex) =
        (unsafe { OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, PCWSTR(name.as_ptr())) })
    else {
        return false;
    };
    let mutex = Handle(mutex);
    match unsafe { WaitForSingleObject(mutex.0, 0) } {
        WAIT_TIMEOUT => true,
        WAIT_OBJECT_0 | WAIT_ABANDONED => {
            // A handle can outlive the owner. Leave acquisition to the UI.
            let _ = unsafe { ReleaseMutex(mutex.0) };
            false
        }
        _ => false,
    }
}

pub(super) fn forward(
    mode: Activation<'_>,
    owner: &str,
    args: &[String],
) -> Result<Option<Handle>> {
    let Activation::Show {
        identifier,
        admin_enabled,
    } = mode
    else {
        return Ok(None);
    };
    let Some(window) = instance::find(identifier) else {
        return Ok(None);
    };
    let mut pid = 0;
    if !held(identifier) || unsafe { GetWindowThreadProcessId(window, Some(&mut pid)) } == 0 {
        return Ok(None);
    }
    let Some(process) = launch::resident(pid, owner, || admin_enabled(identifier)) else {
        return Ok(None);
    };
    // Send only the fixed handshake arguments. Neither the launcher's command
    // line nor its working directory belongs to the receiving process.
    let payload = instance::payload("", args);
    let delivery = instance::send(window, &payload, instance::REPLY_WAIT);
    if instance::retry_delivery(delivery) || delivery == Err(ERROR_ACCESS_DENIED) {
        return Ok(None);
    }
    match delivery {
        Ok(1) => Ok(Some(process)),
        Ok(_) => Err(super::TaskmgrError::UiNoResponse),
        Err(code) => Err(windows::core::Error::from_hresult(code.to_hresult()).into()),
    }
}
