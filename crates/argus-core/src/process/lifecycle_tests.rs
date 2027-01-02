use super::handles::{Unopened, open_instance, query_handle};
use super::query::ProcessQuery;
use super::rates::process_cycles;
use super::*;
use crate::identity::NtBirthTicks;
use crate::meta::MetaStore;
use crate::nt::query_system_information;
use crate::util::{OwnedHandle, filetime_ticks};
use std::os::windows::{io::AsRawHandle, process::CommandExt};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::Wdk::System::SystemInformation::SystemProcessInformation as SPI_CLASS;
use windows::Win32::Foundation::{FILETIME, HANDLE};
use windows::Win32::System::Threading::GetProcessTimes;

struct ChildProcess(Child);

impl ChildProcess {
    fn start(suspended: bool) -> Self {
        let system = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
        let image = std::path::Path::new(&system)
            .join("System32")
            .join("PING.EXE");
        Self(
            Command::new(image)
                .args(["-n", "120", "127.0.0.1"])
                .creation_flags(0x0800_0000 | if suspended { 4 } else { 0 })
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .unwrap(),
        )
    }

    fn key(&self) -> (u32, NtBirthTicks) {
        let (mut created, mut exited, mut kernel, mut user) = (
            FILETIME::default(),
            FILETIME::default(),
            FILETIME::default(),
            FILETIME::default(),
        );
        unsafe {
            GetProcessTimes(
                HANDLE(self.0.as_raw_handle()),
                &mut created,
                &mut exited,
                &mut kernel,
                &mut user,
            )
        }
        .unwrap();
        (self.0.id(), NtBirthTicks(filetime_ticks(created)))
    }

    fn stop(&mut self) -> Instant {
        self.0.kill().unwrap();
        self.0.wait().unwrap();
        // Keep the external process handle open so Windows may still include
        // the exited object in its snapshot. Argus must release its own handle.
        Instant::now()
    }
}

