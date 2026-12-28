//! System-wide counters: CPU (total and per logical processor) and memory.

use serde::{Deserialize, Serialize};

pub use crate::cycles::CycleUsage;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SystemStats {
    /// Total CPU usage, 0–100.
    pub cpu: f32,
    /// Kernel portion reported by the Windows time counters, bounded by `cpu`.
    pub cpu_kernel: f32,
    /// Dense (group, processor) order; None until a valid interval is available.
    pub cores: Vec<Option<f32>>,
    /// Kernel portion of each logical processor, in the order of `cores` and
    /// bounded by that processor's usage.
    pub core_kernel: Vec<Option<f32>>,
    #[serde(deserialize_with = "crate::serde_intern::flex_u32")]
    pub logical_cpus: u32,
    #[serde(deserialize_with = "crate::serde_intern::flex_u64")]
    pub mem_total: u64,
    #[serde(deserialize_with = "crate::serde_intern::flex_u64")]
    pub mem_used: u64,
    #[serde(deserialize_with = "crate::serde_intern::flex_u64")]
    pub mem_available: u64,
    #[serde(deserialize_with = "crate::serde_intern::flex_u64")]
    pub commit_used: u64,
    #[serde(deserialize_with = "crate::serde_intern::flex_u64")]
    pub commit_limit: u64,
    /// The highest commit charge since Windows started.
    #[serde(deserialize_with = "crate::serde_intern::flex_u64")]
    pub commit_peak: u64,
    #[serde(deserialize_with = "crate::serde_intern::flex_u64")]
    pub cached: u64,
    /// Disjoint memory lists; None when the native query is unavailable.
    pub memory_lists: Option<MemoryLists>,
    #[serde(deserialize_with = "crate::serde_intern::flex_u64")]
    pub kernel_paged: u64,
    #[serde(deserialize_with = "crate::serde_intern::flex_u64")]
    pub kernel_nonpaged: u64,
    /// The memory compression store; None when Windows reports none.
    pub memory_compression: Option<MemoryCompression>,
    /// All page files together; None when the native query is unavailable.
    pub page_file: Option<PageFileUsage>,
    #[serde(deserialize_with = "crate::serde_intern::flex_u32")]
    pub process_count: u32,
    #[serde(deserialize_with = "crate::serde_intern::flex_u32")]
    pub thread_count: u32,
    #[serde(deserialize_with = "crate::serde_intern::flex_u32")]
    pub handle_count: u32,
    #[serde(deserialize_with = "crate::serde_intern::flex_u64")]
    pub uptime_ms: u64,
    /// Aggregate process I/O, bytes per second.
    #[serde(deserialize_with = "crate::serde_intern::flex_u64")]
    pub io_read: u64,
    #[serde(deserialize_with = "crate::serde_intern::flex_u64")]
    pub io_write: u64,
    #[serde(deserialize_with = "crate::serde_intern::flex_u64")]
    pub io_other: u64,
}

impl SystemStats {
    /// Applies idle-cycle CPU usage, updates memory compression store sizing,
    /// and rolls up process-derived totals after process sampling finishes.
    pub(crate) fn finish_with_processes(
        &mut self,
        cycle_usage: Option<&CycleUsage>,
        compression: Option<CompressionStore>,
        processes: &[crate::process::ProcessRow],
    ) {
        if let Some(usage) = cycle_usage
            && usage.cores.len() == self.cores.len()
        {
            self.cpu = usage.total;
            self.cpu_kernel = self.cpu_kernel.min(self.cpu);
            for ((core, kernel), value) in self
                .cores
                .iter_mut()
                .zip(self.core_kernel.iter_mut())
                .zip(&usage.cores)
            {
                *core = Some(*value);
                *kernel = kernel.map(|kernel| kernel.min(*value));
            }
        }
        self.memory_compression = compression.map(|store| {
            let process = (store.pid != 0)
                .then(|| processes.iter().find(|p| p.pid == store.pid))
                .flatten();
            store.memory(process.map(|p| p.working_set))
        });
        self.process_count = processes.len() as u32;
        if self.thread_count == 0 {
            self.thread_count = processes.iter().map(|p| p.threads).sum();
        }
        if self.handle_count == 0 {
            self.handle_count = processes.iter().map(|p| p.handles).sum();
        }
        for p in processes {
            self.io_read += p.io_read;
            self.io_write += p.io_write;
            self.io_other += p.io_other;
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct MemoryLists {
    #[serde(deserialize_with = "crate::serde_intern::flex_u64")]
    pub modified: u64,
    #[serde(deserialize_with = "crate::serde_intern::flex_u64")]
    pub standby: u64,
    /// Free and zeroed pages can both be immediately reused.
    #[serde(deserialize_with = "crate::serde_intern::flex_u64")]
    pub free: u64,
}

#[cfg(windows)]
impl MemoryLists {
    fn from_native(
        lists: &crate::nt::SystemMemoryListInformation,
        page: u64,
        total: u64,
    ) -> Option<Self> {
        if page == 0 || total == 0 {
            return None;
        }
        let modified = (lists.modified_page_count as u64).checked_mul(page)?;
        let standby = lists
            .page_count_by_priority
            .iter()
            .try_fold(0_u64, |sum, count| sum.checked_add(*count as u64))?
            .checked_mul(page)?;
        let free = (lists.free_page_count as u64)
            .checked_add(lists.zero_page_count as u64)?
            .checked_mul(page)?;
        (modified.checked_add(standby)?.checked_add(free)? <= total).then_some(Self {
            modified,
            standby,
            free,
        })
    }
}

/// Compressed memory, as Task Manager's "In use (Compressed)" counts it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct MemoryCompression {
    /// Physical memory holding compressed pages: the Memory Compression
    /// process's working set, part of the memory in use.
    pub resident: u64,
    /// Estimated uncompressed size of the data in `resident`.
    pub stored: u64,
}

/// The compression store's reply to `MemCompressionInfoRequest`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CompressionStore {
    pub pid: u32,
    pub working_set: u64,
    pub data: u64,
    pub compressed: u64,
}

impl CompressionStore {
    /// `process_working_set` is the store process's working set from the
    /// process list, which unlike the reply's 32-bit field does not wrap.
    pub fn memory(&self, process_working_set: Option<u64>) -> MemoryCompression {
        let resident = process_working_set.unwrap_or(self.working_set);
        // The store's pages are not all resident; the data they hold is
        // estimated at the store's compression ratio, as Task Manager does.
        let stored = if self.compressed == 0 {
            0
        } else {
            (self.data as u128 * resident as u128 / self.compressed as u128).min(self.data as u128)
                as u64
        };
        MemoryCompression { resident, stored }
    }
}

/// The page files together, as "Currently allocated" in the system's Virtual
/// Memory dialog totals them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PageFileUsage {
    /// As the dialog's "Currently allocated", which can be less than
    /// pagefile.sys takes on disk. Windows grows a page file toward its
    /// maximum size when committed memory nears the commit limit.
    #[serde(deserialize_with = "crate::serde_intern::flex_u64")]
    pub size: u64,
    /// The part holding paged-out memory.
    #[serde(deserialize_with = "crate::serde_intern::flex_u64")]
    pub in_use: u64,
    /// The most each page file has held since Windows started, summed: with
    /// one page file, as most systems have, its own peak.
    #[serde(deserialize_with = "crate::serde_intern::flex_u64")]
    pub peak: u64,
}

