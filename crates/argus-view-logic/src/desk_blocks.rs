//! What the desktop monitor's tiles and matrix show: its readings as a block
//! a device, each with its title, its main value or pair of values, the
//! others in turn, and its recent curve or how far its bars fill; and how
//! the tiles share out a width. A value's unit says what it is, so that a
//! name goes before it only where the unit does not tell or the user gave
//! it one of its own.

use std::collections::BTreeMap;
use std::ops::Range;

use argus_core::monitors::{
    Align, DeskArrange, DeskColumns, DeskGraph, DesktopMonitor, Metric, Reading, TILES_WIDTH,
    desk_name_of, own_of,
};
use argus_core::tr;

use crate::desk_spacing::Spaces;
use crate::heat::Level;
use crate::model::Timeline;
use crate::monitor_projection::{
    CURVE_SAMPLES, Gauge, Part, RATE_FLOOR, captions, combined, desk_curve, device_brief,
    device_title, grouped, groups, marks, metric_key, mixed_title, one_device, pair_level, scaled,
};
use crate::value_format::{Unit, figure_of};

/// A curve's values and a bar's length, of this many steps: finer than a
/// tile is high, so that a change too small to see is none.
pub const STEPS: u16 = 512;

/// A fan's upper limit goes up to its peak by this many turns a minute.
const FAN_STEP: f64 = 500.;

/// One value of a block.
#[derive(Clone, Debug, PartialEq)]
pub struct Cell {
    /// What its own name is kept under (`DesktopMonitor::names`).
    pub key: String,
    pub metric: Metric,
    /// What it is called in full: its own name, or its usual one; empty
    /// where its own hides it.
    pub name: String,
    /// Its name where there is little room.
    pub brief: String,
    /// Before its value: a rate's mark, a name of its own, or what it is
    /// where its unit does not tell; empty otherwise.
    pub mark: String,
    pub text: String,
    /// The widest text it takes, so that what holds it keeps its width.
    pub widest: String,
    pub level: Level,
    /// Either direction can be the faster one and show a warning.
    pub rate_warning: bool,
    /// One of the two rates of a pair, which come after one another.
    pub paired: bool,
    /// `text` says why there is no value.
    pub quiet: bool,
    /// It has an upper limit, and a bar.
    pub bar: bool,
    /// How far its value goes towards that limit, of `STEPS`; none while
    /// it is unknown.
    pub fill: Option<u16>,
    /// Its own colour, in place of its device's.
    pub tone: Option<[u8; 3]>,
    /// What its tile draws of it.
    pub graph: DeskGraph,
}

impl Cell {
    /// Whether the room for its widest text is mostly wider than its value
    /// by a digit, as of "100 %": a load, a temperature, a power.
    pub fn spares_a_digit(&self) -> bool {
        let digits = self.widest.chars().take_while(char::is_ascii_digit);
        digits.count() == 3
    }
}

/// A device's readings, or those of a group made by hand.
#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    /// What its settings are kept under (`DesktopMonitor::graphs`).
    pub key: String,
    /// Its first reading as saved, which its card is asked for by.
    pub first: String,
    /// Its first metric, for its device's colour.
    pub metric: Metric,
    pub title: String,
    /// Its title where there is little room.
    pub brief: String,
    /// Its first value, or a pair: two rates, two fans.
    pub main: Vec<Cell>,
    /// The others, in their order.
    pub rest: Vec<Cell>,
    /// Which of those stands beside its title, where one value leads.
    pub raised: Option<usize>,
    /// What its tile draws of its first value, or of every value that has
    /// nothing else drawn of it where it shows them alike.
    pub graph: DeskGraph,
    /// Which side its tile keeps its values to; never `Align::Auto`.
    pub align: Align,
    /// How its tile sets them out; never `DeskArrange::Auto`.
    pub arrange: DeskArrange,
    /// Its tile takes the room of two.
    pub wide: bool,
    /// The recent values of `main`, or of every value where the tile shows
    /// them alike, oldest first, of `STEPS`; empty unless its tile shows a
    /// curve.
    pub curve: Vec<Vec<u16>>,
}

impl Block {
    /// Its values in turn.
    pub fn cells(&self) -> impl Iterator<Item = &Cell> {
        self.main.iter().chain(&self.rest)
    }

    /// The recent values of its first alone.
    pub fn leading_curve(&self) -> &[Vec<u16>] {
        &self.curve[..self.curve.len().min(self.main.len())]
    }
}

fn text(key: &str) -> String {
    argus_core::i18n::text(key)
}

/// The unit of `metric` does not say what it is of its device: another
/// temperature than the device's, a share of something but its load.
fn unclear(metric: Metric) -> bool {
    matches!(
        metric,
        Metric::GpuHotspot | Metric::GpuMemoryTemperature | Metric::GpuMemory | Metric::DiskActive
    )
}

/// What stands for the device itself: under its name alone, the value is
/// understood.
fn plain(metric: Metric) -> bool {
    matches!(
        metric,
        Metric::Cpu
            | Metric::Memory
            | Metric::MemoryUsed
            | Metric::Gpu
            | Metric::Npu
            | Metric::Disk
            | Metric::Network
            | Metric::Battery
            | Metric::Uptime
    )
}

