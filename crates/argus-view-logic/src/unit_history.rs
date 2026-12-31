//! Bounded per-unit sample attribution history for the Performance page.
//!
//! Stores the top processes attributed to each hardware unit over the last
//! ~60 seconds (`MAX_SAMPLES`, matching [`crate::model::Timeline`]) so clicking
//! any point on a live Performance chart pins and inspects the processes that
//! were using that device at that moment.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;

use argus_core::monitors::{Metric, Reading};
use argus_core::{ProcessBirthMs, ProcessRow, Snapshot};

use crate::model;
use crate::monitor_projection;
use crate::reading_card::{self, App, Busiest, Device};

/// Matches `model::timeline::Timeline` capacity so pinned samples align with
/// the visible chart span without unbounded memory growth.
pub const MAX_SAMPLES: usize = 66;

/// Maximum number of top applications stored per unit per sample.
pub const TOP_UNIT_APPS: usize = 8;

/// Hardware unit tracked independently by the Performance page.
///
/// Device strings match the `distinct`-ed stable keys produced by
/// [`monitor_projection::distinct`] over `disk_key`, `nic_key`, `gpu_key`, and
/// `npu_key` (the same keys stored in `Device::stable` on the Performance rail).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum PerformanceUnit {
    Cpu,
    Memory,
    Disk(String),
    Network(String),
    GpuCompute(String),
    GpuMemory(String),
    GpuEngine(String, String),
    Npu(String),
}

impl PerformanceUnit {
    /// The reading-card device class corresponding to this unit.
    pub fn device(&self) -> Device {
        match self {
            Self::Cpu => Device::Cpu,
            Self::Memory => Device::Memory,
            Self::Disk(_) => Device::Disk,
            Self::Network(_) => Device::Network,
            Self::GpuCompute(_) | Self::GpuMemory(_) | Self::GpuEngine(_, _) => Device::Gpu,
            Self::Npu(_) => Device::Npu,
        }
    }

    /// Stable human-readable identifier for test inspection and state logs.
    pub fn key_string(&self) -> String {
        match self {
            Self::Cpu => "cpu".into(),
            Self::Memory => "memory".into(),
            Self::Disk(k) => k.clone(),
            Self::Network(k) => k.clone(),
            Self::GpuCompute(k) => format!("{k}:compute"),
            Self::GpuMemory(k) => format!("{k}:memory"),
            Self::GpuEngine(k, engine) => format!("{k}:engine:{engine}"),
            Self::Npu(k) => k.clone(),
        }
    }

    /// Whether this unit represents dedicated GPU memory rather than compute.
    pub fn is_gpu_memory(&self) -> bool {
        matches!(self, Self::GpuMemory(_))
    }
}

/// A single timestamped attribution snapshot for one hardware unit.
#[derive(Clone, Debug, PartialEq)]
pub struct UnitSample {
    /// Unix timestamp in milliseconds from [`Snapshot::timestamp`].
    pub timestamp: i64,
    /// Top processes/applications attributed to this unit at `timestamp`.
    pub busiest: Arc<Busiest>,
    /// Process `(pid, create_time)` identities belonging to each attributed
    /// app key at sample time so restarted packaged/AUMID groups do not
    /// inherit actions meant for an exited historical instance.
    pub member_identities: Arc<HashMap<String, Vec<(u32, ProcessBirthMs)>>>,
}

/// Captures `(pid, create_time)` identities for every app in `busiest` as of `snapshot`.
fn identities_for(
    snapshot: &Snapshot,
    keys: &model::AppKeys,
    busiest: &Busiest,
) -> Arc<HashMap<String, Vec<(u32, ProcessBirthMs)>>> {
    let mut map = HashMap::with_capacity(busiest.apps.len());
    for app in &busiest.apps {
        let mut members: Vec<(u32, ProcessBirthMs)> = keys
            .members(&snapshot.processes, &app.key)
            .filter(|p| p.pid > 0)
            .map(|p| (p.pid, p.create_time))
            .collect();
        if members.is_empty() && app.pid > 0 {
            members.push((app.pid, app.create_time));
        }
        map.insert(app.key.clone(), members);
    }
    Arc::new(map)
}

/// Ring-buffered attribution history keyed by [`PerformanceUnit`].
#[derive(Clone, Debug, Default)]
pub struct UnitHistory {
    entries: HashMap<PerformanceUnit, VecDeque<UnitSample>>,
    last_timestamp: Option<i64>,
}

impl UnitHistory {
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether `unit` was present in the most recent pushed snapshot.
    pub fn contains_unit(&self, unit: &PerformanceUnit) -> bool {
        self.entries.contains_key(unit)
    }

    /// Whether any unit belonging to GPU `gpu_key` is currently present.
    pub fn has_gpu(&self, gpu_key: &str) -> bool {
        self.entries.keys().any(|unit| match unit {
            PerformanceUnit::GpuCompute(k)
            | PerformanceUnit::GpuMemory(k)
            | PerformanceUnit::GpuEngine(k, _) => k == gpu_key,
            _ => false,
        })
    }

