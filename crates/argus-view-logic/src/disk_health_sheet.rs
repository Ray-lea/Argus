//! Disk details SMART/health assessment, attribute table formatting, and
//! responsive multi-table [`Sheet`] layout solver.

use argus_core::tr;
use serde_json::Value;

use crate::model::{boolean, text, values};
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

/// Protocol identity describes the manufacturer's device. Windows' generic
/// serial can be a namespace identifier (NGUID/EUI64), so it is the fallback.
pub fn identity_text<'a>(details: &'a Value, field: &str) -> Option<&'a str> {
    ["nvmeIdentity", "ataIdentity", "scsiIdentity", "identity"]
        .into_iter()
        .filter_map(|source| details[source][field].as_str())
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

/// A 128-bit counter, sent as a decimal string.
pub fn counter(value: &Value) -> Option<f64> {
    value.as_str().and_then(|digits| digits.parse().ok())
}

/// A counter in the regional grouping pattern, exact at any length.
pub fn grouped(value: &Value) -> String {
    let digits = match value {
        Value::String(digits)
            if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) =>
        {
            digits.clone()
        }
        Value::Number(number) if number.is_u64() => number.to_string(),
        _ => return missing(),
    };
    regional::digits(&digits)
}

/// A raw field as the attribute tables show it: decimal in the regional
/// grouping, or hexadecimal where the reader asked for it (`diskRawHex`).
pub fn raw_number(value: &Value, hex: bool) -> String {
    if !hex {
        return grouped(value);
    }
    let number = match value {
        Value::String(digits) if digits.bytes().all(|b| b.is_ascii_digit()) => {
            digits.parse::<u128>().ok()
        }
        Value::Number(number) => number.as_u64().map(u128::from),
        _ => None,
    };
    number.map_or_else(missing, |number| format!("0x{number:X}"))
}

pub fn with_unit(value: String, unit: &str) -> String {
    if value == missing() {
        value
    } else {
        format!(
            "{value} {}",
            argus_core::i18n::text(&format!("performance.disk.unit.{unit}"))
        )
    }
}

pub fn percent(value: &Value) -> String {
    value
        .as_u64()
        .map(|v| format!("{v}%"))
        .unwrap_or_else(missing)
}

pub fn sata_link(value: &Value) -> Option<String> {
    value.as_f64().map(|speed| format!("SATA {speed} Gb/s"))
}

pub fn udma_link(value: &Value) -> Option<String> {
    let rate = [16, 25, 33, 44, 66, 100, 133].get(value.as_u64()? as usize)?;
    Some(format!("UDMA/{rate}"))
}

pub fn ata_standard(value: &Value) -> Option<String> {
    match value.as_u64()? {
        version @ 1..=7 => Some(format!("ATA/ATAPI-{version}")),
        8 => Some("ATA8-ACS".into()),
        version @ 9..=12 => Some(format!("ACS-{}", version - 7)),
        _ => None,
    }
}

pub fn celsius(value: &Value) -> String {
    value
        .as_f64()
        .map(|v| format!("{} °C", v.round()))
        .unwrap_or_else(missing)
}

pub fn sector(bytes: u64) -> String {
    ByteUnit::current().block(bytes)
}

/// "PCIe 4.0 ×4" from a link's generation and width.
pub fn link(rate: &Value) -> Option<String> {
    let generation = rate["generation"].as_u64().filter(|g| *g > 0)?;
    let lanes = rate["lanes"].as_u64().filter(|l| *l > 0)?;
    Some(format!("PCIe {generation}.0 ×{lanes}"))
}

