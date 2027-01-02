//! Windows CPU clocks from PCW, plus PDH power and idle readings.
//!
//! PDH `\Thermal Zone Information(*)` is intentionally not queried: evaluating
//! `_TMP` wakes Windows' passive thermal state machine on laptops whose
//! firmware leaves low reference `_PSV` trip points in dormant event-driven
//! ACPI thermal zones, latching CPU throttling until reboot.

#[cfg(windows)]
mod energy;
#[cfg(any(windows, test))]
mod hv_clock;
mod hybrid;
#[cfg(windows)]
mod worker;

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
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

/// CPU and platform power domains, in watts; None when no valid reading is
/// available. RAPL meters (`RAPL_Package0_PKG` and so on) give CPU/iGPU/DRAM
/// domains on x64. An ARM64 PC, such as a Snapdragon one, has no RAPL and may
/// name its energy meter rails after Microsoft's EMI rail taxonomy (or vendor
/// rails such as `CPU_CLUSTER_*`, `GPU`, `NPU`, `MEMORY`, `SOC`, `SYS`/`SYSTEM`,
/// `PSU_USB`, `USBC_TOTAL`, `INFRA`, `MULTIMEDIA`, `ROP`): mapped domains feed
/// the corresponding fields, and every valid non-`_Total` EMI rail is kept in
/// `rails`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CpuPower {
    /// The whole package (cores, graphics, uncore).
    pub package: Option<f32>,
    /// CPU cores only.
    pub cores: Option<f32>,
    /// Integrated graphics (RAPL `PP1` or ARM64 EMI `GPU` / `GPU_*`).
    pub graphics: Option<f32>,
    /// Memory power (RAPL `DRAM` or ARM64 EMI `MEMORY` / `MEMORY_*`).
    pub memory: Option<f32>,
    /// NPU power (ARM64 EMI `NPU` / `NPU_*`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub npu: Option<f32>,
    /// Whole-system power (ARM64 EMI `SYSTEM` or `SYS`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub system: Option<f32>,
    /// SoC power rail (ARM64 EMI `SOC` / `SOC_*`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub soc: Option<f32>,
    /// All valid ARM64 EMI rails reported by Windows Energy Meter, in watts,
    /// keyed by bounded raw rail name (capped to 64 entries).
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub rails: BTreeMap<String, f32>,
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
    /// Whether `graphics` came from an ARM64 EMI `GPU` rail rather than RAPL `PP1`.
    pub graphics_emi: bool,
    pub memory: bool,
    pub npu: bool,
    pub system: bool,
    pub soc: bool,
}

#[cfg(any(windows, test))]
#[derive(Debug, Clone, Default)]
pub(super) struct MeterSample {
    pub power: CpuPower,
    pub graphics_emi: bool,
}

