//! Cross-check Intel hybrid clocks against the service's existing counters.
//! A single reference frequency can overstate the speed of efficiency cores.
use super::super::{CpuCoreSensors, CpuInfo};
use super::valid_mhz;

/// Below this C0 residency the active-clock ratio rests on too few cycles.
const MIN_C0_PERCENT: f64 = 0.5;

pub(super) struct Clocks {
    physical: Vec<u32>,
    /// Physical cores that were too idle for a ratio and use `IA32_PERF_STATUS`.
    #[cfg_attr(not(windows), allow(dead_code))]
    perf_status: Vec<bool>,
    overall: u32,
}

/// Why a hybrid frame keeps the original clock path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Fallback {
    /// Not an Intel hybrid processor; the original path is the intended one.
    Unsupported,
    /// Package data arrived without per-core readings yet.
    NoCores,
    /// The frame's cores do not match the processor topology.
    Topology,
    /// A core has neither a usable active ratio nor a `PERF_STATUS` clock.
    Reading,
}

impl Fallback {
    pub(super) fn log(self) {
        let reason = match self {
            Self::Unsupported | Self::NoCores => return,
            Self::Topology => "topology",
            Self::Reading => "missing reading",
        };
        crate::diagnostics::warn("hybrid clocks fallback", format_args!("reason={reason}"));
    }
}

/// The service averages APERF/time and MPERF/time over the same siblings.
/// Divide their effective MHz by C0 residency to get MHz while running. A core
/// too idle for that ratio takes its `PERF_STATUS` clock from the same frame,
/// so the result never mixes in Windows readings. Reject the entire set if a
/// core has neither reading or the topology changed.
pub(super) fn active(cpu: &CpuInfo, sensors: &[CpuCoreSensors]) -> Result<Clocks, Fallback> {
    if cpu.vendor != "GenuineIntel"
        || cpu.performance_cores == 0
        || (cpu.efficiency_cores == 0 && cpu.low_power_cores == 0)
    {
        return Err(Fallback::Unsupported);
    }
    if sensors.is_empty() {
        return Err(Fallback::NoCores);
    }
    if sensors.len() != cpu.cores as usize || cpu.threads.len() != cpu.logical as usize {
        return Err(Fallback::Topology);
    }
    let mut physical = vec![0; sensors.len()];
    let mut perf_status = vec![false; sensors.len()];
    let mut effective = 0.;
    let mut busy = 0.;
    for sensor in sensors {
        let thread = cpu
            .thread_index(sensor.group, sensor.processor)
            .map(|index| &cpu.threads[index])
            .ok_or(Fallback::Topology)?;
        let index = sensor.core as usize;
        let slot = physical.get_mut(index).ok_or(Fallback::Topology)?;
        if *slot != 0 || thread.core != sensor.core || thread.efficient != sensor.efficient {
            return Err(Fallback::Topology);
        }
        let ratio = sensor
            .effective_mhz
            .zip(sensor.c0_percent)
            .map(|(mhz, c0)| (f64::from(mhz), f64::from(c0)))
            .filter(|(_, c0)| (MIN_C0_PERCENT..=100.).contains(c0))
            .and_then(|(mhz, c0)| Some((valid_mhz(mhz * 100. / c0)?, mhz, c0)));
        *slot = if let Some((mhz, sum, c0)) = ratio {
            effective += sum;
            busy += c0;
            mhz
        } else {
            perf_status[index] = true;
            sensor
                .clock_mhz
                .and_then(|mhz| valid_mhz(f64::from(mhz)))
                .ok_or(Fallback::Reading)?
        };
    }
    // A validated representative for each physical core does not by itself
    // validate every logical sibling. Check before changing the destination.
    if cpu
        .threads
        .iter()
        .any(|t| t.core as usize >= physical.len())
    {
        return Err(Fallback::Topology);
    }
    // Weight by active time; with every core idle, average the clocks instead.
    let overall = if busy > 0. {
        valid_mhz(effective * 100. / busy)
    } else {
        let threads: Vec<u32> = cpu
            .threads
            .iter()
            .map(|t| physical[t.core as usize])
            .collect();
        super::clock_total(None, &threads, cpu.logical)
    };
    Ok(Clocks {
        physical,
        perf_status,
        overall: overall.ok_or(Fallback::Reading)?,
    })
}

impl Clocks {
    pub(super) fn apply(self, cpu: &CpuInfo, clocks: &mut Vec<u32>, total: &mut Option<u32>) {
        #[cfg(windows)]
        self.log_comparison(cpu, clocks);
        clocks.clear();
        clocks.extend(cpu.threads.iter().map(|t| self.physical[t.core as usize]));
        *total = Some(self.overall);
    }

