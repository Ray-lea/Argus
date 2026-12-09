//! macOS's process table, read through `libproc`: identities, start times,
//! names and executable paths, shared by collection and the process actions.
//!
//! A module of its own rather than a part of `mac`: the actions verify what
//! they change here, and neither the collection nor this table may depend on
//! the operations.

use std::ffi::{c_int, c_void};

const PROC_ALL_PIDS: u32 = 1;
const PROC_PIDTBSDINFO: c_int = 3;

/// `SSTOP`, from `sys/proc.h`: the process is stopped (suspended).
pub(crate) const PROC_STATUS_SSTOP: u32 = 4;

#[link(name = "proc")]
unsafe extern "C" {
    pub(crate) fn proc_listpids(
        t: u32,
        typeinfo: u32,
        buffer: *mut c_void,
        buffersize: c_int,
    ) -> c_int;
    pub(crate) fn proc_pidinfo(
        pid: c_int,
        flavor: c_int,
        arg: u64,
        buffer: *mut c_void,
        buffersize: c_int,
    ) -> c_int;
    pub(crate) fn proc_pidpath(pid: c_int, buffer: *mut c_void, buffersize: u32) -> c_int;
}

/// `struct proc_bsdinfo`, as `PROC_PIDTBSDINFO` fills it in.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(crate) struct ProcBsdInfo {
    pub(crate) flags: u32,
    pub(crate) status: u32,
    pub(crate) xstatus: u32,
    pub(crate) pid: u32,
    pub(crate) ppid: u32,
    pub(crate) uid: u32,
    pub(crate) gid: u32,
    pub(crate) ruid: u32,
    pub(crate) rgid: u32,
    pub(crate) svuid: u32,
    pub(crate) svgid: u32,
    pub(crate) rfu_1: u32,
    pub(crate) comm: [u8; 16],
    pub(crate) name: [u8; 32],
    pub(crate) nfiles: u32,
    pub(crate) pgid: u32,
    pub(crate) pjobc: u32,
    pub(crate) e_tdev: u32,
    pub(crate) e_tpgid: u32,
    pub(crate) nice: i32,
    pub(crate) start_tvsec: u64,
    pub(crate) start_tvusec: u64,
}

/// A live process as BSD reports it: what an action verifies before it acts
/// on a PID, and what the desktop shell is found by.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProcessInfo {
    pub pid: u32,
    pub ppid: u32,
    /// The effective user id the process runs as.
    pub uid: u32,
    /// The BSD nice value, -20 (highest) to 20 (lowest).
    pub nice: i32,
    /// The start time in Unix milliseconds, as snapshots carry it.
    pub birth_ms: i64,
    /// The process name.
    pub name: String,
}

pub(crate) fn c_array(bytes: &[u8]) -> Option<String> {
    let end = bytes.iter().position(|b| *b == 0).unwrap_or(bytes.len());
    (end > 0).then(|| String::from_utf8_lossy(&bytes[..end]).into_owned())
}

pub(crate) fn bsd_info(pid: u32) -> Option<ProcBsdInfo> {
    if pid == 0 {
        return None;
    }
    let mut bsd = ProcBsdInfo::default();
    let got = unsafe {
        proc_pidinfo(
            pid as c_int,
            PROC_PIDTBSDINFO,
            0,
            (&raw mut bsd).cast(),
            std::mem::size_of::<ProcBsdInfo>() as c_int,
        )
    };
    (got > 0).then_some(bsd)
}

pub(crate) fn start_ms(bsd: &ProcBsdInfo) -> i64 {
    bsd.start_tvsec
        .saturating_mul(1000)
        .saturating_add(bsd.start_tvusec / 1000) as i64
}

fn process_info(pid: u32, bsd: &ProcBsdInfo) -> ProcessInfo {
    ProcessInfo {
        pid,
        ppid: bsd.ppid,
        uid: bsd.uid,
        nice: bsd.nice,
        birth_ms: start_ms(bsd),
        name: c_array(&bsd.name)
            .or_else(|| c_array(&bsd.comm))
            .unwrap_or_default(),
    }
}

