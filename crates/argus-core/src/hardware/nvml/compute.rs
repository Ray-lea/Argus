//! Core use of the processes that only compute (CUDA).
//!
//! On laptops Windows counts such a process under no engine as long as
//! nothing else uses the card (#543). NVML tells how much each process used
//! the cores, but shares the load out by what it finds running at a few
//! moments: with a steady 40 % of CUDA beside a desktop on the same card, its
//! share moved between 8 and 35 % and the rest fell to programs that only
//! draw (RTX 4060 Laptop, driver 621.40). Programs with a graphics context
//! are in the Windows counters, so NVML is not asked about those.
use super::*;

const NOT_FOUND: Return = 6;
const INSUFFICIENT_SIZE: Return = 7;
/// How old a sample may be. The driver takes them up to a second apart.
const WINDOW_US: u64 = 1_500_000;

/// `nvmlProcessUtilizationSample_t`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(super) struct Sample {
    pid: u32,
    /// Microseconds since 1970.
    timestamp: u64,
    core: u32,
    memory: u32,
    encoder: u32,
    decoder: u32,
}

/// `nvmlProcessInfo_t` of the `_v3` queries.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(super) struct Process {
    pid: u32,
    memory: u64,
    gpu_instance: u32,
    compute_instance: u32,
}

type Samples = unsafe extern "C" fn(Device, *mut Sample, *mut u32, u64) -> Return;
type Processes = unsafe extern "C" fn(Device, *mut u32, *mut Process) -> Return;

#[derive(Default)]
pub(super) struct Queries {
    samples: Option<Samples>,
    graphics: Option<Processes>,
}

impl Queries {
    pub(super) fn load(module: HMODULE) -> Self {
        unsafe {
            Self {
                samples: export(module, s!("nvmlDeviceGetProcessUtilization")),
                graphics: export(module, s!("nvmlDeviceGetGraphicsRunningProcesses_v3")),
            }
        }
    }
}

/// Runs a query that fills a list, with more room while it asks for that.
fn list<T: Clone + Default>(
    mut query: impl FnMut(*mut u32, *mut T) -> Return,
) -> Result<Vec<T>, Return> {
    let mut room = 64;
    loop {
        let mut items = vec![T::default(); room as usize];
        let mut count = room;
        match query(&mut count, items.as_mut_ptr()) {
            SUCCESS => {
                items.truncate(count as usize);
                return Ok(items);
            }
            NOT_FOUND => return Ok(Vec::new()),
            INSUFFICIENT_SIZE if room < 4096 => room = (count.max(room) + 32).min(4096),
            status => return Err(status),
        }
    }
}

impl Nvml {
    /// PID and share of the cores, percent, of each process that computes on
    /// the GPU and has no graphics context there. Empty when the driver does
    /// not tell which those are. `now_us` is the time since 1970.
    pub fn compute_use(
        &self,
        (bus, device, function): (u32, u32, u32),
        now_us: u64,
    ) -> Vec<(u32, f32)> {
        let (Some(samples), Some(graphics)) = (self.compute.samples, self.compute.graphics) else {
            return Vec::new();
        };
        let Some(&(_, _, _, handle)) = self
            .devices
            .iter()
            .find(|&&(b, d, f, _)| (b, d, f) == (bus, device, function))
        else {
            return Vec::new();
        };
        let key = pci_key(bus, device, function);
        let since = now_us.saturating_sub(WINDOW_US);
        let read = || -> Result<Vec<(u32, f32)>, Return> {
            let mut found = list(|count, items| {
                startup_native("nvml.process-utilization", key, 0, || unsafe {
                    samples(handle, items, count, since)
                })
            })?;
            found.retain(|s: &Sample| s.pid != 0 && s.timestamp >= since);
            // The newest sample of each process.
            found.sort_unstable_by_key(|s| (s.pid, std::cmp::Reverse(s.timestamp)));
            found.dedup_by_key(|s| s.pid);
            found.retain(|s| (1..=100).contains(&s.core));
            if found.is_empty() {
                return Ok(Vec::new());
            }
            let drawing = list(|count, items: *mut Process| {
                startup_native("nvml.graphics-processes", key, 0, || unsafe {
                    graphics(handle, count, items)
                })
            })?;
            found.retain(|s| drawing.iter().all(|p| p.pid != s.pid));
            Ok(found.iter().map(|s| (s.pid, s.core as f32)).collect())
        };
        read().unwrap_or_else(|status| {
            if status == GPU_IS_LOST {
                self.gpu_lost.store(true, Ordering::Relaxed);
            }
            Vec::new()
        })
    }
}

#[cfg(test)]
impl Queries {
    pub(super) fn fake(samples: Samples, graphics: Processes) -> Self {
        Self {
            samples: Some(samples),
            graphics: Some(graphics),
        }
    }
}

#[cfg(test)]
pub(super) mod fakes {
    use super::*;

    pub const NOW: u64 = 10_000_000;

    /// A device handle of 1 has a graphics list that fails, 2 is lost.
    pub unsafe extern "C" fn samples(
        device: Device,
        out: *mut Sample,
        count: *mut u32,
        since: u64,
    ) -> Return {
        assert_eq!(since, NOW - WINDOW_US);
        if device as usize == 2 {
            return GPU_IS_LOST;
        }
        let all = [
            (100, NOW - 100, 54),
            (100, NOW - 900_000, 12),
            // Draws as well: Windows counts it.
            (200, NOW - 100, 30),
            (300, NOW - 100, 0),
            (400, NOW - 100, 101),
            (500, since - 1, 40),
            (0, NOW - 100, 9),
        ]
        .map(|(pid, timestamp, core)| Sample {
            pid,
            timestamp,
            core,
            ..Default::default()
        });
        unsafe {
            *count = all.len() as u32;
            std::ptr::copy_nonoverlapping(all.as_ptr(), out, all.len());
        }
        SUCCESS
    }

    /// Asks for more room than the first try gives.
    pub unsafe extern "C" fn graphics(
        device: Device,
        count: *mut u32,
        out: *mut Process,
    ) -> Return {
        if device as usize == 1 {
            return NOT_SUPPORTED;
        }
        unsafe {
            if *count < 90 {
                *count = 90;
                return INSUFFICIENT_SIZE;
            }
            *count = 90;
            for i in 0..90 {
                (*out.add(i)).pid = if i == 89 { 200 } else { 1000 + i as u32 };
            }
        }
        SUCCESS
    }
}
