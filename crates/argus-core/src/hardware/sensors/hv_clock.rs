//! Unprivileged hardware cycle clocks from Hyper-V's logical-processor counters.
//!
//! On x86-64 Hyper-V root partitions (including Windows 11 systems running VBS
//! or Memory Integrity without the Hyper-V management role), the hypervisor
//! samples each logical processor's unscaled `IA32_APERF`, `IA32_MPERF`, and
//! `TSC` into its per-LP statistics page, which `HvHostSvc` publishes to
//! standard users under `\Hyper-V Hypervisor Logical Processor(*)`.
//!
//! Unlike Windows' Processor Information counters, these deltas do not multiply
//! by a nominal frequency that can be mismatched on Intel hybrid processors.
//! Each sample is validated against the invariant TSC rate and suspend epochs,
//! falling back to Windows PCW whenever the provider is unavailable or warming up.

use super::super::CpuInfo;
use super::valid_mhz;
#[cfg(windows)]
use super::worker::{BoundedWorker, Reading, SampleOutcome};
#[cfg(windows)]
use crate::pdh::{self, Query};
#[cfg(windows)]
use crate::standby::{Epoch, POWER, Power, active};
#[cfg(windows)]
use crate::util::AlignedBuf;
use std::collections::HashMap;
#[cfg(windows)]
use std::sync::Arc;
#[cfg(windows)]
use std::time::{Duration, Instant};
#[cfg(windows)]
use windows::Win32::System::Performance::PDH_HCOUNTER;
#[cfg(windows)]
use windows::Win32::System::Threading::{GetActiveProcessorCount, GetActiveProcessorGroupCount};
#[cfg(windows)]
use windows::core::w;

/// Longest usable delta interval (65 s in 100 ns ticks), covering 30 s
/// background polling while discarding gaps across sleep or long stalls.
const MAX_GAP_100NS: u64 = 65 * 10_000_000;
/// Minimum C0 reference cycles required to compute a per-LP active ratio.
const MIN_REF_CYCLES: u64 = 1_000;
/// Prefer LPs with at least 50 ms of elapsed refresh time when deriving TSC MHz
/// without CPUID leaf 0x15.
const MIN_TSC_CAL_100NS: u64 = 500_000;
const VALID_TSC_RANGE: std::ops::RangeInclusive<f64> = 100.0..=12_000.0;

#[cfg(windows)]
const RETRY_FIRST: Duration = Duration::from_secs(1);
#[cfg(windows)]
const RETRY_MAX: Duration = Duration::from_secs(60);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct RawCounter {
    global_tsc: u64,
    reference: u64,
    actual: u64,
    refresh_100ns: u64,
}

