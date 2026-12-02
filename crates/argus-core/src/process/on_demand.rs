#[cfg(windows)]
use std::collections::HashMap;

#[cfg(windows)]
use super::model::Found;
#[cfg(windows)]
use crate::identity::{NtBirthTicks, ProcessBirthMs, UnixBirthMs};
#[cfg(windows)]
use crate::nt::{THREAD_STATE_WAITING, WAIT_REASON_SUSPENDED, with_system_processes};

/// Running processes whose image name is `image`, compared without case.
#[cfg(windows)]
pub fn find(image: &str) -> Vec<Found> {
    find_by(|name| name.eq_ignore_ascii_case(image))
}

/// Running processes whose image name `matches`.
#[cfg(windows)]
pub fn find_by(matches: impl Fn(&str) -> bool) -> Vec<Found> {
    with_system_processes(|iter| {
        let started: HashMap<u32, NtBirthTicks> = iter
            .clone()
            .map(|e| {
                (
                    e.info.unique_process_id.0 as usize as u32,
                    NtBirthTicks(e.info.create_time),
                )
            })
            .collect();
        iter.filter(|e| matches(&unsafe { e.info.image_name.to_string_lossy() }))
            .map(|e| {
                let parent_pid = e.info.inherited_from_unique_process_id.0 as usize as u32;
                let created = NtBirthTicks(e.info.create_time);
                Found {
                    pid: e.info.unique_process_id.0 as usize as u32,
                    parent_pid,
                    create_time: created.to_birth_ms(),
                    parent_running: started
                        .get(&parent_pid)
                        .is_some_and(|&parent| parent <= created),
                }
            })
            .collect()
    })
    .unwrap_or_default()
}

#[cfg(windows)]
fn thread_suspended(t: &crate::nt::SystemThreadInformation) -> bool {
    t.thread_state == THREAD_STATE_WAITING && t.wait_reason == WAIT_REASON_SUSPENDED
}

/// Whether every thread is waiting in the suspended state, as the list shows it.
#[cfg(windows)]
pub(super) fn all_suspended(threads: &[crate::nt::SystemThreadInformation]) -> bool {
    !threads.is_empty() && threads.iter().all(thread_suspended)
}

/// How many of a process's threads are suspended right now.
#[cfg(windows)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Suspension {
    None,
    Partial,
    All,
}

/// The suspension of the process instance `pid` + `birth`, read from a fresh
/// snapshot rather than the sampled list. `Ok(None)` means the instance is not
/// in the list (it exited); a failed snapshot is an error, so it is never
/// mistaken for an exit.
#[cfg(windows)]
pub(crate) fn suspension(
    pid: u32,
    birth: UnixBirthMs,
) -> Result<Option<Suspension>, windows::Win32::Foundation::NTSTATUS> {
    let expected = ProcessBirthMs::from(birth);
    with_system_processes(|mut iter| {
        iter.find(|e| {
            e.info.unique_process_id.0 as usize as u32 == pid
                && NtBirthTicks(e.info.create_time).to_birth_ms() == expected
        })
        .map(|e| {
            if all_suspended(e.threads) {
                Suspension::All
            } else if e.threads.iter().any(thread_suspended) {
                Suspension::Partial
            } else {
                Suspension::None
            }
        })
    })
    .map_err(windows::Win32::Foundation::NTSTATUS)
}

/// Minimal (pid, ppid, create time) listing, used to walk process trees.
#[cfg(windows)]
pub(crate) fn list_lineage() -> Vec<(u32, u32, ProcessBirthMs)> {
    with_system_processes(|iter| {
        iter.map(|e| {
            (
                e.info.unique_process_id.0 as usize as u32,
                e.info.inherited_from_unique_process_id.0 as usize as u32,
                NtBirthTicks(e.info.create_time).to_birth_ms(),
            )
        })
        .filter(|(pid, ..)| *pid != 0)
        .collect()
    })
    .unwrap_or_default()
}
