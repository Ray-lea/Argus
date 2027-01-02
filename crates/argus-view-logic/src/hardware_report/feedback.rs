//! A fixed reading selected by the user. No polling, raw tables or device identifiers.
use super::one_line;
use argus_core::hardware::disk_details::{AtaMetric, DiskDetails};
use argus_core::hardware::{
    CpuMetricKind as Kind, CpuSensorSource, Hardware, SensorState, model_code,
};
use serde_json::{Value, json};
use std::sync::OnceLock;

#[derive(Clone, Debug)]
pub struct Reading {
    pub code: String,
    pub device: String,
    pub firmware: Option<String>,
    pub metric: String,
    pub label_key: String,
    pub value: Option<String>,
    pub unit: String,
    pub source: String,
    pub state: &'static str,
    /// Independent of the selected value when Windows supplied the clock.
    sensor_state: Option<SensorState>,
    pub attribute: Option<u8>,
    pub table: Option<u32>,
    pub disk_index: Option<u32>,
    pub queried_at: Option<u64>,
}

impl Reading {
    pub fn issue(&self) -> (String, String) {
        (format!("[读数异常] {}", self.code), self.code.clone()) // i18n-ignore
    }

    pub(super) fn summary(&self) -> String {
        let value = self.value.as_deref().unwrap_or("—");
        format!(
            "- Reading: {} / {} = {value} {} ({}; {})",
            self.device, self.metric, self.unit, self.source, self.state
        )
    }

    pub(super) fn data(&self) -> Value {
        let mut data = json!({
            "device": self.device, "firmware": self.firmware, "metric": self.metric,
            "value": self.value, "unit": self.unit, "source": self.source, "state": self.state,
            "attribute": self.attribute, "tableVersion": self.table.map(|v|format!("{v:08X}")),
            "queriedAt": self.queried_at,
        });
        if let Some(state) = self.sensor_state {
            data["sensorState"] = json!(state.as_str());
        }
        data
    }
}

struct Device {
    code: String,
    name: String,
    firmware: Option<String>,
    table: Option<u32>,
    index: Option<u32>,
}

impl Device {
    fn reading(
        &self,
        metric: &str,
        label: &str,
        unit: &str,
        source: &str,
        value: Option<String>,
    ) -> Reading {
        Reading {
            code: format!("reading:{}:{metric}", self.code),
            device: one_line(&self.name),
            firmware: self.firmware.as_deref().map(one_line),
            metric: metric.into(),
            label_key: label.into(),
            unit: unit.into(),
            source: source.into(),
            sensor_state: None,
            state: if value.is_some() {
                "ready"
            } else {
                "unavailable"
            },
            value,
            attribute: None,
            table: self.table,
            disk_index: self.index,
            queried_at: None,
        }
    }
}

fn value(v: Option<f32>) -> Option<String> {
    v.filter(|v| v.is_finite()).map(|v| v.to_string())
}

fn add_disk(disk: &DiskDetails, out: &mut Vec<Reading>) {
    let model = disk
        .drive_model()
        .or_else(|| disk.nvme_identity.as_ref()?.model.as_deref())
        .unwrap_or("Disk");
    let device = Device {
        code: format!(
            "disk:{}",
            model_code(model).unwrap_or_else(|| "unknown".into())
        ),
        name: model.into(),
        firmware: disk
            .drive_firmware()
            .or_else(|| disk.nvme_identity.as_ref()?.firmware_revision.as_deref())
            .map(one_line),
        table: None,
        index: Some(disk.index),
    };
    let (source, life, temp, read, written, hours) = if let Some(h) = &disk.nvme_health {
        (
            "nvme",
            Some(h.remaining_life_percent),
            h.temperature.celsius,
            h.host_read_bytes,
            h.host_written_bytes,
            Some(h.power_on_hours),
        )
    } else if let Some(h) = &disk.ata_health {
        (
            disk.smart_health
                .as_ref()
                .map_or("ata", |s| s.source.as_str()),
            h.remaining_life_percent,
            h.temperature_celsius,
            h.host_read_bytes,
            h.host_written_bytes,
            h.power_on_hours,
        )
    } else {
        return;
    };
    for (kind, metric, label, unit, val) in [
        (
            AtaMetric::RemainingLife,
            "life",
            "settings.hardwareSupport.life",
            "%",
            life.map(|v| v.to_string()),
        ),
        (
            AtaMetric::Temperature,
            "temperature",
            "performance.cpu.columnTemperature",
            "°C",
            value(temp),
        ),
        (
            AtaMetric::HostRead,
            "hostRead",
            "performance.disk.totalRead",
            "B",
            read.map(|v| v.0.to_string()),
        ),
        (
            AtaMetric::HostWritten,
            "hostWritten",
            "performance.disk.totalWritten",
            "B",
            written.map(|v| v.0.to_string()),
        ),
        (
            AtaMetric::PowerOnHours,
            "powerOnHours",
            "performance.disk.powerOnHours",
            "h",
            hours.map(|v| v.0.to_string()),
        ),
    ] {
        if matches!(kind, AtaMetric::RemainingLife)
            && disk.ata_health.as_ref().is_some_and(|h| h.rotational)
        {
            continue;
        }
        let mut item = device.reading(metric, label, unit, source, val);
        item.queried_at = Some(disk.queried_at).filter(|&v| v > 0);
        if item.value.is_none() && disk.omits_host_counter(kind) {
            item.state = "notProvided";
        }
        item.attribute = disk
            .ata_health
            .as_ref()
            .and_then(|h| h.attributes.iter().find(|a| a.metric == kind).map(|a| a.id));
        out.push(item);
    }
}