#[cfg(windows)]
impl PageFileUsage {
    /// Totals a `SystemPageFileInformation` reply: one record per page file,
    /// chained by their offsets. An empty reply means there is no page file.
    fn from_records(reply: &[u8], page: u64) -> Option<Self> {
        if page == 0 {
            return None;
        }
        let mut usage = Self::default();
        if reply.is_empty() {
            return Some(usage);
        }
        // An offset past the end leaves the total unknown, as a cut-off record does.
        let mut offset = 0_usize;
        loop {
            let end = offset.checked_add(crate::nt::SYSTEM_PAGE_FILE_RECORD)?;
            let record = reply.get(offset..end)?;
            let field = |at: usize| {
                u64::from(u32::from_ne_bytes([
                    record[at],
                    record[at + 1],
                    record[at + 2],
                    record[at + 3],
                ]))
            };
            usage.size = usage.size.checked_add(field(4).checked_mul(page)?)?;
            usage.in_use = usage.in_use.checked_add(field(8).checked_mul(page)?)?;
            usage.peak = usage.peak.checked_add(field(12).checked_mul(page)?)?;
            match field(0) {
                0 => break,
                next => offset = offset.checked_add(next as usize)?,
            }
        }
        Some(usage)
    }
}

/// Queries the memory compression store; about 6 µs with standard rights.
#[cfg(windows)]
mod native {
    use std::mem::size_of;

    use windows::Wdk::System::SystemInformation::NtQuerySystemInformation;
    use windows::Wdk::System::SystemInformation::SystemProcessorPerformanceInformation as SPPI_CLASS;
    use windows::Win32::System::ProcessStatus::{GetPerformanceInfo, PERFORMANCE_INFORMATION};
    use windows::Win32::System::SystemInformation::{
        GetSystemInfo, GetTickCount64, GlobalMemoryStatusEx, MEMORYSTATUSEX, SYSTEM_INFO,
    };
    use windows::Win32::System::Threading::{
        ALL_PROCESSOR_GROUPS, GetActiveProcessorCount, GetActiveProcessorGroupCount,
    };

    use super::{CompressionStore, MemoryLists, PageFileUsage, SystemStats};
    use crate::cpu::{IdleTimes, PROCESSOR_IDLE};
    pub(super) use crate::nt::SystemProcessorPerformanceInformation as Times;

    pub(crate) fn compression_store() -> Option<CompressionStore> {
        use crate::nt::*;
        let mut reply = StoreCompressionInformation {
            version: STORE_COMPRESSION_INFORMATION_VERSION,
            ..Default::default()
        };
        let mut request = SystemStoreInformation {
            version: SYSTEM_STORE_INFORMATION_VERSION,
            command: MEM_COMPRESSION_INFO_REQUEST,
            data: (&mut reply as *mut StoreCompressionInformation).cast(),
            length: size_of_val(&reply) as u32,
        };
        let status = unsafe {
            NtQuerySystemInformation(
                SYSTEM_STORE_INFORMATION,
                (&mut request as *mut SystemStoreInformation).cast(),
                size_of_val(&request) as u32,
                &mut 0,
            )
        };
        status.is_ok().then_some(CompressionStore {
            pid: reply.pid,
            working_set: reply.working_set as u64,
            data: reply.total_data_compressed as u64,
            compressed: reply.total_compressed_size as u64,
        })
    }

