//! Disk details SMART/health assessment, attribute table formatting, and
//! responsive multi-table [`Sheet`] layout solver.

use argus_core::hardware::DiskInfo;
use argus_core::hardware::disk_details::{
    AtaHealth, AtaMetric, DiskCounter, DiskDetails, NvmeHealth, PcieLinkRate, SmartHealth,
    SmartSource, UsbLink, UsbSpeed,
};
use argus_core::tr;

use crate::regional;
use crate::units::{ByteUnit, ByteUnitExt};

/// Space between a table's columns, and between tables side by side.
pub const CELL_GAP: f32 = 12.;
pub const GROUP_GAP: f32 = 28.;
/// Once no further table may stand beside it, a table is drawn at most this
/// many times as wide as its text needs (as wide as one gets before a second
/// fits): width beyond that goes between the tables instead of between a
/// name and its figures.
pub const TABLE_STRETCH: f32 = 2.;
/// How far names may be squeezed into wrapping before a row puts its figures
/// under the name: down to this share of the widest name.
pub const NAME_SQUEEZE: f32 = 0.6;
/// Groups side by side need the shortest column to reach this share of the
/// tallest, as two parts of three.
pub const EVEN_COLUMNS: (usize, usize) = (2, 3);
/// Remaining life at or below which the drive counts as worn (the
/// manufacturer's endurance estimate, not a failure).
pub const WORN_PERCENT: u64 = 10;
/// The legacy attribute list is split into at most this many tables side by
/// side, each keeping at least this many rows.
pub const SPLIT_TABLES: usize = 3;
pub const SPLIT_ROWS: usize = 5;

pub fn missing() -> String {
    argus_core::i18n::text("format.missing")
}

/// A text a device is identified by, which several of its identities may tell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IdentityText {
    Model,
    SerialNumber,
    FirmwareRevision,
}

/// Protocol identity describes the manufacturer's device. Windows' generic
/// serial can be a namespace identifier (NGUID/EUI64), so it is the fallback.
pub fn identity_text(details: &DiskDetails, text: IdentityText) -> Option<&str> {
    let nvme = details.nvme_identity.as_ref();
    let ata = details.ata_identity.as_ref();
    let scsi = details.scsi_identity.as_ref();
    let generic = details.identity.as_ref();
    let told = match text {
        IdentityText::Model => [
            nvme.and_then(|identity| identity.model.as_deref()),
            ata.and_then(|identity| identity.model.as_deref()),
            None,
            generic.and_then(|identity| identity.model.as_deref()),
        ],
        IdentityText::SerialNumber => [
            nvme.and_then(|identity| identity.serial_number.as_deref()),
            ata.and_then(|identity| identity.serial_number.as_deref()),
            scsi.and_then(|identity| identity.serial_number.as_deref()),
            generic.and_then(|identity| identity.serial_number.as_deref()),
        ],
        IdentityText::FirmwareRevision => [
            nvme.and_then(|identity| identity.firmware_revision.as_deref()),
            ata.and_then(|identity| identity.firmware_revision.as_deref()),
            None,
            generic.and_then(|identity| identity.firmware_revision.as_deref()),
        ],
    };
    told.into_iter()
        .flatten()
        .map(str::trim)
        .find(|value| !value.is_empty())
}

/// How the drive is doing, in order of concern.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Condition {
    Good,
    Caution,
    Bad,
}

impl Condition {
    pub fn key(self) -> &'static str {
        match self {
            Self::Good => "good",
            Self::Caution => "caution",
            Self::Bad => "bad",
        }
    }
}

pub fn temperature_condition(
    value: Option<f64>,
    warning: Option<f64>,
    critical: Option<f64>,
) -> Option<Condition> {
    let value = value?;
    Some(if critical.is_some_and(|limit| value >= limit) {
        Condition::Bad
    } else if warning.is_some_and(|limit| value >= limit) {
        Condition::Caution
    } else {
        Condition::Good
    })
}

/// Critical warning bits of the SMART/health log, the reason each names
/// (`performance.disk.reason`) and what it says about the drive: running hot
/// is a caution, the rest mean it is failing.
pub const WARNINGS: [(u64, &str, Condition); 6] = [
    (0x01, "spare", Condition::Bad),
    (0x02, "temperature", Condition::Caution),
    (0x04, "reliability", Condition::Bad),
    (0x08, "readOnly", Condition::Bad),
    (0x10, "backup", Condition::Bad),
    (0x20, "persistentMemory", Condition::Bad),
];

/// Bits the NVMe revisions so far leave reserved.
pub const RESERVED_WARNINGS: u64 = !0x3f;

/// A 128-bit counter as a number to scale.
pub fn counter(value: DiskCounter) -> f64 {
    value.0 as f64
}

/// A count in the regional grouping pattern, exact at any length.
pub fn grouped(value: impl Into<u128>) -> String {
    regional::digits(&value.into().to_string())
}

/// A count as `grouped`, or the mark for one the drive does not tell.
pub fn grouped_known(value: Option<impl Into<u128>>) -> String {
    value.map(grouped).unwrap_or_else(missing)
}

/// A raw field as the attribute tables show it: decimal in the regional
/// grouping, or hexadecimal where the reader asked for it (`diskRawHex`).
pub fn raw_number(value: impl Into<u128>, hex: bool) -> String {
    let value = value.into();
    if hex {
        format!("0x{value:X}")
    } else {
        grouped(value)
    }
}

/// A raw field as `raw_number`, or the mark for one the drive does not tell.
pub fn raw_known(value: Option<impl Into<u128>>, hex: bool) -> String {
    value
        .map(|value| raw_number(value, hex))
        .unwrap_or_else(missing)
}

pub fn with_unit(value: String, unit: &str) -> String {
    format!(
        "{value} {}",
        argus_core::i18n::text(&format!("performance.disk.unit.{unit}"))
    )
}

pub fn percent(value: u8) -> String {
    format!("{value}%")
}

pub fn sata_link(speed: Option<f32>) -> Option<String> {
    speed.map(|speed| format!("SATA {} Gb/s", f64::from(speed)))
}

/// The negotiated USB rate, and the fastest the device supports when it runs
/// slower. A SuperSpeedPlus link names its USB 3.2 mode from its lanes; the
/// hub tells only whether a device supports SuperSpeedPlus, not which mode.
pub fn usb_link(link: UsbLink) -> String {
    let current = match link.speed {
        UsbSpeed::Low => "USB 1.1 · 1.5 Mbps".into(),
        UsbSpeed::Full => "USB 1.1 · 12 Mbps".into(),
        UsbSpeed::High => "USB 2.0 · 480 Mbps".into(),
        UsbSpeed::Super => super_speed(link),
    };
    if link.slower_than_capable() {
        let maximum = if link.super_speed_plus_capable == Some(true) {
            "USB 3 · ≥ 10 Gbps"
        } else {
            "USB 3 · ≥ 5 Gbps"
        };
        tr!(
            "performance.disk.linkMaximum",
            current = current,
            maximum = maximum
        )
    } else {
        current
    }
}

