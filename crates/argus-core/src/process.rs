//! Process enumeration and per-process rates.
//!
//! One `NtQuerySystemInformation(SystemProcessInformation)` call returns every
//! process and thread with their counters, which is far cheaper than Toolhelp,
//! PDH or WMI. Rates are computed from deltas against the previous sample.

mod category;
mod cores;
#[cfg(windows)]
pub mod disk;
mod facts;
mod handles;
#[cfg(all(test, windows))]
mod lifecycle_tests;
mod model;
mod on_demand;
mod priority;
#[cfg(windows)]
mod query;
mod rates;
#[cfg(windows)]
mod roster;
#[cfg(windows)]
pub mod users;

pub use cores::{CoreChange, CoreLimits, Processors};
#[cfg(windows)]
pub(crate) use cores::{core_map, read_limits, set_affinity, set_sets};
pub use facts::Facts;
#[cfg(windows)]
pub(crate) use handles::query_handle;
#[cfg(windows)]
pub(crate) use handles::{frozen, query_efficiency};
pub use model::{ExtraCounters, Found, ProcessCounters, ProcessExtra, ProcessRow};
#[cfg(windows)]
pub(crate) use on_demand::{Suspension, list_lineage, suspension};
#[cfg(windows)]
pub use on_demand::{find, find_by};
pub use priority::{IoPriority, MemoryPriority};
#[cfg(windows)]
pub(crate) use priority::{io_priority, memory_priority};
#[cfg(windows)]
pub use rates::ProcessTracker;