    /// Commit and kernel pools, in pages; tens of microseconds.
    pub(super) fn memory_counters() -> Option<crate::nt::SystemPerformanceInformation> {
        let mut memory: crate::nt::SystemPerformanceInformation = unsafe { std::mem::zeroed() };
        let size = size_of_val(&memory) as u32;
        let status = unsafe {
            NtQuerySystemInformation(
                crate::nt::SYSTEM_PERFORMANCE_INFORMATION,
                (&raw mut memory).cast(),
                size,
                std::ptr::null_mut(),
            )
        };
        status.is_ok().then_some(memory)
    }

    /// Takes longer than a whole process query, and longer still with more
    /// processes: only for what no other reading of the sample gives.
    pub(super) fn performance_info() -> Option<PERFORMANCE_INFORMATION> {
        let mut info = PERFORMANCE_INFORMATION {
            cb: size_of::<PERFORMANCE_INFORMATION>() as u32,
            ..Default::default()
        };
        unsafe { GetPerformanceInfo(&mut info, info.cb) }
            .is_ok()
            .then_some(info)
    }

    /// Threads and handles of the whole system.
    pub(crate) fn thread_and_handle_counts() -> Option<(u32, u32)> {
        performance_info().map(|info| (info.ThreadCount, info.HandleCount))
    }

    fn memory_lists(page: u64, total: u64) -> Option<MemoryLists> {
        let mut lists = crate::nt::SystemMemoryListInformation::default();
        let mut returned = 0;
        let status = unsafe {
            NtQuerySystemInformation(
                crate::nt::SYSTEM_MEMORY_LIST_INFORMATION,
                (&mut lists as *mut crate::nt::SystemMemoryListInformation).cast(),
                size_of_val(&lists) as u32,
                &mut returned,
            )
        };
        if status.is_err() || returned as usize != size_of_val(&lists) {
            return None;
        }
        MemoryLists::from_native(&lists, page, total)
    }

    /// All page files; well under a microsecond with standard rights.
    pub(super) fn page_files(page: u64) -> Option<PageFileUsage> {
        // Up to 16 page files, each a 32-byte record followed by its name.
        #[repr(align(8))]
        struct Reply([u8; 8192]);
        let mut reply = Reply([0; 8192]);
        let mut returned = 0;
        let status = unsafe {
            NtQuerySystemInformation(
                crate::nt::SYSTEM_PAGE_FILE_INFORMATION,
                reply.0.as_mut_ptr().cast(),
                reply.0.len() as u32,
                &mut returned,
            )
        };
        if status.is_err() {
            return None;
        }
        PageFileUsage::from_records(reply.0.get(..returned as usize)?, page)
    }

    type Address = (u16, u8);
    type Readings = Vec<(Address, Option<CpuReading>)>;

    #[derive(Clone, Copy)]
    pub(super) struct CpuReading {
        pub(super) times: Times,
        pub(super) idle: Option<i64>,
    }

    #[derive(Clone, Copy)]
    pub(super) struct CpuInterval {
        idle: i64,
        kernel: i64,
        total: i64,
        precise: bool,
    }

    #[derive(Default)]
    pub(crate) struct SystemTracker {
        pub(super) logical_cpus: u32,
        pub(super) previous: Vec<(Address, CpuReading)>,
        pub(super) scratch: Vec<(Address, CpuReading)>,
        pub(super) readings: Readings,
        pub(super) precise_idle_fraction: Option<f64>,
    }

    impl SystemTracker {
        pub fn new() -> Self {
            let mut tracker = Self {
                logical_cpus: unsafe { GetActiveProcessorCount(ALL_PROCESSOR_GROUPS) }.max(1),
                ..Default::default()
            };
            read_cores_into(&mut tracker.readings);
            let mut initial = std::mem::take(&mut tracker.readings);
            tracker.update_cpu_slice(&initial);
            initial.clear();
            tracker.readings = initial;
            tracker
        }

        pub fn logical_cpus(&self) -> u32 {
            self.logical_cpus
        }

        pub fn precise_idle_fraction(&self) -> Option<f64> {
            self.precise_idle_fraction
        }

        #[cfg(test)]
        pub(super) fn update_cpu(&mut self, readings: Readings) -> SystemStats {
            self.update_cpu_slice(&readings)
        }

