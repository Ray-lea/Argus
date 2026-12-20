//! Per-hardware self-check for the hardware center: one entry per physical
//! device (processor, memory, each memory module, each disk, each GPU, each
//! network adapter, each battery, and the board/sensor supervisor) carrying
//! the readings that device actually reports, a health status, the
//! interactive tests it supports, and a sanitized text export. Pure logic:
//! reads the snapshot and held disk details only, never GPUI or Win32.

use crate::hardware_check::CheckStatus;
use crate::hardware_check::rules::{
    CPU_FAULT_TEMP_C, CPU_WARN_TEMP_C, DISK_FAULT_TEMP_MARGIN_C, DISK_WARN_TEMP_C,
    GPU_FAULT_TEMP_C, GPU_WARN_TEMP_C, MEMORY_FAULT_RATIO, MEMORY_WARN_RATIO,
};
use crate::hardware_scene::{PartId, PartStatus};
use crate::units::{ByteUnit, ByteUnitExt as _, link_speed, link_speed_per_direction};
use argus_core::Snapshot;
use argus_core::hardware::disk_details::{DiskCounter, DiskDetails};
use argus_core::hardware::{
    BatteryStats, BoardMetric, BoardMetricKind, CpuLimitReason, CpuSensors, DiskStats, GpuStats,
    MemorySensors, NicStats, SensorState,
};
use argus_core::hardware_test::HardwareTestKind;
use std::collections::HashMap;
use std::fmt::Display;

/// The kind of hardware an audit entry describes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HardwareAuditKind {
    Cpu,
    Memory,
    MemoryModule,
    Disk,
    Gpu,
    Nic,
    Battery,
    Board,
}

impl HardwareAuditKind {
    pub const fn key(self) -> &'static str {
        match self {
            Self::Cpu => "cpu",
            Self::Memory => "memory",
            Self::MemoryModule => "memoryModule",
            Self::Disk => "disk",
            Self::Gpu => "gpu",
            Self::Nic => "nic",
            Self::Battery => "battery",
            Self::Board => "board",
        }
    }
}

/// One labeled reading of a hardware audit entry.
#[derive(Clone, Debug, PartialEq)]
pub struct AuditFact {
    pub label_key: &'static str,
    pub label_params: Vec<(&'static str, String)>,
    pub value: String,
}

impl AuditFact {
    pub fn label(&self) -> String {
        if self.label_params.is_empty() {
            argus_core::i18n::text(self.label_key)
        } else {
            let args: Vec<(&str, &dyn Display)> = self
                .label_params
                .iter()
                .map(|(name, value)| (*name, value as &dyn Display))
                .collect();
            argus_core::i18n::format(self.label_key, &args)
        }
    }
}

/// One hardware component's self-check entry.
#[derive(Clone, Debug, PartialEq)]
pub struct HardwareAuditItem {
    /// Stable id: `cpu`, `memory`, `ram0`, `disk0`, `gpu0`, `nic0`, `battery0`, `board`.
    pub id: String,
    pub kind: HardwareAuditKind,
    /// Position or device index used for fallback titles and matching the scene.
    pub index: u32,
    /// Device-provided name or firmware locator; None falls back to a localized kind title.
    pub name: Option<String>,
    pub status: CheckStatus,
    pub facts: Vec<AuditFact>,
    /// Interactive tests this component supports.
    pub tests: Vec<HardwareTestKind>,
    /// Scene part this component maps to, for status overrides.
    pub related_part: Option<PartId>,
}

impl HardwareAuditItem {
    /// The title shown in the interface: the device's own name when it has one.
    pub fn title(&self) -> String {
        if let Some(name) = self.name.as_deref()
            && !name.trim().is_empty()
        {
            return name.trim().to_owned();
        }
        self.kind_title()
    }

    /// The localized kind title, without device-provided names, safe for a
    /// report pasted into a public issue.
    pub fn kind_title(&self) -> String {
        match self.kind {
            HardwareAuditKind::Cpu => argus_core::i18n::text("hardware.part.cpu"),
            HardwareAuditKind::Memory => argus_core::i18n::text("hardware.part.memory"),
            HardwareAuditKind::MemoryModule => {
                indexed_text("performance.memory.slot", "index", self.index + 1)
            }
            HardwareAuditKind::Disk => {
                indexed_text("performance.disk.title", "index", self.index + 1)
            }
            HardwareAuditKind::Gpu => argus_core::i18n::text("hardware.part.gpu"),
            HardwareAuditKind::Nic => argus_core::i18n::text("hardware.part.nic"),
            HardwareAuditKind::Battery => {
                indexed_text("performance.battery.titleNumbered", "id", self.index + 1)
            }
            HardwareAuditKind::Board => argus_core::i18n::text("hardware.part.board"),
        }
    }

    /// The key an interactive test's answer is held under.
    pub fn test_key(&self, test: HardwareTestKind) -> String {
        format!("{}:{}", self.id, test.key())
    }

    /// Disks can read their SMART / NVMe health details on demand.
    pub fn supports_health_read(&self) -> bool {
        self.kind == HardwareAuditKind::Disk
    }
}

/// Counts over an audit report's entries.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AuditCounts {
    pub total: usize,
    pub pass: usize,
    pub warn: usize,
    pub fail: usize,
    pub skipped: usize,
}

/// Every audited component, in display order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HardwareAuditReport {
    pub items: Vec<HardwareAuditItem>,
}

impl HardwareAuditReport {
    pub fn counts(&self) -> AuditCounts {
        let mut counts = AuditCounts {
            total: self.items.len(),
            ..AuditCounts::default()
        };
        for item in &self.items {
            match item.status {
                CheckStatus::Pass => counts.pass += 1,
                CheckStatus::Warn => counts.warn += 1,
                CheckStatus::Fail => counts.fail += 1,
                CheckStatus::Skipped => counts.skipped += 1,
                CheckStatus::Pending | CheckStatus::Running => counts.skipped += 1,
            }
        }
        counts
    }

    pub fn item(&self, id: &str) -> Option<&HardwareAuditItem> {
        self.items.iter().find(|item| item.id == id)
    }

    /// Problem statuses the 3D scene applies, part by part.
    pub fn part_overrides(&self) -> Vec<(PartId, PartStatus)> {
        self.items
            .iter()
            .filter_map(|item| {
                let part = item.related_part?;
                Some((part, item.status.part_status()?))
            })
            .collect()
    }

    /// A sanitized localized text report: generic component titles, statuses
    /// and numeric readings only — no device names, models, locators,
    /// addresses, serial numbers, volumes or paths.
    pub fn to_text(&self) -> String {
        let mut out = String::new();
        for item in &self.items {
            let facts: Vec<String> = item
                .facts
                .iter()
                .filter(|fact| !is_private_fact(fact.label_key))
                .map(|fact| format!("{} {}", fact.label(), fact.value))
                .collect();
            out.push_str(&format!(
                "[{}] {}: {}\n",
                argus_core::i18n::text(item.status.key()),
                item.kind_title(),
                facts.join("; "),
            ));
        }
        out
    }
}

/// The privileged service state the board entry reports.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ServiceAudit {
    pub known: bool,
    pub installed: bool,
    pub connected: bool,
}

/// Facts carrying device-provided identifiers (vendor names, board sensor
/// chips, volume letters) are shown in the interface but left out of the
/// copied report.
fn is_private_fact(label_key: &str) -> bool {
    matches!(
        label_key,
        "performance.battery.manufacturer"
            | "performance.cpu.boardSensor"
            | "performance.disk.volumes"
    )
}