fn super_speed(link: UsbLink) -> String {
    match link.super_speed_plus {
        None => "USB 3 · ≥ 5 Gbps".into(),
        Some(false) => "USB 3.2 Gen 1 · 5 Gbps".into(),
        Some(true) => {
            let (Some(lane), Some(lanes), Some(total)) =
                (link.lane_mbps, link.lanes, link.total_mbps())
            else {
                return "USB 3 · ≥ 10 Gbps".into();
            };
            let rate = if total % 1000 == 0 {
                format!("{} Gbps", total / 1000)
            } else {
                format!("{:.1} Gbps", f64::from(total) / 1000.0)
            };
            match (lane, lanes) {
                (5000, 2) => format!("USB 3.2 Gen 1×2 · {rate}"),
                (10_000, 1) => format!("USB 3.2 Gen 2 · {rate}"),
                (10_000, 2) => format!("USB 3.2 Gen 2×2 · {rate}"),
                _ => format!("USB 3 · {rate}"),
            }
        }
    }
}

pub fn udma_link(mode: Option<u8>) -> Option<String> {
    let rate = [16, 25, 33, 44, 66, 100, 133].get(usize::from(mode?))?;
    Some(format!("UDMA/{rate}"))
}

pub fn ata_standard(version: Option<u8>) -> Option<String> {
    match version? {
        version @ 1..=7 => Some(format!("ATA/ATAPI-{version}")),
        8 => Some("ATA8-ACS".into()),
        version @ 9..=12 => Some(format!("ACS-{}", version - 7)),
        _ => None,
    }
}

pub fn celsius(value: Option<f32>) -> String {
    value
        .map(|v| format!("{} °C", f64::from(v).round()))
        .unwrap_or_else(missing)
}

pub fn sector(bytes: u64) -> String {
    ByteUnit::current().block(bytes)
}

/// "PCIe 4.0 ×4" from a link's generation and width.
pub fn link(rate: Option<PcieLinkRate>) -> Option<String> {
    let rate = rate.filter(|rate| rate.generation > 0 && rate.lanes > 0)?;
    Some(format!("PCIe {}.0 ×{}", rate.generation, rate.lanes))
}

pub fn interface(bus: &str) -> String {
    match bus {
        "nvme" => "NVMe".into(),
        "iscsi" => "iSCSI".into(),
        "sata" => "SATA".into(),
        "ata" => "ATA".into(),
        "usb" => "USB".into(),
        "scsi" => "SCSI".into(),
        "sas" => "SAS".into(),
        "raid" => "RAID".into(),
        "sd" => "SD".into(),
        "mmc" => "MMC".into(),
        "virtual" | "spaces" => argus_core::i18n::text(&format!("performance.disk.bus.{bus}")),
        "" => missing(),
        _ => argus_core::i18n::text("performance.disk.bus.other"),
    }
}

/// A disk's medium and bus where they are known: "SSD (NVMe)". A bus without
/// a name here is left out, where `interface` calls it another kind.
pub fn disk_kind(info: &DiskInfo) -> String {
    let bus = match info.bus {
        "nvme" => "NVMe",
        "iscsi" => "iSCSI",
        "usb" => "USB",
        "sata" => "SATA",
        "ata" => "ATA",
        "scsi" => "SCSI",
        "sas" => "SAS",
        "raid" => "RAID",
        _ => "",
    };
    let media = match info.ssd {
        Some(true) => "SSD".into(),
        Some(false) => "HDD".into(),
        None if info.model.eq_ignore_ascii_case("Romex RAMDISK") => {
            argus_core::i18n::text("performance.disk.ramDisk")
        }
        None if info.removable => argus_core::i18n::text("performance.disk.removableMedia"),
        None => String::new(),
    };
    [
        media,
        if bus.is_empty() {
            String::new()
        } else {
            format!("({bus})")
        },
    ]
    .into_iter()
    .filter(|part| !part.is_empty())
    .collect::<Vec<_>>()
    .join(" ")
}

/// The local time of day of a Unix millisecond timestamp.
pub fn time_of_day(ms: u64) -> String {
    time::OffsetDateTime::from_unix_timestamp((ms / 1000) as i64)
        .ok()
        .and_then(crate::regional::local_time)
        .map(|t| format!("{:02}:{:02}:{:02}", t.hour(), t.minute(), t.second()))
        .unwrap_or_else(missing)
}

/// The drive's condition and the reasons for it, as keys under
/// `performance.disk.reason`: the controller's critical warnings, spare
/// below its threshold, unrecovered media errors and a worn-out endurance
/// estimate. The warning bits are kept apart from the remaining life.
pub fn assess(health: &NvmeHealth) -> (Condition, Vec<&'static str>) {
    let bits = u64::from(health.critical_warning);
    let mut condition = Condition::Good;
    let mut reasons = Vec::new();
    let mut note = |reason, level| {
        condition = condition.max(level);
        reasons.push(reason);
    };
    for (bit, reason, level) in WARNINGS {
        if bits & bit != 0 {
            note(reason, level);
        }
    }
    // A later revision may define these: worth a look, not a verdict.
    if bits & RESERVED_WARNINGS != 0 {
        note("other", Condition::Caution);
    }
    let below = health
        .available_spare_percent
        .zip(health.spare_threshold_percent)
        .is_some_and(|(spare, threshold)| spare < threshold);
    if below && bits & 0x01 == 0 {
        note("spare", Condition::Bad);
    }
    if health.media_errors.0 > 0 {
        note("mediaErrors", Condition::Caution);
    }
    if u64::from(health.remaining_life_percent) <= WORN_PERCENT {
        note("worn", Condition::Caution);
    }
    (condition, reasons)
}

/// Splits `weights` into at most `columns` runs, in order, keeping the
/// tallest run as short as possible. Returns its height and the run lengths.
pub fn balance(weights: &[usize], columns: usize) -> (usize, Vec<usize>) {
    if columns <= 1 || weights.len() <= 1 {
        return (weights.iter().sum(), vec![weights.len()]);
    }
    (1..weights.len())
        .map(|first| {
            let (rest, mut runs) = balance(&weights[first..], columns - 1);
            runs.insert(0, first);
            (rest.max(weights[..first].iter().sum()), runs)
        })
        .min_by_key(|(tallest, _)| *tallest)
        .expect("at least two weights")
}

/// How groups of rows share the tables that fit side by side.
#[derive(Debug, PartialEq)]
pub enum Arrangement {
    /// Whole groups in each column, in order: how many each column takes.
    Columns(Vec<usize>),
    /// The groups one under another, each one's rows across the tables.
    Bands,
}

