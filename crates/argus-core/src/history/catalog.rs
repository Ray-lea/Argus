//! Channels: the readings a snapshot records (`readings`), the catalog that
//! numbers them in a day file or the live buffer, and the channels recorded
//! over a range (`channels`).
use super::*;

/// Index in a file or live buffer is local to its catalog; the string key is permanent.
#[derive(Debug, Clone, Default, PartialEq, serde::Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryChannel {
    pub key: String,
    pub unit: String,
    pub group: String,
    pub label: String,
    #[serde(rename = "deviceId")]
    pub device: Option<String>,
    pub service: bool,
    pub first: i64,
    pub last: i64,
}

#[derive(Default, Clone)]
pub(super) struct Catalog {
    pub(super) rows: Vec<HistoryChannel>,
    pub(super) by_key: quant::FastMap<String, usize>,
    pub(super) offsets: Vec<usize>,
    pub(super) bytes: usize,
}

impl Catalog {
    pub(super) fn register(
        &mut self,
        key: &str,
        unit: &str,
        group: &str,
        label: &str,
        device: Option<&str>,
        ts: i64,
    ) -> Option<usize> {
        if let Some(&i) = self.by_key.get(key) {
            if self.rows[i].label != label {
                self.rows[i].label = label.into();
            }
            return Some(i);
        }
        let i = self.rows.len();
        if i >= MAX_CHANNELS {
            return None;
        }
        self.offsets.push(self.bytes);
        self.bytes += if unit == "bytes" { 8 } else { 4 };
        self.by_key.insert(key.into(), i);
        self.rows.push(HistoryChannel {
            key: key.into(),
            unit: unit.into(),
            group: group.into(),
            label: label.into(),
            service: matches!(key, "cpuVoltage" | "memoryTemp") || key.starts_with("fan."),
            device: device.map(str::to_owned),
            first: ts,
            last: ts,
        });
        Some(i)
    }
}

// FNV-1a is specified here (unlike DefaultHasher) so the same hardware identity
// produces the same compact key across builds. Never persist raw serials or PnP paths.
fn hardware_id_bytes(bytes: impl Iterator<Item = u8>) -> [u8; 16] {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let hash = bytes.fold(0xcbf29ce484222325u64, |h, b| {
        (h ^ u64::from(b.to_ascii_lowercase())).wrapping_mul(0x100000001b3)
    });
    let mut out = [0u8; 16];
    for (i, slot) in out.iter_mut().enumerate() {
        let nibble = ((hash >> ((15 - i) * 4)) & 0xf) as usize;
        *slot = HEX[nibble];
    }
    out
}

/// The id an adapter's channels are recorded under (`gpu.<id>.util`): from
/// its PnP instance or PCI address, else from its model where no other
/// adapter has the same. None when it cannot be told apart.
pub(super) fn gpu_id(
    hw: &crate::hardware::Hardware,
    g: &crate::hardware::GpuStats,
) -> Option<[u8; 16]> {
    if let Some(identity) = &g.info.history_id {
        Some(hardware_id_bytes(identity.bytes()))
    } else if !g.info.name.is_empty()
        && hw
            .gpus
            .iter()
            .filter(|other| other.info.name == g.info.name)
            .count()
            == 1
    {
        Some(hardware_id_bytes(g.info.name.bytes()))
    } else {
        None
    }
}

/// The id a disk's channels are recorded under (`disk.<id>.read`): from its
/// own identity, else from its model and size where no other disk has the
/// same. None when it cannot be told apart.
pub(super) fn disk_id(
    hw: &crate::hardware::Hardware,
    info: &crate::hardware::DiskInfo,
) -> Option<[u8; 16]> {
    use std::fmt::Write;
    if !info.history_id.is_empty() {
        return Some(hardware_id_bytes(info.history_id.bytes()));
    }
    let same = |other: &&crate::hardware::DiskStats| {
        other.info.key_model() == info.key_model() && other.info.size == info.size
    };
    if info.key_model().is_empty() || hw.disks.iter().filter(same).count() != 1 {
        return None;
    }
    let mut named = String::with_capacity(64);
    let _ = write!(&mut named, "{}-{}", info.key_model(), info.size);
    Some(hardware_id_bytes(named.bytes()))
}

