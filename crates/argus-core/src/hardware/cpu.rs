//! Processor identity and topology (clock speeds are in sensors.rs).

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
#[cfg(windows)]
use windows::Win32::System::Power::{
    PROCESSOR_POWER_INFORMATION, PowerInformationInternal, ProcessorInformation,
    ProcessorInformationEx,
};
#[cfg(windows)]
use windows::Win32::System::SystemInformation::{
    CACHE_RELATIONSHIP, GROUP_AFFINITY, GetLogicalProcessorInformationEx, NUMA_NODE_RELATIONSHIP,
    PROCESSOR_RELATIONSHIP, RelationAll, RelationCache, RelationNumaNode, RelationNumaNodeEx,
    RelationProcessorCore, RelationProcessorPackage, SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX,
};
#[cfg(windows)]
use windows::Win32::System::Threading::{
    ALL_PROCESSOR_GROUPS, GetActiveProcessorCount, GetActiveProcessorGroupCount,
    IsProcessorFeaturePresent, PF_VIRT_FIRMWARE_ENABLED,
};
#[cfg(windows)]
use windows::core::{PCWSTR, w};

#[cfg(windows)]
use super::registry::reg_string;
#[cfg(windows)]
use crate::nt::NtPowerInformation;
#[cfg(windows)]
use crate::util::AlignedBuf;

