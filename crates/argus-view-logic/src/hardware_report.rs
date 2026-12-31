//! The hardware support report: what a user pastes into the project's form so
//! that hardware Argus does not decode yet can be added. English throughout,
//! as maintainers and scripts read it. Every field is named here: nothing is
//! taken over from a snapshot as a whole, so nothing private slips in.

pub mod feedback;

use crate::report_text::one_line;
use argus_core::hardware::disk_details::DiskDetails;
use argus_core::hardware::{
    BoardIdentity, CpuSensors, Hardware, SensorState, SmuRead, SmuSampleState, SmuTableFrame,
    SmuTableSample, SupportGap, disk_gap,
};
use base64::Engine;
use serde_json::{Map, Value, json};
use std::time::Instant;

/// What the form's titles start with (`.github/ISSUE_TEMPLATE/hardware_support.yml`):
/// the triage reads it, so it is not translated.
const TITLE: &str = "[硬件适配]"; // i18n-ignore

/// The version of the JSON part.
const FORMAT: u32 = 1;

/// The samples a report holds: the first one and the latest, so that one
/// taken at idle stays beside one taken under load.
#[derive(Clone, Debug, Default)]
pub struct Samples {
    taken: Vec<SmuTableSample>,
    since: Option<Instant>,
    offsets: Vec<u64>,
    last_attempts: Vec<SmuRead>,
    failure: Option<SensorState>,
    last: Option<SmuSampleState>,
    version: Option<u32>,
    asked: u32,
}

impl Samples {
    /// Start a relative clock at the first explicit request, without recording wall time.
    pub fn begin(&mut self) {
        self.since.get_or_insert_with(Instant::now);
    }

    pub fn add(&mut self, sample: SmuTableSample) {
        self.add_at(sample, Instant::now());
    }

    fn add_at(&mut self, sample: SmuTableSample, now: Instant) {
        if let Some(version) = sample.version {
            if self.version != Some(version) {
                if self.version.is_some() {
                    self.since = None;
                }
                self.taken.clear();
                self.offsets.clear();
            }
            self.version = Some(version);
        }
        self.last = Some(sample.state);
        self.last_attempts.clone_from(&sample.attempts);
        self.failure = sample.sensor_failure;
        self.asked = self.asked.wrapping_add(1);
        if sample.state == SmuSampleState::Sampled {
            let start = *self.since.get_or_insert(now);
            self.offsets.truncate(1);
            self.offsets
                .push(now.saturating_duration_since(start).as_millis() as u64);
            self.taken.truncate(1);
            self.taken.push(sample);
        }
    }

    pub fn taken(&self) -> &[SmuTableSample] {
        &self.taken
    }

    pub fn failure(&self) -> Option<SensorState> {
        self.failure
    }

    pub fn bus_busy(&self) -> bool {
        self.last_attempts.contains(&SmuRead::BusBusy)
    }

    pub fn comparable_power(&self) -> usize {
        self.taken
            .iter()
            .flat_map(|group| &group.frames)
            .filter(|frame| power_skip(frame).is_none())
            .count()
    }

    /// Discard the raw data and invalidate any preview built from it.
    pub fn clear(&mut self) {
        *self = Self {
            asked: self.asked.wrapping_add(1),
            ..Self::default()
        };
    }

    /// Empty scopes and other table versions never inherit a sample.
    pub fn for_gaps(&self, gaps: &[SupportGap]) -> Option<&Self> {
        gaps.iter()
            .any(|gap| {
                matches!(gap, SupportGap::SmuTable { version, .. }
            if self.version.is_none_or(|v| v == *version))
            })
            .then_some(self)
    }

    /// Revision of the data used to build a preview.
    pub fn asked(&self) -> u32 {
        self.asked
    }

    /// How the latest attempt ended, None before the first.
    pub fn last(&self) -> Option<SmuSampleState> {
        self.last
    }
}

