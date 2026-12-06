//! Windows CPU clocks from PCW, plus PDH power and idle readings.
//!
//! PDH `\Thermal Zone Information(*)` is intentionally not queried: evaluating
//! `_TMP` wakes Windows' passive thermal state machine on laptops whose
//! firmware leaves low reference `_PSV` trip points in dormant event-driven
//! ACPI thermal zones, latching CPU throttling until reboot.

#[cfg(windows)]
mod worker;

use serde::{Deserialize, Serialize};
#[cfg(windows)]
use std::{cell::OnceCell, sync::Arc, time::Instant};
#[cfg(windows)]
use windows::Win32::System::Performance::PDH_HCOUNTER;
#[cfg(windows)]
use windows::core::w;

#[cfg(any(windows, test))]
use super::CpuInfo;
#[cfg(windows)]
use super::clock;
#[cfg(windows)]
use crate::pdh::{self, Query};
#[cfg(windows)]
use crate::util::AlignedBuf;
#[cfg(windows)]
use worker::{BoundedWorker, SampleOutcome};

/// CPU power domains, in watts; None when no valid reading is available.
/// RAPL meters (`RAPL_Package0_PKG` and so on) give every domain. An ARM64 PC,
/// such as a Snapdragon one, has no RAPL and may name its energy meter rails
/// after Microsoft's EMI rail taxonomy; its `CPU` rails then give the cores
/// (see `CPU_RAILS`). Other rails (`GPU`, `NPU`, ...) are not attributed to a
/// device.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CpuPower {
    /// The whole package (cores, graphics, uncore).
    pub package: Option<f32>,
    /// CPU cores only.
    pub cores: Option<f32>,
    /// Integrated graphics.
    pub graphics: Option<f32>,
    pub memory: Option<f32>,
}

/// Power domains supplied by the meter, and the request time on first
/// delivery. History omits these domains on subsequent deliveries and when
/// the original request belongs to a different frame.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MeterPowerOrigin {
    pub first_request_ms: Option<i64>,
    pub package: bool,
    pub cores: bool,
    pub graphics: bool,
    pub memory: bool,
}

#[cfg(windows)]
impl MeterPowerOrigin {
    /// Every reading in `power`.
    fn of(power: &CpuPower, first_request_ms: Option<i64>) -> Self {
        Self {
            first_request_ms,
            package: power.package.is_some(),
            cores: power.cores.is_some(),
            graphics: power.graphics.is_some(),
            memory: power.memory.is_some(),
        }
    }
}

/// Where `CpuPower` came from, for the diagnostics log.
#[cfg(any(windows, test))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PowerSource {
    Rapl,
    CpuRails,
    None,
}

/// Whether `CPU` energy meter rails may stand in for missing RAPL CPU meters.
/// Not on x64: there the kernel sensors fill a missing Windows RAPL meter from
/// the RAPL MSRs, and package and core power must come from one measurement.
#[cfg(any(windows, test))]
const CPU_RAILS: bool = cfg!(not(target_arch = "x86_64"));

#[cfg(any(windows, test))]
impl CpuPower {
    /// One sample of `\Energy Meter(*)\Power`, in milliwatts per instance.
    fn from_meters(meters: &[(String, f64)], cpu_rails: bool) -> (Self, PowerSource) {
        let mut iter = meters.iter().map(|(name, mw)| (name.as_str(), *mw));
        Self::from_each(
            |f| {
                for (name, mw) in &mut iter {
                    f(name, mw);
                }
            },
            cpu_rails,
        )
    }

    fn from_each(
        visit: impl FnOnce(&mut dyn FnMut(&str, f64)),
        cpu_rails: bool,
    ) -> (Self, PowerSource) {
        let mut power = Self::default();
        // Microsoft's taxonomy: a rail named exactly `CPU` is the whole
        // component; without one, the `CPU_*` rails add up.
        let (mut whole, mut parts) = (None, None);
        let mut rapl_cpu = false;
        let mut fold = |name: &str, milliwatts: f64| {
            let rail = cpu_rail(name).filter(|_| cpu_rails);
            let slot = match (rail, name.rsplit('_').next()) {
                (Some(true), _) => &mut whole,
                (Some(false), _) => &mut parts,
                (None, Some(domain @ ("PKG" | "PP0"))) => {
                    rapl_cpu = true;
                    if domain == "PKG" {
                        &mut power.package
                    } else {
                        &mut power.cores
                    }
                }
                (None, Some("PP1")) => &mut power.graphics,
                (None, Some("DRAM")) => &mut power.memory,
                _ => return,
            };
            add_watts(slot, name, milliwatts);
        };
        visit(&mut fold);
        // A RAPL package or core meter decides, even while its reading is
        // invalid: CPU power never mixes RAPL with another meter.
        if rapl_cpu {
            return (power, PowerSource::Rapl);
        }
        power.cores = whole.or(parts);
        let source = if power.cores.is_some() {
            PowerSource::CpuRails
        } else {
            PowerSource::None
        };
        (power, source)
    }
}

/// `Some(true)` for a rail named `CPU`, `Some(false)` for `CPU_*`, ignoring case.
#[cfg(any(windows, test))]
fn cpu_rail(name: &str) -> Option<bool> {
    if name.eq_ignore_ascii_case("CPU") {
        return Some(true);
    }
    let prefix = name.get(..4)?;
    (prefix.eq_ignore_ascii_case("CPU_") && name.len() > 4).then_some(false)
}

#[cfg(any(windows, test))]
fn add_watts(slot: &mut Option<f32>, name: &str, milliwatts: f64) {
    // PDH already checked counter status. Zero is a valid idle reading,
    // not an absent domain; invalid readings must not turn into zero.
    if !milliwatts.is_finite() || milliwatts < 0.0 || name == "_Total" {
        return;
    }
    // Several packages or rails add up.
    let watts = f64::from(slot.unwrap_or(0.0)) + milliwatts / 1000.0;
    if watts <= f64::from(f32::MAX) {
        *slot = Some(watts as f32);
    }
}