fn turns(metric: Metric) -> bool {
    matches!(metric, Metric::BoardFan | Metric::GpuFan)
}

/// `gauges` by device: as the panel groups them, the motherboard's fans
/// together.
pub fn devices(gauges: &[Gauge]) -> Vec<Range<usize>> {
    let fan = |range: &Range<usize>| gauges[range.start].reading.metric == Metric::BoardFan;
    let mut ranges = groups(gauges);
    ranges.dedup_by(|next, kept| {
        let joins = fan(next) && fan(kept) && kept.end == next.start;
        if joins {
            kept.end = next.end;
        }
        joins
    });
    ranges
}

/// "#2" for the fan the sensor chip numbers 1.
fn fan_mark(reading: &Reading) -> String {
    reading
        .device
        .as_deref()
        .and_then(|key| key.strip_prefix("fan:"))
        .and_then(|channel| channel.parse::<u32>().ok())
        .map_or_else(String::new, |channel| format!("#{}", channel + 1))
}

/// The usual title of a block of `gauges`, and a short one.
fn titles(gauges: &[Gauge]) -> (String, String) {
    let first = &gauges[0];
    let metric = first.reading.metric;
    if metric == Metric::BoardFan && gauges.len() > 1 {
        let fans = text("components.metric.boardFan.short");
        return (fans.clone(), fans);
    }
    if !plain(metric) {
        return (first.name.clone(), first.name.clone());
    }
    if !first.device.is_empty() {
        let short = if first.short.is_empty() {
            first.device.clone()
        } else {
            first.short.clone()
        };
        return (first.device.clone(), short);
    }
    let named = match metric {
        Metric::MemoryUsed => Metric::Memory,
        metric => metric,
    };
    let name = text(&format!("components.metric.{}.name", metric_key(named)));
    let short = match metric {
        Metric::Uptime => text("components.metric.uptime.short"),
        _ => device_brief(first),
    };
    (name, short)
}

/// The recent values, 0–1 and oldest first, of what a block shows first,
/// `gauges`: one reading, or two fans; its values alone where the timeline
/// keeps none.
fn recent(gauges: &[Gauge], timeline: Option<&Timeline>) -> Vec<Vec<f32>> {
    let first = &gauges[0];
    if turns(first.reading.metric) {
        let series = gauges
            .iter()
            .map(|gauge| {
                timeline
                    .zip(gauge.trend.as_ref())
                    .map(|(timeline, trend)| combined(timeline, trend, CURVE_SAMPLES))
                    .filter(|series| !series.is_empty())
                    .unwrap_or_else(|| vec![gauge.value])
            })
            .collect::<Vec<_>>();
        let peak = series.iter().flatten().flatten().copied();
        let peak = peak.filter(|value| value.is_finite()).fold(0., f64::max);
        let top = (peak / FAN_STEP).ceil().max(1.) * FAN_STEP;
        return series
            .iter()
            .map(|series| scaled(series, (0., top)))
            .collect();
    }
    let kept = timeline
        .map(|timeline| desk_curve(timeline, first))
        .unwrap_or_default();
    if first.parts.len() == 2 && kept.iter().any(Vec::is_empty) | kept.is_empty() {
        let values = [0, 1].map(|at| first.parts[at].value);
        let top = values.iter().flatten().copied().fold(RATE_FLOOR, f64::max);
        return values
            .iter()
            .map(|value| scaled(&[*value], (0., top)))
            .collect();
    }
    kept
}

fn steps(value: f64) -> u16 {
    (value.clamp(0., 1.) * f64::from(STEPS)).round() as u16
}

/// The blocks of `gauges` as `look` says; without a timeline, or before it
/// keeps a reading, without its curve.
pub fn blocks(gauges: &[Gauge], timeline: Option<&Timeline>, look: &DesktopMonitor) -> Vec<Block> {
    bunches(gauges, look)
        .into_iter()
        .map(|(key, range)| block(key, &gauges[range], timeline, look))
        .collect()
}

/// `gauges` as they are grouped by hand in `look`, or by device: each group
/// with what its settings are kept under.
fn bunches(gauges: &[Gauge], look: &DesktopMonitor) -> Vec<(String, Range<usize>)> {
    let held = look.groups.iter().map(|group| group.readings.len());
    if !look.groups.is_empty() && held.sum::<usize>() == gauges.len() {
        let ids = look.groups.iter().map(|group| group.id.clone());
        return ids.zip(grouped(gauges, &look.groups)).collect();
    }
    devices(gauges)
        .into_iter()
        .map(|range| (gauges[range.start].reading.device_key(), range))
        .collect()
}