        fn update_cpu_slice(&mut self, readings: &[(Address, Option<CpuReading>)]) -> SystemStats {
            let mut stats = SystemStats {
                cores: Vec::with_capacity(readings.len()),
                core_kernel: Vec::with_capacity(readings.len()),
                ..Default::default()
            };
            self.scratch.clear();
            self.scratch.reserve(readings.len());
            let (mut idle, mut kernel, mut total) = (0_u128, 0_u128, 0_u128);
            let mut complete = !readings.is_empty();
            let mut precise = complete;
            self.precise_idle_fraction = None;
            let mut cursor = 0usize;
            for &(address, now) in readings {
                while cursor < self.previous.len() && self.previous[cursor].0 < address {
                    cursor += 1;
                }
                let prev = if cursor < self.previous.len() && self.previous[cursor].0 == address {
                    Some(self.previous[cursor].1)
                } else {
                    self.previous
                        .binary_search_by_key(&address, |&(a, _)| a)
                        .ok()
                        .map(|idx| self.previous[idx].1)
                };
                let delta = now.zip(prev).and_then(|(n, p)| interval(n, p));
                let core = delta.map(|d| usage(d.idle as u128, d.total as u128));
                stats.cores.push(core);
                stats.core_kernel.push(
                    delta
                        .zip(core)
                        .map(|(d, core)| kernel_share(d.kernel as u128, d.total as u128, core)),
                );
                if let Some(d) = delta {
                    idle += d.idle as u128;
                    kernel += d.kernel as u128;
                    total += d.total as u128;
                    precise &= d.precise;
                } else {
                    complete = false;
                }
                if let Some(now) = now {
                    self.scratch.push((address, now));
                }
            }
            if !self.scratch.is_sorted_by_key(|&(a, _)| a) {
                self.scratch.sort_unstable_by_key(|&(a, _)| a);
                self.scratch.dedup_by_key(|&mut (a, _)| a);
            }
            if complete && total > 0 {
                self.precise_idle_fraction =
                    precise.then_some((idle as f64 / total as f64).clamp(0., 1.));
                // Weight groups by elapsed processor time, not by their CPU count or percentage.
                stats.cpu = usage(idle, total);
                // The independent idle counter cannot recover the missing user/kernel
                // split. Keep the observed kernel time; do not label missed user work
                // as kernel work by subtracting the new idle value from KernelTime.
                stats.cpu_kernel = kernel_share(kernel, total, stats.cpu);
            }
            std::mem::swap(&mut self.previous, &mut self.scratch);
            self.logical_cpus = stats.cores.len() as u32;
            stats.logical_cpus = self.logical_cpus;
            stats
        }

        /// Samples CPU and memory. Process aggregates are filled in by the caller.
        pub fn sample(&mut self) -> SystemStats {
            read_cores_into(&mut self.readings);
            let mut readings = std::mem::take(&mut self.readings);
            let mut s = self.update_cpu_slice(&readings);
            readings.clear();
            self.readings = readings;

            unsafe {
                let mut ms = MEMORYSTATUSEX {
                    dwLength: size_of::<MEMORYSTATUSEX>() as u32,
                    ..Default::default()
                };
                if GlobalMemoryStatusEx(&mut ms).is_ok() {
                    s.mem_total = ms.ullTotalPhys;
                    s.mem_available = ms.ullAvailPhys;
                    s.mem_used = ms.ullTotalPhys.saturating_sub(ms.ullAvailPhys);
                }
                let mut info = SYSTEM_INFO::default();
                GetSystemInfo(&mut info);
                let page = u64::from(info.dwPageSize);
                if let Some(memory) = memory_counters() {
                    s.commit_used = u64::from(memory.committed) * page;
                    s.commit_limit = u64::from(memory.commit_limit) * page;
                    s.commit_peak = u64::from(memory.commit_peak) * page;
                    s.page_file = page_files(page);
                    s.memory_lists = memory_lists(page, s.mem_total);
                    s.cached = match s.memory_lists {
                        // Cached memory includes modified pages, while available
                        // memory includes only standby, free and zeroed pages.
                        Some(lists) => lists.standby.saturating_add(lists.modified),
                        None => performance_info().map_or(0, |pi| {
                            // Kept so that the collector need not ask again.
                            s.thread_count = pi.ThreadCount;
                            s.handle_count = pi.HandleCount;
                            (pi.SystemCache as u64).saturating_mul(page)
                        }),
                    };
                    s.kernel_paged = u64::from(memory.paged_pool) * page;
                    s.kernel_nonpaged = u64::from(memory.nonpaged_pool) * page;
                }
                s.uptime_ms = GetTickCount64();
            }
            s
        }
    }

    fn read_group_stack(group: u16, count: usize, out: &mut [CpuReading; 64]) -> bool {
        if !(1..=64).contains(&count) {
            return false;
        }
        let mut idle = [IdleTimes::default(); 64];
        let mut times = [Times::default(); 64];
        // Query back to back: both are cumulative 100 ns counters, but the legacy
        // IdleTime can include short bursts of real work on supported Windows builds.
        let has_idle = unsafe { crate::cpu::read_group(PROCESSOR_IDLE, group, &mut idle[..count]) };
        if !unsafe { crate::cpu::read_group(SPPI_CLASS, group, &mut times[..count]) } {
            return false;
        }
        for i in 0..count {
            out[i] = CpuReading {
                times: times[i],
                idle: has_idle.then_some(idle[i].idle),
            };
        }
        true
    }

    #[cfg(test)]
    pub(super) fn read_group(group: u16, count: usize) -> Option<Vec<CpuReading>> {
        let mut buf = [CpuReading {
            times: Times::default(),
            idle: None,
        }; 64];
        read_group_stack(group, count, &mut buf).then(|| buf[..count].to_vec())
    }