mod caches;
#[cfg(any(windows, test))]
mod packages;
pub use caches::L3Cache;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CpuInfo {
    /// Empty when the registry does not say.
    pub name: String,
    pub vendor: String,
    pub family: u32,
    pub model: u32,
    pub stepping: u32,
    pub instructions: Vec<&'static str>,
    pub microcode: Option<u32>,
    pub base_mhz: u32,
    pub base_source: Option<&'static str>,
    #[serde(skip)]
    pub(crate) hybrid: bool,
    pub sockets: u32,
    /// Zero-based package of each physical core, in first-processor order.
    /// Empty on single-socket systems or when Windows supplied a partial map.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub core_sockets: Vec<u16>,
    pub cores: u32,
    /// Physical performance cores when more than one core type is present.
    pub performance_cores: u32,
    /// Physical efficiency cores, excluding the low-power ones, on hybrid CPUs.
    pub efficiency_cores: u32,
    /// Intel LP E-cores (`core_kinds`).
    pub low_power_cores: u32,
    pub logical: u32,
    pub l1: u64,
    pub l2: u64,
    pub l3: u64,
    /// The level-3 caches one by one, in the order of their first processor;
    /// `CpuThread::l3` counts in it.
    pub l3_caches: Vec<L3Cache>,
    /// Hardware virtualization enabled in firmware.
    pub virtualization: bool,
    /// Dense logical-processor order, sorted by (group, processor).
    pub threads: Vec<CpuThread>,
    /// Processor Information instance names use a NUMA node and an index within it.
    #[serde(skip)]
    pub(super) counter_threads: BTreeMap<u32, Vec<Option<usize>>>,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct CpuInfoWire {
    name: String,
    vendor: String,
    family: u32,
    model: u32,
    stepping: u32,
    instructions: Vec<String>,
    microcode: Option<u32>,
    base_mhz: u32,
    base_source: Option<String>,
    sockets: u32,
    core_sockets: Vec<u16>,
    cores: u32,
    performance_cores: u32,
    efficiency_cores: u32,
    low_power_cores: u32,
    logical: u32,
    l1: u64,
    l2: u64,
    l3: u64,
    l3_caches: Vec<L3Cache>,
    virtualization: bool,
    threads: Vec<CpuThread>,
}

impl<'de> serde::Deserialize<'de> for CpuInfo {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let w = <CpuInfoWire as serde::Deserialize>::deserialize(deserializer)?;
        Ok(Self {
            name: w.name,
            vendor: w.vendor,
            family: w.family,
            model: w.model,
            stepping: w.stepping,
            instructions: w
                .instructions
                .into_iter()
                .map(|s| crate::serde_intern::intern(&s, crate::serde_intern::CPU_INSTRUCTIONS))
                .collect(),
            microcode: w.microcode,
            base_mhz: w.base_mhz,
            base_source: w
                .base_source
                .map(|s| crate::serde_intern::intern(&s, crate::serde_intern::CPU_BASE_SOURCES)),
            hybrid: false,
            sockets: w.sockets,
            core_sockets: w.core_sockets,
            cores: w.cores,
            performance_cores: w.performance_cores,
            efficiency_cores: w.efficiency_cores,
            low_power_cores: w.low_power_cores,
            logical: w.logical,
            l1: w.l1,
            l2: w.l2,
            l3: w.l3,
            l3_caches: w.l3_caches,
            virtualization: w.virtualization,
            threads: w.threads,
            counter_threads: BTreeMap::new(),
        })
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CpuThread {
    pub group: u16,
    pub processor: u8,
    /// Physical core it belongs to (hyper-threads share one).
    pub core: u32,
    /// An efficiency core of a hybrid CPU (Intel E-core or LP E-core).
    pub efficient: bool,
    /// A low-power efficiency core (Intel LP E-core); also `efficient`.
    pub low_power: bool,
    /// The level-3 cache serving it, counted in `CpuInfo::l3_caches`.
    pub l3: Option<u16>,
    /// The NUMA node whose processors include it, as Windows reports them
    /// (`RelationNumaNodeEx`, or `GetNumaProcessorNodeEx` where that record is
    /// missing); none when Windows gives no node for it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub node: Option<u16>,
}

#[cfg(any(windows, test))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CoreKind {
    Performance,
    Efficient,
    LowPower,
}

/// Each core's kind from its efficiency class and whether an L3 cache serves
/// it. Windows ranks Intel's E-cores and LP E-cores in one efficiency class.
/// Intel tells them apart by the L3 (CPUID.1A core type Atom, no CPUID.4
/// level 3 cache, given for Meteor Lake): LP E-cores stand outside the cache
/// the other cores share. The cache topology Windows reports gives us that L3
/// membership. Other vendors' compact cores remain efficiency cores.
#[cfg(any(windows, test))]
fn core_kinds(intel: bool, classes: &[u8], l3: &[bool]) -> Vec<CoreKind> {
    let top = classes.iter().copied().max().unwrap_or(0);
    // The L3 tells cores apart only where it serves the performance cores.
    let shared = classes
        .iter()
        .zip(l3)
        .any(|(class, served)| *class == top && *served);
    classes
        .iter()
        .zip(l3)
        .map(|(class, served)| {
            if *class == top {
                CoreKind::Performance
            } else if intel && shared && !served {
                CoreKind::LowPower
            } else {
                CoreKind::Efficient
            }
        })
        .collect()
}

/// Moves the calling thread to one processor, for CPUID answers that are that
/// processor's own. Called on a short-lived worker so changing its processor
/// group leaves the caller's affinity intact, including a default affinity
/// spanning groups.
#[cfg(all(windows, target_arch = "x86_64"))]
fn move_to(thread: &CpuThread) -> Option<()> {
    use windows::Win32::System::Threading::{GetCurrentThread, SetThreadGroupAffinity};
    let affinity = GROUP_AFFINITY {
        Group: thread.group,
        Mask: 1usize << thread.processor,
        ..Default::default()
    };
    unsafe { SetThreadGroupAffinity(GetCurrentThread(), &affinity, None) }
        .ok()
        .inspect_err(|error| crate::diagnostics::windows_failure("cpu.topology.affinity", error))
        .ok()
}

#[cfg(all(windows, target_arch = "x86_64"))]
fn intel_core_type(thread: &CpuThread) -> Option<u8> {
    use std::arch::x86_64::{__cpuid, __cpuid_count};
    move_to(thread)?;
    (__cpuid(0).eax >= 0x1a).then(|| (__cpuid_count(0x1a, 0).eax >> 24) as u8)
}

#[cfg(all(any(windows, test), not(all(windows, target_arch = "x86_64"))))]
fn intel_core_type(_thread: &CpuThread) -> Option<u8> {
    None
}

#[cfg(any(windows, test))]
fn intel_core_classes(
    cores: usize,
    threads: &[CpuThread],
    mut read_type: impl FnMut(&CpuThread) -> Option<u8> + Send,
) -> Option<Vec<u8>> {
    std::thread::scope(|scope| {
        let worker = std::thread::Builder::new()
            .spawn_scoped(scope, move || {
                let mut classes = vec![None; cores];
                for thread in threads {
                    let class = &mut classes[thread.core as usize];
                    if class.is_none() {
                        // Siblings share a core type. If one cannot be read,
                        // the next sibling can still supply the physical core.
                        *class = match read_type(thread) {
                            Some(0x40) => Some(1), // Intel Core
                            Some(0x20) => Some(0), // Intel Atom
                            _ => None,
                        };
                    }
                }
                // Never treat an unreadable core as either P or E.
                classes.into_iter().collect()
            })
            .inspect_err(|e| {
                crate::diagnostics::warn("cpu.topology.worker", crate::diagnostics::io(e))
            })
            .ok()?;
        worker.join().ok()?
    })
}

impl CpuInfo {
    #[cfg(any(windows, test))]
    fn classify_cores(
        &mut self,
        mut classes: Vec<u8>,
        l3: &[bool],
        read_type: impl FnMut(&CpuThread) -> Option<u8> + Send,
    ) {
        let intel = self.vendor == "GenuineIntel";
        let min = classes.iter().copied().min().unwrap_or(0);
        let max = classes.iter().copied().max().unwrap_or(0);
        let source = if intel && self.hybrid && classes.len() > 1 && min == max {
            match intel_core_classes(classes.len(), &self.threads, read_type) {
                Some(detected) => {
                    classes = detected;
                    "CPUID.1A"
                }
                None => "Windows (CPUID.1A incomplete)",
            }
        } else {
            "Windows"
        };
        let kinds = core_kinds(intel, &classes, l3);
        let count = |kind| kinds.iter().filter(|k| **k == kind).count() as u32;
        self.efficiency_cores = count(CoreKind::Efficient);
        self.low_power_cores = count(CoreKind::LowPower);
        self.performance_cores = if self.efficiency_cores + self.low_power_cores > 0 {
            count(CoreKind::Performance)
        } else {
            0
        };
        for thread in &mut self.threads {
            let kind = kinds[thread.core as usize];
            thread.efficient = kind != CoreKind::Performance;
            thread.low_power = kind == CoreKind::LowPower;
        }
        log::info!(
            target: "argus_diagnostics",
            "cpu topology: {} physical, {} logical; windows_efficiency={min}..{max}; cpuid_hybrid={}; source={source}; hybrid cores: P={}, E={}, LP-E={}",
            self.cores,
            self.logical,
            self.hybrid,
            self.performance_cores,
            self.efficiency_cores,
            self.low_power_cores,
        );
    }

    pub fn thread_index(&self, group: u16, processor: u8) -> Option<usize> {
        self.threads
            .binary_search_by_key(&(group, processor), |t| (t.group, t.processor))
            .ok()
    }

    #[cfg(any(windows, test))]
    pub(super) fn counter_index(&self, name: &str) -> Option<usize> {
        let (node, index) = name.split_once(',')?;
        self.counter_threads
            .get(&node.parse().ok()?)?
            .get(index.parse::<usize>().ok()?)?
            .as_ref()
            .copied()
    }

    #[cfg(any(windows, test))]
    fn index_numa_threads(&mut self, masks: BTreeMap<(u32, u16), usize>) {
        for ((node, group), mut mask) in masks {
            while mask != 0 {
                let index = self.thread_index(group, mask.trailing_zeros() as u8);
                if let (Some(index), Ok(node)) = (index, u16::try_from(node)) {
                    self.threads[index].node = Some(node);
                }
                self.counter_threads.entry(node).or_default().push(index);
                mask &= mask - 1;
            }
        }
    }
}

#[cfg(windows)]
const CPU_KEY: PCWSTR = w!(r"HARDWARE\DESCRIPTION\System\CentralProcessor\0");

#[cfg(any(windows, test))]
fn is_hyperv_root_partition(present: bool, leaf: impl Fn(u32) -> [u32; 4]) -> bool {
    // Hyper-V consumes the extensions in its root partition, where Windows
    // can report PF_VIRT_FIRMWARE_ENABLED as false. The Hv#1 interface's
    // CreatePartitions privilege distinguishes that host from ordinary guests.
    present
        && leaf(0x4000_0000)[0] >= 0x4000_0003
        && leaf(0x4000_0001)[0] == u32::from_le_bytes(*b"Hv#1")
        && leaf(0x4000_0003)[1] & 1 != 0
}

#[cfg(test)]
fn virtualization_enabled(firmware: bool, present: bool, leaf: impl Fn(u32) -> [u32; 4]) -> bool {
    firmware || is_hyperv_root_partition(present, leaf)
}

#[cfg(windows)]
pub(super) fn is_hyperv_root() -> bool {
    #[cfg(target_arch = "x86_64")]
    {
        use std::arch::x86_64::__cpuid;
        let present = __cpuid(1).ecx & (1 << 31) != 0;
        is_hyperv_root_partition(present, |id| {
            let r = __cpuid(id);
            [r.eax, r.ebx, r.ecx, r.edx]
        })
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        use windows::Wdk::System::SystemInformation::{
            NtQuerySystemInformation, SYSTEM_INFORMATION_CLASS,
        };
        // SYSTEM_HYPERVISOR_DETAIL_INFORMATION: seven 16-byte HV_DETAILS leaves
        // corresponding to synthetic hypervisor leaves 0x4000_0000..=0x4000_0006.
        let mut details = [[0u32; 4]; 7];
        let mut returned = 0u32;
        let status = unsafe {
            NtQuerySystemInformation(
                SYSTEM_INFORMATION_CLASS(159),
                details.as_mut_ptr().cast(),
                size_of_val(&details) as u32,
                &mut returned,
            )
        };
        let present = status.0 >= 0 && returned == size_of_val(&details) as u32;
        is_hyperv_root_partition(present, |id| {
            details
                .get(id.wrapping_sub(0x4000_0000) as usize)
                .copied()
                .unwrap_or_default()
        })
    }
}

#[cfg(windows)]
fn detect_virtualization() -> bool {
    unsafe { IsProcessorFeaturePresent(PF_VIRT_FIRMWARE_ENABLED) }.as_bool() || is_hyperv_root()
}

/// Whether the processor advertises an invariant (constant-rate) TSC.
#[cfg(windows)]
pub(super) fn invariant_tsc() -> bool {
    #[cfg(target_arch = "x86_64")]
    {
        use std::arch::x86_64::__cpuid;
        __cpuid(0x8000_0000).eax >= 0x8000_0007 && (__cpuid(0x8000_0007).edx & (1 << 8)) != 0
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        false
    }
}

#[cfg(any(all(windows, target_arch = "x86_64"), test))]
fn tsc_mhz_from_cpuid15(den: u32, num: u32, crystal_hz: u32) -> Option<f64> {
    if den == 0 || num == 0 || crystal_hz == 0 {
        return None;
    }
    let mhz = f64::from(crystal_hz) * f64::from(num) / f64::from(den) / 1_000_000.0;
    (mhz.is_finite() && (100.0..=12_000.0).contains(&mhz)).then_some(mhz)
}

/// Exact invariant TSC frequency in MHz from CPUID leaf 0x15 when available.
#[cfg(windows)]
pub(super) fn cpuid_tsc_mhz() -> Option<f64> {
    #[cfg(target_arch = "x86_64")]
    {
        use std::arch::x86_64::__cpuid;
        if __cpuid(0).eax < 0x15 {
            return None;
        }
        let r = __cpuid(0x15);
        tsc_mhz_from_cpuid15(r.eax, r.ebx, r.ecx)
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        None
    }
}

#[cfg(windows)]
pub fn cpu_info() -> CpuInfo {
    let mut info = CpuInfo {
        name: reg_string(CPU_KEY, w!("ProcessorNameString"))
            .map(|s| s.split_whitespace().collect::<Vec<_>>().join(" "))
            .unwrap_or_default(),
        logical: unsafe { GetActiveProcessorCount(ALL_PROCESSOR_GROUPS) },
        virtualization: detect_virtualization(),
        ..Default::default()
    };
    identify(&mut info);
    let (base, source) = base_frequency();
    info.base_mhz = base;
    info.base_source = source;

    let mut len = 0u32;
    let _ = unsafe { GetLogicalProcessorInformationEx(RelationAll, None, &mut len) };
    let mut buf = AlignedBuf::with_capacity(0);
    let mut ok = false;
    for _ in 0..4 {
        if len == 0 || len as usize > 16 * 1024 * 1024 {
            return info;
        }
        let Some(fresh) = AlignedBuf::try_with_capacity(len as usize) else {
            return info;
        };
        buf = fresh;
        match unsafe {
            GetLogicalProcessorInformationEx(RelationAll, Some(buf.as_mut_ptr().cast()), &mut len)
        } {
            Ok(()) => {
                ok = true;
                break;
            }
            Err(error)
                if error.code()
                    == windows::Win32::Foundation::ERROR_INSUFFICIENT_BUFFER.to_hresult() => {}
            Err(_) => return info,
        }
    }
    if !ok {
        return info;
    }

    let mut core_classes = Vec::new();
    let mut packages = Vec::new();
    let mut l3_caches = Vec::new();
    let mut numa_masks = BTreeMap::<(u32, u16), usize>::new();
    let mut offset = 0usize;
    let total_len = (len as usize).min(buf.len());
    let header_size = std::mem::offset_of!(SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX, Anonymous);
    while offset + header_size <= total_len {
        let base_ptr = unsafe { buf.as_ptr().add(offset) };
        let rec_ptr = base_ptr as *const SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX;
        if !rec_ptr.is_aligned() {
            break;
        }
        // Read the fixed header fields via raw pointers first so a short trailing
        // record cannot over-read past `total_len` via a full struct reference.
        let (relationship, rec_size) = unsafe {
            (
                std::ptr::addr_of!((*rec_ptr).Relationship).read(),
                std::ptr::addr_of!((*rec_ptr).Size).read() as usize,
            )
        };
        if rec_size < header_size || rec_size > total_len - offset {
            break;
        }
        let rec_end = base_ptr as usize + rec_size;
        // GroupCount was reserved (zero) on systems reporting one mask per
        // cache or NUMA node, while ProcessorCore uses exact GroupCount.
        let masks_in_record = |start: *const GROUP_AFFINITY, groups: u16, min_groups: u16| {
            let room = rec_end.saturating_sub(start as usize) / size_of::<GROUP_AFFINITY>();
            unsafe {
                std::slice::from_raw_parts(start, usize::from(groups.max(min_groups)).min(room))
            }
        };
        match relationship {
            r if r == RelationProcessorCore => {
                let p_ptr = unsafe { std::ptr::addr_of!((*rec_ptr).Anonymous.Processor) };
                if (p_ptr as usize) + size_of::<PROCESSOR_RELATIONSHIP>() > rec_end {
                    break;
                }
                let p = unsafe { &*p_ptr };
                let core = info.cores;
                info.cores += 1;
                core_classes.push(p.EfficiencyClass);
                // Derive the flexible-array pointer from the raw record pointer so
                // provenance covers all GroupCount masks, not only `[GROUP_AFFINITY; 1]`.
                let masks_ptr = unsafe { std::ptr::addr_of!((*p_ptr).GroupMask) }.cast();
                let masks = masks_in_record(masks_ptr, p.GroupCount, 0);
                for m in masks {
                    for bit in 0..usize::BITS as usize {
                        if m.Mask & (1usize << bit) != 0 {
                            info.threads.push(CpuThread {
                                group: m.Group,
                                processor: bit as u8,
                                core,
                                ..Default::default()
                            });
                        }
                    }
                }
            }
            r if r == RelationProcessorPackage => {
                info.sockets += 1;
                let p_ptr = unsafe { std::ptr::addr_of!((*rec_ptr).Anonymous.Processor) };
                if (p_ptr as usize) + size_of::<PROCESSOR_RELATIONSHIP>() <= rec_end {
                    let count = unsafe { (*p_ptr).GroupCount };
                    let start = unsafe { std::ptr::addr_of!((*p_ptr).GroupMask) }.cast();
                    let masks = masks_in_record(start, count, 0);
                    if !masks.is_empty() && masks.len() == usize::from(count) {
                        packages.push(masks.iter().map(|m| (m.Group, m.Mask)).collect());
                    }
                }
            }
            r if r == RelationNumaNode || r == RelationNumaNodeEx => {
                let node_ptr = unsafe { std::ptr::addr_of!((*rec_ptr).Anonymous.NumaNode) };
                if (node_ptr as usize) + size_of::<NUMA_NODE_RELATIONSHIP>() > rec_end {
                    break;
                }
                let node = unsafe { &*node_ptr };
                let masks_ptr =
                    unsafe { std::ptr::addr_of!((*node_ptr).Anonymous.GroupMasks) }.cast();
                for mask in masks_in_record(masks_ptr, node.GroupCount, 1) {
                    *numa_masks.entry((node.NodeNumber, mask.Group)).or_default() |= mask.Mask;
                }
            }
            r if r == RelationCache => {
                let cache_ptr = unsafe { std::ptr::addr_of!((*rec_ptr).Anonymous.Cache) };
                if (cache_ptr as usize) + size_of::<CACHE_RELATIONSHIP>() > rec_end {
                    break;
                }
                let cache = unsafe { &*cache_ptr };
                let size = cache.CacheSize as u64;
                match cache.Level {
                    1 => info.l1 += size,
                    2 => info.l2 += size,
                    3 => info.l3 += size,
                    _ => {}
                }
                if cache.Level == 3 {
                    let masks_ptr =
                        unsafe { std::ptr::addr_of!((*cache_ptr).Anonymous.GroupMasks) }.cast();
                    l3_caches.push(caches::Listed {
                        bytes: size,
                        masks: masks_in_record(masks_ptr, cache.GroupCount, 1)
                            .iter()
                            .map(|m| (m.Group, m.Mask))
                            .collect(),
                    });
                }
            }
            _ => {}
        }
        offset += rec_size;
    }

    info.threads
        .sort_unstable_by_key(|t| (t.group, t.processor));
    if info.sockets > 1 && packages.len() == info.sockets as usize && offset == total_len {
        info.core_sockets = packages::assign(&info, &packages).unwrap_or_default();
    }
    info.l3_caches = caches::assign(&mut info.threads, &l3_caches);
    caches::mark_ccds(
        &mut info.l3_caches,
        &info.threads,
        (&info.vendor, info.family, info.model),
        caches::amd_die,
    );
    let mut served = vec![false; core_classes.len()];
    for thread in info.threads.iter().filter(|t| t.l3.is_some()) {
        served[thread.core as usize] = true;
    }
    info.classify_cores(core_classes, &served, intel_core_type);
    info.index_numa_threads(numa_masks);
    fill_missing_numa_nodes(&mut info);
    info
}

/// Assigns a node to processors the NUMA records did not cover. A system with
/// more than one processor group reports each node's processors per group
/// through `RelationNumaNodeEx`; where only one mask per node comes back, ask
/// Windows for the node of each remaining group and processor rather than
/// leave the mapping partial.
#[cfg(windows)]
fn fill_missing_numa_nodes(info: &mut CpuInfo) {
    if !info.threads.iter().any(|thread| thread.node.is_none()) {
        return;
    }
    for thread in &mut info.threads {
        if thread.node.is_none() {
            thread.node = numa_node_of(thread.group, thread.processor);
        }
    }
}

/// The node of one processor, as `GetNumaProcessorNodeEx` reports it.
#[cfg(windows)]
fn numa_node_of(group: u16, processor: u8) -> Option<u16> {
    use windows::Win32::System::Kernel::PROCESSOR_NUMBER;
    use windows::Win32::System::Threading::GetNumaProcessorNodeEx;
    let number = PROCESSOR_NUMBER {
        Group: group,
        Number: processor,
        Reserved: 0,
    };
    let mut node = 0u16;
    unsafe { GetNumaProcessorNodeEx(&number, &mut node) }
        .ok()
        .map(|()| node)
}

#[cfg(any(windows, test))]
const VALID_MHZ: std::ops::RangeInclusive<u32> = 100..=12000;

#[cfg(windows)]
fn cpuid_base_frequency() -> Option<u32> {
    #[cfg(target_arch = "x86_64")]
    {
        use std::arch::x86_64::__cpuid;
        (__cpuid(0).eax >= 0x16).then(|| __cpuid(0x16).eax & 0xffff)
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        None
    }
}

#[cfg(any(windows, test))]
fn max_valid_mhz(values: impl IntoIterator<Item = u32>) -> Option<u32> {
    values
        .into_iter()
        .filter(|mhz| VALID_MHZ.contains(mhz))
        .max()
}

#[cfg(any(windows, test))]
fn select_base_frequency(
    windows_mhz: Option<u32>,
    cpuid_mhz: impl FnOnce() -> Option<u32>,
) -> (u32, Option<&'static str>) {
    if let Some(mhz) = windows_mhz.filter(|v| VALID_MHZ.contains(v)) {
        return (mhz, Some("windows"));
    }
    if let Some(mhz) = cpuid_mhz().filter(|v| VALID_MHZ.contains(v)) {
        return (mhz, Some("cpuid"));
    }
    (0, None)
}

#[cfg(windows)]
fn windows_base_frequency() -> Option<u32> {
    let groups = unsafe { GetActiveProcessorGroupCount() }.max(1);
    max_valid_mhz(
        (0..groups)
            .filter_map(processor_power_info)
            .flatten()
            .map(|p| p.MaxMhz),
    )
}

#[cfg(windows)]
fn base_frequency() -> (u32, Option<&'static str>) {
    // CPUID.16H reports the silicon's fused reference/non-turbo ratio (e.g.
    // 2900 MHz on i9-12900H, 3000 MHz on Core Ultra 7 155H) rather than the
    // configured nominal base clock. Prefer Windows' processor power domain
    // nominal MHz across active groups, matching Task Manager.
    select_base_frequency(windows_base_frequency(), cpuid_base_frequency)
}

#[cfg(windows)]
fn processor_power_info(group: u16) -> Option<Vec<PROCESSOR_POWER_INFORMATION>> {
    let count = unsafe { GetActiveProcessorCount(group) };
    if !(1..=64).contains(&count) {
        return None;
    }
    let mut info = vec![PROCESSOR_POWER_INFORMATION::default(); count as usize];
    let out_len = size_of_val(info.as_slice()) as u32;
    // PowrProf's CallNtPowerInformation rejects ProcessorInformationEx with
    // STATUS_INVALID_PARAMETER; query ntdll!NtPowerInformation directly.
    let status = unsafe {
        NtPowerInformation(
            ProcessorInformationEx,
            std::ptr::from_ref(&group).cast(),
            size_of::<u16>() as u32,
            info.as_mut_ptr().cast(),
            out_len,
        )
    };
    if status.is_ok() {
        return Some(info);
    }
    (group == 0
        && unsafe {
            NtPowerInformation(
                ProcessorInformation,
                std::ptr::null(),
                0,
                info.as_mut_ptr().cast(),
                out_len,
            )
        }
        .is_ok())
    .then_some(info)
}

/// The nominal MHz of this processor's Windows performance domain.
#[cfg(windows)]
fn branded_frequency(thread: &CpuThread) -> Option<u32> {
    // PowerInternalProcessorBrandedFrequency, version 1. The processor-specific
    // request includes a PROCESSOR_NUMBER after the two header fields.
    #[repr(C)]
    struct Request {
        kind: u32,
        version: u32,
        group: u16,
        processor: u8,
        reserved: u8,
    }
    let request = Request {
        kind: 43,
        version: 1,
        group: thread.group,
        processor: thread.processor,
        reserved: 0,
    };
    let mut reply = [0u32; 2]; // Version, NominalFrequency (MHz).
    let status = unsafe {
        NtPowerInformation(
            PowerInformationInternal,
            std::ptr::from_ref(&request).cast(),
            size_of_val(&request) as u32,
            reply.as_mut_ptr().cast(),
            size_of_val(&reply) as u32,
        )
    };
    (status.is_ok() && reply[0] == 1 && VALID_MHZ.contains(&reply[1])).then_some(reply[1])
}

#[cfg(windows)]
fn specified_mhz(
    info: &PROCESSOR_POWER_INFORMATION,
    processor: u8,
    system_index: usize,
) -> Option<u32> {
    let number = info.Number as usize;
    ((number == usize::from(processor) || number == system_index)
        && VALID_MHZ.contains(&info.MaxMhz))
    .then_some(info.MaxMhz)
}

#[cfg(windows)]
pub(super) fn nominal_frequencies(
    threads: &[CpuThread],
    package_mhz: Option<u32>,
) -> Vec<Option<u32>> {
    let mut frequencies = Vec::with_capacity(threads.len());
    for group in threads.chunk_by(|a, b| a.group == b.group) {
        let power = std::cell::LazyCell::new(|| processor_power_info(group[0].group));
        for (index, thread) in group.iter().enumerate() {
            // The legacy power query returns one array per group. Match the
            // indexed record before using MaxMhz; CurrentMhz is a requested P-state.
            let mhz = branded_frequency(thread).or_else(|| {
                let info = power.as_ref()?.get(index)?;
                specified_mhz(info, thread.processor, frequencies.len())
            });
            frequencies.push(mhz.or(package_mhz));
        }
    }
    frequencies
}

/// Parses Windows' ARM64 processor `Identifier` string, e.g.
/// `"ARMv8 (64-bit) Family 8 Model D4B Revision 0"`.
#[cfg_attr(not(all(windows, target_arch = "aarch64")), allow(dead_code))]
fn parse_arm64_identifier(text: &str) -> Option<(u32, u32, u32)> {
    let mut family = None;
    let mut model = None;
    let mut revision = None;
    let mut words = text.split_whitespace();
    while let Some(word) = words.next() {
        if word.eq_ignore_ascii_case("Family") {
            family = words.next().and_then(|v| {
                v.parse::<u32>()
                    .ok()
                    .or_else(|| u32::from_str_radix(v, 16).ok())
            });
        } else if word.eq_ignore_ascii_case("Model") {
            model = words.next().and_then(|v| {
                u32::from_str_radix(v.trim_start_matches("0x").trim_start_matches("0X"), 16).ok()
            });
        } else if word.eq_ignore_ascii_case("Revision") {
            revision = words.next().and_then(|v| {
                u32::from_str_radix(v.trim_start_matches("0x").trim_start_matches("0X"), 16).ok()
            });
        }
    }
    Some((family?, model?, revision?))
}

#[cfg_attr(not(all(windows, target_arch = "aarch64")), allow(dead_code))]
fn arm64_instructions(mut has_feature: impl FnMut(u32) -> bool) -> Vec<&'static str> {
    // WinNT.h PROCESSOR_FEATURE_ID constants for ARMv8/ARMv9 user-mode extensions.
    const FEATURES: &[(u32, &[&str])] = &[
        (29, &["ARMv8", "NEON"]), // PF_ARM_V8_INSTRUCTIONS_AVAILABLE
        (30, &["AES", "SHA"]),    // PF_ARM_V8_CRYPTO_INSTRUCTIONS_AVAILABLE
        (31, &["CRC32"]),         // PF_ARM_V8_CRC32_INSTRUCTIONS_AVAILABLE
        (34, &["LSE"]),           // PF_ARM_V81_ATOMIC_INSTRUCTIONS_AVAILABLE
        (43, &["DotProd"]),       // PF_ARM_V82_DP_INSTRUCTIONS_AVAILABLE
        (44, &["JSCVT"]),         // PF_ARM_V83_JSCVT_INSTRUCTIONS_AVAILABLE
        (45, &["LRCPC"]),         // PF_ARM_V83_LRCPC_INSTRUCTIONS_AVAILABLE
        (46, &["SVE"]),           // PF_ARM_SVE_INSTRUCTIONS_AVAILABLE
        (47, &["SVE2"]),          // PF_ARM_SVE2_INSTRUCTIONS_AVAILABLE
        (62, &["LSE2"]),          // PF_ARM_LSE2_AVAILABLE
        (64, &["SHA3"]),          // PF_ARM_SHA3_INSTRUCTIONS_AVAILABLE
        (65, &["SHA512"]),        // PF_ARM_SHA512_INSTRUCTIONS_AVAILABLE
        (67, &["FP16"]),          // PF_ARM_V82_FP16_INSTRUCTIONS_AVAILABLE
        (68, &["BF16"]),          // PF_ARM_V86_BF16_INSTRUCTIONS_AVAILABLE
        (69, &["I8MM"]),          // PF_ARM_V86_I8MM_INSTRUCTIONS_AVAILABLE
    ];
    let mut out = Vec::new();
    for &(feature, names) in FEATURES {
        if has_feature(feature) {
            out.extend_from_slice(names);
        }
    }
    out
}