/// The block `gauges` make.
fn block(
    key: String,
    gauges: &[Gauge],
    timeline: Option<&Timeline>,
    look: &DesktopMonitor,
) -> Block {
    let first = &gauges[0];
    let one = one_device(gauges);
    let fans = one && first.reading.metric == Metric::BoardFan && gauges.len() > 1;
    let arrange = match look.arrange_of(&key) {
        // One value is set out one way.
        _ if gauges.len() == 1 && first.parts.len() == 1 => DeskArrange::Lead,
        DeskArrange::Auto if one => DeskArrange::Lead,
        DeskArrange::Auto => DeskArrange::Side,
        own => own,
    };
    let alike = arrange != DeskArrange::Lead;
    let leading = if fans { 2 } else { 1 };
    let graph = if alike {
        look.graph_of(&key)
    } else {
        look.graph_for(&key, &first.reading)
    };
    // What is drawn of each reading.
    let graphs = (gauges.iter().enumerate())
        .map(|(index, gauge)| match alike {
            true => look.graph_for(&key, &gauge.reading),
            false if index < leading => graph,
            false => DeskGraph::None,
        })
        .collect::<Vec<_>>();
    let drawn = (graphs.iter().rposition(|graph| *graph != DeskGraph::None)).map_or(0, |at| at + 1);
    // The recent values of each value drawn, by gauge and by part.
    let series = if fans {
        let turning = recent(&gauges[..drawn.max(1)], timeline);
        turning
            .into_iter()
            .take(drawn)
            .map(|one| vec![one])
            .collect()
    } else {
        let each = gauges[..drawn].iter().zip(&graphs);
        each.map(|(gauge, graph)| match graph {
            DeskGraph::None => Vec::new(),
            _ => recent(std::slice::from_ref(gauge), timeline),
        })
        .collect::<Vec<_>>()
    };
    let captions = captions(gauges);
    let missing = text("format.missing");
    let cell = |index: usize, at: usize| {
        let gauge = &gauges[index];
        let part = &gauge.parts[at];
        let metric = gauge.reading.metric;
        let leads = index < leading;
        let key = desk_name_of(&gauge.reading, at);
        let own = look.names.get(&key).cloned();
        let paired = gauge.parts.len() > 1;
        // A pair, or one rate of it.
        let rated = paired || gauge.reading.rate.is_some();
        let usual = if paired && one {
            part.mark.clone()
        } else if paired {
            tr!(
                "components.metric.onDevice",
                device = captions[index].clone(),
                metric = part.mark.clone()
            )
        } else if fans {
            fan_mark(&gauge.reading)
        } else {
            captions[index].clone()
        };
        let mark = if leads && one && !rated && !fans {
            String::new()
        } else if !one
            || rated
            || fans
            || part.quiet
            || part.text == missing
            || unclear(metric)
            || marks(&look.unitless, &gauge.reading)
        {
            // Without a value or its unit there is nothing to tell by.
            own.clone().unwrap_or_else(|| usual.clone())
        } else {
            own.clone().unwrap_or_default()
        };
        // Beside other devices' values it goes by its device, which may have
        // a short name.
        let device = !one && own.is_none() && usual == device_title(gauge);
        let brief = device.then(|| device_brief(gauge));
        let series = series.get(index).and_then(|parts| parts.get(at));
        let last = series
            .and_then(|series| series.last())
            .map(|value| f64::from(*value));
        let fill = if rated {
            last.filter(|_| part.value.is_some())
        } else {
            let turned = turns(metric) && gauge.value.is_some();
            gauge.fraction.or_else(|| last.filter(|_| turned))
        };
        let name = own.unwrap_or(usual);
        Cell {
            key,
            metric,
            brief: brief.unwrap_or_else(|| name.clone()),
            name,
            mark,
            text: part.text.clone(),
            widest: part.widest.clone(),
            level: if paired {
                pair_level(gauge, at)
            } else {
                gauge.level
            },
            rate_warning: rated
                && gauge
                    .bounds
                    .is_some_and(|bounds| bounds.high.is_some() || bounds.critical.is_some()),
            paired,
            quiet: part.quiet,
            bar: gauge.bar || ((leads || alike) && (rated || turns(metric))),
            fill: fill.map(steps),
            tone: gauge.tone,
            graph: graphs[index],
        }
    };
    // A gauge's parts, the other way round where so chosen.
    let order = |index: usize| {
        let gauge: &Gauge = &gauges[index];
        let mut parts = (0..gauge.parts.len()).collect::<Vec<_>>();
        if parts.len() == 2 && look.swapped.contains(&gauge.reading.text()) {
            parts.reverse();
        }
        parts.into_iter().map(move |at| (index, at))
    };
    let cells = |range: Range<usize>| {
        range
            .flat_map(order)
            .map(|(index, at)| cell(index, at))
            .collect::<Vec<_>>()
    };
    let curve = (0..drawn)
        .flat_map(order)
        .map(|(index, at)| {
            let curved = graphs[index].curves();
            let series = series[index].get(at).filter(|_| curved);
            let values = series.into_iter().flatten();
            values.map(|value| steps(f64::from(*value))).collect()
        })
        .collect::<Vec<Vec<u16>>>();
    // Beside the title goes what was put there, or else a temperature under
    // its device's name: its unit says enough.
    let raised = {
        let after = (leading..gauges.len()).flat_map(order).collect::<Vec<_>>();
        let own = |index: usize| own_of(&look.raised, &gauges[index].reading).copied();
        let single = |index: usize| gauges[index].parts.len() == 1;
        let warm = |index: usize| {
            let (gauge, part) = (&gauges[index], &gauges[index].parts[0]);
            one && part.unit == Some(Unit::Celsius)
                && part.value.is_some()
                && !unclear(gauge.reading.metric)
                && !look.names.contains_key(&desk_name_of(&gauge.reading, 0))
        };
        (after
            .iter()
            .position(|(index, _)| single(*index) && own(*index) == Some(true)))
        .or_else(|| {
            (after
                .iter()
                .position(|(index, _)| single(*index) && warm(*index)))
            .filter(|at| own(after[*at].0) != Some(false))
        })
        .filter(|_| !alike)
    };
    let (title, brief) = match look.titles.get(&key) {
        Some(own) => (own.clone(), own.clone()),
        None if one => titles(gauges),
        None => {
            let title = mixed_title(gauges);
            (title.clone(), title)
        }
    };
    Block {
        first: first.reading.text(),
        metric: first.reading.metric,
        title,
        brief,
        main: cells(0..leading),
        rest: cells(leading..gauges.len()),
        raised,
        graph,
        align: match look.align_of(&key) {
            Align::Auto => Align::Left,
            own => own,
        },
        arrange,
        wide: look.wide.contains(&key),
        curve: if curve.iter().all(Vec::is_empty) {
            Vec::new()
        } else {
            curve
        },
        key,
    }
}

