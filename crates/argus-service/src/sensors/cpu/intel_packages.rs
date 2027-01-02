//! Two-socket Xeons with package-scoped temperature and RAPL MSRs.
//! Intel package MSRs follow the executing processor. Each socket needs
//! its own target temperature and RAPL energy baseline.
use super::{Affinity, Identity, Module, counters::EnergyCounter, energy_unit, intel_temperature};
use argus_core::hardware::{CpuInfo, CpuSensorSource, CpuSensors};
use std::time::Instant;

pub(super) fn supported(id: Identity) -> bool {
    id.intel && id.family == 6 && matches!(id.model, 0x3f | 0x4f | 0x55)
}

type Processor = (u16, u8);

pub(super) struct Dual {
    representatives: [Processor; 2],
    energy: [EnergyCounter; 2],
}

struct Registers {
    target: Option<u64>,
    thermal: Option<u64>,
    unit: Option<u64>,
    energy: Option<u64>,
    at: Instant,
}

impl Dual {
    pub(super) fn new(info: &CpuInfo) -> Option<Self> {
        if info.sockets != 2
            || info.core_sockets.len() != info.cores as usize
            || info.threads.len() != info.logical as usize
            || info.logical > 256
        {
            return None;
        }
        let mut first = [None; 2];
        for thread in &info.threads {
            let socket = *info.core_sockets.get(thread.core as usize)?;
            first
                .get_mut(usize::from(socket))?
                .get_or_insert((thread.group, thread.processor));
        }
        Some(Self {
            representatives: [first[0]?, first[1]?],
            energy: Default::default(),
        })
    }

    pub(super) fn sample(&mut self, module: &Module, id: Identity, frame: &mut CpuSensors) {
        self.collect(id, frame, |(group, processor)| {
            let _affinity = Affinity::set(group, processor)?;
            let local = Identity::current()?;
            if !supported(local) || local.model != id.model {
                return None;
            }
            let thermal = local.thermal & (1 << 6) != 0;
            Some(Registers {
                target: thermal.then(|| module.msr(0x1a2)).flatten(),
                thermal: thermal.then(|| module.msr(0x1b1)).flatten(),
                unit: module.msr(0x606),
                energy: module.msr(0x611),
                at: Instant::now(),
            })
        });
    }

