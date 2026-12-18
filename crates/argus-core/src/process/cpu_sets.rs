//! A process's CPU Sets on a hybrid CPU: the value a process row carries,
//! how it is read through the handle the tracker keeps for each process, and
//! the system's sets of each core kind. Setting them is an operation
//! (`actions`), which names the type as `actions::CpuSets`.

use serde::{Deserialize, Serialize};
#[cfg(any(windows, test))]
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
#[cfg(windows)]
use windows::Win32::Foundation::HANDLE;

#[cfg(windows)]
mod system;
#[cfg(all(windows, test))]
pub(crate) use system::system_cpu_sets;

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

#[cfg(any(windows, test))]
#[derive(Default)]
struct SetCache {
    logical: u32,
    sets: Option<Arc<HybridSets>>,
    retry_at: Option<Instant>,
}

#[cfg(any(windows, test))]
impl SetCache {
    fn get(
        &mut self,
        logical: u32,
        now: Instant,
        topology: impl FnOnce() -> crate::hardware::CpuInfo,
        enumerate: impl FnOnce() -> Vec<(u32, u16, u8)>,
    ) -> Option<Arc<HybridSets>> {
        if logical == 0 {
            return None;
        }
        if self.logical == logical && self.retry_at.is_none_or(|deadline| now < deadline) {
            return self.sets.clone();
        }
        // Never apply IDs from the previous topology. Only a complete
        // homogeneous topology is a lasting negative result.
        self.logical = logical;
        self.sets = None;
        self.retry_at = Some(now + Duration::from_secs(5));
        let cpu = topology();
        if cpu.logical != logical || cpu.threads.len() != logical as usize {
            return None;
        }
        if cpu.performance_cores > 0 {
            self.sets = Some(Arc::new(split_sets(&enumerate(), &cpu.threads)?));
        } else if cpu.hybrid {
            // CPUID.1A can fail to classify one of the physical cores.
            return None;
        }
        self.retry_at = None;
        self.sets.clone()
    }
}

/// Resolve once per process sample or action, including in the standalone
/// service. The per-process reads borrow the same immutable snapshot.
#[cfg(windows)]
pub(crate) fn hybrid_sets() -> Option<Arc<HybridSets>> {
    use std::sync::{LazyLock, Mutex};
    use windows::Win32::System::Threading::{ALL_PROCESSOR_GROUPS, GetActiveProcessorCount};
    static CACHE: LazyLock<Mutex<SetCache>> = LazyLock::new(Mutex::default);
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    let logical = unsafe { GetActiveProcessorCount(ALL_PROCESSOR_GROUPS) };
    cache.get(
        logical,
        Instant::now(),
        crate::hardware::cpu_info,
        system::system_cpu_sets,
    )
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

/// The CPU Sets of a process through a handle with limited query rights.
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
    use super::{CpuSets, Duration, HybridSets, Instant, SetCache, classify_sets, split_sets};
    use crate::hardware::{CpuInfo, CpuThread};

    #[test]
    fn cpu_sets_retry_incomplete_reads_and_refresh_on_topology_changes() {
        let mut cache = SetCache::default();
        let start = Instant::now();
        let later = start + Duration::from_secs(5);
        let mut cpu = CpuInfo::default();
        cpu.logical = 2;
        cpu.performance_cores = 1;
        cpu.efficiency_cores = 1;
        cpu.threads.push(CpuThread::default());
        let ids = || vec![(10, 0, 0), (20, 0, 1)];
        let unused = || panic!("unexpected topology query");
        assert!(cache.get(2, start, || cpu.clone(), ids).is_none());
        cpu.threads.push(CpuThread {
            processor: 1,
            efficient: true,
            ..Default::default()
        });
        assert!(cache.get(2, start, unused, ids).is_none());
        assert!(cache.get(2, later, || cpu.clone(), Vec::new).is_none());
        let now = later + Duration::from_secs(5);
        let first = cache.get(2, now, || cpu.clone(), ids).unwrap();
        assert_eq!(first.efficient, [20]);
        assert_eq!(cache.get(2, now, unused, Vec::new).unwrap(), first);

        let single = || {
            let mut cpu = CpuInfo::default();
            cpu.logical = 1;
            cpu.threads.push(CpuThread::default());
            cpu
        };
        assert!(
            cache
                .get(1, now, single, || panic!("homogeneous CPU"))
                .is_none()
        );
        assert!(
            cache
                .get(1, now + Duration::from_secs(60), unused, ids)
                .is_none()
        );
        let fresh = cache
            .get(
                2,
                now + Duration::from_secs(60),
                || cpu,
                || vec![(30, 0, 0), (40, 0, 1)],
            )
            .unwrap();
        assert_eq!(fresh.efficient, [40]);
    }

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
