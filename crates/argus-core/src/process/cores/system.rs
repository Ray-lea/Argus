//! Reading and changing what a process is kept to, and the CPU Set records
//! returned by `GetSystemCpuSetInformation`.

use super::{CoreLimits, CoreMap, MapCache, Processors};
use crate::error::ActionError;
use crate::util::AlignedBuf;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Instant;
use windows::Wdk::System::Threading::{NtQueryInformationProcess, ProcessAffinityMask};
use windows::Win32::Foundation::{HANDLE, STATUS_ACCESS_DENIED};
use windows::Win32::System::SystemInformation::{
    CpuSetInformation, GROUP_AFFINITY, GetSystemCpuSetInformation,
    SYSTEM_CPU_SET_INFORMATION as Record,
};
use windows::Win32::System::Threading::{
    ALL_PROCESSOR_GROUPS, GetActiveProcessorCount, GetProcessDefaultCpuSets,
    GetProcessGroupAffinity, SetProcessAffinityMask, SetProcessDefaultCpuSets,
};

/// Resolve once per process sample or action, including in the standalone
/// service. The per-process reads borrow the same immutable snapshot.
pub(crate) fn core_map() -> Option<Arc<CoreMap>> {
    static CACHE: LazyLock<Mutex<MapCache>> = LazyLock::new(Mutex::default);
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    let logical = unsafe { GetActiveProcessorCount(ALL_PROCESSOR_GROUPS) };
    cache.get(logical, Instant::now(), system_cpu_sets)
}

/// What a process is kept to, through a handle with limited query rights.
pub(crate) fn read_limits(process: HANDLE, map: &CoreMap) -> Option<CoreLimits> {
    Some(CoreLimits {
        sets: read_sets(process, map)?,
        affinity: read_affinity(process, map)?,
    })
}

fn read_sets(process: HANDLE, map: &CoreMap) -> Option<Processors> {
    // Read with the priorities: one buffer per thread, and no allocation for
    // most processes, which have no default sets.
    thread_local! {
        static IDS: std::cell::RefCell<Vec<u32>> = const { std::cell::RefCell::new(Vec::new()) };
    }
    IDS.with_borrow_mut(|ids| {
        ids.resize(map.sets.len(), 0);
        let mut count = 0u32;
        if !unsafe { GetProcessDefaultCpuSets(process, Some(ids), &mut count) }.as_bool() {
            return None;
        }
        Some(if count == 0 {
            Processors::default()
        } else {
            map.processors(&ids[..(count as usize).min(ids.len())])
        })
    })
}

fn read_affinity(process: HANDLE, map: &CoreMap) -> Option<Processors> {
    let affinity = group_affinity(process)?;
    let confined = map.several_groups() && spans_groups() && group_count(process) == 1;
    Some(map.affinity(affinity.Group, affinity.Mask as u64, confined))
}

/// The affinity of a process with the group it is given in, which the basic
/// information leaves out.
fn group_affinity(process: HANDLE) -> Option<GROUP_AFFINITY> {
    let mut affinity = GROUP_AFFINITY::default();
    let status = unsafe {
        NtQueryInformationProcess(
            process,
            ProcessAffinityMask,
            (&mut affinity as *mut GROUP_AFFINITY).cast(),
            size_of::<GROUP_AFFINITY>() as u32,
            std::ptr::null_mut(),
        )
    };
    (status.0 >= 0).then_some(affinity)
}

/// How many processor groups a process may run in; 0 when it can't be read.
fn group_count(process: HANDLE) -> u16 {
    let mut groups = [0u16; 64];
    let mut count = groups.len() as u16;
    match unsafe { GetProcessGroupAffinity(process, &mut count, groups.as_mut_ptr()) }.as_bool() {
        true => count,
        false => 0,
    }
}

/// Whether Windows lets a process run in every processor group from the start
/// (Windows 11 and Server 2022); before, it gives each process one of them.
fn spans_groups() -> bool {
    static SPANS: LazyLock<bool> =
        LazyLock::new(|| crate::nt::windows_build().is_some_and(|build| build >= 20348));
    *SPANS
}

/// Sets the default CPU Sets of a process, through a handle with
/// `PROCESS_SET_LIMITED_INFORMATION`; an empty `wanted` lifts them.
pub(crate) fn set_sets(
    process: HANDLE,
    map: &CoreMap,
    wanted: &Processors,
) -> Result<(), ActionError> {
    let wanted = map.limit(wanted.clone());
    let ids = map.ids(&wanted);
    unsafe { SetProcessDefaultCpuSets(process, (!ids.is_empty()).then_some(ids.as_slice())) }
        .ok()?;
    Ok(())
}

