//! Queries run only on the reporting thread. No foreign heap handles escape.
use windows::Win32::{
    Foundation::LUID,
    Graphics::Dxgi::{
        CreateDXGIFactory1, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, DXGI_MEMORY_SEGMENT_GROUP_NON_LOCAL,
        DXGI_QUERY_VIDEO_MEMORY_INFO, IDXGIAdapter3, IDXGIFactory4,
    },
    System::{
        Memory::{
            GetProcessHeap, GetProcessHeaps, HEAP_SUMMARY, HeapSummary, MEM_COMMIT, MEM_IMAGE,
            MEM_MAPPED, MEM_PRIVATE, MEMORY_BASIC_INFORMATION, VirtualQuery,
        },
        ProcessStatus::{
            GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX, PROCESS_MEMORY_COUNTERS_EX2,
        },
        Threading::{
            GR_GDIOBJECTS, GR_USEROBJECTS, GetCurrentProcess, GetGuiResources,
            GetProcessHandleCount,
        },
    },
};

#[derive(Default)]
pub(super) struct Process {
    pub commit: usize,
    pub working: usize,
    pub private_ws: Option<usize>,
    pub peak_ws: usize,
    pub peak_commit: usize,
}

pub(super) fn process() -> Option<Process> {
    let mut data = PROCESS_MEMORY_COUNTERS_EX2::default();
    for size in [
        size_of::<PROCESS_MEMORY_COUNTERS_EX2>(),
        size_of::<PROCESS_MEMORY_COUNTERS_EX>(),
    ] {
        // EX is a prefix of EX2. Some versions accept a larger buffer but
        // populate only the older prefix.
        data.cb = size as u32;
        data.PrivateWorkingSetSize = usize::MAX;
        let ok = unsafe {
            GetProcessMemoryInfo(GetCurrentProcess(), (&raw mut data).cast(), size as u32)
        };
        if ok.is_ok() {
            return Some(Process {
                commit: data.PrivateUsage,
                working: data.WorkingSetSize,
                private_ws: (data.cb as usize >= size_of::<PROCESS_MEMORY_COUNTERS_EX2>()
                    && data.PrivateWorkingSetSize != usize::MAX)
                    .then_some(data.PrivateWorkingSetSize),
                peak_ws: data.PeakWorkingSetSize,
                peak_commit: data.PeakPagefileUsage,
            });
        }
    }
    None
}

#[derive(Default)]
pub(super) struct Resources {
    pub handles: Option<u32>,
    pub gdi: u32,
    pub user: u32,
    pub heaps: u32,
}

pub(super) fn handles() -> Option<u32> {
    let mut count = 0;
    unsafe { GetProcessHandleCount(GetCurrentProcess(), &mut count) }.ok()?;
    Some(count)
}

pub(super) fn resources() -> Resources {
    unsafe {
        let process = GetCurrentProcess();
        Resources {
            handles: handles(),
            gdi: GetGuiResources(process, GR_GDIOBJECTS),
            user: GetGuiResources(process, GR_USEROBJECTS),
            heaps: GetProcessHeaps(&mut []),
        }
    }
}

pub(super) fn default_heap() -> Option<(usize, usize)> {
    let mut summary = HEAP_SUMMARY {
        cb: size_of::<HEAP_SUMMARY>() as u32,
        ..Default::default()
    };
    unsafe { HeapSummary(GetProcessHeap().ok()?, 0, &mut summary) }
        .as_bool()
        .then_some((summary.cbCommitted, summary.cbAllocated))
}

#[derive(Default)]
pub(super) struct Regions {
    pub private: usize,
    pub mapped: usize,
    pub image: usize,
    pub count: usize,
    pub largest: usize,
}

pub(super) fn regions() -> Regions {
    let mut out = Regions::default();
    let mut address = 0usize;
    let mut info = MEMORY_BASIC_INFORMATION::default();
    while unsafe {
        VirtualQuery(
            Some(address as *const _),
            &mut info,
            size_of::<MEMORY_BASIC_INFORMATION>(),
        )
    } != 0
    {
        if info.State == MEM_COMMIT {
            let bytes = info.RegionSize;
            out.count += 1;
            match info.Type {
                MEM_PRIVATE => {
                    out.private += bytes;
                    out.largest = out.largest.max(bytes);
                }
                MEM_MAPPED => out.mapped += bytes,
                MEM_IMAGE => out.image += bytes,
                _ => {}
            }
        }
        let Some(next) = (info.BaseAddress as usize).checked_add(info.RegionSize) else {
            break;
        };
        if next <= address {
            break;
        }
        address = next;
    }
    out
}

#[derive(Default)]
pub(super) struct Video {
    adapter: Option<(u64, IDXGIAdapter3)>,
}

pub(super) type Segments = [Option<(u64, u64)>; 2];