    #[cfg(windows)]
    fn log_comparison(&self, cpu: &CpuInfo, clocks: &[u32]) {
        static ONCE: std::sync::Once = std::sync::Once::new();
        // The first frames lack APERF/MPERF deltas; wait for at least one ratio.
        if clocks.len() != cpu.threads.len()
            || clocks.contains(&0)
            || self.perf_status.iter().all(|v| *v)
            || ONCE.is_completed()
        {
            return;
        }
        ONCE.call_once(|| {
            for efficient in [false, true] {
                let mut n = 0u64;
                let mut windows = 0u64;
                let mut active = 0u64;
                let mut perf_status = 0u64;
                for (t, &mhz) in cpu.threads.iter().zip(clocks) {
                    if t.efficient == efficient {
                        n += 1;
                        windows += u64::from(mhz);
                        active += u64::from(self.physical[t.core as usize]);
                        perf_status += u64::from(self.perf_status[t.core as usize]);
                    }
                }
                if let Some(count) = std::num::NonZeroU64::new(n) {
                    log::info!(
                        "hybrid clocks: efficient={efficient}; threads={count}; windows_mhz={}; active_mhz={}; perf_status_threads={perf_status}",
                        windows / count,
                        active / count
                    );
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use crate::hardware::{CpuCoreSensors, CpuInfo, CpuSensors, CpuThread, Hardware, SensorState};

    fn sample() -> Hardware {
        let p = CpuThread::default();
        let e = CpuThread {
            core: 1,
            group: 1,
            efficient: true,
            ..Default::default()
        };
        Hardware {
            cpu: CpuInfo {
                vendor: "GenuineIntel".into(),
                cores: 2,
                logical: 3,
                performance_cores: 1,
                efficiency_cores: 1,
                threads: vec![p, CpuThread { processor: 1, ..p }, e],
                ..Default::default()
            }
            .into(),
            core_mhz: vec![4530, 4530, 4570],
            cpu_mhz: Some(4540),
            cpu_sensors: Some(CpuSensors {
                state: SensorState::Ready,
                cores: vec![
                    CpuCoreSensors {
                        core: 1,
                        group: 1,
                        efficient: true,
                        clock_mhz: Some(3400.),
                        effective_mhz: Some(330.),
                        c0_percent: Some(10.),
                        ..Default::default()
                    },
                    CpuCoreSensors {
                        processor: 1,
                        clock_mhz: Some(4600.),
                        effective_mhz: Some(1800.),
                        c0_percent: Some(40.),
                        ..Default::default()
                    },
                ],
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    #[test]
    fn resolves_smt_and_efficiency_clocks_by_identity_and_weights_active_time() {
        let mut hw = sample();
        hw.supplement_cpu_clocks();
        assert_eq!(hw.core_mhz, [4500, 4500, 3300]);
        assert_eq!(hw.cpu_mhz, Some(4260));
        assert_eq!(hw.cpu_sensors.unwrap().cores[0].effective_mhz, Some(330.));
    }

    #[test]
    fn idle_cores_take_perf_status_clocks_without_falling_back_to_windows() {
        for case in 0..4 {
            let mut hw = sample();
            let idle = &mut hw.cpu_sensors.as_mut().unwrap().cores[0];
            match case {
                0 => idle.c0_percent = Some(0.1),
                1 => idle.effective_mhz = None,
                2 => idle.c0_percent = Some(f32::NAN),
                _ => idle.effective_mhz = Some(9000.),
            }
            hw.supplement_cpu_clocks();
            assert_eq!(hw.core_mhz, [4500, 4500, 3400], "case {case}");
            assert_eq!(hw.cpu_mhz, Some(4500), "case {case}");
        }
    }

    #[test]
    fn all_idle_cores_average_perf_status_clocks() {
        let mut hw = sample();
        for core in &mut hw.cpu_sensors.as_mut().unwrap().cores {
            core.c0_percent = Some(0.1);
        }
        hw.supplement_cpu_clocks();
        assert_eq!(hw.core_mhz, [4600, 4600, 3400]);
        assert_eq!(hw.cpu_mhz, Some(4200));
    }

    #[test]
    fn rejects_missing_readings_and_mismatched_frames_as_a_unit() {
        for case in 0..8 {
            let mut hw = sample();
            let sensors = hw.cpu_sensors.as_mut().unwrap();
            match case {
                0 => {
                    sensors.cores[0].c0_percent = Some(0.1);
                    sensors.cores[0].clock_mhz = None;
                }
                1 => {
                    sensors.cores[1].effective_mhz = None;
                    sensors.cores[1].clock_mhz = Some(f32::NAN);
                }
                2 => sensors.cores[0].processor = 7,
                3 => sensors.cores[0] = sensors.cores[1].clone(),
                4 => sensors.cores.truncate(1),
                5 => std::sync::Arc::make_mut(&mut hw.cpu).vendor = "AuthenticAMD".into(),
                6 => std::sync::Arc::make_mut(&mut hw.cpu).efficiency_cores = 0,
                _ => sensors.state = SensorState::default(),
            }
            hw.supplement_cpu_clocks();
            assert_eq!(hw.core_mhz, [4530, 4530, 4570], "case {case}");
            assert_eq!(hw.cpu_mhz, Some(4540), "case {case}");
        }
    }

    #[test]
    fn classifies_fallback_reasons() {
        use super::{Fallback, active};
        let hw = sample();
        let mut cores = hw.cpu_sensors.unwrap().cores;
        let mut amd = (*hw.cpu).clone();
        amd.vendor = "AuthenticAMD".into();
        assert!(matches!(active(&amd, &cores), Err(Fallback::Unsupported)));
        assert!(matches!(active(&hw.cpu, &[]), Err(Fallback::NoCores)));
        cores[0].c0_percent = None;
        cores[0].clock_mhz = None;
        assert!(matches!(active(&hw.cpu, &cores), Err(Fallback::Reading)));
        cores.truncate(1);
        assert!(matches!(active(&hw.cpu, &cores), Err(Fallback::Topology)));
    }
}