/// Whether the reading at `at` of `gauges`, a group, can go under its name,
/// right after the device's pair of rates and without a name of its own: a
/// temperature, whose unit, where it shows, says enough there.
pub fn goes_unnamed(gauges: &[Gauge], at: usize, names: &BTreeMap<String, String>) -> bool {
    let [before, gauge] = match gauges.get(at.wrapping_sub(1)..=at) {
        Some([before, gauge]) => [before, gauge],
        _ => return false,
    };
    let warm =
        |part: &Part| part.unit == Some(Unit::Celsius) && figure_of(&part.widest) != part.widest;
    one_device(gauges)
        && before.parts.len() == 2
        && matches!(gauge.parts.as_slice(), [part] if warm(part))
        && !unclear(gauge.reading.metric)
        && !names.contains_key(&desk_name_of(&gauge.reading, 0))
}

/// `values` in turn, both rates of a pair together where they stand over one
/// another (`stacked`).
pub fn together<'a>(
    values: impl IntoIterator<Item = &'a Cell>,
    stacked: bool,
) -> Vec<(&'a Cell, Option<&'a Cell>)> {
    let mut values = values.into_iter().peekable();
    let mut shown = Vec::new();
    while let Some(value) = values.next() {
        let other = (stacked && value.paired)
            .then(|| values.next_if(|next| next.paired))
            .flatten();
        shown.push((value, other));
    }
    shown
}

/// How many of `count` values of one width, each `width` wide and `gap`
/// apart, stand beside each other in `room`: as many as it holds, but no
/// more than fill the rows they take evenly; at least one.
pub fn abreast(count: usize, width: f32, gap: f32, room: f32) -> usize {
    let holds = ((room + gap) / (width + gap)).floor().max(1.) as usize;
    let rows = count.max(1).div_ceil(holds);
    count.max(1).div_ceil(rows)
}

/// The least a tile takes with its usual padding.
const TILE_LEAST: f32 = 144.;
/// A tile as wide as the default width makes it, two to a row.
const TILE: f32 = 156.;

/// The least a tile takes: its values need their room whatever its padding.
fn least_tile(spaces: &Spaces) -> f32 {
    TILE_LEAST + 2. * (spaces.inside - 10.)
}

/// The gap between tiles, and around them, that `TILE` and `TILE_LEAST` go
/// with.
const TILE_GAP: f32 = 8.;

/// How wide the tiles are: `chosen`, or as much wider as those that go in a
/// row of it at the usual gaps need where theirs are larger, past the widest
/// that can be chosen too. Another spacing then moves no tile to another row.
pub fn tiles_width(chosen: u16, spaces: &Spaces) -> f32 {
    let chosen = f32::from(chosen);
    let columns = ((chosen - TILE_GAP) / (TILE_LEAST + TILE_GAP)).floor();
    let columns = columns.max(1.);
    let needed = columns * least_tile(spaces) + (columns - 1.) * spaces.groups + 2. * spaces.edge;
    chosen.max(needed)
}

/// Where the tiles go in `width`, set apart as `spaces` says: the rows in
/// turn, each tile its index and how many columns it takes; and how many
/// columns there are. A tile takes two when `wide` says so and there are
/// two; the last of a row takes what is left of it.
pub fn tile_rows(width: f32, spaces: &Spaces, wide: &[bool]) -> (usize, Vec<Vec<(usize, usize)>>) {
    let asked = |wide: bool| if wide { 2 } else { 1 };
    let units = wide.iter().map(|wide| asked(*wide)).sum::<usize>().max(1);
    let (gap, around) = (spaces.groups, 2. * spaces.edge);
    let fit = ((width - around + gap) / (least_tile(spaces) + gap)).floor();
    let columns = (fit.max(1.) as usize).min(units);
    let mut rows: Vec<Vec<(usize, usize)>> = Vec::new();
    let mut left = 0;
    for (index, wide) in wide.iter().enumerate() {
        let span = asked(*wide).min(columns);
        if span > left {
            if let Some((_, last)) = rows.last_mut().and_then(|row| row.last_mut()) {
                *last += left;
            }
            rows.push(Vec::new());
            left = columns;
        }
        if let Some(row) = rows.last_mut() {
            row.push((index, span));
        }
        left -= span;
    }
    if let Some((_, last)) = rows.last_mut().and_then(|row| row.last_mut()) {
        *last += left;
    }
    (columns, rows)
}