#[cfg(windows)]
fn identify(info: &mut CpuInfo) {
    #[cfg(target_arch = "x86_64")]
    {
        use std::arch::x86_64::{__cpuid, __cpuid_count};
        let vendor = __cpuid(0);
        let bytes: Vec<_> = [vendor.ebx, vendor.edx, vendor.ecx]
            .into_iter()
            .flat_map(u32::to_le_bytes)
            .collect();
        info.vendor = String::from_utf8_lossy(&bytes).into_owned();
        if vendor.eax >= 1 {
            let id = __cpuid(1);
            let family = (id.eax >> 8) & 15;
            info.family = family
                + if family == 15 {
                    (id.eax >> 20) & 255
                } else {
                    0
                };
            info.model = (id.eax >> 4) & 15
                | if matches!(family, 6 | 15) {
                    (id.eax >> 12) & 0xf0
                } else {
                    0
                };
            info.stepping = id.eax & 15;
            let mut add = |bits: u32, items: &[(u8, &'static str)]| {
                info.instructions.extend(
                    items
                        .iter()
                        .filter(|(bit, _)| bits & (1 << bit) != 0)
                        .map(|(_, name)| *name),
                );
            };
            add(id.edx, &[(25, "SSE"), (26, "SSE2")]);
            add(
                id.ecx,
                &[
                    (0, "SSE3"),
                    (9, "SSSE3"),
                    (19, "SSE4.1"),
                    (20, "SSE4.2"),
                    (28, "AVX"),
                    (12, "FMA"),
                    (25, "AES"),
                    (29, "F16C"),
                    (23, "POPCNT"),
                    (1, "PCLMULQDQ"),
                ],
            );
            if vendor.eax >= 7 {
                let bits = __cpuid_count(7, 0);
                // CPUID.7.0:EDX[15] also covers systems whose topology API omits classes.
                info.hybrid = bits.edx & (1 << 15) != 0;
                add(
                    bits.ebx,
                    &[
                        (5, "AVX2"),
                        (3, "BMI1"),
                        (8, "BMI2"),
                        (19, "ADX"),
                        (29, "SHA"),
                        (16, "AVX-512F"),
                        (17, "AVX-512DQ"),
                        (28, "AVX-512CD"),
                        (30, "AVX-512BW"),
                        (31, "AVX-512VL"),
                    ],
                );
                add(
                    bits.ecx,
                    &[(11, "AVX-512VNNI"), (9, "VAES"), (10, "VPCLMULQDQ")],
                );
                add(
                    bits.edx,
                    &[
                        (23, "AVX-512FP16"),
                        (24, "AMX-TILE"),
                        (22, "AMX-BF16"),
                        (25, "AMX-INT8"),
                    ],
                );
                if bits.eax >= 1 {
                    add(
                        __cpuid_count(7, 1).eax,
                        &[(4, "AVX-VNNI"), (5, "AVX-512BF16")],
                    );
                }
            }
            if __cpuid(0x80000000).eax >= 0x80000001 {
                add(__cpuid(0x80000001).ecx, &[(5, "LZCNT"), (6, "SSE4a")]);
            }
        }
    }
    #[cfg(target_arch = "aarch64")]
    {
        use windows::Win32::System::SystemInformation::{GetNativeSystemInfo, SYSTEM_INFO};
        use windows::Win32::System::Threading::PROCESSOR_FEATURE_ID;
        info.vendor = reg_string(CPU_KEY, w!("VendorIdentifier"))
            .map(|s| s.trim().to_owned())
            .unwrap_or_default();
        if let Some((family, model, stepping)) =
            reg_string(CPU_KEY, w!("Identifier")).and_then(|s| parse_arm64_identifier(&s))
        {
            info.family = family;
            info.model = model;
            info.stepping = stepping;
        } else {
            let mut sys = SYSTEM_INFO::default();
            unsafe { GetNativeSystemInfo(&mut sys) };
            info.family = u32::from(sys.wProcessorLevel);
            info.model = u32::from(sys.wProcessorRevision >> 8);
            info.stepping = u32::from(sys.wProcessorRevision & 0xff);
        }
        info.instructions = arm64_instructions(|feature| {
            unsafe { IsProcessorFeaturePresent(PROCESSOR_FEATURE_ID(feature)) }.as_bool()
        });
    }
    use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_BINARY, RegGetValueW};
    let mut data = [0u8; 64];
    let mut size = data.len() as u32;
    if unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            CPU_KEY,
            w!("Update Revision"),
            RRF_RT_REG_BINARY,
            None,
            Some(data.as_mut_ptr().cast()),
            Some(&mut size),
        )
    }
    .is_ok()
    {
        let offset = if size == 8 {
            4
        } else if size == 4 {
            0
        } else {
            return;
        };
        info.microcode = Some(u32::from_le_bytes(
            data[offset..offset + 4].try_into().unwrap(),
        ))
        .filter(|v| *v != 0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numa_counter_indices_span_groups_and_preserve_missing_members() {
        let mut cpu = CpuInfo {
            threads: [(0, 2), (0, 6), (1, 0), (1, 4)]
                .map(|(group, processor)| CpuThread {
                    group,
                    processor,
                    ..Default::default()
                })
                .to_vec(),
            ..Default::default()
        };
        cpu.index_numa_threads([((7, 0), 0b1010100), ((7, 1), 0b10000), ((3, 1), 1)].into());
        assert_eq!(cpu.counter_index("7,0"), Some(0));
        assert_eq!(cpu.counter_index("7,1"), None);
        assert_eq!(cpu.counter_index("7,2"), Some(1));
        assert_eq!(cpu.counter_index("7,3"), Some(3));
        assert_eq!(cpu.counter_index("3,0"), Some(2));
        assert_eq!(cpu.counter_index("7,_Total"), None);
    }

    #[test]
    fn numa_nodes_span_more_than_one_processor_group() {
        // 72 logical processors: a full group 0 and the eight of group 1.
        let mut cpu = CpuInfo {
            threads: (0u16..2)
                .flat_map(|group| {
                    let count = if group == 0 { 64 } else { 8 };
                    (0..count).map(move |processor| CpuThread {
                        group,
                        processor,
                        ..Default::default()
                    })
                })
                .collect(),
            ..Default::default()
        };
        cpu.index_numa_threads([((0, 0), usize::MAX), ((1, 1), 0xff)].into());
        assert!(
            cpu.threads[..64]
                .iter()
                .all(|thread| thread.node == Some(0))
        );
        assert!(
            cpu.threads[64..]
                .iter()
                .all(|thread| thread.node == Some(1))
        );
        assert!(cpu.threads.iter().all(|thread| thread.node.is_some()));
    }

    #[test]
    fn processors_missing_from_the_numa_records_keep_no_node() {
        let mut cpu = CpuInfo {
            threads: [(0u16, 1u8), (1, 5)]
                .map(|(group, processor)| CpuThread {
                    group,
                    processor,
                    ..Default::default()
                })
                .to_vec(),
            ..Default::default()
        };
        cpu.index_numa_threads([((2, 0), 1 << 1)].into());
        assert_eq!(cpu.threads[0].node, Some(2));
        // Left for the `GetNumaProcessorNodeEx` fallback.
        assert_eq!(cpu.threads[1].node, None);
    }

    #[cfg(windows)]
    #[test]
    fn legacy_nominal_mhz_uses_the_matching_processors_specified_frequency() {
        let mut info = PROCESSOR_POWER_INFORMATION {
            Number: 35,
            MaxMhz: 2400,
            CurrentMhz: 800,
            MhzLimit: 1800,
            ..Default::default()
        };
        assert_eq!(specified_mhz(&info, 3, 35), Some(2400));
        assert_eq!(specified_mhz(&info, 2, 34), None);
        info.Number = 3;
        assert_eq!(specified_mhz(&info, 3, 35), Some(2400));
        info.MaxMhz = 0;
        assert_eq!(specified_mhz(&info, 3, 35), None);
    }

    /// `(cores, efficiency class, served by an L3)` runs, counted by kind.
    fn kinds(intel: bool, runs: &[(usize, u8, bool)]) -> (usize, usize, usize) {
        let (classes, l3): (Vec<_>, Vec<_>) = runs
            .iter()
            .flat_map(|(cores, class, l3)| std::iter::repeat_n((*class, *l3), *cores))
            .unzip();
        let kinds = core_kinds(intel, &classes, &l3);
        let count = |kind| kinds.iter().filter(|k| **k == kind).count();
        (
            count(CoreKind::Performance),
            count(CoreKind::Efficient),
            count(CoreKind::LowPower),
        )
    }

    #[test]
    fn low_power_cores_are_the_efficiency_cores_outside_the_shared_l3() {
        // Core Ultra 7 155H: Windows gives E and LP E-cores one class.
        assert_eq!(
            kinds(true, &[(6, 1, true), (8, 0, true), (2, 0, false)]),
            (6, 8, 2)
        );
        // Three classes would change nothing: the L3 decides.
        assert_eq!(
            kinds(true, &[(6, 2, true), (8, 1, true), (2, 0, false)]),
            (6, 8, 2)
        );
        // Core Ultra 200V: all four efficiency cores are low-power ones.
        assert_eq!(kinds(true, &[(4, 1, true), (4, 0, false)]), (4, 0, 4));
        // Core i5-13500HX: the E-cores share the L3.
        assert_eq!(kinds(true, &[(6, 1, true), (8, 0, true)]), (6, 8, 0));
    }

    #[test]
    fn cores_are_not_low_power_without_a_shared_l3_to_tell_them_apart() {
        // One class: not hybrid, with or without an L3.
        assert_eq!(kinds(true, &[(16, 0, true)]), (16, 0, 0));
        assert_eq!(kinds(true, &[(4, 0, false)]), (4, 0, 0));
        // No L3 reported for any core: nothing to compare against.
        assert_eq!(kinds(true, &[(2, 1, false), (4, 0, false)]), (2, 4, 0));
        // Another vendor's compact cores are not Intel's LP E-cores.
        assert_eq!(kinds(false, &[(4, 1, true), (8, 0, false)]), (4, 8, 0));
        assert_eq!(kinds(false, &[(4, 1, true), (8, 0, true)]), (4, 8, 0));
    }

    fn counts(cpu: &CpuInfo) -> (u32, u32, u32) {
        (
            cpu.performance_cores,
            cpu.efficiency_cores,
            cpu.low_power_cores,
        )
    }

    #[test]
    fn uniform_windows_class_recovers_six_p_and_eight_e_cores_and_their_threads() {
        // The 13600KF's 14 cores / 20 threads, with overlapping processor
        // numbers in two groups so a group-blind lookup cannot pass.
        let threads = (0..12)
            .map(|p| (1, p, 8 + u32::from(p / 2)))
            .chain((0..8).map(|p| (0, p, u32::from(p))))
            .map(|(group, processor, core)| CpuThread {
                group,
                processor,
                core,
                ..Default::default()
            })
            .collect();
        let mut cpu = CpuInfo {
            vendor: "GenuineIntel".into(),
            hybrid: true,
            cores: 14,
            logical: 20,
            threads,
            ..Default::default()
        };
        let mut reads = 0;
        cpu.classify_cores(vec![0; 14], &[true; 14], |t| {
            reads += 1;
            match (t.group, t.processor) {
                (1, 0) => None, // The other SMT sibling is accessible.
                (1, _) => Some(0x40),
                (0, _) => Some(0x20),
                _ => unreachable!(),
            }
        });
        assert_eq!(reads, 15);
        assert_eq!(counts(&cpu), (6, 8, 0));
        assert!(
            cpu.threads
                .iter()
                .all(|t| t.efficient == (t.group == 0) && !t.low_power)
        );
    }

    #[test]
    fn cpuid_fallback_requires_complete_known_types_and_preserves_l3_classification() {
        let mut cpu = CpuInfo {
            vendor: "GenuineIntel".into(),
            hybrid: true,
            threads: (0..3)
                .map(|processor| CpuThread {
                    processor,
                    core: u32::from(processor),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        };
        let l3 = [true, true, false];
        for types in [
            [Some(0x40), Some(0x20), None],
            [Some(0x40), Some(0x20), Some(0x30)],
            [Some(0x40); 3],
            [Some(0x20); 3],
        ] {
            cpu.classify_cores(vec![7; 3], &l3, |t| types[t.processor as usize]);
            assert_eq!(counts(&cpu), (0, 0, 0));
            assert!(cpu.threads.iter().all(|t| !t.efficient && !t.low_power));
        }
        cpu.classify_cores(vec![7; 3], &l3, |t| {
            Some(if t.processor == 0 { 0x40 } else { 0x20 })
        });
        assert_eq!(counts(&cpu), (1, 1, 1));
        assert!(cpu.threads[2].efficient && cpu.threads[2].low_power);
        // Distinct Windows classes already carry the answer.
        let mut reads = 0;
        let mut unused = |_: &CpuThread| {
            reads += 1;
            None
        };
        cpu.classify_cores(vec![3, 3, 2], &l3, &mut unused);
        assert_eq!(counts(&cpu), (2, 0, 1));
        for (vendor, hybrid) in [("AuthenticAMD", true), ("GenuineIntel", false)] {
            cpu.vendor = vendor.into();
            cpu.hybrid = hybrid;
            cpu.classify_cores(vec![0; 3], &l3, &mut unused);
            assert!(cpu.threads.iter().all(|t| !t.efficient && !t.low_power));
        }
        assert_eq!(reads, 0);
    }

    #[test]
    fn virtualization_distinguishes_hyper_v_hosts_from_guests() {
        assert!(virtualization_enabled(true, false, |_| panic!(
            "firmware already available"
        )));
        for (present, max_leaf, interface, privileges, expected) in [
            (
                true,
                0x4000_000c,
                u32::from_le_bytes(*b"Hv#1"),
                2865663,
                true,
            ),
            (
                true,
                0x4000_000a,
                u32::from_le_bytes(*b"Hv#1"),
                32768,
                false,
            ),
            (false, 0x4000_000c, u32::from_le_bytes(*b"Hv#1"), 1, false),
            (true, 0x4000_0001, u32::from_le_bytes(*b"Hv#1"), 1, false),
            (true, 0x4000_000c, 0, 1, false),
        ] {
            let read = |leaf| match leaf {
                0x4000_0000 => [max_leaf, 0, 0, 0],
                0x4000_0001 => [interface, 0, 0, 0],
                0x4000_0003 => [0, privileges, 0, 0],
                _ => panic!("unexpected hypervisor leaf"),
            };
            assert_eq!(virtualization_enabled(false, present, read), expected);
        }
    }

    #[test]
    fn parses_arm64_registry_identifiers_and_feature_sets() {
        assert_eq!(
            parse_arm64_identifier("ARMv8 (64-bit) Family 8 Model 001 Revision 100"),
            Some((8, 0x001, 0x100))
        );
        assert_eq!(
            parse_arm64_identifier("ARMv8 (64-bit) Family 8 Model D4B Revision 0"),
            Some((8, 0xd4b, 0))
        );
        assert_eq!(parse_arm64_identifier("GenuineIntel Family 6"), None);
        let features = arm64_instructions(|id| matches!(id, 29 | 30 | 34 | 43 | 68));
        assert_eq!(
            features,
            vec!["ARMv8", "NEON", "AES", "SHA", "LSE", "DotProd", "BF16"]
        );
    }

    #[test]
    fn base_frequency_prefers_windows_nominal_mhz_over_cpuid_reference_ratio() {
        // Core i9-12900H: Windows reports the 2.50 GHz P-core base clock while
        // CPUID.16H reports the 2900 MHz fused reference ratio.
        assert_eq!(
            select_base_frequency(Some(2500), || Some(2900)),
            (2500, Some("windows"))
        );
        assert_eq!(max_valid_mhz([0, 1800, 2500, 20_000]), Some(2500));
        for missing in [None, Some(0), Some(99), Some(12_001)] {
            assert_eq!(
                select_base_frequency(missing, || Some(2900)),
                (2900, Some("cpuid"))
            );
        }
        assert_eq!(select_base_frequency(None, || Some(0)), (0, None));
    }

    #[test]
    fn cpuid15_tsc_mhz_computes_and_validates_crystal_ratio() {
        // 38.4 MHz crystal * 140 / 2 = 2688.0 MHz.
        assert_eq!(tsc_mhz_from_cpuid15(2, 140, 38_400_000), Some(2688.0));
        // 24.0 MHz crystal * 250 / 2 = 3000.0 MHz.
        assert_eq!(tsc_mhz_from_cpuid15(2, 250, 24_000_000), Some(3000.0));
        assert_eq!(tsc_mhz_from_cpuid15(0, 140, 38_400_000), None);
        assert_eq!(tsc_mhz_from_cpuid15(2, 0, 38_400_000), None);
        assert_eq!(tsc_mhz_from_cpuid15(2, 140, 0), None);
        assert_eq!(tsc_mhz_from_cpuid15(1, 1, 50_000_000), None);
        assert_eq!(tsc_mhz_from_cpuid15(1, 1000, 38_400_000), None);
    }
}