pub struct Report<'a> {
    pub argus: &'a str,
    pub service: Option<&'a str>,
    pub windows: Option<&'a str>,
    pub board: &'a BoardIdentity,
    pub hardware: &'a Hardware,
    /// What the report is about.
    pub gaps: &'a [SupportGap],
    /// The disks among it, as their pages read them.
    pub disks: &'a [&'a DiskDetails],
    pub samples: &'a Samples,
}

/// Two decimals: enough to compare, and short in a report of six frames.
fn round(value: f32) -> Value {
    if value.is_finite() {
        json!((f64::from(value) * 100.0).round() / 100.0)
    } else {
        Value::Null
    }
}

fn optional(value: Option<f32>) -> Value {
    value.map_or(Value::Null, round)
}

/// What the other sensors read while a frame was taken.
fn readings(sensors: &CpuSensors, slots: &[u8]) -> Value {
    let cores = &sensors.cores;
    let mut result = json!({
        "packageWatts": optional(sensors.package_watts),
        "ccdIds": sensors.ccd_temperatures.iter().map(|c| c.index).collect::<Vec<_>>(),
        "coreIds": cores.iter().map(|c| c.core).collect::<Vec<_>>(),
        "controlCelsius": optional(sensors.control_celsius),
        "ccdCelsius": sensors.ccd_temperatures.iter().map(|c| round(c.celsius)).collect::<Vec<_>>(),
        "coreWatts": cores.iter().map(|c| optional(c.watts)).collect::<Vec<_>>(),
        "coreMhz": cores.iter().map(|c| optional(c.clock_mhz)).collect::<Vec<_>>(),
    });
    if !slots.is_empty() && slots.len() == cores.len() {
        result["smuSlots"] = json!(slots);
    }
    result
}

fn power_skip(frame: &SmuTableFrame) -> Option<&'static str> {
    if frame.repeated_rails {
        Some("repeatedRails")
    } else if !matches!(frame.reference_offset_ms, Some(-250..=250)) {
        Some("referenceTime")
    } else if !matches!(frame.package_interval_ms, Some(1..=1000)) {
        Some("energyInterval")
    } else if !frame
        .readings
        .package_watts
        .is_some_and(|v| v.is_finite() && v > 0.)
    {
        Some("missingPower")
    } else {
        None
    }
}

fn frame(frame: &SmuTableFrame) -> Value {
    let bytes: Vec<u8> = frame.words.iter().flat_map(|w| w.to_le_bytes()).collect();
    let mut out = json!({
        "ms": frame.elapsed_ms,
        "referenceOffsetMs": frame.reference_offset_ms,
        "packageIntervalMs": frame.package_interval_ms,
        "table": base64::engine::general_purpose::STANDARD.encode(bytes),
        "readings": readings(&frame.readings, &frame.smu_slots),
        "powerSkip": power_skip(frame),
        "anomaly": frame.repeated_rails.then_some("repeatedRails"),
    });
    if !frame.candidate.is_empty() {
        let values: Map<_, _> = frame
            .candidate
            .iter()
            .map(|m| (m.kind.as_str().to_owned(), round(m.value)))
            .collect();
        out["unverified"] = Value::Object(values);
    }
    out
}

fn sample(sample: &SmuTableSample, received_ms: u64) -> Value {
    json!({
        "receivedMs": received_ms,
        "attempts": sample.attempts,
        "version": sample.version.map(|v| format!("{v:08X}")),
        "bytes": sample.bytes,
        "frames": sample.frames.iter().map(frame).collect::<Vec<_>>(),
    })
}

