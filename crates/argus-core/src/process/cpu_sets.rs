//! A process's CPU Sets on a hybrid CPU: the value a process row carries,
//! how it is read through the handle the tracker keeps for each process, and
//! the system's sets of each core kind. Setting them is an operation
//! (`actions`), which names the type as `actions::CpuSets`.

use serde::{Deserialize, Serialize};
#[cfg(windows)]
use windows::Win32::Foundation::HANDLE;

/// Which logical processors a process runs on by default, as Windows CPU
/// Sets: a preference the scheduler keeps to without changing the affinity
/// the process sees, so games and anti-cheat that check their affinity are
/// left alone. Offered on hybrid CPUs only, where the presets pick the
/// performance or the efficiency cores (LP E-cores included); a set chosen
/// elsewhere reads as `Custom` and can't be set from here.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CpuSets {
    All,
    Performance,
    Efficient,
    Custom,
}

impl CpuSets {
    /// Whether a user may set it.
    pub fn settable(self) -> bool {
        self != Self::Custom
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Performance => "performance",
            Self::Efficient => "efficient",
            Self::Custom => "custom",
        }
    }
}

/// The CPU Set IDs of a hybrid CPU's performance and efficiency cores, sorted.
#[cfg(any(windows, test))]
#[derive(Debug, PartialEq)]
pub(crate) struct HybridSets {
    pub(crate) performance: Vec<u32>,
    pub(crate) efficient: Vec<u32>,
}

/// The hybrid CPU's sets, read once; None on other CPUs. The core kinds come
/// from Argus's own topology (`hardware::cpu_info`), which also tells P- from
/// E-cores where Windows ranks them in one efficiency class.
#[cfg(windows)]
pub(crate) fn hybrid_sets() -> Option<&'static HybridSets> {
    static SETS: std::sync::OnceLock<Option<HybridSets>> = std::sync::OnceLock::new();
    SETS.get_or_init(|| {
        let cpu = crate::hardware::cpu_info();
        if cpu.performance_cores == 0 {
            return None;
        }
        split_sets(&system_cpu_sets(), &cpu.threads)
    })
    .as_ref()
}

/// (Id, group, logical processor) of every CPU Set of the system.
#[cfg(windows)]
pub(crate) fn system_cpu_sets() -> Vec<(u32, u16, u8)> {
    use windows::Win32::System::SystemInformation::{
        CpuSetInformation, GetSystemCpuSetInformation, SYSTEM_CPU_SET_INFORMATION,
    };
    let mut len = 0u32;
    let _ = unsafe { GetSystemCpuSetInformation(None, 0, &mut len, None, None) };
    if len == 0 {
        return Vec::new();
    }
    // u64 words keep the records aligned.
    let mut buf = vec![0u64; (len as usize).div_ceil(8)];
    if !unsafe {
        GetSystemCpuSetInformation(Some(buf.as_mut_ptr().cast()), len, &mut len, None, None)
    }
    .as_bool()
    {
        return Vec::new();
    }
    let base = buf.as_ptr().cast::<u8>();
    let mut sets = Vec::new();
    let mut offset = 0usize;
    while offset + size_of::<u32>() * 2 <= len as usize {
        // SAFETY: records are laid out back to back, each `Size` bytes long.
        let record = unsafe { &*(base.add(offset) as *const SYSTEM_CPU_SET_INFORMATION) };
        let size = record.Size as usize;
        if size == 0 || size > len as usize - offset {
            break;
        }
        if record.Type == CpuSetInformation {
            let set = unsafe { &record.Anonymous.CpuSet };
            sets.push((set.Id, set.Group, set.LogicalProcessorIndex));
        }
        offset += size;
    }
    sets
}

/// The sets of the performance and of the efficiency logical processors;
/// None when a set matches no known processor or a kind is missing.
#[cfg(any(windows, test))]
fn split_sets(
    sets: &[(u32, u16, u8)],
    threads: &[crate::hardware::CpuThread],
) -> Option<HybridSets> {
    let (mut performance, mut efficient) = (Vec::new(), Vec::new());
    for &(id, group, processor) in sets {
        let thread = threads
            .iter()
            .find(|t| t.group == group && t.processor == processor)?;
        if thread.efficient {
            efficient.push(id);
        } else {
            performance.push(id);
        }
    }
    performance.sort_unstable();
    efficient.sort_unstable();
    (!performance.is_empty() && !efficient.is_empty()).then_some(HybridSets {
        performance,
        efficient,
    })
}