/// Builds the per-hardware audit from a live snapshot and any disk details
/// the interface holds. The disk speed test is offered only for the disk
/// that holds the system temporary directory.
pub fn build(
    snapshot: &Snapshot,
    disk_details: &HashMap<u64, DiskDetails>,
    service: ServiceAudit,
) -> HardwareAuditReport {
    let temp_drive = temp_drive_letter();
    build_with_temp_drive(snapshot, disk_details, service, temp_drive.as_deref())
}

/// The drive letter of the system temporary directory (e.g. `C:`), when it
/// has one; the disk speed test writes its temporary file there.
pub fn temp_drive_letter() -> Option<String> {
    let path = std::env::temp_dir();
    let text = path.to_string_lossy();
    let trimmed = text.strip_prefix(r"\\?\").unwrap_or(&text);
    let drive = trimmed.get(0..2)?;
    let bytes = drive.as_bytes();
    (bytes.len() == 2
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && trimmed.as_bytes().get(2) == Some(&b'\\'))
    .then(|| drive.to_ascii_uppercase())
}

fn build_with_temp_drive(
    snapshot: &Snapshot,
    disk_details: &HashMap<u64, DiskDetails>,
    service: ServiceAudit,
    temp_drive: Option<&str>,
) -> HardwareAuditReport {
    let hardware = &snapshot.hardware;
    let mut items = Vec::new();
    items.push(cpu_item(snapshot));
    items.extend(memory_items(snapshot));
    for (position, disk) in hardware.disks.iter().enumerate() {
        items.push(disk_item(
            disk,
            position,
            disk_details.get(&u64::from(disk.info.index)),
            temp_drive,
        ));
    }
    for (position, gpu) in hardware.gpus.iter().enumerate() {
        items.push(gpu_item(gpu, position));
    }
    let mut nics: Vec<&NicStats> = hardware
        .nics
        .iter()
        .filter(|nic| nic.info.kind != "virtual")
        .collect();
    if nics.is_empty() {
        nics = hardware.nics.iter().collect();
    }
    for (position, nic) in nics.iter().enumerate() {
        items.push(nic_item(nic, position));
    }
    for (position, battery) in hardware.batteries.iter().enumerate() {
        items.push(battery_item(battery, position));
    }
    items.push(board_item(snapshot, service));
    HardwareAuditReport { items }
}

// ---------------------------------------------------------------------------
// Shared helpers

fn fact(label_key: &'static str, value: impl Into<String>) -> AuditFact {
    AuditFact {
        label_key,
        label_params: Vec::new(),
        value: value.into(),
    }
}

fn fact_with(
    label_key: &'static str,
    params: &[(&'static str, String)],
    value: impl Into<String>,
) -> AuditFact {
    AuditFact {
        label_key,
        label_params: params.to_vec(),
        value: value.into(),
    }
}

fn indexed_text(key: &'static str, name: &'static str, value: u32) -> String {
    argus_core::i18n::format(key, &[(name, &value)])
}

fn valid_temp(value: f32) -> Option<f32> {
    (value.is_finite() && (0.0..=150.0).contains(&value)).then_some(value)
}

fn temp_text(value: f32) -> String {
    format!("{:.0} °C", value)
}

fn ghz(mhz: f32) -> String {
    format!("{:.2} GHz", mhz / 1000.0)
}

fn bytes_memory(bytes: u64) -> String {
    ByteUnit::current().memory(bytes as f64)
}

fn bytes_capacity(bytes: u64) -> String {
    ByteUnit::current().capacity(bytes as f64)
}

fn rate_text(bytes_per_second: f64) -> String {
    ByteUnit::current().rate(bytes_per_second.max(0.0))
}

fn yes_no(value: bool) -> String {
    argus_core::i18n::text(if value {
        "hardware.deviceDetail.yes"
    } else {
        "hardware.deviceDetail.no"
    })
}

fn severity(status: CheckStatus) -> u8 {
    match status {
        CheckStatus::Pending | CheckStatus::Running => 0,
        CheckStatus::Skipped => 1,
        CheckStatus::Pass => 2,
        CheckStatus::Warn => 3,
        CheckStatus::Fail => 4,
    }
}

fn worse(first: CheckStatus, second: CheckStatus) -> CheckStatus {
    if severity(second) > severity(first) {
        second
    } else {
        first
    }
}

fn sensor_state_text(state: SensorState) -> String {
    let key = format!("performance.cpu.sensorState.{}", state.as_str());
    argus_core::i18n::text(&key)
}

fn disk_status_text(status: CheckStatus) -> String {
    let key = match status {
        CheckStatus::Pass => "performance.disk.status.good",
        CheckStatus::Warn => "performance.disk.status.caution",
        CheckStatus::Fail => "performance.disk.status.bad",
        _ => "performance.disk.status.unknown",
    };
    argus_core::i18n::text(key)
}

fn life_left_text(percent: u8) -> String {
    argus_core::i18n::format("performance.disk.lifeLeft", &[("percent", &percent)])
}

fn counter_u64(counter: &DiskCounter) -> u64 {
    counter.0.min(u128::from(u64::MAX)) as u64
}

fn hours_text(counter: &DiskCounter) -> String {
    format!(
        "{} {}",
        counter_u64(counter),
        argus_core::i18n::text("performance.disk.unit.hours")
    )
}

// ---------------------------------------------------------------------------
// CPU

fn cpu_active_limits(sensors: &CpuSensors) -> Vec<String> {
    let mut names = Vec::new();
    for limit in sensors
        .limits
        .iter()
        .chain(sensors.cores.iter().flat_map(|core| core.limits.iter()))
    {
        if limit.active {
            let key = format!("performance.cpu.limits.{}", limit.reason.as_str());
            let name = argus_core::i18n::text(&key);
            if !names.contains(&name) {
                names.push(name);
            }
        }
    }
    names
}

fn cpu_status(sensors: Option<&CpuSensors>, present: bool) -> CheckStatus {
    let temp = sensors
        .and_then(CpuSensors::history_celsius)
        .and_then(valid_temp);
    let throttling = sensors.is_some_and(|sensors| {
        sensors.thermal_throttling == Some(true)
            || sensors
                .cores
                .iter()
                .any(|core| core.thermal_throttling == Some(true))
    });
    let thermal_limit = sensors.is_some_and(|sensors| {
        sensors
            .limits
            .iter()
            .chain(sensors.cores.iter().flat_map(|core| core.limits.iter()))
            .any(|limit| {
                limit.active
                    && matches!(
                        limit.reason,
                        CpuLimitReason::Thermal
                            | CpuLimitReason::CriticalTemperature
                            | CpuLimitReason::Prochot
                    )
            })
    });
    if temp.is_some_and(|value| value >= CPU_FAULT_TEMP_C) {
        CheckStatus::Fail
    } else if temp.is_some_and(|value| value >= CPU_WARN_TEMP_C) || throttling || thermal_limit {
        CheckStatus::Warn
    } else if present || temp.is_some() || sensors.is_some() {
        CheckStatus::Pass
    } else {
        CheckStatus::Skipped
    }
}

fn cpu_item(snapshot: &Snapshot) -> HardwareAuditItem {
    let hardware = &snapshot.hardware;
    let cpu = &hardware.cpu;
    let sensors = hardware.cpu_sensors.as_ref();
    let mut facts = Vec::new();
    if cpu.cores > 0 {
        facts.push(fact("performance.cpu.cores", cpu.cores.to_string()));
    }
    if cpu.logical > 0 {
        facts.push(fact(
            "performance.cpu.logicalProcessors",
            cpu.logical.to_string(),
        ));
    }
    if cpu.base_mhz > 0 {
        facts.push(fact("performance.cpu.baseSpeed", ghz(cpu.base_mhz as f32)));
    }
    if let Some(mhz) = hardware.cpu_mhz.filter(|mhz| *mhz > 0) {
        facts.push(fact("performance.cpu.speed", ghz(mhz as f32)));
    }
    if snapshot.system.cpu.is_finite() && (0.0..=100.0).contains(&snapshot.system.cpu) {
        facts.push(fact(
            "performance.cpu.utilization",
            format!("{:.0}%", snapshot.system.cpu),
        ));
    }
    if let Some(temp) = sensors
        .and_then(CpuSensors::history_celsius)
        .and_then(valid_temp)
    {
        facts.push(fact("hardware.audit.fact.temperature", temp_text(temp)));
    }
    if let Some(watts) = hardware
        .power
        .package
        .or_else(|| sensors.and_then(|sensors| sensors.package_watts))
        .filter(|value| value.is_finite() && (0.0..=1000.0).contains(value))
    {
        facts.push(fact(
            "performance.cpu.packagePower",
            format!("{:.1} W", watts),
        ));
    }
    if let Some(volts) = sensors
        .and_then(CpuSensors::history_voltage)
        .filter(|value| value.is_finite() && (0.0..=3.0).contains(value))
    {
        facts.push(fact(
            "performance.cpu.coreVoltage",
            format!("{:.3} V", volts),
        ));
    }
    facts.push(fact(
        "performance.cpu.virtualization",
        if cpu.virtualization {
            argus_core::i18n::text("hardware.audit.enabled")
        } else {
            argus_core::i18n::text("performance.cpu.notEnabled")
        },
    ));
    if let Some(sensors) = sensors {
        facts.push(fact(
            "performance.cpu.driverStatus",
            sensor_state_text(sensors.state),
        ));
        if let Some(throttling) = sensors.thermal_throttling {
            facts.push(fact(
                "performance.cpu.thermalThrottle",
                argus_core::i18n::text(if throttling {
                    "performance.cpu.throttleActive"
                } else {
                    "performance.cpu.throttleInactive"
                }),
            ));
        }
        if sensors.state == SensorState::Ready {
            let active = cpu_active_limits(sensors);
            let value = if active.is_empty() {
                argus_core::i18n::text("performance.cpu.limitsNone")
            } else {
                active.join(", ")
            };
            facts.push(fact("performance.cpu.packageLimits", value));
        }
    }
    let present = !cpu.name.trim().is_empty() || cpu.cores > 0 || cpu.logical > 0;
    let status = cpu_status(sensors, present);
    HardwareAuditItem {
        id: "cpu".into(),
        kind: HardwareAuditKind::Cpu,
        index: 0,
        name: (!cpu.name.trim().is_empty()).then(|| cpu.name.clone()),
        status,
        facts,
        tests: vec![HardwareTestKind::CpuBenchmark],
        related_part: Some(PartId::Cpu(0)),
    }
}

// ---------------------------------------------------------------------------
// Memory

fn memory_status(ratio: Option<f32>, installed: u64) -> CheckStatus {
    match ratio {
        Some(ratio) if ratio >= MEMORY_FAULT_RATIO => CheckStatus::Fail,
        Some(ratio) if ratio >= MEMORY_WARN_RATIO => CheckStatus::Warn,
        Some(_) => CheckStatus::Pass,
        None if installed > 0 => CheckStatus::Pass,
        None => CheckStatus::Skipped,
    }
}

fn memory_items(snapshot: &Snapshot) -> Vec<HardwareAuditItem> {
    let hardware = &snapshot.hardware;
    let memory = &hardware.memory;
    let sensors: Option<&MemorySensors> = hardware.memory_sensors.as_deref();
    let mut items = Vec::new();
    let mut facts = Vec::new();
    if memory.installed > 0 {
        facts.push(fact(
            "performance.memory.installed",
            bytes_memory(memory.installed),
        ));
    }
    if let Some(kind) = memory.kind.as_deref().filter(|kind| !kind.is_empty()) {
        facts.push(fact("performance.memory.type", kind.to_owned()));
    }
    if let Some(speed) = memory.speed.filter(|speed| *speed > 0) {
        facts.push(fact("performance.memory.speed", format!("{} MT/s", speed)));
    }
    if memory.slots_total > 0 {
        facts.push(fact(
            "performance.memory.slotsUsed",
            format!("{} / {}", memory.slots_used, memory.slots_total),
        ));
    }
    let ratio = (snapshot.system.mem_total > 0).then(|| {
        (snapshot.system.mem_used as f32 / snapshot.system.mem_total as f32).clamp(0.0, 1.0)
    });
    if let Some(ratio) = ratio {
        facts.push(fact(
            "performance.memory.inUse",
            format!(
                "{} / {} ({:.0}%)",
                bytes_memory(snapshot.system.mem_used),
                bytes_memory(snapshot.system.mem_total),
                ratio * 100.0
            ),
        ));
    }
    if let Some(hottest) = sensors
        .and_then(MemorySensors::hottest_celsius)
        .and_then(valid_temp)
    {
        facts.push(fact("performance.memory.temperatures", temp_text(hottest)));
    }
    if let Some(timing) = sensors.and_then(|sensors| sensors.timings.first()) {
        facts.push(fact(
            "performance.memory.timings",
            format!(
                "CL {} · tRCD {} · tRP {} · tRAS {}",
                timing.cl, timing.rcd, timing.rp, timing.ras
            ),
        ));
    }
    let status = memory_status(ratio, memory.installed);
    items.push(HardwareAuditItem {
        id: "memory".into(),
        kind: HardwareAuditKind::Memory,
        index: 0,
        name: None,
        status,
        facts,
        tests: vec![HardwareTestKind::MemoryBandwidth],
        related_part: Some(PartId::Ram(0)),
    });

    for (position, slot) in memory.slots.iter().enumerate() {
        if !slot.populated {
            continue;
        }
        let mut facts = Vec::new();
        if let Some(capacity) = slot.capacity.filter(|capacity| *capacity > 0) {
            facts.push(fact("hardware.audit.fact.capacity", bytes_memory(capacity)));
        }
        if let Some(speed) = slot
            .configured_speed
            .or(slot.speed)
            .filter(|speed| *speed > 0)
        {
            facts.push(fact(
                "performance.memory.configured",
                format!("{} MT/s", speed),
            ));
        }
        if let Some(ranks) = slot.ranks.filter(|ranks| *ranks > 0) {
            facts.push(fact("performance.memory.ranks", ranks.to_string()));
        }
        if let (Some(width), Some(total)) = (slot.data_width, slot.total_width)
            && total > 0
        {
            facts.push(fact(
                "performance.memory.widths",
                format!("{} / {}", width, total),
            ));
        }
        if let Some(mv) = slot.configured_mv.filter(|mv| *mv > 0) {
            facts.push(fact(
                "performance.memory.voltage",
                format!("{:.2} V", mv as f32 / 1000.0),
            ));
        }
        items.push(HardwareAuditItem {
            id: format!("ram{position}"),
            kind: HardwareAuditKind::MemoryModule,
            index: position as u32,
            name: slot
                .locator
                .as_deref()
                .filter(|locator| !locator.trim().is_empty())
                .map(str::to_owned),
            status: CheckStatus::Pass,
            facts,
            tests: Vec::new(),
            related_part: (position < 4).then_some(PartId::Ram(position as u8)),
        });
    }
    items
}

// ---------------------------------------------------------------------------
// Disks

fn disk_bus_text(bus: &str) -> Option<String> {
    match bus {
        "" => None,
        "nvme" => Some("NVMe".into()),
        "sata" => Some("SATA".into()),
        "ata" => Some("ATA".into()),
        "usb" => Some("USB".into()),
        "sd" => Some("SD".into()),
        "mmc" => Some("eMMC".into()),
        "raid" => Some("RAID".into()),
        "sas" => Some("SAS".into()),
        "virtual" => Some(argus_core::i18n::text("performance.disk.bus.virtual")),
        other => Some(other.to_ascii_uppercase()),
    }
}

fn disk_health_status(disk: &DiskStats) -> CheckStatus {
    let Some(value) = disk.temperature.and_then(valid_temp) else {
        return CheckStatus::Pass;
    };
    let warn = disk
        .temperature_warning
        .filter(|limit| *limit > 0.0)
        .unwrap_or(DISK_WARN_TEMP_C);
    if value >= warn + DISK_FAULT_TEMP_MARGIN_C {
        CheckStatus::Fail
    } else if value >= warn {
        CheckStatus::Warn
    } else {
        CheckStatus::Pass
    }
}

fn nvme_facts(
    health: &argus_core::hardware::disk_details::NvmeHealth,
) -> (CheckStatus, Vec<AuditFact>) {
    let status = if health.critical_warning != 0 {
        CheckStatus::Fail
    } else if health.remaining_life_percent <= 10 || health.media_errors.0 > 0 {
        CheckStatus::Warn
    } else {
        CheckStatus::Pass
    };
    let mut facts = vec![
        fact(
            "performance.disk.health",
            format!(
                "{} · {}",
                disk_status_text(status),
                life_left_text(health.remaining_life_percent)
            ),
        ),
        fact(
            "performance.disk.attribute.percentageUsed",
            format!("{}%", health.percentage_used),
        ),
        fact(
            "performance.disk.powerOnHours",
            hours_text(&health.power_on_hours),
        ),
        fact(
            "performance.disk.powerCycles",
            counter_u64(&health.power_cycles).to_string(),
        ),
        fact(
            "performance.disk.unsafeShutdowns",
            counter_u64(&health.unsafe_shutdowns).to_string(),
        ),
        fact(
            "performance.disk.mediaErrors",
            counter_u64(&health.media_errors).to_string(),
        ),
    ];
    if let Some(bytes) = &health.host_read_bytes {
        facts.push(fact(
            "performance.disk.totalRead",
            bytes_capacity(counter_u64(bytes)),
        ));
    }
    if let Some(bytes) = &health.host_written_bytes {
        facts.push(fact(
            "performance.disk.totalWritten",
            bytes_capacity(counter_u64(bytes)),
        ));
    }
    (status, facts)
}

fn ata_facts(
    health: &argus_core::hardware::disk_details::AtaHealth,
) -> (CheckStatus, Vec<AuditFact>) {
    let positive =
        |counter: &Option<DiskCounter>| counter.as_ref().is_some_and(|counter| counter.0 > 0);
    let status = if health.remaining_life_percent == Some(0) {
        CheckStatus::Fail
    } else if health.remaining_life_percent.is_some_and(|life| life <= 10)
        || positive(&health.reallocated_sectors)
        || positive(&health.pending_sectors)
        || positive(&health.offline_uncorrectable)
        || positive(&health.uncorrectable_errors)
    {
        CheckStatus::Warn
    } else {
        CheckStatus::Pass
    };
    let health_value = match health.remaining_life_percent {
        Some(life) => format!("{} · {}", disk_status_text(status), life_left_text(life)),
        None => disk_status_text(status),
    };
    let mut facts = vec![fact("performance.disk.health", health_value)];
    if let Some(bytes) = &health.host_read_bytes {
        facts.push(fact(
            "performance.disk.totalRead",
            bytes_capacity(counter_u64(bytes)),
        ));
    }
    if let Some(bytes) = &health.host_written_bytes {
        facts.push(fact(
            "performance.disk.totalWritten",
            bytes_capacity(counter_u64(bytes)),
        ));
    }
    if let Some(counter) = &health.power_on_hours {
        facts.push(fact("performance.disk.powerOnHours", hours_text(counter)));
    }
    if let Some(counter) = &health.power_cycles {
        facts.push(fact(
            "performance.disk.powerCycles",
            counter_u64(counter).to_string(),
        ));
    }
    if let Some(counter) = &health.unsafe_shutdowns {
        facts.push(fact(
            "performance.disk.unsafeShutdowns",
            counter_u64(counter).to_string(),
        ));
    }
    if let Some(counter) = &health.uncorrectable_errors {
        facts.push(fact(
            "performance.disk.uncorrectableErrors",
            counter_u64(counter).to_string(),
        ));
    }
    if let Some(counter) = &health.reallocated_sectors {
        facts.push(fact(
            "performance.disk.ata.reallocated",
            counter_u64(counter).to_string(),
        ));
    }
    if let Some(counter) = &health.pending_sectors {
        facts.push(fact(
            "performance.disk.ata.pending",
            counter_u64(counter).to_string(),
        ));
    }
    if let Some(counter) = &health.offline_uncorrectable {
        facts.push(fact(
            "performance.disk.ata.offlineUncorrectable",
            counter_u64(counter).to_string(),
        ));
    }
    if let Some(counter) = &health.interface_crc_errors {
        facts.push(fact(
            "performance.disk.ata.crc",
            counter_u64(counter).to_string(),
        ));
    }
    (status, facts)
}

fn disk_detail_health(details: &DiskDetails) -> (Option<CheckStatus>, Vec<AuditFact>) {
    if let Some(health) = &details.nvme_health {
        let (status, facts) = nvme_facts(health);
        return (Some(status), facts);
    }
    if let Some(health) = &details.ata_health {
        let (status, facts) = ata_facts(health);
        return (Some(status), facts);
    }
    if let Some(health) = &details.smart_health {
        let status = if health.predict_failure == Some(true) {
            CheckStatus::Fail
        } else {
            CheckStatus::Pass
        };
        let facts = health
            .predict_failure
            .map(|_| vec![fact("performance.disk.health", disk_status_text(status))])
            .unwrap_or_default();
        return (Some(status), facts);
    }
    (None, Vec::new())
}

fn disk_part(position: usize) -> Option<PartId> {
    match position {
        0 => Some(PartId::M2(0)),
        1 => Some(PartId::M2(1)),
        2 => Some(PartId::Sata(0)),
        3 => Some(PartId::Sata(1)),
        _ => None,
    }
}

fn disk_item(
    disk: &DiskStats,
    position: usize,
    details: Option<&DiskDetails>,
    temp_drive: Option<&str>,
) -> HardwareAuditItem {
    let info = &disk.info;
    let mut facts = Vec::new();
    if info.size > 0 {
        facts.push(fact("performance.disk.capacity", bytes_capacity(info.size)));
    }
    if let Some(bus) = disk_bus_text(info.bus) {
        facts.push(fact("performance.disk.interface", bus));
    }
    if !info.volumes.is_empty() {
        facts.push(fact("performance.disk.volumes", info.volumes.join(", ")));
    }
    facts.push(fact("performance.disk.removable", yes_no(info.removable)));
    if let Some(active) = disk.active.filter(|active| active.is_finite()) {
        facts.push(fact(
            "performance.disk.activeTime",
            format!("{:.0}%", active.clamp(0.0, 100.0)),
        ));
    }
    if let Some(response) = disk.response_ms.filter(|value| value.is_finite()) {
        facts.push(fact(
            "performance.disk.responseTime",
            format!("{:.1} ms", response.max(0.0)),
        ));
    }
    if let Some(read) = disk.read {
        facts.push(fact("performance.disk.readSpeed", rate_text(read as f64)));
    }
    if let Some(write) = disk.write {
        facts.push(fact("performance.disk.writeSpeed", rate_text(write as f64)));
    }
    if let Some(temp) = disk.temperature.and_then(valid_temp) {
        facts.push(fact("hardware.audit.fact.temperature", temp_text(temp)));
    }
    if let Some(warning) = disk.temperature_warning.filter(|limit| *limit > 0.0) {
        facts.push(fact(
            "performance.disk.warningTemperature",
            temp_text(warning),
        ));
    }
    let (detail_status, detail_facts) = details
        .map(disk_detail_health)
        .unwrap_or((None, Vec::new()));
    facts.extend(detail_facts);
    let mut status = disk_health_status(disk);
    if let Some(detail_status) = detail_status {
        status = worse(status, detail_status);
    }
    let mut tests = Vec::new();
    if let Some(drive) = temp_drive
        && info
            .volumes
            .iter()
            .any(|volume| volume.eq_ignore_ascii_case(drive))
    {
        tests.push(HardwareTestKind::DiskSpeed);
    }
    HardwareAuditItem {
        id: format!("disk{}", info.index),
        kind: HardwareAuditKind::Disk,
        index: info.index,
        name: (!info.model.trim().is_empty()).then(|| info.model.clone()),
        status,
        facts,
        tests,
        related_part: disk_part(position),
    }
}

// ---------------------------------------------------------------------------
// GPUs

fn gpu_item(gpu: &GpuStats, position: usize) -> HardwareAuditItem {
    let info = &gpu.info;
    let details = gpu.details.as_deref();
    let mut facts = Vec::new();
    if gpu.util.is_finite() {
        facts.push(fact(
            "performance.gpu.utilization",
            format!("{:.0}%", gpu.util.clamp(0.0, 100.0)),
        ));
    }
    if let Some(temp) = gpu.temperature.and_then(valid_temp) {
        facts.push(fact("performance.gpu.temperature", temp_text(temp)));
    }
    if let Some(details) = details {
        if let Some(temp) = details.hotspot_c.and_then(valid_temp) {
            facts.push(fact("performance.gpu.hotspot", temp_text(temp)));
        }
        if let Some(temp) = details.memory_c.and_then(valid_temp) {
            facts.push(fact("performance.gpu.vramTemp", temp_text(temp)));
        }
        if let Some(ratio) = details.fan_percent.filter(|value| value.is_finite()) {
            facts.push(fact(
                "performance.gpu.fanRatio",
                format!("{:.0}%", ratio.clamp(0.0, 100.0)),
            ));
        }
        if let Some(margin) = details.thermal_margin_c.filter(|value| value.is_finite()) {
            facts.push(fact(
                "performance.gpu.thermalMargin",
                format!("{:.0} °C", margin),
            ));
        }
    }
    if let Some(rpm) = gpu.fan_rpm {
        facts.push(fact("performance.gpu.fan", format!("{rpm} RPM")));
    }
    if let Some(clock) = gpu
        .clock_mhz
        .filter(|value| value.is_finite() && *value > 0.0)
    {
        facts.push(fact(
            "performance.gpu.coreClock",
            format!("{:.0} MHz", clock),
        ));
    }
    if let Some(clock) = gpu
        .clock_max_mhz
        .filter(|value| value.is_finite() && *value > 0.0)
    {
        facts.push(fact(
            "performance.gpu.maxCoreClock",
            format!("{:.0} MHz", clock),
        ));
    }
    if let Some(clock) = gpu
        .memory_clock_mhz
        .filter(|value| value.is_finite() && *value > 0.0)
    {
        facts.push(fact(
            "performance.gpu.memoryClock",
            format!("{:.0} MHz", clock),
        ));
    }
    if let Some(watts) = gpu.board_power.filter(|value| value.is_finite()) {
        facts.push(fact("performance.gpu.power", format!("{:.1} W", watts)));
    } else if let Some(percent) = gpu.power.filter(|value| value.is_finite()) {
        facts.push(fact(
            "performance.gpu.power",
            format!("{:.0}%", percent.clamp(0.0, 100.0)),
        ));
    }
    if let Some(limit) = gpu.board_power_limit.filter(|value| value.is_finite()) {
        facts.push(fact(
            "performance.gpu.powerLimit",
            format!("{:.0} W", limit),
        ));
    }
    if info.dedicated_total > 0 {
        facts.push(fact(
            "performance.gpu.dedicatedMemory",
            bytes_memory(info.dedicated_total),
        ));
    }
    if info.shared_total > 0 {
        facts.push(fact(
            "performance.gpu.sharedMemory",
            bytes_memory(info.shared_total),
        ));
    }
    if let Some(version) = info
        .driver_version
        .as_deref()
        .filter(|value| !value.is_empty())
    {
        facts.push(fact("performance.gpu.driverVersion", version.to_owned()));
    }
    if let Some(date) = info
        .driver_date
        .as_deref()
        .filter(|value| !value.is_empty())
    {
        facts.push(fact("performance.gpu.driverDate", date.to_owned()));
    }
    if gpu.low_power {
        facts.push(fact(
            "performance.gpu.powerState",
            argus_core::i18n::text("performance.gpu.lowPower"),
        ));
    }
    let temp = gpu.temperature.and_then(valid_temp);
    let status = if temp.is_some_and(|value| value >= GPU_FAULT_TEMP_C) {
        CheckStatus::Fail
    } else if temp.is_some_and(|value| value >= GPU_WARN_TEMP_C) {
        CheckStatus::Warn
    } else {
        CheckStatus::Pass
    };
    HardwareAuditItem {
        id: format!("gpu{position}"),
        kind: HardwareAuditKind::Gpu,
        index: position as u32,
        name: (!info.name.trim().is_empty()).then(|| info.name.clone()),
        status,
        facts,
        tests: Vec::new(),
        related_part: (position < 2).then_some(PartId::Gpu(position as u8)),
    }
}

// ---------------------------------------------------------------------------
// Network adapters

fn nic_kind_text(kind: &str) -> String {
    let key = match kind {
        "ethernet" => "performance.network.kind.ethernet",
        "wifi" => "performance.network.kind.wifi",
        "virtual" => "performance.network.kind.virtual",
        _ => "performance.network.kind.other",
    };
    argus_core::i18n::text(key)
}

fn nic_item(nic: &NicStats, position: usize) -> HardwareAuditItem {
    let info = &nic.info;
    let mut facts = vec![fact(
        "performance.network.connectionType",
        nic_kind_text(info.kind),
    )];
    if info.link_speed > 0 {
        facts.push(fact(
            "performance.network.linkSpeed",
            link_speed(info.link_speed as f64),
        ));
        if link_speed_per_direction(info.kind, info.receive_link_speed, info.transmit_link_speed) {
            if info.receive_link_speed > 0 {
                facts.push(fact(
                    "performance.network.receiveLinkSpeed",
                    link_speed(info.receive_link_speed as f64),
                ));
            }
            if info.transmit_link_speed > 0 {
                facts.push(fact(
                    "performance.network.sendLinkSpeed",
                    link_speed(info.transmit_link_speed as f64),
                ));
            }
        }
    }
    facts.push(fact(
        "performance.network.receive",
        rate_text(nic.rx as f64),
    ));
    facts.push(fact("performance.network.send", rate_text(nic.tx as f64)));
    let online = info.link_speed > 0;
    let name = info
        .description
        .trim()
        .is_empty()
        .then(|| info.name.clone())
        .filter(|name| !name.trim().is_empty())
        .or_else(|| (!info.description.trim().is_empty()).then(|| info.description.clone()));
    HardwareAuditItem {
        id: format!("nic{position}"),
        kind: HardwareAuditKind::Nic,
        index: position as u32,
        name,
        status: if online {
            CheckStatus::Pass
        } else {
            CheckStatus::Warn
        },
        facts,
        tests: if position == 0 {
            vec![HardwareTestKind::NetworkLatency]
        } else {
            Vec::new()
        },
        related_part: (position < 2).then_some(PartId::Nic(position as u8)),
    }
}

// ---------------------------------------------------------------------------
// Batteries

fn battery_state_text(state: &str) -> Option<String> {
    let key = match state {
        "charging" => "performance.battery.state.charging",
        "discharging" => "performance.battery.state.discharging",
        "full" => "performance.battery.state.full",
        "idle" => "performance.battery.state.idle",
        _ => return None,
    };
    Some(argus_core::i18n::text(key))
}

fn remaining_text(seconds: u32) -> String {
    let minutes = (seconds + 30) / 60;
    if minutes >= 60 {
        let hours = minutes / 60;
        let rest = minutes % 60;
        argus_core::i18n::format(
            "performance.battery.hoursMinutes",
            &[("hours", &hours), ("minutes", &rest)],
        )
    } else {
        argus_core::i18n::format("performance.battery.minutes", &[("minutes", &minutes)])
    }
}

fn battery_item(battery: &BatteryStats, position: usize) -> HardwareAuditItem {
    let info = &battery.info;
    let mut facts = Vec::new();
    if !info.manufacturer.trim().is_empty() {
        facts.push(fact(
            "performance.battery.manufacturer",
            info.manufacturer.clone(),
        ));
    }
    if !info.chemistry.trim().is_empty() {
        facts.push(fact(
            "performance.battery.chemistry",
            info.chemistry.clone(),
        ));
    }
    if let Some(design) = info.designed_capacity.filter(|value| *value > 0) {
        facts.push(fact(
            "performance.battery.designCapacity",
            format!("{:.1} Wh", design as f32 / 1000.0),
        ));
    }
    if let Some(full) = info.full_capacity.filter(|value| *value > 0) {
        facts.push(fact(
            "performance.battery.fullCapacity",
            format!("{:.1} Wh", full as f32 / 1000.0),
        ));
    }
    let health_ratio = match (info.full_capacity, info.designed_capacity) {
        (Some(full), Some(design)) if design > 0 && full > 0 => {
            Some((full as f32 / design as f32).clamp(0.0, 1.0))
        }
        _ => None,
    };
    if let Some(ratio) = health_ratio {
        facts.push(fact(
            "performance.battery.health",
            format!("{:.0}%", ratio * 100.0),
        ));
    }
    if let Some(cycles) = info.cycle_count {
        facts.push(fact("performance.battery.cycles", cycles.to_string()));
    }
    if battery.percent.is_finite() {
        facts.push(fact(
            "performance.battery.level",
            format!("{:.0}%", battery.percent.clamp(0.0, 100.0)),
        ));
    }
    if let Some(state) = battery_state_text(battery.state) {
        facts.push(fact("hardware.audit.fact.state", state));
    }
    if let Some(remaining) = battery.remaining {
        facts.push(fact(
            "performance.battery.remaining",
            remaining_text(remaining),
        ));
    }
    if let Some(mv) = battery.voltage.filter(|mv| *mv > 0) {
        facts.push(fact(
            "performance.battery.voltage",
            format!("{:.2} V", mv as f32 / 1000.0),
        ));
    }
    if let Some(rate) = battery.rate.filter(|rate| *rate != 0) {
        let key = if rate > 0 {
            "performance.battery.chargeRate"
        } else {
            "performance.battery.dischargeRate"
        };
        facts.push(fact(key, format!("{:.1} W", rate.abs() as f32 / 1000.0)));
    }
    if let Some(temp) = battery.temperature.and_then(valid_temp) {
        facts.push(fact("hardware.audit.fact.temperature", temp_text(temp)));
    }
    let low = battery.percent <= 5.0 || battery.critical;
    let status = if low {
        CheckStatus::Fail
    } else if (battery.percent <= 15.0 && !battery.plugged_in)
        || health_ratio.is_some_and(|ratio| ratio < 0.8)
        || battery.temperature.is_some_and(|temp| temp > 45.0)
    {
        CheckStatus::Warn
    } else {
        CheckStatus::Pass
    };
    HardwareAuditItem {
        id: format!("battery{position}"),
        kind: HardwareAuditKind::Battery,
        index: position as u32,
        name: (!info.name.trim().is_empty()).then(|| info.name.clone()),
        status,
        facts,
        tests: Vec::new(),
        related_part: None,
    }
}

// ---------------------------------------------------------------------------
// Board, sensors and service

fn board_metric_key(kind: BoardMetricKind) -> &'static str {
    match kind {
        BoardMetricKind::Plus5Volts => "performance.cpu.boardMetrics.plus5Volts",
        BoardMetricKind::Plus12Volts => "performance.cpu.boardMetrics.plus12Volts",
        BoardMetricKind::Plus3v3Volts => "performance.cpu.boardMetrics.plus3v3Volts",
        BoardMetricKind::AvccVolts => "performance.cpu.boardMetrics.avccVolts",
        BoardMetricKind::Standby3v3Volts => "performance.cpu.boardMetrics.standby3v3Volts",
        BoardMetricKind::BatteryVolts => "performance.cpu.boardMetrics.batteryVolts",
        BoardMetricKind::VrmCelsius => "performance.cpu.boardMetrics.vrmCelsius",
        BoardMetricKind::MotherboardCelsius => "performance.cpu.boardMetrics.motherboardCelsius",
        BoardMetricKind::ChipsetCelsius => "performance.cpu.boardMetrics.chipsetCelsius",
    }
}

fn board_metric_fact(metric: &BoardMetric) -> Option<AuditFact> {
    if !metric.value.is_finite() {
        return None;
    }
    let key = board_metric_key(metric.kind);
    let temperature = matches!(
        metric.kind,
        BoardMetricKind::VrmCelsius
            | BoardMetricKind::MotherboardCelsius
            | BoardMetricKind::ChipsetCelsius
    );
    let value = if temperature {
        if !(0.0..=150.0).contains(&metric.value) {
            return None;
        }
        temp_text(metric.value)
    } else {
        if !(0.0..=30.0).contains(&metric.value) {
            return None;
        }
        format!("{:.2} V", metric.value)
    };
    Some(fact(key, value))
}

fn board_item(snapshot: &Snapshot, service: ServiceAudit) -> HardwareAuditItem {
    let sensors = snapshot.hardware.cpu_sensors.as_ref();
    let mut facts = Vec::new();
    if service.known {
        let key = if service.connected {
            "hardware.check.detail.serviceConnected"
        } else if service.installed {
            "hardware.check.detail.serviceDisconnected"
        } else {
            "hardware.check.detail.serviceMissing"
        };
        facts.push(fact("hardware.check.service", argus_core::i18n::text(key)));
    }
    if let Some(sensors) = sensors {
        facts.push(fact(
            "performance.cpu.driverStatus",
            sensor_state_text(sensors.state),
        ));
        if let Some(sensor) = sensors
            .board_sensor
            .as_deref()
            .filter(|name| !name.trim().is_empty())
        {
            facts.push(fact("performance.cpu.boardSensor", sensor.to_owned()));
        }
        for metric in &sensors.board_metrics {
            if let Some(metric) = board_metric_fact(metric) {
                facts.push(metric);
            }
        }
        for fan in &sensors.board_fans {
            if fan.rpm.is_finite() {
                facts.push(fact_with(
                    "performance.cpu.fan",
                    &[("index", (u32::from(fan.channel) + 1).to_string())],
                    format!("{:.0} RPM", fan.rpm.max(0.0)),
                ));
            }
        }
    }
    let mut status = if facts.is_empty() {
        CheckStatus::Skipped
    } else {
        CheckStatus::Pass
    };
    if service.known && !service.connected {
        status = worse(status, CheckStatus::Warn);
    }
    if let Some(sensors) = sensors {
        for metric in &sensors.board_metrics {
            let temperature = matches!(
                metric.kind,
                BoardMetricKind::VrmCelsius
                    | BoardMetricKind::MotherboardCelsius
                    | BoardMetricKind::ChipsetCelsius
            );
            if temperature && metric.value.is_finite() {
                if metric.value >= 95.0 {
                    status = worse(status, CheckStatus::Fail);
                } else if metric.value >= 85.0 {
                    status = worse(status, CheckStatus::Warn);
                }
            }
        }
    }
    HardwareAuditItem {
        id: "board".into(),
        kind: HardwareAuditKind::Board,
        index: 0,
        name: None,
        status,
        facts,
        tests: Vec::new(),
        related_part: None,
    }
}

#[cfg(test)]
mod tests {
    use super::{
        CheckStatus, HardwareAuditKind, HardwareAuditReport, PartId, PartStatus, ServiceAudit,
        build_with_temp_drive,
    };
    use argus_core::Snapshot;
    use argus_core::hardware::disk_details::{
        AtaHealth, DiskCounter, DiskDetails, SmartHealth, SmartSource,
    };
    use argus_core::hardware_test::HardwareTestKind;
    use serde_json::json;
    use std::collections::HashMap;

    fn snapshot() -> Snapshot {
        serde_json::from_value(json!({
            "system": {
                "cpu": 25.0,
                "memTotal": 34_359_738_368u64,
                "memUsed": 8_589_934_592u64,
            },
            "hardware": {
                "cpu": {
                    "name": "Contoso Mock CPU 9000",
                    "cores": 8,
                    "logical": 16,
                    "baseMhz": 3200,
                    "virtualization": true,
                },
                "cpuMhz": 4200,
                "cpuSensors": {
                    "state": "ready",
                    "packageCelsius": 62.0,
                    "coreTemperatures": [{ "group": 0, "processor": 0, "celsius": 58.0 }],
                    "coreVoltage": 1.2,
                    "thermalThrottling": false,
                    "boardSensor": "Contoso EC",
                    "boardMetrics": [
                        { "kind": "motherboardCelsius", "value": 41.0 },
                        { "kind": "plus12Volts", "value": 12.12 },
                    ],
                    "boardFans": [{ "channel": 0, "rpm": 1200.0 }],
                },
                "memory": {
                    "installed": 34_359_738_368u64,
                    "speed": 5600,
                    "slotsUsed": 2,
                    "slotsTotal": 2,
                    "kind": "DDR5",
                    "slots": [
                        {
                            "locator": "DIMM_A1",
                            "populated": true,
                            "capacity": 17_179_869_184u64,
                            "configuredSpeed": 5600,
                            "ranks": 2,
                            "dataWidth": 64,
                            "totalWidth": 64,
                            "configuredMv": 1100,
                        },
                        { "locator": "DIMM_B1", "populated": false },
                    ],
                },
                "disks": [
                    {
                        "info": {
                            "index": 0,
                            "model": "Contoso NVMe 1TB",
                            "size": 1_000_000_000_000u64,
                            "bus": "nvme",
                            "ssd": true,
                            "removable": false,
                            "volumes": ["C:"],
                        },
                        "active": 3.0,
                        "read": 1_000_000,
                        "write": 500_000,
                        "responseMs": 0.3,
                        "temperature": 48.0,
                        "temperatureWarning": 85.0,
                    },
                    {
                        "info": {
                            "index": 1,
                            "model": "Contoso HDD 2TB",
                            "size": 2_000_000_000_000u64,
                            "bus": "sata",
                            "ssd": false,
                            "removable": false,
                            "volumes": ["D:"],
                        },
                        "active": 1.0,
                    },
                ],
                "gpus": [{
                    "info": {
                        "id": "gpu-1",
                        "name": "Contoso Graphics",
                        "dedicatedTotal": 4_294_967_296u64,
                        "sharedTotal": 8_589_934_592u64,
                    },
                    "util": 12.0,
                    "temperature": 55.0,
                    "boardPower": 40.0,
                    "boardPowerLimit": 100.0,
                    "clockMhz": 1800.0,
                    "memoryClockMhz": 7000.0,
                }],
                "nics": [
                    {
                        "info": {
                            "id": "1",
                            "name": "Ethernet",
                            "description": "Contoso Ethernet",
                            "kind": "ethernet",
                            "linkSpeed": 1_000_000_000u64,
                            "receiveLinkSpeed": 1_000_000_000u64,
                            "transmitLinkSpeed": 1_000_000_000u64,
                        },
                        "rx": 1000.0,
                        "tx": 500.0,
                    },
                    {
                        "info": {
                            "id": "2",
                            "name": "Virtual",
                            "description": "Contoso Virtual",
                            "kind": "virtual",
                            "linkSpeed": 10_000_000_000u64,
                        },
                        "rx": 0.0,
                        "tx": 0.0,
                    },
                ],
                "batteries": [{
                    "info": {
                        "id": "0",
                        "name": "Contoso Battery",
                        "manufacturer": "Contoso",
                        "chemistry": "LION",
                        "designedCapacity": 80_000,
                        "fullCapacity": 72_000,
                        "cycleCount": 120,
                    },
                    "percent": 84.0,
                    "rate": -10_000,
                    "voltage": 16_000,
                    "state": "discharging",
                    "pluggedIn": false,
                    "remaining": 3600,
                    "temperature": 28.0,
                }],
            },
        }))
        .expect("valid snapshot")
    }

    fn build(snapshot: &Snapshot) -> HardwareAuditReport {
        build_with_temp_drive(
            snapshot,
            &HashMap::new(),
            ServiceAudit::default(),
            Some("C:"),
        )
    }

    fn ids(report: &HardwareAuditReport) -> Vec<&str> {
        report.items.iter().map(|item| item.id.as_str()).collect()
    }

    #[test]
    fn every_physical_device_gets_its_own_entry_and_tests() {
        let report = build(&snapshot());
        assert_eq!(
            ids(&report),
            [
                "cpu", "memory", "ram0", "disk0", "disk1", "gpu0", "nic0", "battery0", "board"
            ]
        );
        assert_eq!(report.counts().total, 9);
        let cpu = report.item("cpu").unwrap();
        assert_eq!(cpu.kind, HardwareAuditKind::Cpu);
        assert_eq!(cpu.tests, vec![HardwareTestKind::CpuBenchmark]);
        assert!(cpu.related_part == Some(PartId::Cpu(0)));
        assert!(
            cpu.facts
                .iter()
                .any(|f| f.label_key == "performance.cpu.cores")
        );
        assert!(
            cpu.facts
                .iter()
                .any(|f| f.label_key == "hardware.audit.fact.temperature")
        );

        let memory = report.item("memory").unwrap();
        assert_eq!(memory.tests, vec![HardwareTestKind::MemoryBandwidth]);
        let module = report.item("ram0").unwrap();
        assert_eq!(module.kind, HardwareAuditKind::MemoryModule);
        assert!(
            module
                .facts
                .iter()
                .any(|f| f.label_key == "hardware.audit.fact.capacity")
        );
        assert!(module.related_part == Some(PartId::Ram(0)));

        let disk = report.item("disk0").unwrap();
        assert_eq!(disk.kind, HardwareAuditKind::Disk);
        assert_eq!(disk.tests, vec![HardwareTestKind::DiskSpeed]);
        assert!(disk.supports_health_read());
        assert!(disk.related_part == Some(PartId::M2(0)));
        let other = report.item("disk1").unwrap();
        assert!(other.tests.is_empty(), "only the temp drive disk is tested");
        assert!(other.related_part == Some(PartId::M2(1)));

        let gpu = report.item("gpu0").unwrap();
        assert!(gpu.tests.is_empty());
        assert!(
            gpu.facts
                .iter()
                .any(|f| f.label_key == "performance.gpu.coreClock")
        );
        assert!(gpu.related_part == Some(PartId::Gpu(0)));

        let nic = report.item("nic0").unwrap();
        assert_eq!(nic.kind, HardwareAuditKind::Nic);
        assert_eq!(nic.tests, vec![HardwareTestKind::NetworkLatency]);
        assert!(
            nic.facts
                .iter()
                .any(|f| f.label_key == "performance.network.linkSpeed")
        );

        let battery = report.item("battery0").unwrap();
        assert_eq!(battery.kind, HardwareAuditKind::Battery);
        assert!(
            battery
                .facts
                .iter()
                .any(|f| f.label_key == "performance.battery.health")
        );

        let board = report.item("board").unwrap();
        assert!(
            board
                .facts
                .iter()
                .any(|f| f.label_key == "performance.cpu.boardMetrics.plus12Volts")
        );
        assert!(
            board
                .facts
                .iter()
                .any(|f| f.label_key == "performance.cpu.fan")
        );
        assert!(
            board
                .facts
                .iter()
                .any(|f| f.label_key == "performance.cpu.boardSensor")
        );
        assert_eq!(board.status, CheckStatus::Pass);
        assert_eq!(report.counts().fail, 0);
    }

    #[test]
    fn thresholds_raise_the_per_device_status_and_scene_overrides() {
        let mut snap = snapshot();
        snap.hardware.disks[0].temperature = Some(90.0);
        let report = build(&snap);
        assert_eq!(report.item("disk0").unwrap().status, CheckStatus::Fail);
        assert!(
            report
                .part_overrides()
                .contains(&(PartId::M2(0), PartStatus::Fault))
        );

        let mut snap = snapshot();
        snap.system.mem_used = 32_000_000_000;
        assert_eq!(
            build(&snap).item("memory").unwrap().status,
            CheckStatus::Warn
        );
        snap.system.mem_used = 33_000_000_000;
        assert_eq!(
            build(&snap).item("memory").unwrap().status,
            CheckStatus::Fail
        );

        let mut snap = snapshot();
        snap.hardware.gpus[0].temperature = Some(90.0);
        assert_eq!(build(&snap).item("gpu0").unwrap().status, CheckStatus::Warn);
        snap.hardware.gpus[0].temperature = Some(96.0);
        assert_eq!(build(&snap).item("gpu0").unwrap().status, CheckStatus::Fail);

        let mut snap = snapshot();
        if let Some(sensors) = snap.hardware.cpu_sensors.as_mut() {
            sensors.package_celsius = Some(96.0);
        }
        assert_eq!(build(&snap).item("cpu").unwrap().status, CheckStatus::Fail);

        let mut snap = snapshot();
        snap.hardware.disks[0].temperature = Some(86.0);
        snap.hardware.disks[0].temperature_warning = Some(85.0);
        assert_eq!(
            build(&snap).item("disk0").unwrap().status,
            CheckStatus::Warn
        );
    }

    #[test]
    fn held_disk_health_details_enrich_the_disk_entry() {
        let mut details = HashMap::new();
        let health = AtaHealth {
            remaining_life_percent: Some(8),
            power_on_hours: Some(DiskCounter(1234)),
            power_cycles: Some(DiskCounter(42)),
            unsafe_shutdowns: Some(DiskCounter(1)),
            reallocated_sectors: Some(DiskCounter(0)),
            ..AtaHealth::default()
        };
        details.insert(
            0u64,
            DiskDetails {
                index: 0,
                ata_health: Some(health),
                ..DiskDetails::default()
            },
        );
        let report =
            build_with_temp_drive(&snapshot(), &details, ServiceAudit::default(), Some("C:"));
        let disk = report.item("disk0").unwrap();
        assert_eq!(disk.status, CheckStatus::Warn);
        assert!(
            disk.facts
                .iter()
                .any(|f| f.label_key == "performance.disk.health")
        );
        let hours = disk
            .facts
            .iter()
            .find(|f| f.label_key == "performance.disk.powerOnHours")
            .expect("power on hours fact");
        assert!(hours.value.starts_with("1234 "));
        assert!(
            !disk
                .facts
                .iter()
                .any(|f| f.label_key == "performance.disk.attribute.percentageUsed")
        );

        let mut details = HashMap::new();
        details.insert(
            0u64,
            DiskDetails {
                index: 0,
                smart_health: Some(SmartHealth {
                    source: SmartSource::Windows,
                    predict_failure: Some(true),
                    temperature_celsius: None,
                    temperature_limit_celsius: None,
                    attributes: Vec::new(),
                    counters: Vec::new(),
                    scsi_asc: None,
                    scsi_ascq: None,
                }),
                ..DiskDetails::default()
            },
        );
        let report =
            build_with_temp_drive(&snapshot(), &details, ServiceAudit::default(), Some("C:"));
        assert_eq!(report.item("disk0").unwrap().status, CheckStatus::Fail);
    }

    #[test]
    fn the_report_text_uses_generic_titles_and_no_device_identifiers() {
        let report = build(&snapshot());
        let battery = report.item("battery0").unwrap();
        assert!(
            battery
                .facts
                .iter()
                .any(|f| f.label_key == "performance.battery.manufacturer")
        );
        let disk = report.item("disk0").unwrap();
        assert!(
            disk.facts
                .iter()
                .any(|f| f.label_key == "performance.disk.volumes")
        );
        let text = report.to_text();
        assert_eq!(text.lines().count(), report.items.len());
        for private in [
            "Contoso", "DIMM_A1", "Mock CPU", "NVMe 1TB", "HDD 2TB", "Ethernet", "Battery", "C:",
        ] {
            assert!(
                !text.contains(private),
                "report leaked {private:?}:\n{text}"
            );
        }
    }

    #[test]
    fn service_state_marks_the_board_entry_and_alert_disk_maps_to_scene() {
        let snap = snapshot();
        let report = build_with_temp_drive(
            &snap,
            &HashMap::new(),
            ServiceAudit {
                known: true,
                installed: true,
                connected: false,
            },
            Some("C:"),
        );
        let board = report.item("board").unwrap();
        assert_eq!(board.status, CheckStatus::Warn);
        assert!(
            board
                .facts
                .iter()
                .any(|f| f.label_key == "hardware.check.service")
        );

        let report = build_with_temp_drive(
            &snap,
            &HashMap::new(),
            ServiceAudit {
                known: true,
                installed: true,
                connected: true,
            },
            Some("C:"),
        );
        assert_eq!(report.item("board").unwrap().status, CheckStatus::Pass);

        // Without a matching temp drive the disk speed test is not offered.
        let report = build_with_temp_drive(&snap, &HashMap::new(), ServiceAudit::default(), None);
        assert!(report.item("disk0").unwrap().tests.is_empty());
    }

    #[test]
    fn test_keys_are_stable_per_item_and_kind() {
        let report = build(&snapshot());
        let cpu = report.item("cpu").unwrap();
        assert_eq!(
            cpu.test_key(HardwareTestKind::CpuBenchmark),
            "cpu:cpuBenchmark"
        );
        let board = report.item("board").unwrap();
        assert!(!board.supports_health_read());
    }
}