/// One line per process with every energy meter Windows reports, the raw
/// readings included, so a report from an unfamiliar PC shows which rails
/// there are and which ones were skipped.
#[cfg(windows)]
fn log_sources(meters: &[(String, f64)], source: PowerSource) {
    static LOGGED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if LOGGED.swap(true, std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    let source = match source {
        PowerSource::Rapl => "RAPL",
        PowerSource::CpuRails => "CPU rails",
        PowerSource::None => "none",
    };
    log::info!(
        target: "argus_diagnostics",
        "sensor sources: cpu power={source}; energy meters: {}",
        source_list(meters, |mw| format!("{mw:.0} mW")),
    );
}

/// `name=value, ...` without `_Total`, at most 64 entries of bounded names.
#[cfg(any(windows, test))]
fn source_list<T>(items: &[(String, T)], value: impl Fn(&T) -> String) -> String {
    const MAX: usize = 64;
    let items: Vec<_> = items.iter().filter(|(name, _)| name != "_Total").collect();
    if items.is_empty() {
        return "none".into();
    }
    let mut out = Vec::with_capacity(items.len().min(MAX) + 1);
    for (raw, v) in items.iter().take(MAX) {
        // Names come from firmware and drivers: bound and escape them.
        let mut name = String::new();
        for c in raw.chars().take(64) {
            if c.is_control() {
                name.extend(c.escape_default());
            } else {
                name.push(c);
            }
        }
        out.push(format!("{name}={}", value(v)));
    }
    if items.len() > MAX {
        out.push(format!("{} more", items.len() - MAX));
    }
    out.join(", ")
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CpuIdle {
    pub c1: Option<f32>,
    pub c2: Option<f32>,
    pub c3: Option<f32>,
}

#[cfg(any(windows, test))]
#[derive(Debug, Clone, Default)]
pub struct SensorSample {
    /// Overall clock in MHz; direct Windows readings take priority.
    pub cpu_mhz: Option<u32>,
    /// Dense logical-processor order, matching CpuInfo::threads; 0 if unknown.
    pub core_mhz: Vec<u32>,
    pub power: CpuPower,
    pub meter_power_origin: MeterPowerOrigin,
    pub idle: Vec<CpuIdle>,
}

#[cfg(windows)]
#[derive(Clone, Copy)]
struct CpuPdhRequest {
    need_perf: bool,
}

#[cfg(windows)]
struct CpuPdhReading {
    direct_clocks: Option<(Option<u32>, Vec<u32>)>,
    perf: Vec<(String, f64)>,
    idle: Vec<CpuIdle>,
}

#[cfg(windows)]
struct CpuPdhState {
    cpu: Arc<CpuInfo>,
    query: Query,
    buf: AlignedBuf,
    core_freq: Option<PDH_HCOUNTER>,
    core_perf: Option<PDH_HCOUNTER>,
    idle: [Option<PDH_HCOUNTER>; 3],
}

#[cfg(windows)]
impl CpuPdhState {
    fn open(cpu: Arc<CpuInfo>, need_direct_freq: bool) -> Option<Self> {
        let query = Query::open()?;
        let core_freq = if need_direct_freq {
            query.add(w!(r"\Processor Information(*)\Actual Frequency"))
        } else {
            None
        };
        let core_perf = query.add(w!(r"\Processor Information(*)\% Processor Performance"));
        let idle = [
            query.add(w!(r"\Processor Information(*)\% C1 Time")),
            query.add(w!(r"\Processor Information(*)\% C2 Time")),
            query.add(w!(r"\Processor Information(*)\% C3 Time")),
        ];
        if core_freq.is_none() && core_perf.is_none() && idle.iter().all(Option::is_none) {
            return None;
        }
        // Rate counters need a first collection to have something to diff against.
        query.collect();
        Some(Self {
            cpu,
            query,
            buf: AlignedBuf::with_capacity(16 * 1024),
            core_freq,
            core_perf,
            idle,
        })
    }

    fn sample(&mut self, req: CpuPdhRequest) -> SampleOutcome<CpuPdhReading> {
        if !self.query.collect() {
            return SampleOutcome::keep(None);
        }
        let direct_clocks = self.core_freq.map(|c| {
            let mut cores = vec![0; self.cpu.threads.len()];
            let mut total = None;
            pdh::each_uncapped(c, &mut self.buf, |name, value| {
                if name == "_Total" {
                    total = valid_mhz(value);
                } else if let Some(index) = self.cpu.counter_index(name) {
                    cores[index] = valid_mhz(value).unwrap_or(0);
                }
            });
            (clock_total(total, &cores, self.cpu.logical), cores)
        });
        let mut perf = Vec::new();
        if req.need_perf
            && let Some(c) = self.core_perf
        {
            pdh::each_uncapped(c, &mut self.buf, |name, value| {
                perf.push((name.to_owned(), value));
            });
        }
        let mut idle = vec![CpuIdle::default(); self.cpu.threads.len()];
        for (state, counter) in self.idle.iter().enumerate() {
            let Some(counter) = counter else { continue };
            pdh::each(*counter, &mut self.buf, |name, value| {
                let Some(index) = self.cpu.counter_index(name) else {
                    return;
                };
                if !value.is_finite() || !(0.0..=100.01).contains(&value) {
                    return;
                }
                idle.resize_with(idle.len().max(index + 1), CpuIdle::default);
                let reading = Some(value.min(100.0) as f32);
                match state {
                    0 => idle[index].c1 = reading,
                    1 => idle[index].c2 = reading,
                    _ => idle[index].c3 = reading,
                }
            });
        }
        SampleOutcome::keep(Some(CpuPdhReading {
            direct_clocks,
            perf,
            idle,
        }))
    }
}

#[cfg(windows)]
struct EnergyPdhState {
    query: Query,
    energy: PDH_HCOUNTER,
    buf: AlignedBuf,
    ready_samples: u8,
    consecutive_failures: u8,
}

#[cfg(windows)]
impl EnergyPdhState {
    fn open() -> Option<Self> {
        let Some(query) = Query::open() else {
            log_sources(&[], PowerSource::None);
            return None;
        };
        let Some(energy) = query.add(w!(r"\Energy Meter(*)\Power")) else {
            log_sources(&[], PowerSource::None);
            return None;
        };
        // Rate counters need a first collection to have something to diff against.
        query.collect();
        Some(Self {
            query,
            energy,
            buf: AlignedBuf::with_capacity(16 * 1024),
            ready_samples: 0,
            consecutive_failures: 0,
        })
    }

    fn sample(&mut self) -> SampleOutcome<CpuPower> {
        if !self.query.collect() {
            self.consecutive_failures = self.consecutive_failures.saturating_add(1);
            if self.consecutive_failures >= 3 {
                log_sources(&[], PowerSource::None);
                return SampleOutcome::stop(None);
            }
            return SampleOutcome::keep(None);
        }
        self.consecutive_failures = 0;
        // The second collection: rate counters have had a baseline by then.
        self.ready_samples = self.ready_samples.saturating_add(1);
        if self.ready_samples == 2 {
            let meters = pdh::array(self.energy, &mut self.buf);
            let (power, source) = CpuPower::from_meters(&meters, CPU_RAILS);
            log_sources(&meters, source);
            let has_meters = meters.iter().any(|(name, _)| name != "_Total");
            if !has_meters {
                // Stop polling the user-mode Energy Meter provider when this
                // machine exposes no meters at all.
                return SampleOutcome::stop(Some(power));
            }
            return SampleOutcome::keep(Some(power));
        }
        let energy = self.energy;
        let buf = &mut self.buf;
        let (power, _) = CpuPower::from_each(
            |visit| pdh::each(energy, buf, |name, mw| visit(name, mw)),
            CPU_RAILS,
        );
        SampleOutcome::keep(Some(power))
    }
}

#[cfg(windows)]
pub(crate) struct Sensors {
    raw_clocks: Option<clock::Query>,
    cpu_pdh: Option<BoundedWorker<CpuPdhRequest, CpuPdhReading>>,
    energy_pdh: Option<BoundedWorker<i64, (i64, CpuPower)>>,
    nominal_mhz: OnceCell<Vec<Option<u32>>>,
    cpu: Arc<CpuInfo>,
    /// The performance percentages the last sample was given, for the live
    /// test to check its clocks against the same collection.
    #[cfg(test)]
    last_perf: Vec<(String, f64)>,
}

#[cfg(windows)]
impl Sensors {
    pub fn new(cpu: Arc<CpuInfo>) -> Self {
        let raw_clocks = clock::Query::open(&cpu);
        let need_direct_freq = raw_clocks.is_none();
        let cpu_for_pdh = cpu.clone();
        let cpu_pdh = BoundedWorker::spawn(
            "argus-cpu-pdh",
            "processor-info",
            move || CpuPdhState::open(cpu_for_pdh, need_direct_freq),
            CpuPdhState::sample,
        );
        let energy_pdh = BoundedWorker::spawn(
            "argus-energy-pdh",
            "energy-meter",
            EnergyPdhState::open,
            |state, request_ms| {
                let reply = state.sample();
                SampleOutcome {
                    value: reply.value.map(|power| (request_ms, power)),
                    stop: reply.stop,
                }
            },
        );
        Self {
            raw_clocks,
            cpu_pdh,
            energy_pdh,
            nominal_mhz: OnceCell::new(),
            cpu,
            #[cfg(test)]
            last_perf: Vec::new(),
        }
    }

    pub fn sample(&mut self) -> SensorSample {
        let mut out = SensorSample::default();
        let poll_started = Instant::now();
        let raw_measured = self.raw_clocks.as_mut().map(|raw| raw.sample(&self.cpu));
        let need_perf = match &raw_measured {
            Some((_, cores)) => cores.len() != self.cpu.logical as usize || cores.contains(&0),
            None => true,
        };
        let req = CpuPdhRequest { need_perf };
        if let Some(worker) = &mut self.cpu_pdh {
            worker.start_poll(req);
        }
        if let Some(worker) = &mut self.energy_pdh {
            worker.start_poll(meter_request_ms());
        }

        let cpu_reading = self
            .cpu_pdh
            .as_mut()
            .and_then(|worker| worker.finish_poll(poll_started, || req))
            .map(|reading| reading.value);
        #[cfg(test)]
        {
            self.last_perf = cpu_reading.map_or_else(Vec::new, |reading| reading.perf.clone());
        }
        let measured = raw_measured.unwrap_or_else(|| {
            cpu_reading
                .and_then(|reading| reading.direct_clocks.clone())
                .unwrap_or_else(|| (None, vec![0; self.cpu.threads.len()]))
        });
        (out.cpu_mhz, out.core_mhz) = finish_clocks_each(
            &self.cpu,
            measured,
            || {
                self.nominal_mhz
                    .get_or_init(|| {
                        super::cpu::nominal_frequencies(
                            &self.cpu.threads,
                            performance_reference(&self.cpu),
                        )
                    })
                    .as_slice()
            },
            |visit| {
                if let Some(reading) = cpu_reading {
                    for (name, value) in &reading.perf {
                        visit(name, *value);
                    }
                }
            },
        );
        if let Some(reading) = cpu_reading {
            out.idle = reading.idle.clone();
        }
        (out.power, out.meter_power_origin) = meter_power(
            self.energy_pdh
                .as_mut()
                .and_then(|worker| worker.finish_poll(poll_started, meter_request_ms)),
        );
        if self
            .energy_pdh
            .as_ref()
            .is_some_and(BoundedWorker::is_stopped)
        {
            self.energy_pdh = None;
        }
        out
    }
}

#[cfg(windows)]
fn meter_request_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

/// The display values and the origin of each meter-supplied domain.
#[cfg(windows)]
fn meter_power(
    reading: Option<worker::Reading<'_, (i64, CpuPower)>>,
) -> (CpuPower, MeterPowerOrigin) {
    let Some(reading) = reading else {
        return Default::default();
    };
    let (request_ms, power) = reading.value;
    (
        power.clone(),
        MeterPowerOrigin::of(power, reading.new.then_some(*request_ms)),
    )
}

#[cfg(any(windows, test))]
fn performance_reference(cpu: &CpuInfo) -> Option<u32> {
    // A performance percentage has a nominal-performance denominator, not
    // the registry's TSC/reference MHz. Hybrid classes and multiple packages
    // do not establish one common frequency reference for this conversion.
    (cpu.sockets == 1
        && !cpu.hybrid
        && cpu.efficiency_cores == 0
        && !cpu.threads.is_empty()
        && cpu.threads.len() == cpu.logical as usize
        && !cpu.threads.iter().any(|thread| thread.efficient)
        && (100..=12000).contains(&cpu.base_mhz))
    .then_some(cpu.base_mhz)
}

pub(super) fn valid_mhz(value: f64) -> Option<u32> {
    (value.is_finite() && value > 0.0 && value <= 12000.0)
        .then(|| value.round() as u32)
        .filter(|value| *value > 0)
}

/// Check a reported total against complete readings, or derive their mean.
fn clock_total(total: Option<u32>, cores: &[u32], logical: u32) -> Option<u32> {
    if cores.is_empty() || cores.len() != logical as usize || cores.contains(&0) {
        return total;
    }
    if let Some(mhz) = total
        && cores.iter().any(|v| *v <= mhz + 1)
        && cores.iter().any(|v| *v >= mhz.saturating_sub(1))
    {
        return Some(mhz);
    }
    let sum: u64 = cores.iter().map(|v| u64::from(*v)).sum();
    Some(((sum + cores.len() as u64 / 2) / cores.len() as u64) as u32)
}

#[cfg(test)]
fn pdh_clocks(cpu: &CpuInfo, actual: &[(String, f64)]) -> (Option<u32>, Vec<u32>) {
    let mut cores = vec![0; cpu.threads.len()];
    let mut total = None;
    for (name, value) in actual {
        if name == "_Total" {
            total = valid_mhz(*value);
        } else if let Some(index) = cpu.counter_index(name) {
            cores[index] = valid_mhz(*value).unwrap_or(0);
        }
    }
    (clock_total(total, &cores, cpu.logical), cores)
}

#[cfg(test)]
fn finish_clocks<'a>(
    cpu: &CpuInfo,
    measured: (Option<u32>, Vec<u32>),
    references: impl FnOnce() -> &'a [Option<u32>],
    performance: impl FnOnce() -> Vec<(String, f64)>,
) -> (Option<u32>, Vec<u32>) {
    finish_clocks_each(cpu, measured, references, |visit| {
        for (name, value) in performance() {
            visit(&name, value);
        }
    })
}

#[cfg(any(windows, test))]
fn finish_clocks_each<'a>(
    cpu: &CpuInfo,
    (total, mut cores): (Option<u32>, Vec<u32>),
    references: impl FnOnce() -> &'a [Option<u32>],
    performance: impl FnOnce(&mut dyn FnMut(&str, f64)),
) -> (Option<u32>, Vec<u32>) {
    let full_topology = !cores.is_empty() && cores.len() == cpu.logical as usize;
    if full_topology && !cores.contains(&0) {
        return (
            total.or_else(|| clock_total(None, &cores, cpu.logical)),
            cores,
        );
    }

    let mut any = false;
    let mut references = Some(references);
    let mut nominal_mhz: Option<&[Option<u32>]> = None;
    let mut common: Option<u32> = None;
    let mut fallback_total = None;
    let mut apply = |name: &str, value: f64| {
        let refs = *nominal_mhz.get_or_insert_with(|| {
            let r = (references.take().unwrap())();
            // A system-wide percentage has a MHz denominator only when every
            // processor reports the same nominal frequency.
            common = r.first().copied().flatten().filter(|base| {
                full_topology && r.len() == cores.len() && r.iter().all(|v| *v == Some(*base))
            });
            r
        });
        any = true;
        let scaled = |base: u32| valid_mhz(f64::from(base) * value / 100.0);
        if name == "_Total" {
            fallback_total = common.and_then(scaled);
        } else if let Some(index) = cpu.counter_index(name)
            && cores[index] == 0
            && let Some(base) = refs.get(index).copied().flatten()
        {
            cores[index] = scaled(base).unwrap_or(0);
        }
    };
    performance(&mut apply);
    if !any {
        return (total, cores);
    }
    (
        total.or_else(|| clock_total(fallback_total, &cores, cpu.logical)),
        cores,
    )
}

