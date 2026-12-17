//! Cross-check Intel hybrid clocks against the service's existing counters.
//! A single reference frequency can overstate the speed of efficiency cores.
use super::super::{CpuCoreSensors, CpuInfo};
use super::valid_mhz;

pub(super) struct Clocks {
    physical: Vec<u32>,
    overall: u32,
}

/// The service averages APERF/time and MPERF/time over the same siblings.
/// Divide their effective MHz by C0 residency to get MHz while running.
/// Reject the entire set if any ratio is unreliable or the topology changed.
pub(super) fn active(cpu: &CpuInfo, sensors: &[CpuCoreSensors]) -> Option<Clocks> {
    if cpu.vendor != "GenuineIntel"
        || cpu.performance_cores == 0
        || (cpu.efficiency_cores == 0 && cpu.low_power_cores == 0)
        || sensors.len() != cpu.cores as usize
        || cpu.threads.len() != cpu.logical as usize
        || sensors.is_empty()
    {
        return None;
    }
    let mut physical = vec![0; sensors.len()];
    let mut effective = 0.;
    let mut busy = 0.;
    for sensor in sensors {
        let thread = &cpu.threads[cpu.thread_index(sensor.group, sensor.processor)?];
        let slot = physical.get_mut(sensor.core as usize)?;
        if *slot != 0 || thread.core != sensor.core || thread.efficient != sensor.efficient {
            return None;
        }
        let c0 = f64::from(sensor.c0_percent?);
        if !(0.5..=100.).contains(&c0) {
            return None;
        }
        let mhz = f64::from(sensor.effective_mhz?);
        *slot = valid_mhz(mhz * 100. / c0)?;
        effective += mhz;
        busy += c0;
    }
    // A validated representative for each physical core does not by itself
    // validate every logical sibling. Check before changing the destination.
    if cpu
        .threads
        .iter()
        .any(|t| t.core as usize >= physical.len())
    {
        return None;
    }
    Some(Clocks {
        physical,
        overall: valid_mhz(effective * 100. / busy)?,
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
        if clocks.len() != cpu.threads.len() || clocks.contains(&0) || ONCE.is_completed() {
            return;
        }
        ONCE.call_once(|| {
            for efficient in [false, true] {
                let mut n = 0u64;
                let mut windows = 0u64;
                let mut active = 0u64;
                for (t, &mhz) in cpu.threads.iter().zip(clocks) {
                    if t.efficient == efficient {
                        n += 1;
                        windows += u64::from(mhz);
                        active += u64::from(self.physical[t.core as usize]);
                    }
                }
                if let Some(count) = std::num::NonZeroU64::new(n) {
                    log::info!(
                        "hybrid clocks: efficient={efficient}; threads={count}; windows_mhz={}; active_mhz={}",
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
                        effective_mhz: Some(330.),
                        c0_percent: Some(10.),
                        ..Default::default()
                    },
                    CpuCoreSensors {
                        processor: 1,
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
    fn rejects_partial_idle_and_mismatched_frames_as_a_unit() {
        for case in 0..9 {
            let mut hw = sample();
            let sensors = hw.cpu_sensors.as_mut().unwrap();
            match case {
                0 => sensors.cores[0].c0_percent = Some(0.1),
                1 => sensors.cores[1].effective_mhz = None,
                2 => sensors.cores[1].c0_percent = Some(f32::NAN),
                3 => sensors.cores[0].effective_mhz = Some(9000.),
                4 => sensors.cores[0].processor = 7,
                5 => sensors.cores[0] = sensors.cores[1].clone(),
                6 => sensors.cores.truncate(1),
                7 => std::sync::Arc::make_mut(&mut hw.cpu).vendor = "AuthenticAMD".into(),
                _ => sensors.state = SensorState::default(),
            }
            hw.supplement_cpu_clocks();
            assert_eq!(hw.core_mhz, [4530, 4530, 4570]);
            assert_eq!(hw.cpu_mhz, Some(4540));
        }
    }
}