fn add_cpu(hardware: &Hardware, identity: &str, out: &mut Vec<Reading>) {
    let cpu = &hardware.cpu;
    if let Some(s) = &hardware.cpu_sensors {
        let dev = Device {
            code: format!("cpu:{identity}"),
            name: cpu.name.clone(),
            table: s.smu_table_version,
            firmware: None,
            index: None,
        };
        let mut add = |metric: &str, label: &str, unit: &str, source: &str, v| {
            let mut item = dev.reading(metric, label, unit, source, value(v));
            if source == "windows" {
                item.sensor_state = Some(s.state);
            } else if s.state != SensorState::Ready && item.value.is_none() {
                item.state = s.state.as_str();
            }
            out.push(item);
        };
        // ARM64 has no MSR package-energy reader. Its ACPI frames keep the
        // package source even when no temperature is available, so omit the
        // empty package-watt slot instead of labelling it as an MSR reading.
        if !(s.package_source == Some(CpuSensorSource::Acpi) && s.package_watts.is_none()) {
            add(
                "packageWatts",
                "performance.cpu.packagePower",
                "W",
                "msr",
                s.package_watts,
            );
        }
        let package_source = match s.package_source {
            Some(source) => source.as_str(),
            None if cpu.vendor == "AuthenticAMD" => "smn",
            None => "msr",
        };
        add(
            "packageCelsius",
            "performance.cpu.columnTemperature",
            "°C",
            package_source,
            s.package_celsius,
        );
        if s.control_celsius.is_some() {
            add(
                "controlCelsius",
                "performance.cpu.controlTemperature",
                "°C",
                "smn",
                s.control_celsius,
            );
        }
        for ccd in &s.ccd_temperatures {
            add(
                &format!("ccd{}.temperature", ccd.index),
                "performance.cpu.columnTemperature",
                "°C",
                "smn",
                Some(ccd.celsius),
            );
        }
        for (socket, &temp) in s.socket_celsius.iter().enumerate() {
            add(
                &format!("socket{socket}.temperature"),
                "performance.cpu.columnTemperature",
                "°C",
                "msr",
                temp,
            );
        }
        static UNITS: OnceLock<Value> = OnceLock::new();
        let units = UNITS.get_or_init(|| {
            serde_json::from_str(include_str!("../../../../resources/cpu-metrics.json"))
                .expect("metric units")
        });
        for m in &s.metrics {
            let key = m.kind.as_str();
            if let Some(unit) = units[key]["unit"].as_str() {
                add(
                    key,
                    &format!("performance.cpu.metrics.{key}"),
                    unit,
                    m.source.as_str(),
                    Some(m.value),
                );
            }
        }
        // A confirmed limit can be present even when its current value was
        // rejected. Offer the missing value without inventing a zero.
        for (limit, current) in [
            (Kind::PptLimitWatts, Kind::PptWatts),
            (Kind::TdcLimitAmps, Kind::TdcAmps),
            (Kind::EdcLimitAmps, Kind::EdcAmps),
        ] {
            if let Some(m) = s.metrics.iter().find(|m| m.kind == limit)
                && !s.metrics.iter().any(|m| m.kind == current)
                && let Some(unit) = units[current.as_str()]["unit"].as_str()
            {
                let key = current.as_str();
                add(
                    key,
                    &format!("performance.cpu.metrics.{key}"),
                    unit,
                    m.source.as_str(),
                    None,
                );
            }
        }
        for core in &s.cores {
            if let Some(temp) = core.celsius {
                add(
                    &format!("core{}.temperature", core.core),
                    "performance.cpu.columnTemperature",
                    "°C",
                    if cpu.vendor == "AuthenticAMD" {
                        "smu"
                    } else {
                        "msr"
                    },
                    Some(temp),
                );
            }
            if core.watts.is_some() {
                add(
                    &format!("core{}.power", core.core),
                    "performance.cpu.columnPower",
                    "W",
                    "msr",
                    core.watts,
                );
            }
            if core.clock_mhz.is_some() {
                add(
                    &format!("core{}.clock", core.core),
                    "performance.cpu.columnClock",
                    "MHz",
                    if core.clock_from_windows {
                        "windows"
                    } else if core.multiplier.is_some() {
                        "msr"
                    } else {
                        "coreTelemetry"
                    },
                    core.clock_mhz,
                );
            }
        }
        add_board(s, out);
    }
}