/// The id the disk with Windows on it is recorded under. None until the
/// disks' volumes are known, or when the disk cannot be told apart.
#[cfg(windows)]
pub fn system_disk(hw: &crate::hardware::Hardware) -> Option<String> {
    static DRIVE: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
        let directory = crate::meta::windows_directory();
        directory.chars().take(2).collect()
    });
    disk_with(hw, &DRIVE)
}

/// The recorded id of the disk that holds the volume `drive` (`C:`).
#[cfg(windows)]
pub(super) fn disk_with(hw: &crate::hardware::Hardware, drive: &str) -> Option<String> {
    let disk = hw.disks.iter().find(|disk| {
        let volumes = &disk.info.volumes;
        volumes.iter().any(|v| v.eq_ignore_ascii_case(drive))
    })?;
    let id = disk_id(hw, &disk.info)?;
    std::str::from_utf8(&id).ok().map(str::to_owned)
}

/// Model and occurrence match monitor keys across restarts. A runtime LUID
/// is not a persistent identity.
pub(super) fn npu_id(hw: &crate::hardware::Hardware, index: usize) -> String {
    let name = &hw.npus[index].name;
    let ordinal = hw.npus[..index]
        .iter()
        .filter(|n| n.name.eq_ignore_ascii_case(name))
        .count();
    let bytes = hardware_id_bytes(
        name.bytes()
            .chain([0])
            .chain((ordinal as u32).to_le_bytes()),
    );
    String::from_utf8(bytes.to_vec()).expect("hex digits")
}

pub fn npu_index(hw: &crate::hardware::Hardware, id: &str) -> Option<usize> {
    (0..hw.npus.len()).find(|&i| npu_id(hw, i) == id)
}

/// The CPU power history records: the package power, or the cores' without
/// a package reading, as shown; missing while it only repeats an Energy
/// Meter observation an earlier sample delivered, so that one observation
/// counts once. A reading the kernel sensors filled in is new every sample.
fn recorded_cpu_power(hw: &crate::hardware::Hardware, timestamp: i64) -> Option<f64> {
    let (watts, from_meter) = match hw.power.package {
        Some(watts) => (Some(watts), hw.meter_power_origin.package),
        None => (hw.power.cores, hw.meter_power_origin.cores),
    };
    watts
        .filter(|_| !from_meter || meter_is_current(hw, timestamp))
        .map(f64::from)
}

fn meter_is_current(hw: &crate::hardware::Hardware, timestamp: i64) -> bool {
    hw.meter_power_origin
        .first_request_ms
        .is_some_and(|request| {
            request <= timestamp
                && request.div_euclid(super::FRAME_MS) == timestamp.div_euclid(super::FRAME_MS)
        })
}

/// A GPU's board power for history: missing while it is the processor
/// graphics' Energy Meter reading and only repeats an earlier sample's.
fn recorded_gpu_power(
    hw: &crate::hardware::Hardware,
    g: &crate::hardware::GpuStats,
    timestamp: i64,
) -> Option<f64> {
    let from_meter = g.power_source == Some(crate::hardware::GpuPowerSource::Rapl)
        && hw.meter_power_origin.graphics;
    g.board_power
        .filter(|_| !from_meter || meter_is_current(hw, timestamp))
        .map(f64::from)
}

fn mean_iter(it: impl Iterator<Item = f64>) -> Option<f64> {
    let mut sum = 0.0;
    let mut count = 0usize;
    for v in it {
        sum += v;
        count += 1;
    }
    (count > 0).then_some(sum / count as f64)
}