#[cfg(windows)]
impl MeterPowerOrigin {
    /// Every reading in `sample`.
    fn of(sample: &MeterSample, first_request_ms: Option<i64>) -> Self {
        let power = &sample.power;
        Self {
            first_request_ms,
            package: power.package.is_some(),
            cores: power.cores.is_some(),
            graphics: power.graphics.is_some(),
            graphics_emi: sample.graphics_emi && power.graphics.is_some(),
            memory: power.memory.is_some(),
            npu: power.npu.is_some(),
            system: power.system.is_some(),
            soc: power.soc.is_some(),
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

/// Whether EMI energy meter rails (`CPU`, `GPU`, `NPU`, `MEMORY`, `SOC`,
/// `SYSTEM`/`SYS`, etc.) are mapped in place of missing RAPL meters.
/// Not on x64: there the kernel sensors fill a missing Windows RAPL meter from
/// the RAPL MSRs, and package and core power must come from one measurement.
#[cfg(any(windows, test))]
const CPU_RAILS: bool = cfg!(not(target_arch = "x86_64"));

/// Maximum EMI rail entries retained in `CpuPower::rails`, matching `source_list`.
#[cfg(any(windows, test))]
const MAX_EMI_RAILS: usize = 64;

#[cfg(any(windows, test))]
impl CpuPower {
    /// One sample of `\Energy Meter(*)\Power`, in milliwatts per instance.
    #[cfg(test)]
    fn from_meters(meters: &[(String, f64)], cpu_rails: bool) -> (Self, PowerSource) {
        let (power, source, _) = Self::from_meters_with_origin(meters, cpu_rails);
        (power, source)
    }

    #[cfg(test)]
    fn from_meters_with_origin(
        meters: &[(String, f64)],
        cpu_rails: bool,
    ) -> (Self, PowerSource, bool) {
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
        emi_rails: bool,
    ) -> (Self, PowerSource, bool) {
        let mut power = Self::default();
        // Microsoft's taxonomy: a rail named exactly `<COMPONENT>` is the whole
        // component; without one, the `<COMPONENT>_*` sub-rails add up.
        let (mut cpu_whole, mut cpu_parts) = (None, None);
        let (mut gpu_whole, mut gpu_parts) = (None, None);
        let (mut npu_whole, mut npu_parts) = (None, None);
        let (mut mem_whole, mut mem_parts) = (None, None);
        let (mut soc_whole, mut soc_parts) = (None, None);
        let (mut system_exact, mut sys_exact) = (None, None);
        let (mut rapl_cpu, mut rapl_graphics, mut rapl_memory) = (false, false, false);
        let mut fold = |name: &str, milliwatts: f64| {
            let cpu = component_rail(name, "CPU").filter(|_| emi_rails);
            // Only x64 (EMI disabled) keeps the legacy bare suffix matching
            // such as `CPU_PKG`; EMI mode requires an explicit `RAPL_` prefix
            // so vendor rails like `MEMORY_DRAM` or `SOC_PKG` stay EMI rails.
            let rapl_domain = if !emi_rails
                || name
                    .get(..5)
                    .is_some_and(|prefix| prefix.eq_ignore_ascii_case("RAPL_"))
            {
                name.rsplit('_').next()
            } else {
                None
            };
            let is_rapl = match (cpu, rapl_domain) {
                (Some(true), _) => {
                    add_watts(&mut cpu_whole, name, milliwatts);
                    false
                }
                (Some(false), _) => {
                    add_watts(&mut cpu_parts, name, milliwatts);
                    false
                }
                (None, Some(domain @ ("PKG" | "PP0"))) => {
                    rapl_cpu = true;
                    let slot = if domain == "PKG" {
                        &mut power.package
                    } else {
                        &mut power.cores
                    };
                    add_watts(slot, name, milliwatts);
                    true
                }
                (None, Some("PP1")) => {
                    rapl_graphics = true;
                    add_watts(&mut power.graphics, name, milliwatts);
                    true
                }
                (None, Some("DRAM")) => {
                    rapl_memory = true;
                    add_watts(&mut power.memory, name, milliwatts);
                    true
                }
                _ => false,
            };
            if emi_rails && !is_rapl {
                if let Some(whole) = component_rail(name, "GPU") {
                    add_watts(
                        if whole {
                            &mut gpu_whole
                        } else {
                            &mut gpu_parts
                        },
                        name,
                        milliwatts,
                    );
                } else if let Some(whole) = component_rail(name, "NPU") {
                    add_watts(
                        if whole {
                            &mut npu_whole
                        } else {
                            &mut npu_parts
                        },
                        name,
                        milliwatts,
                    );
                } else if let Some(whole) = component_rail(name, "MEMORY") {
                    add_watts(
                        if whole {
                            &mut mem_whole
                        } else {
                            &mut mem_parts
                        },
                        name,
                        milliwatts,
                    );
                } else if let Some(whole) = component_rail(name, "SOC") {
                    add_watts(
                        if whole {
                            &mut soc_whole
                        } else {
                            &mut soc_parts
                        },
                        name,
                        milliwatts,
                    );
                } else if name.eq_ignore_ascii_case("SYSTEM") {
                    add_watts(&mut system_exact, name, milliwatts);
                } else if name.eq_ignore_ascii_case("SYS") {
                    add_watts(&mut sys_exact, name, milliwatts);
                }
                record_emi_rail(&mut power.rails, name, milliwatts);
            }
        };
        visit(&mut fold);
        let mut graphics_emi = false;
        if emi_rails {
            if !rapl_graphics {
                power.graphics = gpu_whole.or(gpu_parts);
                graphics_emi = power.graphics.is_some();
            }
            if !rapl_memory {
                power.memory = mem_whole.or(mem_parts);
            }
            power.npu = npu_whole.or(npu_parts);
            power.soc = soc_whole.or(soc_parts);
            power.system = system_exact.or(sys_exact);
        }
        // A RAPL package or core meter decides, even while its reading is
        // invalid: CPU power never mixes RAPL with another meter.
        if rapl_cpu {
            return (power, PowerSource::Rapl, graphics_emi);
        }
        power.cores = cpu_whole.or(cpu_parts);
        let source = if power.cores.is_some() {
            PowerSource::CpuRails
        } else {
            PowerSource::None
        };
        (power, source, graphics_emi)
    }
}

/// `Some(true)` for a rail named `<component>`, `Some(false)` for
/// `<component>_*` (with a non-empty suffix), ignoring ASCII case.
#[cfg(any(windows, test))]
fn component_rail(name: &str, component: &str) -> Option<bool> {
    if name.eq_ignore_ascii_case(component) {
        return Some(true);
    }
    let len = component.len();
    let prefix = name.get(..len)?;
    let sep = name.as_bytes().get(len)?;
    (prefix.eq_ignore_ascii_case(component) && *sep == b'_' && name.len() > len + 1)
        .then_some(false)
}

#[cfg(any(windows, test))]
fn valid_watts(name: &str, milliwatts: f64) -> Option<f32> {
    // PDH already checked counter status. Zero is a valid idle reading,
    // not an absent domain; invalid readings must not turn into zero.
    if !milliwatts.is_finite() || milliwatts < 0.0 || name.eq_ignore_ascii_case("_Total") {
        return None;
    }
    let watts = milliwatts / 1000.0;
    (watts <= f64::from(f32::MAX)).then_some(watts as f32)
}

#[cfg(any(windows, test))]
fn add_watts(slot: &mut Option<f32>, name: &str, milliwatts: f64) {
    if valid_watts(name, milliwatts).is_none() {
        return;
    }
    // Several packages or rails add up.
    let watts = f64::from(slot.unwrap_or(0.0)) + milliwatts / 1000.0;
    if watts <= f64::from(f32::MAX) {
        *slot = Some(watts as f32);
    }
}

#[cfg(any(windows, test))]
fn record_emi_rail(rails: &mut BTreeMap<String, f32>, name: &str, milliwatts: f64) {
    let Some(watts) = valid_watts(name, milliwatts) else {
        return;
    };
    let key = bounded_meter_name(name);
    if key.is_empty() {
        return;
    }
    if let Some(existing) = rails.get_mut(&key) {
        let sum = f64::from(*existing) + milliwatts / 1000.0;
        if sum <= f64::from(f32::MAX) {
            *existing = sum as f32;
        }
    } else if rails.len() < MAX_EMI_RAILS {
        rails.insert(key, watts);
    }
}

#[cfg(any(windows, test))]
fn bounded_meter_name(raw: &str) -> String {
    let mut name = String::new();
    for c in raw.chars().take(64) {
        if c.is_control() {
            name.extend(c.escape_default());
        } else {
            name.push(c);
        }
    }
    name
}

/// One line per process with every energy meter Windows reports, the raw
/// readings included (`n/a` for one without a valid reading yet), so a
/// report from an unfamiliar PC shows which rails there are and which ones
/// were skipped. Meters that appear after a line that listed none get one
/// more.
#[cfg(windows)]
fn log_sources(meters: &[(String, Option<f64>)], source: PowerSource) {
    static LOGGED: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
    let level = if meters
        .iter()
        .any(|(name, _)| !name.eq_ignore_ascii_case("_Total"))
    {
        2
    } else {
        1
    };
    if LOGGED.fetch_max(level, std::sync::atomic::Ordering::Relaxed) >= level {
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
        source_list(meters, |mw| mw.map_or_else(
            || "n/a".to_owned(),
            |mw| format!("{mw:.0} mW")
        )),
    );
}

/// `name=value, ...` without `_Total`, at most 64 entries of bounded names.
#[cfg(any(windows, test))]
fn source_list<T>(items: &[(String, T)], value: impl Fn(&T) -> String) -> String {
    const MAX: usize = 64;
    let items: Vec<_> = items
        .iter()
        .filter(|(name, _)| !name.eq_ignore_ascii_case("_Total"))
        .collect();
    if items.is_empty() {
        return "none".into();
    }
    let mut out = Vec::with_capacity(items.len().min(MAX) + 1);
    for (raw, v) in items.iter().take(MAX) {
        // Names come from firmware and drivers: bound and escape them.
        let name = bounded_meter_name(raw);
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
    /// `Actual Frequency` only; `Processor Frequency` is a static base speed.
    direct_clocks: Option<(Option<u32>, Vec<u32>)>,
    /// Static `Processor Frequency` values, used only after actual clocks and
    /// the performance-percentage fallback are both unavailable.
    processor_clocks: Option<(Option<u32>, Vec<u32>)>,
    perf: Vec<(String, f64)>,
    idle: Vec<CpuIdle>,
}

#[cfg(windows)]
struct CpuPdhState {
    cpu: Arc<CpuInfo>,
    query: Query,
    buf: AlignedBuf,
    core_freq: Option<PDH_HCOUNTER>,
    core_freq_processor: Option<PDH_HCOUNTER>,
    core_perf: Option<PDH_HCOUNTER>,
    idle: [Option<PDH_HCOUNTER>; 3],
}

#[cfg(windows)]
impl CpuPdhState {
    fn open(cpu: Arc<CpuInfo>, need_direct_freq: bool) -> Option<Self> {
        let query = Query::open()?;
        let (core_freq, core_freq_processor) = if need_direct_freq {
            (
                query.add(w!(r"\Processor Information(*)\Actual Frequency")),
                query.add(w!(r"\Processor Information(*)\Processor Frequency")),
            )
        } else {
            (None, None)
        };
        let core_perf = query.add(w!(r"\Processor Information(*)\% Processor Performance"));
        let idle = [
            query.add(w!(r"\Processor Information(*)\% C1 Time")),
            query.add(w!(r"\Processor Information(*)\% C2 Time")),
            query.add(w!(r"\Processor Information(*)\% C3 Time")),
        ];
        if core_freq.is_none()
            && core_freq_processor.is_none()
            && core_perf.is_none()
            && idle.iter().all(Option::is_none)
        {
            return None;
        }
        // Rate counters need a first collection to have something to diff against.
        query.collect();
        Some(Self {
            cpu,
            query,
            buf: AlignedBuf::with_capacity(16 * 1024),
            core_freq,
            core_freq_processor,
            core_perf,
            idle,
        })
    }

    fn sample(&mut self, req: CpuPdhRequest) -> SampleOutcome<CpuPdhReading> {
        if !self.query.collect() {
            return SampleOutcome::keep(None);
        }
        let (direct_clocks, processor_clocks) =
            if self.core_freq.is_some() || self.core_freq_processor.is_some() {
                let mut actual = Vec::new();
                let mut processor = Vec::new();
                if let Some(c) = self.core_freq {
                    pdh::each_uncapped(c, &mut self.buf, |name, value| {
                        actual.push((name.to_owned(), value));
                    });
                }
                if let Some(c) = self.core_freq_processor {
                    pdh::each_uncapped(c, &mut self.buf, |name, value| {
                        processor.push((name.to_owned(), value));
                    });
                }
                (
                    self.core_freq.map(|_| parse_clocks(&self.cpu, &actual)),
                    self.core_freq_processor
                        .map(|_| parse_clocks(&self.cpu, &processor)),
                )
            } else {
                (None, None)
            };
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
            processor_clocks,
            perf,
            idle,
        }))
    }
}

/// The wait after the first Energy Meter collection that gives no meter to
/// read; it doubles with each such collection in a row.
#[cfg(any(windows, test))]
const METER_RETRY_FIRST: std::time::Duration = std::time::Duration::from_secs(1);
/// The longest wait between collections that give no meter: no more than
/// one collection a minute while the provider fails or lists none, never
/// more often than the sampling interval asks, and meters that come back or
/// register late are read within a minute.
#[cfg(any(windows, test))]
const METER_RETRY_MAX: std::time::Duration = std::time::Duration::from_secs(60);

/// What an Energy Meter collection gave.
#[cfg(any(windows, test))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MeterListing {
    /// `PdhCollectQueryData` failed.
    CollectFailed,
    /// PDH did not return the instance array.
    ListFailed,
    /// The array names no meter, `_Total` aside: none registered yet, or
    /// none on this machine.
    Empty,
    /// At least one meter, its reading valid yet or not.
    Listed,
}