fn add_board(s: &argus_core::hardware::CpuSensors, out: &mut Vec<Reading>) {
    if let Some(name) = &s.board_sensor {
        let board = Device {
            code: format!(
                "board:{}",
                model_code(name).unwrap_or_else(|| "sensor".into())
            ),
            name: name.clone(),
            firmware: None,
            table: None,
            index: None,
        };
        for fan in &s.board_fans {
            let mut reading = board.reading(
                &format!("fan{}", u16::from(fan.channel) + 1),
                "performance.cpu.boardSensor",
                "RPM",
                "superio",
                value(Some(fan.rpm)),
            );
            if let Some(header) = fan.header_name() {
                reading.device.push_str(" · ");
                reading.device.push_str(header);
            }
            out.push(reading);
        }
        for m in s.board_readings() {
            let key = m.kind.as_str();
            out.push(board.reading(
                key,
                &format!("performance.cpu.boardMetrics.{key}"),
                if key.ends_with("Volts") { "V" } else { "°C" },
                "superio",
                value(Some(m.value)),
            ));
        }
    }
}

fn add_memory(hardware: &Hardware, identity: &str, out: &mut Vec<Reading>) {
    if let Some(m) = hardware.memory_sensors.as_deref() {
        let device = Device {
            code: format!("memory:{identity}"),
            name: hardware.memory.kind.clone().unwrap_or_else(|| "RAM".into()),
            firmware: None,
            table: None,
            index: None,
        };
        for t in &m.timings {
            for (name, v) in t.entries(hardware.memory.kind.as_deref()) {
                let mut r = device.reading(
                    &format!("MC{}.CH{}.{name}", t.controller, t.channel),
                    "performance.memory.timings",
                    "tCK",
                    "memoryController",
                    Some(v.to_string()),
                );
                r.state = m.timing_state.as_str();
                out.push(r);
            }
        }
        for sensor in &m.temperatures {
            let mut reading = device.reading(
                &format!("temperature.0x{:02X}", sensor.address),
                "performance.memory.temperatures",
                "°C",
                if sensor.address >= 0x50 {
                    "SPD5118"
                } else {
                    "TSOD"
                },
                value(Some(sensor.celsius)),
            );
            reading.state = m.temperature_state.as_str();
            out.push(reading);
        }
    }
}