pub(super) fn readings(catalog: &mut Catalog, s: &Snapshot, groups: RecordGroups) -> Vec<f64> {
    let sys = &s.system;
    let hw = &s.hardware;
    let sensors = hw.cpu_sensors.as_ref();
    let mut values = vec![f64::NEG_INFINITY; catalog.rows.len()];
    let mut set = |key: &str,
                   unit: &str,
                   group: &str,
                   label: &str,
                   device: Option<&str>,
                   value: Option<f64>| {
        if !groups.includes(key) {
            return;
        }
        // Leave room for the system totals registered after disk, NIC and GPU readings.
        if device.is_some()
            && catalog.rows.len() >= MAX_CHANNELS - 32
            && !catalog.by_key.contains_key(key)
        {
            return;
        }
        let Some(i) = catalog.register(key, unit, group, label, device, s.timestamp) else {
            return;
        };
        if i >= values.len() {
            values.resize(i + 1, f64::NEG_INFINITY);
        }
        values[i] = value.filter(|v| v.is_finite()).unwrap_or(f64::NAN);
    };
    for (key, unit, value) in [
        ("cpu", "percent", Some(sys.cpu as f64)),
        ("cpuPeak", "percent", Some(sys.cpu as f64)),
        ("cpuKernel", "percent", Some(sys.cpu_kernel as f64)),
        ("cpuClock", "megahertz", hw.cpu_mhz.map(f64::from)),
        ("cpuPower", "watts", recorded_cpu_power(hw, s.timestamp)),
        (
            "cpuTemp",
            "celsius",
            sensors.and_then(|s| s.history_celsius()).map(f64::from),
        ),
        (
            "cpuVoltage",
            "volts",
            sensors.and_then(|s| s.history_voltage()).map(f64::from),
        ),
    ] {
        set(key, unit, "cpu", "", None, value);
    }
    let mut key_buf = String::with_capacity(64);
    let mut label_buf = String::new();
    let mut id_buf = String::new();
    if let Some(sensor) = sensors {
        use std::fmt::Write;
        for f in &sensor.board_fans {
            id_buf.clear();
            let _ = write!(&mut id_buf, "{}", f.channel);
            label_buf.clear();
            match &sensor.board_sensor {
                Some(chip) => {
                    let _ = write!(&mut label_buf, "{chip} #{}", u16::from(f.channel) + 1);
                }
                None => {
                    let _ = write!(&mut label_buf, "#{}", u16::from(f.channel) + 1);
                }
            }
            if let Some(header) = f.header_name() {
                let _ = write!(&mut label_buf, " {header}");
            }
            key_buf.clear();
            let _ = write!(&mut key_buf, "fan.{id_buf}");
            set(
                &key_buf,
                "rpm",
                "cpu",
                &label_buf,
                Some(&id_buf),
                Some(f.rpm.into()),
            );
        }
    }
    for (key, value) in [
        ("memUsed", Some(sys.mem_used)),
        ("memTotal", Some(sys.mem_total)),
        ("commitUsed", Some(sys.commit_used)),
        ("commitLimit", Some(sys.commit_limit)),
        ("memCached", Some(sys.cached)),
        ("memCompressed", sys.memory_compression.map(|c| c.resident)),
        ("pagedPool", Some(sys.kernel_paged)),
        ("nonpagedPool", Some(sys.kernel_nonpaged)),
    ] {
        set(key, "bytes", "memory", "", None, value.map(|v| v as f64));
    }
    if let Some(hottest) = hw
        .memory_sensors
        .as_deref()
        .and_then(|memory| memory.hottest_celsius())
    {
        let value = Some(f64::from(hottest));
        set("memoryTemp", "celsius", "memory", "", None, value);
    }
    for (key, v) in [
        ("processes", sys.process_count),
        ("threads", sys.thread_count),
        ("handles", sys.handle_count),
    ] {
        set(key, "count", "system", "", None, Some(v.into()));
    }
    let mut dr = (!hw.disks.is_empty()).then_some(0.);
    let mut dw = dr;
    for d in &hw.disks {
        use std::fmt::Write;
        dr = dr.zip(d.read).map(|(a, b)| a + b as f64);
        dw = dw.zip(d.write).map(|(a, b)| a + b as f64);
        let Some(id_hex) = disk_id(hw, &d.info) else {
            continue;
        };
        let id = std::str::from_utf8(&id_hex).unwrap();
        for (metric, unit, v) in [
            ("read", "bytesPerSecond", d.read.map(|v| v as f64)),
            ("write", "bytesPerSecond", d.write.map(|v| v as f64)),
            ("active", "percent", d.active.map(f64::from)),
            ("response", "milliseconds", d.response_ms.map(f64::from)),
            ("temp", "celsius", d.temperature.map(f64::from)),
        ] {
            key_buf.clear();
            let _ = write!(&mut key_buf, "disk.{id}.{metric}");
            set(&key_buf, unit, "disk", &d.info.model, Some(id), v);
        }
    }
    set("diskRead", "bytesPerSecond", "disk", "", None, dr);
    set("diskWrite", "bytesPerSecond", "disk", "", None, dw);
    for n in &hw.nics {
        use std::fmt::Write;
        let id = &n.info.history_guid;
        for (metric, v) in [("receive", n.rx), ("send", n.tx)] {
            key_buf.clear();
            let _ = write!(&mut key_buf, "nic.{id}.{metric}");
            set(
                &key_buf,
                "bytesPerSecond",
                "network",
                &n.info.name,
                Some(id),
                Some(v as f64),
            );
        }
    }
    let (rx, tx) = crate::hardware::total_rates(&hw.nics);
    set(
        "netReceive",
        "bytesPerSecond",
        "network",
        "",
        None,
        Some(rx),
    );
    set("netSend", "bytesPerSecond", "network", "", None, Some(tx));
    set(
        "gpu",
        "percent",
        "gpu",
        "",
        None,
        Some(hw.gpus.iter().map(|g| g.util).fold(0., f32::max) as f64),
    );
    for g in &hw.gpus {
        use std::fmt::Write;
        let Some(id_hex) = gpu_id(hw, g) else {
            continue;
        };
        let id = std::str::from_utf8(&id_hex).unwrap();
        for (metric, unit, v) in [
            ("util", "percent", Some(g.util as f64)),
            ("dedicated", "bytes", Some(g.dedicated_used as f64)),
            ("shared", "bytes", Some(g.shared_used as f64)),
            (
                "dedicatedTotal",
                "bytes",
                Some(g.info.dedicated_total as f64),
            ),
            ("sharedTotal", "bytes", Some(g.info.shared_total as f64)),
            ("temp", "celsius", g.temperature.map(f64::from)),
            ("power", "watts", recorded_gpu_power(hw, g, s.timestamp)),
            ("clock", "megahertz", g.clock_mhz.map(f64::from)),
            ("fan", "rpm", g.fan_rpm.map(f64::from)),
        ] {
            key_buf.clear();
            let _ = write!(&mut key_buf, "gpu.{id}.{metric}");
            set(&key_buf, unit, "gpu", &g.info.name, Some(id), v);
        }
        // Few adapters report these: a channel only once there is a reading.
        let details = g.details.as_deref();
        for (metric, v) in [
            ("hotspot", details.and_then(|d| d.hotspot_c)),
            ("memoryTemp", details.and_then(|d| d.memory_c)),
        ] {
            if let Some(v) = v {
                key_buf.clear();
                let _ = write!(&mut key_buf, "gpu.{id}.{metric}");
                let v = Some(f64::from(v));
                set(&key_buf, "celsius", "gpu", &g.info.name, Some(id), v);
            }
        }
    }
    if !hw.npus.is_empty() {
        let load = |n: &crate::hardware::NpuStats| {
            n.util
                .filter(|v| v.is_finite())
                .map(|v| f64::from(v.clamp(0., 100.)))
        };
        set(
            "npu",
            "percent",
            "npu",
            "",
            None,
            hw.npus.iter().filter_map(load).reduce(f64::max),
        );
        for (i, npu) in hw.npus.iter().enumerate() {
            let id = npu_id(hw, i);
            set(
                &format!("npu.{id}.util"),
                "percent",
                "npu",
                &npu.name,
                Some(&id),
                load(npu),
            );
        }
    }
    let bs = &hw.batteries;
    for (key, unit, v) in [
        (
            "battery",
            "percent",
            mean_iter(bs.iter().map(|b| b.percent as f64)),
        ),
        (
            "batteryRate",
            "milliwatts",
            bs.iter()
                .filter_map(|b| b.rate.map(f64::from))
                .reduce(|a, b| a + b),
        ),
        (
            "batteryVoltage",
            "volts",
            mean_iter(
                bs.iter()
                    .filter_map(|b| b.voltage.map(|mv| f64::from(mv) / 1000.)),
            ),
        ),
        (
            "batteryTemp",
            "celsius",
            mean_iter(bs.iter().filter_map(|b| b.temperature.map(f64::from))),
        ),
    ] {
        set(key, unit, "battery", "", None, v);
    }
    values
}