    fn read_cores_into(readings: &mut Readings) {
        readings.clear();
        let mut group_buf = [CpuReading {
            times: Times::default(),
            idle: None,
        }; 64];
        for group in 0..unsafe { GetActiveProcessorGroupCount() } {
            let count = unsafe { GetActiveProcessorCount(group) }.min(64) as usize;
            let ok = read_group_stack(group, count, &mut group_buf);
            readings.reserve(count);
            for (processor, &reading) in group_buf[..count].iter().enumerate() {
                readings.push(((group, processor as u8), ok.then_some(reading)));
            }
        }
    }

    #[cfg(test)]
    pub(super) fn read_cores() -> Readings {
        let mut readings = Vec::new();
        read_cores_into(&mut readings);
        readings
    }

    pub(super) fn interval(now: CpuReading, prev: CpuReading) -> Option<CpuInterval> {
        let legacy_idle = now.times.idle_time.checked_sub(prev.times.idle_time)?;
        let kernel = now.times.kernel_time.checked_sub(prev.times.kernel_time)?;
        let user = now.times.user_time.checked_sub(prev.times.user_time)?;
        let total = kernel.checked_add(user)?;
        if legacy_idle < 0 || kernel < legacy_idle || user < 0 || total <= 0 {
            return None;
        }
        let (idle, precise) = match (now.idle, prev.idle) {
            (Some(n), Some(p)) if n >= 0 && p >= 0 => {
                let delta = n.checked_sub(p)?;
                // Some systems return a successful query with a frozen counter.
                // Fall back only when legacy time confirms that this CPU was idle;
                // zero from both sources is valid on a continuously busy CPU.
                if delta == 0 && legacy_idle > 0 {
                    (legacy_idle, false)
                } else {
                    (delta, true)
                }
            }
            (Some(n), _) | (_, Some(n)) if n < 0 => return None,
            // Use a pair from one source, including during recovery from a failed query.
            _ => (legacy_idle, false),
        };
        (idle >= 0).then_some(CpuInterval {
            idle,
            kernel: kernel - legacy_idle,
            total,
            precise,
        })
    }

    fn usage(idle: u128, total: u128) -> f32 {
        // The total time is tick-quantized, while the independent idle counter is
        // precise. Small boundary skew can put idle just above total on an idle CPU.
        (total.saturating_sub(idle) as f64 / total as f64 * 100.) as f32
    }

    /// The kernel part of an interval, on the scale of the usage it belongs to.
    /// Usage comes from the precise idle counter where there is one, while the
    /// kernel time is the legacy counters' and can exceed it over a short
    /// interval: the part never reads above the whole.
    fn kernel_share(kernel: u128, total: u128, usage: f32) -> f32 {
        ((kernel as f64 / total as f64 * 100.) as f32).min(usage)
    }
}

#[cfg(windows)]
pub(crate) use native::{SystemTracker, compression_store, thread_and_handle_counts};

#[cfg(all(test, windows))]
mod tests {
    use super::native::*;
    use super::*;
    use windows::Win32::System::Threading::{ALL_PROCESSOR_GROUPS, GetActiveProcessorCount};

    #[test]
    fn memory_lists_are_disjoint_and_pagefile_modified_pages_are_not_counted_twice() {
        let lists = crate::nt::SystemMemoryListInformation {
            zero_page_count: 20,
            free_page_count: 10,
            modified_page_count: 5,
            modified_no_write_page_count: 1,
            page_count_by_priority: [1, 2, 3, 4, 5, 6, 7, 8],
            modified_page_count_page_file: 4,
            ..Default::default()
        };
        let value = MemoryLists::from_native(&lists, 4096, 100 * 4096).unwrap();
        assert_eq!(
            value,
            MemoryLists {
                modified: 5 * 4096,
                standby: 36 * 4096,
                free: 30 * 4096
            }
        );
    }

    #[test]
    fn incomplete_or_overflowing_memory_lists_are_not_presented_as_real_values() {
        let mut lists = crate::nt::SystemMemoryListInformation::default();
        assert!(MemoryLists::from_native(&lists, 0, 4096).is_none());
        assert!(MemoryLists::from_native(&lists, 4096, 0).is_none());
        lists.modified_page_count = 2;
        assert!(MemoryLists::from_native(&lists, 4096, 4096).is_none());
        lists.modified_page_count = usize::MAX;
        assert!(MemoryLists::from_native(&lists, 4096, u64::MAX).is_none());
        lists.modified_page_count = 0;
        lists.page_count_by_priority = [usize::MAX; 8];
        assert!(MemoryLists::from_native(&lists, 4096, u64::MAX).is_none());
    }

    #[test]
    fn compressed_data_is_estimated_for_the_resident_part_of_the_store() {
        const GIB: u64 = 1 << 30;
        let store = CompressionStore {
            pid: 3972,
            working_set: 3 * GIB,
            data: 12 * GIB,
            compressed: 4 * GIB,
        };
        // The process list's working set wins over the 32-bit reply field.
        assert_eq!(
            store.memory(Some(6 * GIB)),
            MemoryCompression {
                resident: 6 * GIB,
                stored: 12 * GIB,
            }
        );
        assert_eq!(
            store.memory(None),
            MemoryCompression {
                resident: 3 * GIB,
                stored: 9 * GIB,
            }
        );
        let empty = CompressionStore {
            compressed: 0,
            data: 0,
            ..store
        };
        assert_eq!(empty.memory(None).stored, 0);
    }