/// How many rows each table of a band takes when a group of `rows` is laid
/// across `tables` tables: no table of a single row while another has several.
pub fn band_rows(rows: usize, tables: usize) -> usize {
    let tables = tables.min(rows.div_ceil(2)).max(1);
    rows.div_ceil(tables).max(1)
}

/// Whole groups side by side where that leaves the columns about even, or
/// where laying each group's rows across the width would come out taller;
/// otherwise each group's rows across the width, so that a short group does
/// not leave the space under it empty.
pub fn arrange(rows: &[usize], tables: usize) -> Arrangement {
    if tables <= 1 || rows.len() <= 1 {
        return Arrangement::Columns(vec![rows.len()]);
    }
    // Each group's rows plus its header and the gap under it.
    let weights = rows.iter().map(|count| count + 2).collect::<Vec<_>>();
    let bands = rows
        .iter()
        .map(|count| band_rows(*count, tables) + 2)
        .sum::<usize>();
    let (tallest, runs) = balance(&weights, tables);
    let mut taken = 0;
    let shortest = runs
        .iter()
        .map(|run| {
            let height = weights[taken..taken + run].iter().sum::<usize>();
            taken += run;
            height
        })
        .min()
        .unwrap_or(0);
    let (part, whole) = EVEN_COLUMNS;
    let even = shortest * whole >= tallest * part;
    if runs.len() == tables && (even || tallest < bands) {
        Arrangement::Columns(runs)
    } else {
        Arrangement::Bands
    }
}

/// How tables are drawn in the width there is: how many stand side by side
/// and how wide each column of figures is. Columns are as wide as their
/// text, so a name and its figures sit as close as the width allows.
#[derive(Debug, PartialEq)]
pub struct Sheet {
    /// Tables side by side.
    pub tables: usize,
    /// The widest a table is drawn, where the width would allow more.
    pub limit: Option<f32>,
    /// The width of each column of figures.
    pub cells: Vec<f32>,
    /// Figures go under the name instead of beside it.
    pub stacked: bool,
}

impl Sheet {
    /// Fits tables whose widest name is `name` wide and whose columns of
    /// figures are `cells` wide into `width`, at most `most` side by side.
    /// Width left over goes evenly to the columns of figures, which are
    /// right-aligned: every column then moves equally far from the last.
    pub fn fit(width: f32, name: f32, cells: &[f32], most: usize) -> Self {
        let figures = cells.iter().sum::<f32>() + CELL_GAP * cells.len() as f32;
        let natural = name + figures;
        let most = most.max(1);
        let tables =
            (((width + GROUP_GAP) / (natural + GROUP_GAP)).floor() as usize).clamp(1, most);
        let share = (width - GROUP_GAP * (tables - 1) as f32) / tables as f32;
        let limit =
            (tables == most && share > natural * TABLE_STRETCH).then_some(natural * TABLE_STRETCH);
        let each = limit.unwrap_or(share);
        let spare = ((each - natural) / cells.len().max(1) as f32).max(0.);
        Self {
            tables,
            limit,
            cells: cells.iter().map(|cell| (cell + spare).floor()).collect(),
            stacked: each < figures + name * NAME_SQUEEZE,
        }
    }

    /// The widest of `texts` as measured by `measure`, with a pixel to spare.
    pub fn widest<'a>(
        texts: impl IntoIterator<Item = &'a str>,
        mut measure: impl FnMut(&str) -> f32,
    ) -> f32 {
        texts
            .into_iter()
            .map(|text| measure(text).ceil() + 1.)
            .fold(0., f32::max)
    }
}

pub fn reason_list(reasons: &[&str]) -> String {
    reasons
        .iter()
        .map(|reason| argus_core::i18n::text(&format!("performance.disk.reason.{reason}")))
        .collect::<Vec<_>>()
        .join(&argus_core::i18n::text("common.listSeparator"))
}

/// One row of the SMART table: the reading and the field as the drive stores it.
pub struct Attribute {
    pub name: String,
    pub value: String,
    pub raw: String,
    pub alert: bool,
}

pub fn attribute(key: &str, value: String, raw: String) -> Attribute {
    Attribute {
        name: argus_core::i18n::text(&format!("performance.disk.attribute.{key}")),
        value,
        raw,
        alert: false,
    }
}