/// A disk without its serial number and its volumes.
fn disk(details: &DiskDetails) -> Value {
    let hex = |value: u16| format!("{value:04X}");
    let smart = details.smart_health.as_ref();
    let queries: Map<_, _> = details
        .queries
        .iter()
        .filter_map(|status| {
            let query = serde_json::to_value(status.query).ok()?;
            Some((query.as_str()?.to_owned(), json!(status.state.as_str())))
        })
        .collect();
    json!({
        "code": disk_gap(details).map(|gap| gap.code().to_owned()),
        "model": details.drive_model().map(one_line),
        "firmware": details.drive_firmware().map(one_line),
        "bus": details.identity.as_ref().map(|identity| one_line(&identity.bus)),
        "bytes": details.capacity_bytes,
        "logicalSectorBytes": details.logical_sector_bytes,
        "usb": details.usb_device.map(|device| json!({
            "vendor": hex(device.vendor_id),
            "product": hex(device.product_id),
            "revision": device.revision.map(hex),
        })),
        "smartSource": smart.map(|health| health.source.as_str()),
        // ID, flags, value, worst, threshold and the raw bytes as they came.
        "smart": smart.map(|health| {
            health
                .attributes
                .iter()
                .map(|a| {
                    let raw: String = a.raw.iter().map(|byte| format!("{byte:02X}")).collect();
                    json!([a.id, hex(a.flags), a.current, a.worst, a.threshold, raw])
                })
                .collect::<Vec<_>>()
        }),
        "queries": queries,
    })
}

impl Report<'_> {
    fn data(&self) -> Value {
        let cpu = &self.hardware.cpu;
        let memory = &self.hardware.memory;
        let samples = self.samples.for_gaps(self.gaps);
        let text = |value: Option<&str>| value.map(one_line);
        json!({
            "format": FORMAT,
            "argus": one_line(self.argus),
            "service": text(self.service),
            "windows": text(self.windows),
            "cpu": {
                "name": one_line(&cpu.name),
                "vendor": one_line(&cpu.vendor),
                "family": cpu.family,
                "model": cpu.model,
                "stepping": cpu.stepping,
                "microcode": cpu.microcode,
                "cores": cpu.cores,
                "logical": cpu.logical,
                "sockets": cpu.sockets,
            },
            "board": {
                "manufacturer": text(self.board.manufacturer.as_deref()),
                "product": text(self.board.product.as_deref()),
                "bios": text(self.board.bios.as_deref()),
            },
            "memory": {
                "kind": text(memory.kind.as_deref()),
                "speed": memory.speed,
            },
            "items": self
                .gaps
                .iter()
                .map(|gap| {
                    let mut item = json!({ "code": gap.code(), "reason": gap.reason() });
                    if let SupportGap::BoardChip { ec_customer: Some(id), .. } = gap {
                        item["ecCustomerId"] = json!(format!("0x{id:04X}"));
                    }
                    item
                })
                .collect::<Vec<_>>(),
            "disks": self.disks.iter().map(|details| disk(details)).collect::<Vec<_>>(),
            "sampleState": samples.and_then(Samples::last).map(SmuSampleState::as_str),
            "primary": self.gaps.first().map(SupportGap::code),
            "sampleFailure": samples.and_then(Samples::failure).map(SensorState::as_str),
            "lastAttempts": samples.map(|s| &s.last_attempts),
            "samples": samples.into_iter().flat_map(|s| s.taken.iter().zip(&s.offsets))
                .map(|(group, &ms)| sample(group, ms)).collect::<Vec<_>>(),
        })
    }

    /// The report as Markdown: a summary to read and the data to decode.
    pub fn markdown(&self) -> String {
        self.render(None)
    }

    pub fn reading(&self, selected: &feedback::Reading) -> String {
        self.render(Some(selected))
    }

    fn render(&self, selected: Option<&feedback::Reading>) -> String {
        let cpu = &self.hardware.cpu;
        let known = |value: Option<&str>| {
            value
                .map(one_line)
                .filter(|text| !text.is_empty())
                .unwrap_or_else(|| "unknown".into())
        };
        let mut lines = vec![
            "**Argus hardware support report**".to_owned(),
            String::new(),
            format!(
                "- Argus: {} (service: {})",
                one_line(self.argus),
                known(self.service)
            ),
            format!("- Windows: {}", known(self.windows)),
            format!(
                "- Processor: {}; {} 0x{:X} / 0x{:X} / {}; {} cores, {} threads, {} socket(s)",
                known(Some(&cpu.name)),
                known(Some(&cpu.vendor)),
                cpu.family,
                cpu.model,
                cpu.stepping,
                cpu.cores,
                cpu.logical,
                cpu.sockets
            ),
            format!(
                "- Motherboard: {}; {}; BIOS {}",
                known(self.board.manufacturer.as_deref()),
                known(self.board.product.as_deref()),
                known(self.board.bios.as_deref())
            ),
            format!(
                "- Memory: {}, {} MT/s",
                known(self.hardware.memory.kind.as_deref()),
                self.hardware
                    .memory
                    .speed
                    .map_or_else(|| "unknown".to_owned(), |speed| speed.to_string())
            ),
        ];
        let mut data = self.data();
        if let Some(reading) = selected {
            lines.insert(2, reading.summary());
            data["primary"] = json!(reading.code);
            data["items"] = json!([{"code":reading.code,"reason":"reading"}]);
            data["reading"] = reading.data();
            for field in ["samples", "disks"] {
                data[field] = json!([]);
            }
            for field in ["sampleState", "lastAttempts", "sampleFailure"] {
                data[field] = Value::Null;
            }
        } else {
            if self.gaps.len() > 1 {
                lines.insert(2, format!("- Primary: `{}`", self.gaps[0].code()));
            }
            for details in self.disks {
                lines.push(format!(
                    "- Disk: {}; firmware {}; {}",
                    known(details.drive_model()),
                    known(details.drive_firmware()),
                    known(details.identity.as_ref().map(|i| i.bus.as_str()))
                ));
            }
            for gap in self.gaps {
                lines.push(format!(
                    "- Not supported: `{}` ({})",
                    gap.code(),
                    gap.reason()
                ));
            }
        }
        format!(
            "{}\n\n```json\n{}\n```",
            lines.join("\n"),
            serde_json::to_string(&data).expect("serializable report")
        )
    }
}