/// What a process's default sets amount to.
#[cfg(any(windows, test))]
fn classify_sets(ids: &mut [u32], sets: &HybridSets) -> CpuSets {
    ids.sort_unstable();
    if ids.is_empty() || ids.len() == sets.performance.len() + sets.efficient.len() {
        CpuSets::All
    } else if ids == sets.performance.as_slice() {
        CpuSets::Performance
    } else if ids == sets.efficient.as_slice() {
        CpuSets::Efficient
    } else {
        CpuSets::Custom
    }
}

/// The CPU Sets of a process, through a handle with limited query rights;
/// None on CPUs without a choice, or when they can't be read.
#[cfg(windows)]
pub(crate) fn cpu_sets(process: HANDLE) -> Option<CpuSets> {
    read_cpu_sets(process, hybrid_sets()?)
}

#[cfg(windows)]
pub(crate) fn read_cpu_sets(process: HANDLE, sets: &HybridSets) -> Option<CpuSets> {
    use windows::Win32::System::Threading::GetProcessDefaultCpuSets;
    // Read with the priorities: one buffer per thread, no allocation, and
    // most processes (no default sets) skip the sort.
    thread_local! {
        static IDS: std::cell::RefCell<Vec<u32>> = const { std::cell::RefCell::new(Vec::new()) };
    }
    IDS.with_borrow_mut(|ids| {
        ids.resize(sets.performance.len() + sets.efficient.len(), 0);
        let mut count = 0u32;
        if !unsafe { GetProcessDefaultCpuSets(process, Some(ids), &mut count) }.as_bool() {
            return None;
        }
        Some(if count == 0 {
            CpuSets::All
        } else {
            classify_sets(&mut ids[..count as usize], sets)
        })
    })
}

#[cfg(test)]
mod tests {
    use super::{CpuSets, HybridSets, classify_sets, split_sets};
    use crate::hardware::CpuThread;

    #[test]
    fn cpu_sets_split_by_core_kind_and_read_back_as_presets() {
        let thread = |group, processor, efficient| CpuThread {
            group,
            processor,
            efficient,
            ..Default::default()
        };
        // Two P-core threads, two E-cores, set IDs out of order.
        let threads = [
            thread(0, 0, false),
            thread(0, 1, false),
            thread(0, 2, true),
            thread(0, 3, true),
        ];
        let sets = split_sets(
            &[(259, 0, 2), (256, 0, 0), (260, 0, 3), (257, 0, 1)],
            &threads,
        )
        .unwrap();
        assert_eq!(
            sets,
            HybridSets {
                performance: vec![256, 257],
                efficient: vec![259, 260],
            }
        );
        // A set naming no known processor, or one kind alone, offers nothing.
        assert!(split_sets(&[(256, 0, 0), (300, 1, 0)], &threads).is_none());
        assert!(split_sets(&[(256, 0, 0), (257, 0, 1)], &threads).is_none());
        let read = |ids: &[u32]| classify_sets(&mut ids.to_vec(), &sets);
        assert_eq!(read(&[]), CpuSets::All);
        assert_eq!(read(&[260, 256, 259, 257]), CpuSets::All);
        assert_eq!(read(&[257, 256]), CpuSets::Performance);
        assert_eq!(read(&[259, 260]), CpuSets::Efficient);
        assert_eq!(read(&[256, 259]), CpuSets::Custom);
        assert!(!CpuSets::Custom.settable());
    }

    /// The cost of reading every process's CPU Sets once, on any CPU: the
    /// system's sets split in half stand in for a hybrid CPU's.
    /// `cargo test -p argus-core --lib cpu_set_read_cost -- --ignored --nocapture`
    #[cfg(windows)]
    #[test]
    #[ignore = "measurement"]
    fn cpu_set_read_cost() {
        use crate::util::OwnedHandle;
        use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
        let mut ids: Vec<u32> = super::system_cpu_sets().iter().map(|s| s.0).collect();
        ids.sort_unstable();
        let efficient = ids.split_off(ids.len() / 2);
        let sets = HybridSets {
            performance: ids,
            efficient,
        };
        let handles: Vec<_> = crate::process::list_lineage()
            .into_iter()
            .filter_map(|(pid, ..)| unsafe {
                OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()
            })
            .map(OwnedHandle)
            .collect();
        let rounds = 200;
        let started = std::time::Instant::now();
        let mut read = 0;
        for _ in 0..rounds {
            for handle in &handles {
                read += usize::from(super::read_cpu_sets(handle.0, &sets).is_some());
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