impl Drop for ChildProcess {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// The query runs at a lower priority and may wait long for its turn on a busy
/// machine; only a hang reaches this.
const PATIENCE: Duration = Duration::from_secs(60);

fn fresh_counters(tracker: &mut ProcessTracker, after: Instant) -> Vec<ProcessRow> {
    let cpus = std::thread::available_parallelism().unwrap().get() as u32;
    let deadline = Instant::now() + PATIENCE;
    loop {
        let rows = tracker.sample_counters(cpus, None);
        if tracker.counted.is_some_and(|(started, _)| started >= after) {
            return rows;
        }
        assert!(
            Instant::now() < deadline,
            "fresh process snapshot timed out"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn zero_thread_snapshot(tracker: &mut ProcessTracker, key: (u32, NtBirthTicks), cycles: u64) {
    // Whether an exited object remains in native enumeration varies. Reproduce
    // the reported zero-thread record while retaining a real process identity
    // and real handles, so this regression is independent of the Windows build.
    tracker.query = Some(
        ProcessQuery::spawn(move |buffer| {
            let mut record: crate::nt::SystemProcessInformation = unsafe { std::mem::zeroed() };
            record.unique_process_id = HANDLE(key.0 as usize as *mut _);
            record.create_time = key.1.0;
            record.cycle_time = cycles;
            unsafe {
                buffer
                    .as_mut_ptr()
                    .cast::<crate::nt::SystemProcessInformation>()
                    .write(record)
            };
            Ok(size_of::<crate::nt::SystemProcessInformation>())
        })
        .unwrap(),
    );
}

/// Like `zero_thread_snapshot`, but each query lists the record `listed`
/// holds at the time.
fn listing(
    tracker: &mut ProcessTracker,
    first: (u32, NtBirthTicks),
) -> Arc<Mutex<(u32, NtBirthTicks)>> {
    let listed = Arc::new(Mutex::new(first));
    let record = listed.clone();
    tracker.query = Some(
        ProcessQuery::spawn(move |buffer| {
            let key = *record.lock().unwrap();
            let mut info: crate::nt::SystemProcessInformation = unsafe { std::mem::zeroed() };
            info.unique_process_id = HANDLE(key.0 as usize as *mut _);
            info.create_time = key.1.0;
            unsafe {
                buffer
                    .as_mut_ptr()
                    .cast::<crate::nt::SystemProcessInformation>()
                    .write(info)
            };
            Ok(size_of::<crate::nt::SystemProcessInformation>())
        })
        .unwrap(),
    );
    listed
}

/// Denies everyone, this account included, opening `child` even for limited
/// queries, as Windows does for protected processes and some of other
/// accounts. Reading its path by PID needs no access.
fn deny_opening(child: &ChildProcess) {
    use windows::Win32::Foundation::{HLOCAL, LocalFree};
    use windows::Win32::Security::Authorization::{
        ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
    };
    use windows::Win32::Security::{
        DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, SetKernelObjectSecurity,
    };
    let sddl: Vec<u16> = "D:P(D;;0x1000;;;WD)".encode_utf16().chain([0]).collect();
    let mut sd = PSECURITY_DESCRIPTOR::default();
    unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            windows::core::PCWSTR(sddl.as_ptr()),
            SDDL_REVISION_1,
            &mut sd,
            None,
        )
    }
    .unwrap();
    let set = unsafe {
        SetKernelObjectSecurity(
            HANDLE(child.0.as_raw_handle()),
            DACL_SECURITY_INFORMATION,
            sd,
        )
    };
    let _ = unsafe { LocalFree(Some(HLOCAL(sd.0))) };
    set.unwrap();
}

/// Runs `f` with this thread's access checks made without privileges: CI may
/// enable SeDebugPrivilege, which opens a process whatever its DACL says.
fn without_privileges<T>(f: impl FnOnce() -> T) -> T {
    use windows::Win32::Security::{
        CreateRestrictedToken, DISABLE_MAX_PRIVILEGE, ImpersonateLoggedOnUser, RevertToSelf,
        TOKEN_DUPLICATE, TOKEN_QUERY,
    };
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    struct Revert;
    impl Drop for Revert {
        fn drop(&mut self) {
            if unsafe { RevertToSelf() }.is_err() {
                std::process::abort();
            }
        }
    }
    let mut token = HANDLE::default();
    unsafe {
        OpenProcessToken(
            GetCurrentProcess(),
            TOKEN_QUERY | TOKEN_DUPLICATE,
            &mut token,
        )
    }
    .unwrap();
    let token = OwnedHandle(token);
    let mut restricted = HANDLE::default();
    unsafe {
        CreateRestrictedToken(
            token.0,
            DISABLE_MAX_PRIVILEGE,
            None,
            None,
            None,
            &mut restricted,
        )
    }
    .unwrap();
    let restricted = OwnedHandle(restricted);
    unsafe { ImpersonateLoggedOnUser(restricted.0) }.unwrap();
    let _revert = Revert;
    f()
}

#[test]
fn gpu_lookup_distinguishes_two_births_in_the_same_millisecond() {
    let mut tracker = ProcessTracker::new(MetaStore::new());
    let pid = std::process::id();
    let a = NtBirthTicks(133_000_000_000_000_000);
    let b = NtBirthTicks(a.0 + 1);
    assert_eq!(a.to_birth_ms(), b.to_birth_ms());
    zero_thread_snapshot(&mut tracker, (pid, a), 0);
    fresh_counters(&mut tracker, Instant::now());
    let first = tracker.instance(pid).unwrap().0;
    zero_thread_snapshot(&mut tracker, (pid, b), 0);
    fresh_counters(&mut tracker, Instant::now());
    assert_ne!(first, tracker.instance(pid).unwrap().0);
}

#[test]
fn exited_process_releases_its_cached_handle_and_keeps_final_cycles() {
    let mut child = ChildProcess::start(false);
    let key = child.key();
    let mut tracker = ProcessTracker::new(MetaStore::new());
    fresh_counters(&mut tracker, Instant::now());
    let entry = tracker.tracked.get(&key).expect("running child is tracked");
    assert!(entry.handle.is_some());
    let before = entry.totals.cycles;
    let stopped = child.stop();
    let final_cycles = process_cycles(HANDLE(child.0.as_raw_handle())).unwrap();
    zero_thread_snapshot(&mut tracker, key, final_cycles);
    fresh_counters(&mut tracker, stopped);
    let entry = tracker
        .tracked
        .get(&key)
        .expect("zero-thread record was sampled");
    assert!(
        entry.handle.is_none(),
        "exited process handle is still cached"
    );
    assert_eq!(entry.totals.cycles, final_cycles);
    assert!(entry.totals.cycles >= before);
    // A later snapshot must not recreate the handle while an external owner
    // still keeps the exited process object in the native enumeration.
    fresh_counters(&mut tracker, Instant::now());
    assert!(
        tracker
            .tracked
            .get(&key)
            .is_none_or(|entry| entry.handle.is_none())
    );
}

#[test]
fn zero_thread_snapshot_never_gets_a_cached_handle() {
    let child = ChildProcess::start(false);
    let key = child.key();
    // Keep this process queryable to prove the snapshot prevents opening a
    // handle, rather than accidentally passing because OpenProcess failed.
    assert!(query_handle(key.0, key.1).is_some());
    let mut tracker = ProcessTracker::new(MetaStore::new());
    zero_thread_snapshot(&mut tracker, key, 0);
    fresh_counters(&mut tracker, Instant::now());
    assert!(
        tracker.tracked.get(&key).unwrap().handle.is_none(),
        "a process first observed after exit acquired a cached handle"
    );
}

#[test]
fn a_record_never_takes_the_path_of_the_process_now_holding_its_pid() {
    let child = ChildProcess::start(false);
    let key = child.key();
    let path_of = |record: (u32, NtBirthTicks)| {
        let mut tracker = ProcessTracker::new(MetaStore::new());
        zero_thread_snapshot(&mut tracker, record, 0);
        let rows = fresh_counters(&mut tracker, Instant::now());
        rows.into_iter()
            .find(|row| row.pid == record.0)
            .expect("record was sampled")
            .path
    };
    // The snapshot names an earlier instance that has exited since; its PID
    // now belongs to the child.
    let earlier = (key.0, NtBirthTicks(key.1.0 - 10_000_000));
    assert_eq!(path_of(earlier), None);
    let own = path_of(key);
    assert!(
        own.as_deref()
            .is_some_and(|path| path.to_ascii_lowercase().ends_with(r"\ping.exe")),
        "{own:?}"
    );
}

#[test]
fn a_path_read_without_a_handle_waits_for_a_later_snapshot_to_settle_whose_it_is() {
    let child = ChildProcess::start(false);
    let key = child.key();
    deny_opening(&child);
    let ping = |path: &Option<Arc<str>>| {
        path.as_deref()
            .is_some_and(|path| path.to_ascii_lowercase().ends_with(r"\ping.exe"))
    };
    without_privileges(|| {
        assert_eq!(
            open_instance(key.0, key.1).err(),
            Some(Unopened::Unchecked),
            "the fixture must refuse the open"
        );
        let path_now = |tracker: &mut ProcessTracker| {
            fresh_counters(tracker, Instant::now())
                .into_iter()
                .find(|row| row.pid == key.0)
                .expect("record was sampled")
                .path
        };
        // The snapshot names an earlier instance whose PID the child holds
        // now, which no check can tell without a handle. The path read by
        // PID is the child's: the next snapshot lists the child instead, so
        // it never becomes the earlier instance's.
        let mut tracker = ProcessTracker::new(MetaStore::new());
        let listed = listing(&mut tracker, (key.0, NtBirthTicks(key.1.0 - 10_000_000)));
        assert_eq!(path_now(&mut tracker), None);
        *listed.lock().unwrap() = key;
        assert_eq!(path_now(&mut tracker), None);
        // Listed again by a snapshot started after the read, the child held
        // its PID throughout: the path is its own.
        let own = path_now(&mut tracker);
        assert!(ping(&own), "{own:?}");
        assert!(tracker.path_candidates.is_empty());
    });
}

#[test]
fn a_suspended_process_keeps_its_query_handle() {
    let child = ChildProcess::start(true);
    let key = child.key();
    let mut tracker = ProcessTracker::new(MetaStore::new());
    // A thread created suspended only enters that state once it has had its
    // first turn on a processor.
    let deadline = Instant::now() + PATIENCE;
    loop {
        let rows = fresh_counters(&mut tracker, Instant::now());
        let row = rows.iter().find(|row| row.pid == key.0).unwrap();
        assert!(row.threads > 0);
        assert!(tracker.tracked.get(&key).unwrap().handle.is_some());
        if row.suspended {
            break;
        }
        assert!(Instant::now() < deadline, "never listed as suspended");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn native_observation_time_survives_cached_rows_and_late_replies() {
    let mut tracker = ProcessTracker::new(MetaStore::new());
    fresh_counters(&mut tracker, Instant::now());
    let original = tracker.sample_started().unwrap();
    let (ready, captured) = std::sync::mpsc::channel();
    let (release, released) = std::sync::mpsc::channel();
    let mut calls = 0;
    tracker.query = Some(
        ProcessQuery::spawn(move |buffer| {
            let result = query_system_information(SPI_CLASS, buffer);
            if calls < 2 {
                ready.send(()).unwrap();
                // A failed assertion drops the sender and releases the worker.
                let _ = released.recv_timeout(PATIENCE);
            }
            calls += 1;
            result
        })
        .unwrap(),
    );
    let cpus = std::thread::available_parallelism().unwrap().get() as u32;
    let rows = tracker.sample_counters(cpus, None);
    captured.recv_timeout(PATIENCE).unwrap();
    assert!(!rows.is_empty() && rows.iter().all(|row| row.sample_reused));
    assert_eq!(tracker.thread_and_handle_counts(), None);
    assert_eq!(tracker.sample_started(), Some(original));
    let requested = Instant::now();
    release.send(()).unwrap();
    let deadline = Instant::now() + PATIENCE;
    while tracker.sample_started() == Some(original) {
        tracker.sample_counters(cpus, None);
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(5));
    }
    // This newly accepted reply was captured before the action's refresh.
    assert!(tracker.sample_started().unwrap() < requested);
    assert_eq!(tracker.thread_and_handle_counts(), None);
    captured.recv_timeout(PATIENCE).unwrap();
    release.send(()).unwrap();
    fresh_counters(&mut tracker, requested);
    assert!(tracker.sample_started().unwrap() >= requested);
}

#[test]
fn thread_and_handle_totals_equal_those_windows_reports() {
    let mut tracker = ProcessTracker::new(MetaStore::new());
    let mut counted = || {
        fresh_counters(&mut tracker, Instant::now());
        tracker.thread_and_handle_counts()
    };
    let deadline = Instant::now() + PATIENCE;
    let (mut threads, mut handles) = (false, false);
    // Other processes start threads and open handles meanwhile: each total must
    // equal the reading right before or after at least once.
    while !(threads && handles) {
        let before = counted();
        let reported = crate::system::thread_and_handle_counts();
        let after = counted();
        if let (Some(before), Some(reported), Some(after)) = (before, reported, after) {
            threads |= reported.0 == before.0 || reported.0 == after.0;
            handles |= reported.1 == before.1 || reported.1 == after.1;
        }
        assert!(
            Instant::now() < deadline,
            "counted {before:?} and {after:?}, reported {reported:?}"
        );
    }
}

#[test]
fn user_names_follow_the_column_and_match_the_process_account() {
    let mut tracker = ProcessTracker::new(MetaStore::new());
    let pid = std::process::id();
    let account = crate::details::query(pid, None).user.unwrap();
    let rows = fresh_counters(&mut tracker, Instant::now());
    assert!(rows.iter().all(|row| row.user_name.is_none()));
    tracker.set_user_names(true, None);
    let deadline = Instant::now() + PATIENCE;
    loop {
        let rows = fresh_counters(&mut tracker, Instant::now());
        let own = rows.iter().find(|row| row.pid == pid).unwrap();
        if let Some(user) = own.user_name.as_deref() {
            assert!(!user.is_empty());
            assert!(account == user || account.rsplit('\\').next() == Some(user));
            assert!(serde_json::to_value(own).unwrap()["userName"].is_string());
            break;
        }
        assert!(Instant::now() < deadline, "missing process account");
        std::thread::sleep(Duration::from_millis(20));
    }
    tracker.set_user_names(false, None);
    let rows = fresh_counters(&mut tracker, Instant::now());
    assert!(rows.iter().all(|row| row.user_name.is_none()));
}

#[test]
fn extra_counters_come_only_with_the_rows_asked_for() {
    let child = ChildProcess::start(false);
    let pid = child.0.id();
    let mut tracker = ProcessTracker::new(MetaStore::new());
    tracker.set_extra_counters(ExtraCounters::processes(vec![pid]));
    let rows = fresh_counters(&mut tracker, Instant::now());
    let carried: Vec<u32> = rows
        .iter()
        .filter(|row| row.extra.is_some())
        .map(|row| row.pid)
        .collect();
    assert_eq!(carried, [pid]);
    tracker.set_extra_counters(ExtraCounters::All);
    let rows = fresh_counters(&mut tracker, Instant::now());
    assert!(rows.iter().all(|row| row.extra.is_some()));
    tracker.set_extra_counters(ExtraCounters::Off);
    let rows = fresh_counters(&mut tracker, Instant::now());
    assert!(rows.iter().all(|row| row.extra.is_none()));
}