impl super::Hardware {
    /// Fill missing Windows clocks from a fresh sensor frame before the
    /// client adds Windows readings to that frame's per-core details.
    pub fn supplement_cpu_clocks(&mut self) {
        let Some(frame) = self
            .cpu_sensors
            .as_ref()
            .filter(|s| s.state == super::SensorState::Ready)
        else {
            return;
        };
        let threads = &self.cpu.threads;
        if threads.is_empty()
            || frame.cores.is_empty()
            || (self.core_mhz.len() == threads.len() && !self.core_mhz.contains(&0))
        {
            return;
        }
        let mut physical = vec![0; self.cpu.cores as usize];
        for core in &frame.cores {
            if let Some(mhz) = core.clock_mhz.and_then(|v| valid_mhz(f64::from(v)))
                && let Some(index) = self.cpu.thread_index(core.group, core.processor)
                && threads[index].core == core.core
                && let Some(slot) = physical.get_mut(core.core as usize)
            {
                *slot = mhz;
            }
        }
        if !physical.iter().any(|mhz| *mhz > 0) {
            return;
        }
        self.core_mhz.resize(threads.len(), 0);
        for (mhz, thread) in self.core_mhz.iter_mut().zip(threads) {
            if *mhz == 0
                && let Some(clock) = physical.get(thread.core as usize)
            {
                *mhz = *clock;
            }
        }
        self.cpu_mhz = self
            .cpu_mhz
            .or_else(|| clock_total(None, &self.core_mhz, self.cpu.logical));
    }
}