/// The width the tiles, set apart as `spaces` says, take as an edge is
/// dragged to `width`: a whole number of tiles at their usual width where
/// that is near, within what is offered.
pub fn dragged_width(width: f32, spaces: &Spaces) -> u16 {
    const NEAR: f32 = 10.;
    let least = tiles_width(*TILES_WIDTH.start(), spaces);
    let most = f32::from(*TILES_WIDTH.end());
    let width = width.clamp(least, most);
    let step = TILE + spaces.groups;
    // What the tiles, each with the gap after it, take less than the whole.
    let around = 2. * spaces.edge - spaces.groups;
    let whole = ((width - around) / step).round().max(1.) * step + around;
    let width = if (width - whole).abs() <= NEAR && (least..=most).contains(&whole) {
        whole as u16
    } else {
        width.round() as u16
    };
    // As wide as it will show.
    tiles_width(width, spaces) as u16
}

/// The matrix as an edge is dragged to `width`: the form whose width, as
/// `widths` gives them, is nearest. Without a second further reading the
/// brief form is as wide as the full one; the form shown then stays, or a
/// reading chosen later would be left out unasked.
pub fn dragged_columns(
    width: f32,
    widths: [(DeskColumns, f32); 3],
    shown: DeskColumns,
) -> DeskColumns {
    let rank = |form: DeskColumns| match form {
        form if form == shown => 0,
        DeskColumns::Full => 1,
        _ => 2,
    };
    widths
        .into_iter()
        .min_by(|(one, a), (other, b)| {
            (a - width)
                .abs()
                .total_cmp(&(b - width).abs())
                .then_with(|| rank(*one).cmp(&rank(*other)))
        })
        .map_or(shown, |(form, _)| form)
}

#[cfg(test)]
mod tests {
    use super::{
        STEPS, blocks, dragged_columns, dragged_width, goes_unnamed, tile_rows, tiles_width,
        together,
    };
    use crate::desk_spacing::Spaces;
    use crate::monitor_projection::{gauges, without_units};
    use argus_core::hardware::{CpuFanReading, CpuSensors, DiskStats, Hardware, NicStats};
    use argus_core::monitors::{
        Align, Density, DeskArrange, DeskColumns, DeskGraph, DeskStyle, DesktopMonitor, Metric,
        MonitorGroup, Reading, Thresholds,
    };
    use argus_core::{Snapshot, SystemStats};
    use std::collections::BTreeMap;

    fn fan(channel: u8, rpm: f32) -> CpuFanReading {
        CpuFanReading {
            channel,
            rpm,
            header: None,
        }
    }

    fn snapshot() -> Snapshot {
        Snapshot {
            system: SystemStats {
                cpu: 13.,
                mem_used: 1 << 32,
                mem_total: 1 << 34,
                ..Default::default()
            },
            hardware: Hardware {
                cpu_mhz: Some(5220),
                cpu_sensors: Some(CpuSensors {
                    package_celsius: Some(57.),
                    board_fans: vec![fan(1, 966.), fan(6, 2801.)],
                    ..Default::default()
                }),
                disks: vec![DiskStats {
                    read: Some(4 << 20),
                    write: Some(1 << 20),
                    ..Default::default()
                }],
                nics: vec![NicStats {
                    rx: 100,
                    tx: 50,
                    ..Default::default()
                }],
                ..Default::default()
            },
            ..Default::default()
        }
    }

    fn shown(readings: &[&str], look: &DesktopMonitor) -> Vec<super::Block> {
        let readings = readings
            .iter()
            .filter_map(|text| Reading::parse(text))
            .collect::<Vec<_>>();
        let gauges = gauges(Some(&snapshot()), &readings, false, &Thresholds::default());
        blocks(&gauges, None, look)
    }

    #[test]
    fn a_device_is_a_block_with_its_other_readings_in_their_order() {
        let look = DesktopMonitor::default();
        let shown = shown(
            &["cpu", "cpuClock", "cpuTemperature", "memory", "network"],
            &look,
        );
        assert_eq!(
            shown.iter().map(|b| b.key.as_str()).collect::<Vec<_>>(),
            ["cpu", "memory", "network"]
        );
        let cpu = &shown[0];
        assert_eq!(cpu.main.len(), 1);
        assert_eq!(cpu.main[0].fill, Some(67));
        assert_eq!(
            cpu.rest.iter().map(|cell| cell.metric).collect::<Vec<_>>(),
            [Metric::CpuClock, Metric::CpuTemperature]
        );
        // Their units say what they are; a clock has no limit to fill to.
        assert!(cpu.rest.iter().all(|cell| cell.mark.is_empty()));
        assert!(!cpu.rest[0].bar && cpu.rest[1].bar);
        assert_eq!(shown[2].main.len(), 2);
        assert_eq!(shown[2].main[0].mark, "↓");
    }

    #[test]
    fn a_load_and_a_temperature_keep_room_for_a_third_digit() {
        let readings = ["cpu", "cpuTemperature", "cpuClock", "memoryUsed", "network"];
        let shown = shown(&readings, &DesktopMonitor::default());
        let spare = shown.iter().flat_map(|block| block.cells());
        let spare = spare.map(|cell| cell.spares_a_digit()).collect::<Vec<_>>();
        assert_eq!(spare, [true, true, false, false, false, false]);
    }