/// The SMART/health log's fields in three groups: health, usage and
/// temperature, raw values in hexadecimal where `hex`.
pub fn attributes(health: &NvmeHealth, hex: bool) -> Vec<(&'static str, Vec<Attribute>)> {
    let bits = u64::from(health.critical_warning);
    let raw = |counter: DiskCounter| raw_number(counter.0, hex);
    let warnings = WARNINGS
        .iter()
        .filter(|(bit, ..)| bits & bit != 0)
        .map(|(_, reason, _)| *reason)
        .collect::<Vec<_>>();
    let warning_value = if !warnings.is_empty() {
        reason_list(&warnings)
    } else if bits & RESERVED_WARNINGS != 0 {
        argus_core::i18n::text("performance.disk.reason.other")
    } else {
        argus_core::i18n::text("performance.disk.noWarnings")
    };
    let warning_raw = if hex {
        format!("0x{:02X}", health.critical_warning)
    } else {
        raw_number(health.critical_warning, hex)
    };
    let mut state = vec![Attribute {
        name: argus_core::i18n::text("performance.disk.attribute.criticalWarning"),
        value: warning_value,
        raw: warning_raw,
        alert: bits != 0,
    }];
    let spare = health.available_spare_percent;
    let threshold = health.spare_threshold_percent;
    state.push(Attribute {
        name: argus_core::i18n::text("performance.disk.attribute.availableSpare"),
        value: spare.map(percent).unwrap_or_else(missing),
        raw: raw_known(spare, hex),
        alert: spare.zip(threshold).is_some_and(|(s, t)| s < t),
    });
    state.push(attribute(
        "spareThreshold",
        threshold.map(percent).unwrap_or_else(missing),
        raw_known(threshold, hex),
    ));
    state.push(Attribute {
        name: argus_core::i18n::text("performance.disk.attribute.percentageUsed"),
        value: percent(health.percentage_used),
        raw: raw_number(health.percentage_used, hex),
        alert: u64::from(health.remaining_life_percent) <= WORN_PERCENT,
    });
    state.push(Attribute {
        name: argus_core::i18n::text("performance.disk.attribute.mediaErrors"),
        value: grouped(health.media_errors.0),
        raw: raw(health.media_errors),
        alert: health.media_errors.0 > 0,
    });
    let units = ByteUnit::current();
    let bytes = |value: Option<DiskCounter>| {
        value
            .map(|value| units.size(counter(value)))
            .unwrap_or_else(missing)
    };
    let usage = vec![
        attribute(
            "dataUnitsRead",
            bytes(health.host_read_bytes),
            raw(health.data_units_read),
        ),
        attribute(
            "dataUnitsWritten",
            bytes(health.host_written_bytes),
            raw(health.data_units_written),
        ),
        attribute(
            "hostReadCommands",
            grouped(health.host_read_commands.0),
            raw(health.host_read_commands),
        ),
        attribute(
            "hostWriteCommands",
            grouped(health.host_write_commands.0),
            raw(health.host_write_commands),
        ),
        attribute(
            "controllerBusyTime",
            with_unit(grouped(health.controller_busy_minutes.0), "minutes"),
            raw(health.controller_busy_minutes),
        ),
        attribute(
            "powerCycles",
            grouped(health.power_cycles.0),
            raw(health.power_cycles),
        ),
        attribute(
            "powerOnHours",
            with_unit(grouped(health.power_on_hours.0), "hours"),
            raw(health.power_on_hours),
        ),
        attribute(
            "unsafeShutdowns",
            grouped(health.unsafe_shutdowns.0),
            raw(health.unsafe_shutdowns),
        ),
        // A lifetime count that also grows with commands the drive does not
        // support: not a sign of its health.
        attribute(
            "errorLogEntries",
            grouped(health.error_log_entries.0),
            raw(health.error_log_entries),
        ),
    ];
    let mut temperature = vec![attribute(
        "compositeTemperature",
        celsius(health.temperature.celsius),
        raw_number(health.temperature.kelvin, hex),
    )];
    // Slots the drive leaves unreported are left out; their numbers stay.
    for (slot, sensor) in health.temperature_sensors.iter().enumerate() {
        if sensor.celsius.is_some() {
            temperature.push(Attribute {
                name: tr!("performance.disk.attribute.sensor", index = slot + 1),
                value: celsius(sensor.celsius),
                raw: raw_number(sensor.kelvin, hex),
                alert: false,
            });
        }
    }
    for (key, minutes) in [
        ("warningTemperatureTime", health.warning_temperature_minutes),
        (
            "criticalTemperatureTime",
            health.critical_temperature_minutes,
        ),
    ] {
        temperature.push(attribute(
            key,
            with_unit(grouped(minutes), "minutes"),
            raw_number(minutes, hex),
        ));
    }
    if let Some(thermal) = &health.thermal_management {
        for (level, transitions) in [
            (1, thermal.threshold1_transitions),
            (2, thermal.threshold2_transitions),
        ] {
            temperature.push(Attribute {
                name: tr!(
                    "performance.disk.attribute.thermalTransitions",
                    index = level
                ),
                value: grouped(transitions),
                raw: raw_number(transitions, hex),
                alert: false,
            });
        }
        for (level, seconds) in [
            (1, thermal.threshold1_seconds),
            (2, thermal.threshold2_seconds),
        ] {
            temperature.push(Attribute {
                name: tr!("performance.disk.attribute.thermalTime", index = level),
                value: with_unit(grouped(seconds), "seconds"),
                raw: raw_number(seconds, hex),
                alert: false,
            });
        }
    }
    vec![
        ("health", state),
        ("usage", usage),
        ("temperature", temperature),
    ]
}

// ---- Legacy ATA / SCSI SMART ----------------------------------------------------

/// An ATA attribute's six raw bytes (least significant first) as one
/// number: all twelve digits in hexadecimal, or decimal in the regional
/// grouping, as CrystalDiskInfo reads them.
pub fn raw_bytes(bytes: &[u8; 6], hex: bool) -> String {
    if hex {
        format!(
            "0x{}",
            bytes
                .iter()
                .rev()
                .map(|byte| format!("{byte:02X}"))
                .collect::<String>()
        )
    } else {
        let number = bytes
            .iter()
            .rev()
            .fold(0u64, |sum, byte| (sum << 8) | u64::from(*byte));
        regional::digits(&number.to_string())
    }
}

// Only the two firmware-qualified Marvell profiles use this set. The same
// IDs on SMI, Intel and other SanDisk devices can mean unrelated things.
fn sandisk_attribute(id: u8) -> Option<&'static str> {
    Some(match id {
        165 => "performance.disk.ata.totalErase",
        166 => "performance.disk.ata.minErase",
        167 => "performance.disk.ata.minBadPerDie",
        168 => "performance.disk.ata.maxErase",
        169 => "performance.disk.ata.badBlocks",
        // #1010: as CrystalDiskInfo names it. The drive's count is the same
        // as that of its reallocated blocks.
        170 => "performance.disk.ata.grownBadBlocks",
        171 => "performance.disk.ata.programFails",
        172 => "performance.disk.ata.eraseFails",
        173 => "performance.disk.ata.avgErase",
        212 => "performance.disk.ata.phyErrors",
        232 => "performance.disk.spare",
        233 => "performance.disk.ata.nandWrites",
        234 => "performance.disk.ata.wearBc",
        244 => "performance.disk.ata.throttling",
        _ => return None,
    })
}

/// The name of the ATA attribute `id`: the reading the drive's family is
/// known to keep there (`health`), else what the number usually stands for.
pub fn ata_name(id: u8, health: Option<&AtaHealth>) -> String {
    let source = health.and_then(|health| health.attributes.iter().find(|source| source.id == id));
    if let Some(source) = source {
        let key = match source.metric {
            AtaMetric::RemainingLife => "performance.disk.ata.lifeIndicator",
            AtaMetric::AvailableSpare => "performance.disk.spare",
            AtaMetric::HostRead => "performance.disk.totalRead",
            AtaMetric::HostWritten => "performance.disk.totalWritten",
            AtaMetric::PowerOnHours => "performance.disk.powerOnHours",
            AtaMetric::PowerCycles => "performance.disk.powerCycles",
            AtaMetric::UnsafeShutdowns => "performance.disk.unsafeShutdowns",
            AtaMetric::UncorrectableErrors => "performance.disk.uncorrectableErrors",
            AtaMetric::Temperature => "performance.disk.ata.temperature",
            AtaMetric::StartStopCount => "performance.disk.ata.startStop",
            AtaMetric::LoadCycleCount => "performance.disk.ata.loadCycles",
            AtaMetric::ReallocatedSectors => "performance.disk.ata.reallocated",
            AtaMetric::PendingSectors => "performance.disk.ata.pending",
            AtaMetric::OfflineUncorrectable => "performance.disk.ata.offlineUncorrectable",
            AtaMetric::InterfaceCrcErrors => "performance.disk.ata.crc",
        };
        return argus_core::i18n::text(key);
    }
    if health.is_some_and(|h| h.sandisk_marvell)
        && let Some(key) = sandisk_attribute(id)
    {
        return argus_core::i18n::text(key);
    }
    let key = match id {
        1 => "readErrors",
        3 => "spinUp",
        4 => "startStop",
        5 => "reallocated",
        7 => "seekErrors",
        9 => "powerOn",
        10 => "spinRetry",
        12 => "powerCycles",
        184 => "endToEnd",
        187 => "uncorrectable",
        188 => "timeout",
        190 => "airflow",
        191 => "shock",
        192 => "retract",
        193 => "loadCycles",
        194 => "temperature",
        196 => "reallocationEvents",
        197 => "pending",
        198 => "offlineUncorrectable",
        199 => "crc",
        _ => "vendor",
    };
    argus_core::i18n::text(&format!("performance.disk.ata.{key}"))
}