#[derive(Clone, Copy, Debug, Default)]
struct PartialInstance {
    root_vp: Option<i64>,
    global_tsc: Option<i64>,
    reference: Option<i64>,
    actual: Option<i64>,
    refresh_100ns: Option<i64>,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct HvClockReading {
    pub overall: u32,
    pub cores: Vec<u32>,
    pub tsc_mhz: f64,
    pub tsc_from_cpuid: bool,
}

/// Processors whose `APERF`/`MPERF` hardware cycle counters run at the
/// invariant TSC rate on Hyper-V x86-64 hosts.
pub(super) fn eligible_cpu(cpu: &CpuInfo) -> bool {
    let supported_vendor =
        cpu.vendor == "GenuineIntel" || (cpu.vendor == "AuthenticAMD" && cpu.family >= 0x17);
    supported_vendor && !cpu.threads.is_empty() && cpu.threads.len() == cpu.logical as usize
}

/// Maps Hyper-V's linear `Root Vp Index` (Windows system processor index across
/// active processor groups) to the dense logical-processor index in `CpuInfo::threads`.
fn build_vp_to_thread(cpu: &CpuInfo, group_counts: &[u32]) -> Vec<Option<usize>> {
    let total: usize = group_counts.iter().map(|&c| c as usize).sum();
    let mut map = Vec::with_capacity(total);
    for (group, &count) in group_counts.iter().enumerate() {
        let Ok(group) = u16::try_from(group) else {
            break;
        };
        for processor in 0..count {
            let index = u8::try_from(processor)
                .ok()
                .and_then(|p| cpu.thread_index(group, p));
            map.push(index);
        }
    }
    map
}

/// Maps parsed PDH LP instances into `CpuInfo::threads` order. Returns `None`
/// if two distinct instances claim the same root logical processor.
fn assemble_frame(
    thread_count: usize,
    vp_to_thread: &[Option<usize>],
    instances: &HashMap<String, PartialInstance>,
) -> Option<Vec<Option<RawCounter>>> {
    let mut slots = vec![None; thread_count];
    for (name, inst) in instances {
        if name == "_Total" {
            continue;
        }
        let Some(vp) = inst.root_vp.and_then(|v| usize::try_from(v).ok()) else {
            continue;
        };
        let Some(slot_index) = vp_to_thread.get(vp).copied().flatten() else {
            continue;
        };
        if slot_index >= thread_count {
            continue;
        }
        let (Some(tsc), Some(reference), Some(actual), Some(refresh)) = (
            inst.global_tsc,
            inst.reference,
            inst.actual,
            inst.refresh_100ns.and_then(|v| u64::try_from(v).ok()),
        ) else {
            continue;
        };
        if slots[slot_index].is_some() {
            return None;
        }
        slots[slot_index] = Some(RawCounter {
            global_tsc: tsc as u64,
            reference: reference as u64,
            actual: actual as u64,
            refresh_100ns: refresh,
        });
    }
    Some(slots)
}

/// Derives TSC frequency in MHz from per-LP `d_tsc / dt_100ns * 10.0` estimates
/// using the median, requiring cross-LP agreement when multiple LPs report.
fn derive_tsc_mhz(samples: &[f64]) -> Option<f64> {
    let mut valid: Vec<f64> = samples
        .iter()
        .copied()
        .filter(|v| v.is_finite() && VALID_TSC_RANGE.contains(v))
        .collect();
    if valid.is_empty() {
        return None;
    }
    valid.sort_by(f64::total_cmp);
    let mid = valid.len() / 2;
    let median = if valid.len() % 2 == 1 {
        valid[mid]
    } else {
        (valid[mid - 1] + valid[mid]) * 0.5
    };
    if valid.len() >= 2 {
        let agreeing = valid
            .iter()
            .filter(|&&v| (0.98..=1.02).contains(&(v / median)))
            .count();
        if agreeing < valid.len().div_ceil(2) {
            return None;
        }
    }
    Some(median)
}

/// Computes active per-thread clocks and active-cycle-weighted overall clock
/// from consecutive raw Hyper-V LP counter snapshots.
fn compute_clocks(
    previous: &[Option<RawCounter>],
    current: &[Option<RawCounter>],
    cpuid_tsc_mhz: Option<f64>,
) -> Option<HvClockReading> {
    if previous.len() != current.len() || current.is_empty() {
        return None;
    }
    struct Delta {
        slot: usize,
        dt_100ns: u64,
        d_tsc: u64,
        d_ref: u64,
        d_act: u64,
        measured_tsc: f64,
    }
    let mut deltas = Vec::with_capacity(current.len());
    for (slot, (prev, curr)) in previous.iter().zip(current).enumerate() {
        let (Some(p), Some(c)) = (prev, curr) else {
            continue;
        };
        let Some(dt_100ns) = c.refresh_100ns.checked_sub(p.refresh_100ns) else {
            continue;
        };
        if dt_100ns == 0 || dt_100ns > MAX_GAP_100NS {
            continue;
        }
        let (Some(d_tsc), Some(d_ref), Some(d_act)) = (
            c.global_tsc.checked_sub(p.global_tsc),
            c.reference.checked_sub(p.reference),
            c.actual.checked_sub(p.actual),
        ) else {
            continue;
        };
        if d_tsc == 0 {
            continue;
        }
        let measured_tsc = (d_tsc as f64 / dt_100ns as f64) * 10.0;
        if !measured_tsc.is_finite() || !VALID_TSC_RANGE.contains(&measured_tsc) {
            continue;
        }
        deltas.push(Delta {
            slot,
            dt_100ns,
            d_tsc,
            d_ref,
            d_act,
            measured_tsc,
        });
    }
    if deltas.is_empty() {
        return None;
    }
    let (tsc_mhz, tsc_from_cpuid) = if let Some(mhz) = cpuid_tsc_mhz {
        (mhz, true)
    } else {
        let long: Vec<f64> = deltas
            .iter()
            .filter(|d| d.dt_100ns >= MIN_TSC_CAL_100NS)
            .map(|d| d.measured_tsc)
            .collect();
        let mhz = if !long.is_empty() {
            derive_tsc_mhz(&long)?
        } else {
            let all: Vec<f64> = deltas.iter().map(|d| d.measured_tsc).collect();
            derive_tsc_mhz(&all)?
        };
        (mhz, false)
    };

    let mut cores = vec![0u32; current.len()];
    let mut total_actual = 0u128;
    let mut total_reference = 0u128;
    for d in deltas {
        // Cross-check the counter pair's own TSC rate against the reference TSC.
        if !(0.90..=1.10).contains(&(d.measured_tsc / tsc_mhz)) {
            continue;
        }
        // Hardware MPERF cannot advance faster than TSC (allow minor read skew).
        if (d.d_ref as f64) > (d.d_tsc as f64) * 1.10 {
            continue;
        }
        if d.d_ref < MIN_REF_CYCLES || d.d_act == 0 {
            continue;
        }
        let Some(mhz) = valid_mhz(tsc_mhz * (d.d_act as f64) / (d.d_ref as f64)) else {
            continue;
        };
        cores[d.slot] = mhz;
        total_actual += u128::from(d.d_act);
        total_reference += u128::from(d.d_ref);
    }
    if total_reference == 0 {
        return None;
    }
    let overall = valid_mhz(tsc_mhz * (total_actual as f64) / (total_reference as f64))?;
    Some(HvClockReading {
        overall,
        cores,
        tsc_mhz,
        tsc_from_cpuid,
    })
}

#[cfg(windows)]
#[derive(Default)]
struct Backoff {
    misses: u32,
    resume_at: Option<Instant>,
}

#[cfg(windows)]
impl Backoff {
    fn due(&self, now: Instant) -> bool {
        self.resume_at.is_none_or(|at| now >= at)
    }