/// When the Energy Meter query is collected. A collection that gives no
/// meter to read, whatever the reason, only means none for now: the next
/// comes after a backoff. Only an unsupported operation or an invalid fixed
/// counter path ends the worker during setup.
#[cfg(any(windows, test))]
#[derive(Debug, Default)]
struct MeterWatch {
    misses: u32,
    resume_at: Option<std::time::Instant>,
}

#[cfg(any(windows, test))]
impl MeterWatch {
    /// Whether to collect for this sample: not while backing off.
    fn due(&self, now: std::time::Instant) -> bool {
        self.resume_at.is_none_or(|at| now >= at)
    }

    /// What a collection gave. Listed meters end any backoff; anything else
    /// starts or lengthens one, with no PDH call at all until it is over.
    fn record(&mut self, now: std::time::Instant, listing: MeterListing) {
        if listing == MeterListing::Listed {
            self.misses = 0;
            self.resume_at = None;
            return;
        }
        self.misses = self.misses.saturating_add(1);
        let backoff = METER_RETRY_FIRST
            .saturating_mul(2u32.saturating_pow(self.misses - 1))
            .min(METER_RETRY_MAX);
        self.resume_at = Some(now + backoff);
    }
}

/// One Energy Meter sample, or `None` while backing off. `collect` and
/// `list` stand for the PDH calls: `list` passes every instance with its
/// reading, `None` for one not valid yet, and returns false when PDH did not
/// return the array. Every instance but `_Total` is a meter, valid yet or
/// not; the power adds up the valid readings.
#[cfg(any(windows, test))]
fn sample_meters(
    watch: &mut MeterWatch,
    now: std::time::Instant,
    collect: impl FnOnce() -> bool,
    list: impl FnOnce(&mut dyn FnMut(&str, Option<f64>)) -> bool,
) -> Option<(MeterListing, MeterSample, PowerSource)> {
    if !watch.due(now) {
        return None;
    }
    let mut listing = MeterListing::CollectFailed;
    let (mut power, mut source, mut graphics_emi) = (CpuPower::default(), PowerSource::None, false);
    if collect() {
        let (mut returned, mut meters) = (false, false);
        (power, source, graphics_emi) = CpuPower::from_each(
            |fold| {
                returned = list(&mut |name: &str, value: Option<f64>| {
                    meters |= !name.eq_ignore_ascii_case("_Total");
                    if let Some(milliwatts) = value {
                        fold(name, milliwatts);
                    }
                });
            },
            CPU_RAILS,
        );
        listing = match (returned, meters) {
            (false, _) => MeterListing::ListFailed,
            (true, false) => MeterListing::Empty,
            (true, true) => MeterListing::Listed,
        };
    }
    watch.record(now, listing);
    if listing != MeterListing::Listed {
        (power, source, graphics_emi) = (CpuPower::default(), PowerSource::None, false);
    }
    Some((
        listing,
        MeterSample {
            power,
            graphics_emi,
        },
        source,
    ))
}

#[cfg(windows)]
struct EnergyPdhState {
    counter: Option<(Query, PDH_HCOUNTER)>,
    buf: AlignedBuf,
    watch: MeterWatch,
    /// Collections that returned the instance array. The meters are logged
    /// from the second on, the first with a whole sampling interval behind
    /// its readings.
    listings: u8,
    /// Whether the meters have been logged; until then every listing is
    /// kept for the log.
    logged: bool,
}