    /// Records attribution for every present hardware unit in `snapshot`,
    /// skips duplicate timestamps, resets on clock rollback (matching
    /// [`crate::model::Timeline::push`]), evicts entries beyond
    /// [`MAX_SAMPLES`], and prunes devices that are no longer present.
    pub fn push(&mut self, snapshot: &Snapshot) {
        let ts = snapshot.timestamp;
        if self.last_timestamp == Some(ts) {
            return;
        }
        if self.last_timestamp.is_some_and(|prev| ts < prev) {
            self.entries.clear();
        }
        let mut present: HashSet<PerformanceUnit> = HashSet::new();
        let keys = model::AppKeys::of(&snapshot.processes);

        // CPU and Memory
        let cpu = Arc::new(reading_card::busiest_of(
            snapshot,
            &Reading::from(Metric::Cpu),
            Device::Cpu,
            TOP_UNIT_APPS,
        ));
        let cpu_ids = identities_for(snapshot, &keys, &cpu);
        self.record(PerformanceUnit::Cpu, ts, cpu, cpu_ids, &mut present);

        let memory = Arc::new(reading_card::busiest_of(
            snapshot,
            &Reading::from(Metric::Memory),
            Device::Memory,
            TOP_UNIT_APPS,
        ));
        let memory_ids = identities_for(snapshot, &keys, &memory);
        self.record(
            PerformanceUnit::Memory,
            ts,
            memory,
            memory_ids,
            &mut present,
        );

        let hw = &snapshot.hardware;

        // Windows per-process disk counters are system-wide: compute once and share.
        if !hw.disks.is_empty() {
            let disk_keys = monitor_projection::distinct(
                hw.disks
                    .iter()
                    .map(|d| monitor_projection::disk_key(&d.info))
                    .collect(),
            );
            let shared_disk = Arc::new(reading_card::busiest_of(
                snapshot,
                &Reading::from(Metric::DiskActive),
                Device::Disk,
                TOP_UNIT_APPS,
            ));
            let shared_disk_ids = identities_for(snapshot, &keys, &shared_disk);
            for key in disk_keys {
                self.record(
                    PerformanceUnit::Disk(key),
                    ts,
                    Arc::clone(&shared_disk),
                    Arc::clone(&shared_disk_ids),
                    &mut present,
                );
            }
        }

        // Windows per-process network counters are system-wide: compute once and share.
        if !hw.nics.is_empty() {
            let nic_keys = monitor_projection::distinct(
                hw.nics
                    .iter()
                    .map(|n| monitor_projection::nic_key(&n.info))
                    .collect(),
            );
            let shared_net = Arc::new(reading_card::busiest_of(
                snapshot,
                &Reading::from(Metric::Network),
                Device::Network,
                TOP_UNIT_APPS,
            ));
            let shared_net_ids = identities_for(snapshot, &keys, &shared_net);
            for key in nic_keys {
                self.record(
                    PerformanceUnit::Network(key),
                    ts,
                    Arc::clone(&shared_net),
                    Arc::clone(&shared_net_ids),
                    &mut present,
                );
            }
        }

        // GPUs: compute is isolated per GPU LUID; dedicated memory is per-process total.
        if !hw.gpus.is_empty() {
            let gpu_keys = monitor_projection::distinct(
                hw.gpus
                    .iter()
                    .map(|g| monitor_projection::gpu_key(&g.info))
                    .collect(),
            );
            let shared_vram = Arc::new(reading_card::busiest_of(
                snapshot,
                &Reading::from(Metric::GpuMemory),
                Device::Gpu,
                TOP_UNIT_APPS,
            ));
            let shared_vram_ids = identities_for(snapshot, &keys, &shared_vram);
            for (gpu, key) in hw.gpus.iter().zip(gpu_keys) {
                let compute_reading = Reading::of(Metric::Gpu, Some(key.clone()));
                let compute = Arc::new(reading_card::busiest_of(
                    snapshot,
                    &compute_reading,
                    Device::Gpu,
                    TOP_UNIT_APPS,
                ));
                let compute_ids = identities_for(snapshot, &keys, &compute);
                self.record(
                    PerformanceUnit::GpuCompute(key.clone()),
                    ts,
                    compute,
                    compute_ids,
                    &mut present,
                );
                for engine in &gpu.info.engines {
                    let eng = Arc::new(reading_card::gpu_engine_busiest(
                        snapshot,
                        &key,
                        engine,
                        TOP_UNIT_APPS,
                    ));
                    let eng_ids = identities_for(snapshot, &keys, &eng);
                    self.record(
                        PerformanceUnit::GpuEngine(key.clone(), engine.clone()),
                        ts,
                        eng,
                        eng_ids,
                        &mut present,
                    );
                }
                self.record(
                    PerformanceUnit::GpuMemory(key),
                    ts,
                    Arc::clone(&shared_vram),
                    Arc::clone(&shared_vram_ids),
                    &mut present,
                );
            }
        }

        // NPUs: isolated per NPU LUID via Reading::of(Metric::Npu, Some(key)).
        if !hw.npus.is_empty() {
            let npu_keys = monitor_projection::distinct(
                hw.npus.iter().map(monitor_projection::npu_key).collect(),
            );
            for key in npu_keys {
                let npu_reading = Reading::of(Metric::Npu, Some(key.clone()));
                let npu = Arc::new(reading_card::busiest_of(
                    snapshot,
                    &npu_reading,
                    Device::Npu,
                    TOP_UNIT_APPS,
                ));
                let npu_ids = identities_for(snapshot, &keys, &npu);
                self.record(PerformanceUnit::Npu(key), ts, npu, npu_ids, &mut present);
            }
        }

        // Prune unplugged hardware units so memory stays bounded.
        self.entries.retain(|unit, _| present.contains(unit));
        self.last_timestamp = Some(ts);
    }

