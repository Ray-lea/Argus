//! The live icon follows a percentage or CPU temperature. Keep the latest values so a new
//! selection can take effect even between two background samples.
use std::time::Instant;

use argus_core::Snapshot;
use argus_view_logic::heat::{Bounds, HIGH, Heat, Level};
use argus_view_logic::monitor_projection::{main_gpu, measured, metric_key};
use argus_view_logic::status::used_percent;

use crate::settings::{Thresholds, TrayMetric};

#[derive(Clone, Copy, Default)]
pub(in crate::shell) struct Sample {
    cpu: Option<f64>,
    cpu_temperature: Option<f64>,
    memory: Option<f64>,
    gpu: Option<f64>,
    npu: Option<f64>,
    gpu_memory: Option<f64>,
    disk_active: Option<f64>,
}

impl From<&Snapshot> for Sample {
    fn from(snapshot: &Snapshot) -> Self {
        let system = &snapshot.system;
        let hardware = &snapshot.hardware;
        let gpu = main_gpu(hardware);
        Self {
            cpu: Some(f64::from(system.cpu)),
            cpu_temperature: argus_view_logic::model::cpu_temperature(hardware),
            memory: used_percent(system.mem_used, system.mem_total),
            gpu: gpu.map(|g| f64::from(g.util)),
            npu: argus_view_logic::monitor_projection::busiest_npu(hardware)
                .and_then(|n| n.util)
                .map(f64::from),
            gpu_memory: gpu.and_then(|g| used_percent(g.dedicated_used, g.info.dedicated_total)),
            disk_active: hardware
                .disks
                .iter()
                .filter_map(|disk| disk.active.filter(|value| value.is_finite()))
                .reduce(f32::max)
                .map(f64::from),
        }
    }
}

impl Sample {
    fn value(self, metric: TrayMetric) -> Option<f64> {
        match metric {
            TrayMetric::Cpu => self.cpu,
            // Number icons can display three digits. Only the graph and
            // runner should saturate at 100; preserve the actual temperature.
            TrayMetric::CpuTemperature => {
                return self
                    .cpu_temperature
                    .filter(|v| v.is_finite() && (0.0..=255.0).contains(v));
            }
            TrayMetric::Memory => self.memory,
            TrayMetric::Gpu => self.gpu,
            TrayMetric::Npu => self.npu,
            TrayMetric::GpuMemory => self.gpu_memory,
            TrayMetric::DiskActive => self.disk_active,
        }
        .filter(|value| value.is_finite())
        .map(|value| value.clamp(0., 100.))
    }

    pub(super) fn memory(self) -> Option<u8> {
        self.value(TrayMetric::Memory).map(|v| v.round() as u8)
    }

    pub(in crate::shell) fn title(self) -> String {
        let title = crate::shell::app_title();
        let (Some(cpu), Some(memory)) = (self.value(TrayMetric::Cpu), self.memory()) else {
            return title;
        };
        let usage = argus_core::tr!("tray.tooltip", cpu = cpu.round() as u8, memory = memory);
        format!("{title}\n{usage}")
    }
}

#[derive(Default)]
pub(super) struct Meter {
    pub metric: TrayMetric,
    pub latest: Sample,
    pub limits: Thresholds,
    heat: Heat,
}

impl Meter {
    pub fn select(&mut self, metric: TrayMetric) -> bool {
        if self.metric == metric {
            return false;
        }
        self.metric = metric;
        self.heat = Heat::default();
        true
    }

    /// The icon shows whole numbers, but fractional thresholds use the
    /// same precision and hold duration as the corresponding monitor row.
    pub fn reading(&mut self, now: Instant) -> (Option<u8>, u8) {
        let metric = self.metric.metric();
        let value = self.latest.value(self.metric);
        let level = Bounds::of(metric, &self.limits, Some(HIGH)).map_or(0, |bounds| {
            let value = value.map(|v| measured(v, &bounds));
            match self.heat.settle(metric_key(metric), value, &bounds, now) {
                Level::Normal => 0,
                Level::High => 1,
                Level::Critical => 2,
            }
        });
        (value.map(|v| v.round() as u8), level)
    }
}

#[cfg(test)]
mod tests {
    use super::{Meter, Sample};
    use crate::settings::{Limit, Thresholds, TrayMetric};
    use argus_core::Snapshot;
    use argus_core::hardware::{DiskStats, GpuInfo, GpuStats};
    use std::time::{Duration, Instant};

