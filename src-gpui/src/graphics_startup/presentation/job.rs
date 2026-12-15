//! Assign the child at creation. A separate AssignProcessToJobObject call
//! would leave an orphan if the host exited immediately after spawning.
use std::os::windows::ffi::OsStrExt;
use windows::{
    Win32::{
        Foundation::HANDLE,
        System::{
            JobObjects::{
                CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
                JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
                SetInformationJobObject,
            },
            Threading::{
                CREATE_NO_WINDOW, CreateProcessW, EXTENDED_STARTUPINFO_PRESENT,
                InitializeProcThreadAttributeList, LPPROC_THREAD_ATTRIBUTE_LIST,
                PROC_THREAD_ATTRIBUTE_JOB_LIST, PROCESS_INFORMATION, STARTUPINFOEXW,
                UpdateProcThreadAttribute,
            },
        },
    },
    core::{Owned, PCWSTR, PWSTR},
};

/// Only the host owns the job handle. Closing it on timeout, early return,
/// or process termination also ends a child stuck in the graphics driver.
pub(super) fn spawn(args: &str) -> std::io::Result<(Owned<HANDLE>, Owned<HANDLE>)> {
    let job = unsafe { Owned::new(CreateJobObjectW(None, None)?) };
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    unsafe {
        SetInformationJobObject(
            *job,
            JobObjectExtendedLimitInformation,
            (&raw const limits).cast(),
            size_of_val(&limits) as u32,
        )
    }?;

    let mut bytes = 0;
    let _ = unsafe { InitializeProcThreadAttributeList(None, 1, None, &mut bytes) };
    let mut storage = vec![0usize; bytes.div_ceil(size_of::<usize>())];
    let list = LPPROC_THREAD_ATTRIBUTE_LIST(storage.as_mut_ptr().cast());
    unsafe { InitializeProcThreadAttributeList(Some(list), 1, None, &mut bytes) }?;
    let attributes = unsafe { Owned::new(list) };
    let jobs = [*job];
    unsafe {
        UpdateProcThreadAttribute(
            *attributes,
            0,
            PROC_THREAD_ATTRIBUTE_JOB_LIST as usize,
            Some(jobs.as_ptr().cast()),
            size_of_val(&jobs),
            None,
            None,
        )
    }?;

    // Only the fixed probe switch and a decimal LUID follow the quoted exe.
    let exe = std::env::current_exe()?;
    let image: Vec<_> = exe.as_os_str().encode_wide().chain([0]).collect();
    let mut command: Vec<_> = "\""
        .encode_utf16()
        .chain(exe.as_os_str().encode_wide())
        .chain("\" ".encode_utf16())
        .chain(args.encode_utf16())
        .chain([0])
        .collect();
    let mut startup = STARTUPINFOEXW::default();
    startup.StartupInfo.cb = size_of_val(&startup) as u32;
    startup.lpAttributeList = *attributes;
    let mut info = PROCESS_INFORMATION::default();
    unsafe {
        CreateProcessW(
            PCWSTR(image.as_ptr()),
            Some(PWSTR(command.as_mut_ptr())),
            None,
            None,
            false,
            CREATE_NO_WINDOW | EXTENDED_STARTUPINFO_PRESENT,
            None,
            None,
            &startup.StartupInfo,
            &mut info,
        )?;
        drop(Owned::new(info.hThread));
        Ok((job, Owned::new(info.hProcess)))
    }
}

#[cfg(test)]
mod tests {
    use windows::Win32::{
        Foundation::{WAIT_OBJECT_0, WAIT_TIMEOUT},
        System::Threading::WaitForSingleObject,
    };

    #[test]
    #[ignore = "child of closing_the_job_ends_the_probe"]
    fn blocked_child() {
        std::thread::sleep(std::time::Duration::from_secs(30));
    }

    #[test]
    fn closing_the_job_ends_the_probe() {
        use windows::Win32::System::JobObjects::IsProcessInJob;

        let (job, child) = super::spawn(
            "--ignored --exact graphics_startup::presentation::job::tests::blocked_child",
        )
        .unwrap();
        let mut assigned = windows::core::BOOL::default();
        unsafe { IsProcessInJob(*child, Some(*job), &mut assigned) }.unwrap();
        assert!(assigned.as_bool());
        assert_eq!(unsafe { WaitForSingleObject(*child, 100) }, WAIT_TIMEOUT);
        drop(job);
        assert_eq!(unsafe { WaitForSingleObject(*child, 3000) }, WAIT_OBJECT_0);
    }
}