/// Fault injection is limited to development/test binaries. The host only
/// exposes it to isolated --test instances; production has no delay hook.
#[cfg(debug_assertions)]
pub mod testing {
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    static DELAY: AtomicU64 = AtomicU64::new(0);
    static DELAY_ACTIVE: AtomicBool = AtomicBool::new(false);
    pub fn delay_next_counter_reply(milliseconds: u64) {
        DELAY.store(milliseconds.min(30_000), Ordering::Relaxed);
    }
    #[cfg(windows)]
    pub(crate) fn take_delay() -> u64 {
        DELAY.swap(0, Ordering::Relaxed)
    }
    pub fn counter_reply_delayed() -> bool {
        DELAY_ACTIVE.load(Ordering::Relaxed)
    }
    #[cfg(windows)]
    pub(crate) fn active(value: bool) {
        DELAY_ACTIVE.store(value, Ordering::Relaxed);
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::handles::query_handle;
    use super::rates::{
        Rates, Totals, cache_expired, count_lineage, kernel_process, process_cycles,
    };
    use super::*;
    use crate::identity::{NtBirthTicks, ProcessBirthMs};
    use crate::util::filetime_ticks;
    use windows::Win32::Foundation::{FILETIME, HANDLE};
    use windows::Win32::System::Threading::GetProcessTimes;

    #[test]
    #[ignore = "owned child fixture for watch identity and launch regressions"]
    fn liveness_child() {
        use std::io::Read;
        let _ = std::io::stdin().read(&mut [0u8]);
    }

    #[test]
    fn pending_queries_keep_recent_readings_but_expire_a_stuck_source() {
        let at = std::time::Instant::now();
        assert!(!cache_expired(
            Some(at),
            at + std::time::Duration::from_secs(4)
        ));
        assert!(cache_expired(
            Some(at),
            at + std::time::Duration::from_secs(11)
        ));
        assert!(cache_expired(None, at));
    }

    #[test]
    fn extra_counters_keep_native_units_and_clamp_invalid_signed_values() {
        // This native record contains only integer fields and nullable pointers.
        let mut snapshot: crate::nt::SystemProcessInformation = unsafe { std::mem::zeroed() };
        snapshot.user_time = 12_345_678;
        snapshot.kernel_time = 45_678_901;
        snapshot.peak_working_set_size = 12_345;
        snapshot.virtual_size = 67_890;
        snapshot.page_fault_count = 456;
        snapshot.read_transfer_count = 9_876_543;
        snapshot.write_transfer_count = 123;
        snapshot.other_transfer_count = -1;
        snapshot.hard_fault_count = 45;
        snapshot.read_operation_count = 77;
        snapshot.write_operation_count = 8;
        snapshot.other_operation_count = -3;
        snapshot.number_of_threads_high_watermark = 31;
        snapshot.peak_pagefile_usage = 4096;
        snapshot.peak_virtual_size = 99_999;
        snapshot.quota_paged_pool_usage = 512;
        snapshot.quota_non_paged_pool_usage = 64;
        let mut threads: [crate::nt::SystemThreadInformation; 2] = unsafe { std::mem::zeroed() };
        threads[0].context_switches = u32::MAX;
        threads[1].context_switches = 2;
        snapshot.working_set_size = 10_000;
        let counters = ProcessCounters::from_snapshot(&snapshot);
        assert_eq!(counters.cpu_user_time, 1234);
        assert_eq!(counters.cpu_kernel_time, 4567);
        assert_eq!(counters.peak_working_set, 12_345);
        assert_eq!(counters.virtual_size, 67_890);
        assert_eq!(counters.page_faults, 456);
        assert_eq!(counters.io_read_total, 9_876_543);
        assert_eq!(counters.io_write_total, 123);
        assert_eq!(counters.io_other_total, 0);
        let totals = Totals::of(&snapshot, &threads, None);
        // Summed wide: one thread's count alone fills 32 bits.
        assert_eq!(totals.context_switches, u64::from(u32::MAX) + 2);
        let extra = ProcessExtra::of(&snapshot, &totals, &Rates::default(), 7_000);
        assert_eq!(extra.shared_ws, 3_000);
        assert_eq!(extra.hard_faults, 45);
        assert_eq!(
            [
                extra.io_read_ops_total,
                extra.io_write_ops_total,
                extra.io_other_ops_total
            ],
            [77, 8, 0]
        );
        assert_eq!(extra.peak_threads, 31);
        assert_eq!(extra.peak_commit, 4096);
        assert_eq!(extra.peak_virtual_size, 99_999);
        assert_eq!((extra.paged_pool, extra.non_paged_pool), (512, 64));
        assert_eq!(extra.context_switches, totals.context_switches);
        // More private than in the working set: a reading between two updates.
        assert_eq!(
            ProcessExtra::of(&snapshot, &totals, &Rates::default(), 20_000).shared_ws,
            0
        );
        snapshot.user_time = -1;
        assert_eq!(ProcessCounters::from_snapshot(&snapshot).cpu_user_time, 0);
    }

    #[test]
    fn rates_count_events_to_the_nearest_and_never_go_negative() {
        let before = Totals {
            io: [1000, 0, 5],
            io_ops: [10, 0, 0],
            page_faults: 100,
            hard_faults: 4,
            context_switches: 900,
            ..Totals::default()
        };
        let after = Totals {
            io: [4001, 2, 1],
            io_ops: [13, 1, 0],
            page_faults: 103,
            hard_faults: 4,
            // A thread with many switches exited.
            context_switches: 500,
            ..Totals::default()
        };
        let rates = Rates::between(&before, &after, 2.0);
        assert_eq!(rates.io, [1500, 1, 0]);
        assert_eq!(rates.io_ops, [2, 1, 0]);
        assert_eq!((rates.page_faults, rates.hard_faults), (2, 0));
        assert_eq!(rates.context_switches, 0);
    }

    #[test]
    fn kernel_share_follows_the_interval_then_the_lifetime() {
        let at = |kernel, total| Totals {
            kernel_ticks: kernel,
            cpu_ticks: total,
            ..Totals::default()
        };
        assert_eq!(at(30, 100).kernel_share(Some(&at(10, 20))), 0.25);
        // No CPU time in between: the lifetime's share.
        assert_eq!(at(30, 100).kernel_share(Some(&at(30, 100))), 0.3);
        assert_eq!(at(30, 100).kernel_share(None), 0.3);
        assert_eq!(at(0, 0).kernel_share(None), 0.);
        // A process started since the last sample starts from nothing.
        assert_eq!(at(5, 10).kernel_share(Some(&at(5, 10).started())), 0.5);
    }

    #[test]
    fn lineage_counts_later_children_and_time_since_start() {
        let row = |pid, ppid, create_time| ProcessRow {
            pid,
            ppid,
            create_time: ProcessBirthMs::from_raw(create_time),
            extra: Some(Box::default()),
            ..ProcessRow::default()
        };
        let mut rows = [
            // Started with the system.
            row(4, 0, 0),
            row(100, 4, 1_000),
            row(200, 100, 2_000),
            row(201, 100, 3_000),
            // An older instance than PID 100's: PID reuse, no child of it.
            row(202, 100, 500),
            // Identity known, creation time not yet.
            row(203, 100, -1),
            row(300, 300, 4_000),
        ];
        // A row without the optional counters still has its children counted.
        rows[3].extra = None;
        count_lineage(&mut rows, 10_000, 60_000);
        let extra = |row: &ProcessRow| row.extra.clone().unwrap_or_default();
        let children = rows
            .iter()
            .map(|row| extra(row).children)
            .collect::<Vec<_>>();
        assert_eq!(children, [1, 2, 0, 0, 0, 0, 0]);
        assert_eq!(extra(&rows[0]).runtime, Some(60_000));
        assert_eq!(extra(&rows[1]).runtime, Some(9_000));
        assert_eq!(extra(&rows[5]).runtime, None);
    }

    #[test]
    fn extra_counters_cover_the_rows_asked_for_and_tell_when_rows_join() {
        let shown = ExtraCounters::processes(vec![30, 10, 30]);
        assert_eq!(shown, ExtraCounters::Processes(vec![10, 30]));
        assert!(shown.covers(10) && shown.covers(30) && !shown.covers(20));
        assert_eq!(ExtraCounters::processes(Vec::new()), ExtraCounters::Off);
        assert!(!ExtraCounters::Off.covers(4) && ExtraCounters::All.covers(4));

        assert!(shown.adds_to(&ExtraCounters::Off));
        assert!(shown.adds_to(&ExtraCounters::processes(vec![10])));
        assert!(!ExtraCounters::processes(vec![30]).adds_to(&shown));
        assert!(!shown.adds_to(&ExtraCounters::All));
        assert!(ExtraCounters::All.adds_to(&shown));
        assert!(!ExtraCounters::All.adds_to(&ExtraCounters::All));
        assert!(!ExtraCounters::Off.adds_to(&ExtraCounters::Off));
    }

    #[test]
    fn only_kernel_owned_imageless_instances_use_the_special_system_category() {
        assert!(kernel_process(4, 0, "System", false));
        assert!(kernel_process(120, 4, "Registry", false));
        assert!(kernel_process(124, 4, "MemCompression", false));
        assert!(!kernel_process(120, 4, "Registry", true));
        assert!(!kernel_process(120, 8, "Registry", false));
        assert!(!kernel_process(120, 4, "service.exe", false));
    }

    #[test]
    fn query_handle_checks_process_identity_and_retains_final_cycles() {
        use std::os::windows::io::AsRawHandle;
        use std::os::windows::process::CommandExt;
        let system = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
        let image = std::path::Path::new(&system)
            .join("System32")
            .join("PING.EXE");
        let mut child = std::process::Command::new(image)
            .args(["-n", "30", "127.0.0.1"])
            .creation_flags(0x0800_0000)
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let mut created = FILETIME::default();
        let mut exited = FILETIME::default();
        let mut kernel = FILETIME::default();
        let mut user = FILETIME::default();
        unsafe {
            GetProcessTimes(
                HANDLE(child.as_raw_handle()),
                &mut created,
                &mut exited,
                &mut kernel,
                &mut user,
            )
        }
        .unwrap();
        let identity = NtBirthTicks(filetime_ticks(created));
        let matched = query_handle(child.id(), identity);
        let wrong_instance = query_handle(child.id(), NtBirthTicks(identity.0 + 1));
        let before = matched.as_ref().and_then(|h| process_cycles(h.0));
        let _ = child.kill();
        child.wait().unwrap();
        // The fixture is stopped before assertions, even when a native query failed.
        assert!(wrong_instance.is_none());
        let final_cycles = process_cycles(matched.unwrap().0).unwrap();
        assert!(final_cycles >= before.unwrap());
    }

    #[test]
    fn a_child_is_found_by_its_name_with_its_path() {
        use std::os::windows::process::CommandExt;
        let system = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
        let image = std::path::Path::new(&system)
            .join("System32")
            .join("PING.EXE");
        let mut child = std::process::Command::new(&image)
            .args(["-n", "30", "127.0.0.1"])
            .creation_flags(0x0800_0000)
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let pid = child.id();
        let found = find_by(|name| name.eq_ignore_ascii_case("ping.exe"));
        let path = crate::details::image_path_of(pid);
        let _ = child.kill();
        let _ = child.wait();
        let ping = found.iter().find(|p| p.pid == pid).expect("found by name");
        assert!(ping.parent_running);
        assert!(path.is_some_and(|p| p.eq_ignore_ascii_case(&image.to_string_lossy())));
        assert!(find_by(|_| false).is_empty());
    }
}