/// Whether the drive predicts its failure: its own verdict (SMART RETURN
/// STATUS or Windows' prediction) where that came back. USB bridges often
/// lose the registers that carry it; then, as smartmontools does, the
/// attribute check stands in, since the drive fails SMART exactly when a
/// pre-failure attribute reaches its threshold (`failing`). Without any
/// threshold there is nothing to check against.
pub fn predicted_failure(health: &SmartHealth) -> Option<bool> {
    health.predict_failure.or_else(|| {
        let attributes = &health.attributes;
        attributes
            .iter()
            .any(|attribute| attribute.threshold.is_some())
            .then(|| attributes.iter().any(|attribute| attribute.failing))
    })
}

/// The condition of a drive read over ATA or SCSI and the reasons for it,
/// from its own verdict (`health`) and the readings decoded for its family
/// (`summary`), where there are any.
pub fn assess_legacy(
    health: &SmartHealth,
    summary: Option<&AtaHealth>,
) -> (&'static str, Vec<&'static str>) {
    let mut reasons = Vec::new();
    let counted = |count: Option<DiskCounter>| count.is_some_and(|count| count.0 > 0);
    let spare_low = summary.is_some_and(|summary| {
        summary
            .available_spare_percent
            .zip(summary.spare_threshold_percent)
            .is_some_and(|(spare, threshold)| spare < threshold)
    });
    if spare_low {
        reasons.push("spare");
    }
    if let Some(summary) = summary {
        if summary
            .remaining_life_percent
            .is_some_and(|life| u64::from(life) <= WORN_PERCENT)
        {
            reasons.push("worn");
        }
        if counted(summary.uncorrectable_errors) {
            reasons.push("uncorrectableErrors");
        }
        for (count, reason) in [
            (summary.reallocated_sectors, "reallocated"),
            (summary.pending_sectors, "pending"),
            (summary.offline_uncorrectable, "offlineUncorrectable"),
        ] {
            if counted(count) {
                reasons.push(reason);
            }
        }
    }
    let predicted = predicted_failure(health);
    let state = if predicted == Some(true) || spare_low {
        "bad"
    } else if !reasons.is_empty() {
        "caution"
    } else if predicted == Some(false) {
        "good"
    } else {
        "unknown"
    };
    (state, reasons)
}