    #[test]
    fn compression_store_reply_is_consistent() {
        // Windows 10 and later report the store unless compression is off.
        if let Some(store) = compression_store() {
            assert!(store.data >= store.compressed || store.compressed == 0);
        }
    }

    #[test]
    fn page_files_are_totalled_and_an_empty_reply_is_no_page_file() {
        let record = |next: usize, size: u32, in_use: u32, peak: u32| {
            let mut bytes = vec![0_u8; crate::nt::SYSTEM_PAGE_FILE_RECORD];
            bytes[..4].copy_from_slice(&(next as u32).to_ne_bytes());
            bytes[4..8].copy_from_slice(&size.to_ne_bytes());
            bytes[8..12].copy_from_slice(&in_use.to_ne_bytes());
            bytes[12..16].copy_from_slice(&peak.to_ne_bytes());
            bytes
        };
        // Two page files, the first followed by its 40-byte name.
        let mut reply = record(crate::nt::SYSTEM_PAGE_FILE_RECORD + 40, 1_000, 30, 90);
        reply.extend([0_u8; 40]);
        reply.extend(record(0, 256, 2, 5));
        assert_eq!(
            PageFileUsage::from_records(&reply, 4096),
            Some(PageFileUsage {
                size: 1_256 * 4096,
                in_use: 32 * 4096,
                peak: 95 * 4096
            })
        );
        assert_eq!(
            PageFileUsage::from_records(&[], 4096),
            Some(PageFileUsage::default())
        );
        // A cut-off record leaves the total unknown rather than too small, and
        // so does an offset past the last record.
        assert_eq!(PageFileUsage::from_records(&reply[..20], 4096), None);
        let dangling = record(crate::nt::SYSTEM_PAGE_FILE_RECORD, 1_000, 30, 90);
        assert_eq!(PageFileUsage::from_records(&dangling, 4096), None);
    }

    #[test]
    fn memory_counters_equal_those_windows_reports() {
        let read = || {
            let memory = memory_counters().unwrap();
            [
                memory.committed,
                memory.commit_limit,
                memory.commit_peak,
                memory.paged_pool,
                memory.nonpaged_pool,
            ]
            .map(|pages| pages as usize)
        };
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        let mut equal = [false; 5];
        // The counters move meanwhile: each must equal the reading right
        // before or after at least once.
        while equal != [true; 5] {
            let before = read();
            let info = performance_info().unwrap();
            let after = read();
            let reported = [
                info.CommitTotal,
                info.CommitLimit,
                info.CommitPeak,
                info.KernelPaged,
                info.KernelNonpaged,
            ];
            for (i, equal) in equal.iter_mut().enumerate() {
                *equal |= reported[i] == before[i] || reported[i] == after[i];
            }
            assert!(
                std::time::Instant::now() < deadline,
                "read {before:?} and {after:?}, reported {reported:?}"
            );
        }
    }

    #[test]
    fn page_file_query_works_with_standard_rights() {
        // A restricted environment may refuse the query.
        if let Some(usage) = page_files(4096) {
            assert!(usage.in_use <= usage.size);
            assert!(usage.in_use <= usage.peak);
        }
    }
    fn times(idle: i64, kernel: i64, user: i64) -> CpuReading {
        CpuReading {
            times: Times {
                idle_time: idle,
                kernel_time: kernel,
                user_time: user,
                ..Default::default()
            },
            idle: None,
        }
    }
    fn precise(legacy_idle: i64, kernel: i64, user: i64, idle: i64) -> CpuReading {
        CpuReading {
            idle: Some(idle),
            ..times(legacy_idle, kernel, user)
        }
    }

    #[test]
    fn cycle_usage_replaces_the_time_counters_and_bounds_their_kernel_time() {
        let mut stats = SystemStats {
            cpu: 50.,
            cpu_kernel: 30.,
            cores: vec![Some(60.), None],
            core_kernel: vec![Some(40.), None],
            ..Default::default()
        };
        stats.finish_with_processes(
            Some(&crate::cpu::CycleUsage {
                total: 20.,
                cores: vec![35., 5.],
            }),
            None,
            &[],
        );
        assert_eq!(stats.cpu, 20.);
        assert_eq!(stats.cpu_kernel, 20.);
        assert_eq!(stats.cores, [Some(35.), Some(5.)]);
        assert_eq!(stats.core_kernel, [Some(35.), None]);
        // Another set of processors is left alone.
        stats.finish_with_processes(
            Some(&crate::cpu::CycleUsage {
                total: 90.,
                cores: vec![90.],
            }),
            None,
            &[],
        );
        assert_eq!(stats.cpu, 20.);
    }

    #[test]
    fn short_bursts_are_not_idle_and_are_not_invented_kernel_time() {
        let mut tracker = SystemTracker {
            logical_cpus: 4,
            ..Default::default()
        };
        tracker.update_cpu(
            (0..4)
                .map(|p| ((0, p), Some(precise(0, 0, 0, 0))))
                .collect(),
        );
        // One-second native readings from the reproduction: the legacy source
        // reports complete idleness on the two processors doing short bursts.
        let idle = [10_000_000, 10_000_000, 6_669_211, 6_875_819];
        let result = tracker.update_cpu(
            idle.into_iter()
                .enumerate()
                .map(|(p, idle)| ((0, p as u8), Some(precise(10_000_000, 10_000_000, 0, idle))))
                .collect(),
        );
        assert!((result.cpu - 16.137425).abs() < 0.00001);
        assert!((result.cores[2].unwrap() - 33.30789).abs() < 0.00001);
        assert!((result.cores[3].unwrap() - 31.24181).abs() < 0.00001);
        assert_eq!(result.cpu_kernel, 0.);
    }