#[cfg(windows)]
impl EnergyPdhState {
    fn open(epoch: energy::Epoch) -> Option<Self> {
        Self::open_with(Self::open_counter(epoch))
    }

    fn open_counter(epoch: energy::Epoch) -> Result<(Query, PDH_HCOUNTER), u32> {
        use windows::Win32::Foundation::ERROR_CANCELLED;
        if !epoch.current() {
            return Err(ERROR_CANCELLED.0);
        }
        let query = Query::try_open()?;
        if !epoch.current() {
            return Err(ERROR_CANCELLED.0);
        }
        let energy = query.try_add(w!(r"\Energy Meter(*)\Power"))?;
        if epoch.current() {
            query.collect();
        }
        Ok((query, energy))
    }

    fn open_with(result: Result<(Query, PDH_HCOUNTER), u32>) -> Option<Self> {
        let mut state = Self {
            counter: None,
            buf: AlignedBuf::with_capacity(16 * 1024),
            watch: MeterWatch::default(),
            listings: 0,
            logged: false,
        };
        state.connected(result, Instant::now()).then_some(state)
    }

    fn connected(&mut self, result: Result<(Query, PDH_HCOUNTER), u32>, now: Instant) -> bool {
        use windows::Win32::System::Performance::{
            PDH_CSTATUS_BAD_COUNTERNAME, PDH_NOT_IMPLEMENTED,
        };
        match result {
            Ok(counter) => {
                self.counter = Some(counter);
                self.watch = MeterWatch::default();
            }
            Err(status) => {
                if status == windows::Win32::Foundation::ERROR_CANCELLED.0 {
                    return true;
                }
                log_sources(&[], PowerSource::None);
                if matches!(status, PDH_CSTATUS_BAD_COUNTERNAME | PDH_NOT_IMPLEMENTED) {
                    return false;
                }
                self.watch.record(now, MeterListing::CollectFailed);
            }
        }
        true
    }

    fn sample(&mut self, epoch: energy::Epoch) -> SampleOutcome<MeterSample> {
        let now = Instant::now();
        if self.counter.is_none()
            && self.watch.due(now)
            && !self.connected(Self::open_counter(epoch), now)
        {
            return SampleOutcome::stop(None);
        }
        if !epoch.current() {
            return SampleOutcome::keep(None);
        }
        let Some((query, energy)) = &self.counter else {
            return SampleOutcome::keep(None);
        };
        let buf = &mut self.buf;
        let keep = !self.logged;
        let mut listed = Vec::new();
        let Some((listing, sample, source)) = sample_meters(
            &mut self.watch,
            now,
            || query.collect(),
            |visit: &mut dyn FnMut(&str, Option<f64>)| {
                pdh::each_value(*energy, buf, |name, value| {
                    if keep {
                        listed.push((name.to_owned(), value));
                    }
                    visit(name, value);
                })
            },
        ) else {
            return SampleOutcome::keep(None);
        };
        match listing {
            MeterListing::CollectFailed => crate::diagnostics::warn(
                "cpu sensors pdh",
                "query=energy-meter; stage=collect; failed; retrying after a backoff",
            ),
            // PDH may well report a counter without instances this way too,
            // as on a machine without meters: no warning, the same backoff.
            MeterListing::ListFailed => {}
            MeterListing::Empty | MeterListing::Listed => {
                self.listings = self.listings.saturating_add(1);
                if keep && self.listings >= 2 {
                    log_sources(&listed, source);
                    self.logged = listing == MeterListing::Listed;
                }
            }
        }
        SampleOutcome::keep((listing == MeterListing::Listed).then_some(sample))
    }
}