/// The identity of a live process, or `None` when it is gone.
pub fn process_identity(pid: u32) -> Option<ProcessInfo> {
    let bsd = bsd_info(pid)?;
    Some(process_info(pid, &bsd))
}

/// Whether the process is stopped (suspended), or `None` when it is gone.
pub fn process_suspended(pid: u32) -> Option<bool> {
    Some(bsd_info(pid)?.status == PROC_STATUS_SSTOP)
}

/// Every live process's PID.
pub(crate) fn all_pids() -> Vec<u32> {
    let bytes = unsafe { proc_listpids(PROC_ALL_PIDS, 0, std::ptr::null_mut(), 0) };
    if bytes <= 0 {
        return Vec::new();
    }
    // Processes can start between the size query and the listing.
    let mut buffer = vec![0u8; bytes as usize + 64 * std::mem::size_of::<u32>()];
    let written = unsafe {
        proc_listpids(
            PROC_ALL_PIDS,
            0,
            buffer.as_mut_ptr().cast(),
            buffer.len() as c_int,
        )
    };
    if written <= 0 {
        return Vec::new();
    }
    let count = written as usize / std::mem::size_of::<u32>();
    buffer[..count * 4]
        .as_chunks::<4>()
        .0
        .iter()
        .map(|chunk| u32::from_ne_bytes(*chunk))
        .filter(|pid| *pid != 0)
        .collect()
}

/// Every live process, read one by one.
pub fn process_lineage() -> Vec<ProcessInfo> {
    let mut pids = all_pids();
    pids.sort_unstable();
    pids.iter()
        .filter_map(|&pid| {
            let bsd = bsd_info(pid)?;
            Some(process_info(pid, &bsd))
        })
        .collect()
}

/// The executable path of a process, or `None` when it cannot be read.
pub fn process_path(pid: u32) -> Option<String> {
    if pid == 0 {
        return None;
    }
    let mut buffer = vec![0u8; 4096];
    let len = unsafe {
        proc_pidpath(
            pid as c_int,
            buffer.as_mut_ptr().cast(),
            buffer.len() as u32,
        )
    };
    (len > 0).then(|| String::from_utf8_lossy(&buffer[..len as usize]).into_owned())
}

/// The base priority that stands for a BSD nice value: the numbers Task
/// Manager's priority classes use, so the interface names the same classes
/// on both platforms. The bands meet halfway between the nice values the
/// actions set for the classes.
pub fn base_priority_of_nice(nice: i32) -> i32 {
    match nice {
        i32::MIN..=-15 => 24,
        -14..=-8 => 13,
        -7..=-3 => 10,
        -2..=4 => 8,
        5..=14 => 6,
        _ => 4,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bsd_info_matches_the_sdk_layout() {
        assert_eq!(std::mem::size_of::<ProcBsdInfo>(), 136);
        assert_eq!(std::mem::offset_of!(ProcBsdInfo, comm), 48);
        assert_eq!(std::mem::offset_of!(ProcBsdInfo, nice), 116);
        assert_eq!(std::mem::offset_of!(ProcBsdInfo, start_tvsec), 120);
    }

    #[test]
    fn nice_values_name_the_priority_classes_the_interface_shows() {
        assert_eq!(base_priority_of_nice(-20), 24);
        assert_eq!(base_priority_of_nice(-10), 13);
        assert_eq!(base_priority_of_nice(-5), 10);
        assert_eq!(base_priority_of_nice(-1), 8);
        assert_eq!(base_priority_of_nice(0), 8);
        assert_eq!(base_priority_of_nice(5), 6);
        assert_eq!(base_priority_of_nice(10), 6);
        assert_eq!(base_priority_of_nice(19), 4);
    }
}