    fn reset(&mut self) {
        self.misses = 0;
        self.resume_at = None;
    }

    fn miss(&mut self, now: Instant) {
        self.misses = self.misses.saturating_add(1);
        let delay = RETRY_FIRST
            .saturating_mul(2u32.saturating_pow(self.misses - 1))
            .min(RETRY_MAX);
        self.resume_at = Some(now + delay);
    }
}

#[cfg(windows)]
struct Counters {
    query: Query,
    root_vp: PDH_HCOUNTER,
    global_tsc: PDH_HCOUNTER,
    reference: PDH_HCOUNTER,
    actual: PDH_HCOUNTER,
    refresh: PDH_HCOUNTER,
}

#[cfg(windows)]
struct HvClockState {
    thread_count: usize,
    vp_to_thread: Vec<Option<usize>>,
    cpuid_tsc_mhz: Option<f64>,
    counters: Option<Counters>,
    buf: AlignedBuf,
    instances: HashMap<String, PartialInstance>,
    previous: Vec<Option<RawCounter>>,
    backoff: Backoff,
}

#[cfg(windows)]
impl HvClockState {
    fn open(cpu: &CpuInfo, epoch: Epoch) -> Option<Self> {
        let groups = unsafe { GetActiveProcessorGroupCount() };
        let counts: Vec<u32> = (0..groups)
            .map(|g| unsafe { GetActiveProcessorCount(g) })
            .collect();
        let vp_to_thread = build_vp_to_thread(cpu, &counts);
        let mut state = Self {
            thread_count: cpu.threads.len(),
            vp_to_thread,
            cpuid_tsc_mhz: super::super::cpu::cpuid_tsc_mhz(),
            counters: None,
            buf: AlignedBuf::with_capacity(64 * 1024),
            instances: HashMap::with_capacity(cpu.threads.len() + 2),
            previous: vec![None; cpu.threads.len()],
            backoff: Backoff::default(),
        };
        state.connected(Self::open_counters(epoch), Instant::now())?;
        if state.counters.is_some()
            && epoch.current()
            && let Some(baseline) = state.read_snapshot()
        {
            state.previous = baseline;
        }
        Some(state)
    }