/// What the health readings were read through, as the cards say it.
pub fn source(source: SmartSource) -> String {
    argus_core::i18n::text(&format!("performance.disk.sources.{}", source.as_str()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sandisk_raw_labels_are_limited_to_known_attribute_ids() {
        for id in [
            165, 166, 167, 168, 169, 170, 171, 172, 173, 212, 232, 233, 234, 244,
        ] {
            assert!(sandisk_attribute(id).is_some());
        }
        for id in [5, 174, 187, 194, 230, 241, 242, 255] {
            assert!(sandisk_attribute(id).is_none());
        }
    }
    use argus_core::hardware::disk_details::{AtaAttribute, NvmeTemperature};
    use serde_json::json;

    #[test]
    fn iscsi_bus_has_its_interface_name() {
        assert_eq!(interface("iscsi"), "iSCSI");
    }

    #[test]
    fn iscsi_bus_is_shown_without_inventing_an_unknown_media_kind() {
        let mut disk = DiskInfo::default();
        disk.bus = "nvme";
        disk.ssd = Some(true);
        assert_eq!(disk_kind(&disk), "SSD (NVMe)");
        disk.bus = "iscsi";
        assert_eq!(disk_kind(&disk), "SSD (iSCSI)");
        disk.ssd = Some(false);
        assert_eq!(disk_kind(&disk), "HDD (iSCSI)");
        disk.ssd = None;
        assert_eq!(disk_kind(&disk), "(iSCSI)");
        // Neither known: nothing, rather than empty brackets.
        disk.bus = "";
        assert_eq!(disk_kind(&disk), "");
    }

    #[test]
    fn romex_ramdisk_has_a_medium_even_without_seek_penalty_data() {
        crate::catalog::register();
        let mut disk = DiskInfo::default();
        disk.bus = "other";
        disk.model = "Romex RAMDISK".into();
        assert_eq!(
            disk_kind(&disk),
            argus_core::i18n::text("performance.disk.ramDisk")
        );
        disk.model = "Contoso RAMDISK Backup".into();
        assert!(disk_kind(&disk).is_empty());
    }

    #[test]
    fn a_usb_link_names_the_fastest_only_when_running_slower() {
        crate::catalog::register();
        let link = |speed, capable| UsbLink {
            speed,
            super_speed_capable: capable,
            super_speed_plus: None,
            super_speed_plus_capable: None,
            lane_mbps: None,
            lanes: None,
        };
        assert_eq!(
            usb_link(link(UsbSpeed::Super, Some(true))),
            "USB 3 · ≥ 5 Gbps"
        );
        assert_eq!(usb_link(link(UsbSpeed::High, None)), "USB 2.0 · 480 Mbps");
        let slow = usb_link(link(UsbSpeed::High, Some(true)));
        assert!(slow.contains("USB 2.0 · 480 Mbps") && slow.contains("USB 3 · ≥ 5 Gbps"));
    }

    #[test]
    fn a_super_speed_plus_link_names_its_usb_3_2_mode() {
        let link = |plus, capable, lane, lanes| UsbLink {
            speed: UsbSpeed::Super,
            super_speed_capable: Some(true),
            super_speed_plus: Some(plus),
            super_speed_plus_capable: Some(capable),
            lane_mbps: lane,
            lanes,
        };
        assert_eq!(
            usb_link(link(false, false, None, None)),
            "USB 3.2 Gen 1 · 5 Gbps"
        );
        assert_eq!(
            usb_link(link(true, true, Some(10_000), Some(1))),
            "USB 3.2 Gen 2 · 10 Gbps"
        );
        assert_eq!(
            usb_link(link(true, true, Some(10_000), Some(2))),
            "USB 3.2 Gen 2×2 · 20 Gbps"
        );
        assert_eq!(
            usb_link(link(true, true, Some(5000), Some(2))),
            "USB 3.2 Gen 1×2 · 10 Gbps"
        );
        assert_eq!(usb_link(link(true, true, None, None)), "USB 3 · ≥ 10 Gbps");
        // A 10 Gbps device on a 5 Gbps port is held back; its rate stays exact.
        let slow = link(false, true, None, None);
        assert!(slow.slower_than_capable());
        assert_eq!(super_speed(slow), "USB 3.2 Gen 1 · 5 Gbps");
    }

    #[test]
    fn manufacturer_serial_precedes_namespace_and_bridge_identity() {
        let windows = "0000_0000_0000_0000_0123_4567_89AB_CDEF.";
        let mut details: DiskDetails = serde_json::from_value(json!({
            "identity": {"serialNumber": windows},
            "nvmeIdentity": {
                "serialNumber": "  0000FactorySN  ",
                "volatileWriteCache": false,
                "datasetManagement": false,
            },
            "ataIdentity": {"serialNumber": "AtaSN"},
        }))
        .unwrap();
        let serial = IdentityText::SerialNumber;
        assert_eq!(identity_text(&details, serial), Some("0000FactorySN"));
        details.nvme_identity.as_mut().unwrap().serial_number = Some(" ".into());
        assert_eq!(identity_text(&details, serial), Some("AtaSN"));
        details.ata_identity = None;
        assert_eq!(identity_text(&details, serial), Some(windows));
    }

    /// A log with nothing to say against the drive, its counters at zero and
    /// no sensor reporting.
    fn healthy() -> NvmeHealth {
        let zero = DiskCounter(0);
        let unreported = NvmeTemperature {
            kelvin: 0,
            celsius: None,
        };
        NvmeHealth {
            scope: "controller".into(),
            critical_warning: 0,
            temperature: unreported,
            available_spare_percent: Some(100),
            spare_threshold_percent: Some(1),
            percentage_used: 2,
            remaining_life_percent: 98,
            data_units_read: zero,
            data_units_written: zero,
            host_read_bytes: None,
            host_written_bytes: None,
            host_read_commands: zero,
            host_write_commands: zero,
            controller_busy_minutes: zero,
            power_cycles: zero,
            power_on_hours: zero,
            unsafe_shutdowns: zero,
            media_errors: zero,
            error_log_entries: zero,
            warning_temperature_minutes: 0,
            critical_temperature_minutes: 0,
            temperature_sensors: [unreported; 8],
            thermal_management: None,
        }
    }

    fn reading(kelvin: u16, celsius: f32) -> NvmeTemperature {
        NvmeTemperature {
            kelvin,
            celsius: Some(celsius),
        }
    }

    #[test]
    fn a_quiet_log_is_good() {
        assert_eq!(assess(&healthy()), (Condition::Good, vec![]));
    }

    #[test]
    fn temperature_meter_distinguishes_warning_and_critical_thresholds() {
        assert_eq!(
            temperature_condition(Some(49.), Some(90.), Some(95.)),
            Some(Condition::Good)
        );
        assert_eq!(
            temperature_condition(Some(90.), Some(90.), Some(95.)),
            Some(Condition::Caution)
        );
        assert_eq!(
            temperature_condition(Some(95.), Some(90.), Some(95.)),
            Some(Condition::Bad)
        );
        assert_eq!(
            temperature_condition(Some(96.), None, Some(95.)),
            Some(Condition::Bad)
        );
        assert_eq!(temperature_condition(None, Some(90.), Some(95.)), None);
        assert_eq!(
            temperature_condition(Some(49.), None, None),
            Some(Condition::Good)
        );
    }

    #[test]
    fn warnings_are_weighed_apart_from_remaining_life() {
        let mut health = healthy();
        health.critical_warning = 0x02;
        assert_eq!(assess(&health), (Condition::Caution, vec!["temperature"]));
        health.critical_warning = 0x0c;
        assert_eq!(
            assess(&health),
            (Condition::Bad, vec!["reliability", "readOnly"])
        );
        health.critical_warning = 0x40;
        assert_eq!(assess(&health), (Condition::Caution, vec!["other"]));
    }

    #[test]
    fn spare_errors_and_wear_are_read_from_the_counters() {
        let mut health = healthy();
        health.available_spare_percent = Some(0);
        health.spare_threshold_percent = Some(10);
        assert_eq!(assess(&health), (Condition::Bad, vec!["spare"]));
        // The drive's own bit names the spare once.
        health.critical_warning = 0x01;
        assert_eq!(assess(&health), (Condition::Bad, vec!["spare"]));
        let mut health = healthy();
        health.media_errors = DiskCounter(3);
        health.remaining_life_percent = 0;
        assert_eq!(
            assess(&health),
            (Condition::Caution, vec!["mediaErrors", "worn"])
        );
    }

    #[test]
    fn counters_group_exactly_beyond_double_precision() {
        assert_eq!(grouped(0u8), "0");
        assert_eq!(grouped(1_195_008_152u32), regional::digits("1195008152"));
        assert_eq!(
            grouped(u128::MAX),
            regional::digits("340282366920938463463374607431768211455")
        );
        assert_eq!(grouped(3799u16), regional::digits("3799"));
        // A count the drive does not tell is marked, not shown as none.
        assert_eq!(grouped_known(Some(3799u16)), grouped(3799u16));
        assert_eq!(grouped_known(None::<u8>), missing());
    }

    #[test]
    fn groups_fill_columns_in_order_and_evenly() {
        // Health, usage and temperature of a drive with two sensors.
        assert_eq!(balance(&[8, 10, 13], 2), (18, vec![2, 1]));
        assert_eq!(balance(&[8, 10, 13], 3), (13, vec![1, 1, 1]));
        assert_eq!(balance(&[8, 10, 13], 1), (31, vec![3]));
        assert_eq!(balance(&[8, 10, 20], 2), (20, vec![2, 1]));
        assert_eq!(balance(&[20, 4, 4], 2), (20, vec![1, 2]));
    }

    #[test]
    fn groups_stand_side_by_side_only_where_the_columns_come_out_even() {
        // Health, usage and temperature of a drive with two sensors: a column
        // each, but in two columns a third of one would stay empty.
        assert_eq!(arrange(&[6, 8, 9], 3), Arrangement::Columns(vec![1, 1, 1]));
        assert_eq!(arrange(&[6, 8, 9], 2), Arrangement::Bands);
        assert_eq!(arrange(&[6, 8, 9], 1), Arrangement::Columns(vec![3]));
        // Eight sensors: temperature fills one column of two, and towers
        // over the other groups in three.
        assert_eq!(arrange(&[6, 8, 15], 2), Arrangement::Columns(vec![2, 1]));
        assert_eq!(arrange(&[6, 8, 15], 3), Arrangement::Bands);
        // A somewhat shorter group still gets its column.
        assert_eq!(arrange(&[6, 8, 5], 3), Arrangement::Columns(vec![1, 1, 1]));
        // Uneven, yet across the width the three bands would stand taller
        // than the tallest column and part each group's related rows.
        assert_eq!(arrange(&[5, 9, 9], 3), Arrangement::Columns(vec![1, 1, 1]));
        assert_eq!(arrange(&[3, 9, 9], 3), Arrangement::Columns(vec![1, 1, 1]));
    }

    #[test]
    fn bands_spread_rows_without_a_lone_row_table() {
        assert_eq!(band_rows(5, 3), 2);
        assert_eq!(band_rows(9, 3), 3);
        assert_eq!(band_rows(3, 3), 2);
        assert_eq!(band_rows(1, 3), 1);
        assert_eq!(band_rows(0, 3), 1);
    }

    #[test]
    fn tables_fit_by_their_text_and_share_the_spare_width() {
        // A 120 px name, two 80 px columns of figures and their gaps: 304 px.
        let fit = |width, most| Sheet::fit(width, 120., &[80., 80.], most);
        let one = fit(500., 3);
        assert_eq!((one.tables, one.limit, one.stacked), (1, None, false));
        assert_eq!(one.cells, [178., 178.]);
        // A second table once both and the gap between them fit.
        assert_eq!(fit(635., 3).tables, 1);
        assert_eq!(fit(636., 3).tables, 2);
        let three = fit(968., 3);
        assert_eq!((three.tables, three.limit), (3, None));
        assert_eq!(three.cells, [80., 80.]);
        // With no further table to make room for, twice its text at most.
        let wide = fit(2000., 3);
        assert_eq!((wide.tables, wide.limit), (3, Some(608.)));
        assert_eq!(wide.cells, [232., 232.]);
        assert_eq!(fit(1800., 3).limit, None);
        assert_eq!(fit(2000., 1).limit, Some(608.));
        assert_eq!(fit(630., 3).limit, None);
    }

    #[test]
    fn narrow_tables_wrap_names_before_putting_figures_under_them() {
        // The figures take 184 px; names may wrap down to 72 px.
        let fit = |width| Sheet::fit(width, 120., &[80., 80.], 3);
        assert!(!fit(303.).stacked);
        assert_eq!(fit(303.).cells, [80., 80.]);
        assert!(!fit(256.).stacked);
        assert!(fit(255.).stacked);
    }

    #[test]
    fn columns_are_as_wide_as_their_measured_text() {
        // 10 px per character, and a pixel to spare.
        let widest =
            |texts: &[&str]| Sheet::widest(texts.iter().copied(), |text| text.len() as f32 * 10.);
        assert_eq!(widest(&["short", "twelve_chars"]), 121.);
        assert_eq!(widest(&[]), 0.);
        let figures = widest(&["1234567"]);
        let sheet = Sheet::fit(500., 121., &[figures, figures], 3);
        assert_eq!(sheet.tables, 1);
        assert!(!sheet.stacked);
    }

    #[test]
    fn links_name_the_generation_and_width() {
        let rate = |generation, lanes| Some(PcieLinkRate { generation, lanes });
        assert_eq!(link(rate(4, 4)).as_deref(), Some("PCIe 4.0 ×4"));
        assert!(link(rate(0, 4)).is_none());
        assert!(link(None).is_none());
        assert_eq!(sector(512), "512 B");
        assert_eq!(sector(4096), "4 KB");
    }

    #[test]
    fn unreported_sensor_slots_are_left_out() {
        let mut health = healthy();
        health.temperature = reading(324, 50.85);
        health.temperature_sensors[0] = reading(324, 50.85);
        health.temperature_sensors[2] = reading(316, 42.85);
        let groups = attributes(&health, false);
        let (_, temperature) = &groups[2];
        let raw = temperature
            .iter()
            .map(|row| row.raw.as_str())
            .collect::<Vec<_>>();
        assert_eq!(&raw[..3], ["324", "324", "316"]);
        assert!(groups[0].1[0].raw == "0" && !groups[0].1[0].alert);
    }

    #[test]
    fn raw_values_read_in_either_radix_exactly() {
        crate::catalog::register();
        let mut health = healthy();
        health.temperature = reading(316, 42.85);
        health.temperature_sensors[0] = reading(318, 44.85);
        health.data_units_read = DiskCounter(u128::MAX);
        health.host_read_commands = DiskCounter(4_682_608_950);
        health.host_write_commands = DiskCounter(7_587_070_865);
        health.controller_busy_minutes = DiskCounter(16_494);
        health.power_cycles = DiskCounter(1_080);
        health.power_on_hours = DiskCounter(38_505);
        health.unsafe_shutdowns = DiskCounter(234);
        health.warning_temperature_minutes = 12;
        health.critical_temperature_minutes = 3;
        health.thermal_management =
            Some(argus_core::hardware::disk_details::NvmeThermalManagement {
                threshold1_transitions: 5,
                threshold2_transitions: 0,
                threshold1_seconds: 580,
                threshold2_seconds: 0,
            });
        let flatten = |hex: bool| {
            attributes(&health, hex)
                .into_iter()
                .flat_map(|(_, rows)| rows)
                .collect::<Vec<_>>()
        };
        let (decimal_rows, hexadecimal_rows) = (flatten(false), flatten(true));
        // Every label and formatted value must resolve from the catalog and stay
        // unchanged when switching raw radix between decimal and hexadecimal.
        for (dec, hex) in decimal_rows.iter().zip(&hexadecimal_rows) {
            assert!(
                !dec.name.contains("performance.") && !dec.value.contains("performance."),
                "unresolved catalog key in row {:?} -> {:?}",
                dec.name,
                dec.value
            );
            assert_eq!(
                dec.value, hex.value,
                "changing raw radix altered value column for {:?}: {:?} vs {:?}",
                dec.name, dec.value, hex.value
            );
        }
        let decimal = decimal_rows
            .into_iter()
            .map(|row| row.raw)
            .collect::<Vec<_>>();
        let hexadecimal = hexadecimal_rows
            .into_iter()
            .map(|row| row.raw)
            .collect::<Vec<_>>();
        // The critical warning bits keep both digits in hexadecimal.
        assert_eq!(
            (decimal[0].as_str(), hexadecimal[0].as_str()),
            ("0", "0x00")
        );
        assert!(decimal.contains(&regional::digits(&u128::MAX.to_string())));
        assert!(hexadecimal.contains(&format!("0x{:X}", u128::MAX)));
        assert!(decimal.contains(&"316".to_owned()) && hexadecimal.contains(&"0x13C".to_owned()));
        assert_eq!(raw_number(12u8, true), "0xC");
        assert_eq!(raw_number(255u8, true), "0xFF");
        assert_eq!(raw_known(Some(255u8), true), "0xFF");
        for hex in [false, true] {
            assert_eq!(raw_known(None::<u8>, hex), missing(), "{hex}");
        }
    }

    #[test]
    fn raw_bytes_keep_all_six_bytes_and_leading_zeroes() {
        assert_eq!(raw_bytes(&[1, 2, 3, 4, 0, 0], true), "0x000004030201");
        assert_eq!(raw_bytes(&[255; 6], true), "0xFFFFFFFFFFFF");
        // Decimal reads all six bytes as one number, least significant first
        // (CrystalDiskInfo's 206158954529 for 0x003000080021).
        let digits = |number: u64| regional::digits(&number.to_string());
        assert_eq!(
            raw_bytes(&[0x21, 0, 8, 0, 0x30, 0], false),
            digits(206_158_954_529)
        );
        assert_eq!(raw_bytes(&[255; 6], false), digits(0xFFFF_FFFF_FFFF));
        assert_eq!(raw_bytes(&[0; 6], false), "0");
    }

    /// What a drive says of itself, with nothing but its verdict.
    fn verdict(predict_failure: Option<bool>) -> SmartHealth {
        SmartHealth {
            source: SmartSource::Ata,
            predict_failure,
            temperature_celsius: None,
            temperature_limit_celsius: None,
            attributes: Vec::new(),
            counters: Vec::new(),
            scsi_asc: None,
            scsi_ascq: None,
        }
    }

    fn life(percent: u8) -> AtaHealth {
        AtaHealth {
            remaining_life_percent: Some(percent),
            ..Default::default()
        }
    }

    #[test]
    fn su650_confirmed_firmware_reports_raw_life() {
        let mut disk: DiskDetails = serde_json::from_value(json!({
            "index": 0,
            "queriedAt": 0,
            "volumes": ["C:"],
            "viaService": true,
            "queries": [],
            "solidState": true,
            "identity": {
                "model": "ADATA SU650",
                "firmwareRevision": "XD0R024F",
                "bus": "sata",
                "busCode": 11,
                "removable": false
            },
            "smartHealth": {
                "source": "ata",
                "predictFailure": false,
                "attributes": [
                    { "id": 1, "flags": 0, "current": 100, "worst": 100, "threshold": 50, "raw": [0, 0, 0, 0, 0, 0], "failing": false },
                    { "id": 5, "flags": 0, "current": 100, "worst": 100, "threshold": 10, "raw": [64, 3, 0, 0, 0, 0], "failing": false },
                    { "id": 9, "flags": 0, "current": 100, "worst": 100, "threshold": 0, "raw": [250, 6, 0, 0, 0, 0], "failing": false },
                    { "id": 12, "flags": 0, "current": 100, "worst": 100, "threshold": 0, "raw": [180, 3, 0, 0, 0, 0], "failing": false },
                    { "id": 160, "flags": 0, "current": 100, "worst": 100, "threshold": 50, "raw": [64, 3, 0, 0, 0, 0], "failing": false },
                    { "id": 161, "flags": 0, "current": 100, "worst": 100, "threshold": 50, "raw": [98, 0, 0, 0, 0, 0], "failing": false },
                    { "id": 169, "flags": 0, "current": 100, "worst": 100, "threshold": 0, "raw": [98, 0, 0, 0, 0, 0], "failing": false },
                    { "id": 241, "flags": 0, "current": 100, "worst": 100, "threshold": 0, "raw": [200, 63, 2, 0, 0, 0], "failing": false },
                    { "id": 242, "flags": 0, "current": 100, "worst": 100, "threshold": 0, "raw": [132, 51, 4, 0, 0, 0], "failing": false }
                ],
                "counters": []
            }
        }))
        .unwrap();
        disk.refresh_ata_health();
        let summary = disk.ata_health.as_ref().unwrap();
        assert_eq!(summary.remaining_life_percent, Some(98));
        assert_eq!(
            summary.host_read_bytes.map(|count| count.0),
            Some(275_332 * 32 * 1024 * 1024)
        );
        assert_eq!(
            summary.host_written_bytes.map(|count| count.0),
            Some(147_400 * 32 * 1024 * 1024)
        );
    }

    #[test]
    fn sata_health_preserves_unknown_state_and_separates_wear_from_failure() {
        let passed = verdict(Some(false));
        assert_eq!(assess_legacy(&passed, Some(&life(90))).0, "good");
        assert_eq!(assess_legacy(&verdict(None), Some(&life(90))).0, "unknown");
        for percent in [0, 10] {
            assert_eq!(
                assess_legacy(&passed, Some(&life(percent))),
                ("caution", vec!["worn"])
            );
        }
        assert_eq!(
            assess_legacy(&verdict(Some(true)), Some(&life(90))).0,
            "bad"
        );
        let spare = AtaHealth {
            available_spare_percent: Some(5),
            spare_threshold_percent: Some(10),
            ..Default::default()
        };
        assert_eq!(assess_legacy(&passed, Some(&spare)), ("bad", vec!["spare"]));
        let errors = AtaHealth {
            uncorrectable_errors: Some(DiskCounter(2)),
            ..Default::default()
        };
        assert_eq!(
            assess_legacy(&passed, Some(&errors)),
            ("caution", vec!["uncorrectableErrors"])
        );
    }

    #[test]
    fn hdd_sector_warnings_do_not_turn_cable_counters_into_media_failures() {
        let passed = verdict(Some(false));
        let cable = AtaHealth {
            interface_crc_errors: Some(DiskCounter(100)),
            power_on_hours: Some(DiskCounter(80_000)),
            ..Default::default()
        };
        assert_eq!(assess_legacy(&passed, Some(&cable)), ("good", vec![]));
        let sectors = AtaHealth {
            reallocated_sectors: Some(DiskCounter(3)),
            pending_sectors: Some(DiskCounter(2)),
            offline_uncorrectable: Some(DiskCounter(1)),
            ..Default::default()
        };
        assert_eq!(
            assess_legacy(&passed, Some(&sectors)),
            (
                "caution",
                vec!["reallocated", "pending", "offlineUncorrectable"]
            )
        );
        assert_eq!(assess_legacy(&verdict(Some(true)), Some(&sectors)).0, "bad");
    }

    #[test]
    fn without_the_drives_verdict_the_thresholds_decide() {
        let attribute = |id, current, threshold, failing| AtaAttribute {
            id,
            flags: 0,
            current,
            worst: current,
            threshold,
            raw: [0; 6],
            failing,
        };
        // A USB bridge that returned the attributes and thresholds but not
        // the registers of SMART RETURN STATUS.
        let attributes = |failing: bool| SmartHealth {
            attributes: vec![
                attribute(5, 100, Some(5), false),
                attribute(1, 10, Some(16), failing),
            ],
            ..verdict(None)
        };
        assert_eq!(assess_legacy(&attributes(false), None).0, "good");
        assert_eq!(assess_legacy(&attributes(true), None).0, "bad");
        let sectors = AtaHealth {
            reallocated_sectors: Some(DiskCounter(1)),
            ..Default::default()
        };
        assert_eq!(
            assess_legacy(&attributes(false), Some(&sectors)),
            ("caution", vec!["reallocated"])
        );
        // Without thresholds nothing says the drive passes.
        let bare = SmartHealth {
            attributes: vec![attribute(5, 100, None, false)],
            ..verdict(None)
        };
        assert_eq!(assess_legacy(&bare, None).0, "unknown");
        // The drive's own verdict is not overruled.
        let failed = SmartHealth {
            predict_failure: Some(true),
            ..attributes(false)
        };
        assert_eq!(assess_legacy(&failed, None).0, "bad");
    }
}