impl Video {
    pub fn query(&mut self, id: u64) -> Segments {
        if argus_core::standby::active().is_none() {
            return [None; 2];
        }
        if self.adapter.as_ref().map(|(key, _)| *key) != Some(id) {
            self.adapter = None;
            if id == 0 {
                return [None; 2];
            }
            let luid = LUID {
                LowPart: id as u32,
                HighPart: (id >> 32) as i32,
            };
            let adapter = unsafe {
                CreateDXGIFactory1::<IDXGIFactory4>()
                    .and_then(|factory| factory.EnumAdapterByLuid::<IDXGIAdapter3>(luid))
            };
            self.adapter = adapter.ok().map(|adapter| (id, adapter));
        }
        let Some((_, adapter)) = &self.adapter else {
            return [None; 2];
        };
        let result = [
            DXGI_MEMORY_SEGMENT_GROUP_LOCAL,
            DXGI_MEMORY_SEGMENT_GROUP_NON_LOCAL,
        ]
        .map(|group| {
            let mut data = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
            unsafe { adapter.QueryVideoMemoryInfo(0, group, &mut data) }.ok()?;
            Some((data.CurrentUsage, data.Budget))
        });
        if result == [None; 2] {
            self.adapter = None;
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::{Video, default_heap, process, regions, resources};
    use std::{hint::black_box, time::Instant};
    use windows::Win32::{
        Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory4},
        System::Memory::{GetProcessHeap, HEAP_FLAGS, HeapAlloc, HeapFree},
    };

    #[test]
    fn current_process_and_committed_regions() {
        let p = process().unwrap();
        assert!(p.commit > 0 && p.working > 0);
        let r = regions();
        assert!(r.private >= r.largest && r.largest > 0 && r.image > 0);
        assert!(resources().heaps > 0);
        assert_eq!(Video::default().query(0), [None; 2]);
    }

    pub(super) fn time<T>(name: &str, mut f: impl FnMut() -> T) {
        let mut us = [0f64; 31];
        for t in &mut us {
            let start = Instant::now();
            black_box(f());
            *t = start.elapsed().as_secs_f64() * 1e6;
        }
        us.sort_by(f64::total_cmp);
        println!("{name}: median={:.2}us p95={:.2}us", us[15], us[29]);
    }

    #[test]
    #[ignore = "time the default heap with 3 GiB of temporary commit"]
    fn collection_costs() {
        use crate::memory_report::{HostStats, allocator::CountingAllocator, format, state};
        let counters = CountingAllocator::new();
        let meta = argus_core::MetaStore::inactive();
        let services = argus_core::services::ServiceCatalog::default();
        let host = || HostStats {
            metadata: meta.cache_sizes(),
            services: services.config_memory(),
            taskbar: None,
        };
        let previous = format::Totals::default();
        let mut other_video = Video::default();
        time("session_initial", state::session_info);
        let mut state = state::current();
        (state.locked, state.session) = state::session_info();
        let mut collect = || {
            format::Record::collect(
                process(),
                Some(counters.snapshot()),
                state,
                &mut other_video,
                host(),
            )
        };
        let start = Instant::now();
        let id = unsafe {
            CreateDXGIFactory1::<IDXGIFactory4>()
                .and_then(|factory| factory.EnumAdapters1(0))
                .and_then(|adapter| adapter.GetDesc1())
        }
        .map_or(0, |desc| {
            (desc.AdapterLuid.HighPart as u64) << 32 | u64::from(desc.AdapterLuid.LowPart)
        });
        let mut gpu = Video::default();
        let segments = gpu.query(id);
        println!(
            "first DXGI with enumeration {:?} segments={segments:?}",
            start.elapsed()
        );
        time("gpu", || gpu.query(id));
        time("process", process);
        time("resources", resources);
        time("default_heap", default_heap);
        time("regions", regions);
        time("allocator", || counters.snapshot());
        time("graphics", gpui_windows::memory_stats::snapshot);
        time("sample", argus_app::sampler::activity);
        time("owner_sizes", || format::caches(host()));
        let record = collect();
        time("format", || record.lines("hourly", 3660, &previous, 0));
        time("normal_total", || {
            (collect().lines("hourly", 3660, &previous, 0), gpu.query(id))
        });
        println!(
            "normal regions={} heap={:?} private_ws={:?}",
            regions().count,
            default_heap(),
            process().unwrap().private_ws
        );
        let heap = unsafe { GetProcessHeap() }.unwrap();
        for block_mib in [256, 1] {
            let mut allocations = Vec::with_capacity(3072 / block_mib);
            for _ in 0..3072 / block_mib {
                let p = unsafe { HeapAlloc(heap, HEAP_FLAGS(0), block_mib << 20) };
                if p.is_null() {
                    break;
                }
                allocations.push(p);
            }
            println!(
                "allocated={}MiB block={block_mib}MiB commit={} regions={} heap={:?}",
                allocations.len() * block_mib,
                process().unwrap().commit,
                regions().count,
                default_heap()
            );
            time("large_heap", default_heap);
            time("large_regions", regions);
            time("large_total", || {
                (collect().lines("hourly", 3660, &previous, 0), gpu.query(id))
            });
            for p in allocations {
                unsafe { HeapFree(heap, HEAP_FLAGS(0), Some(p)) }.unwrap();
            }
        }
    }
}