    #[test]
    fn a_reading_among_other_devices_has_a_short_name() {
        let readings = ["cpu", "memory", "cpuClock"].map(|text| Reading::parse(text).unwrap());
        let mut look = DesktopMonitor::default();
        look.set_groups(vec![MonitorGroup::new("1", readings.to_vec())]);
        look.names.insert("cpu".into(), "Main".into());
        let shown = shown(&["cpu", "memory", "cpuClock"], &look);
        let cells = shown[0].cells().collect::<Vec<_>>();
        let named = |key: &str| argus_core::i18n::text(&format!("components.metric.memory.{key}"));
        assert_eq!(
            (&cells[1].name, &cells[1].brief),
            (&named("name"), &named("short"))
        );
        // Its own name stands as it is, and what is not its device's too.
        assert_eq!(cells[0].brief, "Main");
        assert_eq!(cells[2].brief, cells[2].name);
    }

    #[test]
    fn a_reading_is_drawn_its_own_way_where_its_tile_shows_all_alike() {
        let mut look = DesktopMonitor {
            graph: DeskGraph::Bar,
            ..Default::default()
        };
        look.drawn = [
            ("cpuTemperature".into(), DeskGraph::Ring),
            ("cpu".into(), DeskGraph::None),
        ]
        .into();
        let readings = ["cpu", "cpuTemperature", "cpuClock"];
        let graphs = |look: &DesktopMonitor| {
            let shown = shown(&readings, look);
            let of = shown[0].cells().map(|cell| cell.graph).collect::<Vec<_>>();
            (shown[0].graph, of)
        };
        // One value leads: it alone is drawn, and has what it was given.
        let none = DeskGraph::None;
        assert_eq!(graphs(&look), (none, vec![none, none, none]));
        look.drawn.remove("cpu");
        assert_eq!(
            graphs(&look),
            (DeskGraph::Bar, vec![DeskGraph::Bar, none, none])
        );
        look.arranges = [("cpu".into(), DeskArrange::Side)].into();
        assert_eq!(
            graphs(&look),
            (
                DeskGraph::Bar,
                vec![DeskGraph::Bar, DeskGraph::Ring, DeskGraph::Bar]
            )
        );
        // What its group has goes before what all have.
        look.graphs = [("cpu".into(), none)].into();
        assert_eq!(graphs(&look), (none, vec![none, DeskGraph::Ring, none]));
    }

    #[test]
    fn one_value_stands_beside_the_title() {
        let mut look = DesktopMonitor::default();
        let raised = |look: &DesktopMonitor, readings: &[&str]| shown(readings, look)[0].raised;
        let all = ["cpu", "cpuClock", "cpuTemperature"];
        // A temperature of itself, by its unit.
        assert_eq!(raised(&look, &all), Some(1));
        assert_eq!(raised(&look, &["cpu", "cpuClock"]), None);
        look.raised = [("cpuTemperature".into(), false)].into();
        assert_eq!(raised(&look, &all), None);
        look.raised = [("cpuClock".into(), true)].into();
        assert_eq!(raised(&look, &all), Some(0));
        // All shown alike, none does.
        look.arranges = [("cpu".into(), DeskArrange::Lines)].into();
        assert_eq!(raised(&look, &all), None);
    }

    #[test]
    fn a_reading_without_its_unit_goes_by_its_name() {
        let look = DesktopMonitor {
            unitless: ["cpuClock".into()].into(),
            ..Default::default()
        };
        let shown = shown(&["cpu", "cpuClock", "cpuTemperature"], &look);
        let marks = shown[0].rest.iter().map(|cell| cell.mark.is_empty());
        assert_eq!(marks.collect::<Vec<_>>(), [false, true]);
    }

    #[test]
    fn a_tile_keeps_its_values_to_the_side_chosen_for_it() {
        let mut look = DesktopMonitor {
            aligns: [("memory".into(), Align::Right)].into(),
            ..Default::default()
        };
        let aligns = |look: &DesktopMonitor| {
            let shown = shown(&["cpu", "memory"], look);
            shown.iter().map(|block| block.align).collect::<Vec<_>>()
        };
        assert_eq!(aligns(&look), [Align::Left, Align::Right]);
        look.align = Align::Center;
        assert_eq!(aligns(&look), [Align::Center, Align::Right]);
    }

    #[test]
    fn a_reading_without_a_value_goes_by_its_name() {
        let look = DesktopMonitor::default();
        let shown = shown(&["gpu", "gpuClock", "gpuTemperature"], &look);
        assert_eq!(shown[0].rest.len(), 2);
        for cell in &shown[0].rest {
            assert_eq!(cell.text, argus_core::i18n::text("format.missing"));
            assert!(!cell.mark.is_empty() && cell.mark == cell.name);
        }
    }