    #[test]
    fn frozen_independent_idle_falls_back_on_all_sixteen_processors() {
        for frozen in [0, 123_456_789] {
            let mut tracker = SystemTracker {
                logical_cpus: 16,
                ..Default::default()
            };
            let readings = |step: i64| {
                (0..16)
                    .map(|p| {
                        (
                            (0, p),
                            Some(precise(
                                step * 8_000_000,
                                step * 9_000_000,
                                step * 1_000_000,
                                frozen,
                            )),
                        )
                    })
                    .collect()
            };
            tracker.update_cpu(readings(0));
            for step in 1..=5 {
                let result = tracker.update_cpu(readings(step));
                assert_eq!(result.cores, [Some(20.); 16]);
                assert_eq!(result.cpu, 20.);
                assert_eq!(result.cpu_kernel, 10.);
                assert_eq!(tracker.precise_idle_fraction(), None);
            }
        }
    }

    #[test]
    fn frozen_idle_fallback_is_per_processor_and_recovers_with_paired_readings() {
        let mut tracker = SystemTracker {
            logical_cpus: 2,
            ..Default::default()
        };
        tracker.update_cpu(vec![
            ((0, 0), Some(precise(0, 0, 0, 1000))),
            ((1, 0), Some(precise(0, 0, 0, 2000))),
        ]);
        let result = tracker.update_cpu(vec![
            ((0, 0), Some(precise(80, 90, 10, 1000))),
            ((1, 0), Some(precise(200, 200, 0, 2100))),
        ]);
        assert_eq!(result.cores, [Some(20.), Some(50.)]);
        assert_eq!(result.cpu, 40.);
        // A mixed-source aggregate must not validate the process cycle clock.
        assert_eq!(tracker.precise_idle_fraction(), None);

        let result = tracker.update_cpu(vec![
            ((0, 0), Some(precise(160, 180, 20, 1040))),
            ((1, 0), Some(precise(400, 400, 0, 2200))),
        ]);
        assert_eq!(result.cores, [Some(60.), Some(50.)]);
        assert!((result.cpu - 160. / 3.).abs() < 0.00001);
        assert_eq!(tracker.precise_idle_fraction(), Some(140. / 300.));
    }

    #[test]
    fn zero_idle_delta_on_a_busy_processor_is_still_valid() {
        let mut tracker = SystemTracker {
            logical_cpus: 1,
            ..Default::default()
        };
        tracker.update_cpu(vec![((0, 0), Some(precise(100, 200, 300, 1000)))]);
        let result = tracker.update_cpu(vec![((0, 0), Some(precise(100, 240, 360, 1000)))]);
        assert_eq!(result.cores, [Some(100.)]);
        assert_eq!(result.core_kernel, [Some(40.)]);
        assert_eq!(result.cpu, 100.);
        assert_eq!(result.cpu_kernel, 40.);
        assert_eq!(tracker.precise_idle_fraction(), Some(0.));
    }

    #[test]
    fn kernel_time_is_reported_per_processor_and_never_above_its_usage() {
        let mut tracker = SystemTracker {
            logical_cpus: 3,
            ..Default::default()
        };
        tracker.update_cpu(vec![
            ((0, 0), Some(precise(0, 0, 0, 0))),
            ((0, 1), Some(precise(0, 0, 0, 0))),
            ((0, 2), Some(precise(0, 0, 0, 0))),
        ]);
        let result = tracker.update_cpu(vec![
            // Half busy, three fifths of that in the kernel.
            ((0, 0), Some(precise(500, 800, 200, 500))),
            // The legacy counters put 60% in the kernel, while the precise
            // idle counter leaves only 20% busy.
            ((0, 1), Some(precise(100, 700, 300, 800))),
            ((0, 2), None),
        ]);
        assert_eq!(result.cores, [Some(50.), Some(20.), None]);
        assert_eq!(result.core_kernel, [Some(30.), Some(20.), None]);
        assert_eq!(result.core_kernel.len(), result.cores.len());
        for (kernel, core) in result.core_kernel.iter().zip(&result.cores) {
            assert!(kernel.unwrap_or(0.) <= core.unwrap_or(0.));
        }
    }

