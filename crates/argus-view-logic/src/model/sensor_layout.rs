//! Remember available sensor fields, never their numeric readings. Missing
//! samples retain their layout with unknown values until sensors are disabled.

use argus_core::hardware::{
    BoardMetric, CcdTemperature, CoreTemperature, CpuCoreSensors, CpuFanReading, CpuInfo,
    CpuLimitReason, CpuMetricKind, CpuSensorSource, CpuSensors, Hardware, IntegratedGpuSensors,
    SensorState, SmuState,
};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, PartialEq, Eq)]
struct CpuIdentity {
    name: String,
    vendor: String,
    family: u32,
    model: u32,
    stepping: u32,
    cores: u32,
    sockets: u32,
}

impl CpuIdentity {
    fn from_info(cpu: &CpuInfo) -> Self {
        Self {
            name: cpu.name.clone(),
            vendor: cpu.vendor.clone(),
            family: cpu.family,
            model: cpu.model,
            stepping: cpu.stepping,
            cores: cpu.cores,
            sockets: cpu.sockets,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct CoreTemplate {
    core: u32,
    group: u16,
    processor: u8,
    efficient: bool,
}

#[derive(Clone, Debug)]
pub struct PresentedMetric {
    pub kind: CpuMetricKind,
    pub value: Option<f32>,
    pub source: CpuSensorSource,
}

#[derive(Clone, Copy, Debug)]
pub struct PresentedLimit {
    pub reason: CpuLimitReason,
    pub active: Option<bool>,
    pub occurred: Option<bool>,
}

#[derive(Clone, Debug, Default)]
pub struct PresentedCpuSensors {
    pub state: SensorState,
    pub package_celsius: Option<f32>,
    pub package_source: Option<CpuSensorSource>,
    pub socket_celsius: Vec<Option<f32>>,
    pub control_celsius: Option<f32>,
    pub core_temperatures: Vec<CoreTemperature>,
    pub ccd_temperatures: Vec<CcdTemperature>,
    pub core_voltage: Option<f32>,
    pub core_vid: Option<f32>,
    pub package_watts: Option<f32>,
    pub integrated_gpu: Option<IntegratedGpuSensors>,
    pub metrics: Vec<PresentedMetric>,
    pub cores: Vec<CpuCoreSensors>,
    pub smu_state: Option<SmuState>,
    pub smu_table_version: Option<u32>,
    pub thermal_throttling: Option<bool>,
    pub board_sensor: Option<String>,
    pub board_fans: Vec<CpuFanReading>,
    pub board_metrics: Vec<BoardMetric>,
    pub limits: Vec<PresentedLimit>,
}

#[derive(Default)]
pub struct SensorFieldMask {
    cpu: Option<CpuIdentity>,
    presented: Option<PresentedCpuSensors>,
    metrics: BTreeMap<CpuMetricKind, CpuSensorSource>,
    cores: BTreeMap<u32, CoreTemplate>,
    core_fields: BTreeSet<&'static str>,
    fields: BTreeSet<&'static str>,
    limits: BTreeSet<CpuLimitReason>,
}

impl SensorFieldMask {
    pub fn observe(&mut self, hardware: &Hardware) {
        let id = CpuIdentity::from_info(&hardware.cpu);
        let Some(sensors) = hardware.cpu_sensors.as_ref() else {
            *self = Self {
                cpu: Some(id),
                ..Default::default()
            };
            return;
        };
        if self.cpu.as_ref() != Some(&id) {
            *self = Self {
                cpu: Some(id),
                ..Default::default()
            };
        }
        if sensors.core_voltage.is_some() {
            self.fields.insert("coreVoltage");
        }
        if sensors.core_vid.is_some() {
            self.fields.insert("coreVid");
        }
        if sensors.control_celsius.is_some() {
            self.fields.insert("controlCelsius");
        }
        if hardware.cpu.sockets == 2 && sensors.socket_celsius.len() == 2 {
            self.fields.insert("socketCelsius");
        }
        for metric in &sensors.metrics {
            self.metrics.insert(metric.kind, metric.source);
        }
        for core in &sensors.cores {
            self.cores.insert(
                core.core,
                CoreTemplate {
                    core: core.core,
                    group: core.group,
                    processor: core.processor,
                    efficient: core.efficient,
                },
            );
            if !core.limits.is_empty() {
                self.core_fields.insert("limits");
            }
            if core.celsius.is_some() {
                self.core_fields.insert("celsius");
            }
            if core.distance_to_limit.is_some() {
                self.core_fields.insert("distanceToLimit");
            }
            if core.clock_mhz.is_some() {
                self.core_fields.insert("clockMhz");
            }
            if core.effective_mhz.is_some() {
                self.core_fields.insert("effectiveMhz");
            }
            if core.watts.is_some() {
                self.core_fields.insert("watts");
            }
            if core.vid.is_some() {
                self.core_fields.insert("vid");
            }
            if core.multiplier.is_some() {
                self.core_fields.insert("multiplier");
            }
            if core.c0_percent.is_some() {
                self.core_fields.insert("c0Percent");
            }
            if core.thermal_throttling.is_some() {
                self.core_fields.insert("thermalThrottling");
            }
            if core.voltage.is_some() {
                self.core_fields.insert("voltage");
            }
            if core.smu_c0_percent.is_some() {
                self.core_fields.insert("smuC0Percent");
            }
            if core.c1_percent.is_some() {
                self.core_fields.insert("c1Percent");
            }
            if core.c6_percent.is_some() {
                self.core_fields.insert("c6Percent");
            }
            if core.os_c1_percent.is_some() {
                self.core_fields.insert("osC1Percent");
            }
            if core.os_c2_percent.is_some() {
                self.core_fields.insert("osC2Percent");
            }
            if core.os_c3_percent.is_some() {
                self.core_fields.insert("osC3Percent");
            }
        }
        for limit in &sensors.limits {
            self.limits.insert(limit.reason);
        }
        self.presented = self.present(Some(sensors));
    }

    pub fn current(&self) -> Option<&PresentedCpuSensors> {
        self.presented.as_ref()
    }

    pub fn has_field(&self, name: &str) -> bool {
        self.fields.contains(name)
    }

    pub fn has_core_field(&self, name: &str) -> bool {
        self.core_fields.contains(name)
    }

    pub fn present(&self, current: Option<&CpuSensors>) -> Option<PresentedCpuSensors> {
        let current = current?;
        let metrics = self
            .metrics
            .iter()
            .map(|(&kind, &source)| {
                current
                    .metrics
                    .iter()
                    .find(|m| m.kind == kind)
                    .map(|m| PresentedMetric {
                        kind: m.kind,
                        value: Some(m.value),
                        source: m.source,
                    })
                    .unwrap_or(PresentedMetric {
                        kind,
                        value: None,
                        source,
                    })
            })
            .collect();
        let limits = self
            .limits
            .iter()
            .map(|&reason| {
                current
                    .limits
                    .iter()
                    .find(|l| l.reason == reason)
                    .map(|l| PresentedLimit {
                        reason: l.reason,
                        active: Some(l.active),
                        occurred: Some(l.occurred),
                    })
                    .unwrap_or(PresentedLimit {
                        reason,
                        active: None,
                        occurred: None,
                    })
            })
            .collect();
        let cores = self
            .cores
            .values()
            .map(|tpl| {
                current
                    .cores
                    .iter()
                    .find(|c| c.core == tpl.core)
                    .cloned()
                    .unwrap_or(CpuCoreSensors {
                        core: tpl.core,
                        group: tpl.group,
                        processor: tpl.processor,
                        efficient: tpl.efficient,
                        ..Default::default()
                    })
            })
            .collect();
        Some(PresentedCpuSensors {
            state: current.state,
            package_celsius: current.package_celsius,
            package_source: current.package_source,
            socket_celsius: if self.has_field("socketCelsius") {
                (0..2)
                    .map(|i| current.socket_celsius.get(i).copied().flatten())
                    .collect()
            } else {
                Vec::new()
            },
            control_celsius: current.control_celsius,
            core_temperatures: current.core_temperatures.clone(),
            ccd_temperatures: current.ccd_temperatures.clone(),
            core_voltage: current.core_voltage,
            core_vid: current.core_vid,
            package_watts: current.package_watts,
            integrated_gpu: current.integrated_gpu.clone(),
            metrics,
            cores,
            smu_state: current.smu_state,
            smu_table_version: current.smu_table_version,
            thermal_throttling: current.thermal_throttling,
            board_sensor: current.board_sensor.clone(),
            board_fans: current.board_fans.clone(),
            board_metrics: current.board_readings().cloned().collect(),
            limits,
        })
    }
}

/// Column spans for the nonempty CPU sensor groups, in display order.
/// Try the breaks between the four groups. A heading and the gap below
/// its group take about as much height as another row of readings.
pub fn sensor_group_rows(counts: &[usize], columns: usize) -> Vec<Vec<usize>> {
    fn arrange(counts: &[usize], columns: usize) -> (usize, usize, Vec<Vec<usize>>) {
        (1..=counts.len().min(columns))
            .map(|end| {
                let (row, rest) = counts.split_at(end);
                // The shortest height all these groups can share. Use only
                // the columns they need at that height, so rows stay even.
                let mut height = row.iter().sum::<usize>().div_ceil(columns).max(1);
                let spans = |height| row.iter().map(move |count| count.div_ceil(height));
                while spans(height).sum::<usize>() > columns {
                    height += 1;
                }
                let (total, tallest, mut rows) = arrange(rest, columns);
                rows.insert(0, spans(height).collect());
                (total + height + 1, tallest.max(height), rows)
            })
            .min_by_key(|(total, tallest, rows)| (*total, *tallest, rows.len()))
            .unwrap_or_default()
    }
    arrange(counts, columns.max(1)).2
}

#[cfg(test)]
mod tests {
    use super::{SensorFieldMask, sensor_group_rows};
    use argus_core::hardware::{
        CpuCoreSensors, CpuInfo, CpuLimitReason, CpuLimitStatus, CpuMetric, CpuMetricKind,
        CpuSensorSource, CpuSensors, Hardware, SensorState,
    };
    use std::sync::Arc;

    #[test]
    fn sparse_groups_leave_columns_for_the_longer_groups() {
        let groups = &[5, 1, 7, 1];
        assert_eq!(sensor_group_rows(groups, 9), [vec![3, 1, 4, 1]]);
        assert_eq!(sensor_group_rows(groups, 4), [vec![3, 1], vec![3, 1]]);
        assert_eq!(sensor_group_rows(&[7], 6), [vec![4]]);
        assert_eq!(sensor_group_rows(&[2, 1], 1), [vec![1], vec![1]]);
        assert!(sensor_group_rows(&[], 4).is_empty());
    }

    #[test]
    fn package_positions_survive_a_missed_frame_but_values_do_not() {
        let mut mask = SensorFieldMask::default();
        let mut hw = Hardware::default();
        Arc::make_mut(&mut hw.cpu).sockets = 2;
        hw.cpu_sensors = Some(CpuSensors {
            state: SensorState::Ready,
            socket_celsius: vec![None, Some(59.)],
            ..Default::default()
        });
        mask.observe(&hw);
        assert_eq!(mask.current().unwrap().socket_celsius, [None, Some(59.)]);
        hw.cpu_sensors = Some(CpuSensors::unavailable(SensorState::Pending));
        mask.observe(&hw);
        assert_eq!(mask.current().unwrap().socket_celsius, [None, None]);
        Arc::make_mut(&mut hw.cpu).sockets = 1;
        mask.observe(&hw);
        assert!(mask.current().unwrap().socket_celsius.is_empty());
    }

    #[test]
    fn acpi_package_source_survives_missing_values_without_faking_temperature() {
        let mut mask = SensorFieldMask::default();
        let mut hw = Hardware {
            cpu_sensors: Some(CpuSensors {
                state: SensorState::Ready,
                package_celsius: Some(55.0),
                package_source: Some(CpuSensorSource::Acpi),
                ..Default::default()
            }),
            ..Default::default()
        };
        mask.observe(&hw);
        let shown = mask.current().unwrap();
        assert_eq!(shown.package_source, Some(CpuSensorSource::Acpi));
        assert_eq!(shown.package_celsius, Some(55.0));

        hw.cpu_sensors = Some(CpuSensors::unavailable(SensorState::NoData));
        mask.observe(&hw);
        let shown = mask.current().unwrap();
        assert_eq!(shown.state, SensorState::NoData);
        assert_eq!(shown.package_source, None);
        assert_eq!(shown.package_celsius, None);
    }

    #[test]
    fn missing_reads_preserve_fields_and_rows_without_preserving_values() {
        let mut mask = SensorFieldMask::default();
        let mut cpu_info = CpuInfo::default();
        cpu_info.model = 191;
        let cpu = Arc::new(cpu_info);
        let ready = Hardware {
            cpu: Arc::clone(&cpu),
            cpu_sensors: Some(CpuSensors {
                state: SensorState::Ready,
                core_vid: Some(1.2),
                metrics: vec![CpuMetric {
                    kind: CpuMetricKind::RingMhz,
                    source: CpuSensorSource::Msr,
                    value: 3600.0,
                }],
                cores: vec![CpuCoreSensors {
                    core: 0,
                    group: 0,
                    processor: 0,
                    clock_mhz: Some(4200.0),
                    ..Default::default()
                }],
                limits: vec![CpuLimitStatus {
                    reason: CpuLimitReason::Thermal,
                    active: false,
                    occurred: true,
                }],
                ..Default::default()
            }),
            ..Default::default()
        };
        mask.observe(&ready);

        let unavailable = Hardware {
            cpu: Arc::clone(&cpu),
            cpu_sensors: Some(CpuSensors::unavailable(SensorState::Pending)),
            ..Default::default()
        };
        mask.observe(&unavailable);
        let shown = mask
            .present(unavailable.cpu_sensors.as_ref())
            .expect("presented sensors");
        assert_eq!(shown.metrics[0].kind, CpuMetricKind::RingMhz);
        assert!(shown.metrics[0].value.is_none());
        assert_eq!(shown.cores[0].core, 0);
        assert!(shown.cores[0].clock_mhz.is_none());
        assert!(mask.has_core_field("clockMhz"));
        assert!(shown.limits[0].active.is_none());
        assert!(mask.has_field("coreVid"));

        mask.observe(&Hardware {
            cpu,
            cpu_sensors: None,
            ..Default::default()
        });
        assert!(!mask.has_field("coreVid"));
        assert!(
            mask.present(unavailable.cpu_sensors.as_ref())
                .unwrap()
                .metrics
                .is_empty()
        );
    }
}