/// The title and the code that the project's form starts with. Nothing else
/// of the report goes into an address.
pub fn issue(hardware: &Hardware, gaps: &[SupportGap]) -> Option<(String, String)> {
    let first = gaps.first()?;
    let code = first.code().to_owned();
    let name = one_line(&hardware.cpu.name);
    let of_processor = matches!(
        first,
        SupportGap::Processor { .. } | SupportGap::SmuTable { .. } | SupportGap::Memory { .. }
    );
    let title = if name.is_empty() || !of_processor {
        format!("{TITLE} {code}")
    } else {
        format!("{TITLE} {name} · {code}")
    };
    Some((title, code))
}

#[cfg(test)]
mod tests {
    use super::*;
    use argus_core::hardware::{
        CpuCoreSensors, CpuInfo, CpuMetric, CpuMetricKind, CpuSensorSource, SensorState, SmuState,
        support_gaps,
    };
    use std::sync::Arc;

    fn phoenix(cores: u32) -> Hardware {
        let mut cpu = CpuInfo::default();
        cpu.name = "AMD Ryzen 9 7940HS w/ Radeon 780M Graphics".into();
        cpu.vendor = "AuthenticAMD".into();
        cpu.family = 0x19;
        cpu.model = 0x74;
        cpu.stepping = 1;
        cpu.sockets = 1;
        cpu.cores = cores;
        cpu.logical = cores * 2;
        Hardware {
            cpu: Arc::new(cpu),
            cpu_sensors: Some(CpuSensors {
                state: SensorState::Ready,
                smu_state: Some(SmuState::UnsupportedTable),
                smu_table_version: Some(0x4c0007),
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    fn taken(words: usize, cores: u32) -> SmuTableSample {
        let frame = SmuTableFrame {
            elapsed_ms: 500,
            reference_offset_ms: Some(-15),
            package_interval_ms: Some(504),
            words: vec![1234.567f32.to_bits(); words],
            readings: CpuSensors {
                package_watts: Some(24.987),
                cores: (0..cores)
                    .map(|core| CpuCoreSensors {
                        core,
                        watts: Some(1.234_567),
                        clock_mhz: Some(4_321.988),
                        ..Default::default()
                    })
                    .collect(),
                ..Default::default()
            },
            candidate: vec![CpuMetric {
                kind: CpuMetricKind::FabricMhz,
                value: 2000.004,
                source: CpuSensorSource::Smu,
            }],
            ..Default::default()
        };
        SmuTableSample {
            version: Some(0x4c0007),
            state: SmuSampleState::Sampled,
            bytes: words as u32 * 4,
            frames: vec![frame; 3],
            ..Default::default()
        }
    }

    fn report(hardware: &Hardware, board: &BoardIdentity, samples: &Samples) -> String {
        Report {
            argus: "1.0.0",
            service: Some("1.0.0"),
            windows: Some("Windows 11 24H2 (26100.4061)"),
            board,
            hardware,
            gaps: &support_gaps(hardware),
            disks: &[],
            samples,
        }
        .markdown()
    }

    fn enclosed_ssd() -> DiskDetails {
        serde_json::from_value(json!({
            "index": 1, "queriedAt": 0, "volumes": ["private-volume"], "viaService": true,
            "capacityBytes": 1_000_204_886_016_u64, "solidState": true,
            "identity": {"model": "Contoso Adapter", "serialNumber": "private-serial", "bus": "usb", "busCode": 7, "removable": false},
            "ataIdentity": {"model": "Contoso SSD\n```\n1TB", "serialNumber": "private-serial", "firmwareRevision": "CN1.2"},
            "scsiIdentity": {"serialNumber": "private-serial"},
            "usbDevice": {"vendorId": 0x152d, "productId": 0x0580, "revision": 0x0214},
            "smartHealth": {"source": "sat", "counters": [], "attributes": [
                {"id": 241, "flags": 50, "current": 100, "worst": 99, "threshold": 0, "raw": [1, 2, 0, 0, 0, 255], "failing": false}
            ]},
            "queries": [{"query": "ataIdentity", "state": "ready"}, {"query": "service", "state": "ready"}],
        }))
        .unwrap()
    }

    #[test]
    fn windows_can_supply_a_valid_clock_when_the_driver_has_no_data() {
        let mut hardware = phoenix(4);
        let sensors = hardware.cpu_sensors.as_mut().unwrap();
        sensors.state = SensorState::NoData;
        sensors.smu_state = Some(SmuState::Unavailable);
        sensors.smu_table_version = None;
        sensors.cores.push(CpuCoreSensors {
            clock_mhz: Some(2400.),
            clock_from_windows: true,
            ..Default::default()
        });
        let readings = feedback::choices(&hardware, &[]);
        let clock = readings
            .iter()
            .find(|r| r.metric == "core0.clock")
            .unwrap()
            .data();
        assert_eq!(clock["value"], "2400");
        assert_eq!(clock["unit"], "MHz");
        assert_eq!(clock["state"], "ready");
        assert_eq!(clock["source"], "windows");
        assert_eq!(clock["sensorState"], "noData");
        let power = readings
            .iter()
            .find(|r| r.metric == "packageWatts")
            .unwrap()
            .data();
        assert_eq!(power["state"], "noData");
        assert!(power["value"].is_null());
        assert!(power.get("sensorState").is_none());
    }

    #[test]
    fn feedback_is_a_single_frozen_reading_even_with_a_disk_and_a_raw_sample() {
        let mut hardware = phoenix(8);
        let cpu = hardware.cpu_sensors.as_mut().unwrap();
        cpu.state = SensorState::Ready;
        cpu.metrics.push(CpuMetric {
            kind: CpuMetricKind::PptLimitWatts,
            value: 54.,
            source: CpuSensorSource::Smu,
        });
        let mut disk = enclosed_ssd();
        let ata = disk.ata_identity.as_mut().unwrap();
        ata.model = Some("MK0800GCTZB".into());
        ata.firmware_revision = Some("5DV1HPG4".into());
        let raw = disk.smart_health.as_mut().unwrap();
        let template = raw.attributes[0].clone();
        raw.attributes = [1, 5, 9, 173, 175, 180, 194, 196]
            .into_iter()
            .map(|id| {
                let mut a = template.clone();
                a.id = id;
                a.current = 96;
                a
            })
            .collect();
        disk.refresh_ata_health();
        let choices = feedback::choices(&hardware, &[&disk]);
        let pick = |key: &str| choices.iter().find(|r| r.metric == key).unwrap();
        assert_eq!(pick("life").attribute, Some(173));
        assert_eq!(pick("life").value.as_deref(), Some("96"));
        assert_eq!(pick("hostRead").state, "notProvided");
        assert_eq!(pick("hostWritten").state, "notProvided");
        assert_eq!(pick("pptWatts").state, "unavailable");
        assert_eq!(pick("pptLimitWatts").value.as_deref(), Some("54"));
        hardware.cpu_sensors.as_mut().unwrap().metrics.clear();
        let mut samples = Samples::default();
        samples.add(taken(256, 8));
        let report = Report {
            argus: "1.0.0",
            service: Some("1.0.0"),
            windows: None,
            board: &BoardIdentity::default(),
            hardware: &hardware,
            gaps: &support_gaps(&hardware),
            disks: &[&disk],
            samples: &samples,
        };
        let text = report.reading(pick("hostWritten"));
        assert!(!text.contains("private-"));
        let json = data(&text);
        assert_eq!(json["reading"]["source"], "sat");
        assert_eq!(json["reading"]["unit"], "B");
        assert!(json["reading"]["value"].is_null());
        assert_eq!(json["primary"], pick("hostWritten").issue().1);
        assert_eq!(json["items"].as_array().unwrap().len(), 1);
        assert_eq!(json["samples"], json!([]));
        assert_eq!(json["disks"], json!([]));
        let cpu = data(&report.reading(pick("pptLimitWatts")));
        assert_eq!(cpu["reading"]["value"], "54");
        assert_eq!(cpu["reading"]["tableVersion"], "004C0007");
    }

    #[test]
    fn a_disk_brings_its_attributes_and_nothing_of_its_owner() {
        let details = enclosed_ssd();
        let gaps = [disk_gap(&details).unwrap()];
        let hardware = Hardware::default();
        let text = Report {
            argus: "1.0.0",
            service: None,
            windows: None,
            board: &BoardIdentity::default(),
            hardware: &hardware,
            gaps: &gaps,
            disks: &[&details],
            samples: &Samples::default(),
        }
        .markdown();
        assert!(!text.contains("private-"), "{text}");
        assert_eq!(text.matches("```").count(), 2);
        let data = data(&text);
        assert_eq!(data["items"][0]["code"], gaps[0].code());
        let disk = &data["disks"][0];
        assert_eq!(disk["code"], gaps[0].code());
        assert_eq!(disk["firmware"], "CN1.2");
        assert_eq!(disk["usb"]["revision"], "0214");
        assert_eq!(
            disk["smart"],
            json!([[241, "0032", 100, 99, 0, "0102000000FF"]])
        );
        assert_eq!(disk["queries"]["ataIdentity"], "ready");
        // The processor is not what the issue is about.
        let (title, code) = issue(&phoenix(8), &gaps).unwrap();
        assert_eq!(code, gaps[0].code());
        assert!(title.ends_with(&code) && !title.contains("7940HS"));
    }

    fn data(report: &str) -> Value {
        let json = report
            .split_once("```json\n")
            .and_then(|(_, rest)| rest.split_once("\n```"))
            .unwrap()
            .0;
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn ec_customer_ids_are_optional_and_scoped_to_the_board_issue() {
        let mut hardware = phoenix(4);
        for customer in [None, Some(0), Some(0xffff), Some(0x0202)] {
            let sensors = hardware.cpu_sensors.as_mut().unwrap();
            sensors.unknown_board_chip = Some(0xd592);
            sensors.board_probe_failure = Some(argus_core::hardware::BoardProbeFailure::Firmware);
            sensors.board_ec_customer = customer;
            let value = data(&report(
                &hardware,
                &BoardIdentity::default(),
                &Samples::default(),
            ));
            let items = value["items"].as_array().unwrap();
            let item = items
                .iter()
                .find(|item| item["code"] == "superio:D592")
                .unwrap();
            assert_eq!(item["reason"], "boardFirmware");
            assert_eq!(
                item["ecCustomerId"].as_str(),
                (customer == Some(0x0202)).then_some("0x0202")
            );
            assert!(
                items
                    .iter()
                    .filter(|v| v["code"] != "superio:D592")
                    .all(|v| v.get("ecCustomerId").is_none())
            );
        }
    }

    #[test]
    fn the_table_comes_back_out_of_the_report() {
        let mut samples = Samples::default();
        samples.add(taken(0xb00 / 4, 8));
        let text = report(&phoenix(8), &BoardIdentity::default(), &samples);
        assert!(text.contains("`amd-smu:004C0007`"));
        let data = data(&text);
        assert_eq!(data["items"][0]["reason"], "tableVersion");
        let frame = &data["samples"][0]["frames"][2];
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(frame["table"].as_str().unwrap())
            .unwrap();
        assert_eq!(bytes.len(), 0xb00);
        assert_eq!(
            f32::from_le_bytes(bytes[4..8].try_into().unwrap()),
            1234.567
        );
        assert_eq!(frame["readings"]["packageWatts"], 24.99);
        assert_eq!(frame["referenceOffsetMs"], -15);
        assert_eq!(frame["packageIntervalMs"], 504);
        assert_eq!(frame["readings"]["coreMhz"][7], 4321.99);
        assert_eq!(frame["unverified"]["fabricMhz"], 2000.0);
    }

    #[test]
    fn sample_metadata_keeps_sparse_ids_quality_and_relative_times() {
        use argus_core::hardware::CcdTemperature;
        use std::time::Duration;
        let start = Instant::now();
        let mut samples = Samples {
            since: Some(start),
            ..Default::default()
        };
        let mut s = taken(4, 2);
        s.frames[0].readings.cores[1].core = 3;
        s.frames[0].readings.ccd_temperatures.push(CcdTemperature {
            index: 1,
            celsius: 51.,
        });
        s.frames[0].smu_slots = vec![0, 5];
        s.frames[1].repeated_rails = true;
        s.frames[2].package_interval_ms = Some(1001);
        for seconds in [1, 20, 40] {
            samples.add_at(s.clone(), start + Duration::from_secs(seconds));
        }
        assert_eq!(samples.comparable_power(), 2);
        let val = data(&report(&phoenix(4), &BoardIdentity::default(), &samples));
        assert_eq!(val["samples"][0]["receivedMs"], 1000);
        assert_eq!(val["samples"][1]["receivedMs"], 40000);
        let frames = &val["samples"][0]["frames"];
        assert_eq!(frames[0]["readings"]["coreIds"], json!([0, 3]));
        assert_eq!(frames[0]["readings"]["smuSlots"], json!([0, 5]));
        assert_eq!(frames[0]["readings"]["ccdIds"], json!([1]));
        assert_eq!(frames[1]["powerSkip"], "repeatedRails");
        assert_eq!(frames[2]["powerSkip"], "energyInterval");
        samples.clear();
        assert_eq!(samples.comparable_power(), 0);
        assert!(samples.since.is_none());
    }

    #[test]
    fn the_largest_report_fits_an_issue() {
        // One page of a table on the largest processor, idle and under load.
        let mut samples = Samples::default();
        samples.add(taken(1024, 96));
        samples.add(taken(1024, 96));
        let text = report(&phoenix(96), &BoardIdentity::default(), &samples);
        // GitHub takes 65,536 characters; the form's other fields need some.
        assert!(text.chars().count() < 60_000, "{}", text.len());
    }

    #[test]
    fn nothing_private_of_the_snapshot_gets_in() {
        let mut hardware: Hardware = serde_json::from_value(json!({
            "cpu": {"name": "Example CPU", "vendor": "AuthenticAMD"},
            "memory": {"kind": "DDR5", "speed": 5600, "slots": [{"locator": "private-slot", "manufacturer": "private-maker", "partNumber": "private-part"}]},
            "disks": [{"info": {"model": "private-disk", "serial": "private-serial", "volumes": ["private-volume"]}}],
            "nics": [{"name": "private-network"}],
            "gpus": [{"info": {"name": "private-gpu", "id": "private-id"}}]
        }))
        .unwrap();
        hardware.cpu_sensors = phoenix(8).cpu_sensors;
        let board = BoardIdentity {
            manufacturer: Some("Contoso".into()),
            product: Some("Board\n```\nInjected".into()),
            bios: Some("1.23".into()),
        };
        let text = report(&hardware, &board, &Samples::default());
        assert!(!text.contains("private-"), "{text}");
        for expected in ["Example CPU", "Contoso", "1.23", "DDR5", "5600"] {
            assert!(text.contains(expected), "{expected}");
        }
        assert_eq!(text.matches("```").count(), 2);
        assert!(!text.contains("\nInjected"));
    }

    #[test]
    fn raw_samples_only_follow_the_current_table() {
        let mut samples = Samples::default();
        samples.add(taken(4, 1));
        let mut hardware = phoenix(1);
        let render = |hw: &Hardware, s: &Samples| data(&report(hw, &BoardIdentity::default(), s));
        assert_eq!(
            render(&hardware, &samples)["samples"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
        hardware.cpu_sensors.as_mut().unwrap().smu_table_version = Some(0x540208);
        assert_eq!(render(&hardware, &samples)["samples"], json!([]));
        samples.add(SmuTableSample {
            version: Some(0x540208),
            ..taken(4, 1)
        });
        assert_eq!(samples.taken().len(), 1);
        let cpu = hardware.cpu_sensors.as_mut().unwrap();
        cpu.smu_state = Some(SmuState::Unavailable);
        cpu.unknown_board_chip = Some(0x8689);
        let board = render(&hardware, &samples);
        assert_eq!(board["samples"], json!([]));
        assert!(board["sampleState"].is_null());
        let revision = samples.asked();
        samples.clear();
        assert_ne!(samples.asked(), revision);
        assert!(samples.last().is_none() && samples.taken().is_empty());
    }

    #[test]
    fn the_first_and_the_latest_sample_stay_and_a_failed_one_replaces_neither() {
        let sized = |bytes| SmuTableSample {
            bytes,
            ..taken(1, 1)
        };
        let mut samples = Samples::default();
        assert_eq!(samples.last(), None);
        for bytes in [1, 2, 3] {
            samples.add(sized(bytes));
        }
        samples.add(SmuTableSample {
            state: SmuSampleState::Busy,
            ..Default::default()
        });
        let kept: Vec<_> = samples.taken().iter().map(|s| s.bytes).collect();
        assert_eq!(kept, [1, 3]);
        assert_eq!(samples.last(), Some(SmuSampleState::Busy));
    }

    #[test]
    fn an_issue_starts_with_the_processor_and_the_first_code() {
        let issue = |hardware: &Hardware| super::issue(hardware, &support_gaps(hardware));
        let (title, code) = issue(&phoenix(8)).unwrap();
        assert_eq!(code, "amd-smu:004C0007");
        assert!(title.ends_with(&code) && title.contains("7940HS"));
        let mut hardware = phoenix(8);
        hardware.cpu_sensors = Some(CpuSensors {
            state: SensorState::Ready,
            unknown_board_chip: Some(0x8689),
            ..Default::default()
        });
        let (title, _) = issue(&hardware).unwrap();
        assert!(
            !title.contains("7940HS"),
            "a board chip has nothing to do with it"
        );
        hardware.cpu_sensors = None;
        assert!(issue(&hardware).is_none());
    }
}
