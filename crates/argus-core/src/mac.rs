//! macOS collection: `libproc` for processes, Mach host statistics for CPU
//! and memory, IOKit for disks and the GPU, and the BSD interface list for
//! network adapters.
//!
//! What the platform does not expose is left absent rather than reported as
//! zero: per-process network traffic, kernel sensors, handle counts and the
//! Windows compression store have no macOS source here.

use std::{
    collections::{HashMap, HashSet},
    ffi::{CStr, CString, c_char, c_int, c_void},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use crate::{
    ExtraCounters, MetaStore,
    collector::{GpuSource, HardwareSource, ProcessSource, SystemSource},
    gpu_process::{GpuAdapters, ProcessGpu},
    hardware::{
        CpuInfo, CpuThread, DiskInfo, DiskStats, GpuInfo, GpuStats, Hardware, MemoryInfo, NicInfo,
        NicStats,
    },
    process::{Facts, ProcessCounters, ProcessExtra, ProcessRow},
    sessions::LogonSession,
    system::{CompressionStore, CycleUsage, SystemStats},
};

// ---------------------------------------------------------------------------
// libproc and Mach FFI

const PROC_ALL_PIDS: u32 = 1;
const PROC_PIDTBSDINFO: c_int = 3;
const PROC_PIDTASKINFO: c_int = 4;
const RUSAGE_INFO_V4: c_int = 4;

const PROCESSOR_CPU_LOAD_INFO: c_int = 2;
const HOST_VM_INFO64: c_int = 4;

const CPU_STATE_MAX: usize = 4;
const CPU_STATE_SYSTEM: usize = 1;
const CPU_STATE_IDLE: usize = 2;
const CPU_STATE_NICE: usize = 3;

/// `SSTOP`, from `sys/proc.h`: the process is stopped (suspended).
const PROC_STATUS_SSTOP: u32 = 4;

const MAX_STRING: usize = 512;

const IFF_LOOPBACK: u32 = 0x8;

const AF_INET: i32 = 2;
const AF_LINK: i32 = 18;
const AF_INET6: i32 = 30;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct ProcBsdInfo {
    flags: u32,
    status: u32,
    xstatus: u32,
    pid: u32,
    ppid: u32,
    uid: u32,
    gid: u32,
    ruid: u32,
    rgid: u32,
    svuid: u32,
    svgid: u32,
    rfu_1: u32,
    comm: [u8; 16],
    name: [u8; 32],
    nfiles: u32,
    pgid: u32,
    pjobc: u32,
    e_tdev: u32,
    e_tpgid: u32,
    nice: i32,
    start_tvsec: u64,
    start_tvusec: u64,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct ProcTaskInfo {
    virtual_size: u64,
    resident_size: u64,
    total_user: u64,
    total_system: u64,
    threads_user: u64,
    threads_system: u64,
    policy: i32,
    faults: i32,
    pageins: i32,
    cow_faults: i32,
    messages_sent: i32,
    messages_received: i32,
    syscalls_mach: i32,
    syscalls_unix: i32,
    csw: i32,
    threadnum: i32,
    numrunning: i32,
    priority: i32,
}

/// The fields of `rusage_info_v4` this collector reads, at their offsets in
/// the SDK's struct; the rest is reserved.
#[repr(C)]
#[derive(Clone, Copy)]
struct RusageInfoV4 {
    uuid: [u8; 16],
    user_time: u64,
    system_time: u64,
    pkg_idle_wkups: u64,
    interrupt_wkups: u64,
    pageins: u64,
    wired_size: u64,
    resident_size: u64,
    phys_footprint: u64,
    proc_start_abstime: u64,
    proc_exit_abstime: u64,
    child_user_time: u64,
    child_system_time: u64,
    child_pkg_idle_wkups: u64,
    child_interrupt_wkups: u64,
    child_pageins: u64,
    child_elapsed_abstime: u64,
    diskio_bytesread: u64,
    diskio_byteswritten: u64,
    reserved: [u8; 296 - 160],
}

/// The fields of `vm_statistics64` this collector reads, at their offsets in
/// the SDK's struct; the rest is reserved. The SDK's struct is larger.
#[repr(C)]
#[derive(Clone, Copy)]
struct VmStatistics64 {
    free_count: u32,
    active_count: u32,
    inactive_count: u32,
    wire_count: u32,
    zero_fill: u64,
    reactivations: u64,
    pageins: u64,
    pageouts: u64,
    faults: u64,
    cow_faults: u64,
    lookups: u64,
    hits: u64,
    purges: u64,
    purgeable_count: u32,
    speculative_count: u32,
    decompressions: u64,
    compressions: u64,
    swapins: u64,
    swapouts: u64,
    compressor_page_count: u32,
    throttled_count: u32,
    external_page_count: u32,
    internal_page_count: u32,
    total_uncompressed_pages_in_compressor: u64,
    reserved: [u8; 416 - 152],
}

impl Default for RusageInfoV4 {
    fn default() -> Self {
        // SAFETY: the struct is plain integers and byte arrays.
        unsafe { std::mem::zeroed() }
    }
}

impl Default for VmStatistics64 {
    fn default() -> Self {
        // SAFETY: the struct is plain integers and byte arrays.
        unsafe { std::mem::zeroed() }
    }
}

#[repr(C)]
struct IfAddrs {
    next: *mut IfAddrs,
    name: *mut c_char,
    flags: u32,
    addr: *mut SockAddr,
    netmask: *mut SockAddr,
    dstaddr: *mut SockAddr,
    data: *mut c_void,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct SockAddr {
    len: u8,
    family: u8,
    data: [u8; 14],
}

/// `struct sockaddr_dl`, `AF_LINK`: the interface name and its MAC address.
#[repr(C)]
#[derive(Clone, Copy)]
struct SockAddrDl {
    len: u8,
    family: u8,
    index: u16,
    kind: u8,
    namelen: u8,
    addrlen: u8,
    slen: u8,
    data: [u8; 12],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct SockAddrIn {
    len: u8,
    family: u8,
    port: u16,
    addr: [u8; 4],
    zero: [u8; 8],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct SockAddrIn6 {
    len: u8,
    family: u8,
    port: u16,
    flowinfo: u32,
    addr: [u8; 16],
    scope_id: u32,
}

/// `struct if_data`: the 32-bit interface counters `getifaddrs` reports.
/// Rates handle their wrapping at 4 GiB.
#[repr(C)]
#[derive(Clone, Copy)]
struct IfData {
    kind: u8,
    typelen: u8,
    physical: u8,
    addrlen: u8,
    hdrlen: u8,
    recvquota: u8,
    xmitquota: u8,
    unused: u8,
    mtu: u32,
    metric: u32,
    baudrate: u32,
    ipackets: u32,
    ierrors: u32,
    opackets: u32,
    oerrors: u32,
    collisions: u32,
    ibytes: u32,
    obytes: u32,
    imcasts: u32,
    omcasts: u32,
    iqdrops: u32,
    noproto: u32,
    reserved: [u8; 96 - 64],
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct XswUsage {
    total: u64,
    avail: u64,
    used: u64,
    pagesize: u32,
    encrypted: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct TimeVal {
    tv_sec: i64,
    tv_usec: c_int,
    _pad: c_int,
}

#[repr(C)]
struct MachTimebaseInfo {
    numer: u32,
    denom: u32,
}

unsafe extern "C" {
    fn sysctlbyname(
        name: *const c_char,
        oldp: *mut c_void,
        oldlenp: *mut usize,
        newp: *mut c_void,
        newlen: usize,
    ) -> c_int;
    fn getifaddrs(ifap: *mut *mut IfAddrs) -> c_int;
    fn freeifaddrs(ifa: *mut IfAddrs);
    fn geteuid() -> u32;
    fn gethostname(name: *mut c_char, namelen: usize) -> c_int;
    fn mach_host_self() -> u32;
    fn mach_timebase_info(info: *mut MachTimebaseInfo) -> c_int;
    fn host_processor_info(
        host: u32,
        flavor: c_int,
        out_processor_count: *mut u32,
        out_processor_info: *mut *mut c_int,
        out_processor_info_count: *mut u32,
    ) -> c_int;
    fn host_statistics64(
        host: u32,
        flavor: c_int,
        info: *mut VmStatistics64,
        count: *mut u32,
    ) -> c_int;
    fn host_page_size(host: u32, page_size: *mut u32) -> c_int;
    fn vm_deallocate(target_task: u32, address: usize, size: usize) -> c_int;
    static mach_task_self_: u32;
}

#[link(name = "proc")]
unsafe extern "C" {
    fn proc_listpids(t: u32, typeinfo: u32, buffer: *mut c_void, buffersize: c_int) -> c_int;
    fn proc_pidinfo(
        pid: c_int,
        flavor: c_int,
        arg: u64,
        buffer: *mut c_void,
        buffersize: c_int,
    ) -> c_int;
    fn proc_pidpath(pid: c_int, buffer: *mut c_void, buffersize: u32) -> c_int;
    fn proc_pid_rusage(pid: c_int, flavor: c_int, buffer: *mut RusageInfoV4) -> c_int;
}

#[repr(C)]
struct Passwd {
    name: *mut c_char,
    passwd: *mut c_char,
    uid: u32,
    gid: u32,
    change: i64,
    class: *mut c_char,
    gecos: *mut c_char,
    dir: *mut c_char,
    shell: *mut c_char,
    expire: i64,
}

unsafe extern "C" {
    fn getpwuid(uid: u32) -> *mut Passwd;
}

fn c_string(name: &str) -> CString {
    CString::new(name).expect("a name without a NUL")
}

fn sysctl_bytes(name: &str) -> Option<Vec<u8>> {
    let name = c_string(name);
    let mut size = 0usize;
    if unsafe {
        sysctlbyname(
            name.as_ptr(),
            std::ptr::null_mut(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    } != 0
        || size == 0
    {
        return None;
    }
    let mut bytes = vec![0u8; size];
    let ok = unsafe {
        sysctlbyname(
            name.as_ptr(),
            bytes.as_mut_ptr().cast(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    } == 0;
    ok.then(|| {
        bytes.truncate(size);
        bytes
    })
}

fn sysctl_u64(name: &str) -> Option<u64> {
    let bytes = sysctl_bytes(name)?;
    match bytes.len() {
        4 => Some(u64::from(u32::from_ne_bytes(bytes[..4].try_into().ok()?))),
        8 => Some(u64::from_ne_bytes(bytes[..8].try_into().ok()?)),
        _ => None,
    }
}

fn sysctl_string(name: &str) -> Option<String> {
    let bytes = sysctl_bytes(name)?;
    let end = bytes.iter().position(|b| *b == 0).unwrap_or(bytes.len());
    String::from_utf8(bytes[..end].to_vec()).ok()
}

fn sysctl<T: Copy>(name: &str) -> Option<T> {
    let bytes = sysctl_bytes(name)?;
    if bytes.len() < std::mem::size_of::<T>() {
        return None;
    }
    Some(unsafe { std::ptr::read_unaligned(bytes.as_ptr().cast::<T>()) })
}

/// Converts Mach absolute time ticks to nanoseconds.
#[derive(Clone, Copy)]
struct Timebase {
    numer: u64,
    denom: u64,
}

impl Timebase {
    fn new() -> Self {
        let mut info = MachTimebaseInfo { numer: 1, denom: 1 };
        unsafe { mach_timebase_info(&mut info) };
        if info.numer == 0 || info.denom == 0 {
            return Self { numer: 1, denom: 1 };
        }
        Self {
            numer: u64::from(info.numer),
            denom: u64::from(info.denom),
        }
    }

    fn nanos(self, ticks: u64) -> u64 {
        // Both factors are small (24 MHz on Apple silicon), so a lifetime
        // counter's product fits in 64 bits by a wide margin.
        ticks.saturating_mul(self.numer) / self.denom
    }
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or_default()
}

fn c_array(bytes: &[u8]) -> Option<String> {
    let end = bytes.iter().position(|b| *b == 0).unwrap_or(bytes.len());
    (end > 0).then(|| String::from_utf8_lossy(&bytes[..end]).into_owned())
}

// ---------------------------------------------------------------------------
// System: CPU and memory

pub struct MacSystem {
    logical_cpus: u32,
    page_size: u64,
    total_memory: u64,
    host: u32,
    base_cpu: Option<Vec<[u32; CPU_STATE_MAX]>>,
    boot_ms: i64,
    uids: Arc<Mutex<HashSet<u32>>>,
}

impl MacSystem {
    pub fn new() -> Self {
        let host = unsafe { mach_host_self() };
        let logical_cpus = sysctl_u64("hw.logicalcpu").unwrap_or(1) as u32;
        let mut page_size = 0u32;
        if unsafe { host_page_size(host, &mut page_size) } != 0 || page_size == 0 {
            page_size = sysctl_u64("hw.pagesize").unwrap_or(4096) as u32;
        }
        let boot_ms = sysctl::<TimeVal>("kern.boottime")
            .map(|tv| tv.tv_sec.saturating_mul(1000) + i64::from(tv.tv_usec) / 1000)
            .unwrap_or(0);
        let uids = Arc::new(Mutex::new(HashSet::new()));
        uids.lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(unsafe { geteuid() });
        Self {
            logical_cpus,
            page_size: u64::from(page_size),
            total_memory: sysctl_u64("hw.memsize").unwrap_or(0),
            host,
            base_cpu: None,
            boot_ms,
            uids,
        }
    }

    fn cpu_sample(&mut self) -> (f32, f32, Vec<Option<f32>>, Vec<Option<f32>>) {
        let mut count = 0u32;
        let mut info: *mut c_int = std::ptr::null_mut();
        let mut info_count = 0u32;
        let kr = unsafe {
            host_processor_info(
                self.host,
                PROCESSOR_CPU_LOAD_INFO,
                &mut count,
                &mut info,
                &mut info_count,
            )
        };
        if kr != 0 || info.is_null() {
            return (0., 0., Vec::new(), Vec::new());
        }
        let ticks = unsafe { std::slice::from_raw_parts(info as *const u32, info_count as usize) };
        let cpus = (ticks.len() / CPU_STATE_MAX).min(count as usize);
        let mut current = Vec::with_capacity(cpus);
        for cpu in 0..cpus {
            let base = cpu * CPU_STATE_MAX;
            current.push([
                ticks[base],
                ticks[base + 1],
                ticks[base + 2],
                ticks[base + 3],
            ]);
        }
        unsafe {
            vm_deallocate(
                mach_task_self_,
                info as usize,
                info_count as usize * std::mem::size_of::<c_int>(),
            );
        }
        let previous = self.base_cpu.replace(current.clone());
        let Some(previous) = previous.filter(|previous| previous.len() == current.len()) else {
            return (0., 0., vec![None; cpus], vec![None; cpus]);
        };
        let mut cores = Vec::with_capacity(cpus);
        let mut kernel = Vec::with_capacity(cpus);
        let mut total_busy = 0u64;
        let mut total_kernel = 0u64;
        for (now, before) in current.iter().zip(&previous) {
            let mut busy = 0u64;
            let mut kernel_ticks = 0u64;
            let mut all = 0u64;
            for index in 0..CPU_STATE_MAX {
                let delta = now[index].wrapping_sub(before[index]) as u64;
                all += delta;
                if index != CPU_STATE_IDLE {
                    busy += delta;
                }
                if index == CPU_STATE_SYSTEM || index == CPU_STATE_NICE {
                    kernel_ticks += delta;
                }
            }
            if all == 0 {
                cores.push(None);
                kernel.push(None);
                continue;
            }
            total_busy += busy;
            total_kernel += kernel_ticks;
            cores.push(Some((busy as f64 / all as f64 * 100.) as f32));
            kernel.push(Some((kernel_ticks as f64 / all as f64 * 100.) as f32));
        }
        let cpu = cores.iter().flatten().copied().sum::<f32>() / cores.len().max(1) as f32;
        let cpu_kernel = if total_busy == 0 {
            0.
        } else {
            (total_kernel as f64 / total_busy as f64 * 100.) as f32
        };
        (cpu, cpu_kernel, cores, kernel)
    }

    fn vm_sample(&mut self) -> Option<VmStatistics64> {
        let mut stats = VmStatistics64::default();
        let mut count = (std::mem::size_of::<VmStatistics64>() / 4) as u32;
        let kr = unsafe {
            host_statistics64(
                self.host,
                HOST_VM_INFO64,
                &mut stats as *mut VmStatistics64,
                &mut count,
            )
        };
        (kr == 0).then_some(stats)
    }
}

impl Default for MacSystem {
    fn default() -> Self {
        Self::new()
    }
}

impl SystemSource for MacSystem {
    fn sample(&mut self) -> SystemStats {
        let (cpu, cpu_kernel, cores, core_kernel) = self.cpu_sample();
        let mut stats = SystemStats {
            cpu,
            cpu_kernel,
            cores,
            core_kernel,
            logical_cpus: self.logical_cpus,
            mem_total: self.total_memory,
            uptime_ms: (now_ms() - self.boot_ms).max(0) as u64,
            ..SystemStats::default()
        };
        if let Some(vm) = self.vm_sample() {
            let page = self.page_size;
            let pages = |count: u32| u64::from(count) * page;
            // Activity Monitor's "Memory Used": app memory (internal pages
            // that can still be purged), wired and compressed.
            let app = pages(vm.internal_page_count.saturating_sub(vm.purgeable_count));
            let wired = pages(vm.wire_count);
            let compressed = pages(vm.compressor_page_count);
            let used = app.saturating_add(wired).saturating_add(compressed);
            stats.mem_used = used.min(self.total_memory);
            stats.mem_available = self.total_memory.saturating_sub(stats.mem_used);
            stats.cached = pages(
                vm.external_page_count
                    .saturating_add(vm.purgeable_count)
                    .saturating_add(vm.speculative_count),
            );
        }
        if let Some(swap) = sysctl::<XswUsage>("vm.swapusage") {
            stats.commit_used = stats.mem_used.saturating_add(swap.used);
            stats.commit_limit = self.total_memory.saturating_add(swap.total);
        }
        stats
    }

    fn logical_cpus(&self) -> u32 {
        self.logical_cpus
    }

    fn precise_idle_fraction(&self) -> Option<f64> {
        // The idle-cycle tracker is Windows-only; the time counters are used.
        None
    }

    fn compression_store(&self) -> Option<CompressionStore> {
        None
    }

    fn sessions(&mut self) -> Vec<LogonSession> {
        let current = unsafe { geteuid() };
        let uids: Vec<u32> = {
            let uids = self.uids.lock().unwrap_or_else(|e| e.into_inner());
            let mut uids: Vec<u32> = uids.iter().copied().filter(|uid| *uid != 0).collect();
            uids.sort_unstable();
            uids
        };
        let mut hostname = vec![0u8; 256];
        let domain: Arc<str> = if unsafe { gethostname(hostname.as_mut_ptr().cast(), 256) } == 0 {
            let end = hostname.iter().position(|b| *b == 0).unwrap_or(0);
            String::from_utf8_lossy(&hostname[..end]).into()
        } else {
            "localhost".into()
        };
        uids.into_iter()
            .map(|uid| LogonSession {
                // Users are their own session: `uid + 1`, so that session 0
                // stays the system's (root's).
                id: uid.saturating_add(1),
                user: user_name(uid),
                domain: domain.clone(),
                current: uid == current,
                disconnected: false,
            })
            .collect()
    }
}

fn session_id(uid: u32) -> u32 {
    if uid == 0 { 0 } else { uid.saturating_add(1) }
}

fn user_name(uid: u32) -> Arc<str> {
    let entry = unsafe { getpwuid(uid) };
    if !entry.is_null() {
        let name = unsafe { (*entry).name };
        if !name.is_null() {
            return unsafe { CStr::from_ptr(name) }
                .to_string_lossy()
                .into_owned()
                .into();
        }
    }
    format!("uid {uid}").into()
}

// ---------------------------------------------------------------------------
// Processes

struct CachedProc {
    birth_ms: i64,
    name: Arc<str>,
    path: Option<Arc<str>>,
}

#[derive(Clone, Copy)]
struct PrevProc {
    birth_ms: i64,
    user_ticks: u64,
    system_ticks: u64,
    disk_read: u64,
    disk_write: u64,
    faults: u64,
    pageins: u64,
    csw: u64,
    at: Instant,
}

pub struct MacProcesses {
    logical_cpus: u32,
    timebase: Timebase,
    prev: HashMap<u32, PrevProc>,
    cached: HashMap<u32, CachedProc>,
    uids: Arc<Mutex<HashSet<u32>>>,
    started: Option<Instant>,
    sequence: AtomicU64,
    extra: ExtraCounters,
    app_windows: HashSet<u32>,
    last_window_scan: Option<Instant>,
}

impl MacProcesses {
    fn new(uids: Arc<Mutex<HashSet<u32>>>) -> Self {
        Self {
            logical_cpus: 1,
            timebase: Timebase::new(),
            prev: HashMap::new(),
            cached: HashMap::new(),
            uids,
            started: None,
            sequence: AtomicU64::new(0),
            extra: ExtraCounters::Off,
            app_windows: HashSet::new(),
            last_window_scan: None,
        }
    }

    fn pids(&self) -> Vec<u32> {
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

    fn sample_one(&mut self, pid: u32, now: Instant) -> Option<ProcessRow> {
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
        if got <= 0 {
            return None;
        }
        let mut task = ProcTaskInfo::default();
        unsafe {
            proc_pidinfo(
                pid as c_int,
                PROC_PIDTASKINFO,
                0,
                (&raw mut task).cast(),
                std::mem::size_of::<ProcTaskInfo>() as c_int,
            );
        }
        let mut usage = RusageInfoV4::default();
        let usage_got = unsafe { proc_pid_rusage(pid as c_int, RUSAGE_INFO_V4, &mut usage) } == 0;
        let birth_ms = bsd
            .start_tvsec
            .saturating_mul(1000)
            .saturating_add(bsd.start_tvusec / 1000) as i64;
        let (name, path) = self.names(pid, birth_ms, &bsd);
        let previous = self
            .prev
            .get(&pid)
            .copied()
            .filter(|previous| previous.birth_ms == birth_ms);
        let interval =
            previous.map(|previous| now.duration_since(previous.at).as_secs_f64().max(0.001));
        let mut cpu = 0.;
        let mut cpu_kernel = 0.;
        let mut disk_read = None;
        let mut disk_write = None;
        let mut rates = None;
        if let (Some(previous), Some(interval)) = (previous, interval)
            && usage_got
        {
            let user = usage.user_time.saturating_sub(previous.user_ticks);
            let system = usage.system_time.saturating_sub(previous.system_ticks);
            let used = self.timebase.nanos(user.saturating_add(system));
            cpu = used as f64 / 1e9 / interval / f64::from(self.logical_cpus) * 100.;
            cpu_kernel = if used == 0 {
                0.
            } else {
                self.timebase.nanos(system) as f64 / used as f64
            };
            disk_read = Some(bytes_per_second(
                usage.diskio_bytesread.saturating_sub(previous.disk_read),
                interval,
            ));
            disk_write = Some(bytes_per_second(
                usage
                    .diskio_byteswritten
                    .saturating_sub(previous.disk_write),
                interval,
            ));
            rates = Some((interval, previous));
        }
        if usage_got {
            self.prev.insert(
                pid,
                PrevProc {
                    birth_ms,
                    user_ticks: usage.user_time,
                    system_ticks: usage.system_time,
                    disk_read: usage.diskio_bytesread,
                    disk_write: usage.diskio_byteswritten,
                    faults: u64::try_from(task.faults).unwrap_or(0),
                    pageins: u64::try_from(task.pageins).unwrap_or(0),
                    csw: u64::try_from(task.csw).unwrap_or(0),
                    at: now,
                },
            );
        }
        let cpu_percent = cpu as f32;
        let mut row = ProcessRow {
            listed_by_roster: true,
            sequence_number: Some(self.sequence.fetch_add(1, Ordering::Relaxed)),
            instance_key: Some(format!("{pid}:{birth_ms}").into()),
            pid,
            ppid: bsd.ppid,
            create_time: birth_ms.into(),
            name,
            path,
            facts: Facts {
                elevated: Some(bsd.uid == 0),
                ..Facts::default()
            },
            cpu: cpu_percent,
            cpu_time: self
                .timebase
                .nanos(usage.user_time.saturating_add(usage.system_time))
                / 1_000_000,
            counters: ProcessCounters {
                virtual_size: task.virtual_size,
                page_faults: u32::try_from(task.faults).unwrap_or(0),
                ..ProcessCounters::default()
            },
            private_ws: usage.phys_footprint,
            working_set: task.resident_size,
            commit: task.virtual_size,
            io_read: disk_read.unwrap_or(0),
            io_write: disk_write.unwrap_or(0),
            disk_read,
            disk_write,
            threads: task.threadnum.max(0) as u32,
            session_id: session_id(bsd.uid),
            base_priority: task.priority,
            suspended: bsd.status == PROC_STATUS_SSTOP,
            app_window: self.app_windows.contains(&pid),
            ..ProcessRow::default()
        };
        if let Some((interval, previous)) = rates
            && extra_covers(&self.extra, pid)
        {
            let faults = u64::try_from(task.faults)
                .unwrap_or(0)
                .saturating_sub(previous.faults);
            let pageins = u64::try_from(task.pageins)
                .unwrap_or(0)
                .saturating_sub(previous.pageins);
            let csw = u64::try_from(task.csw)
                .unwrap_or(0)
                .saturating_sub(previous.csw);
            row.extra = Some(Box::new(ProcessExtra {
                cpu_user: cpu_percent * (1. - cpu_kernel) as f32,
                cpu_kernel: cpu_percent * cpu_kernel as f32,
                shared_ws: task.resident_size.saturating_sub(usage.phys_footprint),
                hard_faults: u32::try_from(pageins).unwrap_or(0),
                page_fault_rate: (faults as f64 / interval) as u64,
                hard_fault_rate: (pageins as f64 / interval) as u64,
                context_switch_rate: (csw as f64 / interval) as u64,
                context_switches: u64::try_from(task.csw).unwrap_or(0),
                peak_threads: row.threads,
                disk_read_total: Some(usage.diskio_bytesread),
                disk_write_total: Some(usage.diskio_byteswritten),
                runtime: Some((now_ms() - birth_ms).max(0) as u64),
                ..ProcessExtra::default()
            }));
        }
        Some(row)
    }

    fn names(
        &mut self,
        pid: u32,
        birth_ms: i64,
        bsd: &ProcBsdInfo,
    ) -> (Arc<str>, Option<Arc<str>>) {
        if let Some(cached) = self.cached.get(&pid)
            && cached.birth_ms == birth_ms
        {
            return (cached.name.clone(), cached.path.clone());
        }
        let mut path_buffer = vec![0u8; 4096];
        let path_len = unsafe {
            proc_pidpath(
                pid as c_int,
                path_buffer.as_mut_ptr().cast(),
                path_buffer.len() as u32,
            )
        };
        let path = (path_len > 0).then(|| {
            Arc::<str>::from(
                String::from_utf8_lossy(&path_buffer[..path_len as usize]).into_owned(),
            )
        });
        let comm = c_array(&bsd.name)
            .or_else(|| c_array(&bsd.comm))
            .unwrap_or_default();
        let name: Arc<str> = path
            .as_deref()
            .and_then(|path| path.rsplit('/').next())
            .filter(|name| !name.is_empty())
            .map(Arc::from)
            .unwrap_or_else(|| Arc::from(comm.as_str()));
        self.cached.insert(
            pid,
            CachedProc {
                birth_ms,
                name: name.clone(),
                path: path.clone(),
            },
        );
        (name, path)
    }

    fn scan_windows(&mut self, now: Instant) {
        if self
            .last_window_scan
            .is_some_and(|last| now.duration_since(last) < Duration::from_secs(2))
        {
            return;
        }
        self.last_window_scan = Some(now);
        self.app_windows = window_owner_pids().into_iter().collect();
    }
}

fn extra_covers(extra: &ExtraCounters, pid: u32) -> bool {
    match extra {
        ExtraCounters::Off => false,
        ExtraCounters::All => true,
        ExtraCounters::Processes(pids) => pids.binary_search(&pid).is_ok(),
    }
}

fn bytes_per_second(bytes: u64, seconds: f64) -> u64 {
    if seconds > 0. {
        (bytes as f64 / seconds) as u64
    } else {
        0
    }
}

/// 32-bit interface counters wrap at 4 GiB.
fn counter_rate(now: u32, before: u32, seconds: f64) -> u64 {
    if seconds <= 0. {
        return 0;
    }
    (f64::from(now.wrapping_sub(before)) / seconds) as u64
}

impl ProcessSource for MacProcesses {
    fn sample_started(&self) -> Option<Instant> {
        self.started
    }

    fn set_extra_counters(&mut self, rows: ExtraCounters) {
        self.extra = rows;
    }

    fn set_background(&mut self, _background: bool) {}

    fn prefetch(&mut self, logical_cpus: u32) {
        self.logical_cpus = logical_cpus.max(1);
    }

    fn sample(
        &mut self,
        logical_cpus: u32,
        _precise_idle_fraction: Option<f64>,
    ) -> Vec<ProcessRow> {
        self.logical_cpus = logical_cpus.max(1);
        let started = Instant::now();
        self.started = Some(started);
        let mut pids = self.pids();
        pids.sort_unstable();
        self.scan_windows(started);
        let mut rows = Vec::with_capacity(pids.len());
        for pid in pids {
            if let Some(row) = self.sample_one(pid, started) {
                rows.push(row);
            }
        }
        let seen: HashSet<u32> = rows.iter().map(|row| row.pid).collect();
        self.prev.retain(|pid, _| seen.contains(pid));
        self.cached.retain(|pid, _| seen.contains(pid));
        {
            let mut uids = self.uids.lock().unwrap_or_else(|e| e.into_inner());
            for row in &rows {
                // A row's session carries its user id: `uid + 1`, or 0.
                uids.insert(row.session_id.saturating_sub(1));
            }
        }
        rows
    }

    fn cycle_usage(&self) -> Option<&CycleUsage> {
        None
    }

    fn app_window_owners(&self) -> HashSet<u32> {
        self.app_windows.clone()
    }
}

// ---------------------------------------------------------------------------
// Per-process GPU usage

/// macOS exposes no per-process GPU engine counters here: the tracker stays
/// off rather than reporting zero usage for every row.
pub struct MacGpuProcesses;

impl GpuSource for MacGpuProcesses {
    fn sample(&mut self) -> HashMap<u32, ProcessGpu> {
        HashMap::new()
    }

    fn memory_available(&self) -> [bool; 2] {
        [false, false]
    }

    fn unknown_adapters(&self) -> &HashSet<u64> {
        static EMPTY: std::sync::LazyLock<HashSet<u64>> = std::sync::LazyLock::new(HashSet::new);
        &EMPTY
    }

    fn set_adapters(&mut self, _adapters: GpuAdapters) {}
}

// ---------------------------------------------------------------------------
// Hardware: CPU identity, disks, network adapters and the GPU

pub struct MacHardware {
    cpu: Arc<CpuInfo>,
    memory: Arc<MemoryInfo>,
    disks: HashMap<String, DiskPrev>,
    nics: HashMap<String, NicPrev>,
}

struct DiskPrev {
    counters: Option<((u64, u64, u64), Instant)>,
}

struct NicPrev {
    counters: Option<((u32, u32), Instant)>,
}

impl MacHardware {
    pub fn new() -> Self {
        let cpu = Arc::new(cpu_info());
        let memory = Arc::new(MemoryInfo {
            installed: sysctl_u64("hw.memsize").unwrap_or(0),
            ..MemoryInfo::default()
        });
        Self {
            cpu,
            memory,
            disks: HashMap::new(),
            nics: HashMap::new(),
        }
    }

    fn disks(&mut self, now: Instant) -> Vec<DiskStats> {
        let entries = services("IOBlockStorageDriver");
        let mut collected = Vec::with_capacity(entries.len());
        for driver in entries {
            let statistics = dictionary_of(driver, "Statistics");
            let bytes_read = statistics
                .and_then(|statistics| dictionary(statistics, "Bytes (Read)"))
                .and_then(number)
                .unwrap_or(0) as u64;
            let bytes_written = statistics
                .and_then(|statistics| dictionary(statistics, "Bytes (Write)"))
                .and_then(number)
                .unwrap_or(0) as u64;
            let busy_ns = statistics
                .map(|statistics| {
                    let read = dictionary(statistics, "Total Time (Read)")
                        .and_then(number)
                        .unwrap_or(0);
                    let write = dictionary(statistics, "Total Time (Write)")
                        .and_then(number)
                        .unwrap_or(0);
                    read.max(0).saturating_add(write.max(0)) as u64
                })
                .unwrap_or(0);
            if let Some(statistics) = statistics {
                release(statistics);
            }
            let identity = disk_identity(driver);
            release_object(driver);
            let Some(identity) = identity else {
                continue;
            };
            collected.push((identity, (bytes_read, bytes_written, busy_ns)));
        }
        let mut stats = Vec::with_capacity(collected.len());
        for (index, ((model, size, bus, ssd, removable), counters)) in
            collected.into_iter().enumerate()
        {
            let key = format!("{index}:{model}:{size}");
            let previous = self
                .disks
                .entry(key.clone())
                .or_insert(DiskPrev { counters: None });
            let (read, write, active) = match previous.counters.replace((counters, now)) {
                Some(((before_read, before_write, before_busy), at)) => {
                    let dt = now.duration_since(at).as_secs_f64().max(0.001);
                    (
                        Some(bytes_per_second(counters.0.saturating_sub(before_read), dt)),
                        Some(bytes_per_second(
                            counters.1.saturating_sub(before_write),
                            dt,
                        )),
                        Some(
                            ((counters.2.saturating_sub(before_busy)) as f64 / (dt * 1e9) * 100.)
                                .clamp(0., 100.) as f32,
                        ),
                    )
                }
                None => (None, None, None),
            };
            let info = Arc::new(DiskInfo {
                index: index as u32,
                history_id: key.clone(),
                model,
                size,
                bus,
                ssd,
                removable,
                volumes: Vec::new(),
            });
            stats.push(DiskStats {
                info,
                active,
                read,
                write,
                ..DiskStats::default()
            });
        }
        self.disks
            .retain(|key, _| stats.iter().any(|disk| &disk.info.history_id == key));
        stats
    }

    fn gpus(&mut self) -> Vec<GpuStats> {
        let entries = services("IOAccelerator");
        let mut stats = Vec::with_capacity(entries.len());
        for (index, accelerator) in entries.into_iter().enumerate() {
            let properties = dictionary_all(accelerator);
            let model = properties
                .and_then(|properties| dictionary(properties, "model"))
                .and_then(string)
                .unwrap_or_else(|| self.cpu.name.clone());
            let performance =
                properties.and_then(|properties| dictionary(properties, "PerformanceStatistics"));
            let utilization = performance
                .and_then(|performance| dictionary(performance, "Device Utilization %"))
                .and_then(number)
                .map(|value| value.clamp(0, 100) as f32)
                .unwrap_or(0.);
            let allocated = performance
                .and_then(|performance| dictionary(performance, "Alloc system memory"))
                .and_then(number)
                .unwrap_or(0) as u64;
            let in_use = performance
                .and_then(|performance| dictionary(performance, "In use system memory"))
                .and_then(number)
                .unwrap_or(0) as u64;
            if let Some(properties) = properties {
                release(properties);
            }
            release_object(accelerator);
            let info = Arc::new(GpuInfo {
                id: index.to_string(),
                history_id: Some(format!("mac-gpu-{index}")),
                name: model,
                dedicated_total: 0,
                shared_total: allocated,
                engines: Vec::new(),
                ..GpuInfo::default()
            });
            stats.push(GpuStats {
                info,
                util: utilization,
                engines: Vec::new(),
                dedicated_used: 0,
                shared_used: in_use.min(allocated),
                ..GpuStats::default()
            });
        }
        stats
    }

    fn nics(&mut self, now: Instant) -> Vec<NicStats> {
        let Some(interfaces) = interfaces() else {
            return Vec::new();
        };
        let mut stats = Vec::new();
        for interface in interfaces {
            if interface.flags & IFF_LOOPBACK != 0 {
                continue;
            }
            // AirDrop, AWDL, link-local Wi-Fi and Thunderbolt pseudo
            // interfaces are not adapters a user manages.
            const INTERNAL: [&str; 8] =
                ["awdl", "llw", "anpi", "ap", "nan", "bridge", "gif", "stf"];
            if INTERNAL
                .iter()
                .any(|prefix| interface.name.starts_with(prefix))
            {
                continue;
            }
            let Some(data) = interface.data else {
                continue;
            };
            // macOS lists every potential interface, including dormant
            // Thunderbolt ports and tunnels. An adapter without an address
            // and without traffic has never carried anything; showing it
            // only pads the adapter list.
            let addressed = !interface.ipv4.is_empty()
                || interface
                    .ipv6
                    .iter()
                    .any(|address| !address.starts_with("fe80:"));
            if !addressed && data.counters.0 == 0 && data.counters.1 == 0 {
                continue;
            }
            let previous = self
                .nics
                .entry(interface.name.clone())
                .or_insert(NicPrev { counters: None });
            let (rx, tx) = match previous.counters.replace((data.counters, now)) {
                Some(((before_rx, before_tx), at)) => {
                    let dt = now.duration_since(at).as_secs_f64().max(0.001);
                    (
                        counter_rate(data.counters.0, before_rx, dt),
                        counter_rate(data.counters.1, before_tx, dt),
                    )
                }
                None => (0, 0),
            };
            let info = Arc::new(NicInfo {
                id: interface.name.clone(),
                history_guid: interface.name.clone(),
                name: interface.name.clone(),
                description: interface.name.clone(),
                kind: interface_kind(&interface.name),
                link_speed: u64::from(data.baudrate),
                mac: data.mac,
                ipv4: interface.ipv4,
                ipv6: interface.ipv6,
            });
            stats.push(NicStats { info, rx, tx });
        }
        self.nics
            .retain(|name, _| stats.iter().any(|stats| stats.info.id == *name));
        stats
    }
}

impl Default for MacHardware {
    fn default() -> Self {
        Self::new()
    }
}

impl HardwareSource for MacHardware {
    fn sample(&mut self, _busy_gpus: &[u64]) -> Hardware {
        let now = Instant::now();
        let disks = self.disks(now);
        let nics = self.nics(now);
        let gpus = self.gpus();
        Hardware {
            cpu: self.cpu.clone(),
            memory: self.memory.clone(),
            disks,
            nics,
            gpus,
            ..Hardware::default()
        }
    }

    fn gpu_node_engine(&self, _luid: u64, _node: u32) -> Option<usize> {
        None
    }

    fn refresh_gpus(&mut self, _unknown: &HashSet<u64>) {}

    fn gpu_adapters(&self) -> GpuAdapters {
        GpuAdapters::default()
    }
}

fn interface_kind(name: &str) -> &'static str {
    if name.starts_with("utun")
        || name.starts_with("bridge")
        || name.starts_with("gif")
        || name.starts_with("stf")
        || name.starts_with("awdl")
        || name.starts_with("llw")
        || name.starts_with("p2p")
    {
        "virtual"
    } else {
        "other"
    }
}

fn cpu_info() -> CpuInfo {
    let name = sysctl_string("machdep.cpu.brand_string")
        .or_else(|| sysctl_string("hw.model"))
        .unwrap_or_default();
    let apple = name.starts_with("Apple");
    let vendor = if apple {
        "Apple".to_owned()
    } else {
        sysctl_string("machdep.cpu.vendor").unwrap_or_default()
    };
    let logical = sysctl_u64("hw.logicalcpu").unwrap_or(1) as u32;
    let cores = sysctl_u64("hw.physicalcpu").unwrap_or(1) as u32;
    let performance = sysctl_u64("hw.perflevel0.physicalcpu").unwrap_or(0) as u32;
    let efficiency = sysctl_u64("hw.perflevel1.physicalcpu").unwrap_or(0) as u32;
    let cache = |name: &str| sysctl_u64(name).unwrap_or(0);
    let threads = (0..logical)
        .map(|index| CpuThread {
            group: 0,
            processor: u8::try_from(index).unwrap_or(0),
            core: if cores == 0 { index } else { index % cores },
            // Performance levels list the performance cores first.
            efficient: performance > 0 && index >= performance,
            low_power: false,
        })
        .collect();
    CpuInfo {
        name,
        vendor,
        family: sysctl_u64("machdep.cpu.family").unwrap_or(0) as u32,
        model: sysctl_u64("machdep.cpu.model").unwrap_or(0) as u32,
        stepping: sysctl_u64("machdep.cpu.stepping").unwrap_or(0) as u32,
        base_mhz: sysctl_u64("hw.cpufrequency")
            .map(|hz| (hz / 1_000_000).min(u64::from(u32::MAX)) as u32)
            .unwrap_or(0),
        hybrid: efficiency > 0,
        sockets: 1,
        cores,
        performance_cores: performance,
        efficiency_cores: efficiency,
        logical,
        l1: cache("hw.l1dcachesize"),
        l2: cache("hw.l2cachesize"),
        l3: cache("hw.l3cachesize"),
        threads,
        virtualization: sysctl_u64("kern.hv_support").is_some_and(|value| value == 1),
        ..CpuInfo::default()
    }
}

// ---------------------------------------------------------------------------
// IOKit and CoreFoundation

type CFTypeRef = *const c_void;
type CFStringRef = *const c_void;
type CFDictionaryRef = *const c_void;
type CFArrayRef = *const c_void;
type CFAllocatorRef = *const c_void;
type CFMutableDictionaryRef = *mut c_void;
type IoObject = u32;

const UTF8: u32 = 0x0800_0100;
const SINT64: c_int = 4;

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFStringCreateWithCString(
        allocator: CFAllocatorRef,
        text: *const c_char,
        encoding: u32,
    ) -> CFStringRef;
    fn CFStringGetCString(
        string: CFStringRef,
        buffer: *mut c_char,
        size: isize,
        encoding: u32,
    ) -> u8;
    fn CFStringGetLength(string: CFStringRef) -> isize;
    fn CFStringGetTypeID() -> usize;
    fn CFBooleanGetTypeID() -> usize;
    fn CFBooleanGetValue(value: CFTypeRef) -> u8;
    fn CFNumberGetTypeID() -> usize;
    fn CFGetTypeID(value: CFTypeRef) -> usize;
    fn CFNumberGetValue(number: CFTypeRef, kind: c_int, value: *mut c_void) -> u8;
    fn CFDictionaryGetValue(dictionary: CFDictionaryRef, key: *const c_void) -> CFTypeRef;
    fn CFArrayGetCount(array: CFArrayRef) -> isize;
    fn CFArrayGetValueAtIndex(array: CFArrayRef, index: isize) -> CFTypeRef;
    fn CFRelease(value: CFTypeRef);
}

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IOServiceMatching(name: *const c_char) -> CFMutableDictionaryRef;
    fn IOServiceGetMatchingServices(
        main_port: u32,
        matching: CFMutableDictionaryRef,
        existing: *mut IoObject,
    ) -> c_int;
    fn IOIteratorNext(iterator: IoObject) -> IoObject;
    fn IOObjectRelease(object: IoObject) -> c_int;
    fn IOObjectConformsTo(object: IoObject, class_name: *const c_char) -> u8;
    fn IORegistryEntryCreateCFProperties(
        entry: IoObject,
        properties: *mut CFMutableDictionaryRef,
        allocator: CFAllocatorRef,
        options: u32,
    ) -> c_int;
    fn IORegistryEntryCreateCFProperty(
        entry: IoObject,
        key: CFStringRef,
        allocator: CFAllocatorRef,
        options: u32,
    ) -> CFTypeRef;
    fn IORegistryEntryGetParentEntry(
        entry: IoObject,
        plane: *const c_char,
        parent: *mut IoObject,
    ) -> c_int;
    fn IORegistryEntryGetName(entry: IoObject, name: *mut c_char) -> c_int;
    fn IORegistryEntryGetChildIterator(
        entry: IoObject,
        plane: *const c_char,
        iterator: *mut IoObject,
    ) -> c_int;
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGWindowListCopyWindowInfo(option: u32, relative_to_window: u32) -> CFArrayRef;
}

fn cf_string(text: &str) -> CFStringRef {
    let text = c_string(text);
    unsafe { CFStringCreateWithCString(std::ptr::null(), text.as_ptr(), UTF8) }
}

fn release(value: CFTypeRef) {
    if !value.is_null() {
        unsafe { CFRelease(value) };
    }
}

fn release_object(object: IoObject) {
    if object != 0 {
        unsafe { IOObjectRelease(object) };
    }
}

fn services(class: &str) -> Vec<IoObject> {
    let class = c_string(class);
    let matching = unsafe { IOServiceMatching(class.as_ptr()) };
    if matching.is_null() {
        return Vec::new();
    }
    let mut iterator: IoObject = 0;
    if unsafe { IOServiceGetMatchingServices(0, matching, &mut iterator) } != 0 {
        return Vec::new();
    }
    let mut entries = Vec::new();
    loop {
        let entry = unsafe { IOIteratorNext(iterator) };
        if entry == 0 {
            break;
        }
        entries.push(entry);
    }
    release_object(iterator);
    entries
}

/// The entry's properties, retained; release them when done.
fn dictionary_all(entry: IoObject) -> Option<CFMutableDictionaryRef> {
    let mut dictionary: CFMutableDictionaryRef = std::ptr::null_mut();
    let kr =
        unsafe { IORegistryEntryCreateCFProperties(entry, &mut dictionary, std::ptr::null(), 0) };
    (kr == 0 && !dictionary.is_null()).then_some(dictionary)
}

/// A property of the entry, retained; release it when done.
fn property(entry: IoObject, name: &str) -> CFTypeRef {
    let key = cf_string(name);
    if key.is_null() {
        return std::ptr::null();
    }
    let value = unsafe { IORegistryEntryCreateCFProperty(entry, key, std::ptr::null(), 0) };
    release(key);
    value
}

/// A property of the entry that is a dictionary, retained.
fn dictionary_of(entry: IoObject, name: &str) -> Option<CFTypeRef> {
    let value = property(entry, name);
    (!value.is_null()).then_some(value)
}

fn dictionary(dictionary: CFDictionaryRef, name: &str) -> Option<CFTypeRef> {
    let key = cf_string(name);
    if key.is_null() {
        return None;
    }
    let value = unsafe { CFDictionaryGetValue(dictionary, key) };
    release(key);
    (!value.is_null()).then_some(value)
}

fn string(value: CFTypeRef) -> Option<String> {
    if value.is_null() || unsafe { CFGetTypeID(value) } != unsafe { CFStringGetTypeID() } {
        return None;
    }
    let length = unsafe { CFStringGetLength(value) }.clamp(0, MAX_STRING as isize);
    let mut buffer = vec![0u8; length as usize * 4 + 1];
    let ok = unsafe {
        CFStringGetCString(
            value,
            buffer.as_mut_ptr().cast(),
            buffer.len() as isize,
            UTF8,
        )
    };
    if ok == 0 {
        return None;
    }
    let end = buffer.iter().position(|b| *b == 0).unwrap_or(buffer.len());
    String::from_utf8(buffer[..end].to_vec()).ok()
}

fn number(value: CFTypeRef) -> Option<i64> {
    if value.is_null() || unsafe { CFGetTypeID(value) } != unsafe { CFNumberGetTypeID() } {
        return None;
    }
    let mut result = 0i64;
    let ok = unsafe { CFNumberGetValue(value, SINT64, (&raw mut result).cast()) };
    (ok != 0).then_some(result)
}

fn boolean(value: CFTypeRef) -> Option<bool> {
    if value.is_null() || unsafe { CFGetTypeID(value) } != unsafe { CFBooleanGetTypeID() } {
        return None;
    }
    Some(unsafe { CFBooleanGetValue(value) } != 0)
}

fn property_number(entry: IoObject, name: &str) -> Option<i64> {
    let value = property(entry, name);
    if value.is_null() {
        return None;
    }
    let result = number(value);
    release(value);
    result
}

fn property_boolean(entry: IoObject, name: &str) -> Option<bool> {
    let value = property(entry, name);
    if value.is_null() {
        return None;
    }
    let result = boolean(value);
    release(value);
    result
}

fn property_string(entry: IoObject, name: &str) -> Option<String> {
    let value = property(entry, name);
    if value.is_null() {
        return None;
    }
    let result = string(value);
    release(value);
    result
}

fn registry_name(entry: IoObject) -> Option<String> {
    let mut buffer = [0u8; MAX_STRING];
    let kr = unsafe { IORegistryEntryGetName(entry, buffer.as_mut_ptr().cast()) };
    (kr == 0).then(|| c_array(&buffer)).flatten()
}

/// Mounted disk images (DMGs) are not physical disks: the task manager lists
/// the hardware, so those drivers are skipped.
fn disk_identity(driver: IoObject) -> Option<(String, u64, &'static str, Option<bool>, bool)> {
    let plane = c_string("IOService");
    let mut model = String::new();
    let mut bus = "other";
    let mut ssd = None;
    let mut parent: IoObject = 0;
    if unsafe { IORegistryEntryGetParentEntry(driver, plane.as_ptr(), &mut parent) } == 0 {
        if let Some(characteristics) = dictionary_of(parent, "Device Characteristics") {
            model = dictionary(characteristics, "Product Name")
                .and_then(string)
                .unwrap_or_default();
            ssd = dictionary(characteristics, "Medium Type")
                .and_then(string)
                .map(|medium| medium.eq_ignore_ascii_case("Solid State"));
            release(characteristics);
        }
        if let Some(protocol) = dictionary_of(parent, "Protocol Characteristics") {
            if let Some(interconnect) =
                dictionary(protocol, "Physical Interconnect").and_then(string)
            {
                bus = match interconnect.as_str() {
                    "Apple Fabric" | "PCI" | "NVMe" => "nvme",
                    "USB" => "usb",
                    "SATA" => "sata",
                    _ => "other",
                };
            }
            release(protocol);
        }
        release_object(parent);
    }
    if model.is_empty() {
        model = property_string(driver, "IOClass").unwrap_or_else(|| "Disk".into());
    }
    let mut size = 0u64;
    let mut removable = false;
    let mut image = false;
    let mut iterator: IoObject = 0;
    if unsafe { IORegistryEntryGetChildIterator(driver, plane.as_ptr(), &mut iterator) } == 0 {
        loop {
            let child = unsafe { IOIteratorNext(iterator) };
            if child == 0 {
                break;
            }
            let media = c_string("IOMedia");
            let is_media = unsafe { IOObjectConformsTo(child, media.as_ptr()) } != 0;
            if is_media && property_boolean(child, "Whole").unwrap_or(false) {
                image = registry_name(child)
                    .is_some_and(|name| name.to_lowercase().contains("disk image"));
                size = property_number(child, "Size").unwrap_or(0).max(0) as u64;
                removable = property_boolean(child, "Removable").unwrap_or(false)
                    || property_boolean(child, "Ejectable").unwrap_or(false);
            }
            release_object(child);
            if size > 0 || image {
                break;
            }
        }
        release_object(iterator);
    }
    if image {
        return None;
    }
    Some((model, size, bus, ssd, removable))
}

/// PIDs that own a normal window, as the window server lists them.
fn window_owner_pids() -> Vec<u32> {
    const ON_SCREEN_ONLY: u32 = 1;
    const EXCLUDE_DESKTOP_ELEMENTS: u32 = 1 << 4;
    let array = unsafe { CGWindowListCopyWindowInfo(ON_SCREEN_ONLY | EXCLUDE_DESKTOP_ELEMENTS, 0) };
    if array.is_null() {
        return Vec::new();
    }
    let count = unsafe { CFArrayGetCount(array) };
    let mut pids = Vec::new();
    for index in 0..count {
        let window = unsafe { CFArrayGetValueAtIndex(array, index) };
        if window.is_null() {
            continue;
        }
        if dictionary(window, "kCGWindowLayer")
            .and_then(number)
            .unwrap_or(1)
            != 0
        {
            continue;
        }
        if let Some(pid) = dictionary(window, "kCGWindowOwnerPID").and_then(number)
            && let Ok(pid) = u32::try_from(pid)
        {
            pids.push(pid);
        }
    }
    release(array);
    pids
}

// ---------------------------------------------------------------------------
// Network interfaces

struct InterfaceData {
    counters: (u32, u32),
    baudrate: u32,
    mac: Option<String>,
}

struct Interface {
    name: String,
    flags: u32,
    data: Option<InterfaceData>,
    ipv4: Vec<String>,
    ipv6: Vec<String>,
}

fn interfaces() -> Option<Vec<Interface>> {
    let mut head: *mut IfAddrs = std::ptr::null_mut();
    if unsafe { getifaddrs(&mut head) } != 0 || head.is_null() {
        return None;
    }
    let mut by_name: HashMap<String, Interface> = HashMap::new();
    let mut current = head;
    while !current.is_null() {
        let entry = unsafe { &*current };
        if !entry.name.is_null() {
            let name = unsafe { CStr::from_ptr(entry.name) }
                .to_string_lossy()
                .into_owned();
            let interface = by_name.entry(name.clone()).or_insert_with(|| Interface {
                name,
                flags: entry.flags,
                data: None,
                ipv4: Vec::new(),
                ipv6: Vec::new(),
            });
            interface.flags |= entry.flags;
            if !entry.addr.is_null() {
                let address = unsafe { &*entry.addr.cast::<SockAddr>() };
                match i32::from(address.family) {
                    AF_INET => {
                        let address = unsafe { *entry.addr.cast::<SockAddrIn>() };
                        push_unique(
                            &mut interface.ipv4,
                            std::net::Ipv4Addr::from(address.addr).to_string(),
                        );
                    }
                    AF_INET6 => {
                        let address = unsafe { *entry.addr.cast::<SockAddrIn6>() };
                        push_unique(
                            &mut interface.ipv6,
                            std::net::Ipv6Addr::from(address.addr).to_string(),
                        );
                    }
                    AF_LINK => {
                        let link = unsafe { *entry.addr.cast::<SockAddrDl>() };
                        let start = link.namelen as usize;
                        let end = start.saturating_add(link.addrlen as usize);
                        let mac = (link.addrlen == 6 && end <= link.data.len()).then(|| {
                            link.data[start..end]
                                .iter()
                                .map(|byte| format!("{byte:02X}"))
                                .collect::<Vec<_>>()
                                .join(":")
                        });
                        // macOS redacts hardware addresses from user space
                        // (all zeros with the locally administered bit); an
                        // empty field is honest, that placeholder is not.
                        let mac = mac.filter(|mac| mac != "02:00:00:00:00:00");
                        if !entry.data.is_null() {
                            let counters = unsafe { &*entry.data.cast::<IfData>() };
                            interface.data = Some(InterfaceData {
                                counters: (counters.ibytes, counters.obytes),
                                baudrate: counters.baudrate,
                                mac,
                            });
                        }
                    }
                    _ => {}
                }
            }
        }
        current = entry.next;
    }
    unsafe { freeifaddrs(head) };
    let mut interfaces: Vec<Interface> = by_name.into_values().collect();
    interfaces.sort_by(|a, b| a.name.cmp(&b.name));
    Some(interfaces)
}

fn push_unique(list: &mut Vec<String>, value: String) {
    if !list.contains(&value) {
        list.push(value);
    }
}

// ---------------------------------------------------------------------------
// The collector made of these sources

/// The macOS collector: the sources above, in the order the collector holds
/// them. Defined here rather than in `collector` so that the two modules do
/// not depend on each other.
pub type Collector = crate::collector::CollectorWith<
    MacSystem,
    MacProcesses,
    MacGpuProcesses,
    MacHardware,
>;

impl Collector {
    /// Creates the collector and takes a priming sample, so the first
    /// snapshot already has meaningful rates.
    pub fn new(_meta: Arc<MetaStore>) -> Self {
        let system = MacSystem::new();
        let mut processes = MacProcesses::new(system.uids.clone());
        processes.prefetch(system.logical_cpus());
        processes.sample(system.logical_cpus(), None);
        let hardware = MacHardware::new();
        let mut collector =
            Self::with_sources(system, processes, hardware, None::<MacGpuProcesses>);
        let _ = collector.sample();
        collector
    }

    /// macOS measures traffic per interface, not per process.
    pub fn enable_process_network(&mut self, _session_name: &str) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ffi_structs_match_the_sdk_layouts() {
        // Probed against the SDK headers on macOS; a changed layout fails
        // here rather than reading another field's bytes.
        assert_eq!(std::mem::size_of::<ProcBsdInfo>(), 136);
        assert_eq!(std::mem::size_of::<ProcTaskInfo>(), 96);
        assert_eq!(std::mem::size_of::<RusageInfoV4>(), 296);
        assert_eq!(std::mem::size_of::<VmStatistics64>(), 416);
        assert_eq!(std::mem::size_of::<IfAddrs>(), 56);
        assert_eq!(std::mem::size_of::<IfData>(), 96);
        assert_eq!(std::mem::size_of::<XswUsage>(), 32);
        assert_eq!(std::mem::offset_of!(RusageInfoV4, user_time), 16);
        assert_eq!(std::mem::offset_of!(RusageInfoV4, phys_footprint), 72);
        assert_eq!(std::mem::offset_of!(RusageInfoV4, diskio_bytesread), 144);
        assert_eq!(std::mem::offset_of!(VmStatistics64, purgeable_count), 88);
        assert_eq!(
            std::mem::offset_of!(VmStatistics64, compressor_page_count),
            128
        );
        assert_eq!(std::mem::offset_of!(IfData, ibytes), 40);
        assert_eq!(std::mem::offset_of!(IfData, obytes), 44);
    }

    #[test]
    fn mach_ticks_convert_to_nanoseconds() {
        // Apple silicon's timebase is 125/3: 24 MHz ticks.
        let timebase = Timebase {
            numer: 125,
            denom: 3,
        };
        assert_eq!(timebase.nanos(24_000_000), 1_000_000_000);
    }

    #[test]
    fn interface_counters_wrap_at_32_bits() {
        assert_eq!(counter_rate(1000, 500, 1.0), 500);
        assert_eq!(counter_rate(100, u32::MAX - 400, 1.0), 501);
        assert_eq!(counter_rate(100, 100, 0.0), 0);
    }

    #[test]
    fn root_runs_in_the_system_session() {
        assert_eq!(session_id(0), 0);
        assert_eq!(session_id(501), 502);
    }

    #[test]
    fn extra_counters_cover_the_requested_rows() {
        assert!(!extra_covers(&ExtraCounters::Off, 1));
        assert!(extra_covers(&ExtraCounters::All, 1));
        assert!(extra_covers(&ExtraCounters::processes(vec![2, 1]), 1));
        assert!(!extra_covers(&ExtraCounters::processes(vec![2, 1]), 3));
    }

    #[test]
    fn cpu_identity_reads_this_machine() {
        let cpu = cpu_info();
        assert!(!cpu.name.is_empty());
        assert_eq!(cpu.sockets, 1);
        assert!(cpu.logical >= cpu.cores);
        assert_eq!(cpu.threads.len(), cpu.logical as usize);
    }

    #[test]
    fn the_system_sample_reports_memory_and_uptime() {
        let mut system = MacSystem::new();
        let stats = system.sample();
        assert!(stats.mem_total > 0);
        assert!(stats.mem_used <= stats.mem_total);
        assert!(stats.logical_cpus > 0);
        assert!(stats.uptime_ms > 0);
        // The second interval has a CPU baseline.
        let stats = system.sample();
        assert_eq!(stats.cores.len(), stats.logical_cpus as usize);
    }

    #[test]
    fn a_live_sample_reports_processes_and_devices() {
        let uids = Arc::new(Mutex::new(HashSet::new()));
        let mut processes = MacProcesses::new(uids);
        let first = processes.sample(4, None);
        assert!(first.len() > 10, "{} processes", first.len());
        assert!(first.iter().all(|row| !row.name.is_empty()));
        std::thread::sleep(Duration::from_millis(300));
        let second = processes.sample(4, None);
        // Every process has consumed CPU time since boot.
        assert!(
            second
                .iter()
                .any(|row| row.cpu_time > 0 && row.working_set > 0)
        );

        let mut hardware = MacHardware::new();
        let sampled = hardware.sample(&[]);
        assert!(!sampled.cpu.name.is_empty());
        assert!(!sampled.disks.is_empty());
        assert!(sampled.disks.iter().all(|disk| disk.info.size > 0));
        assert!(!sampled.gpus.is_empty());
        assert!(!sampled.nics.is_empty());
    }
}