/// Only use readings and disk details already held by the UI.
pub fn choices(hardware: &Hardware, disks: &[&DiskDetails]) -> Vec<Reading> {
    let mut out = Vec::new();
    let identity = format!("{:02X}-{:02X}", hardware.cpu.family, hardware.cpu.model);
    add_cpu(hardware, &identity, &mut out);
    add_memory(hardware, &identity, &mut out);
    for disk in disks {
        add_disk(disk, &mut out);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use argus_core::hardware::{BoardMetric, BoardMetricKind as Board, CpuFanReading, CpuSensors};

    #[test]
    fn arm64_acpi_temperature_reports_its_source_and_keeps_missing_core_temperature() {
        use argus_core::hardware::{CpuCoreSensors, CpuMetric, CpuSensorSource};
        use std::sync::Arc;
        let mut hardware = Hardware::default();
        let cpu = Arc::make_mut(&mut hardware.cpu);
        cpu.vendor = "Qualcomm Technologies Inc".into();
        cpu.name = "Contoso ARM CPU".into();
        hardware.cpu_sensors = Some(CpuSensors {
            state: SensorState::Ready,
            package_celsius: Some(55.5),
            package_source: Some(CpuSensorSource::Acpi),
            metrics: vec![
                CpuMetric {
                    kind: Kind::SocCelsius,
                    value: 55.5,
                    source: CpuSensorSource::Acpi,
                },
                CpuMetric {
                    kind: Kind::CriticalTripCelsius,
                    value: 115.0,
                    source: CpuSensorSource::Acpi,
                },
            ],
            cores: vec![CpuCoreSensors {
                core: 0,
                clock_mhz: Some(2400.0),
                clock_from_windows: true,
                ..Default::default()
            }],
            ..Default::default()
        });
        let readings = super::choices(&hardware, &[]);
        let pick = |key: &str| readings.iter().find(|r| r.metric == key).unwrap();
        assert_eq!(pick("packageCelsius").value.as_deref(), Some("55.5"));
        assert_eq!(pick("packageCelsius").source, "acpi");
        assert_eq!(pick("socCelsius").source, "acpi");
        assert_eq!(pick("criticalTripCelsius").source, "acpi");
        assert_eq!(pick("criticalTripCelsius").value.as_deref(), Some("115"));
        assert!(readings.iter().all(|r| r.metric != "thermalLimitCelsius"));
        assert!(readings.iter().all(|r| r.metric != "packageWatts"));
        assert_eq!(pick("core0.clock").source, "windows");
        assert!(readings.iter().all(|r| r.metric != "core0.temperature"));

        // An unavailable ARM64 frame still carries the ACPI backend marker,
        // so the picker neither invents an MSR package-watt reading nor labels
        // the missing package temperature as MSR.
        for state in [
            SensorState::Pending,
            SensorState::ServiceUnavailable,
            SensorState::DriverUnavailable,
            SensorState::ModuleRejected,
            SensorState::Unsupported,
            SensorState::NoData,
        ] {
            hardware.cpu_sensors = Some(CpuSensors {
                package_source: Some(CpuSensorSource::Acpi),
                ..CpuSensors::unavailable(state)
            });
            let readings = super::choices(&hardware, &[]);
            let pick = |key: &str| readings.iter().find(|r| r.metric == key).unwrap();
            assert_eq!(pick("packageCelsius").source, "acpi", "{state:?}");
            assert_eq!(pick("packageCelsius").value, None, "{state:?}");
            assert_eq!(pick("packageCelsius").state, state.as_str(), "{state:?}");
            assert!(
                readings.iter().all(|r| r.metric != "packageWatts"),
                "{state:?}"
            );
            assert!(readings.iter().all(|r| r.source != "msr"), "{state:?}");
        }
    }

    #[test]
    fn package_temperature_source_prefers_explicit_source_and_keeps_legacy_fallback() {
        use argus_core::hardware::CpuSensorSource;
        use std::sync::Arc;
        let mut hardware = Hardware::default();
        let cpu = Arc::make_mut(&mut hardware.cpu);
        cpu.vendor = "AuthenticAMD".into();
        cpu.name = "Contoso AMD CPU".into();
        let package = |source: Option<CpuSensorSource>| CpuSensors {
            state: SensorState::Ready,
            package_celsius: Some(61.0),
            package_source: source,
            ..Default::default()
        };
        hardware.cpu_sensors = Some(package(Some(CpuSensorSource::Smn)));
        let readings = super::choices(&hardware, &[]);
        let reading = readings
            .iter()
            .find(|r| r.metric == "packageCelsius")
            .unwrap();
        assert_eq!(reading.source, "smn");
        hardware.cpu_sensors = Some(package(Some(CpuSensorSource::Msr)));
        let readings = super::choices(&hardware, &[]);
        let reading = readings
            .iter()
            .find(|r| r.metric == "packageCelsius")
            .unwrap();
        assert_eq!(reading.source, "msr");
        // Older services leave the source unset; keep the vendor fallback.
        hardware.cpu_sensors = Some(package(None));
        let readings = super::choices(&hardware, &[]);
        let reading = readings
            .iter()
            .find(|r| r.metric == "packageCelsius")
            .unwrap();
        assert_eq!(reading.source, "smn");
    }

    #[test]
    fn board_input_choices_keep_their_units_channel_keys_and_distinct_labels() {
        let mut sensors = CpuSensors {
            board_sensor: Some("NCT6796DS + NCT6686D".into()),
            board_fans: vec![CpuFanReading {
                channel: 19,
                header: Some("MOS_FAN1".into()),
                rpm: 2160.,
            }],
            ..Default::default()
        };
        for (kind, value) in [
            (Board::MotherboardCelsius, 40.),
            (Board::Probe1Celsius, 29.5),
            (Board::Probe2Celsius, 37.),
            (Board::VcoreVolts, 1.104),
            (Board::Unknown, 2.),
        ] {
            sensors.add_board_reading(BoardMetric { kind, value });
        }
        let mut items = Vec::new();
        add_board(&sensors, &mut items);
        assert_eq!(items.len(), 5);
        assert!(items[0].code.ends_with(":fan20"));
        assert!(items[0].device.contains("MOS_FAN1"));
        assert_eq!(items[1].unit, "V");
        assert_eq!(items[4].unit, "°C");
        assert_ne!(items[3].label_key, items[4].label_key);
        assert_ne!(items[3].code, items[4].code);
    }
}
