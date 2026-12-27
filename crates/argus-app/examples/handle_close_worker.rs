//! Live transport fixture. Only the owned targets of close_handle are accepted.
#[path = "../../argus-service/examples/close_handle.rs"]
#[cfg(windows)]
mod fixture;

#[cfg(windows)]
fn main() {
    let fault = std::env::var("ARGUS_CLOSE_FIXTURE_FAULT");
    argus_app::tasks::install_handle_worker_launcher();
    #[cfg(windows)]
    if std::env::args().nth(1).as_deref() == Some(argus_service::handle_close::PIPE_WORKER_ARG)
        && let Ok(mode) = fault
    {
        use std::{fs::File, os::windows::io::FromRawHandle};
        use windows::{
            Win32::Storage::FileSystem::{
                CreateFileW, FILE_SHARE_NONE, OPEN_EXISTING, SECURITY_ANONYMOUS,
                SECURITY_SQOS_PRESENT,
            },
            core::HSTRING,
        };
        let name = std::env::args().nth(2).unwrap();
        let pipe = unsafe {
            CreateFileW(
                &HSTRING::from(name),
                0xC0000000,
                FILE_SHARE_NONE,
                None,
                OPEN_EXISTING,
                SECURITY_ANONYMOUS | SECURITY_SQOS_PRESENT,
                None,
            )
        }
        .unwrap();
        let pipe = unsafe { File::from_raw_handle(pipe.0) };
        fixture::fault_channel(
            &mode,
            &mut std::io::BufReader::new(pipe.try_clone().unwrap()),
            &mut &pipe,
        )
        .unwrap();
        return;
    }
    fixture::main();
}

#[cfg(not(windows))]
fn main() {
    eprintln!("This ordinary-user fixture requires Windows.");
    std::process::exit(1);
}
