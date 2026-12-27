//! Narrow same-account desktop-shell launch for the handle closer only.
use super::tokens::Handle;
use super::{native, quote, wide};
use std::os::windows::io::{FromRawHandle, OwnedHandle};
use windows::Win32::System::Threading::TerminateProcess;

pub fn install_handle_worker_launcher() {
    argus_service::handle_close::set_standard_launcher(launch);
    if std::env::args().nth(1).as_deref() == Some(argus_service::handle_close::PIPE_WORKER_ARG)
        && native::adopt_account_environment().is_err()
    {
        std::process::exit(87);
    }
}

fn launch(pipe: &str) -> Result<OwnedHandle, u32> {
    let exe = std::env::current_exe().map_err(|_| 2u32)?;
    let exe = exe.to_str().ok_or(87u32)?;
    let parent = native::shell_process(native::Shell::OwnAccount).map_err(|(_, code)| code)?;
    let mut line = wide(&format!(
        "{} {} {} {}",
        quote(exe),
        argus_service::handle_close::PIPE_WORKER_ARG,
        quote(pipe),
        std::process::id()
    ));
    let process = native::spawn_under(parent.0, &wide(exe), &mut line).map_err(|e| e.code)?;
    let handle = unsafe { OwnedHandle::from_raw_handle(process.hProcess.0) };
    drop(Handle(process.hThread));
    if !argus_core::handle_close::trusted_peer(process.hProcess.0 as usize, true) {
        let _ = unsafe { TerminateProcess(process.hProcess, 87) };
        return Err(5);
    }
    Ok(handle)
}