    #[test]
    fn tooltip_percentages_match_the_icon_at_half_values() {
        let mut meter = Meter {
            latest: Sample {
                cpu: Some(80.5),
                memory: Some(62.5),
                ..Default::default()
            },
            ..Default::default()
        };
        let expected = argus_core::tr!("tray.tooltip", cpu = "81", memory = "63");
        assert_eq!(meter.reading(Instant::now()).0, Some(81));
        meter.select(TrayMetric::Memory);
        assert_eq!(meter.reading(Instant::now()).0, Some(63));
        assert!(meter.latest.title().ends_with(&expected));
    }

    #[test]
    fn the_tray_measures_the_load_as_the_monitors_do() {
        for (high, load, expected) in [
            (80.2, 80.3_f32, (80, 1)),
            (79.9, 79.8, (80, 0)),
            (80.5, 80.4, (80, 0)),
            // 80.449997: 80.4.
            (80.5, 80.45, (80, 0)),
            (80.5, 80.46, (80, 1)),
            (80.5, 80.6, (81, 1)),
            (80., 79.6, (80, 1)),
            (80., 79.4, (79, 0)),
        ] {
            let limit = Limit {
                high: Some(high),
                ..Default::default()
            };
            let mut meter = Meter {
                limits: Thresholds([("cpu".to_owned(), limit)].into()),
                latest: Sample {
                    cpu: Some(f64::from(load)),
                    ..Default::default()
                },
                ..Default::default()
            };
            let (percent, level) = meter.reading(Instant::now());
            assert_eq!((percent.unwrap(), level), expected, "{load} against {high}");
        }
    }

    #[test]
    fn percentages_follow_the_main_gpu_and_busiest_disk_and_keep_gaps() {
        let mut snapshot = Snapshot::default();
        let empty = Sample::from(&snapshot);
        for metric in TrayMetric::ALL.into_iter().skip(1) {
            assert_eq!(empty.value(metric), None);
        }
        snapshot.system.cpu = 9.;
        snapshot.system.mem_used = 3;
        snapshot.system.mem_total = 4;
        let mut info = GpuInfo::default();
        info.dedicated_total = 8;
        snapshot.hardware.gpus = vec![
            GpuStats {
                util: 92.,
                ..Default::default()
            },
            GpuStats {
                info: info.into(),
                dedicated_used: 2,
                util: 37.,
                ..Default::default()
            },
        ];
        snapshot.hardware.disks = [None, Some(64.), Some(12.)]
            .map(|active| DiskStats {
                active,
                ..Default::default()
            })
            .into();
        snapshot.hardware.npus.push(argus_core::hardware::NpuStats {
            util: Some(43.),
            ..Default::default()
        });
        let sample = Sample::from(&snapshot);
        assert_eq!(
            TrayMetric::ALL.map(|metric| sample.value(metric)),
            [
                Some(9.),
                Some(75.),
                Some(37.),
                Some(25.),
                Some(64.),
                Some(43.),
                None
            ]
        );
        let mut meter = Meter {
            metric: TrayMetric::CpuTemperature,
            latest: sample,
            ..Default::default()
        };
        assert_eq!(meter.reading(Instant::now()).0, None);
        meter.latest.cpu_temperature = Some(103.2);
        assert_eq!(meter.reading(Instant::now()).0, Some(103));
        snapshot.hardware.gpus.pop();
        snapshot.hardware.npus.clear();
        snapshot.hardware.gpus[0].util = f32::NAN;
        let missing = Sample::from(&snapshot);
        assert_eq!(missing.value(TrayMetric::Gpu), None);
        assert_eq!(missing.value(TrayMetric::Npu), None);
        assert_eq!(missing.value(TrayMetric::GpuMemory), None);
    }

    #[test]
    fn changing_or_losing_a_reading_restarts_its_hold() {
        let limit = Limit {
            critical: Some(40.),
            hold: 3,
            ..Default::default()
        };
        let mut meter = Meter {
            latest: Sample {
                cpu: Some(95.),
                gpu: Some(45.),
                ..Default::default()
            },
            limits: Thresholds([("gpu".to_owned(), limit)].into()),
            ..Default::default()
        };
        let now = Instant::now();
        let later = now + Duration::from_secs(3);
        assert_eq!(meter.reading(now), (Some(95), 1));
        meter.select(TrayMetric::Gpu);
        assert_eq!(meter.reading(now), (Some(45), 0));
        assert_eq!(meter.reading(later), (Some(45), 2));
        meter.select(TrayMetric::Cpu);
        meter.select(TrayMetric::Gpu);
        assert_eq!(meter.reading(later), (Some(45), 0));
        meter.latest.gpu = None;
        assert_eq!(meter.reading(later), (None, 0));
        meter.latest.gpu = Some(45.);
        assert_eq!(meter.reading(later + Duration::from_secs(4)), (Some(45), 0));
    }
}