    fn open_counters(epoch: Epoch) -> Result<Counters, u32> {
        use windows::Win32::Foundation::ERROR_CANCELLED;
        if !epoch.current() {
            return Err(ERROR_CANCELLED.0);
        }
        let query = Query::try_open()?;
        if !epoch.current() {
            return Err(ERROR_CANCELLED.0);
        }
        let root_vp = query.try_add(w!(
            r"\Hyper-V Hypervisor Logical Processor(*)\Root Vp Index"
        ))?;
        let global_tsc = query.try_add(w!(
            r"\Hyper-V Hypervisor Logical Processor(*)\Global TSC Count"
        ))?;
        let reference = query.try_add(w!(
            r"\Hyper-V Hypervisor Logical Processor(*)\Reference Cycle Count 0"
        ))?;
        let actual = query.try_add(w!(
            r"\Hyper-V Hypervisor Logical Processor(*)\Actual Cycle Count 0"
        ))?;
        let refresh = query.try_add(w!(
            r"\Hyper-V Hypervisor Logical Processor(*)\Counter Refresh Reference Time"
        ))?;
        Ok(Counters {
            query,
            root_vp,
            global_tsc,
            reference,
            actual,
            refresh,
        })
    }

    fn connected(&mut self, result: Result<Counters, u32>, now: Instant) -> Option<()> {
        use windows::Win32::Foundation::ERROR_CANCELLED;
        use windows::Win32::System::Performance::{
            PDH_CSTATUS_BAD_COUNTERNAME, PDH_NOT_IMPLEMENTED,
        };
        match result {
            Ok(counters) => {
                self.counters = Some(counters);
                self.backoff.reset();
            }
            Err(status) => {
                if status == ERROR_CANCELLED.0 {
                    return Some(());
                }
                if matches!(status, PDH_CSTATUS_BAD_COUNTERNAME | PDH_NOT_IMPLEMENTED) {
                    return None;
                }
                self.backoff.miss(now);
            }
        }
        Some(())
    }

    fn read_snapshot(&mut self) -> Option<Vec<Option<RawCounter>>> {
        let counters = self.counters.as_ref()?;
        if !counters.query.collect() {
            return None;
        }
        for inst in self.instances.values_mut() {
            *inst = PartialInstance::default();
        }
        let mut fill = |counter: PDH_HCOUNTER, set: fn(&mut PartialInstance, Option<i64>)| {
            let instances = &mut self.instances;
            pdh::each_raw(counter, &mut self.buf, |name, value| {
                if name == "_Total" {
                    return;
                }
                if let Some(inst) = instances.get_mut(name) {
                    set(inst, value);
                } else {
                    let mut inst = PartialInstance::default();
                    set(&mut inst, value);
                    instances.insert(name.to_owned(), inst);
                }
            })
        };
        let ok = fill(counters.root_vp, |i, v| i.root_vp = v)
            && fill(counters.global_tsc, |i, v| i.global_tsc = v)
            && fill(counters.reference, |i, v| i.reference = v)
            && fill(counters.actual, |i, v| i.actual = v)
            && fill(counters.refresh, |i, v| i.refresh_100ns = v);
        if !ok {
            return None;
        }
        assemble_frame(self.thread_count, &self.vp_to_thread, &self.instances)
    }