    fn collect(
        &mut self,
        id: Identity,
        frame: &mut CpuSensors,
        mut read: impl FnMut(Processor) -> Option<Registers>,
    ) {
        let mut watts = [None; 2];
        frame.socket_celsius.clear();
        for (index, processor) in self.representatives.into_iter().enumerate() {
            let Some(raw) = read(processor) else {
                self.energy[index] = EnergyCounter::default();
                frame.socket_celsius.push(None);
                continue;
            };
            let temperature = raw.thermal.zip(raw.target).and_then(|(status, target)| {
                intel_temperature(status, ((target >> 16) & 255) as u32)
            });
            frame.socket_celsius.push(temperature);
            let scale = raw.unit.map_or(0., |v| energy_unit(id, v as u32));
            watts[index] = self.energy[index].sample_package(raw.energy, scale, raw.at);
        }
        // Temperature summaries follow the hottest available package. A
        // missing energy delta must never turn into a partial machine total.
        frame.package_celsius = frame
            .socket_celsius
            .iter()
            .flatten()
            .copied()
            .reduce(f32::max);
        frame.package_source = frame.package_celsius.map(|_| CpuSensorSource::Msr);
        frame.package_watts = watts[0].zip(watts[1]).map(|(a, b)| a + b);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sensors::cpu::module_for;
    use argus_core::hardware::CpuThread;
    use std::time::Duration;

    const CPU: Identity = Identity {
        intel: true,
        family: 6,
        model: 0x3f,
        thermal: 65,
    };

    fn info() -> CpuInfo {
        let mut info = CpuInfo::default();
        info.sockets = 2;
        info.cores = 2;
        info.logical = 4;
        info.core_sockets = vec![0, 1];
        info.threads = [(0, 0, 0), (0, 1, 0), (1, 0, 1), (1, 1, 1)]
            .map(|(group, processor, core)| CpuThread {
                group,
                processor,
                core,
                ..Default::default()
            })
            .into();
        info
    }

    #[test]
    fn requires_a_complete_map_and_supported_socket_count_and_model() {
        for model in [0x3f, 0x4f, 0x55] {
            let id = Some(Identity { model, ..CPU });
            assert!(module_for(id, 2).is_ok());
            assert!(module_for(id, 4).is_err());
        }
        assert!(module_for(Some(Identity { model: 0x6a, ..CPU }), 2).is_err());
        assert!(
            module_for(
                Some(Identity {
                    intel: false,
                    family: 0x19,
                    ..CPU
                }),
                2
            )
            .is_err()
        );
        let mut topology = info();
        let mut dual = Dual::new(&topology).unwrap();
        assert_eq!(dual.representatives, [(0, 0), (1, 0)]);
        topology.threads[2].group = 0;
        topology.threads[2].processor = 2;
        topology.threads[3].group = 0;
        topology.threads[3].processor = 3;
        dual = Dual::new(&topology).unwrap();
        assert_eq!(dual.representatives, [(0, 0), (0, 2)]);
        for invalid in [vec![], vec![0, 0], vec![0, 2], vec![0]] {
            topology.core_sockets = invalid;
            assert!(Dual::new(&topology).is_none());
        }
    }

    #[test]
    fn gold_6242r_selects_one_thread_per_socket_across_processor_groups() {
        // #1120: 40 cores and 80 threads. The group boundary need not
        // coincide with the start of the second socket.
        for (boundary, second) in [(40, (1, 0)), (64, (0, 40))] {
            let mut topology = CpuInfo::default();
            topology.sockets = 2;
            topology.cores = 40;
            topology.logical = 80;
            topology.core_sockets = (0..40).map(|core| core / 20).collect();
            topology.threads = (0..80)
                .map(|i| CpuThread {
                    group: u16::from(i / boundary),
                    processor: i % boundary,
                    core: u32::from(i / 2),
                    ..Default::default()
                })
                .collect();
            let dual = Dual::new(&topology).unwrap();
            assert_eq!(dual.representatives, [(0, 0), second]);
        }
    }

    #[test]
    fn independent_targets_energy_units_and_stalled_socket_recovery() {
        let mut dual = Dual::new(&info()).unwrap();
        let start = Instant::now();
        let mut frame = CpuSensors::default();
        for tick in 0..5u64 {
            dual.collect(CPU, &mut frame, |(socket, processor)| {
                assert_eq!(processor, 0);
                if tick == 2 && socket == 0 {
                    return None;
                }
                let (target, delta, exponent, rate) = if socket == 0 {
                    (100, 29, 10, 45)
                } else {
                    (90, 33, 12, 60)
                };
                Some(Registers {
                    target: Some(target << 16),
                    thermal: Some((1 << 31) | (delta << 16)),
                    energy: Some((tick * rate) << exponent),
                    unit: Some(exponent << 8),
                    at: start + Duration::from_secs(tick),
                })
            });
            assert_eq!(
                frame.socket_celsius,
                [(tick != 2).then_some(71.), Some(57.)]
            );
            assert_eq!(
                frame.package_celsius,
                Some(if tick == 2 { 57. } else { 71. })
            );
            assert_eq!(frame.package_watts, matches!(tick, 1 | 4).then_some(105.));
        }
        dual.collect(CPU, &mut frame, |_| None);
        assert_eq!(frame.socket_celsius, [None, None]);
        assert!(frame.package_celsius.is_none() && frame.package_source.is_none());
        assert!(frame.package_watts.is_none());

        // A valid reading also records the package temperature source.
        dual.collect(CPU, &mut frame, |_| {
            Some(Registers {
                target: Some(100 << 16),
                thermal: Some((1 << 31) | (30 << 16)),
                energy: None,
                unit: None,
                at: start,
            })
        });
        assert_eq!(frame.package_celsius, Some(70.));
        assert_eq!(
            frame.package_source,
            Some(argus_core::hardware::CpuSensorSource::Msr)
        );
    }
}