pub fn interface(bus: &str) -> String {
    match bus {
        "nvme" => "NVMe".into(),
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

/// The local time of day of a Unix millisecond timestamp.
pub fn time_of_day(ms: u64) -> String {
    let offset = time::UtcOffset::current_local_offset().unwrap_or(time::UtcOffset::UTC);
    time::OffsetDateTime::from_unix_timestamp((ms / 1000) as i64)
        .map(|t| {
            let t = t.to_offset(offset);
            format!("{:02}:{:02}:{:02}", t.hour(), t.minute(), t.second())
        })
        .unwrap_or_else(|_| missing())
}

/// The drive's condition and the reasons for it, as keys under
/// `performance.disk.reason`: the controller's critical warnings, spare
/// below its threshold, unrecovered media errors and a worn-out endurance
/// estimate. The warning bits are kept apart from the remaining life.
pub fn assess(health: &Value) -> (Condition, Vec<&'static str>) {
    let bits = health["criticalWarning"].as_u64().unwrap_or(0);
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
    let below = health["availableSparePercent"]
        .as_u64()
        .zip(health["spareThresholdPercent"].as_u64())
        .is_some_and(|(spare, threshold)| spare < threshold);
    if below && bits & 0x01 == 0 {
        note("spare", Condition::Bad);
    }
    if counter(&health["mediaErrors"]).is_some_and(|errors| errors > 0.) {
        note("mediaErrors", Condition::Caution);
    }
    if health["remainingLifePercent"]
        .as_u64()
        .is_some_and(|life| life <= WORN_PERCENT)
    {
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

/// Whole groups side by side where that leaves the columns about even;
/// otherwise each group's rows across the width, so that a short group does
/// not leave the space under it empty.
pub fn arrange(rows: &[usize], tables: usize) -> Arrangement {
    if tables <= 1 || rows.len() <= 1 {
        return Arrangement::Columns(vec![rows.len()]);
    }
    // Each group's rows plus its header and the gap under it.
    let weights = rows.iter().map(|count| count + 2).collect::<Vec<_>>();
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
    if runs.len() == tables && shortest * whole >= tallest * part {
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

    /// Computes a [`Sheet`] given a text-width measurement callback.
    pub fn solve<'a>(
        width: f32,
        names: impl IntoIterator<Item = &'a str>,
        cell_columns: &[Vec<&'a str>],
        most: usize,
        mut measure: impl FnMut(&str) -> f32,
    ) -> Self {
        let name = Self::widest(names, &mut measure);
        let cells: Vec<f32> = cell_columns
            .iter()
            .map(|col| Self::widest(col.iter().copied(), &mut measure))
            .collect();
        Self::fit(width, name, &cells, most)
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
pub fn attributes(health: &Value, hex: bool) -> Vec<(&'static str, Vec<Attribute>)> {
    let bits = health["criticalWarning"].as_u64().unwrap_or(0);
    let raw = |key: &str| raw_number(&health[key], hex);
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
        argus_core::i18n::text("performance.disk.health.noWarnings")
    };
    let warning_raw = if hex {
        health["criticalWarning"]
            .as_u64()
            .map_or_else(missing, |b| format!("0x{b:02X}"))
    } else {
        raw("criticalWarning")
    };
    let mut state = vec![Attribute {
        name: argus_core::i18n::text("performance.disk.attribute.criticalWarning"),
        value: warning_value,
        raw: warning_raw,
        alert: bits != 0,
    }];
    let spare = health["availableSparePercent"].as_u64();
    let threshold = health["spareThresholdPercent"].as_u64();
    state.push(Attribute {
        name: argus_core::i18n::text("performance.disk.attribute.availableSpare"),
        value: percent(&health["availableSparePercent"]),
        raw: raw("availableSparePercent"),
        alert: spare.zip(threshold).is_some_and(|(s, t)| s < t),
    });
    state.push(attribute(
        "spareThreshold",
        percent(&health["spareThresholdPercent"]),
        raw("spareThresholdPercent"),
    ));
    state.push(Attribute {
        name: argus_core::i18n::text("performance.disk.attribute.percentageUsed"),
        value: percent(&health["percentageUsed"]),
        raw: raw("percentageUsed"),
        alert: health["remainingLifePercent"]
            .as_u64()
            .is_some_and(|life| life <= WORN_PERCENT),
    });
    state.push(Attribute {
        name: argus_core::i18n::text("performance.disk.attribute.mediaErrors"),
        value: grouped(&health["mediaErrors"]),
        raw: raw("mediaErrors"),
        alert: counter(&health["mediaErrors"]).is_some_and(|errors| errors > 0.),
    });
    state.push(attribute(
        "errorLogEntries",
        grouped(&health["errorLogEntries"]),
        raw("errorLogEntries"),
    ));
    let units = ByteUnit::current();
    let bytes = |key: &str| {
        counter(&health[key])
            .map(|v| units.size(v))
            .unwrap_or_else(missing)
    };
    let usage = vec![
        attribute(
            "dataUnitsRead",
            bytes("hostReadBytes"),
            raw("dataUnitsRead"),
        ),
        attribute(
            "dataUnitsWritten",
            bytes("hostWrittenBytes"),
            raw("dataUnitsWritten"),
        ),
        attribute(
            "hostReadCommands",
            raw("hostReadCommands"),
            raw("hostReadCommands"),
        ),
        attribute(
            "hostWriteCommands",
            raw("hostWriteCommands"),
            raw("hostWriteCommands"),
        ),
        attribute(
            "controllerBusyTime",
            with_unit(raw("controllerBusyMinutes"), "minutes"),
            raw("controllerBusyMinutes"),
        ),
        attribute("powerCycles", raw("powerCycles"), raw("powerCycles")),
        attribute(
            "powerOnHours",
            with_unit(raw("powerOnHours"), "hours"),
            raw("powerOnHours"),
        ),
        attribute(
            "unsafeShutdowns",
            raw("unsafeShutdowns"),
            raw("unsafeShutdowns"),
        ),
    ];
    let mut temperature = vec![attribute(
        "compositeTemperature",
        celsius(&health["temperature"]["celsius"]),
        raw_number(&health["temperature"]["kelvin"], hex),
    )];
    // Slots the drive leaves unreported are left out; their numbers stay.
    for (slot, sensor) in values(&health["temperatureSensors"]).iter().enumerate() {
        if sensor["celsius"].is_number() {
            temperature.push(Attribute {
                name: tr!("performance.disk.attribute.sensor", index = slot + 1),
                value: celsius(&sensor["celsius"]),
                raw: raw_number(&sensor["kelvin"], hex),
                alert: false,
            });
        }
    }
    temperature.push(attribute(
        "warningTemperatureTime",
        with_unit(raw("warningTemperatureMinutes"), "minutes"),
        raw("warningTemperatureMinutes"),
    ));
    temperature.push(attribute(
        "criticalTemperatureTime",
        with_unit(raw("criticalTemperatureMinutes"), "minutes"),
        raw("criticalTemperatureMinutes"),
    ));
    let thermal = &health["thermalManagement"];
    if thermal.is_object() {
        for level in [1, 2] {
            let field = format!("threshold{level}Transitions");
            temperature.push(Attribute {
                name: tr!(
                    "performance.disk.attribute.thermalTransitions",
                    index = level
                ),
                value: grouped(&thermal[&field]),
                raw: raw_number(&thermal[&field], hex),
                alert: false,
            });
        }
        for level in [1, 2] {
            let field = format!("threshold{level}Seconds");
            temperature.push(Attribute {
                name: tr!("performance.disk.attribute.thermalTime", index = level),
                value: with_unit(grouped(&thermal[&field]), "seconds"),
                raw: raw_number(&thermal[&field], hex),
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
pub fn raw_bytes(value: &Value, hex: bool) -> String {
    let Some(bytes) = value.as_array().filter(|bytes| bytes.len() == 6) else {
        return missing();
    };
    let Some(bytes) = bytes
        .iter()
        .map(|byte| byte.as_u64().filter(|byte| *byte <= 255))
        .collect::<Option<Vec<_>>>()
    else {
        return missing();
    };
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
        let number = bytes.iter().rev().fold(0u64, |sum, byte| (sum << 8) | byte);
        regional::digits(&number.to_string())
    }
}

pub fn ata_name(id: u64, details: &Value) -> String {
    if let Some(source) = values(&details["ataHealth"]["attributes"])
        .iter()
        .find(|source| source["id"].as_u64() == Some(id))
    {
        let key = match text(source, "metric") {
            "remainingLife" => "performance.disk.ata.lifeIndicator",
            "availableSpare" => "performance.disk.spare",
            "hostRead" => "performance.disk.totalRead",
            "hostWritten" => "performance.disk.totalWritten",
            "powerOnHours" => "performance.disk.powerOnHours",
            "powerCycles" => "performance.disk.powerCycles",
            "unsafeShutdowns" => "performance.disk.unsafeShutdowns",
            "uncorrectableErrors" => "performance.disk.uncorrectableErrors",
            "temperature" => "performance.disk.ata.temperature",
            "startStopCount" => "performance.disk.ata.startStop",
            "loadCycleCount" => "performance.disk.ata.loadCycles",
            "reallocatedSectors" => "performance.disk.ata.reallocated",
            "pendingSectors" => "performance.disk.ata.pending",
            "offlineUncorrectable" => "performance.disk.ata.offlineUncorrectable",
            "interfaceCrcErrors" => "performance.disk.ata.crc",
            _ => "performance.disk.ata.vendor",
        };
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
pub fn predicted_failure(health: &Value) -> Option<bool> {
    health["predictFailure"].as_bool().or_else(|| {
        let attributes = values(&health["attributes"]);
        attributes
            .iter()
            .any(|attribute| attribute["threshold"].is_u64())
            .then(|| {
                attributes
                    .iter()
                    .any(|attribute| boolean(attribute, "failing"))
            })
    })
}

pub fn assess_legacy(health: &Value, summary: &Value) -> (&'static str, Vec<&'static str>) {
    let mut reasons = Vec::new();
    let spare_low = summary["availableSparePercent"]
        .as_u64()
        .zip(summary["spareThresholdPercent"].as_u64())
        .is_some_and(|(spare, threshold)| spare < threshold);
    if spare_low {
        reasons.push("spare");
    }
    if summary["remainingLifePercent"]
        .as_u64()
        .is_some_and(|life| life <= WORN_PERCENT)
    {
        reasons.push("worn");
    }
    if counter(&summary["uncorrectableErrors"]).is_some_and(|count| count > 0.) {
        reasons.push("uncorrectableErrors");
    }
    for (field, reason) in [
        ("reallocatedSectors", "reallocated"),
        ("pendingSectors", "pending"),
        ("offlineUncorrectable", "offlineUncorrectable"),
    ] {
        if counter(&summary[field]).is_some_and(|count| count > 0.) {
            reasons.push(reason);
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

pub fn source(health: &Value) -> String {
    let key = match text(health, "source") {
        "ata" => "ata",
        "sat" => "sat",
        "scsi" => "scsi",
        _ => "windows",
    };
    argus_core::i18n::text(&format!("performance.disk.sources.{key}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn manufacturer_serial_precedes_namespace_and_bridge_identity() {
        let mut details = json!({"identity": {"serialNumber": "0000_0000_0000_0000_0123_4567_89AB_CDEF."},
            "nvmeIdentity": {"serialNumber": "  0000FactorySN  "}, "ataIdentity": {"serialNumber": "AtaSN"}});
        assert_eq!(
            identity_text(&details, "serialNumber"),
            Some("0000FactorySN")
        );
        details["nvmeIdentity"]["serialNumber"] = json!(" ");
        assert_eq!(identity_text(&details, "serialNumber"), Some("AtaSN"));
        details["ataIdentity"] = Value::Null;
        assert_eq!(
            identity_text(&details, "serialNumber"),
            details["identity"]["serialNumber"].as_str()
        );
    }

    fn healthy() -> Value {
        json!({
            "criticalWarning": 0,
            "availableSparePercent": 100,
            "spareThresholdPercent": 1,
            "percentageUsed": 2,
            "remainingLifePercent": 98,
            "mediaErrors": "0",
        })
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
        health["criticalWarning"] = json!(0x02);
        assert_eq!(assess(&health), (Condition::Caution, vec!["temperature"]));
        health["criticalWarning"] = json!(0x0c);
        assert_eq!(
            assess(&health),
            (Condition::Bad, vec!["reliability", "readOnly"])
        );
        health["criticalWarning"] = json!(0x40);
        assert_eq!(assess(&health), (Condition::Caution, vec!["other"]));
    }

    #[test]
    fn spare_errors_and_wear_are_read_from_the_counters() {
        let mut health = healthy();
        health["availableSparePercent"] = json!(0);
        health["spareThresholdPercent"] = json!(10);
        assert_eq!(assess(&health), (Condition::Bad, vec!["spare"]));
        // The drive's own bit names the spare once.
        health["criticalWarning"] = json!(0x01);
        assert_eq!(assess(&health), (Condition::Bad, vec!["spare"]));
        let mut health = healthy();
        health["mediaErrors"] = json!("3");
        health["remainingLifePercent"] = json!(0);
        assert_eq!(
            assess(&health),
            (Condition::Caution, vec!["mediaErrors", "worn"])
        );
    }

    #[test]
    fn counters_group_exactly_beyond_double_precision() {
        assert_eq!(grouped(&json!("0")), "0");
        assert_eq!(
            grouped(&json!("1195008152")),
            regional::digits("1195008152")
        );
        assert_eq!(
            grouped(&json!(u128::MAX.to_string())),
            regional::digits("340282366920938463463374607431768211455")
        );
        assert_eq!(grouped(&json!(3799)), regional::digits("3799"));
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
    fn solve_injects_text_width_measurement() {
        // 10 px per character (+ 1 px margin in Sheet::widest).
        let solved = Sheet::solve(
            500.,
            ["short", "twelve_chars"],
            &[vec!["1234567"], vec!["1234567"]],
            3,
            |text| text.len() as f32 * 10.,
        );
        assert_eq!(solved.tables, 1);
        assert!(!solved.stacked);
    }

    #[test]
    fn links_name_the_generation_and_width() {
        assert_eq!(
            link(&json!({"generation": 4, "lanes": 4})).as_deref(),
            Some("PCIe 4.0 ×4")
        );
        assert!(link(&json!({"generation": 0, "lanes": 4})).is_none());
        assert!(link(&Value::Null).is_none());
        assert_eq!(sector(512), "512 B");
        assert_eq!(sector(4096), "4 KB");
    }

    #[test]
    fn unreported_sensor_slots_are_left_out() {
        let mut health = healthy();
        health["temperature"] = json!({"kelvin": 324, "celsius": 50.85});
        health["temperatureSensors"] = json!([
            {"kelvin": 324, "celsius": 50.85},
            {"kelvin": 0, "celsius": null},
            {"kelvin": 316, "celsius": 42.85},
        ]);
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
        let mut health = healthy();
        health["temperature"] = json!({"kelvin": 316, "celsius": 42.85});
        health["dataUnitsRead"] = json!(u128::MAX.to_string());
        let raw = |hex: bool| {
            attributes(&health, hex)
                .into_iter()
                .flat_map(|(_, rows)| rows)
                .map(|row| row.raw)
                .collect::<Vec<_>>()
        };
        let (decimal, hexadecimal) = (raw(false), raw(true));
        // The critical warning bits keep both digits in hexadecimal.
        assert_eq!(
            (decimal[0].as_str(), hexadecimal[0].as_str()),
            ("0", "0x00")
        );
        assert!(decimal.contains(&regional::digits(&u128::MAX.to_string())));
        assert!(hexadecimal.contains(&format!("0x{:X}", u128::MAX)));
        assert!(decimal.contains(&"316".to_owned()) && hexadecimal.contains(&"0x13C".to_owned()));
        assert_eq!(raw_number(&json!("12"), true), "0xC");
        assert_eq!(raw_number(&json!(255), true), "0xFF");
        for value in [json!(null), json!("-1"), json!("1e3"), json!(-1)] {
            assert_eq!(raw_number(&value, true), missing(), "{value}");
        }
    }

    #[test]
    fn raw_bytes_keep_all_six_bytes_and_leading_zeroes() {
        assert_eq!(
            raw_bytes(&json!([1, 2, 3, 4, 0, 0]), true),
            "0x000004030201"
        );
        assert_eq!(
            raw_bytes(&json!([255, 255, 255, 255, 255, 255]), true),
            "0xFFFFFFFFFFFF"
        );
        // Decimal reads all six bytes as one number, least significant first
        // (CrystalDiskInfo's 206158954529 for 0x003000080021).
        let digits = |number: u64| regional::digits(&number.to_string());
        assert_eq!(
            raw_bytes(&json!([0x21, 0, 8, 0, 0x30, 0]), false),
            digits(206_158_954_529)
        );
        assert_eq!(
            raw_bytes(&json!([255, 255, 255, 255, 255, 255]), false),
            digits(0xFFFF_FFFF_FFFF)
        );
        assert_eq!(raw_bytes(&json!([0, 0, 0, 0, 0, 0]), false), "0");
        for value in [json!([1, 2, 3]), json!([256, 0, 0, 0, 0, 0]), json!(null)] {
            assert_eq!(raw_bytes(&value, false), missing(), "{value}");
        }
    }

    #[test]
    fn sata_health_preserves_unknown_state_and_separates_wear_from_failure() {
        let passed = json!({"predictFailure": false});
        assert_eq!(
            assess_legacy(&passed, &json!({"remainingLifePercent": 90})).0,
            "good"
        );
        assert_eq!(
            assess_legacy(&json!({}), &json!({"remainingLifePercent": 90})).0,
            "unknown"
        );
        for life in [0, 10] {
            assert_eq!(
                assess_legacy(&passed, &json!({"remainingLifePercent": life})),
                ("caution", vec!["worn"])
            );
        }
        assert_eq!(
            assess_legacy(
                &json!({"predictFailure": true}),
                &json!({"remainingLifePercent": 90})
            )
            .0,
            "bad"
        );
        assert_eq!(
            assess_legacy(
                &passed,
                &json!({"availableSparePercent": 5, "spareThresholdPercent": 10})
            ),
            ("bad", vec!["spare"])
        );
        assert_eq!(
            assess_legacy(&passed, &json!({"uncorrectableErrors": "2"})),
            ("caution", vec!["uncorrectableErrors"])
        );
    }

    #[test]
    fn hdd_sector_warnings_do_not_turn_cable_counters_into_media_failures() {
        let passed = json!({"predictFailure": false});
        assert_eq!(
            assess_legacy(
                &passed,
                &json!({"interfaceCrcErrors": "100", "powerOnHours": "80000"})
            ),
            ("good", vec![])
        );
        let sectors =
            json!({"reallocatedSectors": "3", "pendingSectors": "2", "offlineUncorrectable": "1"});
        assert_eq!(
            assess_legacy(&passed, &sectors),
            (
                "caution",
                vec!["reallocated", "pending", "offlineUncorrectable"]
            )
        );
        assert_eq!(
            assess_legacy(&json!({"predictFailure": true}), &sectors).0,
            "bad"
        );
    }

    #[test]
    fn without_the_drives_verdict_the_thresholds_decide() {
        // A USB bridge that returned the attributes and thresholds but not
        // the registers of SMART RETURN STATUS.
        let attributes = |failing: bool| {
            json!({"predictFailure": null, "attributes": [
                {"id": 5, "current": 100, "worst": 100, "threshold": 5, "failing": false},
                {"id": 1, "current": 10, "worst": 10, "threshold": 16, "failing": failing},
            ]})
        };
        assert_eq!(assess_legacy(&attributes(false), &json!({})).0, "good");
        assert_eq!(assess_legacy(&attributes(true), &json!({})).0, "bad");
        let sectors = json!({"reallocatedSectors": "1"});
        assert_eq!(
            assess_legacy(&attributes(false), &sectors),
            ("caution", vec!["reallocated"])
        );
        // Without thresholds nothing says the drive passes.
        let bare = json!({"attributes": [
            {"id": 5, "current": 100, "worst": 100, "threshold": null, "failing": false},
        ]});
        assert_eq!(assess_legacy(&bare, &json!({})).0, "unknown");
        // The drive's own verdict is not overruled.
        let mut failed = attributes(false);
        failed["predictFailure"] = json!(true);
        assert_eq!(assess_legacy(&failed, &json!({})).0, "bad");
    }
}