    fn record(
        &mut self,
        unit: PerformanceUnit,
        timestamp: i64,
        busiest: Arc<Busiest>,
        member_identities: Arc<HashMap<String, Vec<(u32, ProcessBirthMs)>>>,
        present: &mut HashSet<PerformanceUnit>,
    ) {
        let deque = self.entries.entry(unit.clone()).or_default();
        deque.push_back(UnitSample {
            timestamp,
            busiest,
            member_identities,
        });
        while deque.len() > MAX_SAMPLES {
            deque.pop_front();
        }
        present.insert(unit);
    }

    /// Most recent sample recorded for `unit`.
    pub fn latest(&self, unit: &PerformanceUnit) -> Option<UnitSample> {
        self.entries.get(unit)?.back().cloned()
    }

    /// Sample whose timestamp is closest to `target_ms`.
    pub fn nearest(&self, unit: &PerformanceUnit, target_ms: f64) -> Option<UnitSample> {
        let deque = self.entries.get(unit)?;
        if deque.is_empty() {
            return None;
        }
        if deque.len() == 1 || !target_ms.is_finite() {
            return deque.back().cloned();
        }
        // Binary search for the first sample with timestamp >= target_ms.
        let mut lo = 0usize;
        let mut hi = deque.len();
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            if (deque[mid].timestamp as f64) < target_ms {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        let chosen = if lo == 0 {
            0
        } else if lo >= deque.len() {
            deque.len() - 1
        } else {
            let dist_prev = (target_ms - deque[lo - 1].timestamp as f64).abs();
            let dist_next = (deque[lo].timestamp as f64 - target_ms).abs();
            if dist_prev <= dist_next { lo - 1 } else { lo }
        };
        deque.get(chosen).cloned()
    }

    /// Steps backward (`delta < 0`) or forward (`delta > 0`) through stored
    /// samples for `unit`. When `pinned_timestamp` is `None`, stepping backward
    /// pins the previous sample (or the only sample if length is 1), and
    /// stepping forward pins the latest sample.
    pub fn step(
        &self,
        unit: &PerformanceUnit,
        pinned_timestamp: Option<i64>,
        delta: isize,
    ) -> Option<UnitSample> {
        let deque = self.entries.get(unit)?;
        let len = deque.len();
        if len == 0 {
            return None;
        }
        let base_idx = match pinned_timestamp {
            Some(ts) => {
                // Find the closest sample matching `ts`.
                deque
                    .iter()
                    .enumerate()
                    .min_by_key(|(_, s)| s.timestamp.abs_diff(ts))
                    .map_or(len - 1, |(i, _)| i)
            }
            None => len - 1,
        };
        let next_idx = if delta < 0 {
            base_idx.saturating_sub(delta.unsigned_abs())
        } else {
            base_idx.saturating_add(delta as usize).min(len - 1)
        };
        deque.get(next_idx).cloned()
    }

    /// All buffered samples for `unit`, oldest first.
    pub fn samples(&self, unit: &PerformanceUnit) -> Option<&VecDeque<UnitSample>> {
        self.entries.get(unit)
    }

    /// Clears all buffered unit histories.
    pub fn clear(&mut self) {
        self.entries.clear();
        self.last_timestamp = None;
    }
}

/// Filters attributed applications by a free-text query matching name, engine,
/// executable path, or PID (case-insensitive). An empty or whitespace-only
/// query returns every entry unchanged.
pub fn filter_apps<'a>(apps: &'a [App], query: &str) -> Vec<&'a App> {
    let needle = query.trim().to_lowercase();
    if needle.is_empty() {
        return apps.iter().collect();
    }
    apps.iter()
        .filter(|app| {
            app.name.to_lowercase().contains(&needle)
                || app.pid.to_string().contains(&needle)
                || app
                    .engine
                    .as_deref()
                    .is_some_and(|e| e.to_lowercase().contains(&needle))
                || app
                    .path
                    .as_deref()
                    .is_some_and(|p| p.to_lowercase().contains(&needle))
        })
        .collect()
}

/// Current lifecycle status of a historically attributed application/process.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LiveAppStatus {
    /// At least one live member is running (not suspended).
    Active,
    /// All non-frozen live members are suspended.
    Suspended,
    /// No matching live process remains in the current snapshot.
    Exited,
}

/// Resolved live state and safe action targets for a historical [`App`] entry.
#[derive(Clone, Debug)]
pub struct LiveAppState<'a> {
    pub status: LiveAppStatus,
    pub members: Vec<&'a ProcessRow>,
    pub running_members: Vec<&'a ProcessRow>,
    pub suspended_members: Vec<&'a ProcessRow>,
    /// Live `(pid, create_time_ms)` to reveal when clicking **Inspect**.
    /// Prefers the recorded representative process if still alive, otherwise
    /// falls back to a surviving original group member.
    pub inspect_target: Option<(u32, i64)>,
    pub can_end: bool,
    pub can_suspend: bool,
    pub can_resume: bool,
}