/// Sets the affinity of a process, through a handle with
/// `PROCESS_SET_INFORMATION`; an empty `wanted` gives it its whole group. A
/// process that ran in several groups does not get the others back until it
/// starts again: Windows has no call for that. One without a limit is
/// therefore left alone rather than given the mask it seems to have.
pub(crate) fn set_affinity(
    process: HANDLE,
    map: &CoreMap,
    wanted: &Processors,
) -> Result<(), ActionError> {
    let wanted = map.limit(wanted.clone());
    let (group, mask) = match wanted.groups().next() {
        Some(wanted) => wanted,
        None if read_affinity(process, map).is_some_and(|current| current.is_empty()) => {
            return Ok(());
        }
        None => {
            let group = group_affinity(process).map_or(0, |affinity| affinity.Group);
            (group, map.group(group))
        }
    };
    let result = if map.several_groups() {
        // `SetProcessAffinityMask` reaches the process's own group alone.
        let affinity = GROUP_AFFINITY {
            Group: group,
            Mask: mask as usize,
            ..Default::default()
        };
        unsafe {
            crate::nt::NtSetInformationProcess(
                process,
                ProcessAffinityMask,
                (&affinity as *const GROUP_AFFINITY).cast(),
                size_of::<GROUP_AFFINITY>() as u32,
            )
        }
        .ok()
    } else {
        unsafe { SetProcessAffinityMask(process, mask as usize) }
    };
    result.map_err(|error| {
        if error.code() == STATUS_ACCESS_DENIED.to_hresult() {
            return ActionError::AccessDenied;
        }
        match ActionError::from(error.clone()) {
            // The call says so of a mask it does not take, not of a process
            // that is gone.
            ActionError::NotFound => ActionError::Os {
                code: error.code().0 as u32,
            },
            other => other,
        }
    })
}

/// (Id, group, logical processor) of every CPU Set of the system.
fn system_cpu_sets() -> Vec<(u32, u16, u8)> {
    let mut len = 0u32;
    let _ = unsafe { GetSystemCpuSetInformation(None, 0, &mut len, None, None) };
    if len == 0 {
        return Vec::new();
    }
    let Some(mut buf) = AlignedBuf::try_with_capacity(len as usize) else {
        return Vec::new();
    };
    let mut returned = 0;
    let ok = unsafe {
        GetSystemCpuSetInformation(
            Some(buf.as_mut_ptr().cast()),
            len,
            &mut returned,
            None,
            None,
        )
    };
    if !ok.as_bool() || returned > len {
        return Vec::new();
    }
    parse(&buf, returned as usize).unwrap_or_default()
}

fn parse(buf: &AlignedBuf, len: usize) -> Option<Vec<(u32, u16, u8)>> {
    const HEADER: usize = std::mem::offset_of!(Record, Anonymous);
    if len > buf.len() {
        return None;
    }
    let mut sets = Vec::new();
    let mut offset = 0;
    while offset < len {
        let remaining = len - offset;
        let ptr = buf.as_ptr().wrapping_add(offset).cast::<Record>();
        if remaining < HEADER || !ptr.is_aligned() {
            return None;
        }
        // SAFETY: only the aligned header is known to fit at this point.
        let (size, kind) = unsafe {
            (
                std::ptr::addr_of!((*ptr).Size).read() as usize,
                std::ptr::addr_of!((*ptr).Type).read(),
            )
        };
        if !(HEADER..=remaining).contains(&size) {
            return None;
        }
        if kind == CpuSetInformation {
            if size < size_of::<Record>() {
                return None;
            }
            // SAFETY: a full record fits and Type selects the CpuSet arm.
            let set = unsafe { &(*ptr).Anonymous.CpuSet };
            sets.push((set.Id, set.Group, set.LogicalProcessorIndex));
        }
        offset += size;
    }
    Some(sets)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cpu_sets_reject_bad_records_instead_of_returning_a_partial_mapping() {
        let size = size_of::<Record>();
        let mut buf = AlignedBuf::with_capacity(2 * size);
        let first = buf.as_mut_ptr().cast::<Record>();
        // SAFETY: the buffer has room and alignment for both records.
        let second = unsafe { first.add(1) };
        unsafe {
            (*first).Size = size as u32;
            (*first).Type = CpuSetInformation;
            (*second).Type = CpuSetInformation;
        }
        for invalid in [0, 4, 8, size - 1, size + 1] {
            unsafe { (*second).Size = invalid as u32 };
            assert_eq!(parse(&buf, size * 2), None);
        }
        unsafe { (*second).Size = size as u32 };
        assert_eq!(parse(&buf, size + 1), None);
        assert_eq!(parse(&buf, size * 2 + 1), None);
        assert_eq!(parse(&buf, size * 2).unwrap().len(), 2);
        // Unknown records may be shorter, but the next header must be aligned.
        unsafe {
            (*first).Type.0 = 99;
            (*first).Size = (size - 1) as u32;
        }
        assert_eq!(parse(&buf, size * 2), None);
        unsafe { (*first).Size = size as u32 };
        assert_eq!(parse(&buf, size * 2).unwrap().len(), 1);
    }

    /// The cost of reading what every process is kept to, once.
    /// `cargo test -p argus-core --lib core_limits_read_cost -- --ignored --nocapture`
    #[test]
    #[ignore = "measurement"]
    fn core_limits_read_cost() {
        use crate::util::OwnedHandle;
        use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
        let map = core_map().unwrap();
        let handles: Vec<_> = crate::process::list_lineage()
            .into_iter()
            .filter_map(|(pid, ..)| unsafe {
                OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()
            })
            .map(OwnedHandle)
            .collect();
        let rounds = 200;
        let started = Instant::now();
        let mut read = 0;
        for _ in 0..rounds {
            for handle in &handles {
                read += usize::from(read_limits(handle.0, &map).is_some());
            }
        }
        let per_sample = started.elapsed() / rounds;
        println!(
            "{} processes: {:?} per sample, {:?} per process ({} reads)",
            handles.len(),
            per_sample,
            per_sample / handles.len().max(1) as u32,
            read / rounds as usize
        );
    }
}