    #[test]
    fn rates_and_fans_fill_towards_their_peak() {
        let look = DesktopMonitor {
            graph: DeskGraph::Bar,
            ..Default::default()
        };
        let shown = shown(
            &["disk", "network", "boardFan@fan:1", "boardFan@fan:6"],
            &look,
        );
        let fills = |at: usize| {
            let block: &super::Block = &shown[at];
            block.main.iter().map(|cell| cell.fill).collect::<Vec<_>>()
        };
        // The faster is the peak; an idle adapter stays low.
        assert_eq!(fills(0), [Some(STEPS), Some(STEPS / 4)]);
        assert_eq!(fills(1), [Some(0), Some(0)]);
        // Two fans are a pair, of 3000 turns a minute at most.
        assert_eq!(shown[2].key, "fan");
        let marks = shown[2].main.iter().map(|cell| cell.mark.as_str());
        assert_eq!(marks.collect::<Vec<_>>(), ["#2", "#7"]);
        assert_eq!(fills(2), [Some(165), Some(478)]);
        assert!(shown.iter().all(|block| block.curve.is_empty()));
    }

    #[test]
    fn both_rates_keep_warning_room_only_with_a_limit() {
        let readings = [Metric::Disk, Metric::Network].map(Reading::from);
        let mut limits = Thresholds::default();
        limits.0.entry(Metric::Disk.name()).or_default().critical = Some(2_000_000.);
        let gauges = gauges(Some(&snapshot()), &readings, false, &limits);
        let blocks = blocks(&gauges, None, &DesktopMonitor::default());
        assert_ne!(blocks[0].main[0].level, blocks[0].main[1].level);
        assert!(blocks[0].main.iter().all(|cell| cell.rate_warning));
        assert!(blocks[1].main.iter().all(|cell| !cell.rate_warning));
    }

    #[test]
    fn a_temperature_alone_goes_under_the_name_of_its_rates() {
        let of = |readings: &[&str]| {
            let readings = readings.iter().filter_map(|text| Reading::parse(text));
            let readings = readings.collect::<Vec<_>>();
            gauges(Some(&snapshot()), &readings, false, &Thresholds::default())
        };
        let usual = BTreeMap::new();
        let disk = of(&["disk", "diskTemperature", "diskActive"]);
        let goes = |at: usize| goes_unnamed(&disk, at, &usual);
        assert_eq!([0, 1, 2, 3].map(goes), [false, true, false, false]);
        // One with a name of its own keeps it; one of another device says
        // whose it is.
        let named = [("diskTemperature".to_owned(), "Flash".to_owned())].into();
        assert!(!goes_unnamed(&disk, 1, &named));
        let mut bare = disk.clone();
        without_units(&mut bare, &["diskTemperature".to_owned()].into());
        assert!(!goes_unnamed(&bare, 1, &usual));
        assert!(!goes_unnamed(&of(&["disk", "cpuTemperature"]), 1, &usual));
        assert!(!goes_unnamed(&of(&["cpu", "cpuTemperature"]), 1, &usual));
    }

    #[test]
    fn the_rates_of_a_pair_stay_together_over_one_another() {
        let mut look = DesktopMonitor::default();
        let of = ["cpu", "disk", "network", "gpu"].map(|key| Reading::parse(key).unwrap());
        look.set_groups(vec![MonitorGroup::new("1:cpu", of.to_vec())]);
        let shown = shown(&["cpu", "disk", "network", "gpu"], &look);
        let sizes = |stacked: bool| {
            let values = together(shown[0].cells(), stacked).into_iter();
            values
                .map(|(one, other)| (one.metric, other.map(|other| other.metric)))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            sizes(true),
            [
                (Metric::Cpu, None),
                (Metric::Disk, Some(Metric::Disk)),
                (Metric::Network, Some(Metric::Network)),
                (Metric::Gpu, None),
            ]
        );
        assert_eq!(sizes(false).len(), 6);
    }

    #[test]
    fn names_of_ones_own_stand_for_devices_values_and_marks() {
        let mut look = DesktopMonitor::default();
        look.titles.insert("cpu".into(), "Main".into());
        look.names.insert("cpuTemperature".into(), "Core".into());
        look.names.insert("+network".into(), "Up".into());
        look.swapped.insert("network".into());
        look.wide.insert("cpu".into());
        look.graphs.insert("network".into(), DeskGraph::None);
        let shown = shown(&["cpu", "cpuTemperature", "network"], &look);
        assert_eq!(shown[0].title, "Main");
        assert!(shown[0].wide && !shown[1].wide);
        assert_eq!(shown[0].rest[0].mark, "Core");
        assert_eq!(shown[1].graph, DeskGraph::None);
        let marks = shown[1].main.iter().map(|cell| cell.mark.as_str());
        assert_eq!(marks.collect::<Vec<_>>(), ["Up", "↓"]);
        assert_eq!(shown[1].first, "network");
    }

    #[test]
    fn an_empty_name_hides_a_devices_a_values_or_a_mark() {
        let mut look = DesktopMonitor::default();
        look.titles.insert("network".into(), String::new());
        look.names.insert("network".into(), String::new());
        look.names.insert("gpuTemperature".into(), String::new());
        let shown = shown(&["network", "gpu", "gpuTemperature"], &look);
        let network = &shown[0];
        assert_eq!((network.title.as_str(), network.brief.as_str()), ("", ""));
        let marks = network.main.iter().map(|cell| cell.mark.as_str());
        assert_eq!(marks.collect::<Vec<_>>(), ["", "↑"]);
        // Without a value too, where it would say what is missing.
        let temperature = &shown[1].rest[0];
        assert_eq!(temperature.text, argus_core::i18n::text("format.missing"));
        assert!(temperature.name.is_empty() && temperature.mark.is_empty());
    }

