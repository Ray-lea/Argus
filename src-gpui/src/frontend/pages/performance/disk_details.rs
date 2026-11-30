//! The disk details page: health, device information and protocol-specific SMART
//! log as cards, read once each time the page opens (`hardware::disk_details`).
//! After a session that ended with a read pending, the page waits to be asked
//! instead (`disk_reads`).
use super::*;
use widgets::ButtonExt as _;
mod legacy;

/// Protocol identity describes the manufacturer's device. Windows' generic
/// serial can be a namespace identifier (NGUID/EUI64), so it is the fallback.
fn identity_text<'a>(details: &'a Value, field: &str) -> Option<&'a str> {
    ["nvmeIdentity", "ataIdentity", "scsiIdentity", "identity"]
        .into_iter()
        .filter_map(|source| details[source][field].as_str())
        .map(str::trim)
        .find(|value| !value.is_empty())
}

/// Tiles under the health card's title: three a row where each gets this
/// much, else one a row (two would leave the third alone).
const TILE_MIN: f32 = 170.;
const TILE_GAP: f32 = 24.;
/// Space between a table's columns, and between tables side by side.
const CELL_GAP: f32 = 12.;
const GROUP_GAP: f32 = 28.;
/// Once no further table may stand beside it, a table is drawn at most this
/// many times as wide as its text needs (as wide as one gets before a second
/// fits): width beyond that goes between the tables instead of between a
/// name and its figures.
const TABLE_STRETCH: f32 = 2.;
/// How far names may be squeezed into wrapping before a row puts its figures
/// under the name: down to this share of the widest name.
const NAME_SQUEEZE: f32 = 0.6;
/// Groups side by side need the shortest column to reach this share of the
/// tallest, as two parts of three.
const EVEN_COLUMNS: (usize, usize) = (2, 3);
/// The group of a table row, for the band under the pointer.
const ROW_GROUP: &str = "disk-table-row";
/// Remaining life at or below which the drive counts as worn (the
/// manufacturer's endurance estimate, not a failure).
const WORN_PERCENT: u64 = 10;
/// How long a first read may take before the page says it is reading.
const QUIET_WAIT: Duration = Duration::from_millis(400);
/// The notice in place of a withheld read: its button (the control's name,
/// and where tests reach it) and the button's height, its icon, and how wide
/// its text runs.
const HELD_READ: &str = "disk-details-read";
const HELD_ACTION: f32 = 32.;
const HELD_ICON: f32 = 14.;
const HELD_ICON_GAP: f32 = 8.;
const HELD_TEXT: f32 = 680.;

/// How the drive is doing, in order of concern.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Condition {
    Good,
    Caution,
    Bad,
}
impl Condition {
    fn key(self) -> &'static str {
        match self {
            Self::Good => "good",
            Self::Caution => "caution",
            Self::Bad => "bad",
        }
    }

    fn color(self, palette: Palette) -> Hsla {
        match self {
            Self::Good => palette.network,
            Self::Caution => palette.io,
            Self::Bad => palette.danger,
        }
    }
}

