//! Exercises the real isolated helper against this process, without elevation.
use argus_core::{
    NtBirthTicks,
    actions::ActionError,
    inspector::{Entry, Kind, Request},
};
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::JobObjects::CreateJobObjectW;
use windows::Win32::System::Threading::{
    CreateEventW, GetCurrentProcess, GetCurrentThreadId, GetProcessTimes,
};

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
    let job = unsafe { CreateJobObjectW(None, None) }.unwrap();
    let event = unsafe {
        CreateEventW(
            None,
            true,
            false,
            windows::core::w!("Local\\ArgusInspectorSmoke"),
        )
    }
    .unwrap();
    for kind in [Kind::Handles, Kind::Modules, Kind::Threads] {
        let request = Request {
            pid: std::process::id(),
            create_time: created,
            kind,
        };
        let start = std::time::Instant::now();
        let report = argus_service::inspector::query(request);
        assert_eq!(report.error, None);
        if kind != Kind::Handles {
            assert!(!report.incomplete);
        }
        assert!(!report.entries.is_empty());
        match kind {
            Kind::Handles => {
                assert!(report.entries.iter().any(|row| matches!(row, Entry::Handle { name: Some(name), .. } if name.ends_with("ArgusInspectorSmoke"))));
                assert!(report.entries.iter().any(|row| matches!(row, Entry::Handle { value, object_type: Some(_), name: None, .. } if *value == job.0 as u64)));
                assert!(report.incomplete);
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
}