    fn sample(&mut self, epoch: Epoch) -> SampleOutcome<HvClockReading> {
        let now = Instant::now();
        if self.counters.is_none() {
            if !self.backoff.due(now) {
                return SampleOutcome::keep(None);
            }
            if self.connected(Self::open_counters(epoch), now).is_none() {
                return SampleOutcome::stop(None);
            }
            if self.counters.is_some()
                && epoch.current()
                && let Some(baseline) = self.read_snapshot()
            {
                self.previous = baseline;
            }
            return SampleOutcome::keep(None);
        }
        if !epoch.current() || !self.backoff.due(now) {
            return SampleOutcome::keep(None);
        }
        let Some(current) = self.read_snapshot() else {
            self.previous.fill(None);
            self.backoff.miss(now);
            return SampleOutcome::keep(None);
        };
        let reading = compute_clocks(&self.previous, &current, self.cpuid_tsc_mhz);
        let any_present = current.iter().any(Option::is_some);
        self.previous = current;
        if any_present {
            self.backoff.reset();
        } else {
            self.backoff.miss(now);
        }
        SampleOutcome::keep(reading)
    }
}

#[cfg(windows)]
type Reply = (Epoch, HvClockReading);
#[cfg(windows)]
pub(super) type Worker = BoundedWorker<Epoch, Reply>;

#[cfg(windows)]
fn supported(cpu: &CpuInfo) -> bool {
    cfg!(target_arch = "x86_64")
        && eligible_cpu(cpu)
        && super::super::cpu::is_hyperv_root()
        && super::super::cpu::invariant_tsc()
}

#[cfg(windows)]
pub(super) fn spawn(cpu: Arc<CpuInfo>) -> Option<Worker> {
    if !supported(&cpu) {
        return None;
    }
    let init_cpu = cpu.clone();
    BoundedWorker::spawn(
        "argus-hv-clock",
        "hyperv-clock",
        move || match active() {
            Some(epoch) => Some(Some((epoch, HvClockState::open(&init_cpu, epoch)?))),
            None => Some(None),
        },
        move |slot, epoch: Epoch| {
            if !epoch.current() {
                return SampleOutcome::keep(None);
            }
            if let Some((base, state)) = slot
                && *base == epoch
            {
                let reply = state.sample(epoch);
                return SampleOutcome {
                    value: reply.value.map(|reading| (epoch, reading)),
                    stop: reply.stop,
                };
            }
            // Discard pre-suspend baselines on wake; the next tick starts fresh deltas.
            *slot = None;
            if epoch.current() {
                let Some(state) = HvClockState::open(&cpu, epoch) else {
                    return SampleOutcome::stop(None);
                };
                *slot = Some((epoch, state));
            }
            SampleOutcome::keep(None)
        },
    )
}

#[cfg(windows)]
pub(super) fn finish(
    worker: &mut Worker,
    started: Instant,
    epoch: Epoch,
) -> Option<&HvClockReading> {
    if !epoch.current() {
        return None;
    }
    let reading = worker.finish_poll(started, || epoch);
    accept(&POWER, reading)
}

#[cfg(windows)]
fn accept<'a>(power: &Power, reading: Option<Reading<'a, Reply>>) -> Option<&'a HvClockReading> {
    reading
        .filter(|r| Some(r.value.0) == power.active())
        .map(|r| &r.value.1)
}