fn temperature_condition(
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
const WARNINGS: [(u64, &str, Condition); 6] = [
    (0x01, "spare", Condition::Bad),
    (0x02, "temperature", Condition::Caution),
    (0x04, "reliability", Condition::Bad),
    (0x08, "readOnly", Condition::Bad),
    (0x10, "backup", Condition::Bad),
    (0x20, "persistentMemory", Condition::Bad),
];
/// Bits the NVMe revisions so far leave reserved.
const RESERVED_WARNINGS: u64 = !0x3f;

/// Where a disk's details are kept in `data`, by PhysicalDrive number.
fn key(index: u64) -> String {
    format!("diskDetails.{index}")
}
/// A 128-bit counter, sent as a decimal string.
fn counter(value: &Value) -> Option<f64> {
    value.as_str().and_then(|digits| digits.parse().ok())
}
/// A counter in the regional grouping pattern, exact at any length.
fn grouped(value: &Value) -> String {
    let digits = match value {
        Value::String(digits)
            if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) =>
        {
            digits.clone()
        }
        Value::Number(number) if number.is_u64() => number.to_string(),
        _ => return missing(),
    };
    crate::regional::digits(&digits)
}
/// A raw field as the attribute tables show it: decimal in the regional
/// grouping, or hexadecimal where the reader asked for it (`diskRawHex`).
fn raw_number(value: &Value, hex: bool) -> String {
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
fn with_unit(value: String, unit: &str) -> String {
    if value == missing() {
        value
    } else {
        format!(
            "{value} {}",
            label(&format!("performance.disk.unit.{unit}"))
        )
    }
}
fn percent(value: &Value) -> String {
    value
        .as_u64()
        .map(|v| format!("{v}%"))
        .unwrap_or_else(missing)
}
fn sata_link(value: &Value) -> Option<String> {
    value.as_f64().map(|speed| format!("SATA {speed} Gb/s"))
}
fn udma_link(value: &Value) -> Option<String> {
    let rate = [16, 25, 33, 44, 66, 100, 133].get(value.as_u64()? as usize)?;
    Some(format!("UDMA/{rate}"))
}
fn ata_standard(value: &Value) -> Option<String> {
    match value.as_u64()? {
        version @ 1..=7 => Some(format!("ATA/ATAPI-{version}")),
        8 => Some("ATA8-ACS".into()),
        version @ 9..=12 => Some(format!("ACS-{}", version - 7)),
        _ => None,
    }
}
fn celsius(value: &Value) -> String {
    value
        .as_f64()
        .map(|v| format!("{} °C", v.round()))
        .unwrap_or_else(missing)
}
fn sector(bytes: u64) -> String {
    ByteUnit::current().block(bytes)
}
/// "PCIe 4.0 ×4" from a link's generation and width.
fn link(rate: &Value) -> Option<String> {
    let generation = rate["generation"].as_u64().filter(|g| *g > 0)?;
    let lanes = rate["lanes"].as_u64().filter(|l| *l > 0)?;
    Some(format!("PCIe {generation}.0 ×{lanes}"))
}
fn interface(bus: &str) -> String {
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
        "virtual" | "spaces" => label(&format!("performance.disk.bus.{bus}")),
        "" => missing(),
        _ => label("performance.disk.bus.other"),
    }
}
/// The local time of day of a Unix millisecond timestamp.
fn time_of_day(ms: u64) -> String {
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
fn assess(health: &Value) -> (Condition, Vec<&'static str>) {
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
fn balance(weights: &[usize], columns: usize) -> (usize, Vec<usize>) {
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
enum Arrangement {
    /// Whole groups in each column, in order: how many each column takes.
    Columns(Vec<usize>),
    /// The groups one under another, each one's rows across the tables.
    Bands,
}
/// Whole groups side by side where that leaves the columns about even;
/// otherwise each group's rows across the width, so that a short group does
/// not leave the space under it empty.
fn arrange(rows: &[usize], tables: usize) -> Arrangement {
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
struct Sheet {
    /// Tables side by side.
    tables: usize,
    /// The widest a table is drawn, where the width would allow more.
    limit: Option<f32>,
    /// The width of each column of figures.
    cells: Vec<f32>,
    /// Figures go under the name instead of beside it.
    stacked: bool,
}
impl Sheet {
    /// Fits tables whose widest name is `name` wide and whose columns of
    /// figures are `cells` wide into `width`, at most `most` side by side.
    /// Width left over goes evenly to the columns of figures, which are
    /// right-aligned: every column then moves equally far from the last.
    fn fit(width: f32, name: f32, cells: &[f32], most: usize) -> Self {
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
}
/// The widest of `texts` as one line of interface text, with a pixel to
/// spare: a column this wide holds each of them unwrapped.
fn widest<'a>(
    texts: impl IntoIterator<Item = &'a str>,
    size: Pixels,
    weight: FontWeight,
    window: &Window,
    cx: &App,
) -> f32 {
    texts
        .into_iter()
        .map(|text| {
            let run = theme::text_run(text, weight, cx);
            let line = window.text_system().layout_line(text, size, &[run], None);
            f32::from(line.width).ceil() + 1.
        })
        .fold(0., f32::max)
}
fn reason_list(reasons: &[&str]) -> String {
    reasons
        .iter()
        .map(|reason| label(&format!("performance.disk.reason.{reason}")))
        .collect::<Vec<_>>()
        .join(&label("common.listSeparator"))
}

/// One row of the SMART table: the reading and the field as the drive stores it.
struct Attribute {
    name: String,
    value: String,
    raw: String,
    alert: bool,
}
fn attribute(key: &str, value: String, raw: String) -> Attribute {
    Attribute {
        name: label(&format!("performance.disk.attribute.{key}")),
        value,
        raw,
        alert: false,
    }
}
/// The SMART/health log's fields in three groups: health, usage and
/// temperature, raw values in hexadecimal where `hex`.
fn attributes(health: &Value, hex: bool) -> Vec<(&'static str, Vec<Attribute>)> {
    let bits = health["criticalWarning"].as_u64().unwrap_or(0);
    let raw = |key: &str| raw_number(&health[key], hex);
    let warnings = WARNINGS
        .iter()
        .filter(|(bit, ..)| bits & bit != 0)
        .map(|(_, reason, _)| *reason)
        .chain((bits & RESERVED_WARNINGS != 0).then_some("other"))
        .collect::<Vec<_>>();
    let spare_low = health["availableSparePercent"]
        .as_u64()
        .zip(health["spareThresholdPercent"].as_u64())
        .is_some_and(|(spare, threshold)| spare < threshold);
    let state = vec![
        Attribute {
            alert: bits != 0,
            ..attribute(
                "criticalWarning",
                if warnings.is_empty() {
                    label("performance.disk.noWarnings")
                } else {
                    reason_list(&warnings)
                },
                // A bit field: both digits even in hexadecimal.
                if hex {
                    format!("0x{bits:02X}")
                } else {
                    bits.to_string()
                },
            )
        },
        Attribute {
            alert: spare_low,
            ..attribute(
                "availableSpare",
                percent(&health["availableSparePercent"]),
                raw("availableSparePercent"),
            )
        },
        attribute(
            "spareThreshold",
            percent(&health["spareThresholdPercent"]),
            raw("spareThresholdPercent"),
        ),
        Attribute {
            alert: health["remainingLifePercent"]
                .as_u64()
                .is_some_and(|life| life <= WORN_PERCENT),
            ..attribute(
                "percentageUsed",
                percent(&health["percentageUsed"]),
                raw("percentageUsed"),
            )
        },
        Attribute {
            alert: counter(&health["mediaErrors"]).is_some_and(|errors| errors > 0.),
            ..attribute("mediaErrors", raw("mediaErrors"), raw("mediaErrors"))
        },
        attribute(
            "errorLogEntries",
            raw("errorLogEntries"),
            raw("errorLogEntries"),
        ),
    ];
    let bytes = |key: &str| {
        counter(&health[key])
            .map(fmt_capacity)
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

impl Desktop {
    /// Reads a disk's details once, on a worker; the answer replaces the last.
    pub(in crate::frontend) fn read_disk_details(
        &mut self,
        index: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Its page waits from now, unless it is waiting for a read already.
        if !self.reading_disk_details(index)
            && let Some(open) = &mut self.disk_details_open
            && open.disk == index
        {
            let asked = Instant::now();
            open.asked = asked;
            // Past the quiet wait the page says that it is reading: drawn
            // then, rather than with whichever sample comes next.
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(QUIET_WAIT).await;
                let _ = this.update(cx, |this, cx| {
                    let waiting = this
                        .disk_details_open
                        .is_some_and(|open| open.disk == index && open.asked == asked);
                    if waiting && this.reading_disk_details(index) {
                        if this.has_region(regions::RegionKind::Page) {
                            this.refresh_region(regions::RegionKind::Page, cx);
                        } else {
                            cx.notify();
                        }
                    }
                });
            })
            .detach();
        }
        self.request(
            crate::app_command::AppCommand::DiskDetails {
                index: index as u32,
            },
            Some(&key(index)),
            crate::app_command::RequestMeta::default(),
            window,
            cx,
        );
    }
    /// Whether a read of the disk's details is in flight.
    fn reading_disk_details(&self, index: u64) -> bool {
        let key = key(index);
        self.pending
            .values()
            .any(|pending| pending.cache.as_deref() == Some(key.as_str()))
    }
    /// Whether details pages wait for a request instead of reading when they
    /// open: the last session ended with a read pending (`disk_reads`). A
    /// fixture reads nothing; a test sets `diskReadsHeld` to see the page so.
    fn disk_reads_held(&self) -> bool {
        if self.options.fixture.is_some() {
            self.data.get("diskReadsHeld").and_then(Value::as_bool) == Some(true)
        } else {
            crate::disk_reads::held()
        }
    }
    /// Reads the shown disk's details each time its details page opens:
    /// another disk, the overview and back, or the performance page again.
    /// Where reads are held, the page offers the read instead.
    pub(super) fn open_disk_details(
        &mut self,
        device: Option<&Device>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let index = device
            .filter(|device| device.kind == "disk" && self.disk_page == "details")
            .and_then(|device| {
                self.snapshot
                    .as_deref()
                    .and_then(|snap| snap.hardware.disks.get(device.index))
                    .map(|disk| u64::from(disk.info.index))
            });
        let open = index.map(|index| (index, self.page_epoch));
        if open == self.disk_details_open.map(|open| (open.disk, open.epoch)) {
            return;
        }
        // Asked once for each opening: a page that says why it did not read
        // keeps saying so until it is left, also once reads run again.
        let held = index.is_some() && self.disk_reads_held();
        self.disk_details_open = open.map(|(disk, epoch)| DiskDetailsOpen {
            disk,
            epoch,
            asked: Instant::now(),
            held,
        });
        if let Some(index) = index
            && !held
        {
            self.read_disk_details(index, window, cx);
        }
    }
    /// The open details page, as tests see it (`inspectLayout`).
    pub(super) fn disk_details_test_state(&self) -> Value {
        json!(
            self.disk_details_open
                .map(|open| json!({"disk": open.disk, "held": open.held}))
        )
    }
    /// The SMART attributes card's choice of how raw values read: decimal (the
    /// default) or hexadecimal, for every disk.
    fn disk_raw_switch(&self, cx: &Context<Self>) -> AnyElement {
        self.segments(
            "disk-raw-radix",
            [("rawDecimal", false), ("rawHex", true)]
                .into_iter()
                .map(|(key, hex)| {
                    (
                        label(&format!("performance.disk.{key}")),
                        None,
                        Action::Preference(DISK_RAW_HEX.into(), json!(hex)),
                        self.disk_raw_hex == hex,
                    )
                })
                .collect(),
            cx,
        )
    }
    /// The head's button reading the details again.
    pub(super) fn disk_refresh_button(&self, index: u64, cx: &mut Context<Self>) -> AnyElement {
        self.btn_small(
            "disk-details-refresh",
            "",
            Some("RefreshIcon"),
            widgets::Tone::Ghost,
        )
        .accessibility_label(label("performance.disk.refresh"))
        .tooltip(|window, cx| widgets::tooltip(label("performance.disk.refresh"), window, cx))
        .on_click(cx.listener(move |this, _, window, cx| {
            this.act(
                Action::Preference("refreshDiskDetails".into(), json!(index)),
                window,
                cx,
            )
        }))
        .into_any_element()
    }
    pub(super) fn disk_details(
        &self,
        device: &Device,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(disk) = self
            .snapshot
            .as_deref()
            .and_then(|snap| snap.hardware.disks.get(device.index))
        else {
            return div().into_any_element();
        };
        let index = u64::from(disk.info.index);
        let Some(details) = self.data.get(&key(index)) else {
            return self.disk_details_waiting(index, cx);
        };
        let mut read_at = details["queriedAt"]
            .as_u64()
            .map(|ms| tr!("performance.disk.readAt", time = time_of_day(ms)));
        let failure = |query: &str| {
            values(&details["queries"])
                .iter()
                .find(|status| text(status, "query") == query)
                .filter(|status| text(status, "state") != "ready")
                .cloned()
        };
        if let Some(status) = failure("open") {
            return self.card(
                label("performance.disk.device"),
                None,
                read_at,
                false,
                self.disk_note(label("performance.disk.openFailed"), &status),
            );
        }
        // The card's content box: its padding and border.
        let width = (self.detail_width(window) - 34.).max(160.);
        let health = &details["nvmeHealth"];
        let mut cards = Vec::new();
        if health.is_object() {
            cards.push(self.disk_health(disk, details, read_at.take(), width, cx));
        } else if details["smartHealth"].is_object() {
            cards.push(self.disk_legacy_health(disk, details, read_at.take(), width));
        } else {
            let nvme = text(&details["identity"], "bus") == "nvme";
            let status = if nvme {
                failure("nvmeHealth")
            } else {
                failure("service")
                    .or_else(|| failure("smartAccess"))
                    .or_else(|| failure("ataAttributes"))
                    .or_else(|| failure("scsiHealth"))
                    .or_else(|| failure("failurePrediction"))
            };
            let message = label(&format!(
                "performance.disk.healthMissing.{}",
                match &status {
                    _ if details["ataIdentity"]["smartEnabled"].as_bool() == Some(false) =>
                        "smartDisabled",
                    Some(status) => text(status, "state"),
                    None => "unsupported",
                }
            ));
            cards.push(self.card(
                label("performance.disk.health"),
                None,
                read_at.take(),
                false,
                self.disk_note(message, status.as_ref().unwrap_or(&Value::Null)),
            ));
        }
        cards.push(self.disk_device(details, index, width, window, cx));
        if health.is_object() {
            let body = self.disk_attributes(health, width, window, cx);
            cards.push(self.card_with_control(
                label("performance.disk.smart"),
                Some(label("performance.disk.smartSource")),
                self.disk_raw_switch(cx),
                body,
            ));
        } else if details["smartHealth"].is_object() {
            cards.extend(self.disk_legacy_attributes(details, width, window, cx));
        }
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .children(cards)
            .into_any_element()
    }
    /// Before the first answer: nothing for a moment (a read takes a few
    /// milliseconds), then a note that it is reading. Where the read on
    /// opening was withheld, why, and the read on request.
    fn disk_details_waiting(&self, index: u64, cx: &mut Context<Self>) -> AnyElement {
        let reading = self.reading_disk_details(index);
        let open = self.disk_details_open.filter(|open| open.disk == index);
        let quiet = open.is_some_and(|open| open.asked.elapsed() < QUIET_WAIT);
        if open.is_some_and(|open| open.held) {
            return self.disk_details_held(index, reading, quiet, cx);
        }
        if reading && quiet {
            return div().into_any_element();
        }
        self.disk_details_note(reading)
    }
    /// A line in place of the details: that they are being read, or that
    /// there are none.
    fn disk_details_note(&self, reading: bool) -> AnyElement {
        let p = self.palette;
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .text_size(theme::font(12.))
            .text_color(p.muted)
            .when(reading, |d| d.child(self.spinner(12., p.accent)))
            .child(label(if reading {
                "performance.disk.loading"
            } else {
                "performance.disk.unavailable"
            }))
            .into_any_element()
    }
    /// In place of the read on opening, after a session that ended with a
    /// read pending: what happened and what reading does, and the read on
    /// request. The button stays through a read's first moment and gives way
    /// to the note that it is reading, as an opening page does.
    fn disk_details_held(
        &self,
        index: u64,
        reading: bool,
        quiet: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let action = if reading && !quiet {
            self.disk_details_note(true)
        } else {
            // Where tests reach the button.
            let anchor = self.options.test.then(|| {
                let anchors = self.ui.anchors.clone();
                canvas(
                    move |bounds, _, _| {
                        anchors.borrow_mut().insert(HELD_READ.into(), bounds);
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0()
            });
            div()
                .relative()
                .child(
                    self.btn(
                        HELD_READ,
                        label("performance.disk.held.read"),
                        None,
                        widgets::Tone::Plain,
                    )
                    .inert(reading)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.act(
                            Action::Preference("refreshDiskDetails".into(), json!(index)),
                            window,
                            cx,
                        )
                    })),
                )
                .children(anchor)
                .into_any_element()
        };
        // The title leads the text instead of heading the card: it wraps
        // with the text where the card is narrow, as a card's title cannot.
        let text = div()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(
                div()
                    .text_size(theme::font(14.))
                    .font_weight(theme::LABEL_WEIGHT)
                    .child(label("performance.disk.held.title")),
            )
            .child(label("performance.disk.held.reason"));
        self.card_frame(false)
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(
                // As wide as the card up to a width that still reads well.
                div()
                    .max_w(px(HELD_TEXT))
                    .flex()
                    .gap(px(HELD_ICON_GAP))
                    .child(
                        div()
                            .mt(px(3.))
                            .flex_shrink_0()
                            .child(icon("WarningIcon", p.io).size(px(HELD_ICON))),
                    )
                    .child(text),
            )
            // Under the text, not under the icon, no wider than it needs, and
            // as tall with the note as with the button: the card keeps its
            // height when one gives way to the other.
            .child(
                div()
                    .flex()
                    .items_center()
                    .min_h(px(HELD_ACTION))
                    .pl(px(HELD_ICON + HELD_ICON_GAP))
                    .child(action),
            )
            .into_any_element()
    }
    /// Why a part of the details is missing, with the Windows error code if any.
    fn disk_note(&self, message: String, status: &Value) -> AnyElement {
        let p = self.palette;
        div()
            .flex()
            .flex_col()
            .gap(px(2.))
            .text_color(p.muted)
            .child(message)
            .when_some(status["win32Error"].as_u64(), |d, code| {
                d.child(
                    div()
                        .text_size(theme::font(12.))
                        .text_color(p.faint)
                        .child(tr!("performance.disk.errorCode", code = code)),
                )
            })
            .into_any_element()
    }
    /// A level bar under a tile's figure: `level` of the track (0–1), with
    /// an optional mark at `mark`, such as a threshold.
    fn disk_meter(&self, level: f64, mark: Option<f64>, color: Hsla) -> Div {
        let unit = |value: f64| {
            if value.is_finite() {
                value.clamp(0., 1.) as f32
            } else {
                0.
            }
        };
        div()
            .relative()
            .mt(px(10.))
            .h(px(6.))
            .rounded(px(3.))
            .bg(self.palette.stroke_strong)
            .child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left_0()
                    .w(relative(unit(level)))
                    .rounded(px(3.))
                    .bg(color),
            )
            .when_some(mark, |d, mark| {
                d.child(
                    div()
                        .absolute()
                        .top(px(-2.))
                        .h(px(10.))
                        .left(relative(unit(mark)))
                        .ml(px(-1.))
                        .w(px(2.))
                        .rounded(px(1.))
                        .bg(self.palette.ink.opacity(0.65)),
                )
            })
    }
    /// A figure, its bar and a line or two under it.
    fn disk_tile(
        &self,
        figure: AnyElement,
        meter: Div,
        caption: Option<String>,
        alert: Option<(String, Hsla)>,
    ) -> AnyElement {
        let p = self.palette;
        let line = |text: String, color: Hsla| {
            div()
                .mt(px(6.))
                .text_size(theme::font(12.))
                .text_color(color)
                .child(text)
        };
        div()
            .min_w_0()
            .flex()
            .flex_col()
            .child(figure)
            .child(meter)
            .when_some(caption, |d, caption| d.child(line(caption, p.muted)))
            .when_some(alert, |d, (text, color)| d.child(line(text, color)))
            .into_any_element()
    }
    /// The drive's condition, remaining life, temperature and spare as bars,
    /// with its lifetime totals under them.
    fn disk_health(
        &self,
        disk: &argus_core::hardware::DiskStats,
        details: &Value,
        read_at: Option<String>,
        width: f32,
        cx: &App,
    ) -> AnyElement {
        let p = self.palette;
        let health = &details["nvmeHealth"];
        let identity = &details["nvmeIdentity"];
        let (condition, reasons) = assess(health);
        let tone = condition.color(p);
        let life = health["remainingLifePercent"].as_u64().unwrap_or(0);
        let state = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(div().size(px(10.)).flex_shrink_0().rounded_full().bg(tone))
            .child(label(&format!(
                "performance.disk.status.{}",
                condition.key()
            )))
            .into_any_element();
        let mut tiles = vec![self.disk_tile(
            self.stat_element(label("common.status"), state, None, cx),
            self.disk_meter(life as f64 / 100., None, tone),
            Some(tr!("performance.disk.lifeLeft", percent = life)),
            (!reasons.is_empty()).then(|| {
                (
                    reason_list(&reasons),
                    if condition == Condition::Bad {
                        p.danger
                    } else {
                        p.ink
                    },
                )
            }),
        )];
        // The live reading, as on the overview; the log's if there is none.
        let temperature = disk
            .temperature
            .map(f64::from)
            .filter(|v| *v != 0.)
            .or_else(|| health["temperature"]["celsius"].as_f64());
        let warning = identity["warningTemperatureCelsius"].as_f64();
        let critical = identity["criticalTemperatureCelsius"].as_f64();
        let top = critical.or(warning).unwrap_or(100.).max(1.);
        let temperature_color = temperature_condition(temperature, warning, critical)
            .map(|condition| condition.color(p))
            .unwrap_or(p.muted);
        let limits = [
            warning.map(|v| tr!("performance.disk.warningAt", value = v.round())),
            critical.map(|v| tr!("performance.disk.criticalAt", value = v.round())),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>();
        tiles.push(
            self.disk_tile(
                self.stat(
                    label("common.resource.temperature"),
                    temperature
                        .map(|v| v.round().to_string())
                        .unwrap_or_else(missing),
                    Some("°C".into()),
                    None,
                    cx,
                ),
                self.disk_meter(
                    temperature.unwrap_or(0.) / top,
                    warning.filter(|_| critical.is_some()).map(|v| v / top),
                    temperature_color,
                ),
                (!limits.is_empty()).then(|| limits.join(" · ")),
                None,
            ),
        );
        let spare = health["availableSparePercent"].as_u64();
        let threshold = health["spareThresholdPercent"].as_u64();
        let low = spare
            .zip(threshold)
            .is_some_and(|(spare, threshold)| spare < threshold);
        tiles.push(self.disk_tile(
            self.stat(
                label("performance.disk.spare"),
                spare.map(|v| v.to_string()).unwrap_or_else(missing),
                Some("%".into()),
                None,
                cx,
            ),
            self.disk_meter(
                spare.unwrap_or(0) as f64 / 100.,
                threshold.map(|v| v as f64 / 100.),
                if low {
                    p.danger
                } else {
                    Condition::Good.color(p)
                },
            ),
            threshold.map(|v| tr!("performance.disk.spareThreshold", percent = v)),
            None,
        ));
        let columns = if width >= 3. * TILE_MIN + 2. * TILE_GAP {
            3
        } else {
            1
        };
        let total = |key: &str, title: &str| {
            let (value, unit) = split(
                counter(&health[key])
                    .map(fmt_capacity)
                    .unwrap_or_else(missing),
            );
            self.sensor_reading(label(title), value, unit.as_deref().unwrap_or(""))
                .into_any_element()
        };
        let count = |key: &str, title: &str, unit: Option<&str>| {
            self.sensor_reading(
                label(title),
                grouped(&health[key]),
                &unit
                    .map(|unit| label(&format!("performance.disk.unit.{unit}")))
                    .unwrap_or_default(),
            )
            .into_any_element()
        };
        let readings = vec![
            total("hostReadBytes", "performance.disk.totalRead"),
            total("hostWrittenBytes", "performance.disk.totalWritten"),
            count(
                "powerOnHours",
                "performance.disk.powerOnHours",
                Some("hours"),
            ),
            count("powerCycles", "performance.disk.powerCycles", None),
            count("unsafeShutdowns", "performance.disk.unsafeShutdowns", None),
            count("mediaErrors", "performance.disk.mediaErrors", None),
        ];
        let body = div()
            .flex()
            .flex_col()
            .child(
                div()
                    .grid()
                    .grid_cols(columns)
                    .gap_x(px(TILE_GAP))
                    .gap_y(px(18.))
                    .children(tiles),
            )
            .child(
                div()
                    .mt(px(18.))
                    .pt(px(16.))
                    .border_t_1()
                    .border_color(p.stroke)
                    .child(self.reading_grid(readings, width)),
            );
        self.card(
            label("performance.disk.health"),
            None,
            read_at,
            condition == Condition::Bad,
            body,
        )
    }
    /// Identity, link, standard and capabilities, in two lists where they fit.
    fn disk_device(
        &self,
        details: &Value,
        index: u64,
        width: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let identity = &details["identity"];
        let nvme = &details["nvmeIdentity"];
        let ata = &details["ataIdentity"];
        let plain = |value: String| div().child(value).into_any_element();
        let either = |key: &str| {
            identity_text(details, key)
                .map(String::from)
                .unwrap_or_else(missing)
        };
        let capacity = details["capacityBytes"]
            .as_u64()
            .filter(|bytes| *bytes > 0)
            .map(|bytes| {
                let exact = theme::counted("performance.disk.bytes", bytes, &[]);
                tr!(
                    "performance.withAlt",
                    value = fmt_capacity(bytes as f64),
                    alt = exact
                )
            })
            .unwrap_or_else(missing);
        let volumes = values(&details["volumes"])
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join(" ");
        let identity_rows = vec![
            (label("performance.disk.model"), plain(either("model"))),
            (
                label("performance.disk.firmware"),
                plain(either("firmwareRevision")),
            ),
            (
                label("performance.disk.serial"),
                self.disk_serial(identity_text(details, "serialNumber"), index, window, cx),
            ),
            (label("performance.disk.capacity"), plain(capacity)),
            (
                label("performance.disk.volumes"),
                plain(if volumes.is_empty() {
                    label("common.none")
                } else {
                    volumes
                }),
            ),
        ];
        let mut link_rows = vec![(
            label("performance.disk.interface"),
            plain(interface(text(identity, "bus"))),
        )];
        let pcie = &details["pcieLink"];
        let (current, maximum) = if pcie.is_object() {
            (link(&pcie["current"]), link(&pcie["maximum"]))
        } else if ata["sataCurrentGbps"].is_number() || ata["sataMaximumGbps"].is_number() {
            (
                sata_link(&ata["sataCurrentGbps"]),
                sata_link(&ata["sataMaximumGbps"]),
            )
        } else {
            (
                udma_link(&ata["udmaCurrentMode"]),
                udma_link(&ata["udmaMaximumMode"]),
            )
        };
        if let Some(transfer) = match (current, maximum) {
            (Some(current), Some(maximum)) if current != maximum => Some(tr!(
                "performance.disk.linkMaximum",
                current = current,
                maximum = maximum
            )),
            (Some(current), _) => Some(current),
            (None, maximum) => maximum,
        } {
            link_rows.push((label("performance.disk.transfer"), plain(transfer)));
        }
        if let Some(version) = nvme["version"].as_object() {
            let part = |key: &str| version.get(key).and_then(Value::as_u64).unwrap_or(0);
            let tertiary = part("tertiary");
            link_rows.push((
                label("performance.disk.standard"),
                plain(if tertiary > 0 {
                    format!("NVMe {}.{}.{tertiary}", part("major"), part("minor"))
                } else {
                    format!("NVMe {}.{}", part("major"), part("minor"))
                }),
            ));
        } else if let Some(standard) = ata_standard(&ata["majorVersion"]) {
            link_rows.push((label("performance.disk.standard"), plain(standard)));
        }
        if let (Some(logical), Some(physical)) = (
            details["logicalSectorBytes"].as_u64(),
            details["physicalSectorBytes"].as_u64(),
        ) {
            link_rows.push((
                label("performance.disk.sectors"),
                plain(tr!(
                    "performance.disk.sectorSizes",
                    logical = sector(logical),
                    physical = sector(physical)
                )),
            ));
        }
        let features = [
            (
                details["nvmeHealth"].is_object()
                    || details["smartHealth"].is_object()
                    || boolean(&details["ataIdentity"], "smartSupported"),
                "smart",
            ),
            (
                boolean(details, "trimEnabled") || boolean(nvme, "datasetManagement"),
                "trim",
            ),
            (
                boolean(nvme, "volatileWriteCache") || boolean(ata, "writeCacheSupported"),
                "writeCache",
            ),
            (boolean(ata, "ncqSupported"), "ncq"),
        ]
        .into_iter()
        .filter(|(present, _)| *present)
        .map(|(_, feature)| label(&format!("performance.disk.feature.{feature}")))
        .collect::<Vec<_>>();
        if !features.is_empty() {
            // Capabilities as tags, as the CPU's instruction sets.
            link_rows.push((
                label("performance.disk.features"),
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(4.))
                    .children(features.into_iter().map(|name| {
                        div()
                            .px(px(6.))
                            .py(px(1.))
                            .rounded(px(4.))
                            .bg(p.ink.opacity(0.06))
                            .text_color(p.muted)
                            .text_size(theme::font(11.))
                            .line_height(px(16.))
                            .child(name)
                    }))
                    .into_any_element(),
            ));
        }
        if let Some(rpm) = details["ataIdentity"]["rotationRpm"].as_u64() {
            link_rows.push((
                label("performance.disk.rotation"),
                plain(tr!("performance.disk.rpm", value = rpm)),
            ));
        }
        let wide = width >= 2. * 300. + GROUP_GAP;
        let body = if wide {
            div()
                .grid()
                .grid_cols(2)
                .gap_x(px(GROUP_GAP))
                // A shorter list keeps its row spacing.
                .items_start()
                .child(self.info_list(identity_rows))
                .child(self.info_list(link_rows))
                .into_any_element()
        } else {
            self.info_list(identity_rows.into_iter().chain(link_rows).collect())
        };
        self.card(label("performance.disk.device"), None, None, false, body)
    }
    /// The serial number, hidden until asked for: pages like this one end up
    /// in screenshots.
    fn disk_serial(
        &self,
        serial: Option<&str>,
        index: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(serial) = serial else {
            return div().child(missing()).into_any_element();
        };
        let p = self.palette;
        let state = window.use_keyed_state(
            SharedString::from(format!("disk-serial-{index}")),
            cx,
            |_, _| false,
        );
        let shown = *state.read(cx);
        let owner = cx.entity().downgrade();
        div()
            .flex()
            .items_baseline()
            .gap(px(10.))
            .child(if shown {
                serial.to_owned()
            } else {
                "•".repeat(12)
            })
            .child(
                div()
                    .id(SharedString::from(format!("disk-serial-toggle-{index}")))
                    .text_size(theme::font(12.))
                    .text_color(p.accent)
                    .cursor_pointer()
                    .child(label(if shown {
                        "performance.disk.hide"
                    } else {
                        "performance.disk.show"
                    }))
                    .on_click(move |_, _, cx| {
                        state.update(cx, |shown, _| *shown = !*shown);
                        let _ = owner.update(cx, |_, cx| cx.notify());
                    }),
            )
            .into_any_element()
    }
    /// A table row: the name, then each figure right-aligned in its column
    /// (`Sheet::cells`), or the figures under the name where the table is
    /// too narrow for both. A `body` row is picked out under the pointer, to
    /// follow it from the name to its figures.
    fn table_row(
        &self,
        sheet: &Sheet,
        name: AnyElement,
        cells: Vec<AnyElement>,
        body: bool,
    ) -> Div {
        let p = self.palette;
        let figures = cells.into_iter().zip(&sheet.cells).map(|(cell, width)| {
            div()
                .w(px(*width))
                .flex_shrink_0()
                .flex()
                .justify_end()
                .whitespace_nowrap()
                .child(cell)
        });
        let row = div()
            .relative()
            .flex()
            .py(px(6.))
            .border_b_1()
            .border_color(p.stroke)
            .when(body, |d| {
                // Wider than the row, as the lists' own highlights are.
                d.group(ROW_GROUP).child(
                    div()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .left(px(-8.))
                        .right(px(-8.))
                        .rounded(px(4.))
                        .group_hover(ROW_GROUP, move |style| style.bg(p.hover)),
                )
            });
        if sheet.stacked {
            row.flex_col()
                .gap(px(2.))
                .child(div().min_w_0().child(name))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .justify_end()
                        .gap_x(px(CELL_GAP))
                        .gap_y(px(2.))
                        .children(figures),
                )
        } else {
            row.items_baseline()
                .gap(px(CELL_GAP))
                .child(div().flex_1().min_w_0().child(name))
                .children(figures)
        }
    }
    /// One of the tables side by side: an even share of the width, up to
    /// the sheet's limit.
    fn table_lane(&self, sheet: &Sheet) -> Div {
        div()
            .flex_1()
            .min_w_0()
            .when_some(sheet.limit, |d, limit| d.max_w(px(limit)))
            .flex()
            .flex_col()
    }
    /// Tables side by side; width past their limit goes between them.
    fn table_lanes(&self, lanes: Vec<Div>) -> Div {
        div()
            .flex()
            .items_start()
            .justify_between()
            .gap(px(GROUP_GAP))
            .children(lanes)
    }
    /// The SMART/health log as tables, one per group: side by side where
    /// that leaves the columns about even, otherwise one under another with
    /// each group's rows across the width.
    fn disk_attributes(&self, health: &Value, width: f32, window: &Window, cx: &App) -> AnyElement {
        let p = self.palette;
        let size = theme::font(12.);
        let title_size = theme::font(13.);
        let groups = attributes(health, self.disk_raw_hex)
            .into_iter()
            .map(|(group, list)| (label(&format!("performance.disk.group.{group}")), list))
            .collect::<Vec<_>>();
        let heads =
            ["value", "raw"].map(|column| label(&format!("performance.disk.column.{column}")));
        let rows = || groups.iter().flat_map(|(_, list)| list);
        let plain = FontWeight::NORMAL;
        let name =
            widest(rows().map(|row| row.name.as_str()), size, plain, window, cx).max(widest(
                groups.iter().map(|(title, _)| title.as_str()),
                title_size,
                theme::LABEL_WEIGHT,
                window,
                cx,
            ));
        let values = rows().map(|row| row.value.as_str());
        let raws = rows().map(|row| row.raw.as_str());
        let cells = [
            widest(values.chain([heads[0].as_str()]), size, plain, window, cx),
            widest(raws.chain([heads[1].as_str()]), size, plain, window, cx),
        ];
        let sheet = Sheet::fit(width, name, &cells, groups.len());
        // A table continuing a group keeps the header's height without its title.
        let table = |title: Option<&str>, list: &[Attribute]| {
            let head = self
                .table_row(
                    &sheet,
                    div()
                        .text_size(title_size)
                        .font_weight(theme::LABEL_WEIGHT)
                        .text_color(p.ink)
                        .child(title.unwrap_or("\u{a0}").to_owned())
                        .into_any_element(),
                    heads
                        .iter()
                        .map(|head| div().child(head.clone()).into_any_element())
                        .collect(),
                    false,
                )
                .text_color(p.muted)
                .pt(px(0.));
            div()
                .flex()
                .flex_col()
                .child(head)
                .children(list.iter().map(|attribute| {
                    self.table_row(
                        &sheet,
                        div().child(attribute.name.clone()).into_any_element(),
                        vec![
                            div()
                                .when(attribute.alert, |d| d.text_color(p.danger))
                                .child(attribute.value.clone())
                                .into_any_element(),
                            div()
                                .text_color(p.muted)
                                .child(attribute.raw.clone())
                                .into_any_element(),
                        ],
                        true,
                    )
                }))
        };
        let counts = groups
            .iter()
            .map(|(_, list)| list.len())
            .collect::<Vec<_>>();
        let body = match arrange(&counts, sheet.tables) {
            Arrangement::Columns(runs) => {
                let mut groups = groups.iter();
                self.table_lanes(
                    runs.into_iter()
                        .map(|run| {
                            self.table_lane(&sheet).gap(px(20.)).children(
                                groups
                                    .by_ref()
                                    .take(run)
                                    .map(|(title, list)| table(Some(title), list)),
                            )
                        })
                        .collect(),
                )
            }
            Arrangement::Bands => div()
                .flex()
                .flex_col()
                .gap(px(20.))
                .children(groups.iter().map(|(title, list)| {
                    // No table of a single row while another has several.
                    let tables = sheet.tables.min(list.len().div_ceil(2)).max(1);
                    let mut lanes = list
                        .chunks(list.len().div_ceil(tables).max(1))
                        .enumerate()
                        .map(|(index, rows)| {
                            self.table_lane(&sheet)
                                .child(table((index == 0).then_some(title.as_str()), rows))
                        })
                        .collect::<Vec<_>>();
                    // Every band keeps the same columns.
                    lanes.resize_with(sheet.tables, || self.table_lane(&sheet));
                    self.table_lanes(lanes)
                })),
        };
        body.text_size(size).into_any_element()
    }
}

#[cfg(test)]
mod tests {
    // Not a glob: GPUI's own `test` attribute would shadow the standard one.
    use super::{
        Arrangement, Condition, Sheet, Value, arrange, assess, attributes, balance, grouped,
        identity_text, link, raw_number, sector, temperature_condition,
    };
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
            crate::regional::digits("1195008152")
        );
        assert_eq!(
            grouped(&json!(u128::MAX.to_string())),
            crate::regional::digits("340282366920938463463374607431768211455")
        );
        assert_eq!(grouped(&json!(3799)), crate::regional::digits("3799"));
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
        assert!(decimal.contains(&crate::regional::digits(&u128::MAX.to_string())));
        assert!(hexadecimal.contains(&format!("0x{:X}", u128::MAX)));
        assert!(decimal.contains(&"316".to_owned()) && hexadecimal.contains(&"0x13C".to_owned()));
        assert_eq!(raw_number(&json!("12"), true), "0xC");
        assert_eq!(raw_number(&json!(255), true), "0xFF");
        for value in [json!(null), json!("-1"), json!("1e3"), json!(-1)] {
            assert_eq!(raw_number(&value, true), super::missing(), "{value}");
        }
    }
}