#[cfg(windows)]
pub(crate) struct Sensors {
    hv_clocks: Option<hv_clock::Worker>,
    raw_clocks: Option<clock::Query>,
    cpu_pdh: Option<BoundedWorker<CpuPdhRequest, CpuPdhReading>>,
    energy_pdh: Option<energy::Worker>,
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
        let hv_clocks = hv_clock::spawn(cpu.clone());
        // ARM64's raw Processor Information numerator/base stays near the
        // nominal clock; the named Actual/Processor Frequency counters follow
        // load. Use those direct PDH readings there instead.
        let raw_clocks = if cfg!(target_arch = "x86_64") {
            clock::Query::open(&cpu)
        } else {
            None
        };
        let need_direct_freq = raw_clocks.is_none();
        let cpu_for_pdh = cpu.clone();
        let cpu_pdh = BoundedWorker::spawn(
            "argus-cpu-pdh",
            "processor-info",
            move || CpuPdhState::open(cpu_for_pdh, need_direct_freq),
            CpuPdhState::sample,
        );
        let energy_pdh = energy::spawn();
        Self {
            hv_clocks,
            raw_clocks,
            cpu_pdh,
            energy_pdh,
            nominal_mhz: OnceCell::new(),
            cpu,
            #[cfg(test)]
            last_perf: Vec::new(),
        }
    }

    pub(super) fn defer_counter_init(&mut self) {
        if let Some(worker) = &mut self.hv_clocks {
            worker.defer_init();
        }
        if let Some(worker) = &mut self.cpu_pdh {
            worker.defer_init();
        }
        if let Some(worker) = &mut self.energy_pdh {
            worker.defer_init();
        }
    }

    pub fn sample(&mut self) -> SensorSample {
        let mut out = SensorSample::default();
        let poll_started = Instant::now();
        let power_epoch = energy::active();
        if let (Some(worker), Some(epoch)) = (&mut self.hv_clocks, power_epoch) {
            worker.start_poll(epoch);
        }
        let raw_measured = self.raw_clocks.as_mut().map(|raw| raw.sample(&self.cpu));
        let need_perf = match &raw_measured {
            Some((_, cores)) => cores.len() != self.cpu.logical as usize || cores.contains(&0),
            None => true,
        };
        let req = CpuPdhRequest { need_perf };
        if let Some(worker) = &mut self.cpu_pdh {
            worker.start_poll(req);
        }
        if let (Some(worker), Some(epoch)) = (&mut self.energy_pdh, power_epoch) {
            worker.start_poll((epoch, meter_request_ms()));
        }

        let hv_reading = if let (Some(worker), Some(epoch)) = (&mut self.hv_clocks, power_epoch) {
            hv_clock::finish(worker, poll_started, epoch)
        } else {
            None
        };
        let cpu_reading = self
            .cpu_pdh
            .as_mut()
            .and_then(|worker| worker.finish_poll(poll_started, || req))
            .map(|reading| reading.value);
        #[cfg(test)]
        {
            self.last_perf = cpu_reading
                .as_ref()
                .map_or_else(Vec::new, |reading| reading.perf.clone());
        }
        if let Some(hv) = hv_reading {
            hv_clock::log_comparison(&self.cpu, hv, raw_measured.as_ref());
            out.cpu_mhz = Some(hv.overall);
            out.core_mhz = hv.cores.clone();
        } else {
            let processor_fallback = cpu_reading
                .as_ref()
                .and_then(|reading| reading.processor_clocks.clone())
                .unwrap_or_else(|| (None, vec![0; self.cpu.threads.len()]));
            let measured = raw_measured.unwrap_or_else(|| {
                cpu_reading
                    .as_ref()
                    .and_then(|reading| reading.direct_clocks.clone())
                    .unwrap_or_else(|| (None, vec![0; self.cpu.threads.len()]))
            });
            (out.cpu_mhz, out.core_mhz) = finish_clocks_each(
                &self.cpu,
                measured,
                processor_fallback,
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
                    if let Some(reading) = &cpu_reading {
                        for (name, value) in &reading.perf {
                            visit(name, *value);
                        }
                    }
                },
            );
        }
        if self
            .hv_clocks
            .as_ref()
            .is_some_and(BoundedWorker::is_stopped)
        {
            self.hv_clocks = None;
        }
        if let Some(reading) = &cpu_reading {
            out.idle = reading.idle.clone();
        }
        if let (Some(worker), Some(epoch)) = (&mut self.energy_pdh, power_epoch) {
            (out.power, out.meter_power_origin) = energy::finish(worker, poll_started, epoch);
        }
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
    reading: Option<worker::Reading<'_, (i64, MeterSample)>>,
) -> (CpuPower, MeterPowerOrigin) {
    let Some(reading) = reading else {
        return Default::default();
    };
    let (request_ms, sample) = reading.value;
    (
        sample.power.clone(),
        MeterPowerOrigin::of(sample, reading.new.then_some(*request_ms)),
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

#[cfg(any(windows, test))]
fn parse_clocks(cpu: &CpuInfo, values: &[(String, f64)]) -> (Option<u32>, Vec<u32>) {
    let mut cores = vec![0; cpu.threads.len()];
    let mut total = None;
    for (name, value) in values {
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
    processor: (Option<u32>, Vec<u32>),
    references: impl FnOnce() -> &'a [Option<u32>],
    performance: impl FnOnce() -> Vec<(String, f64)>,
) -> (Option<u32>, Vec<u32>) {
    finish_clocks_each(cpu, measured, processor, references, |visit| {
        for (name, value) in performance() {
            visit(&name, value);
        }
    })
}

#[cfg(any(windows, test))]
fn finish_clocks_each<'a>(
    cpu: &CpuInfo,
    (total, mut cores): (Option<u32>, Vec<u32>),
    (processor_total, processor_cores): (Option<u32>, Vec<u32>),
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

    let mut references = Some(references);
    let mut nominal_mhz: Option<&[Option<u32>]> = None;
    let mut common: Option<u32> = None;
    let mut perf_total = None;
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
        let scaled = |base: u32| valid_mhz(f64::from(base) * value / 100.0);
        if name == "_Total" {
            perf_total = common.and_then(scaled);
        } else if let Some(index) = cpu.counter_index(name)
            && cores[index] == 0
            && let Some(base) = refs.get(index).copied().flatten()
        {
            cores[index] = scaled(base).unwrap_or(0);
        }
    };
    performance(&mut apply);
    // Static `Processor Frequency` is only a whole-frame fallback when neither
    // Actual Frequency nor performance percentages produced any valid value.
    // Never fill parked/missing cores or overwrite a dynamic `_Total`.
    let has_dynamic = total.is_some() || perf_total.is_some() || cores.iter().any(|&v| v > 0);
    if !has_dynamic {
        for (index, value) in cores.iter_mut().enumerate() {
            if *value == 0
                && let Some(static_mhz) = processor_cores.get(index).copied()
            {
                *value = static_mhz;
            }
        }
        return (clock_total(processor_total, &cores, cpu.logical), cores);
    }
    (
        total.or_else(|| clock_total(perf_total, &cores, cpu.logical)),
        cores,
    )
}

impl super::Hardware {
    /// Resolve the speed before supplementing the sensor detail rows with
    /// Windows readings. Never mix Windows clocks into a hybrid active frame.
    pub fn supplement_cpu_clocks(&mut self) {
        let Some(frame) = self
            .cpu_sensors
            .as_ref()
            .filter(|s| s.state == super::SensorState::Ready)
        else {
            return;
        };
        let threads = &self.cpu.threads;
        match hybrid::active(&self.cpu, &frame.cores) {
            Ok(clocks) => {
                clocks.apply(&self.cpu, &mut self.core_mhz, &mut self.cpu_mhz);
                return;
            }
            Err(reason) => reason.log(),
        }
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
    use std::sync::Arc;

    fn clocks(
        cpu: &CpuInfo,
        actual: &[(String, f64)],
        nominal: &[Option<u32>],
        performance: impl FnOnce() -> Vec<(String, f64)>,
    ) -> (Option<u32>, Vec<u32>) {
        finish_clocks(
            cpu,
            parse_clocks(cpu, actual),
            (None, vec![0; cpu.threads.len()]),
            || nominal,
            performance,
        )
    }

    fn clocks_with_processor(
        cpu: &CpuInfo,
        actual: &[(String, f64)],
        processor: &[(String, f64)],
        nominal: &[Option<u32>],
        performance: impl FnOnce() -> Vec<(String, f64)>,
    ) -> (Option<u32>, Vec<u32>) {
        finish_clocks(
            cpu,
            parse_clocks(cpu, actual),
            parse_clocks(cpu, processor),
            || nominal,
            performance,
        )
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
        let processor = values(&[("0,0", 1100.0), ("0,1", 900.0), ("_Total", 1000.0)]);
        let actual = values(&[("0,0", 3800.0), ("0,1", 0.0), ("_Total", 3300.0)]);
        assert_eq!(parse_clocks(&cpu, &actual), (Some(3300), vec![3800, 0]));
        assert_eq!(
            parse_clocks(&cpu, &processor),
            (Some(1000), vec![1100, 900])
        );
        assert_eq!(parse_clocks(&cpu, &[]), (None, vec![0, 0]));
        // Static Processor Frequency is the last fallback, not a direct clock.
        let references = [performance_reference(&cpu); 2];
        assert_eq!(
            clocks_with_processor(&cpu, &[], &processor, &references, Vec::new),
            (Some(1000), vec![1100, 900])
        );
        let performance = values(&[("0,0", 160.0), ("0,1", 120.0), ("_Total", 140.0)]);
        assert_eq!(performance_reference(&cpu), Some(2500));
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
    fn static_processor_frequency_does_not_mask_performance_turbo() {
        let cpu = cpu(2);
        let base = values(&[("0,0", 2500.0), ("0,1", 2500.0), ("_Total", 2500.0)]);
        let performance = values(&[("0,0", 160.0), ("0,1", 160.0), ("_Total", 160.0)]);
        let references = [performance_reference(&cpu); 2];
        // No Actual Frequency; Processor Frequency only reports static base.
        assert_eq!(
            clocks_with_processor(&cpu, &[], &base, &references, || performance.clone()),
            (Some(4000), vec![4000, 4000])
        );
        // `_Total`-only performance still wins over the static base; cores
        // without a valid reading stay unknown (`0`) instead of being
        // backfilled with static `Processor Frequency`.
        let total_only = values(&[("_Total", 160.0)]);
        assert_eq!(
            clocks_with_processor(&cpu, &[], &base, &references, || total_only),
            (Some(4000), vec![0, 0])
        );
        // Only when performance is entirely unavailable does static base fill
        // the whole frame.
        assert_eq!(
            clocks_with_processor(&cpu, &[], &base, &references, Vec::new),
            (Some(2500), vec![2500, 2500])
        );
        // A parked core with Actual=0 and Perf=0% stays parked, even though a
        // static Processor Frequency value exists.
        let actual = values(&[("0,0", 3000.0), ("0,1", 0.0)]);
        let perf_zero = values(&[("0,0", 120.0), ("0,1", 0.0)]);
        assert_eq!(
            clocks_with_processor(&cpu, &actual, &base, &references, || perf_zero),
            (None, vec![3000, 0])
        );
        // A callback that produces no valid reading still allows the static
        // fallback (no false `perf_any`).
        let invalid = values(&[("_Total", f64::NAN), ("0,0", 0.0), ("0,1", 0.0)]);
        assert_eq!(
            clocks_with_processor(&cpu, &[], &base, &references, || invalid),
            (Some(2500), vec![2500, 2500])
        );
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
        if sensors.hv_clocks.is_some() {
            // Prime once if the worker finished opening after Sensors::new().
            let _ = sensors.sample();
            std::thread::sleep(std::time::Duration::from_millis(600));
            let started = std::time::Instant::now();
            let sample = sensors.sample();
            let elapsed = started.elapsed();
            let cores = sample.core_mhz.iter().filter(|v| **v > 0).count();
            println!(
                "Hyper-V: sample_us={}; selected={:?}; cores={cores}/{}",
                elapsed.as_micros(),
                sample.cpu_mhz,
                cpu.logical
            );
            if cpu.performance_cores > 0 && (cpu.efficiency_cores > 0 || cpu.low_power_cores > 0) {
                for (label, efficient) in [("P", false), ("E", true)] {
                    let vals: Vec<u64> = cpu
                        .threads
                        .iter()
                        .zip(&sample.core_mhz)
                        .filter(|(t, mhz)| t.efficient == efficient && **mhz > 0)
                        .map(|(_, mhz)| u64::from(*mhz))
                        .collect();
                    if !vals.is_empty() {
                        println!(
                            "  {label}-cores: avg={} MHz ({} active)",
                            vals.iter().sum::<u64>() / vals.len() as u64,
                            vals.len()
                        );
                    }
                }
            }
            assert!(sample.cpu_mhz.is_some());
            assert!(cores > 0);
            sensors.hv_clocks = None;
        }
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
                if let Some(raw) = sensors.raw_clocks.as_ref()
                    && let Some([(n0, b0), (n1, b1)]) = raw.total_pair()
                {
                    let delta = u128::from(n1.checked_sub(n0).unwrap());
                    let base = u128::from(b1.wrapping_sub(b0));
                    assert_ne!(base, 0);
                    let mhz = ((delta + base / 2) / base) as u32;
                    println!("_Total: delta33={delta} delta34={base} rounded_mhz={mhz}");
                    assert_eq!(sample.cpu_mhz, Some(mhz));
                } else {
                    println!("direct clocks: selected={:?}", sample.cpu_mhz);
                }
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

    /// What PDH lists after a collection, as `sample_meters` takes it.
    type Listing = fn(&mut dyn FnMut(&str, Option<f64>)) -> bool;

    #[cfg(windows)]
    #[test]
    fn meter_initialization_retries_a_temporary_provider_error() {
        use windows::Win32::System::Performance::{
            PDH_MEMORY_ALLOCATION_FAILURE, PDH_NOT_IMPLEMENTED,
        };
        let state = EnergyPdhState::open_with(Err(PDH_MEMORY_ALLOCATION_FAILURE))
            .expect("a temporary PDH error must leave the meter worker alive");
        assert!(state.watch.resume_at.is_some());
        assert!(EnergyPdhState::open_with(Err(PDH_NOT_IMPLEMENTED)).is_none());
    }

    /// A package meter reading 15 W, and `_Total`.
    fn package_meter(visit: &mut dyn FnMut(&str, Option<f64>)) -> bool {
        visit("RAPL_Package0_PKG", Some(15_000.0));
        visit("_Total", Some(15_000.0));
        true
    }

    /// A sample at `now` with PDH answering `collects` and `list`: what it
    /// listed and the package power, or `None` without any PDH call.
    fn sample_with(
        watch: &mut MeterWatch,
        now: std::time::Instant,
        collects: bool,
        list: Listing,
    ) -> Option<(MeterListing, Option<f32>)> {
        let called = std::cell::Cell::new(false);
        let sample = sample_meters(
            watch,
            now,
            || {
                called.set(true);
                collects
            },
            list,
        );
        assert_eq!(called.get(), sample.is_some());
        sample.map(|(listing, sample, _)| (listing, sample.power.package))
    }

    /// A failed collection, an array PDH does not return, an empty one and
    /// one with only `_Total`: no meter for now, never no meter for good.
    #[test]
    fn meters_that_appear_after_misses_are_read() {
        let misses: [(bool, Listing); 4] = [
            (false, |_| unreachable!("no listing without a collection")),
            (true, |_| false),
            (true, |_| true),
            (true, |visit| {
                visit("_Total", Some(0.0));
                true
            }),
        ];
        let read = Some((MeterListing::Listed, Some(15.0)));
        for (collects, list) in misses {
            let mut watch = MeterWatch::default();
            let start = std::time::Instant::now();
            // Two in a row, the second where a machine without meters used
            // to be decided for good.
            let miss = sample_with(&mut watch, start, collects, list).unwrap();
            assert_ne!(miss.0, MeterListing::Listed);
            assert_eq!(miss.1, None);
            let again = start + METER_RETRY_FIRST;
            assert_eq!(sample_with(&mut watch, again, collects, list), Some(miss));
            // Meters registered meanwhile are read once the backoff is over,
            // and from then on with every sample.
            let after = again + METER_RETRY_FIRST * 2;
            let early = after - std::time::Duration::from_millis(1);
            assert_eq!(sample_with(&mut watch, early, true, package_meter), None);
            assert_eq!(sample_with(&mut watch, after, true, package_meter), read);
            assert_eq!(sample_with(&mut watch, after, true, package_meter), read);
        }
    }

    /// Meters read at the first collection; the next one, which used to
    /// decide whether the machine has meters, gets no array from PDH.
    #[test]
    fn a_listing_that_fails_after_meters_were_read_only_backs_off() {
        let mut watch = MeterWatch::default();
        let start = std::time::Instant::now();
        let read = Some((MeterListing::Listed, Some(15.0)));
        assert_eq!(sample_with(&mut watch, start, true, package_meter), read);
        let next = start + std::time::Duration::from_secs(1);
        assert_eq!(
            sample_with(&mut watch, next, true, |_| false),
            Some((MeterListing::ListFailed, None))
        );
        assert_eq!(sample_with(&mut watch, next, true, package_meter), None);
        let after = next + METER_RETRY_FIRST;
        assert_eq!(sample_with(&mut watch, after, true, package_meter), read);
    }

    #[test]
    fn a_listed_meter_without_a_valid_reading_yet_is_read_with_every_sample() {
        let mut watch = MeterWatch::default();
        let now = std::time::Instant::now();
        let unread: Listing = |visit| {
            visit("RAPL_Package0_PKG", None);
            visit("_Total", None);
            true
        };
        for _ in 0..3 {
            assert_eq!(
                sample_with(&mut watch, now, true, unread),
                Some((MeterListing::Listed, None))
            );
        }
    }

    #[test]
    fn misses_back_off_up_to_a_minute_and_never_give_up() {
        let mut watch = MeterWatch::default();
        let mut now = std::time::Instant::now();
        let listed = Some(MeterListing::Listed);
        let kind = |sample: Option<(MeterListing, Option<f32>)>| sample.map(|(kind, _)| kind);
        assert_eq!(
            kind(sample_with(&mut watch, now, true, package_meter)),
            listed
        );
        // Failed collections, missing arrays and empty ones share one backoff:
        // without meters, about one collection a minute.
        let misses: [(bool, Listing); 3] = [
            (false, |_| unreachable!("no listing without a collection")),
            (true, |_| false),
            (true, |_| true),
        ];
        let mut waits = Vec::new();
        for (collects, list) in misses.into_iter().cycle().take(12) {
            assert!(sample_with(&mut watch, now, collects, list).is_some());
            let wait = watch.resume_at.expect("backoff") - now;
            let early = now + wait - std::time::Duration::from_millis(1);
            assert_eq!(sample_with(&mut watch, early, true, package_meter), None);
            waits.push(wait.as_secs());
            now += wait;
        }
        assert_eq!(waits, [1, 2, 4, 8, 16, 32, 60, 60, 60, 60, 60, 60]);
        // Listed meters end the backoff; the next miss starts over.
        assert_eq!(
            kind(sample_with(&mut watch, now, true, package_meter)),
            listed
        );
        assert!(watch.due(now));
        sample_with(&mut watch, now, true, |_| true);
        assert_eq!(watch.resume_at, Some(now + METER_RETRY_FIRST));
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
    fn arm64_emi_rails_map_additional_domains_and_keep_raw_rails() {
        // Live Snapdragon X Elite style set: CPU clusters, GPU, SYS, PSU_USB, USBC_TOTAL (0 mW).
        let (p, source, graphics_emi) = CpuPower::from_meters_with_origin(
            &values(&[
                ("CPU_CLUSTER_0", 9_410.0),
                ("CPU_CLUSTER_1", 700.0),
                ("CPU_CLUSTER_2", 780.0),
                ("GPU", 40.0),
                ("PSU_USB", 25_160.0),
                ("SYS", 25_910.0),
                ("USBC_TOTAL", 0.0),
                ("_Total", 99_999.0),
            ]),
            true,
        );
        assert_eq!(source, PowerSource::CpuRails);
        assert!(graphics_emi);
        assert_eq!(p.package, None);
        assert!((p.cores.unwrap() - 10.89).abs() < 0.01);
        assert_eq!(p.graphics, Some(0.04));
        assert_eq!(p.npu, None);
        assert_eq!(p.memory, None);
        assert_eq!(p.soc, None);
        assert_eq!(p.system, Some(25.91));
        assert_eq!(p.rails.get("PSU_USB"), Some(&25.16));
        assert_eq!(p.rails.get("USBC_TOTAL"), Some(&0.0));
        assert_eq!(p.rails.get("SYS"), Some(&25.91));
        assert_eq!(p.rails.get("GPU"), Some(&0.04));
        assert!(!p.rails.contains_key("_Total"));

        // Extended Qualcomm / Microsoft EMI rails: exact component wins over sub-rails,
        // `SYSTEM` wins over `SYS`, and 0 mW baselines are retained as `Some(0.0)`.
        let (p, _, graphics_emi) = CpuPower::from_meters_with_origin(
            &values(&[
                ("gpu_0", 1_500.0),
                ("gpu", 0.0),
                ("npu_0", 250.0),
                ("NPU", 0.0),
                ("memory_0", 500.0),
                ("MEMORY_1", 750.0),
                ("soc_0", 300.0),
                ("SOC", 1_200.0),
                ("SYS", 18_000.0),
                ("SYSTEM", 20_000.0),
                ("INFRA", 600.0),
                ("MULTIMEDIA", 0.0),
                ("ROP", 100.0),
                ("BAD_NEG", -5.0),
                ("BAD_NAN", f64::NAN),
                ("_total", 123_456.0),
            ]),
            true,
        );
        assert!(graphics_emi);
        assert_eq!(p.graphics, Some(0.0));
        assert_eq!(p.npu, Some(0.0));
        assert_eq!(p.memory, Some(1.25));
        assert_eq!(p.soc, Some(1.2));
        assert_eq!(p.system, Some(20.0));
        assert_eq!(p.rails.get("INFRA"), Some(&0.6));
        assert_eq!(p.rails.get("MULTIMEDIA"), Some(&0.0));
        assert_eq!(p.rails.get("ROP"), Some(&0.1));
        assert!(!p.rails.contains_key("BAD_NEG"));
        assert!(!p.rails.contains_key("BAD_NAN"));
        assert!(!p.rails.contains_key("_total"));

        // Sub-rails sum when no exact component rail exists.
        let (p, _, graphics_emi) = CpuPower::from_meters_with_origin(
            &values(&[
                ("GPU_CORE", 500.0),
                ("GPU_MEM", 250.0),
                ("NPU_0", 100.0),
                ("NPU_1", 400.0),
            ]),
            true,
        );
        assert!(graphics_emi);
        assert_eq!(p.graphics, Some(0.75));
        assert_eq!(p.npu, Some(0.5));

        // RAPL PP1 and DRAM take precedence over EMI GPU/MEMORY and clear `graphics_emi`.
        let (p, _, graphics_emi) = CpuPower::from_meters_with_origin(
            &values(&[
                ("RAPL_Package0_PP1", 3_000.0),
                ("GPU", 9_000.0),
                ("RAPL_Package0_DRAM", 2_000.0),
                ("MEMORY", 8_000.0),
            ]),
            true,
        );
        assert!(!graphics_emi);
        assert_eq!(p.graphics, Some(3.0));
        assert_eq!(p.memory, Some(2.0));

        // x64 (`emi_rails = false`) ignores all ARM64 EMI rails and leaves `rails` empty.
        let (p, source, graphics_emi) = CpuPower::from_meters_with_origin(
            &values(&[
                ("CPU_CLUSTER_0", 5_000.0),
                ("GPU", 1_000.0),
                ("NPU", 500.0),
                ("MEMORY", 1_000.0),
                ("SOC", 2_000.0),
                ("SYS", 25_000.0),
                ("PSU_USB", 25_000.0),
            ]),
            false,
        );
        assert_eq!(source, PowerSource::None);
        assert!(!graphics_emi);
        assert_eq!(
            (p.cores, p.graphics, p.npu, p.memory, p.soc, p.system),
            (None, None, None, None, None, None)
        );
        assert!(p.rails.is_empty());

        // `rails` is bounded to `MAX_EMI_RAILS` entries.
        let many: Vec<(String, f64)> = (0..80).map(|i| (format!("RAIL_{i:02}"), 100.0)).collect();
        let (p, _, _) = CpuPower::from_meters_with_origin(&many, true);
        assert_eq!(p.rails.len(), MAX_EMI_RAILS);
    }

    #[test]
    fn arm64_emi_rails_do_not_use_bare_rapl_suffixes() {
        let (p, source, graphics_emi) = CpuPower::from_meters_with_origin(
            &values(&[
                ("CPU_CLUSTER_0", 5_000.0),
                ("MEMORY_DRAM", 1_000.0),
                ("GPU_PP1", 2_000.0),
                ("SOC_PKG", 3_000.0),
            ]),
            true,
        );
        assert_eq!(source, PowerSource::CpuRails);
        assert_eq!(p.package, None);
        assert_eq!(p.cores, Some(5.0));
        assert_eq!(p.memory, Some(1.0));
        assert_eq!(p.graphics, Some(2.0));
        assert_eq!(p.soc, Some(3.0));
        assert!(graphics_emi);
        for name in ["MEMORY_DRAM", "GPU_PP1", "SOC_PKG"] {
            assert!(p.rails.contains_key(name), "{name}");
        }

        // Explicit `RAPL_` prefix (ASCII case-insensitive) still marks RAPL domains.
        let (p, source, graphics_emi) = CpuPower::from_meters_with_origin(
            &values(&[("rapl_package0_PKG", 7_000.0), ("CPU_CLUSTER_0", 5_000.0)]),
            true,
        );
        assert_eq!(source, PowerSource::Rapl);
        assert_eq!((p.package, p.cores), (Some(7.0), None));
        assert!(!graphics_emi);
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

    /// An Energy Meter whose reads report 40 W, then 10 W. How long its
    /// provider blocks is up to the test (`hold_replies`); a poll that waits
    /// for a reply until then waits as long as the worker takes.
    #[cfg(windows)]
    fn energy_meter() -> worker::BoundedWorker<i64, (i64, MeterSample)> {
        const PATIENCE: std::time::Duration = std::time::Duration::from_secs(60);
        worker::BoundedWorker::spawn_with_limits(
            "test-energy-history",
            "energy-history",
            PATIENCE,
            PATIENCE,
            PATIENCE,
            || Some(0u32),
            move |reads, request_ms| {
                *reads += 1;
                let package = Some(if *reads == 1 { 40.0 } else { 10.0 });
                worker::SampleOutcome::keep(Some((
                    request_ms,
                    MeterSample {
                        power: CpuPower {
                            package,
                            ..Default::default()
                        },
                        graphics_emi: false,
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
        meter: &mut worker::BoundedWorker<i64, (i64, MeterSample)>,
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

    /// How long a poll waits for the provider once it blocks.
    #[cfg(windows)]
    const BLOCKED_WAIT: std::time::Duration = std::time::Duration::from_millis(10);

    /// A fast Energy Meter reading, then a provider that blocks for a few
    /// samples, then a new reading: the view shows the first reading all
    /// along, and history counts each reading once.
    #[cfg(windows)]
    #[test]
    fn one_meter_reading_counts_once_in_history_while_the_provider_blocks() {
        use crate::history::{FRAME_MS, HistoryRecorder};
        let mut meter = energy_meter();
        let dir = meter_history_dir("meter-history");
        let mut history = HistoryRecorder::new(dir.clone());
        // Samples 200 ms apart from the start of a history frame.
        let start = 20_737 * 86_400_000;
        let mut shown = vec![record_meter_sample(&mut meter, &mut history, start)];
        let provider = meter.hold_replies(BLOCKED_WAIT);
        shown
            .extend((1..4).map(|i| record_meter_sample(&mut meter, &mut history, start + i * 200)));
        provider.deliver();
        shown
            .extend((4..6).map(|i| record_meter_sample(&mut meter, &mut history, start + i * 200)));
        // A sample in the next frame closes this one.
        record_meter_sample(&mut meter, &mut history, start + FRAME_MS);
        drop(history);
        assert_eq!(shown[..4], [Some(40.0); 4]);
        assert_eq!(shown[4..], [Some(10.0); 2]);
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
        let mut meter = energy_meter();
        let dir = meter_history_dir("meter-late-history");
        let mut history = HistoryRecorder::new(dir.clone());
        let start = 20_737 * 86_400_000;
        let mut shown = vec![record_meter_sample(&mut meter, &mut history, start)];
        let provider = meter.hold_replies(BLOCKED_WAIT);
        // The second read blocks past this sample.
        shown.push(record_meter_sample(
            &mut meter,
            &mut history,
            start + FRAME_MS,
        ));
        provider.deliver();
        // The third read blocks: the later frames only repeat the second.
        for frame in 2..5 {
            shown.push(record_meter_sample(
                &mut meter,
                &mut history,
                start + frame * FRAME_MS,
            ));
        }
        drop(history);
        assert_eq!(shown[..2], [Some(40.0); 2]);
        assert_eq!(shown[2..], [Some(10.0); 3]);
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