#[cfg(windows)]
pub(super) fn log_comparison(
    cpu: &CpuInfo,
    hv: &HvClockReading,
    pcw: Option<&(Option<u32>, Vec<u32>)>,
) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    if ONCE.is_completed() {
        return;
    }
    let active = hv.cores.iter().filter(|&&mhz| mhz > 0).count();
    if active == 0 {
        return;
    }
    ONCE.call_once(|| {
        use std::fmt::Write;
        let tsc_source = if hv.tsc_from_cpuid {
            "cpuid"
        } else {
            "measured"
        };
        let mut detail = format!(
            "tsc_mhz={:.2} ({tsc_source}); active={active}/{}; overall_mhz={}",
            hv.tsc_mhz,
            cpu.threads.len(),
            hv.overall,
        );
        if let Some(pcw_mhz) = pcw.and_then(|(total, _)| *total) {
            let _ = write!(detail, "; pcw_mhz={pcw_mhz}");
        }
        if cpu.performance_cores > 0 && (cpu.efficiency_cores > 0 || cpu.low_power_cores > 0) {
            for (label, efficient) in [("p", false), ("e", true)] {
                let mean = |clocks: &[u32]| {
                    let (mut sum, mut n) = (0u64, 0u64);
                    for (t, &mhz) in cpu.threads.iter().zip(clocks) {
                        if t.efficient == efficient && mhz > 0 {
                            sum += u64::from(mhz);
                            n += 1;
                        }
                    }
                    (n > 0).then(|| sum / n)
                };
                if let Some(hv_mean) = mean(&hv.cores) {
                    let _ = write!(detail, "; hv_{label}_mhz={hv_mean}");
                    if let Some((_, pcw_cores)) = pcw
                        && let Some(pcw_mean) = mean(pcw_cores)
                    {
                        let _ = write!(detail, "; pcw_{label}_mhz={pcw_mean}");
                    }
                }
            }
        }
        log::info!(target: "argus_diagnostics", "hv clocks: {detail}");
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hardware::CpuThread;

    fn sample_cpu(vendor: &str, family: u32, groups: &[(u16, u8)]) -> CpuInfo {
        let mut threads: Vec<_> = groups
            .iter()
            .enumerate()
            .map(|(i, &(group, processor))| CpuThread {
                group,
                processor,
                core: i as u32,
                ..Default::default()
            })
            .collect();
        threads.sort_unstable_by_key(|t| (t.group, t.processor));
        CpuInfo {
            vendor: vendor.into(),
            family,
            cores: threads.len() as u32,
            logical: threads.len() as u32,
            threads,
            ..Default::default()
        }
    }

    #[test]
    fn eligibility_accepts_intel_and_amd_zen_and_rejects_mismatched_topology() {
        let mut intel = sample_cpu("GenuineIntel", 6, &[(0, 0), (0, 1)]);
        assert!(eligible_cpu(&intel));
        intel.logical = 3;
        assert!(!eligible_cpu(&intel));

        let zen = sample_cpu("AuthenticAMD", 0x17, &[(0, 0)]);
        assert!(eligible_cpu(&zen));
        let zen5 = sample_cpu("AuthenticAMD", 0x1a, &[(0, 0)]);
        assert!(eligible_cpu(&zen5));
        let old_amd = sample_cpu("AuthenticAMD", 0x15, &[(0, 0)]);
        assert!(!eligible_cpu(&old_amd));
        let arm = sample_cpu("Qualcomm", 8, &[(0, 0)]);
        assert!(!eligible_cpu(&arm));
    }

    #[test]
    fn multi_group_vp_mapping_and_duplicate_or_unbound_instances() {
        // Two processor groups of 2 LPs each: VP 0..1 -> group 0, VP 2..3 -> group 1.
        let cpu = sample_cpu("GenuineIntel", 6, &[(0, 0), (0, 1), (1, 0), (1, 1)]);
        let map = build_vp_to_thread(&cpu, &[2, 2]);
        assert_eq!(map, vec![Some(0), Some(1), Some(2), Some(3)]);

        let raw = |vp| PartialInstance {
            root_vp: Some(vp),
            global_tsc: Some(100),
            reference: Some(50),
            actual: Some(75),
            refresh_100ns: Some(1000),
        };
        let mut instances = HashMap::new();
        instances.insert("_Total".into(), raw(0));
        instances.insert("Hv LP 0".into(), raw(0));
        instances.insert("Hv LP 2".into(), raw(2));
        // Unbound hypervisor LP outside root partition count is ignored.
        instances.insert("Hv LP 99".into(), raw(99));
        instances.insert("Hv LP -1".into(), raw(-1));
        let frame = assemble_frame(4, &map, &instances).unwrap();
        assert!(frame[0].is_some());
        assert!(frame[1].is_none());
        assert!(frame[2].is_some());
        assert!(frame[3].is_none());

        // Duplicate Root Vp Index rejects the entire frame.
        instances.insert("Hv LP dup".into(), raw(2));
        assert!(assemble_frame(4, &map, &instances).is_none());
    }

    #[test]
    fn computes_hybrid_per_lp_and_active_weighted_overall_clocks() {
        // 1 s interval (10_000_000 * 100 ns) at 2688.0 MHz TSC:
        // LP 0 (P-core): 50% C0 (1.344e9 ref), 4500 MHz -> actual = 2.25e9
        // LP 1 (E-core): 25% C0 (0.672e9 ref), 3300 MHz -> actual = 0.825e9
        // LP 2 (sleeping E-core): unrefreshed (dt == 0) -> 0 MHz
        // Active-weighted overall = (2.25 + 0.825) / (1.344 + 0.672) * 2688 = 4100 MHz.
        let prev = vec![
            Some(RawCounter {
                global_tsc: 1_000_000_000,
                reference: 100_000_000,
                actual: 200_000_000,
                refresh_100ns: 50_000_000,
            }),
            Some(RawCounter {
                global_tsc: 1_000_000_000,
                reference: 50_000_000,
                actual: 80_000_000,
                refresh_100ns: 50_000_000,
            }),
            Some(RawCounter {
                global_tsc: 1_000_000_000,
                reference: 10_000_000,
                actual: 10_000_000,
                refresh_100ns: 50_000_000,
            }),
        ];
        let curr = vec![
            Some(RawCounter {
                global_tsc: 1_000_000_000 + 2_688_000_000,
                reference: 100_000_000 + 1_344_000_000,
                actual: 200_000_000 + 2_250_000_000,
                refresh_100ns: 60_000_000,
            }),
            Some(RawCounter {
                global_tsc: 1_000_000_000 + 2_688_000_000,
                reference: 50_000_000 + 672_000_000,
                actual: 80_000_000 + 825_000_000,
                refresh_100ns: 60_000_000,
            }),
            prev[2],
        ];

        // With CPUID.15H TSC MHz.
        let reading = compute_clocks(&prev, &curr, Some(2688.0)).unwrap();
        assert_eq!(reading.overall, 4100);
        assert_eq!(reading.cores, vec![4500, 3300, 0]);
        assert!(reading.tsc_from_cpuid);

        // Without CPUID.15H (e.g. AMD Zen or older Intel): derived from d_tsc / dt_100ns.
        let derived = compute_clocks(&prev, &curr, None).unwrap();
        assert_eq!(derived.overall, 4100);
        assert_eq!(derived.cores, vec![4500, 3300, 0]);
        assert!(!derived.tsc_from_cpuid);
        assert!((derived.tsc_mhz - 2688.0).abs() < 0.01);
    }

    #[test]
    fn rejects_invalid_deltas_gaps_rollbacks_and_bad_tsc_ratios() {
        let base = RawCounter {
            global_tsc: 10_000_000_000,
            reference: 1_000_000_000,
            actual: 1_000_000_000,
            refresh_100ns: 100_000_000,
        };
        let valid_next = RawCounter {
            global_tsc: base.global_tsc + 3_000_000_000,
            reference: base.reference + 1_500_000_000,
            actual: base.actual + 2_000_000_000,
            refresh_100ns: base.refresh_100ns + 10_000_000,
        };
        assert_eq!(
            compute_clocks(&[Some(base)], &[Some(valid_next)], Some(3000.0))
                .unwrap()
                .overall,
            4000
        );

        // Gap exceeding 65 s.
        let long_gap = RawCounter {
            global_tsc: base.global_tsc + 3_000_000_000 * 66,
            reference: base.reference + 1_000_000_000,
            actual: base.actual + 1_000_000_000,
            refresh_100ns: base.refresh_100ns + MAX_GAP_100NS + 1,
        };
        assert!(compute_clocks(&[Some(base)], &[Some(long_gap)], Some(3000.0)).is_none());

        // Rollback on actual/reference/tsc.
        let rollback = RawCounter {
            actual: base.actual - 1,
            ..valid_next
        };
        assert!(compute_clocks(&[Some(base)], &[Some(rollback)], Some(3000.0)).is_none());

        // Reference advancing much faster than Global TSC (> 1.1x).
        let bad_ref = RawCounter {
            reference: base.reference + 4_000_000_000,
            ..valid_next
        };
        assert!(compute_clocks(&[Some(base)], &[Some(bad_ref)], Some(3000.0)).is_none());

        // Measured TSC disagrees with CPUID TSC by > 10%.
        assert!(compute_clocks(&[Some(base)], &[Some(valid_next)], Some(2000.0)).is_none());

        // Tiny reference delta below noise floor.
        let tiny_ref = RawCounter {
            reference: base.reference + MIN_REF_CYCLES - 1,
            actual: base.actual + MIN_REF_CYCLES,
            ..valid_next
        };
        assert!(compute_clocks(&[Some(base)], &[Some(tiny_ref)], Some(3000.0)).is_none());

        // Wildly disagreeing per-LP measured TSCs without CPUID.15H.
        assert!(derive_tsc_mhz(&[2000.0, 4000.0]).is_none());
        assert_eq!(derive_tsc_mhz(&[3000.0, 3001.0, 2999.0]), Some(3000.0));
    }

    #[cfg(windows)]
    #[test]
    fn suspend_epoch_rejects_stale_and_pre_sleep_hv_clocks() {
        let gate = Power::default();
        let before = gate.active().unwrap();
        let value = (
            before,
            HvClockReading {
                overall: 4200,
                cores: vec![4200],
                tsc_mhz: 2688.0,
                tsc_from_cpuid: true,
            },
        );
        let read = |new| accept(&gate, Some(Reading { value: &value, new })).map(|r| r.overall);
        assert_eq!(read(true), Some(4200));
        assert!(gate.pause(true));
        assert_eq!(read(false), None);
        assert!(gate.pause(false));
        assert_ne!(gate.active().unwrap(), before);
        assert_eq!(read(true), None);
    }
}