/// Checks whether a historical [`App`] is still live in `snapshot` and computes
/// safe Suspend / Resume / End / Inspect targets following the same rules as
/// the Processes page menu (no PID 0/4, no unready processes with negative
/// birth time, no double-suspending already suspended processes, never
/// offering suspend/resume on Windows-frozen packaged apps, and never
/// matching replacement processes of a restarted packaged/AUMID group).
pub fn live_app_state<'a>(
    snapshot: &'a Snapshot,
    app: &App,
    sample_members: Option<&[(u32, ProcessBirthMs)]>,
) -> LiveAppState<'a> {
    let fallback = [(app.pid, app.create_time)];
    let expected: &[(u32, ProcessBirthMs)] = sample_members
        .filter(|list| !list.is_empty())
        .unwrap_or(&fallback);

    let keys = model::AppKeys::of(&snapshot.processes);
    let mut members: Vec<&'a ProcessRow> = keys
        .members(&snapshot.processes, &app.key)
        .filter(|p| p.pid > 0 && expected.contains(&(p.pid, p.create_time)))
        .collect();

    // Fall back to exact sample-time identities if the group key shifted.
    if members.is_empty() {
        members = snapshot
            .processes
            .iter()
            .filter(|p| p.pid > 0 && expected.contains(&(p.pid, p.create_time)))
            .collect();
    }

    if members.is_empty() {
        return LiveAppState {
            status: LiveAppStatus::Exited,
            members,
            running_members: Vec::new(),
            suspended_members: Vec::new(),
            inspect_target: None,
            can_end: false,
            can_suspend: false,
            can_resume: false,
        };
    }

    let inspect_target = members
        .iter()
        .find(|p| p.pid == app.pid && p.create_time == app.create_time)
        .or_else(|| members.first())
        .map(|p| (p.pid, p.create_time.0));

    let critical = members.iter().any(|p| p.pid <= 4);
    let identity_ready = members.iter().all(|p| p.create_time.0 >= 0);

    let (suspended_members, running_members): (Vec<_>, Vec<_>) = members
        .iter()
        .copied()
        .filter(|p| !p.frozen)
        .partition(|p| p.suspended);

    let status = if !running_members.is_empty() {
        LiveAppStatus::Active
    } else if !suspended_members.is_empty() || members.iter().all(|p| p.frozen || p.suspended) {
        LiveAppStatus::Suspended
    } else {
        LiveAppStatus::Active
    };

    let can_end = !critical && identity_ready;
    let can_suspend = !critical && identity_ready && !running_members.is_empty();
    let can_resume = !critical && identity_ready && !suspended_members.is_empty();

    LiveAppState {
        status,
        members,
        running_members,
        suspended_members,
        inspect_target,
        can_end,
        can_suspend,
        can_resume,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use argus_core::hardware::{
        DiskInfo, DiskStats, GpuInfo, GpuStats, NicInfo, NicStats, NpuStats,
    };
    use argus_core::{ProcessBirthMs, hardware::Hardware};
    use serde_json::json;

    fn proc_row(pid: u32, path: &str, extra: serde_json::Value) -> ProcessRow {
        let mut value = json!({
            "pid": pid,
            "createTime": pid as i64 * 100,
            "name": path.rsplit('\\').next().unwrap_or(path),
            "path": path,
            "instanceKey": format!("{pid}:{}", pid as i64 * 100),
            "appWindow": true,
        });
        for (k, v) in extra.as_object().unwrap() {
            value[k] = v.clone();
        }
        serde_json::from_value(value).unwrap()
    }

    fn base_snapshot(timestamp: i64) -> Snapshot {
        Snapshot {
            timestamp,
            process_network: true,
            hardware: Hardware {
                disks: vec![
                    DiskStats {
                        info: serde_json::from_value::<DiskInfo>(json!({
                            "index": 0,
                            "model": "NVMe A",
                            "volumes": ["C:"]
                        }))
                        .unwrap()
                        .into(),
                        ..Default::default()
                    },
                    DiskStats {
                        info: serde_json::from_value::<DiskInfo>(json!({
                            "index": 1,
                            "model": "NVMe B",
                            "volumes": ["D:"]
                        }))
                        .unwrap()
                        .into(),
                        ..Default::default()
                    },
                ],
                nics: vec![NicStats {
                    info: serde_json::from_value::<NicInfo>(json!({
                        "id": "eth0",
                        "name": "Ethernet",
                        "description": "Intel 2.5G"
                    }))
                    .unwrap()
                    .into(),
                    ..Default::default()
                }],
                gpus: vec![
                    GpuStats {
                        info: serde_json::from_value::<GpuInfo>(json!({
                            "id": "1",
                            "name": "GPU Alpha"
                        }))
                        .unwrap()
                        .into(),
                        ..Default::default()
                    },
                    GpuStats {
                        info: serde_json::from_value::<GpuInfo>(json!({
                            "id": "2",
                            "name": "GPU Beta"
                        }))
                        .unwrap()
                        .into(),
                        ..Default::default()
                    },
                ],
                npus: vec![NpuStats {
                    id: "10".into(),
                    name: "Neural Engine".into(),
                    util: Some(25.0),
                    ..Default::default()
                }],
                ..Default::default()
            },
            processes: vec![
                proc_row(
                    100,
                    r"C:\Apps\alpha.exe",
                    json!({
                        "cpu": 40.0,
                        "privateWs": 512_000_000,
                        "diskRead": 20_000,
                        "diskWrite": 5_000,
                        "netReceived": 100_000,
                        "netSent": 20_000,
                        "gpuDedicated": 2_000_000_000u64,
                        "gpu": 70.0,
                        "gpuEngine": "GPU 0 - 3D",
                        "gpuEngines": [
                            {"id": "1:0:0", "name": "GPU 0 - 3D", "util": 70.0},
                            {"id": "2:0:0", "name": "GPU 1 - Copy", "util": 10.0}
                        ],
                        "npu": {
                            "util": 25.0,
                            "engine": "NPU 0 - Compute",
                            "engines": [
                                {"id": "10:0:0", "name": "NPU 0 - Compute", "util": 25.0}
                            ]
                        }
                    }),
                ),
                proc_row(
                    200,
                    r"C:\Apps\beta.exe",
                    json!({
                        "cpu": 15.0,
                        "privateWs": 1_024_000_000,
                        "diskRead": 1_000,
                        "diskWrite": 50_000,
                        "netReceived": 5_000,
                        "netSent": 50_000,
                        "gpuDedicated": 4_000_000_000u64,
                        "gpu": 90.0,
                        "gpuEngine": "GPU 1 - 3D",
                        "gpuEngines": [
                            {"id": "2:0:0", "name": "GPU 1 - 3D", "util": 90.0}
                        ]
                    }),
                ),
            ],
            ..Default::default()
        }
    }

    #[test]
    fn ring_buffer_caps_at_max_samples() {
        let mut history = UnitHistory::new();
        for i in 0..100i64 {
            history.push(&base_snapshot(1_000 + i * 1_000));
        }
        let samples = history.samples(&PerformanceUnit::Cpu).unwrap();
        assert_eq!(samples.len(), MAX_SAMPLES);
        assert_eq!(samples.front().unwrap().timestamp, 35_000);
        assert_eq!(samples.back().unwrap().timestamp, 100_000);
    }

    #[test]
    fn unplugged_devices_are_pruned() {
        let mut history = UnitHistory::new();
        let snap1 = base_snapshot(1_000);
        let disk1_key = monitor_projection::disk_key(&snap1.hardware.disks[1].info);
        let nic_key = monitor_projection::nic_key(&snap1.hardware.nics[0].info);
        let gpu1_key = monitor_projection::gpu_key(&snap1.hardware.gpus[1].info);
        let npu_key = monitor_projection::npu_key(&snap1.hardware.npus[0]);
        history.push(&snap1);

        assert!(
            history
                .latest(&PerformanceUnit::Disk(disk1_key.clone()))
                .is_some()
        );
        assert!(
            history
                .latest(&PerformanceUnit::Network(nic_key.clone()))
                .is_some()
        );
        assert!(
            history
                .latest(&PerformanceUnit::GpuCompute(gpu1_key.clone()))
                .is_some()
        );
        assert!(
            history
                .latest(&PerformanceUnit::GpuMemory(gpu1_key.clone()))
                .is_some()
        );
        assert!(
            history
                .latest(&PerformanceUnit::Npu(npu_key.clone()))
                .is_some()
        );

        let mut snap2 = base_snapshot(2_000);
        snap2.hardware.disks.remove(1);
        snap2.hardware.nics.clear();
        snap2.hardware.gpus.remove(1);
        snap2.hardware.npus.clear();
        history.push(&snap2);

        assert!(history.latest(&PerformanceUnit::Disk(disk1_key)).is_none());
        assert!(history.latest(&PerformanceUnit::Network(nic_key)).is_none());
        assert!(
            history
                .latest(&PerformanceUnit::GpuCompute(gpu1_key.clone()))
                .is_none()
        );
        assert!(
            history
                .latest(&PerformanceUnit::GpuMemory(gpu1_key))
                .is_none()
        );
        assert!(history.latest(&PerformanceUnit::Npu(npu_key)).is_none());
        assert!(history.latest(&PerformanceUnit::Cpu).is_some());
        assert!(history.latest(&PerformanceUnit::Memory).is_some());
    }

    #[test]
    fn per_unit_attribution_isolates_gpu_compute_and_vram() {
        let mut history = UnitHistory::new();
        let snap = base_snapshot(5_000);
        let gpu0_key = monitor_projection::gpu_key(&snap.hardware.gpus[0].info);
        let gpu1_key = monitor_projection::gpu_key(&snap.hardware.gpus[1].info);
        let npu_key = monitor_projection::npu_key(&snap.hardware.npus[0]);
        let disk0_key = monitor_projection::disk_key(&snap.hardware.disks[0].info);
        let disk1_key = monitor_projection::disk_key(&snap.hardware.disks[1].info);
        let nic_key = monitor_projection::nic_key(&snap.hardware.nics[0].info);
        history.push(&snap);

        // CPU: alpha (40%) before beta (15%)
        let cpu = history.latest(&PerformanceUnit::Cpu).unwrap();
        assert_eq!(cpu.busiest.apps[0].pid, 100);
        assert_eq!(cpu.busiest.apps[1].pid, 200);

        // Memory: beta (1 GB) before alpha (512 MB)
        let mem = history.latest(&PerformanceUnit::Memory).unwrap();
        assert_eq!(mem.busiest.apps[0].pid, 200);
        assert_eq!(mem.busiest.apps[1].pid, 100);

        // GPU 0 compute: only alpha uses GPU 0
        let gpu0 = history
            .latest(&PerformanceUnit::GpuCompute(gpu0_key.clone()))
            .unwrap();
        assert_eq!(gpu0.busiest.apps.len(), 1);
        assert_eq!(gpu0.busiest.apps[0].pid, 100);
        assert_eq!(gpu0.busiest.apps[0].figures[0], 70.0);

        // GPU 1 compute: beta (90%) before alpha (10%)
        let gpu1 = history
            .latest(&PerformanceUnit::GpuCompute(gpu1_key))
            .unwrap();
        assert_eq!(gpu1.busiest.apps[0].pid, 200);
        assert_eq!(gpu1.busiest.apps[1].pid, 100);

        // GPU dedicated memory: beta (4 GB) before alpha (2 GB)
        let vram = history
            .latest(&PerformanceUnit::GpuMemory(gpu0_key))
            .unwrap();
        assert!(vram.busiest.memory);
        assert_eq!(vram.busiest.apps[0].pid, 200);
        assert_eq!(vram.busiest.apps[1].pid, 100);

        // NPU: alpha only
        let npu = history.latest(&PerformanceUnit::Npu(npu_key)).unwrap();
        assert_eq!(npu.busiest.apps.len(), 1);
        assert_eq!(npu.busiest.apps[0].pid, 100);

        // Disk & Network share Arc across same-type devices
        let d0 = history.latest(&PerformanceUnit::Disk(disk0_key)).unwrap();
        let d1 = history.latest(&PerformanceUnit::Disk(disk1_key)).unwrap();
        assert!(Arc::ptr_eq(&d0.busiest, &d1.busiest));
        assert_eq!(d0.busiest.apps[0].pid, 200); // 51k vs 25k

        let net = history.latest(&PerformanceUnit::Network(nic_key)).unwrap();
        assert_eq!(net.busiest.apps[0].pid, 100); // 120k vs 55k
    }

    #[test]
    fn nearest_snaps_accurately() {
        let mut history = UnitHistory::new();
        assert!(history.nearest(&PerformanceUnit::Cpu, 1_000.0).is_none());

        history.push(&base_snapshot(1_000));
        assert_eq!(
            history
                .nearest(&PerformanceUnit::Cpu, 500.0)
                .unwrap()
                .timestamp,
            1_000
        );
        assert_eq!(
            history
                .nearest(&PerformanceUnit::Cpu, 9_000.0)
                .unwrap()
                .timestamp,
            1_000
        );

        history.push(&base_snapshot(2_000));
        history.push(&base_snapshot(4_000));

        assert_eq!(
            history
                .nearest(&PerformanceUnit::Cpu, 0.0)
                .unwrap()
                .timestamp,
            1_000
        );
        assert_eq!(
            history
                .nearest(&PerformanceUnit::Cpu, 1_500.0)
                .unwrap()
                .timestamp,
            1_000
        );
        assert_eq!(
            history
                .nearest(&PerformanceUnit::Cpu, 1_600.0)
                .unwrap()
                .timestamp,
            2_000
        );
        assert_eq!(
            history
                .nearest(&PerformanceUnit::Cpu, 2_000.0)
                .unwrap()
                .timestamp,
            2_000
        );
        assert_eq!(
            history
                .nearest(&PerformanceUnit::Cpu, 3_500.0)
                .unwrap()
                .timestamp,
            4_000
        );
        assert_eq!(
            history
                .nearest(&PerformanceUnit::Cpu, 99_999.0)
                .unwrap()
                .timestamp,
            4_000
        );
    }

    #[test]
    fn step_navigates_and_clamps_bounds() {
        let mut history = UnitHistory::new();
        assert!(history.step(&PerformanceUnit::Cpu, None, -1).is_none());

        for ts in [1_000, 2_000, 3_000] {
            history.push(&base_snapshot(ts));
        }

        assert_eq!(
            history
                .step(&PerformanceUnit::Cpu, None, -1)
                .unwrap()
                .timestamp,
            2_000
        );
        assert_eq!(
            history
                .step(&PerformanceUnit::Cpu, None, 1)
                .unwrap()
                .timestamp,
            3_000
        );
        assert_eq!(
            history
                .step(&PerformanceUnit::Cpu, Some(2_000), -1)
                .unwrap()
                .timestamp,
            1_000
        );
        assert_eq!(
            history
                .step(&PerformanceUnit::Cpu, Some(1_000), -1)
                .unwrap()
                .timestamp,
            1_000
        );
        assert_eq!(
            history
                .step(&PerformanceUnit::Cpu, Some(2_000), 1)
                .unwrap()
                .timestamp,
            3_000
        );
        assert_eq!(
            history
                .step(&PerformanceUnit::Cpu, Some(3_000), 1)
                .unwrap()
                .timestamp,
            3_000
        );
    }

    #[test]
    fn live_app_state_handles_active_suspended_frozen_exited_and_critical() {
        let mut snap = base_snapshot(1_000);
        snap.processes
            .push(proc_row(4, "System", json!({"cpu": 2.0})));
        snap.processes.push(proc_row(
            300,
            r"C:\Apps\paused.exe",
            json!({"cpu": 1.0, "suspended": true}),
        ));
        snap.processes.push(proc_row(
            400,
            r"C:\Apps\frozen.exe",
            json!({"cpu": 1.0, "frozen": true}),
        ));

        let keys = model::AppKeys::of(&snap.processes);
        let make_app = |pid: u32, create_time: i64, key: &str| App {
            key: key.to_owned(),
            name: format!("app-{pid}"),
            count: 1,
            ready: create_time >= 0,
            engine: None,
            figures: [1.0, 0.0],
            share: 1.0,
            pid,
            create_time: ProcessBirthMs(create_time),
            icon: None,
            icon_source: crate::process_icon::Source::default(),
            path: None,
        };

        // Active normal process
        let idx_alpha = snap.processes.iter().position(|p| p.pid == 100).unwrap();
        let alpha = make_app(100, 10_000, keys.get(idx_alpha));
        let st = live_app_state(&snap, &alpha, None);
        assert_eq!(st.status, LiveAppStatus::Active);
        assert_eq!(st.inspect_target, Some((100, 10_000)));
        assert!(st.can_end && st.can_suspend && !st.can_resume);

        // Critical System process (PID 4)
        let idx_sys = snap.processes.iter().position(|p| p.pid == 4).unwrap();
        let sys = make_app(4, 400, keys.get(idx_sys));
        let st = live_app_state(&snap, &sys, None);
        assert!(!st.can_end && !st.can_suspend && !st.can_resume);

        // Suspended process
        let idx_paused = snap.processes.iter().position(|p| p.pid == 300).unwrap();
        let paused = make_app(300, 30_000, keys.get(idx_paused));
        let st = live_app_state(&snap, &paused, None);
        assert_eq!(st.status, LiveAppStatus::Suspended);
        assert!(st.can_end && !st.can_suspend && st.can_resume);

        // Windows-frozen packaged app
        let idx_frozen = snap.processes.iter().position(|p| p.pid == 400).unwrap();
        let frozen = make_app(400, 40_000, keys.get(idx_frozen));
        let st = live_app_state(&snap, &frozen, None);
        assert_eq!(st.status, LiveAppStatus::Suspended);
        assert!(st.can_end && !st.can_suspend && !st.can_resume);

        // Exited process
        let gone = make_app(999, 99_900, "g:tree:999:99900");
        let st = live_app_state(&snap, &gone, None);
        assert_eq!(st.status, LiveAppStatus::Exited);
        assert_eq!(st.inspect_target, None);
        assert!(!st.can_end && !st.can_suspend && !st.can_resume);
    }

    #[test]
    fn duplicate_timestamps_are_skipped_and_rollback_resets() {
        let mut history = UnitHistory::new();
        history.push(&base_snapshot(1_000));
        history.push(&base_snapshot(2_000));
        history.push(&base_snapshot(2_000));
        history.push(&base_snapshot(3_000));

        let samples = history.samples(&PerformanceUnit::Cpu).unwrap();
        assert_eq!(
            samples.iter().map(|s| s.timestamp).collect::<Vec<_>>(),
            vec![1_000, 2_000, 3_000]
        );
        assert_eq!(
            history
                .step(&PerformanceUnit::Cpu, Some(2_000), 1)
                .unwrap()
                .timestamp,
            3_000
        );

        // Clock rollback clears history and stores the new post-rollback sample.
        history.push(&base_snapshot(1_500));
        let samples = history.samples(&PerformanceUnit::Cpu).unwrap();
        assert_eq!(
            samples.iter().map(|s| s.timestamp).collect::<Vec<_>>(),
            vec![1_500]
        );
        assert_eq!(
            history
                .nearest(&PerformanceUnit::Cpu, 1_500.0)
                .unwrap()
                .timestamp,
            1_500
        );
    }

    #[test]
    fn restarted_packaged_app_does_not_match_and_surviving_member_is_kept() {
        let make_pkg_snap = |timestamp: i64, pids: &[(u32, i64)]| {
            let mut snap = base_snapshot(timestamp);
            snap.processes = pids
                .iter()
                .map(|&(pid, birth)| {
                    proc_row(
                        pid,
                        r"C:\Program Files\WindowsApps\Example_1.0\app.exe",
                        json!({
                            "createTime": birth,
                            "instanceKey": format!("{pid}:{birth}"),
                            "appId": "Example.Package!App",
                            "cpu": 30.0
                        }),
                    )
                })
                .collect();
            snap
        };

        let sample_snap = make_pkg_snap(1_000, &[(500, 50_000), (501, 50_100)]);
        let mut history = UnitHistory::new();
        history.push(&sample_snap);
        let sample = history.latest(&PerformanceUnit::Cpu).unwrap();
        let app = &sample.busiest.apps[0];
        let ids = sample.member_identities.get(&app.key).map(Vec::as_slice);
        assert_eq!(ids.unwrap().len(), 2);

        // Wholly restarted packaged app shares AUMID key but has brand-new PIDs/birth times.
        let restarted = make_pkg_snap(2_000, &[(800, 80_000), (801, 80_100)]);
        let st_restarted = live_app_state(&restarted, app, ids);
        assert_eq!(st_restarted.status, LiveAppStatus::Exited);
        assert_eq!(st_restarted.inspect_target, None);
        assert!(!st_restarted.can_end && !st_restarted.can_suspend);

        // Representative exited while the second original member survived (plus a new replacement).
        let surviving = make_pkg_snap(2_000, &[(501, 50_100), (900, 90_000)]);
        let st_surviving = live_app_state(&surviving, app, ids);
        assert_eq!(st_surviving.status, LiveAppStatus::Active);
        assert_eq!(
            st_surviving
                .members
                .iter()
                .map(|p| p.pid)
                .collect::<Vec<_>>(),
            vec![501]
        );
        assert_eq!(st_surviving.inspect_target, Some((501, 50_100)));
        assert!(st_surviving.can_end && st_surviving.can_suspend);
    }

    #[test]
    fn gpu_engine_attribution_isolates_engines_and_prunes() {
        let mut history = UnitHistory::new();
        let mut snap = base_snapshot(10_000);
        // Give GPU 0 engines ["3D", "Copy"] and let alpha use 3D (70%) while beta uses Copy (45%).
        snap.hardware.gpus[0].info = serde_json::from_value::<GpuInfo>(json!({
            "id": "1",
            "name": "GPU Alpha",
            "engines": ["3D", "Copy"]
        }))
        .unwrap()
        .into();
        snap.processes[1].gpu_engines.push(
            serde_json::from_value(json!({
                "id": "1:0:1",
                "name": "GPU 0 - Copy",
                "util": 45.0
            }))
            .unwrap(),
        );
        let gpu0_key = monitor_projection::gpu_key(&snap.hardware.gpus[0].info);
        history.push(&snap);

        let unit_3d = PerformanceUnit::GpuEngine(gpu0_key.clone(), "3D".into());
        let unit_copy = PerformanceUnit::GpuEngine(gpu0_key.clone(), "Copy".into());
        assert_eq!(unit_3d.key_string(), format!("{gpu0_key}:engine:3D"));
        assert_eq!(unit_copy.device(), Device::Gpu);

        let sample_3d = history.latest(&unit_3d).unwrap();
        assert_eq!(sample_3d.busiest.apps.len(), 1);
        assert_eq!(sample_3d.busiest.apps[0].pid, 100);
        assert_eq!(sample_3d.busiest.apps[0].figures[0], 70.0);

        let sample_copy = history.latest(&unit_copy).unwrap();
        assert_eq!(sample_copy.busiest.apps.len(), 1);
        assert_eq!(sample_copy.busiest.apps[0].pid, 200);
        assert_eq!(sample_copy.busiest.apps[0].figures[0], 45.0);

        // Removing GPU 0 prunes its engine histories.
        let mut snap2 = base_snapshot(11_000);
        snap2.hardware.gpus.remove(0);
        history.push(&snap2);
        assert!(history.latest(&unit_3d).is_none());
        assert!(history.latest(&unit_copy).is_none());
    }

    #[test]
    fn filter_apps_matches_name_pid_engine_and_path() {
        let make = |pid: u32, name: &str, engine: Option<&str>, path: Option<&str>| App {
            key: format!("g:{pid}"),
            name: name.into(),
            count: 1,
            ready: true,
            engine: engine.map(str::to_owned),
            figures: [10.0, 0.0],
            share: 1.0,
            pid,
            create_time: ProcessBirthMs(100),
            icon: None,
            icon_source: crate::process_icon::Source::default(),
            path: path.map(Arc::from),
        };
        let apps = vec![
            make(1042, "Blender", Some("3D"), Some(r"C:\Tools\blender.exe")),
            make(
                2088,
                "Chrome",
                Some("Video Decode"),
                Some(r"C:\Program Files\chrome.exe"),
            ),
            make(3000, "Notepad", None, Some(r"C:\Windows\notepad.exe")),
        ];

        assert_eq!(filter_apps(&apps, "").len(), 3);
        assert_eq!(filter_apps(&apps, "   ").len(), 3);
        assert_eq!(filter_apps(&apps, "BLENDER")[0].pid, 1042);
        assert_eq!(filter_apps(&apps, "2088")[0].name, "Chrome");
        assert_eq!(filter_apps(&apps, "video decode")[0].pid, 2088);
        assert_eq!(filter_apps(&apps, "windows\\note")[0].pid, 3000);
        assert!(filter_apps(&apps, "nonexistent").is_empty());
    }
}
