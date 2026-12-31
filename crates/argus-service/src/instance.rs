//! The single-instance window protocol shared by the UI and the Task Manager
//! launcher. Keep the original names and packet format for installed builds.
use crate::util::wide;
use std::time::Duration;
use windows::Win32::{
    Foundation::{
        ERROR_INVALID_PARAMETER, ERROR_INVALID_WINDOW_HANDLE, ERROR_TIMEOUT, GetLastError, HWND,
        LPARAM, LRESULT, SetLastError, WIN32_ERROR, WPARAM,
    },
    System::DataExchange::COPYDATASTRUCT,
    UI::WindowsAndMessaging::{
        FindWindowW, SMTO_ABORTIFHUNG, SMTO_BLOCK, SMTO_ERRORONEXIT, SendMessageTimeoutW,
        WM_COPYDATA,
    },
};
use windows::core::PCWSTR;

pub const MESSAGE: usize = 1542;
pub const MAX_MESSAGE: usize = 64 * 1024;
pub const RETIRING: LRESULT = LRESULT(2);
pub const REPLY_WAIT: Duration = Duration::from_millis(250);

pub fn mutex_name(id: &str) -> Vec<u16> {
    wide(&format!("{id}-sim"))
}

pub fn window_names(id: &str) -> (Vec<u16>, Vec<u16>) {
    (wide(&format!("{id}-sic")), wide(&format!("{id}-siw")))
}

pub fn find(id: &str) -> Option<HWND> {
    let (class, title) = window_names(id);
    unsafe { FindWindowW(PCWSTR(class.as_ptr()), PCWSTR(title.as_ptr())) }.ok()
}

pub fn payload(cwd: &str, args: &[String]) -> String {
    format!("{cwd}|{}\0", args.join("|"))
}

/// The retiring owner rejected the packet before dispatch, or its window
/// disappeared before delivery. Both allow a new owner to handle the launch.
pub fn retry_delivery(delivery: Result<usize, WIN32_ERROR>) -> bool {
    match delivery {
        Ok(reply) => reply == RETIRING.0 as usize,
        Err(code) => code == ERROR_INVALID_WINDOW_HANDLE,
    }
}

/// A timeout is ambiguous: the recipient could already have processed the
/// message. Callers must not send a second activation on that basis.
pub fn send(window: HWND, payload: &str, wait: Duration) -> Result<usize, WIN32_ERROR> {
    if payload.len() > MAX_MESSAGE {
        return Err(ERROR_INVALID_PARAMETER);
    }
    let packet = COPYDATASTRUCT {
        dwData: MESSAGE,
        cbData: payload.len() as u32,
        lpData: payload.as_ptr().cast_mut().cast(),
    };
    let mut reply = 0;
    let sent = unsafe {
        SetLastError(WIN32_ERROR(0));
        SendMessageTimeoutW(
            window,
            WM_COPYDATA,
            WPARAM(0),
            LPARAM((&packet as *const COPYDATASTRUCT) as isize),
            SMTO_ABORTIFHUNG | SMTO_BLOCK | SMTO_ERRORONEXIT,
            wait.as_millis() as u32,
            Some(&mut reply),
        )
    };
    if sent.0 != 0 {
        Ok(reply)
    } else {
        let code = unsafe { GetLastError() };
        Err(if code.0 == 0 { ERROR_TIMEOUT } else { code })
    }
}