pub fn channels(dir: &Path, from: i64, to: i64) -> Vec<HistoryChannel> {
    let _read = publication::PUBLICATION
        .read()
        .unwrap_or_else(|e| e.into_inner());
    if from > to {
        return Vec::new();
    }
    let mut result = BTreeMap::<String, HistoryChannel>::new();
    let mut merge = |row: &HistoryChannel, first: i64, last: i64, label: &str| {
        if result.len() >= MAX_POINTS && !result.contains_key(&row.key) {
            return false;
        }
        let c = result
            .entry(row.key.clone())
            .or_insert_with(|| HistoryChannel {
                first,
                last,
                ..row.clone()
            });
        c.first = c.first.min(first);
        if last >= c.last {
            c.last = last;
            if c.label != label {
                c.label = label.into();
            }
        }
        true
    };
    for (day, _path, idx) in indexes_in(dir, from.div_euclid(DAY_MS), to.div_euclid(DAY_MS)) {
        let start = day * DAY_MS;
        let adj_from = if idx.is_sealed() {
            align(from, 0, MINUTE_MS)
        } else {
            from
        };
        let r = idx.range(day, adj_from, to);
        let (first, end) = (r.start, r.end);
        if end <= first {
            continue;
        }
        let ts = |i: usize| start + i64::from(idx.frame_day_ms(i).unwrap_or(0));
        let mut bounds = vec![None; idx.catalog.rows.len()];
        let mut observe = |j: usize, a: usize, b: usize| {
            bounds[j].get_or_insert((ts(a), ts(a))).1 = ts(b);
        };
        for (m, (begin, mask)) in idx.masks.iter().enumerate() {
            let a = first.max(*begin);
            let b = end.min(idx.masks.get(m + 1).map_or(end, |e| e.0));
            if a >= b {
                continue;
            }
            for j in 0..idx.catalog.rows.len() {
                if mask
                    .get(j / 8)
                    .is_some_and(|byte| byte & (1 << (j % 8)) != 0)
                {
                    observe(j, a, b - 1);
                }
            }
        }
        for (j, bounds) in bounds.into_iter().enumerate() {
            if let Some((first, last)) = bounds {
                let c = &idx.catalog.rows[j];
                let label = idx
                    .labels
                    .iter()
                    .rev()
                    .find(|(t, i, _)| *i == j && *t <= last)
                    .map_or(c.label.as_str(), |e| e.2.as_str());
                if !merge(c, first, last, label) {
                    return Vec::new();
                }
            }
        }
    }
    let live = live(dir);
    for (cat, chunk_samples) in live.samples.iter_by_catalog() {
        for (j, c) in cat.iter().enumerate() {
            let mut first_ts: Option<i64> = None;
            let mut last_ts: i64 = 0;
            for s in chunk_samples.iter().copied() {
                if (from..=to).contains(&s.ts) && s.get(j).is_some_and(|v| v != f64::NEG_INFINITY) {
                    if first_ts.is_none() {
                        first_ts = Some(s.ts);
                    }
                    last_ts = s.ts;
                }
            }
            if let Some(f_ts) = first_ts
                && !merge(c, f_ts, last_ts, &c.label)
            {
                return Vec::new();
            }
        }
    }
    result.into_values().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::tests::{battery, snapshot, temp_dir};

    #[test]
    fn completing_a_disk_model_preserves_the_fallback_history_id() {
        use crate::hardware::{DiskInfo, DiskStats};

        let mut s = snapshot(20_737 * DAY_MS, 5.0, Vec::new());
        let disk = DiskStats {
            info: Arc::new(DiskInfo {
                model: "NVMe Samsung SSD 970".into(),
                size: 1_000_204_886_016,
                ..Default::default()
            }),
            read: Some(12),
            ..Default::default()
        };
        s.hardware.disks = vec![disk.clone()];
        let keys = |s: &Snapshot| {
            let mut catalog = Catalog::default();
            readings(&mut catalog, s, RecordGroups::default());
            catalog
                .rows
                .into_iter()
                .map(|row| row.key)
                .filter(|key| key.starts_with("disk.") && key.ends_with(".read"))
                .collect::<Vec<_>>()
        };
        let saved = keys(&s);
        assert_eq!(saved.len(), 1);
        let info = Arc::make_mut(&mut s.hardware.disks[0].info);
        info.reported_model = Some(std::mem::replace(
            &mut info.model,
            "Samsung SSD 970 EVO Plus 1TB".into(),
        ));
        assert_eq!(keys(&s), saved);
        // The descriptor and capacity alone cannot distinguish two such disks.
        s.hardware.disks.push(disk);
        assert!(keys(&s).is_empty());
    }

    #[test]
    fn sensors_few_computers_have_get_a_channel_only_once_they_read() {
        use crate::hardware::{GpuDetails, GpuStats, MemorySensors, MemoryTemperature};
        let mut s = snapshot(20_737 * DAY_MS, 5.0, Vec::new());
        s.hardware.gpus = vec![GpuStats::default()];
        Arc::make_mut(&mut s.hardware.gpus[0].info).name = "Contoso GPU".into();
        let keys = |s: &Snapshot, groups: RecordGroups| {
            let mut catalog = Catalog::default();
            readings(&mut catalog, s, groups);
            let mut keys = catalog
                .rows
                .into_iter()
                .filter(|row| {
                    row.key.ends_with(".hotspot") || row.key.to_lowercase().ends_with("memorytemp")
                })
                .map(|row| (row.key, row.service))
                .collect::<Vec<_>>();
            keys.sort();
            keys
        };
        let all = RecordGroups::default();
        assert!(keys(&s, all).is_empty());
        s.hardware.gpus[0].details = Some(Arc::new(GpuDetails {
            hotspot_c: Some(88.0),
            memory_c: Some(80.0),
            ..Default::default()
        }));
        s.hardware.memory_sensors = Some(Arc::new(MemorySensors {
            temperatures: vec![MemoryTemperature {
                address: 0x50,
                celsius: 45.0,
            }],
            ..Default::default()
        }));
        let recorded = keys(&s, all);
        assert_eq!(recorded.len(), 3);
        // Only the memory modules' comes from the privileged service.
        assert_eq!(recorded[2], ("memoryTemp".to_owned(), true));
        assert!(recorded[..2].iter().all(|(_, service)| !service));
        let without = RecordGroups {
            sensors: false,
            ..all
        };
        assert!(keys(&s, without).is_empty());
    }

    #[test]
    fn a_tunnel_keeps_its_own_curve_but_stays_out_of_the_total() {
        // The codec predicts a total from every adapter: one that leaves a
        // tunnel out has to read back exactly as it was recorded.
        use crate::hardware::{NicInfo, NicStats};
        let dir = temp_dir("tunnel");
        let base = 20_737 * DAY_MS + 3_600_000;
        let nic = |guid: &str, tunnel: bool, rx: u64, tx: u64| NicStats {
            info: Arc::new(NicInfo {
                id: guid.into(),
                history_guid: guid.into(),
                name: guid.into(),
                tunnel,
                ..Default::default()
            }),
            rx,
            tx,
        };
        let mut rec = HistoryRecorder::new(dir.clone());
        for i in 0..16 {
            let mut s = snapshot(base + i * 1000, 5.0, Vec::new());
            s.hardware.nics = vec![
                nic("card", false, 104_000, 9_000),
                nic("tun", true, 100_000, 8_000),
            ];
            rec.record(&s);
        }
        drop(rec);
        let recorded = frame(&dir, base + 6_000).unwrap().system;
        for (key, expected) in [
            ("netReceive", 104_000.0),
            ("netSend", 9_000.0),
            ("nic.tun.receive", 100_000.0),
            ("nic.card.send", 9_000.0),
        ] {
            assert_eq!(recorded[key], Some(expected), "{key}");
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn records_battery_level_and_rate() {
        let dir = temp_dir("battery");
        let base = 20_737 * DAY_MS + 3_600_000;
        let mut rec = HistoryRecorder::new(dir.clone());
        // Frame A: 40% drawing 10 W; frame B: 50% charging 5 W.
        for i in 0..10 {
            let mut s = snapshot(base + i * 1000, 5.0, Vec::new());
            let (pct, rate) = if i < 5 {
                (40.0, Some(-10_000))
            } else {
                (50.0, Some(5_000))
            };
            s.hardware.batteries.push(battery(pct, rate));
            rec.record(&s);
        }
        // A machine without a battery writes frames without battery data.
        // (The sample at +15 s only closes frame C; frames need a successor.)
        for i in 10..16 {
            rec.record(&snapshot(base + i * 1000, 5.0, Vec::new()));
        }
        drop(rec);
        let m = frame(&dir, base + 1_000).unwrap();
        assert_eq!(m.system["battery"], Some(40.0));
        assert_eq!(m.system["batteryRate"], Some(-10_000.0));
        let m = frame(&dir, base + 6_000).unwrap();
        assert_eq!(m.system["battery"], Some(50.0));
        assert_eq!(m.system["batteryRate"], Some(5_000.0));
        // The battery-less frames keep both absent.
        let m = frame(&dir, base + 12_000).unwrap();
        assert_eq!(m.system.get("battery").copied().flatten(), None);
        assert_eq!(m.system.get("batteryRate").copied().flatten(), None);
        // Buckets carry the average of the frames that had a battery.
        let points = series(&dir, base, base + 10_000, 5_000, base, &["battery".into()]);
        assert_eq!(
            points.series["battery"].mean,
            vec![Some(40.0), Some(50.0), None]
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn power_is_recorded_only_from_new_readings() {
        use crate::hardware::{CpuPower, GpuPowerSource, GpuStats, Hardware, MeterPowerOrigin};
        let mut hw = Hardware {
            power: CpuPower {
                package: Some(30.0),
                cores: Some(20.0),
                graphics: Some(4.0),
                memory: None,
            },
            ..Default::default()
        };
        assert_eq!(recorded_cpu_power(&hw, 0), Some(30.0));
        // A meter reading an earlier sample delivered is shown, not recorded.
        hw.meter_power_origin = MeterPowerOrigin {
            first_request_ms: None,
            package: true,
            cores: true,
            graphics: true,
            memory: false,
        };
        assert_eq!(recorded_cpu_power(&hw, 0), None);
        // The cores stand in without a package reading, by their own mark.
        hw.power.package = None;
        hw.meter_power_origin.package = false;
        assert_eq!(recorded_cpu_power(&hw, 0), None);
        hw.meter_power_origin.cores = false;
        assert_eq!(recorded_cpu_power(&hw, 0), Some(20.0));
        // A package reading the kernel sensors fill in is new every sample.
        hw.power.package = Some(35.0);
        hw.meter_power_origin.cores = true;
        assert_eq!(recorded_cpu_power(&hw, 0), Some(35.0));

        // Only processor graphics power taken from the meter repeats.
        let gpu = |source| GpuStats {
            board_power: Some(4.0),
            power_source: Some(source),
            ..Default::default()
        };
        assert_eq!(recorded_gpu_power(&hw, &gpu(GpuPowerSource::Rapl), 0), None);
        for source in [GpuPowerSource::RaplMsr, GpuPowerSource::Igcl] {
            assert_eq!(recorded_gpu_power(&hw, &gpu(source), 0), Some(4.0));
        }
        hw.meter_power_origin.graphics = false;
        assert_eq!(
            recorded_gpu_power(&hw, &gpu(GpuPowerSource::Rapl), 0),
            Some(4.0)
        );
    }

    #[test]
    fn averages_multiple_batteries() {
        let dir = temp_dir("batteries");
        let base = 20_737 * DAY_MS;
        let mut rec = HistoryRecorder::new(dir.clone());
        // Six one-second samples: the first frame is complete and written.
        for i in 0..6 {
            let mut s = snapshot(base + i * 1000, 5.0, Vec::new());
            // Two batteries: 20% drawing 8 W, 80% with an unknown rate.
            s.hardware.batteries.push(battery(20.0, Some(-8_000)));
            s.hardware.batteries.push(battery(80.0, None));
            rec.record(&s);
        }
        drop(rec);
        let m = frame(&dir, base).unwrap();
        assert_eq!(m.system["battery"], Some(50.0));
        assert_eq!(m.system["batteryRate"], Some(-8_000.0));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn adds_channels_and_preserves_unknowns_across_midnight() {
        let dir = temp_dir("channels");
        let midnight = 20_738 * DAY_MS;
        let mut rec = HistoryRecorder::new(dir.clone());
        for n in 0..20 {
            let mut s = snapshot(midnight - 10_000 + n * 1000, n as f32, vec![]);
            s.system.mem_used = (n as u64 + 1) * 1024;
            if n >= 5 {
                s.hardware.cpu_sensors = Some(crate::hardware::CpuSensors {
                    board_sensor: Some(if n < 10 { "chip-a" } else { "chip-b" }.into()),
                    board_fans: vec![crate::hardware::CpuFanReading {
                        channel: 2,
                        rpm: 900.,
                        header: (n >= 10).then(|| "CPU_FAN".into()),
                    }],
                    core_voltage: (n % 2 == 1).then_some(1.25),
                    ..Default::default()
                });
            }
            rec.record(&s);
        }
        drop(rec);
        let list = channels(&dir, midnight - 10_000, midnight + 8_000);
        let f = list.iter().find(|c| c.key == "fan.2").unwrap();
        assert_eq!((f.first, f.last), (midnight - 5000, midnight + 5000));
        assert!(f.service);
        assert_eq!(f.device.as_deref(), Some("2"));
        assert!(f.label.starts_with("chip-b"));
        assert!(f.label.ends_with("CPU_FAN"));
        assert!(channels(&dir, midnight - 9000, midnight - 1)[0].last < midnight);
        assert!(
            channels(&dir, midnight - 10_000, midnight - 6000)
                .iter()
                .all(|c| c.key != "fan.2")
        );
        assert_eq!(frame(&dir, midnight - 1000).unwrap().ts, midnight);
        assert_eq!(
            frame(&dir, midnight - 5000).unwrap().system["cpuVoltage"],
            Some(1.25)
        );
        assert_eq!(
            frame(&dir, midnight - 10_000).unwrap().system["memUsed"],
            Some(3072.)
        );
        let keys = ["fan.2".into(), "missing".into(), "cpuPeak".into()];
        let points = series(
            &dir,
            midnight - 10_000,
            midnight + 9999,
            10_000,
            midnight,
            &keys,
        );
        assert_eq!(points.series["fan.2"].mean, vec![Some(900.); 2]);
        assert_eq!(points.series["missing"].mean, vec![None; 2]);
        assert_eq!(points.series["cpuPeak"].low, vec![Some(4.), Some(14.)]);
        assert_eq!(points.series["cpuPeak"].high, vec![Some(9.), Some(19.)]);
        assert_eq!(points.peak, vec![midnight - 5000, midnight + 5000]);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn cpu_voltage_falls_back_to_smu_average_and_core_vid() {
        use crate::hardware::{CpuMetricKind, CpuSensorSource, CpuSensors};
        let dir = temp_dir("cpu-voltage");
        let base = 20_739 * DAY_MS;
        let mut rec = HistoryRecorder::new(dir.clone());
        for frame_index in 0..4i64 {
            let mut sensors = CpuSensors::default();
            match frame_index {
                0 => {
                    sensors.core_voltage = Some(1.18);
                    sensors.metric(
                        CpuMetricKind::CoreSmuVoltage,
                        Some(1.22),
                        CpuSensorSource::Smu,
                    );
                    sensors.core_vid = Some(1.25);
                }
                1 => {
                    sensors.metric(
                        CpuMetricKind::CoreSmuVoltage,
                        Some(1.22),
                        CpuSensorSource::Smu,
                    );
                    sensors.core_vid = Some(1.25);
                }
                2 => {
                    sensors.core_vid = Some(1.15);
                }
                _ => {}
            }
            for step in 0..5 {
                let mut s = snapshot(base + frame_index * FRAME_MS + step * 1000, 10.0, vec![]);
                s.hardware.cpu_sensors = Some(sensors.clone());
                rec.record(&s);
            }
        }
        // Close the fourth frame.
        rec.record(&snapshot(base + 4 * FRAME_MS, 10.0, vec![]));
        drop(rec);

        let points = series(
            &dir,
            base,
            base + 4 * FRAME_MS - 1,
            FRAME_MS,
            base,
            &["cpuVoltage".into()],
        );
        let mean: Vec<_> = points.series["cpuVoltage"]
            .mean
            .iter()
            .map(|v| v.map(|x| (x * 100.0).round() / 100.0))
            .collect();
        assert_eq!(mean, vec![Some(1.18), Some(1.22), Some(1.15), None]);
        fs::remove_dir_all(dir).unwrap();
    }
}
