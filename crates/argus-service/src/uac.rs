//! Shared UAC elevation helper (`ShellExecuteExW("runas")`) with process wait,
//! exit-code retrieval, and helper failure diagnostic collection.

use std::path::Path;

use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject};
use windows::Win32::UI::Shell::{
    SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW,
};
use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;
use windows::core::{PCWSTR, w};

use crate::util::{Handle, wide, win};

pub(crate) struct Request<'a> {
    pub exe: &'a Path,
    pub parameters: &'a str,
    pub directory: Option<&'a Path>,
    pub timeout_ms: u32,
    pub shell_stage: &'static str,
    pub exit_stage: Option<&'static str>,
    pub collect_label: Option<&'static str>,
}

pub(crate) enum Error {
    Shell(u32),
    ShellMessage(String),
    NoProcessHandle,
    Timeout,
    ExitCode(u32),
    ExitCodeMessage(String),
}

pub(crate) fn run(req: &Request<'_>) -> Result<u32, Error> {
    let exe = wide(&req.exe.to_string_lossy());
    let parameters = wide(req.parameters);
    let directory = req.directory.map(|dir| wide(&dir.to_string_lossy()));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        lpVerb: w!("runas"),
        lpFile: PCWSTR(exe.as_ptr()),
        lpParameters: PCWSTR(parameters.as_ptr()),
        lpDirectory: directory
            .as_ref()
            .map_or(PCWSTR::null(), |dir| PCWSTR(dir.as_ptr())),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    let shell_result = unsafe { ShellExecuteExW(&mut info) };
    if let Err(error) = shell_result {
        let message = error.to_string();
        let code = win(error);
        let _ = crate::util::file_stage(req.shell_stage, req.exe, Err::<(), u32>(code));
        return Err(if req.exit_stage.is_some() {
            Error::Shell(code)
        } else {
            Error::ShellMessage(message)
        });
    }
    if info.hProcess == HANDLE::default() {
        return Err(Error::NoProcessHandle);
    }
    let process = Handle(info.hProcess);
    if unsafe { WaitForSingleObject(process.0, req.timeout_ms) } != WAIT_OBJECT_0 {
        return Err(Error::Timeout);
    }
    let mut exit = 0;
    if let Err(error) = unsafe { GetExitCodeProcess(process.0, &mut exit) } {
        let message = error.to_string();
        let code = win(error);
        if let Some(exit_stage) = req.exit_stage {
            let _ = crate::util::stage(exit_stage, Err::<(), u32>(code));
            return Err(Error::ExitCode(code));
        }
        return Err(Error::ExitCodeMessage(message));
    }
    if let Some(label) = req.collect_label {
        crate::diagnostics::collect(label, process.0, exit);
    }
    Ok(exit)
}