    #[test]
    fn a_block_keeps_its_settings_by_its_device() {
        let key = |text: &str| Reading::parse(text).unwrap().device_key();
        assert_eq!(key("gpuClock"), "gpu");
        assert_eq!(key("gpuClock@gpu:x"), "gpu@gpu:x");
        assert_eq!(key("boardFan@fan:1"), key("boardFan@fan:6"));
    }

    fn tile_spaces(density: Density) -> Spaces {
        Spaces::of(&DesktopMonitor {
            style: DeskStyle::Tiles,
            density,
            ..DesktopMonitor::default()
        })
    }

    #[test]
    fn tiles_keep_their_rows_and_their_least_width_whatever_the_gaps() {
        let usual = tile_spaces(Density::Standard);
        for density in Density::ALL {
            let spaces = tile_spaces(density);
            let around = 2. * spaces.edge;
            for width in (164..=1000).step_by(7) {
                let shown = tiles_width(width, &spaces);
                if density == Density::Standard {
                    assert_eq!(shown, f32::from(width));
                }
                assert_eq!(
                    f32::from(dragged_width(shown, &spaces)),
                    tiles_width(dragged_width(shown, &spaces), &spaces)
                );
                let (columns, _) = tile_rows(shown, &spaces, &[false; 8]);
                if density == Density::Loose {
                    assert_eq!(
                        columns,
                        tile_rows(shown.min(f32::from(width)), &usual, &[false; 8]).0
                    );
                }
                let gaps = spaces.groups * (columns - 1) as f32;
                let tile = (shown - around - gaps) / columns as f32;
                assert!(tile + 0.01 >= super::least_tile(&spaces), "{width} {tile}");
            }
            // An edge dragged near two tiles at their usual width takes it.
            let two = 2. * 156. + spaces.groups + around;
            assert_eq!(f32::from(dragged_width(two + 6., &spaces)), two);
        }
    }

    #[test]
    fn tiles_fill_every_row() {
        let spaces = tile_spaces(Density::Standard);
        let six = [false; 6];
        // Two columns at the usual width, one where only one fits.
        let (columns, rows) = tile_rows(336., &spaces, &six);
        assert_eq!((columns, rows.len()), (2, 3));
        assert_eq!(tile_rows(172., &spaces, &six).1.len(), 6);
        // The last of a row takes what is left of it.
        assert_eq!(
            tile_rows(500., &spaces, &[false; 4]).1,
            [vec![(0, 1), (1, 1), (2, 1)], vec![(3, 3)]]
        );
        assert_eq!(
            tile_rows(336., &spaces, &[false, true, false]).1,
            [vec![(0, 2)], vec![(1, 2)], vec![(2, 2)]]
        );
        // One asked to be wide takes the one column there is.
        assert_eq!(tile_rows(172., &spaces, &[true]).1, [vec![(0, 1)]]);
        // No more columns than tiles.
        assert_eq!(tile_rows(1000., &spaces, &[false, false]).0, 2);
        assert!(tile_rows(336., &spaces, &[]).1.is_empty());
        for width in 164..=1000 {
            let wide = [false, true, false, false, true, false, true];
            let (columns, rows) = tile_rows(width as f32, &spaces, &wide);
            for row in &rows {
                assert_eq!(row.iter().map(|(_, span)| span).sum::<usize>(), columns);
            }
            assert_eq!(rows.iter().flatten().count(), wide.len());
        }
    }

    #[test]
    fn a_dragged_edge_snaps_to_whole_tiles_and_to_the_nearest_form() {
        let spaces = tile_spaces(Density::Standard);
        assert_eq!(dragged_width(330., &spaces), 336);
        assert_eq!(dragged_width(345., &spaces), 336);
        assert_eq!(dragged_width(360., &spaces), 360);
        assert_eq!(dragged_width(20., &spaces), 172);
        assert_eq!(dragged_width(9000., &spaces), 992);
        assert_eq!(dragged_width(980., &spaces), 980);
        let forms = [
            (DeskColumns::Brief, 204.),
            (DeskColumns::Full, 268.),
            (DeskColumns::Double, 538.),
        ];
        let from = |shown| move |width| dragged_columns(width, forms, shown);
        assert_eq!(from(DeskColumns::Full)(210.), DeskColumns::Brief);
        assert_eq!(from(DeskColumns::Brief)(300.), DeskColumns::Full);
        assert_eq!(from(DeskColumns::Brief)(900.), DeskColumns::Double);
        // As wide as each other: the one shown stays.
        let alike = [
            (DeskColumns::Brief, 230.),
            (DeskColumns::Full, 230.),
            (DeskColumns::Double, 420.),
        ];
        for (shown, then) in [
            (DeskColumns::Brief, DeskColumns::Brief),
            (DeskColumns::Full, DeskColumns::Full),
            (DeskColumns::Double, DeskColumns::Full),
        ] {
            assert_eq!(dragged_columns(60., alike, shown), then);
        }
    }
}