#[cfg(test)]
mod tests {
    use super::super::CpuThread;
    use super::*;

    fn clocks(
        cpu: &CpuInfo,
        actual: &[(String, f64)],
        nominal: &[Option<u32>],
        performance: impl FnOnce() -> Vec<(String, f64)>,
    ) -> (Option<u32>, Vec<u32>) {
        finish_clocks(cpu, pdh_clocks(cpu, actual), || nominal, performance)
    }

    fn cpu(threads: u8) -> CpuInfo {
        CpuInfo {
            base_mhz: 2500,
            sockets: 1,
            logical: u32::from(threads),
            counter_threads: [(0, (0..usize::from(threads)).map(Some).collect())].into(),
            threads: (0..threads)
                .map(|processor| CpuThread {
                    group: 0,
                    processor,
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        }
    }

    fn values(items: &[(&str, f64)]) -> Vec<(String, f64)> {
        items
            .iter()
            .map(|(name, value)| ((*name).into(), *value))
            .collect()
    }

    #[test]
    fn hybrid_direct_mhz_takes_priority_and_missing_references_stay_unknown() {
        let mut cpu = cpu(22);
        cpu.base_mhz = 3000;
        cpu.efficiency_cores = 10;
        for thread in &mut cpu.threads[12..] {
            thread.efficient = true;
        }
        let mut actual: Vec<_> = (0..22)
            .map(|index| {
                (
                    format!("0,{index}"),
                    if index < 12 {
                        4800.0
                    } else if index < 20 {
                        3800.0
                    } else {
                        2500.0
                    },
                )
            })
            .collect();
        actual.push(("_Total".into(), 4227.27));
        let performance = values(&[("_Total", 300.0), ("0,0", 342.85)]);
        assert_eq!(performance_reference(&cpu), None);
        let (total, per_core) = clocks(&cpu, &actual, &[None; 22], || {
            panic!("all direct readings are present")
        });
        assert_eq!(total, Some(4227));
        assert_eq!(per_core[0], 4800);
        assert_eq!(per_core[12], 3800);
        assert_eq!(per_core[20], 2500);
        assert_eq!(clocks(&cpu, &[], &[None; 22], || performance).0, None);
    }

    #[test]
    fn windows_10_hybrid_clocks_use_each_processors_nominal_mhz() {
        let mut cpu = cpu(32);
        cpu.hybrid = true;
        cpu.base_mhz = 2400;
        cpu.efficiency_cores = 16;
        for thread in &mut cpu.threads[16..] {
            thread.efficient = true;
        }
        let mut nominal = vec![Some(2400); 32];
        nominal[16..].fill(Some(1800));
        let mut performance: Vec<_> = (0..32).rev().map(|i| (format!("0,{i}"), 150.0)).collect();
        performance.extend(values(&[("_Total", 300.0), ("0,_Total", 300.0)]));
        let missing = values(&[("_Total", 0.0), ("0,0", 0.0), ("0,31", f64::NAN)]);
        let (total, cores) = clocks(&cpu, &missing, &nominal, || performance.clone());
        assert_eq!(total, Some(3150));
        assert_eq!(cores[..16], [3600; 16]);
        assert_eq!(cores[16..], [2700; 16]);

        nominal[31] = None;
        let (total, cores) = clocks(&cpu, &[], &nominal, || performance.clone());
        assert_eq!(total, None);
        assert_eq!(cores[31], 0);
        let direct = values(&[("0,31", 3500.0)]);
        let (total, cores) = clocks(&cpu, &direct, &nominal, || performance.clone());
        assert_eq!(total, Some(3175));
        assert_eq!(cores[31], 3500);

        // A shared reference reported by every processor also covers a provider
        // that only returns the system-wide percentage (e.g. parked threads).
        assert_eq!(
            clocks(&cpu, &[], &[Some(2400); 32], || values(&[(
                "_Total", 150.0
            )])),
            (Some(3600), vec![0; 32])
        );
    }

    #[test]
    fn homogeneous_fallback_preserves_turbo_and_fills_only_missing_readings() {
        let cpu = cpu(2);
        let performance = values(&[("0,0", 160.0), ("0,1", 120.0), ("_Total", 140.0)]);
        assert_eq!(performance_reference(&cpu), Some(2500));
        let references = [performance_reference(&cpu); 2];
        assert_eq!(
            clocks(&cpu, &[], &references, || performance.clone()),
            (Some(3500), vec![4000, 3000])
        );
        let actual = values(&[("0,0", 3800.0), ("0,1", 2800.0), ("_Total", 3300.0)]);
        assert_eq!(
            clocks(&cpu, &actual, &references, || performance.clone()),
            (Some(3300), vec![3800, 2800])
        );
        let partial = values(&[("0,0", 3800.0)]);
        assert_eq!(
            clocks(&cpu, &partial, &references, || performance),
            (Some(3500), vec![3800, 3000])
        );
        let mut mixed = cpu;
        mixed.sockets = 2;
        assert_eq!(performance_reference(&mixed), None);
        mixed.sockets = 1;
        mixed.hybrid = true;
        assert_eq!(performance_reference(&mixed), None);
    }

    #[test]
    fn groups_and_rollups_do_not_double_count_or_hide_missing_clocks() {
        let threads = [(0, 0), (0, 1), (1, 0), (1, 2)]
            .into_iter()
            .map(|(group, processor)| CpuThread {
                group,
                processor,
                ..Default::default()
            })
            .collect::<Vec<_>>();
        let mut cpu = CpuInfo {
            threads,
            counter_threads: [(0, vec![Some(0), Some(1)]), (1, vec![Some(2), Some(3)])].into(),
            ..cpu(4)
        };
        let actual = values(&[
            ("1,1", 1000.0),
            ("0,0", 4000.0),
            ("0,_Total", 9000.0),
            ("1,_Total", 8000.0),
            ("1,0", 2000.0),
            ("0,1", 3000.0),
            ("_Total", 9999.0),
        ]);
        assert_eq!(
            clocks(&cpu, &actual, &[None; 4], Vec::new),
            (Some(2500), vec![4000, 3000, 2000, 1000])
        );
        assert_eq!(
            clocks(&cpu, &values(&[("0,0", 4000.0)]), &[None; 4], Vec::new),
            (None, vec![4000, 0, 0, 0])
        );
        assert_eq!(
            clocks(&cpu, &values(&[("_Total", 3500.0)]), &[None; 4], Vec::new).0,
            Some(3500)
        );
        let performance = || {
            values(&[
                ("1,1", 200.0),
                ("0,0", 100.0),
                ("1,0", 150.0),
                ("0,1", 125.0),
                ("1,_Total", 5.0),
                ("_Total", 250.0),
            ])
        };
        let nominal = [Some(2000), Some(2000), Some(1500), Some(1500)];
        assert_eq!(
            clocks(&cpu, &[], &nominal, performance),
            (Some(2438), vec![2000, 2500, 2250, 3000])
        );
        cpu.logical = 5;
        assert_eq!(clocks(&cpu, &[], &[Some(2000); 4], performance).0, None);
    }

    #[test]
    fn sensor_clocks_fill_smt_siblings_only_for_a_matching_physical_core() {
        use super::super::{CpuCoreSensors, CpuSensors, Hardware, SensorState};
        let mut cpu = cpu(3);
        cpu.cores = 2;
        cpu.threads[2].core = 1;
        let mut hw = Hardware {
            cpu: Arc::new(cpu),
            core_mhz: vec![4200, 0, 0],
            cpu_sensors: Some(CpuSensors {
                cores: vec![
                    CpuCoreSensors {
                        core: 1,
                        processor: 0,
                        clock_mhz: Some(9000.),
                        ..Default::default()
                    },
                    CpuCoreSensors {
                        core: 0,
                        processor: 1,
                        clock_mhz: Some(4000.),
                        ..Default::default()
                    },
                    CpuCoreSensors {
                        core: 1,
                        processor: 2,
                        clock_mhz: Some(f32::NAN),
                        effective_mhz: Some(250.),
                        ..Default::default()
                    },
                ],
                ..Default::default()
            }),
            ..Default::default()
        };
        hw.supplement_cpu_clocks();
        assert_eq!(hw.core_mhz, [4200, 0, 0]);
        hw.cpu_sensors.as_mut().unwrap().state = SensorState::Ready;
        hw.supplement_cpu_clocks();
        assert_eq!(hw.core_mhz, [4200, 4000, 0]);
        assert_eq!(hw.cpu_mhz, None);
        hw.cpu_sensors.as_mut().unwrap().cores[2].clock_mhz = Some(2600.);
        hw.supplement_cpu_clocks();
        assert_eq!(hw.core_mhz, [4200, 4000, 2600]);
        assert_eq!(hw.cpu_mhz, Some(3600));
        hw.core_mhz.clear();
        hw.cpu_mhz = Some(3550);
        hw.supplement_cpu_clocks();
        assert_eq!(hw.core_mhz, [4000, 4000, 2600]);
        assert_eq!(hw.cpu_mhz, Some(3550));
    }

    #[test]
    fn invalid_clocks_and_percentages_stay_unavailable() {
        let cpu = cpu(1);
        for value in [
            0.0,
            -1.0,
            f64::NAN,
            f64::INFINITY,
            f64::NEG_INFINITY,
            12001.0,
            f64::MAX,
        ] {
            assert_eq!(
                clocks(
                    &cpu,
                    &values(&[("0,0", value), ("_Total", value)]),
                    &[None],
                    Vec::new
                ),
                (None, vec![0])
            );
        }
        for value in [0.0, -1.0, f64::NAN, f64::INFINITY, f64::MAX] {
            assert_eq!(
                clocks(&cpu, &[], &[Some(2500)], || values(&[
                    ("0,0", value),
                    ("_Total", value)
                ])),
                (None, vec![0])
            );
        }
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "read-only CPU clock counters using the current account"]
    fn live_cpu_clocks() {
        let cpu = Arc::new(super::super::cpu_info());
        let mut sensors = Sensors::new(cpu.clone());
        let named_query = Query::open();
        let named = named_query
            .as_ref()
            .and_then(|q| q.add(w!(r"\Processor Information(*)\Actual Frequency")));
        let mut buf = AlignedBuf::with_capacity(16 * 1024);
        if let Some(q) = &named_query {
            q.collect();
        }
        println!("{}", cpu.name);
        let mut saved = None;
        for path in [
            "PCW",
            "PCW without PDH",
            "PCW without PDH",
            "performance percentage",
        ] {
            if path == "PCW without PDH" && saved.is_none() {
                saved = sensors.cpu_pdh.take();
            }
            if path == "performance percentage" {
                sensors.cpu_pdh = saved.take();
                sensors.raw_clocks = None;
            }
            std::thread::sleep(std::time::Duration::from_millis(600));
            let started = std::time::Instant::now();
            let sample = sensors.sample();
            let elapsed = started.elapsed();
            let reference = named
                .filter(|_| named_query.as_ref().is_some_and(Query::collect))
                .and_then(|c| {
                    pdh::array_uncapped(c, &mut buf)
                        .into_iter()
                        .find(|(n, _)| n == "_Total")
                        .and_then(|(_, v)| valid_mhz(v))
                });
            let cores = sample.core_mhz.iter().filter(|v| **v > 0).count();
            println!(
                "{path}: sample_us={}; selected={:?}; named_pdh={reference:?}; cores={cores}/{}",
                elapsed.as_micros(),
                sample.cpu_mhz,
                cpu.logical
            );
            if path != "performance percentage" {
                let [(n0, b0), (n1, b1)] =
                    sensors.raw_clocks.as_ref().unwrap().total_pair().unwrap();
                let delta = u128::from(n1.checked_sub(n0).unwrap());
                let base = u128::from(b1.wrapping_sub(b0));
                assert_ne!(base, 0);
                let mhz = ((delta + base / 2) / base) as u32;
                println!("_Total: delta33={delta} delta34={base} rounded_mhz={mhz}");
                assert_eq!(sample.cpu_mhz, Some(mhz));
            } else {
                // The percentages of the collection the sample used: another
                // query collected at another time averages another interval.
                for (name, percent) in &sensors.last_perf {
                    if let Some(index) = cpu.counter_index(name)
                        && let Some(base) = sensors.nominal_mhz.get().and_then(|refs| refs[index])
                    {
                        assert_eq!(
                            sample.core_mhz[index],
                            valid_mhz(f64::from(base) * percent / 100.0).unwrap_or(0)
                        );
                    }
                }
            }
        }
    }

    /// With `CPU` rails allowed, as on ARM64; RAPL behaves the same either way.
    fn power(meters: &[(&str, f64)]) -> (CpuPower, PowerSource) {
        CpuPower::from_meters(&values(meters), true)
    }

    #[test]
    fn idle_power_is_a_reading_and_does_not_toggle_availability() {
        let values = [0.0, 250.0, 0.0, 125.0, 0.0]
            .map(|milliwatts| power(&[("RAPL_Package0_PP1", milliwatts)]).0.graphics);
        assert_eq!(
            values,
            [Some(0.0), Some(0.25), Some(0.0), Some(0.125), Some(0.0)]
        );
    }

    #[test]
    fn power_domains_sum_valid_meters_without_inventing_missing_data() {
        let (power, source) = power(&[
            ("RAPL_Package0_PKG", 12_000.0),
            ("RAPL_Package1_PKG", 8_000.0),
            ("RAPL_Package0_PP0", 0.0),
            ("RAPL_Package0_DRAM", 0.0),
            ("_Total", 999_999.0),
            ("unknown", 123.0),
        ]);
        assert_eq!(source, PowerSource::Rapl);
        assert_eq!(power.package, Some(20.0));
        assert_eq!(power.cores, Some(0.0));
        assert_eq!(power.memory, Some(0.0));
        assert_eq!(power.graphics, None);
    }

    #[test]
    fn invalid_power_values_do_not_poison_a_valid_domain() {
        for value in [-1.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY, f64::MAX] {
            let (p, _) = power(&[
                ("RAPL_Package0_PP1", value),
                ("RAPL_Package0_PKG", 10_000.0),
                ("RAPL_Package1_PKG", value),
            ]);
            assert_eq!(p.graphics, None);
            assert_eq!(p.package, Some(10.0));
            let (p, source) = power(&[("CPU_CLUSTER_0", value), ("CPU_CLUSTER_1", value)]);
            assert_eq!((p.cores, source), (None, PowerSource::None));
        }
    }

    #[test]
    fn cpu_rails_follow_microsofts_rail_taxonomy() {
        // An exact `CPU` rail is the whole component.
        let (p, source) = power(&[
            ("CPU_CLUSTER_0", 1_000.0),
            ("CPU", 3_000.0),
            ("GPU", 2_000.0),
        ]);
        assert_eq!((p.cores, source), (Some(3.0), PowerSource::CpuRails));
        // Otherwise the `CPU_*` rails add up, in any case.
        let (p, _) = power(&[
            ("cpu_cluster_0", 1_500.0),
            ("CPU_CLUSTER_1", 0.0),
            ("CPU_CLUSTER_2", f64::NAN),
            ("npu", 900.0),
            ("soc", 900.0),
            ("system", 9_000.0),
        ]);
        assert_eq!(p.cores, Some(1.5));
        assert_eq!((p.package, p.graphics, p.memory), (None, None, None));
        assert_eq!(power(&[("CPU_CLUSTER_0", 0.0)]).0.cores, Some(0.0));
        for name in ["CPU_", "CPUS", "GPU_CPU", "MCPU", "_Total"] {
            assert_eq!(power(&[(name, 1_000.0)]).1, PowerSource::None, "{name}");
        }
    }

    #[test]
    fn rapl_cpu_meters_keep_other_rails_out() {
        let (p, source) = power(&[("RAPL_Package0_PKG", 10_000.0), ("CPU", 4_000.0)]);
        assert_eq!((p.package, p.cores), (Some(10.0), None));
        assert_eq!(source, PowerSource::Rapl);
        // A RAPL meter decides the source even while its reading is invalid,
        // so the source cannot flip from one sample to the next.
        let (p, source) = power(&[("RAPL_Package0_PP0", f64::NAN), ("CPU", 4_000.0)]);
        assert_eq!((p.cores, source), (None, PowerSource::Rapl));
        // Graphics or memory meters alone do not measure the CPU.
        let (p, source) = power(&[("RAPL_Package0_DRAM", 1_000.0), ("CPU_CLUSTER_0", 2_000.0)]);
        assert_eq!((p.memory, p.cores), (Some(1.0), Some(2.0)));
        assert_eq!(source, PowerSource::CpuRails);
    }

    #[test]
    fn x64_reads_rapl_suffixes_and_ignores_cpu_rails() {
        let meters = values(&[
            ("CPU", 4_000.0),
            ("CPU_CLUSTER_0", 1_000.0),
            ("RAPL_Package0_DRAM", 1_000.0),
        ]);
        let (p, source) = CpuPower::from_meters(&meters, false);
        assert_eq!(
            (p.cores, p.memory, source),
            (None, Some(1.0), PowerSource::None)
        );
        // Any `_PKG` suffix is a package meter here, as before CPU rails.
        let (p, source) = CpuPower::from_meters(&values(&[("CPU_PKG", 7_000.0)]), false);
        assert_eq!((p.package, source), (Some(7.0), PowerSource::Rapl));
        assert_eq!(CPU_RAILS, cfg!(target_arch = "aarch64"));
    }

    #[test]
    fn logged_sources_are_bounded_and_escaped() {
        let none: [(String, f64); 1] = [("_Total".into(), 1.0)];
        assert_eq!(source_list(&none, |v| v.to_string()), "none");
        let named = [
            (r"\_SB.TZ0".to_string(), 41.3_f32),
            ("bad\nname\u{7}".into(), -40.0),
            ("x".repeat(100), 1.0),
        ];
        let line = source_list(&named, |c| format!("{c:.1} C"));
        assert_eq!(
            line,
            format!(
                r"\_SB.TZ0=41.3 C, bad\nname\u{{7}}=-40.0 C, {}=1.0 C",
                "x".repeat(64)
            )
        );
        let many: Vec<(String, f64)> = (0..70).map(|i| (format!("CPU_{i}"), 0.0)).collect();
        let line = source_list(&many, |_| "0".into());
        assert!(line.starts_with("CPU_0=0, CPU_1=0"));
        assert!(line.ends_with("CPU_63=0, 6 more"), "{line}");
    }
    #[test]
    fn idle_instances_use_numa_node_indices_and_ignore_rollups() {
        let mut cpu = cpu(4);
        cpu.counter_threads = [(0, vec![Some(0), Some(2)]), (7, vec![Some(1), Some(3)])].into();
        assert_eq!(cpu.counter_index("7,1"), Some(3));
        assert_eq!(cpu.counter_index("0,1"), Some(2));
        for value in ["_Total", "0,_Total", "0,64", "9999,1", "0,-1"] {
            assert_eq!(cpu.counter_index(value), None);
        }
    }

    /// An Energy Meter whose reads report 40 W, then 10 W. The second read
    /// waits for `release`, any third for `hold` (or for either to drop).
    #[cfg(windows)]
    fn gated_meter(
        release: std::sync::mpsc::Receiver<()>,
        hold: std::sync::mpsc::Receiver<()>,
    ) -> worker::BoundedWorker<i64, (i64, CpuPower)> {
        use std::time::Duration;
        worker::BoundedWorker::spawn_with_limits(
            "test-energy-history",
            "energy-history",
            Duration::from_secs(2),
            Duration::from_millis(200),
            Duration::from_secs(10),
            || Some(0u32),
            move |reads, request_ms| {
                *reads += 1;
                let gate = match *reads {
                    2 => Some(&release),
                    3 => Some(&hold),
                    _ => None,
                };
                if let Some(gate) = gate {
                    let _ = gate.recv_timeout(Duration::from_secs(10));
                }
                let package = Some(if *reads == 1 { 40.0 } else { 10.0 });
                worker::SampleOutcome::keep(Some((
                    request_ms,
                    CpuPower {
                        package,
                        ..Default::default()
                    },
                )))
            },
        )
        .unwrap()
    }

    /// Polls the meter as a sample at `timestamp` does and records the
    /// sample in history; returns the package power the view shows.
    #[cfg(windows)]
    fn record_meter_sample(
        meter: &mut worker::BoundedWorker<i64, (i64, CpuPower)>,
        history: &mut crate::history::HistoryRecorder,
        timestamp: i64,
    ) -> Option<f32> {
        let started = Instant::now();
        meter.start_poll(timestamp);
        let (power, meter_power_origin) = meter_power(meter.finish_poll(started, || timestamp));
        let mut snapshot = crate::collector::Snapshot {
            timestamp,
            ..Default::default()
        };
        snapshot.hardware.power = power;
        snapshot.hardware.meter_power_origin = meter_power_origin;
        history.record(&snapshot);
        snapshot.hardware.power.package
    }

    #[cfg(windows)]
    fn meter_history_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("argus-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        crate::history::prepare_directory(&dir, None).unwrap();
        dir
    }

    /// Samples from `from`, `step` apart, until the view shows the 10 W
    /// reading.
    #[cfg(windows)]
    fn record_until_recovered(
        meter: &mut worker::BoundedWorker<i64, (i64, CpuPower)>,
        history: &mut crate::history::HistoryRecorder,
        from: i64,
        step: i64,
    ) -> Vec<Option<f32>> {
        let mut shown = Vec::new();
        while shown.last() != Some(&Some(10.0)) {
            assert!(shown.len() < 20, "the provider never recovered: {shown:?}");
            std::thread::sleep(std::time::Duration::from_millis(5));
            let at = from + shown.len() as i64 * step;
            shown.push(record_meter_sample(meter, history, at));
        }
        shown
    }

    /// A fast Energy Meter reading, then a provider that blocks for a few
    /// samples, then a new reading: the view shows the first reading all
    /// along, and history counts each reading once.
    #[cfg(windows)]
    #[test]
    fn one_meter_reading_counts_once_in_history_while_the_provider_blocks() {
        use crate::history::{FRAME_MS, HistoryRecorder};
        let (release, gate) = std::sync::mpsc::channel();
        let (_hold, held) = std::sync::mpsc::channel();
        let mut meter = gated_meter(gate, held);
        let dir = meter_history_dir("meter-history");
        let mut history = HistoryRecorder::new(dir.clone());
        // Samples 200 ms apart from the start of a history frame.
        let start = 20_737 * 86_400_000;
        let mut shown: Vec<_> = (0..4)
            .map(|i| record_meter_sample(&mut meter, &mut history, start + i * 200))
            .collect();
        release.send(()).unwrap();
        shown.extend(record_until_recovered(
            &mut meter,
            &mut history,
            start + 800,
            200,
        ));
        // A sample in the next frame closes this one.
        record_meter_sample(&mut meter, &mut history, start + FRAME_MS);
        drop(history);
        assert_eq!(shown[..4], [Some(40.0); 4]);
        assert!(shown[4..shown.len() - 1].iter().all(|w| *w == Some(40.0)));
        let frame = crate::history::frame(&dir, start).unwrap();
        // The mean of the two readings, however long the first one stayed.
        assert_eq!(frame.system["cpuPower"], Some(25.0));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// At the background cadence a reply that misses its sample is picked
    /// up in the next history frame. It is visible, but does not contribute
    /// to the frame it missed or to any later frame.
    #[cfg(windows)]
    #[test]
    fn a_meter_reply_picked_up_a_frame_late_is_only_shown() {
        use crate::history::{FRAME_MS, HistoryRecorder};
        let (release, gate) = std::sync::mpsc::channel();
        let (hold, held) = std::sync::mpsc::channel::<()>();
        let mut meter = gated_meter(gate, held);
        let dir = meter_history_dir("meter-late-history");
        let mut history = HistoryRecorder::new(dir.clone());
        let start = 20_737 * 86_400_000;
        let mut shown = vec![
            record_meter_sample(&mut meter, &mut history, start),
            // The second read blocks past this sample.
            record_meter_sample(&mut meter, &mut history, start + FRAME_MS),
        ];
        release.send(()).unwrap();
        shown.extend(record_until_recovered(
            &mut meter,
            &mut history,
            start + 2 * FRAME_MS,
            200,
        ));
        // The third read blocks: the next frames only repeat the second.
        for frame in 3..5 {
            shown.push(record_meter_sample(
                &mut meter,
                &mut history,
                start + frame * FRAME_MS,
            ));
        }
        drop(history);
        drop(hold);
        assert_eq!(shown[..2], [Some(40.0); 2]);
        assert_eq!(shown[shown.len() - 3..], [Some(10.0); 3]);
        let recorded = |frame: i64| {
            let frame = crate::history::frame(&dir, start + frame * FRAME_MS).unwrap();
            frame.system.get("cpuPower").copied().flatten()
        };
        assert_eq!(
            (0..4).map(recorded).collect::<Vec<_>>(),
            [Some(40.0), None, None, None]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