    #[test]
    #[ignore = "samples live native CPU counters for three seconds"]
    fn live_frozen_idle_uses_legacy_counters() {
        let mut frozen = SystemTracker::new();
        let mut legacy = SystemTracker::new();
        for step in 0..=3 {
            if step > 0 {
                std::thread::sleep(std::time::Duration::from_secs(1));
            }
            let readings = read_cores();
            let expected = legacy.update_cpu(
                readings
                    .iter()
                    .map(|&(a, r)| (a, r.map(|r| CpuReading { idle: None, ..r })))
                    .collect(),
            );
            let actual = frozen.update_cpu(
                readings
                    .into_iter()
                    .map(|(a, r)| {
                        (
                            a,
                            r.map(|r| CpuReading {
                                idle: Some(123456),
                                ..r
                            }),
                        )
                    })
                    .collect(),
            );
            if step > 0 {
                println!(
                    "sample {step}: frozen={:.2}% legacy={:.2}% cores={} elevated={}",
                    actual.cpu,
                    expected.cpu,
                    actual.cores.len(),
                    crate::privilege::is_elevated()
                );
                assert!(actual.cores.iter().all(Option::is_some));
                assert_eq!(actual.cores, expected.cores);
                assert_eq!(actual.core_kernel, expected.core_kernel);
                assert_eq!(actual.cpu, expected.cpu);
                assert_eq!(actual.cpu_kernel, expected.cpu_kernel);
                assert_eq!(
                    frozen.precise_idle_fraction(),
                    (expected.cpu == 100.).then_some(0.)
                );
            }
        }
    }

    #[test]
    fn idle_query_recovery_does_not_mix_counter_origins_and_resets_reprime() {
        let mut tracker = SystemTracker {
            logical_cpus: 1,
            ..Default::default()
        };
        let sample = |tracker: &mut SystemTracker, r| tracker.update_cpu(vec![((0, 0), Some(r))]);
        sample(&mut tracker, precise(100, 100, 0, 1000));
        assert_eq!(sample(&mut tracker, times(150, 200, 0)).cpu, 50.);
        assert_eq!(sample(&mut tracker, precise(200, 300, 0, 1200)).cpu, 50.);
        assert_eq!(sample(&mut tracker, precise(250, 400, 0, 1225)).cpu, 75.);
        assert_eq!(sample(&mut tracker, precise(300, 500, 0, 10)).cores, [None]);
        assert_eq!(sample(&mut tracker, precise(350, 600, 0, 60)).cpu, 50.);
    }

    #[test]
    fn quantized_total_is_clamped_per_core_but_summed_before_clamping() {
        let mut tracker = SystemTracker {
            logical_cpus: 2,
            ..Default::default()
        };
        tracker.update_cpu(vec![
            ((0, 0), Some(precise(0, 0, 0, 0))),
            ((1, 0), Some(precise(0, 0, 0, 0))),
        ]);
        let result = tracker.update_cpu(vec![
            ((0, 0), Some(precise(100, 100, 0, 101))),
            ((1, 0), Some(precise(100, 100, 0, 99))),
        ]);
        assert_eq!(result.cores, [Some(0.), Some(1.)]);
        assert_eq!(result.cpu, 0.);
        assert!(interval(precise(100, 100, 0, -1), precise(0, 0, 0, 0)).is_none());
        assert!(interval(precise(0, i64::MAX, 1, 0), precise(0, 0, 0, 0)).is_none());
    }
    #[test]
    fn unequal_groups_are_dense_and_totals_are_time_weighted() {
        let mut tracker = SystemTracker {
            logical_cpus: 80,
            ..Default::default()
        };
        let addresses: Vec<_> = (0..48)
            .map(|p| (0, p))
            .chain((0..32).map(|p| (1, p)))
            .collect();
        tracker.update_cpu(
            addresses
                .iter()
                .map(|&a| (a, Some(times(0, 0, 0))))
                .collect(),
        );
        let result = tracker.update_cpu(
            addresses
                .iter()
                .map(|&a| {
                    (
                        a,
                        Some(if a.0 == 0 {
                            times(100, 100, 0)
                        } else {
                            times(0, 50, 150)
                        }),
                    )
                })
                .collect(),
        );
        assert_eq!(result.cores.len(), 80);
        assert_eq!(result.cores[47], Some(0.));
        assert_eq!(result.cores[48], Some(100.));
        assert_eq!(result.core_kernel[47], Some(0.));
        assert_eq!(result.core_kernel[48], Some(25.));
        assert!((result.cpu - 400. / 7.).abs() < 0.001);
        assert!((result.cpu_kernel - 100. / 7.).abs() < 0.001);
    }
    #[test]
    fn missing_group_and_counter_reset_do_not_shift_or_reuse_baselines() {
        let mut tracker = SystemTracker {
            logical_cpus: 2,
            ..Default::default()
        };
        tracker.update_cpu(vec![
            ((0, 0), Some(times(0, 0, 0))),
            ((1, 0), Some(times(0, 0, 0))),
        ]);
        let result = tracker.update_cpu(vec![((0, 0), None), ((1, 0), Some(times(0, 10, 10)))]);
        assert_eq!(result.cores, [None, Some(100.)]);
        assert_eq!(result.core_kernel, [None, Some(50.)]);
        let result = tracker.update_cpu(vec![
            ((0, 0), Some(times(0, 20, 20))),
            ((1, 0), Some(times(0, 0, 0))),
            ((1, 1), Some(times(0, 20, 20))),
        ]);
        assert_eq!(result.cores, [None, None, None]);
    }
    #[test]
    fn native_query_covers_all_local_processors_and_rejects_invalid_group() {
        let readings = read_cores();
        assert_eq!(
            readings.len(),
            unsafe { GetActiveProcessorCount(ALL_PROCESSOR_GROUPS) } as usize
        );
        assert!(
            readings
                .iter()
                .all(|(_, value)| value.is_some_and(|v| v.idle.is_some()))
        );
        assert!(read_group(u16::MAX, 1).is_none());
    }
}
