//! Exercises the real isolated helper against this process, without elevation.
use argus_core::{
    NtBirthTicks,
    actions::ActionError,
    inspector::{Entry, Kind, Request},
};
use std::os::windows::io::AsRawHandle;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::JobObjects::CreateJobObjectW;
use windows::Win32::System::Pipes::CreatePipe;
use windows::Win32::System::Threading::{
    CreateEventW, GetCurrentProcess, GetCurrentThreadId, GetProcessTimes,
};

struct DiskFixture {
    file: Option<std::fs::File>,
    path: std::path::PathBuf,
}
impl Drop for DiskFixture {
    fn drop(&mut self) {
        self.file.take();
        let _ = std::fs::remove_file(&self.path);
    }
}

fn main() {
    if let Some(code) = argus_service::run_mode() {
        std::process::exit(code);
    }
    let (mut created, mut exited, mut kernel, mut user) = Default::default();
    unsafe {
        GetProcessTimes(
            GetCurrentProcess(),
            &mut created,
            &mut exited,
            &mut kernel,
            &mut user,
        )
    }
    .unwrap();
    let created =
        NtBirthTicks(((created.dwHighDateTime as u64) << 32 | created.dwLowDateTime as u64) as i64)
            .to_birth_ms();
    let tid = unsafe { GetCurrentThreadId() };
    let path = std::env::temp_dir().join(format!(
        "argus-inspector-{}-{}.tmp",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let disk = DiskFixture {
        file: Some(
            std::fs::File::options()
                .read(true)
                .write(true)
                .create_new(true)
                .open(&path)
                .unwrap(),
        ),
        path,
    };
    let disk_handle = disk.file.as_ref().unwrap().as_raw_handle() as u64;
    let job = unsafe { CreateJobObjectW(None, None) }.unwrap();
    let (mut pipe_read, mut pipe_write) = (HANDLE::default(), HANDLE::default());
    unsafe { CreatePipe(&mut pipe_read, &mut pipe_write, None, 0) }.unwrap();
    let event = unsafe {
        CreateEventW(
            None,
            true,
            false,
            windows::core::w!("Local\\ArgusInspectorSmoke"),
        )
    }
    .unwrap();
    for kind in Kind::ALL {
        let request = Request {
            pid: std::process::id(),
            create_time: created,
            kind,
        };
        // A cancelled queued search must not publish a complete empty report.
        let cancelled = argus_service::inspector::query_until_cancelled(request, || true);
        assert!(cancelled.incomplete && cancelled.entries.is_empty());
        assert_eq!(cancelled.error, None);
        let start = std::time::Instant::now();
        let report = argus_service::inspector::query(request);
        assert_eq!(report.error, None);
        if matches!(kind, Kind::Modules | Kind::Threads) {
            assert!(!report.incomplete);
        }
        assert!(!report.entries.is_empty());
        match kind {
            Kind::Handles => {
                assert!(report.entries.iter().any(|row| matches!(row, Entry::Handle { name: Some(name), .. } if name.ends_with("ArgusInspectorSmoke"))));
                assert!(report.entries.iter().any(|row| matches!(row, Entry::Handle { value, object_type: Some(_), name: None, .. } if *value == job.0 as u64)));
                assert!(report.incomplete);
            },
            Kind::Files => {
                assert!(report.entries.iter().any(|row| matches!(row, Entry::File { value, path:Some(found), access:Some(_), .. }
                    if *value == disk_handle && found.eq_ignore_ascii_case(&disk.path.to_string_lossy()))));
                assert!(report.entries.iter().all(|row| matches!(row, Entry::File { value, .. }
                    if *value != event.0 as u64 && *value != job.0 as u64
                        && *value != pipe_read.0 as u64 && *value != pipe_write.0 as u64)));
            },
            Kind::Modules => assert!(report.entries.iter().any(|row| matches!(row, Entry::Module { path: Some(p), .. } if p.to_lowercase().ends_with("kernel32.dll")))),
            Kind::Threads => assert!(report.entries.iter().any(|row| matches!(row, Entry::Thread { tid: got, .. } if *got == tid))),
        }
        println!(
            "{}: {} entries, partial={}, {:?}",
            kind.key(),
            report.entries.len(),
            report.incomplete,
            start.elapsed()
        );
        let stale = Request {
            create_time: argus_core::ProcessBirthMs(created.0 - 1),
            ..request
        };
        let report = argus_service::inspector::query(stale);
        assert_eq!(report.error, Some(ActionError::NotFound));
        assert!(report.entries.is_empty());
    }
    unsafe { CloseHandle(event) }.unwrap();
    unsafe { CloseHandle(job) }.unwrap();
    unsafe { CloseHandle(pipe_read) }.unwrap();
    unsafe { CloseHandle(pipe_write) }.unwrap();
}
