//! What the taskbar monitor shows, laid out in one of five styles
//! (`TaskbarStyle`):
//!
//! - labels: short readings in columns of two rows (one on a taskbar too low
//!   for two), with names on the left and values aligned to the right;
//! - graphs: the same two rows, each reading over its recent curve, faint
//!   enough to read through;
//! - curves: a tile per reading, its name and value over its recent curve in
//!   its device's colour;
//! - capsules: a rounded capsule per reading in one row, a dot in its
//!   device's colour before its name and value;
//! - figures: a small name over a large figure.
//!
//! The live taskbar keeps the widest reading seen in the last minute
//! (`Reserve`). Curve tiles and static previews use the sample for the
//! selected format (`Cell::widest`). The sizes follow the
//! taskbar's height (`size_scale`; capsules, whose pill follows it too,
//! down to a lower bound on a much lower one, `pill_scale`).
//! Curves and figures need two rows of text; a lower taskbar
//! shows labels, capsules shrinking instead.
//!
//! A vertical taskbar stacks the readings down its width instead, in each
//! of the five styles (`lay_out_column`, in `column`). Where the taskbar
//! has less room than the readings take, only the first ones that fit show
//! (`lay_out_within`, and the room `lay_out_column` takes), each whole, and
//! after them a mark counting the others ("+3", `More`) where it fits too.
//! The layout names the readings cut (`Layout::cut`), for the interface to
//! list.
//!
//! What a style draws of the values (a curve, a bar) and puts behind them (a
//! card, a capsule) can be chosen by itself, for all readings or for one
//! (`dress`); a style with nothing chosen over it is as above.
//!
//! Readings next to one another that open one card, a device's, make a
//! block (`Spot::target`): the pointer anywhere on it rests on the block,
//! which lights up as one (`Layout::lit`).
//!
//! The layout measures text through `Fonts`; the interface sets and draws it
//! with DirectWrite (`shell/taskbar_draw.rs` in `src-gpui`, its `Painter`).
use argus_core::monitors::{
    Align, BarGraph, BarPlate, ColorMode, Density, Gap, Gaps, Metric, Reading, Separator,
    TaskbarMonitor, TaskbarSize, TaskbarStyle as Style, parse_hex_color,
};
use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

pub use crate::heat::Level;

mod column;
mod dress;
mod places;
mod spacing;
pub use column::lay_out_column;
use dress::plates;
pub use dress::{Meter, Own};
pub use places::gap_places;
use spacing::{Between, UnitSet, aligned};
pub use spacing::{Divider, aligns, gap_width};

/// One reading on the taskbar.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cell {
    /// Its short name: "CPU", or an arrow for a rate.
    pub label: String,
    /// Its parameter's name ("Temp") when it follows a reading of the same
    /// device, which names the device; empty otherwise. It stands for
    /// `label` where the device shows anyway: by colour, or by that
    /// reading beside it (`Cell::tag`).
    pub name: String,
    /// Readings of one device in a row share this; others differ.
    pub run: usize,
    /// The reading it shows, as saved ("memory", "disk@…"): where it keeps
    /// its room, wherever it moves among the others.
    pub key: String,
    pub value: String,
    /// The widest value it takes, so that it keeps its room.
    pub widest: String,
    /// High enough to show amber, or critical: red.
    pub level: Level,
    /// `value` says why there is none ("未开启"): in plain ink and as
    /// quiet as a unit, in every style.
    pub quiet: bool,
}

impl Cell {
    fn value_shade(&self) -> Shade {
        if self.quiet { Shade::Unit } else { Shade::Full }
    }

    /// What it is called where its device's colour marks it: its
    /// parameter's name after a reading of its device, else its short name.
    fn tag(&self) -> &str {
        if self.name.is_empty() {
            &self.label
        } else {
            &self.name
        }
    }

    /// Where it keeps its room in `style`: its reading and its mark (a
    /// pair's two rates differ by theirs), not its place, which another
    /// reading takes when one is added, removed or moved; and the widest
    /// value it takes, so that its values written another way (another
    /// format or unit) start afresh, without the room of the old ones.
    fn kept(&self, style: &str) -> String {
        format!("{style}:{}:{}:{}", self.key, self.label, self.widest)
    }

    /// What it is called in plain text after `before` (the cell above it,
    /// or to its left in a single row): its parameter's name only next to
    /// a reading of its device.
    fn tag_after(&self, before: Option<&Cell>) -> &str {
        if before.is_some_and(|before| before.run == self.run) {
            self.tag()
        } else {
            &self.label
        }
    }
}

/// The device a reading is of, for its colour.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tone {
    #[default]
    Plain,
    Cpu,
    Memory,
    Gpu,
    Npu,
    Disk,
    Network,
    Battery,
}

impl Tone {
    /// Whether its readings open a card about their device, as
    /// `reading_card::Device::of` has it: a battery's charge and the time
    /// since Windows started have none.
    fn carded(self) -> bool {
        !matches!(self, Tone::Plain | Tone::Battery)
    }
}

/// What one metric shows: one cell, or the two of a pair of rates (disk,
/// network), which keep together; its device, and its recent values for a
/// curve (0–1, oldest first; empty without a history).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Group {
    pub cells: Vec<Cell>,
    pub tone: Tone,
    pub history: Vec<f32>,
    /// A pair's rates kept apart, one series to a row of `graphs`; empty
    /// for one value.
    pub pair: Vec<Vec<f32>>,
    /// Which of the groups made by hand it is in; none where the readings
    /// of each device go together.
    pub bunch: Option<usize>,
    /// What it, or that group, has in place of the monitor's.
    pub own: Own,
}

/// The card a reading opens: its device's kind (by its tone), which one of
/// that kind it is (`Reading::device`), and whether it ranks applications by
/// dedicated GPU memory rather than by load (`reading_card::busiest_of`).
type Card = (Tone, Option<String>, bool);

impl Group {
    /// The card its reading opens; none for a battery's charge and the time
    /// since Windows started.
    fn card(&self) -> Option<Card> {
        if !self.tone.carded() {
            return None;
        }
        let reading = Reading::parse(&self.cells.first()?.key);
        let memory = reading
            .as_ref()
            .is_some_and(|reading| reading.metric == Metric::GpuMemory);
        let device = reading.and_then(|reading| reading.device);
        Some((self.tone, device, memory))
    }

    /// `self` and `other` each show one value, both of the same device.
    fn beside(&self, other: &Group) -> bool {
        self.cells.len() == 1 && other.cells.len() == 1 && self.akin(other)
    }

    /// `self` and `other` are of one device, whatever they show of it.
    fn akin(&self, other: &Group) -> bool {
        let device = |group: &Group| {
            let reading = Reading::parse(&group.cells.first()?.key)?;
            Some((group.tone, reading.device))
        };
        device(self).is_some_and(|of| device(other) == Some(of))
    }
}

/// Whether the groups at `a` and `b` of `groups` go together, of one device
/// or in one group made by hand: the gap between them is then the one
/// within it.
fn together(groups: &[Group], a: usize, b: usize) -> bool {
    match (groups[a].bunch, groups[b].bunch) {
        (Some(one), Some(other)) => one == other,
        _ => a == b || groups[a].akin(&groups[b]),
    }
}

/// The readings that stand together in `groups` as they are laid out where
/// none was grouped by hand, by their places: those of a device in turn and,
/// where labels take two `rows`, what shares a column with one of them. A
/// group made by hand of each is laid out the same.
pub fn standing(groups: &[Group], rows: usize) -> Vec<Vec<usize>> {
    let mut found: Vec<Vec<usize>> = Vec::new();
    for column in columns(groups, rows) {
        let mut places = column.iter().map(|(_, place)| *place).collect::<Vec<_>>();
        places.dedup();
        let last = found.last().and_then(|places| places.last()).copied();
        let joins = last.is_some_and(|last| together(groups, last, places[0]));
        match found.last_mut() {
            Some(found) if joins => {
                found.extend(places.into_iter().filter(|place| Some(*place) != last));
            }
            _ => found.push(places),
        }
    }
    found
}

/// Arranges the groups in columns of `rows` cells, each cell with the group
/// it is of: a group's cells stay together, and single cells share a column
/// in order. A device's single values next to one another start a column of
/// their own rather than be parted by one already open; only what is left
/// over of them shares its column with the next device's. Groups made by hand
/// share none, and each is filled in its order.
fn columns(groups: &[Group], rows: usize) -> Vec<Vec<(&Cell, usize)>> {
    let mut columns: Vec<Vec<(&Cell, usize)>> = Vec::new();
    // The column a single cell opened, which the next single cell fills.
    let mut open: Option<usize> = None;
    for (place, group) in groups.iter().enumerate() {
        if rows < 2 {
            columns.extend(group.cells.iter().map(|cell| vec![(cell, place)]));
            continue;
        }
        // Groups arranged by hand open their own columns.
        if group.bunch.is_some()
            && (group.cells.len() > 1 || place == 0 || groups[place - 1].bunch != group.bunch)
        {
            open = None;
        }
        // Keep disks in the order chosen in the editor. A single value may
        // share the preceding column, but must not jump back across a pair
        // of rates (including the disk's own read and write speeds).
        if group.tone == Tone::Disk
            && (group.cells.len() > 1 || open.is_some_and(|i| i + 1 < columns.len()))
        {
            open = None;
        }
        match group.cells.as_slice() {
            [] => {}
            [cell] => {
                let follows = place > 0 && groups[place - 1].beside(group);
                let leads = groups.get(place + 1).is_some_and(|next| group.beside(next));
                if leads && !follows && group.bunch.is_none() {
                    open = None;
                }
                match open.take() {
                    Some(index) => columns[index].push((cell, place)),
                    None => {
                        open = Some(columns.len());
                        columns.push(vec![(cell, place)]);
                    }
                }
            }
            cells => columns.extend(
                cells
                    .chunks(rows)
                    .map(|chunk| chunk.iter().map(|cell| (cell, place)).collect()),
            ),
        }
    }
    columns
}

/// What the cell at `row` of column `index` of `columns` goes by in the
/// labels style: a parameter goes by its own name only under (or in one
/// row, after) a reading of its device; a column's first name names its
/// device.
fn column_tag<'a>(
    columns: &[Vec<(&'a Cell, usize)>],
    index: usize,
    row: usize,
    rows: usize,
) -> &'a str {
    let column = &columns[index];
    let before = match row {
        0 if rows == 1 && index > 0 => columns[index - 1].last().map(|(cell, _)| *cell),
        0 => None,
        row => Some(column[row - 1].0),
    };
    column[row].0.tag_after(before)
}

/// What each of `groups` with a single value goes by in the labels style
/// on `rows` rows, where it stands among the others (`column_tag`); none
/// for a pair of rates, whose cells go by their marks.
pub fn label_tags(groups: &[Group], rows: usize) -> Vec<Option<String>> {
    let rows = rows.clamp(1, 2);
    let columns = columns(groups, rows);
    let mut tags = vec![None; groups.len()];
    for (index, column) in columns.iter().enumerate() {
        for (row, (_, place)) in column.iter().enumerate() {
            if groups[*place].cells.len() == 1 {
                tags[*place] = Some(column_tag(&columns, index, row, rows).to_owned());
            }
        }
    }
    tags
}

/// What a layout measures text with.
pub trait Fonts {
    /// The width of `text` set `size` pixels high, in a value's weight or a
    /// name's.
    fn width(&self, text: &str, size: i32, value: bool) -> i32;
    /// The capitals' height at `size`.
    fn cap(&self, size: i32) -> f32;
}

/// The colour of a text run.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Paint {
    Ink,
    Monochrome,
    Custom([u8; 3]),
    High,
    Critical,
    Tone(Tone),
}

impl Paint {
    /// The colour of a value at `level`: none while normal.
    pub fn of(level: Level) -> Option<Paint> {
        match level {
            Level::Normal => None,
            Level::High => Some(Paint::High),
            Level::Critical => Some(Paint::Critical),
        }
    }
}

/// How strongly a run shows: a value in full, a name quieter, a unit
/// quieter still.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shade {
    Full,
    Name,
    Unit,
}

/// Where a text goes, in pixels of the image.
#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    pub text: String,
    pub x: i32,
    pub baseline: i32,
    /// Its size, pixels.
    pub size: i32,
    /// Set in the value's weight rather than the name's.
    pub value: bool,
    pub paint: Paint,
    pub shade: Shade,
}

/// A tile behind a reading, with its curve.
#[derive(Clone, Debug, PartialEq)]
pub struct Tile {
    pub rect: [i32; 4],
    /// Where its curve goes.
    pub curve: [i32; 4],
    /// Empty where it has none.
    pub history: Vec<f32>,
    pub paint: Paint,
    /// Its shape, none where only its curve shows.
    pub plate: BarPlate,
}

/// A curve behind a reading's text, in the two rows of `graphs`.
#[derive(Clone, Debug, PartialEq)]
pub struct Band {
    /// Where its curve goes.
    pub curve: [i32; 4],
    pub history: Vec<f32>,
    pub paint: Paint,
}

/// A capsule behind a reading, and the dot that marks its device; or what
/// lies behind a group.
#[derive(Clone, Debug, PartialEq)]
pub struct Pill {
    pub rect: [i32; 4],
    /// The dot's centre and radius, none for a rate (its arrow marks it).
    pub dot: Option<([f32; 2], f32)>,
    pub paint: Paint,
    /// Its shape, none where only its dot shows.
    pub plate: BarPlate,
}

/// The mark after the readings that fit, counting those that do not
/// ("+3"): a rounded fill, its text in the middle.
#[derive(Clone, Debug, PartialEq)]
pub struct More {
    pub rect: [i32; 4],
    pub run: Run,
}

/// What lies at a point of the monitor: a reading, by its key
/// (`Cell::key`), or the mark counting those cut.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    Reading(String),
    More,
}

/// The room of a reading or of the mark, sharing the space between it and
/// the next: where the pointer resting opens its card.
#[derive(Clone, Debug, PartialEq)]
pub struct Spot {
    /// What the pointer rests on here: the block of the reading, by its
    /// first reading (the reading itself, alone or first), or the mark.
    /// Readings next to one another that open one card make a block.
    pub target: Target,
    /// The reading here, or the mark.
    pub reading: Target,
    /// Left, top, right and bottom, in pixels of the image.
    pub rect: [i32; 4],
}

/// What lights up of a reading or of the mark while the pointer is on its
/// block, as a taskbar button does under the pointer: a part of the block's
/// `Glow`.
#[derive(Clone, Debug, PartialEq)]
pub struct Lit {
    /// The block it is of (`Spot::target`).
    pub target: Target,
    /// The reading itself, of which a pair in two rows has two.
    pub reading: Target,
    /// Left, top, right and bottom, in pixels of the image.
    pub rect: [i32; 4],
    pub shape: Shape,
}

/// What lights up of a block of readings, or of the mark, while the pointer
/// is on it (`Layout::lit`).
#[derive(Clone, Debug, PartialEq)]
pub struct Glow {
    /// The block, by its first reading, or the mark.
    pub target: Target,
    /// Left, top, right and bottom, in pixels of the image: the lines,
    /// figures, tiles or capsules of its readings. A button's parts also
    /// span the gaps between those that face one another, so that they
    /// touch and fill as one shape; tiles and capsules keep apart.
    pub rects: Vec<[i32; 4]>,
    pub shape: Shape,
}

impl Glow {
    /// The smallest rectangle holding all of it.
    pub fn bounds(&self) -> [i32; 4] {
        self.rects.iter().copied().reduce(union).unwrap_or_default()
    }
}

/// The fill that lights a reading up: its own tile or capsule, or, for the
/// text of labels and figures and for the mark, a button's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    /// A button's rounded fill, kept clear of the taskbar's edges across
    /// it as the taskbar's own buttons' are.
    Button,
    /// A curve's tile.
    Tile,
    /// A capsule.
    Pill,
}

/// The monitor laid out at one size.
#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    pub width: i32,
    pub height: i32,
    pub runs: Vec<Run>,
    pub tiles: Vec<Tile>,
    pub bands: Vec<Band>,
    pub pills: Vec<Pill>,
    /// The bars under the readings' text.
    pub meters: Vec<Meter>,
    /// What stands between two devices.
    pub dividers: Vec<Divider>,
    /// The gaps between two devices along a horizontal taskbar, as high as
    /// it: left, top, right and bottom. The monitor's editor takes hold of
    /// them; a vertical taskbar's are not noted.
    pub seams: Vec<[i32; 4]>,
    /// The labels' text size, pixels.
    pub font: i32,
    /// How much of the text and tiles shows, percent; the taskbar's own
    /// background shows through the rest.
    pub opacity: u8,
    /// Laid out down a vertical taskbar (`lay_out_column`), its width the
    /// taskbar's, rather than along a horizontal one.
    pub vertical: bool,
    /// The readings with no room, by their keys (`Cell::key`), in their
    /// order: all of them when none fits, none when all fit.
    pub cut: Vec<String>,
    /// After the readings that fit, the mark counting those cut; none when
    /// none are cut or the mark has no room either.
    pub more: Option<More>,
    /// Where each reading shown lies, and the mark, together covering the
    /// whole monitor: two readings in one column of labels share it, one
    /// over the other. In reading order, each with its block.
    pub spots: Vec<Spot>,
    /// What lights up of each reading shown, and of the mark: a reading's
    /// text in each row it takes, or its tile or capsule, under its block.
    pub lit: Vec<Lit>,
}

impl Default for Layout {
    fn default() -> Self {
        Self {
            width: 0,
            height: 0,
            runs: Vec::new(),
            tiles: Vec::new(),
            bands: Vec::new(),
            pills: Vec::new(),
            meters: Vec::new(),
            dividers: Vec::new(),
            seams: Vec::new(),
            font: 0,
            opacity: 100,
            vertical: false,
            cut: Vec::new(),
            more: None,
            spots: Vec::new(),
            lit: Vec::new(),
        }
    }
}

/// How much a layout holds of what it draws and notes, to cut it short
/// there.
#[derive(Clone, Copy, Default)]
struct Drawn {
    runs: usize,
    tiles: usize,
    bands: usize,
    pills: usize,
    meters: usize,
    dividers: usize,
    seams: usize,
}

impl Layout {
    fn drawn(&self) -> Drawn {
        Drawn {
            runs: self.runs.len(),
            tiles: self.tiles.len(),
            bands: self.bands.len(),
            pills: self.pills.len(),
            meters: self.meters.len(),
            dividers: self.dividers.len(),
            seams: self.seams.len(),
        }
    }

    /// Drops what came after `drawn`.
    fn keep(&mut self, drawn: Drawn) {
        self.runs.truncate(drawn.runs);
        self.tiles.truncate(drawn.tiles);
        self.bands.truncate(drawn.bands);
        self.pills.truncate(drawn.pills);
        self.meters.truncate(drawn.meters);
        self.dividers.truncate(drawn.dividers);
        self.seams.truncate(drawn.seams);
    }

    /// What the pointer rests on at `x`, `y`, in pixels of the image: the
    /// block of the reading there (`Spot::target`), or the mark.
    pub fn at(&self, x: i32, y: i32) -> Option<&Target> {
        self.spots
            .iter()
            .find(|spot| {
                let [left, top, right, bottom] = spot.rect;
                (left..right).contains(&x) && (top..bottom).contains(&y)
            })
            .map(|spot| &spot.target)
    }

    /// The block `target` (any reading of it, or the mark) is in, by its
    /// first reading; none for a reading not shown.
    pub fn block(&self, target: &Target) -> Option<&Target> {
        block_of(&self.spots, target)
    }

    /// All the room the block of `target` takes: its readings' spots, and
    /// a pair of rates in one row of labels takes two columns.
    pub fn span(&self, target: &Target) -> Option<[i32; 4]> {
        span_of(&self.spots, target)
    }

    /// What lights up of the block of `target` while the pointer is on it:
    /// each of its readings' lines, figures, tiles or capsules, a pair of
    /// rates' across its two rows or columns; a button's joined into one
    /// shape across the gaps between them.
    pub fn lit(&self, target: &Target) -> Option<Glow> {
        let block = self.block(target)?;
        let parts = self.lit.iter().filter(|lit| &lit.target == block);
        let shape = parts.clone().next()?.shape;
        let rects = parts.map(|lit| lit.rect).collect::<Vec<_>>();
        Some(Glow {
            target: block.clone(),
            rects: match shape {
                Shape::Button => joined(rects),
                Shape::Tile | Shape::Pill => rects,
            },
            shape,
        })
    }

    /// Notes the gap between two devices that starts at `x`, and puts what
    /// stands between them, if anything does, into it.
    fn divide(&mut self, x: i32, between: Between) {
        self.seams.push([x, 0, x + between.groups(), self.height]);
        if let Some(([left, right], [top, bottom], dot)) = between.mark(x, self.height / 2) {
            self.dividers.push(Divider {
                rect: [left, top, right, bottom],
                dot,
            });
        }
    }

    /// Notes what lights up of the reading `key` shows.
    fn light(&mut self, key: &str, rect: [i32; 4], shape: Shape) {
        self.lit.push(Lit {
            target: Target::Reading(key.to_owned()),
            reading: Target::Reading(key.to_owned()),
            rect,
            shape,
        });
    }

    /// Keeps what lights up of the readings with a spot and adds the
    /// mark's: the readings cut light up no more. Then makes blocks of the
    /// readings of `groups` shown (`join`).
    fn light_shown(&mut self, groups: &[Group]) {
        let spots = &self.spots;
        self.lit
            .retain(|lit| spots.iter().any(|spot| spot.reading == lit.target));
        if let Some(more) = &self.more {
            self.lit.push(Lit {
                target: Target::More,
                reading: Target::More,
                rect: more.rect,
                shape: Shape::Button,
            });
        }
        self.join(groups);
    }

    /// Makes one block of each run of readings next to one another (in
    /// reading order, as the spots go) that open one card (`Group::card`):
    /// the pointer anywhere on them rests on the same, and they light up
    /// together. Each spot and light takes the first reading of its block
    /// for its target.
    fn join(&mut self, groups: &[Group]) {
        let card = |target: &Target| match target {
            Target::Reading(key) => groups
                .iter()
                .find(|group| group.cells.first().is_some_and(|cell| &cell.key == key))
                .and_then(Group::card),
            Target::More => None,
        };
        let mut last: Option<(Card, Target)> = None;
        for spot in &mut self.spots {
            let card = card(&spot.reading);
            spot.target = match (&last, &card) {
                (Some((before, first)), Some(card)) if before == card => first.clone(),
                _ => spot.reading.clone(),
            };
            last = card.map(|card| (card, spot.target.clone()));
        }
        for lit in &mut self.lit {
            if let Some(spot) = self.spots.iter().find(|spot| spot.reading == lit.target) {
                lit.target = spot.target.clone();
            }
        }
    }
}

/// The smallest rectangle holding `a` and `b`.
fn union(a: [i32; 4], b: [i32; 4]) -> [i32; 4] {
    [
        a[0].min(b[0]),
        a[1].min(b[1]),
        a[2].max(b[2]),
        a[3].max(b[3]),
    ]
}

/// `rects` and the stretches of the gaps between those that face one
/// another across a gap (a column's line and the next column's in the same
/// row, a reading and the next down a vertical taskbar), so that together
/// they make one shape. A block's readings are next to one another, so no
/// other reading lies in such a gap.
fn joined(rects: Vec<[i32; 4]>) -> Vec<[i32; 4]> {
    let mut joined = rects.clone();
    for (index, a) in rects.iter().enumerate() {
        for b in &rects[index + 1..] {
            // Side by side: the gap where both rows run.
            let (left, right) = if a[2] <= b[0] { (a, b) } else { (b, a) };
            let (top, bottom) = (a[1].max(b[1]), a[3].min(b[3]));
            if left[2] < right[0] && top < bottom {
                joined.push([left[2], top, right[0], bottom]);
            }
            // One over the other: the gap where both columns run.
            let (upper, lower) = if a[3] <= b[1] { (a, b) } else { (b, a) };
            let (start, end) = (a[0].max(b[0]), a[2].min(b[2]));
            if upper[3] < lower[1] && start < end {
                joined.push([start, upper[3], end, lower[1]]);
            }
        }
    }
    joined
}

/// The block `target` (any reading of it, or the mark) is in among
/// `spots`, by its first reading (`Layout::block`).
pub fn block_of<'a>(spots: &'a [Spot], target: &Target) -> Option<&'a Target> {
    spots
        .iter()
        .find(|spot| &spot.reading == target || &spot.target == target)
        .map(|spot| &spot.target)
}

/// All the room the block of `target` takes among `spots`
/// (`Layout::span`).
pub fn span_of(spots: &[Spot], target: &Target) -> Option<[i32; 4]> {
    let block = block_of(spots, target)?;
    spots
        .iter()
        .filter(|spot| &spot.target == block)
        .map(|spot| spot.rect)
        .reduce(union)
}

/// The spots of the readings in `ends` (a column of labels each, or a
/// reading), each reaching halfway into the gaps beside it, the first from
/// the left edge and the last to the right edge at `width`, or to the mark
/// `gap` after it where `more`, whose spot takes the rest. Two readings in a
/// column of labels take its upper and lower half; a pair of rates, the
/// whole column.
fn spots_along(
    groups: &[Group],
    ends: &[End],
    gap: i32,
    [width, height]: [i32; 2],
    more: bool,
) -> Vec<Spot> {
    let mut spots: Vec<Spot> = Vec::new();
    let mut before: &[usize] = &[];
    let mut left = 0;
    for (index, end) in ends.iter().enumerate() {
        let right = match ends.get(index + 1) {
            Some(next) => end.x + next.gap / 2,
            None if more => end.x + end.tail + gap / 2,
            None => width,
        };
        let mut rows: Vec<&str> = Vec::new();
        for (place, group) in groups.iter().enumerate() {
            let now = end.laid.get(place).copied().unwrap_or(0);
            let was = before.get(place).copied().unwrap_or(0);
            if let Some(cell) = group.cells.first() {
                rows.extend(std::iter::repeat_n(
                    cell.key.as_str(),
                    now.saturating_sub(was),
                ));
            }
        }
        rows.dedup();
        let count = rows.len().max(1) as i32;
        for (row, key) in rows.into_iter().enumerate() {
            let row = row as i32;
            let rect = [
                left,
                height * row / count,
                right,
                height * (row + 1) / count,
            ];
            let target = Target::Reading(key.to_owned());
            // A pair of rates in one row of labels: its two columns as one.
            match spots.last_mut() {
                Some(last)
                    if last.reading == target
                        && last.rect[2] == left
                        && last.rect[1] == rect[1]
                        && last.rect[3] == rect[3] =>
                {
                    last.rect[2] = right;
                }
                _ => spots.push(Spot {
                    reading: target.clone(),
                    target,
                    rect,
                }),
            }
        }
        before = &end.laid;
        left = right;
    }
    if more {
        spots.push(Spot {
            target: Target::More,
            reading: Target::More,
            rect: [left, 0, width, height],
        });
    }
    spots
}

/// Monitor style, text size, row count, independent label and value colours, and opacity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Look {
    pub style: Style,
    /// What is drawn of the values and put behind them in place of what the
    /// style does.
    pub graph: Option<BarGraph>,
    pub plate: Option<BarPlate>,
    /// Text alone: the taskbar is too low for more.
    pub bare: bool,
    pub size: TaskbarSize,
    /// How dense it is, and the gaps set by hand over that (`spacing`).
    pub density: Density,
    pub gaps: Gaps,
    pub align: Align,
    pub separator: Separator,
    /// One row of labels or two on a horizontal taskbar; the other styles
    /// ignore it.
    pub rows: u8,
    pub label_color_mode: ColorMode,
    pub label_color: [u8; 3],
    pub value_color_mode: ColorMode,
    pub value_color: [u8; 3],
    /// How much of the text and tiles shows, percent; one of the
    /// interface's monitor opacities.
    pub opacity: u8,
    pub font_weight: u16,
    /// What the pointer is on lights up, as resting there opens its card.
    pub card: bool,
}

impl Default for Look {
    fn default() -> Self {
        Self {
            style: Style::default(),
            graph: None,
            plate: None,
            bare: false,
            size: TaskbarSize::default(),
            density: Density::default(),
            gaps: Gaps::default(),
            align: Align::default(),
            separator: Separator::default(),
            rows: 2,
            label_color_mode: ColorMode::Colored,
            label_color: [0, 0, 0],
            value_color_mode: ColorMode::Monochrome,
            value_color: [0x1F, 0x9D, 0x55],
            opacity: 100,
            font_weight: 0,
            card: true,
        }
    }
}

impl From<&TaskbarMonitor> for Look {
    fn from(monitor: &TaskbarMonitor) -> Self {
        Self {
            style: monitor.style,
            graph: monitor.graph,
            plate: monitor.plate,
            bare: false,
            size: monitor.size,
            density: monitor.density(),
            gaps: monitor.gaps,
            align: monitor.align,
            separator: monitor.separator,
            rows: monitor.rows,
            label_color_mode: monitor.label_color_mode,
            label_color: parse_hex_color(&monitor.label_color).unwrap_or([0, 0, 0]),
            value_color_mode: monitor.value_color_mode,
            value_color: parse_hex_color(&monitor.value_color).unwrap_or([0x1F, 0x9D, 0x55]),
            opacity: monitor.opacity,
            font_weight: monitor.font_weight,
            card: monitor.card,
        }
    }
}

/// The labels' text size, pixels, at `scale` as `size_scale` gives it:
/// 15 px on Windows 11's 48 px taskbar, where two rows of it fill the
/// height but its margins; 13 px, the interface's own, on Windows 10's
/// 40 px one. At the clock's 12 px the readings were hard to make out.
pub fn font_size(scale: f32) -> i32 {
    (15. * scale).round().max(8.) as i32
}

/// How large the readings are set on a taskbar `height` pixels high at
/// `scale`: the styles' sizes are for Windows 11's 48 px taskbar, and
/// follow a lower or higher one within bounds, so that they fill its
/// height rather than leave it empty around small text.
pub fn size_scale(height: i32, scale: f32) -> f32 {
    scale * (height as f32 / (48. * scale)).clamp(0.85, 1.25)
}

/// `size_scale` down to a lower floor, for the one style whose pill and
/// text follow the bar's height (`capsules`) rather than two fixed rows:
/// a much lower taskbar shrinks it instead of the floor keeping it
/// oversized in a bar it barely fits.
pub fn pill_scale(height: i32, scale: f32) -> f32 {
    scale * (height as f32 / (48. * scale)).clamp(0.6, 1.25)
}

/// A value's figure and its unit: "12.4" and " MB/s", the unit drawn
/// smaller and quieter. A value with more figures after its first unit (an
/// uptime) stays whole; an unknown value's dash counts as a figure.
fn split(value: &str) -> (&str, &str) {
    let at = value
        .find(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | ',' | '—')))
        .unwrap_or(value.len());
    let (figure, unit) = value.split_at(at);
    if unit.chars().any(|c| c.is_ascii_digit()) {
        (value, "")
    } else {
        (figure, unit)
    }
}

/// The room a value takes as `figure` lays it out.
fn figure_width(fonts: &impl Fonts, value: &str, size: i32, unit: UnitSet) -> i32 {
    let (figure, rest) = split(value);
    let (rest, apart) = unit.after(figure, rest);
    fonts.width(figure, size, true) + apart + fonts.width(rest, unit.size, true)
}

/// Lays out a value ending at `right`: its figure `size` pixels high, its
/// unit set as `unit` says and quieter.
#[allow(clippy::too_many_arguments)]
fn figure(
    runs: &mut Vec<Run>,
    fonts: &impl Fonts,
    cell: &Cell,
    right: i32,
    baseline: i32,
    size: i32,
    unit: UnitSet,
    paint: Paint,
) {
    let (figure, rest) = split(&cell.value);
    let (rest, apart) = unit.after(figure, rest);
    let rest_width = fonts.width(rest, unit.size, true);
    if !rest.is_empty() {
        runs.push(Run {
            text: rest.into(),
            x: right - rest_width,
            baseline,
            size: unit.size,
            value: true,
            paint,
            shade: Shade::Unit,
        });
    }
    runs.push(Run {
        text: figure.into(),
        x: right - rest_width - apart - fonts.width(figure, size, true),
        baseline,
        size,
        value: true,
        paint,
        shade: cell.value_shade(),
    });
}

/// The colour of a group's names: its own wherever it has one.
pub(super) fn label_paint(look: Look, group: &Group) -> (Paint, Shade) {
    let paint = match look.label_color_mode {
        _ if group.own.tone.is_some() => group.paint(),
        ColorMode::Monochrome => Paint::Monochrome,
        ColorMode::Custom => Paint::Custom(look.label_color),
        ColorMode::Colored if group.tone == Tone::Plain => Paint::Monochrome,
        ColorMode::Colored => group.paint(),
    };
    (paint, Shade::Full)
}

/// The colour of its values: its own only where values have their devices'.
pub(super) fn value_paint(cell: &Cell, group: &Group, look: Look) -> Paint {
    if cell.quiet {
        return Paint::Ink;
    }
    if let Some(paint) = Paint::of(cell.level) {
        return paint;
    }
    match look.value_color_mode {
        ColorMode::Monochrome => Paint::Monochrome,
        ColorMode::Colored if group.tone == Tone::Plain && group.own.tone.is_none() => {
            Paint::Monochrome
        }
        ColorMode::Colored => group.paint(),
        ColorMode::Custom => Paint::Custom(look.value_color),
    }
}

/// The colour of a tile's curve: its device's, or its most pressing value's.
pub(super) fn curve_paint(group: &Group) -> Paint {
    group
        .cells
        .iter()
        .map(|cell| cell.level)
        .max()
        .and_then(Paint::of)
        .unwrap_or(group.paint())
}

/// Recent widths of each reading, measured in device pixels.
#[derive(Default)]
pub struct Reserve {
    font: i32,
    scale: u32,
    widths: HashMap<String, VecDeque<(Instant, i32)>>,
}

/// How long a value's width holds its room.
const KEEP: Duration = Duration::from_secs(60);

/// How long it holds the mark before it (a rate's arrow) away: long enough
/// that the mark does not move with every sample, short enough that a peak
/// soon leaves no gap between the two.
const NEAR: Duration = Duration::from_secs(5);

/// What a value takes, in device pixels.
#[derive(Clone, Copy, Default)]
struct Room {
    /// The room it keeps: its recent peak.
    kept: i32,
    /// How far from its right edge the mark before it stands.
    near: i32,
}

impl Reserve {
    /// Drops widths measured at another font size or scale (a change of text
    /// size, DPI or taskbar thickness), and those of values no longer shown
    /// for a minute: of a reading removed, renamed or written another way.
    /// The scale matters alongside `font` because sizes like the capsule's
    /// 14 px value can change while the rounded `font` stays put.
    pub(super) fn start(&mut self, font: i32, scale: f32, now: Instant) {
        let scale = scale.to_bits();
        if self.font != font || self.scale != scale {
            self.font = font;
            self.scale = scale;
            self.widths.clear();
        }
        self.widths.retain(|_, seen| {
            seen.back()
                .is_some_and(|(at, _)| now.saturating_duration_since(*at) <= KEEP)
        });
    }

    /// The room for the value `key` names, `width` wide `now`.
    fn room(&mut self, key: String, width: i32, now: Instant) -> Room {
        let seen = self.widths.entry(key).or_default();
        match seen.back_mut() {
            Some(last) if last.1 == width => last.0 = now,
            _ => seen.push_back((now, width)),
        }
        seen.retain(|(at, _)| now.saturating_duration_since(*at) <= KEEP);
        let peak = |within: Duration| {
            seen.iter()
                .filter(|(at, _)| now.saturating_duration_since(*at) <= within)
                .map(|(_, width)| *width)
                .max()
                .unwrap_or(width)
        };
        Room {
            kept: peak(KEEP),
            near: peak(NEAR),
        }
    }
}

/// Grow immediately and release unused space after a minute. Previews
/// have no sample history and must also fit the format's width sample.
fn held(
    reserve: &mut Option<(&mut Reserve, Instant)>,
    key: String,
    width: i32,
    widest: i32,
) -> Room {
    match reserve.as_mut() {
        Some((reserve, now)) => reserve.room(key, width, *now),
        None => Room {
            kept: width.max(widest),
            near: width,
        },
    }
}

/// Lays out `groups` in `look` in a window `height` pixels high at
/// `scale`, its sizes following the height (`size_scale`). Labels, capsules
/// and figures use the recent peak width in `reserve` when given one.
pub fn lay_out(
    groups: &[Group],
    height: i32,
    scale: f32,
    look: Look,
    fonts: &impl Fonts,
    reserve: Option<(&mut Reserve, Instant)>,
) -> Layout {
    lay_out_within(groups, height, scale, look, fonts, reserve, i32::MAX)
}

/// Lays out `groups` as `lay_out` does, showing only the first readings
/// that fit in `room` pixels along the taskbar, each whole, and a mark
/// counting the rest. None fitting leaves the layout empty (no width).
pub fn lay_out_within(
    groups: &[Group],
    height: i32,
    scale: f32,
    look: Look,
    fonts: &impl Fonts,
    mut reserve: Option<(&mut Reserve, Instant)>,
    room: i32,
) -> Layout {
    let low = height < (36. * scale).round() as i32;
    // Capsules are one row of text in a pill clamped to the bar's height
    // (`capsules`), so a lower taskbar shrinks them (`pill_scale`)
    // instead of downgrading them to labels, which would leave nothing of
    // the pill and dot the user chose. The two-row styles still go to
    // labels, as their rows have no room to follow the bar down.
    let pill = look.style == Style::Capsules;
    let style = if low && !pill {
        Style::Labels
    } else {
        look.style
    };
    let look = Look {
        style,
        bare: low && !pill,
        ..look
    };
    let bar_scale = scale;
    let scale = (if low && pill {
        pill_scale(height, scale)
    } else {
        size_scale(height, scale)
    }) * look.size.factor();
    let px = |logical: f32| (logical * scale).round() as i32;
    let insides = groups
        .iter()
        .map(|group| px(look.inside(group, false)))
        .collect::<Vec<_>>();
    // How high what lies behind a group is: a row's as a capsule.
    let tall = match style {
        Style::Labels if look.rows < 2 => px(30.),
        Style::Labels | Style::Graphs => px(40.),
        _ => px(42.),
    }
    .min(height - px(2.));
    let across = [(height - tall) / 2, (height - tall) / 2 + tall];
    // Lays out the first `shown` groups, noting where each reading (each
    // column of labels) ends.
    let mut pass = |shown: usize| {
        let laid = &groups[..shown];
        let mut layout = Layout {
            height,
            font: font_size(scale),
            opacity: look.opacity.clamp(60, 100),
            ..Layout::default()
        };
        if let Some((reserve, now)) = reserve.as_mut() {
            reserve.start(layout.font, scale, *now);
        }
        let reserve = reserve
            .as_mut()
            .map(|(reserve, now)| (&mut **reserve, *now));
        let mut ends = Ends {
            insides: insides.clone(),
            ..Ends::default()
        };
        layout.width = match style {
            Style::Labels => labels(
                &mut layout,
                &mut ends,
                groups,
                shown,
                scale,
                bar_scale,
                low,
                look,
                fonts,
                reserve,
                false,
            ),
            Style::Graphs => labels(
                &mut layout,
                &mut ends,
                groups,
                shown,
                scale,
                bar_scale,
                low,
                look,
                fonts,
                reserve,
                true,
            ),
            Style::Curves => curves(&mut layout, &mut ends, laid, scale, look, fonts, reserve),
            Style::Capsules => capsules(&mut layout, &mut ends, laid, scale, look, fonts, reserve),
            Style::Figures => figures(&mut layout, &mut ends, laid, scale, look, fonts, reserve),
        };
        (layout, ends)
    };
    let (mut layout, ends) = pass(groups.len());
    // The padding after the last reading, as after any.
    let Some(last) = ends.list.last() else {
        return layout;
    };
    let pad = layout.width - last.x - last.tail;
    if layout.width <= room {
        plates(&mut layout, groups, &ends.list, ends.first, across, look);
        layout.spots = spots_along(groups, &ends.list, ends.gap, [layout.width, height], false);
        layout.light_shown(groups);
        return layout;
    }
    // The first readings shown, in their order: the most that fit with the
    // mark after them counting the rest; where the mark leaves room for
    // none, the most that fit without it.
    let mark = Mark::at(scale, height);
    let cut_after = |layout, ends: &Ends, laid: &[Group], index, cut, more| {
        CutShort {
            layout,
            ends,
            laid,
            groups,
            index,
            cut,
            more,
            mark,
            look,
            across,
        }
        .lay_out(fonts)
    };
    if style == Style::Graphs || (style == Style::Labels && !low && look.rows >= 2) {
        let mut width = ends.first + pad;
        let mut plain = None;
        let mut marked = None;
        for (i, growth) in ends.label_growth.iter().enumerate() {
            width += growth;
            let tail = ends.inside(i);
            if width + tail > room {
                break;
            }
            if plain.is_none() && groups[i].cells.is_empty() {
                continue;
            }
            let shown = i + 1;
            plain = Some((shown, None));
            let more = mark.measure(fonts, groups.len() - shown);
            if width + tail + ends.gap + more.1 <= room {
                marked = Some((shown, Some(more)));
            }
        }
        let Some((shown, more)) = marked.or(plain) else {
            return nothing_fits(layout, groups);
        };
        let laid = &groups[..shown];
        let (layout, ends) = pass(shown);
        return cut_after(layout, &ends, laid, ends.list.len() - 1, Vec::new(), more);
    }
    // Elsewhere a reading ends where it ends among all of them: the ends of
    // the whole layout say where each prefix would.
    let marked = ends.list.iter().enumerate().rev().find_map(|(index, end)| {
        let cut = left_out(groups, &end.laid)?;
        if cut.is_empty() {
            return None;
        }
        let (text, width) = mark.measure(fonts, cut.len());
        (end.x + end.tail + ends.gap + width + pad <= room).then_some((
            index,
            cut,
            Some((text, width)),
        ))
    });
    let fit = marked.or_else(|| {
        ends.list.iter().enumerate().rev().find_map(|(index, end)| {
            let cut = left_out(groups, &end.laid)?;
            (end.x + end.tail + pad <= room).then_some((index, cut, None))
        })
    });
    match fit {
        Some((index, cut, more)) => cut_after(layout, &ends, groups, index, cut, more),
        None => nothing_fits(layout, groups),
    }
}

/// The layout of `laid` (the first of `groups`) cut short after the reading
/// or column of labels that ends at `index`: those it leaves out (`cut`, by
/// their places) and the readings after `laid` go, counted by the mark
/// (`more`: its text and width) where there is one.
struct CutShort<'a> {
    layout: Layout,
    ends: &'a Ends,
    laid: &'a [Group],
    groups: &'a [Group],
    index: usize,
    cut: Vec<usize>,
    more: Option<(String, i32)>,
    mark: Mark,
    look: Look,
    /// Where what lies behind the groups goes across the taskbar.
    across: [i32; 2],
}

impl CutShort<'_> {
    fn lay_out(self, fonts: &impl Fonts) -> Layout {
        let Self {
            mut layout,
            ends,
            laid,
            groups,
            index,
            cut,
            more,
            mark,
            look,
            across,
        } = self;
        let height = layout.height;
        // The padding after the last reading, as after any.
        let pad = layout.width - ends.list.last().map_or(0, |last| last.x + last.tail);
        let end = &ends.list[index];
        layout.keep(end.drawn);
        layout.cut = keys(groups, cut.into_iter().chain(laid.len()..groups.len()));
        layout.width = end.x + end.tail + pad;
        let shown = &ends.list[..=index];
        plates(&mut layout, laid, shown, ends.first, across, look);
        if let Some((text, width)) = more {
            let x = end.x + end.tail + ends.gap;
            layout.more = Some(mark.place(fonts, text, [x, (height - mark.tall) / 2], width));
            layout.width = x + width + pad;
        }
        layout.spots = spots_along(
            laid,
            &ends.list[..=index],
            ends.gap,
            [layout.width, height],
            layout.more.is_some(),
        );
        layout.light_shown(laid);
        layout
    }
}

/// No reading fits: an empty layout (no width), all of them left out.
fn nothing_fits(mut layout: Layout, groups: &[Group]) -> Layout {
    layout.keep(Drawn::default());
    layout.lit.clear();
    layout.width = 0;
    layout.cut = keys(groups, 0..groups.len());
    layout
}

/// Where the columns of labels, or the readings in the other styles, end
/// along the taskbar as they are laid out, and the space before the mark
/// after them.
#[derive(Default)]
struct Ends {
    /// Extra width contributed by each group in a two-row label layout.
    label_growth: Vec<i32>,
    list: Vec<End>,
    /// How many cells of each group (by its place) were laid out so far.
    laid: Vec<usize>,
    gap: i32,
    /// How far what lies behind each group reaches beyond its text, by its
    /// place.
    insides: Vec<i32>,
    /// Where the first column or reading starts.
    first: i32,
    /// The gap before the column or the reading being laid out, and whether
    /// it goes with the one before.
    before: i32,
    joined: bool,
}

/// Where a column of labels, or a reading in the other styles, ends: what
/// was laid out by then, and how many cells of each group.
struct End {
    x: i32,
    /// The gap before it, and whether it goes with the one before it.
    gap: i32,
    joined: bool,
    /// How far what lies behind it reaches beyond it.
    tail: i32,
    /// The place of its last group.
    place: usize,
    drawn: Drawn,
    laid: Vec<usize>,
}

impl Ends {
    /// Notes that a column or a reading ends at `x`, with a cell of each
    /// group `cells` names (by its place) in it.
    fn ended(&mut self, x: i32, layout: &Layout, cells: impl IntoIterator<Item = usize>) {
        let mut last = 0;
        for place in cells {
            if self.laid.len() <= place {
                self.laid.resize(place + 1, 0);
            }
            self.laid[place] += 1;
            last = place;
        }
        self.list.push(End {
            x,
            gap: std::mem::take(&mut self.before),
            joined: std::mem::take(&mut self.joined),
            tail: self.inside(last),
            place: last,
            drawn: layout.drawn(),
            laid: self.laid.clone(),
        });
    }

    /// Where the first reading, of the group at `place`, starts after the
    /// padding `pad`.
    fn start(&mut self, pad: i32, place: usize) -> i32 {
        self.first = pad + self.inside(place);
        self.first
    }

    /// How wide it all is with `pad` after the last reading.
    fn width(&self, pad: i32) -> i32 {
        self.list.last().map_or(0, |end| end.x + end.tail + pad)
    }

    /// The gap before the reading at `place` of `groups`, which starts after
    /// the one at `last` that ended at `x`; what stands between two devices
    /// goes into it.
    fn before(
        &mut self,
        layout: &mut Layout,
        groups: &[Group],
        [last, place]: [usize; 2],
        x: i32,
        between: Between,
    ) -> i32 {
        self.joined = together(groups, last, place);
        self.before = between.gap(self.joined);
        if !self.joined {
            let tail = self.inside(last);
            layout.divide(x + tail, between);
            self.before += tail + self.inside(place);
        }
        self.before
    }

    /// Notes that the reading of the group at `place` ends at `x`, whole.
    fn whole(&mut self, x: i32, layout: &Layout, place: usize, group: &Group) {
        self.ended(x, layout, std::iter::repeat_n(place, group.cells.len()));
    }
}

/// The groups (by their places) not laid out whole when `laid` cells of
/// each are, in order; none where one is laid out in part (one of a pair's
/// rates, in one row of labels), which is no place to cut.
fn left_out(groups: &[Group], laid: &[usize]) -> Option<Vec<usize>> {
    let mut left = Vec::new();
    for (place, group) in groups.iter().enumerate() {
        match laid.get(place).copied().unwrap_or(0) {
            done if done >= group.cells.len() => {}
            0 => left.push(place),
            _ => return None,
        }
    }
    Some(left)
}

/// The keys of the groups at `places`.
fn keys(groups: &[Group], places: impl IntoIterator<Item = usize>) -> Vec<String> {
    places
        .into_iter()
        .filter_map(|place| groups.get(place)?.cells.first())
        .map(|cell| cell.key.clone())
        .collect()
}

/// The mark counting the readings cut: its text's size, its fill's height
/// and the room either side of its text, in pixels.
#[derive(Clone, Copy)]
struct Mark {
    size: i32,
    tall: i32,
    inside: i32,
}

impl Mark {
    /// The mark at `scale` (as the styles' sizes), no taller than `room`.
    fn at(scale: f32, room: i32) -> Self {
        let px = |logical: f32| (logical * scale).round() as i32;
        Self {
            size: px(13.),
            tall: px(22.).min(room),
            inside: px(6.),
        }
    }

    /// Its text counting `count` readings, and its width.
    fn measure(&self, fonts: &impl Fonts, count: usize) -> (String, i32) {
        let text = format!("+{count}");
        let width = fonts.width(&text, self.size, true) + 2 * self.inside;
        (text, width)
    }

    /// The mark `width` wide (`measure`) with its top left corner at `at`.
    fn place(&self, fonts: &impl Fonts, text: String, at: [i32; 2], width: i32) -> More {
        let [x, y] = at;
        More {
            rect: [x, y, x + width, y + self.tall],
            run: Run {
                text,
                x: x + self.inside,
                // The capitals' middle on the fill's.
                baseline: y + ((self.tall as f32 + fonts.cap(self.size)) / 2.).round() as i32,
                size: self.size,
                value: true,
                paint: Paint::Ink,
                shade: Shade::Name,
            },
        }
    }
}

/// Keep the unit next to the number. Measure the suffix separately so
/// a font's word space does not become part of every column's padding.
struct LabelValue<'a> {
    number: &'a str,
    suffix: &'a str,
    /// The suffix's size: a unit's, or for a percent sign the figure's.
    unit: i32,
    advance: i32,
    width: i32,
}

impl<'a> LabelValue<'a> {
    /// `text` with its unit `space` after its figure; a percent sign, which
    /// is written against the figure, only where the gap was set by hand
    /// (`apart`).
    fn new(
        text: &'a str,
        fonts: &impl Fonts,
        font: i32,
        unit: i32,
        space: i32,
        apart: bool,
    ) -> Self {
        let (number, suffix) = split(text);
        let (suffix, unit) = match suffix.strip_prefix(' ') {
            Some(suffix) => (suffix, unit),
            None if apart && !number.is_empty() && !suffix.is_empty() => (suffix, font),
            None => {
                return Self {
                    number: text,
                    suffix: "",
                    unit,
                    advance: 0,
                    width: fonts.width(text, font, true),
                };
            }
        };
        let advance = fonts.width(number, font, true) + space;
        Self {
            number,
            suffix,
            unit,
            advance,
            width: advance + fonts.width(suffix, unit, true),
        }
    }

    /// Leave room for four digits with the full rate unit, or the
    /// longest figure with its prefix. Keep the actual digits intact.
    fn fit_rate(
        &mut self,
        widest: &mut Self,
        fonts: &impl Fonts,
        font: i32,
        unit: i32,
        space: i32,
    ) {
        if !matches!(widest.suffix, "MB/s" | "MiB/s")
            || widest.number.bytes().filter(u8::is_ascii_digit).count() <= 4
        {
            return;
        }
        let sample = if widest.number.contains(',') {
            "999,9"
        } else {
            "999.9"
        };
        let regular =
            fonts.width(sample, font, true) + space + fonts.width(widest.suffix, unit, true);
        widest.width = regular.max(widest.advance + fonts.width("M", unit, true));
        if self.width > widest.width
            && let Some(prefix) = self
                .suffix
                .strip_suffix("iB/s")
                .or_else(|| self.suffix.strip_suffix("B/s"))
        {
            self.width = self.advance + fonts.width(prefix, unit, true);
            self.suffix = prefix;
        }
    }
}

/// Labels: names and values in columns of two rows (or one); with
/// `behind`, each reading over its recent curve. Only the first `shown` of
/// `groups` are laid out, in the columns all of them make, so that cutting
/// the others moves none of these. The layout's width.
#[allow(clippy::too_many_arguments)]
fn labels(
    layout: &mut Layout,
    ends: &mut Ends,
    groups: &[Group],
    shown: usize,
    scale: f32,
    bar_scale: f32,
    low: bool,
    look: Look,
    fonts: &impl Fonts,
    mut reserve: Option<(&mut Reserve, Instant)>,
    behind: bool,
) -> i32 {
    let px = |logical: f32| (logical * scale).round() as i32;
    let (font, height) = (layout.font, layout.height);
    let rows = if low {
        1
    } else if behind {
        2
    } else {
        look.rows.clamp(1, 2) as usize
    };
    let margin = (4. * bar_scale).round() as i32;
    let line = match look.rows_gap() {
        Some(gap) if rows > 1 => font + px(gap),
        _ => (font as f32 * 4. / 3.).round() as i32,
    }
    .min((height - margin).max(font) / rows as i32);
    // The capitals' middle on the row's middle.
    let baseline = ((line as f32 + fonts.cap(font)) / 2.).round() as i32;
    // Leave a separator after the right-aligned units.
    let pad = px(look.gap(Gap::Edge, false));
    let inner = px(look.gap(Gap::Name, false));
    let between = Between::new(look, false, |logical| px(logical).max(1));
    // Keep percentages intact. Longer suffixes share the figure's baseline
    // at a smaller size, both in the width sample and on screen.
    let unit = px(12.);
    let space = px(look.gap(Gap::Unit, false));
    let apart = look.gaps.get(Gap::Unit).is_some();
    // The gap before the unit is part of the measured value.
    let reserve_key = format!("labels-{space}{apart}");
    // Leave a gap between the highlights of adjacent columns.
    let around = px(2.).min((between.least() / 2 - 1).max(0));
    ends.gap = between.groups();
    let mut columns = columns(groups, rows);
    for column in &mut columns {
        column.retain(|(_, place)| *place < shown);
    }
    columns.retain(|column| !column.is_empty());
    let mut x = ends.start(pad, columns.first().map_or(0, |column| column[0].1));
    if rows == 2 {
        ends.label_growth.resize(groups.len(), 0);
    }
    for (index, column) in columns.iter().enumerate() {
        let mut gap = 0;
        if let Some((_, last)) = index.checked_sub(1).and_then(|last| columns[last].last()) {
            gap = ends.before(layout, groups, [*last, column[0].1], x, between);
            x += gap;
        }
        let tags = (0..column.len())
            .map(|row| column_tag(&columns, index, row, rows).to_owned())
            .collect::<Vec<_>>();
        let names = tags
            .iter()
            .map(|tag| fonts.width(tag, font, false))
            .collect::<Vec<_>>();
        let values = column
            .iter()
            .map(|(cell, _)| {
                let measure = |text| LabelValue::new(text, fonts, font, unit, space, apart);
                let mut value = measure(&cell.value);
                let mut widest = measure(&cell.widest);
                value.fit_rate(&mut widest, fonts, font, unit, space);
                (value, widest.width)
            })
            .collect::<Vec<_>>();
        let mut width = 0;
        let mut near = 0;
        for (row, (((cell, place), name), (value, widest))) in
            column.iter().zip(&names).zip(&values).enumerate()
        {
            let room = held(&mut reserve, cell.kept(&reserve_key), value.width, *widest);
            near = near.max(room.near);
            let row_width = if tags[row].is_empty() {
                room.kept
            } else {
                name + inner + room.kept
            };
            if rows == 2 {
                // The second row can widen an earlier column without opening a new one.
                ends.label_growth[*place] += (row_width - width).max(0);
                if row == 0 && index > 0 {
                    ends.label_growth[*place] += gap;
                }
            }
            width = width.max(row_width);
        }
        // Unless aligned otherwise, a name starts the column and its value
        // ends it; a pair's marks stand one over the other right before its
        // values, as names do in a column aligned.
        let marks = names.iter().copied().max().unwrap_or(0);
        let block = (marks + if marks > 0 { inner } else { 0 } + near).min(width);
        let pair = groups[column[0].1].cells.len() > 1;
        let (from, to) = match look.side(&groups[column[0].1]) {
            Align::Auto if pair => (x + width - block, x + width),
            Align::Auto => (x, x + width),
            align => {
                let from = aligned(align, [x, x + width], block);
                (from, from + block)
            }
        };
        // A lone cell sits in the middle of the column's height.
        let top = (height - column.len() as i32 * line) / 2;
        // Only combine the two views of the very same memory samples.
        // Keep each label, value, hit target and overflow entry independent.
        let share_memory = match column.as_slice() {
            [(a, left), (b, right)] if *left != *right => {
                let (l, r) = (&groups[*left], &groups[*right]);
                l.tone == Tone::Memory
                    && r.tone == Tone::Memory
                    && look.graph(l) == BarGraph::Curve
                    && look.graph(r) == BarGraph::Curve
                    && l.history == r.history
                    && matches!(
                        (Reading::parse(&a.key), Reading::parse(&b.key)),
                        (Some(x), Some(y)) if x.device == y.device && matches!(
                            (x.metric, y.metric),
                            (Metric::Memory, Metric::MemoryUsed)
                                | (Metric::MemoryUsed, Metric::Memory)
                        )
                    )
            }
            _ => false,
        };
        for (row, ((cell, place), tag)) in column.iter().zip(&tags).enumerate() {
            let group = &groups[*place];
            let line_top = top + row as i32 * line;
            // Under the pointer, the row's line lights up across the
            // column and a little beyond it.
            if let Some(first) = group.cells.first() {
                let rect = [x - around, line_top, x + width + around, line_top + line];
                layout.light(&first.key, rect, Shape::Button);
            }
            // A pair's rates keep their own curves, one to a row.
            let paint = Paint::of(cell.level).unwrap_or(group.paint());
            match look.graph(group) {
                BarGraph::None => {}
                BarGraph::Curve if share_memory && row != 0 => {}
                BarGraph::Curve => {
                    let history = group.pair.get(row).unwrap_or(&group.history);
                    let height = if share_memory { line * 2 } else { line };
                    layout.bands.push(Band {
                        curve: [x + 1, line_top, x + width - 1, line_top + height],
                        history: history.clone(),
                        paint,
                    });
                }
                BarGraph::Bar => {
                    let bottom = line_top + line - px(1.);
                    layout.meters.push(Meter {
                        rect: [x, bottom - px(2.).max(1), x + width, bottom],
                        share: group.share(Some(row)),
                        paint,
                    });
                }
            }
            let y = top + row as i32 * line + baseline;
            if !tag.is_empty() {
                let (paint, shade) = label_paint(look, group);
                layout.runs.push(Run {
                    text: tag.clone(),
                    x: from,
                    baseline: y,
                    size: font,
                    value: false,
                    paint,
                    shade,
                });
            }
            let paint = value_paint(cell, group, look);
            let value = &values[row].0;
            let left = to - value.width;
            layout.runs.push(Run {
                text: value.number.to_owned(),
                x: left,
                baseline: y,
                size: font,
                value: true,
                paint,
                shade: cell.value_shade(),
            });
            if !value.suffix.is_empty() {
                layout.runs.push(Run {
                    text: value.suffix.to_owned(),
                    x: left + value.advance,
                    baseline: y,
                    size: value.unit,
                    value: true,
                    paint,
                    // As large as the figure, it is part of it.
                    shade: if value.unit == font {
                        cell.value_shade()
                    } else {
                        Shade::Unit
                    },
                });
            }
        }
        x += width;
        // The places of the column's groups, one per cell.
        let places = column.iter().map(|(_, place)| *place);
        ends.ended(x, layout, places);
    }
    ends.width(pad)
}

/// Curves: a tile per reading, its name and value over its recent curve; a
/// pair of rates in two rows over theirs. The layout's width.
fn curves(
    layout: &mut Layout,
    ends: &mut Ends,
    groups: &[Group],
    scale: f32,
    look: Look,
    fonts: &impl Fonts,
    mut reserve: Option<(&mut Reserve, Instant)>,
) -> i32 {
    let px = |logical: f32| (logical * scale).round() as i32;
    let (small, body) = (px(12.), px(14.));
    let tall = px(40.).min(layout.height);
    let top = (layout.height - tall) / 2;
    let bottom = top + tall;
    let pad = px(look.gap(Gap::Edge, false));
    let unit = look.unit(small, px);
    let key = look.key("curves", unit);
    let between = Between::new(look, false, px);
    ends.gap = between.groups();
    let mut x = pad;
    let mut last = None;
    for (place, group) in groups.iter().enumerate() {
        if group.cells.is_empty() {
            continue;
        }
        if let Some(last) = last.replace(place) {
            x += ends.before(layout, groups, [last, place], x, between);
        }
        let (paint, graph, plate) = (curve_paint(group), look.graph(group), look.plate(group));
        let inside = match plate {
            BarPlate::Capsule => px(look.dense([10., 12., 15.])),
            _ => px(look.dense([3., 4., 7.])),
        };
        let (width, curve) = match group.cells.as_slice() {
            [cell] => {
                let room = figure_width(fonts, &cell.widest, body, unit).max(figure_width(
                    fonts,
                    &cell.value,
                    body,
                    unit,
                ));
                let mut width = inside + room + inside;
                let baseline = match graph {
                    BarGraph::Curve => top + px(15.),
                    BarGraph::Bar => top + px(21.),
                    BarGraph::None => (top + bottom + fonts.cap(body).round() as i32) / 2,
                };
                let (tag_paint, tag_shade) = label_paint(look, group);
                if !cell.tag().is_empty() {
                    width += fonts.width(cell.tag(), small, false) + px(look.gap(Gap::Name, false));
                    layout.runs.push(Run {
                        text: cell.tag().to_owned(),
                        x: x + inside,
                        baseline,
                        size: small,
                        value: false,
                        paint: tag_paint,
                        shade: tag_shade,
                    });
                }
                figure(
                    &mut layout.runs,
                    fonts,
                    cell,
                    x + width - inside,
                    baseline,
                    body,
                    unit,
                    value_paint(cell, group, look),
                );
                (width, top + px(20.))
            }
            cells => {
                let marks = cells
                    .iter()
                    .map(|cell| fonts.width(&cell.label, small, true))
                    .max()
                    .unwrap_or(0);
                let room = cells
                    .iter()
                    .map(|cell| {
                        figure_width(fonts, &cell.widest, small, unit).max(figure_width(
                            fonts,
                            &cell.value,
                            small,
                            unit,
                        ))
                    })
                    .max()
                    .unwrap_or(0);
                // The tile keeps the room of its widest values; the marks
                // stand right before the present ones.
                let near = cells
                    .iter()
                    .map(|cell| {
                        let now = figure_width(fonts, &cell.value, small, unit);
                        held(&mut reserve, cell.kept(&key), now, now).near
                    })
                    .max()
                    .unwrap_or(0);
                let marked = px(look.gap_or(Gap::Name, [2., 4., 6.]));
                let width = inside + marks + marked + room + inside;
                // Lower with less under it.
                let down = match graph {
                    BarGraph::Curve => 0,
                    BarGraph::Bar => px(2.),
                    BarGraph::None => px(5.),
                };
                for (row, cell) in cells.iter().take(2).enumerate() {
                    let baseline = top + [px(13.), px(26.)][row] + down;
                    let (lbl_paint, lbl_shade) = label_paint(look, group);
                    layout.runs.push(Run {
                        text: cell.label.clone(),
                        x: x + inside + (room - near).max(0),
                        baseline,
                        size: small,
                        value: true,
                        paint: lbl_paint,
                        shade: lbl_shade,
                    });
                    figure(
                        &mut layout.runs,
                        fonts,
                        cell,
                        x + width - inside,
                        baseline,
                        small,
                        unit,
                        value_paint(cell, group, look),
                    );
                }
                (width, top + px(29.))
            }
        };
        // Between the round ends of a capsule, its curve keeps clear of them.
        let round = if plate == BarPlate::Capsule {
            inside
        } else {
            1
        };
        layout.tiles.push(Tile {
            rect: [x, top, x + width, bottom],
            curve: [x + round, curve, x + width - round, bottom - 1],
            history: if graph == BarGraph::Curve {
                group.history.clone()
            } else {
                Vec::new()
            },
            paint,
            plate,
        });
        if graph == BarGraph::Bar {
            let low = bottom - px(5.);
            layout.meters.push(Meter {
                rect: [x + inside, low - px(3.).max(1), x + width - inside, low],
                share: group.share(None),
                paint,
            });
        }
        layout.light(
            &group.cells[0].key,
            [x, top, x + width, bottom],
            shape_of(plate, Shape::Tile),
        );
        x += width;
        ends.whole(x, layout, place, group);
    }
    ends.width(pad)
}

/// The fill that lights up a reading with `plate` behind it; `usual` where
/// nothing is.
fn shape_of(plate: BarPlate, usual: Shape) -> Shape {
    match plate {
        BarPlate::None => usual,
        BarPlate::Card => Shape::Tile,
        BarPlate::Capsule => Shape::Pill,
    }
}

/// Capsules: a rounded capsule per reading, side by side: a dot in its
/// device's colour, its name and a right-aligned value. Two rates
/// share one capsule with a separate slot for each direction.
fn capsules(
    layout: &mut Layout,
    ends: &mut Ends,
    groups: &[Group],
    scale: f32,
    look: Look,
    fonts: &impl Fonts,
    mut reserve: Option<(&mut Reserve, Instant)>,
) -> i32 {
    let px = |logical: f32| (logical * scale).round() as i32;
    let (name_size, value_size, unit) = (px(13.), px(14.), look.unit(px(12.), px));
    let key = look.key("capsules", unit);
    let tall = px(30.).min(layout.height - px(4.));
    let y = (layout.height - tall) / 2;
    let baseline = y + ((tall as f32 + fonts.cap(value_size)) / 2.).round() as i32;
    let pad = px(look.gap(Gap::Edge, false));
    let inside = px(look.dense([4., 5., 8.]));
    let dot = px(look.dense([5., 6., 6.]));
    let dot_gap = px(look.dense([2.5, 4., 5.]));
    let inner = px(look.gap(Gap::Name, false));
    let between = Between::new(look, false, px);
    ends.gap = between.groups();
    let mut room = |key: String, cell: &Cell| {
        held(
            &mut reserve,
            key,
            figure_width(fonts, &cell.value, value_size, unit),
            figure_width(fonts, &cell.widest, value_size, unit),
        )
    };
    let mut x = pad;
    let mut last = None;
    for (place, group) in groups.iter().enumerate() {
        if group.cells.is_empty() {
            continue;
        }
        if let Some(last) = last.replace(place) {
            x += ends.before(layout, groups, [last, place], x, between);
        }
        let start = x;
        let (graph, plate) = (look.graph(group), look.plate(group));
        x += inside;
        let dot_at = match group.cells.as_slice() {
            [cell] => {
                let centre = [x as f32 + dot as f32 / 2., y as f32 + tall as f32 / 2.];
                x += dot + dot_gap;
                let (tag_paint, tag_shade) = label_paint(look, group);
                if !cell.tag().is_empty() {
                    layout.runs.push(Run {
                        text: cell.tag().to_owned(),
                        x,
                        baseline,
                        size: name_size,
                        value: false,
                        paint: tag_paint,
                        shade: tag_shade,
                    });
                    x += fonts.width(cell.tag(), name_size, false) + inner;
                }
                x += room(cell.kept(&key), cell).kept;
                figure(
                    &mut layout.runs,
                    fonts,
                    cell,
                    x,
                    baseline,
                    value_size,
                    unit,
                    value_paint(cell, group, look),
                );
                Some((centre, dot as f32 / 2.))
            }
            cells => {
                for (row, cell) in cells.iter().enumerate() {
                    if row > 0 {
                        x += px(look.gap_or(Gap::Within, [2., 3., 5.]));
                    }
                    let (lbl_paint, lbl_shade) = label_paint(look, group);
                    let room = room(cell.kept(&key), cell);
                    layout.runs.push(Run {
                        text: cell.label.clone(),
                        // Right before the value: what is left of its room
                        // comes before the mark.
                        x: x + room.kept - room.near,
                        baseline,
                        size: name_size,
                        value: true,
                        paint: lbl_paint,
                        shade: lbl_shade,
                    });
                    x += fonts.width(&cell.label, name_size, true) + inner;
                    x += room.kept;
                    figure(
                        &mut layout.runs,
                        fonts,
                        cell,
                        x,
                        baseline,
                        value_size,
                        unit,
                        value_paint(cell, group, look),
                    );
                }
                None
            }
        };
        x += inside;
        // The dot keeps the device's colour even when the value is amber.
        layout.pills.push(Pill {
            rect: [start, y, x, y + tall],
            dot: dot_at,
            paint: group.paint(),
            plate,
        });
        let (from, to) = (start + px(7.), x - px(7.));
        match graph {
            BarGraph::None => {}
            BarGraph::Curve => layout.bands.push(Band {
                curve: [from, y + px(4.), to, y + tall - 1],
                history: group.history.clone(),
                paint: curve_paint(group),
            }),
            BarGraph::Bar => layout.meters.push(Meter {
                rect: [
                    from,
                    y + tall - px(2.) - px(2.).max(1),
                    to,
                    y + tall - px(2.),
                ],
                share: group.share(None),
                paint: curve_paint(group),
            }),
        }
        layout.light(
            &group.cells[0].key,
            [start, y, x, y + tall],
            shape_of(plate, Shape::Button),
        );
        ends.whole(x, layout, place, group);
    }
    ends.width(pad)
}

/// Figures: a small name above a large figure, each in the middle of the
/// room the reading keeps unless aligned otherwise, or two rows of rates. A
/// figure without a name takes the middle of the height.
fn figures(
    layout: &mut Layout,
    ends: &mut Ends,
    groups: &[Group],
    scale: f32,
    look: Look,
    fonts: &impl Fonts,
    mut reserve: Option<(&mut Reserve, Instant)>,
) -> i32 {
    let px = |logical: f32| (logical * scale).round() as i32;
    let (name_size, large, unit, body) = (px(12.), px(20.), look.unit(px(12.), px), px(14.));
    let key = look.key("figures", unit);
    let middle = layout.height / 2;
    let pad = px(look.gap(Gap::Edge, false));
    let between = Between::new(look, false, px);
    let around = px(4.).min(between.least() / 2);
    // The baselines over and under the middle, of a name and its figure and
    // of two rates: the gap set between them opens to either side.
    let more = look.rows_gap().map_or(0., |gap| {
        // As much further apart as the taskbar's height lets them be.
        let most = (layout.height as f32 / 2. / scale - 18.).max(0.);
        ((gap - spacing::ROWS) / 2.).min(most)
    });
    let rows = |up: f32| (middle - px(up + more), middle + px(14. + more));
    let (name_line, figure_line) = rows(5.);
    let (first_line, second_line) = rows(3.);
    ends.gap = between.groups();
    let mut x = 0;
    let mut last = None;
    for (place, group) in groups.iter().enumerate() {
        if group.cells.is_empty() {
            continue;
        }
        if let Some(last) = last.replace(place) {
            x += ends.before(layout, groups, [last, place], x, between);
        } else {
            x = ends.start(pad, place);
        }
        let start = x;
        let side = look.side(group);
        match group.cells.as_slice() {
            [cell] => {
                let now = figure_width(fonts, &cell.value, large, unit);
                let widest = figure_width(fonts, &cell.widest, large, unit);
                let room = held(&mut reserve, cell.kept(&key), now, widest);
                let name = fonts.width(cell.tag(), name_size, false);
                let width = name.max(room.kept);
                let at = |content| aligned(side, [x, x + width], content);
                let (tag_paint, tag_shade) = label_paint(look, group);
                let baseline = if cell.tag().is_empty() {
                    middle + (fonts.cap(large) / 2.).round() as i32
                } else {
                    layout.runs.push(Run {
                        text: cell.tag().to_owned(),
                        x: at(name),
                        baseline: name_line,
                        size: name_size,
                        value: false,
                        paint: tag_paint,
                        shade: tag_shade,
                    });
                    figure_line
                };
                figure(
                    &mut layout.runs,
                    fonts,
                    cell,
                    at(now) + now,
                    baseline,
                    large,
                    unit,
                    value_paint(cell, group, look),
                );
                x += width;
            }
            cells => {
                let marks = cells
                    .iter()
                    .map(|cell| fonts.width(&cell.label, body, true))
                    .max()
                    .unwrap_or(0);
                let mut room = Room::default();
                for cell in cells {
                    let one = held(
                        &mut reserve,
                        cell.kept(&key),
                        figure_width(fonts, &cell.value, body, unit),
                        figure_width(fonts, &cell.widest, body, unit),
                    );
                    room.kept = room.kept.max(one.kept);
                    room.near = room.near.max(one.near);
                }
                let inner = px(look.gap(Gap::Name, false));
                let width = marks + inner + room.kept;
                // The marks, one over the other, stand right before the
                // values, both at the right unless aligned otherwise.
                let block = marks + inner + room.near;
                let from = match side {
                    Align::Auto => x + width - block,
                    align => aligned(align, [x, x + width], block),
                };
                for (row, cell) in cells.iter().take(2).enumerate() {
                    let baseline = [first_line, second_line][row];
                    let (lbl_paint, lbl_shade) = label_paint(look, group);
                    layout.runs.push(Run {
                        text: cell.label.clone(),
                        x: from,
                        baseline,
                        size: body,
                        value: true,
                        paint: lbl_paint,
                        shade: lbl_shade,
                    });
                    figure(
                        &mut layout.runs,
                        fonts,
                        cell,
                        from + block,
                        baseline,
                        body,
                        unit,
                        value_paint(cell, group, look),
                    );
                }
                x += width;
            }
        }
        let paint = curve_paint(group);
        match look.graph(group) {
            BarGraph::None => {}
            BarGraph::Curve => layout.bands.push(Band {
                curve: [start, middle - px(6.), x, middle + px(20.)],
                history: group.history.clone(),
                paint,
            }),
            BarGraph::Bar => {
                let top = figure_line.max(second_line) + px(3.);
                layout.meters.push(Meter {
                    rect: [start, top, x, top + px(2.).max(1)],
                    share: group.share(None),
                    paint,
                });
            }
        }
        // Under the pointer, the taskbar's height lights up behind the
        // name and the figure, a little wider than they are; no more than
        // what lies behind them.
        let rect = if look.plate(group) == BarPlate::None {
            [start - around, 0, x + around, layout.height]
        } else {
            let (around, tall) = (around.min(ends.inside(place)), px(21.).min(middle));
            [start - around, middle - tall, x + around, middle + tall]
        };
        layout.light(&group.cells[0].key, rect, Shape::Button);
        ends.whole(x, layout, place, group);
    }
    ends.width(pad)
}

#[cfg(test)]
mod tests {
    use super::{
        Cell, Fonts, Group, Layout, Level, Look, Paint, Run, Shade, Tone, columns, font_size,
        lay_out, lay_out_within, size_scale, split,
    };
    use argus_core::monitors::{
        Align, ColorMode, Density, Gap, Separator, TaskbarSize, TaskbarStyle as Style,
    };

    fn look(style: Style) -> Look {
        Look {
            style,
            ..Look::default()
        }
    }

    /// Every character 10 px wide whatever its size; capitals 9 px high at
    /// 13 px.
    struct Even;

    impl Fonts for Even {
        fn width(&self, text: &str, _size: i32, _value: bool) -> i32 {
            text.chars().count() as i32 * 10
        }

        fn cap(&self, size: i32) -> f32 {
            size as f32 * 9. / 13.
        }
    }

    fn cell(label: &str, value: &str) -> Cell {
        Cell {
            label: label.into(),
            value: value.into(),
            widest: "100%".into(),
            ..Cell::default()
        }
    }

    /// A reading of the device `run` names, after another of it.
    fn after(run: usize, label: &str, name: &str, value: &str) -> Group {
        let mut group = single(label, value);
        group.cells[0].name = name.into();
        group.cells[0].run = run;
        group
    }

    fn first(run: usize, label: &str, value: &str) -> Group {
        let mut group = single(label, value);
        group.cells[0].run = run;
        group
    }

    fn texts(runs: &[Run]) -> Vec<&str> {
        runs.iter().map(|run| run.text.as_str()).collect()
    }

    fn single(label: &str, value: &str) -> Group {
        Group {
            cells: vec![cell(label, value)],
            tone: Tone::Cpu,
            history: vec![0.2, 0.6, 0.4],
            ..Group::default()
        }
    }

    #[test]
    fn same_column_memory_graph_keeps_both_values() {
        let mut groups = [single("M", "25%"), single("M", "4 GB")];
        for (group, key) in groups.iter_mut().zip(["memory", "memoryUsed"]) {
            group.tone = Tone::Memory;
            group.cells[0].key = key.into();
        }
        let render = |g: &[Group]| lay_out(g, 48, 1., look(Style::Graphs), &Even, None);
        let combined = render(&groups);
        assert_eq!(combined.bands.len(), 1);
        assert_eq!(values(&combined.runs).len(), 2);
        groups.reverse();
        assert_eq!(render(&groups).bands.len(), 1);
        groups[0].history[0] = 0.8;
        assert_eq!(render(&groups).bands.len(), 2);
        groups[0].history[0] = 0.2;
        groups[0].cells[0].key = "memoryTemperature".into();
        assert_eq!(render(&groups).bands.len(), 2);
    }

    fn rates(down: &str, up: &str) -> Group {
        let rate = |label: &str, value: &str| Cell {
            label: label.into(),
            value: value.into(),
            widest: "999.9 MB/s".into(),
            ..Cell::default()
        };
        Group {
            cells: vec![rate("↓", down), rate("↑", up)],
            tone: Tone::Network,
            history: vec![0.1, 0.3],
            pair: vec![vec![0.1, 0.2], vec![0.2, 0.4]],
            ..Group::default()
        }
    }

    fn names(columns: &[Vec<(&Cell, usize)>]) -> Vec<Vec<String>> {
        columns
            .iter()
            .map(|column| column.iter().map(|(cell, _)| cell.label.clone()).collect())
            .collect()
    }

    fn values(runs: &[Run]) -> Vec<&Run> {
        runs.iter()
            .filter(|run| run.value && run.shade == Shade::Full)
            .collect()
    }

    #[test]
    fn only_the_first_readings_that_fit_the_room_show() {
        let groups = vec![
            single("CPU", "1%"),
            single("MEM", "3%"),
            rates("1 KB/s", "2 KB/s"),
        ];
        for style in [
            Style::Labels,
            Style::Graphs,
            Style::Curves,
            Style::Capsules,
            Style::Figures,
        ] {
            let whole = lay_out(&groups, 48, 1., look(style), &Even, None);
            // A pixel short: the rates go, with their tile or capsule, and
            // the padding stays.
            let short = lay_out_within(&groups, 48, 1., look(style), &Even, None, whole.width - 1);
            assert!(short.width > 0 && short.width < whole.width, "{style:?}");
            assert_eq!(short.runs, whole.runs[..short.runs.len()], "{style:?}");
            assert!(short.runs.iter().all(|run| run.text != "↓"), "{style:?}");
            assert!(short.runs.iter().any(|run| run.text == "MEM"), "{style:?}");
            assert_eq!(short.tiles.len(), whole.tiles.len().min(2), "{style:?}");
            assert_eq!(short.pills.len(), whole.pills.len().min(2), "{style:?}");
            // Its own width holds it all; too little for one, none.
            assert_eq!(
                lay_out_within(&groups, 48, 1., look(style), &Even, None, whole.width),
                whole
            );
            let none = lay_out_within(&groups, 48, 1., look(style), &Even, None, 20);
            assert!(none.width == 0 && none.runs.is_empty(), "{style:?}");
            if style == Style::Graphs {
                assert_eq!(short.bands.len(), 2, "{style:?}");
                assert!(none.bands.is_empty(), "{style:?}");
            }
        }
        // Labels keep a column whole: CPU and MEM go together.
        let labels = lay_out(&groups, 48, 1., look(Style::Labels), &Even, None);
        let first = lay_out_within(
            &groups,
            48,
            1.,
            look(Style::Labels),
            &Even,
            None,
            2 + 72 + 2,
        );
        assert_eq!((first.width, first.runs.len()), (2 + 72 + 2, 4));
        assert!(labels.width > first.width);
    }

    /// `group` as the reading `key` shows it, in its device's tone.
    fn keyed(mut group: Group, key: &str) -> Group {
        for cell in &mut group.cells {
            cell.key = key.into();
        }
        if let Some(reading) = argus_core::monitors::Reading::parse(key) {
            group.tone = crate::monitor_projection::tone(reading.metric);
        }
        group
    }

    #[test]
    fn after_the_readings_that_fit_a_mark_counts_the_others() {
        let groups = vec![
            keyed(single("CPU", "1%"), "cpu"),
            keyed(single("MEM", "3%"), "memory"),
            keyed(rates("1 KB/s", "2 KB/s"), "network"),
            keyed(single("GPU", "4%"), "gpu"),
        ];
        for style in [
            Style::Labels,
            Style::Graphs,
            Style::Curves,
            Style::Capsules,
            Style::Figures,
        ] {
            let whole = lay_out(&groups, 48, 1., look(style), &Even, None);
            assert!(whole.cut.is_empty() && whole.more.is_none(), "{style:?}");
            // A pixel short: the GPU goes (in labels, its column of its
            // own after the rates'), and the mark takes its place.
            let room = whole.width - 1;
            let short = lay_out_within(&groups, 48, 1., look(style), &Even, None, room);
            assert_eq!(short.cut, ["gpu"], "{style:?}");
            assert_eq!(short.runs, whole.runs[..short.runs.len()], "{style:?}");
            let more = short.more.as_ref().expect("a mark");
            assert_eq!(more.run.text, "+1");
            let [left, top, right, bottom] = more.rect;
            let last = short.runs.iter().map(|run| run.x).max().unwrap_or(0);
            let pad = if matches!(style, Style::Labels | Style::Graphs) {
                2
            } else {
                5
            };
            assert!(last < left && right + pad == short.width, "{style:?}");
            assert!(short.width <= room, "{style:?}");
            // In the middle of the height.
            assert_eq!(top + bottom, 48, "{style:?}");
            if style == Style::Graphs {
                assert_eq!(whole.bands.len(), 5, "{style:?}");
                assert_eq!(short.bands.len(), 4, "{style:?}");
            }
        }
        // Room for nothing but the first column: it shows without the mark,
        // which would leave room for none; for none, every reading is cut.
        let labels = look(Style::Labels);
        let first = lay_out_within(&groups, 48, 1., labels, &Even, None, 2 + 72 + 2);
        assert_eq!((first.width, first.more.as_ref()), (2 + 72 + 2, None));
        assert_eq!(first.cut, ["network", "gpu"]);
        let none = lay_out_within(&groups, 48, 1., labels, &Even, None, 20);
        assert_eq!(none.cut, ["cpu", "memory", "network", "gpu"]);
    }

    #[test]
    fn overflow_keeps_the_configured_prefix_when_a_pair_separates_two_singles() {
        let groups = [
            keyed(single("CPU", "1%"), "cpu"),
            keyed(rates("1 KB/s", "2 KB/s"), "network"),
            keyed(single("MEM", "3%"), "memory"),
        ];
        // In full, MEM shares the CPU's column ahead of the rates; cut short,
        // it does not show while the rates before it are left out.
        let whole = lay_out(&groups, 48, 1., look(Style::Labels), &Even, None);
        assert!(whole.runs.iter().any(|run| run.text == "MEM"));
        let layout = lay_out_within(&groups, 48, 1., look(Style::Labels), &Even, None, 150);
        assert_eq!(layout.cut, ["network", "memory"]);
        assert_eq!(
            layout.more.as_ref().map(|more| more.run.text.as_str()),
            Some("+2")
        );
        assert!(layout.runs.iter().any(|run| run.text == "CPU"));
        assert!(layout.runs.iter().all(|run| run.text != "MEM"));
        assert!(layout.width <= 150);
        // Graphs shares the labels' fit: the same prefix, and only its band.
        let layout = lay_out_within(&groups, 48, 1., look(Style::Graphs), &Even, None, 150);
        assert_eq!(layout.cut, ["network", "memory"]);
        assert_eq!(
            layout.more.as_ref().map(|more| more.run.text.as_str()),
            Some("+2")
        );
        assert_eq!(layout.bands.len(), 1);
        assert!(layout.width <= 150);
    }

    #[test]
    fn a_narrow_taskbar_does_not_remeasure_every_hidden_prefix() {
        struct Count(std::cell::Cell<usize>);
        impl Fonts for Count {
            fn width(&self, text: &str, size: i32, value: bool) -> i32 {
                self.0.set(self.0.get() + 1);
                Even.width(text, size, value)
            }
            fn cap(&self, size: i32) -> f32 {
                Even.cap(size)
            }
        }
        let fonts = Count(std::cell::Cell::new(0));
        let groups: Vec<_> = (0..98)
            .map(|i| keyed(single("CPU", "5%"), &i.to_string()))
            .collect();
        let layout = lay_out_within(&groups, 48, 1., look(Style::Labels), &fonts, None, 250);
        assert_eq!(layout.cut.len(), 94);
        assert_eq!(layout.more.unwrap().run.text, "+94");
        assert!(
            fonts.0.get() < 10 * groups.len(),
            "{} measurements",
            fonts.0.get()
        );
    }

    /// A later single may widen an earlier column. Leaving it out gives
    /// the preceding readings the space they would have on their own.
    #[test]
    fn overflow_measures_each_prefix_on_its_own() {
        let groups = [
            keyed(single("CPU", "1%"), "cpu"),
            keyed(rates("1 KB/s", "2 KB/s"), "network"),
            keyed(single("MemoryLong", "3%"), "memory"),
        ];
        let labels = look(Style::Labels);
        let shown = |layout: &Layout, text: &str| layout.runs.iter().any(|run| run.text == text);
        let mark = |layout: &Layout| layout.more.as_ref().map(|more| more.run.text.clone());
        // The CPU and the rates with "+1" fit in 245, all three do not.
        assert!(lay_out(&groups, 48, 1., labels, &Even, None).width > 245);
        let layout = lay_out_within(&groups, 48, 1., labels, &Even, None, 245);
        assert_eq!(layout.cut, ["memory"]);
        assert_eq!(mark(&layout).as_deref(), Some("+1"));
        assert!(shown(&layout, "CPU") && shown(&layout, "1") && shown(&layout, "KB/s"));
        assert!(!shown(&layout, "MemoryLong"));
        assert!(layout.width <= 245);
        // In 150 the CPU's column with the long name in it does not fit,
        // the CPU's alone does, with "+2".
        let layout = lay_out_within(&groups, 48, 1., labels, &Even, None, 150);
        assert_eq!(layout.cut, ["network", "memory"]);
        assert_eq!(mark(&layout).as_deref(), Some("+2"));
        assert!(shown(&layout, "CPU") && !shown(&layout, "MemoryLong"));
        assert!(layout.width <= 150);
    }

    #[test]
    fn spots_share_the_monitor_among_the_readings_and_the_mark() {
        use super::Target;
        let groups = vec![
            keyed(single("CPU", "1%"), "cpu"),
            keyed(single("MEM", "3%"), "memory"),
            keyed(rates("1 KB/s", "2 KB/s"), "network"),
            keyed(single("GPU", "4%"), "gpu"),
        ];
        let reading = |key: &str| Some(Target::Reading(key.into()));
        for style in [
            Style::Labels,
            Style::Graphs,
            Style::Curves,
            Style::Capsules,
            Style::Figures,
        ] {
            let whole = lay_out(&groups, 48, 1., look(style), &Even, None);
            // Every point of the monitor lies in one, the first from the
            // left edge and the last to the right.
            for x in 0..whole.width {
                for y in [0, 23, 24, 47] {
                    assert!(whole.at(x, y).is_some(), "{style:?} {x} {y}");
                }
            }
            assert_eq!(whole.at(0, 0).cloned(), reading("cpu"), "{style:?}");
            let last = whole.at(whole.width - 1, 47).cloned();
            assert_eq!(last, reading("gpu"), "{style:?}");
            assert_eq!(whole.at(whole.width, 0), None);
            // A pixel short: the mark's spot takes the end, from halfway
            // into the gap before it.
            let room = whole.width - 1;
            let short = lay_out_within(&groups, 48, 1., look(style), &Even, None, room);
            assert_eq!(short.at(short.width - 1, 24), Some(&Target::More));
            let mark = short.span(&Target::More).unwrap();
            assert!(mark[0] < short.more.as_ref().unwrap().rect[0], "{style:?}");
        }
        // Labels: the processor over the memory in the first column, the
        // rates in the whole of the next.
        let labels = lay_out(&groups, 48, 1., look(Style::Labels), &Even, None);
        assert_eq!(labels.at(0, 23).cloned(), reading("cpu"));
        assert_eq!(labels.at(0, 24).cloned(), reading("memory"));
        let network = labels.span(&Target::Reading("network".into())).unwrap();
        assert_eq!((network[1], network[3]), (0, 48));
        // In one row of labels the rates' two columns make one spot.
        let low = lay_out(&groups, 30, 1., look(Style::Labels), &Even, None);
        let network = Target::Reading("network".into());
        let spots = low.spots.iter().filter(|spot| spot.target == network);
        assert_eq!(spots.count(), 1);
    }

    #[test]
    fn a_reading_lights_up_its_own_line_tile_or_capsule_and_the_mark_its_fill() {
        use super::{Shape, Target};
        let groups = vec![
            keyed(single("CPU", "1%"), "cpu"),
            keyed(single("MEM", "3%"), "memory"),
            keyed(rates("1 KB/s", "2 KB/s"), "network"),
            keyed(single("GPU", "4%"), "gpu"),
        ];
        let reading = |key: &str| Target::Reading(key.into());
        // Two rows of labels: the processor's line over the memory's, each
        // across its column, within its spot; the rates'
        // two lines as one, and the GPU's alone in the middle.
        let labels = lay_out(&groups, 48, 1., look(Style::Labels), &Even, None);
        let lit = |key: &str| labels.lit(&reading(key)).unwrap();
        let (cpu, memory) = (lit("cpu"), lit("memory"));
        assert_eq!((cpu.shape, memory.shape), (Shape::Button, Shape::Button));
        let (cpu, memory) = (cpu.bounds(), memory.bounds());
        assert_eq!((cpu[0], cpu[2]), (memory[0], memory[2]));
        assert_eq!(cpu[0], labels.runs[0].x);
        assert_eq!(cpu[3], memory[1]);
        assert_eq!(cpu[3] - cpu[1], memory[3] - memory[1]);
        assert_eq!(cpu[1] + memory[3], 48);
        let network = lit("network").bounds();
        assert_eq!((network[1], network[3]), (cpu[1], memory[3]));
        let gpu = lit("gpu").bounds();
        assert_eq!(gpu[1] + gpu[3], 48);
        assert_eq!(gpu[3] - gpu[1], cpu[3] - cpu[1]);
        for key in ["cpu", "memory", "network", "gpu"] {
            let [left, _, right, _] = lit(key).bounds();
            let spot = labels.span(&reading(key)).unwrap();
            assert!(spot[0] < left && right < spot[2], "{key}");
        }
        // In one row the rates' two columns light up as one, the gap
        // between them too.
        let low = lay_out(&groups, 30, 1., look(Style::Labels), &Even, None);
        let pair = low
            .lit
            .iter()
            .filter(|lit| lit.target == reading("network"));
        assert_eq!(pair.count(), 2);
        let network = low.lit(&reading("network")).unwrap();
        assert_eq!(network.rects.len(), 3);
        let [down, up, gap] = [network.rects[0], network.rects[1], network.rects[2]];
        assert_eq!([gap[0], gap[2]], [down[2], up[0]]);
        let network = network.bounds();
        let spot = low.span(&reading("network")).unwrap();
        assert!(spot[0] < network[0] && network[2] < spot[2]);
        // A curve's tile, a capsule, the taskbar's height behind a figure.
        let curves = lay_out(&groups, 48, 1., look(Style::Curves), &Even, None);
        let tile = curves.lit(&reading("memory")).unwrap();
        assert_eq!(
            (tile.rects, tile.shape),
            (vec![curves.tiles[1].rect], Shape::Tile)
        );
        let capsules = lay_out(&groups, 48, 1., look(Style::Capsules), &Even, None);
        let pill = capsules.lit(&reading("network")).unwrap();
        assert_eq!(
            (pill.rects, pill.shape),
            (vec![capsules.pills[2].rect], Shape::Pill)
        );
        let figures = lay_out(&groups, 48, 1., look(Style::Figures), &Even, None);
        let figure = figures.lit(&reading("gpu")).unwrap();
        assert_eq!((figure.bounds()[1], figure.bounds()[3]), (0, 48));
        assert_eq!(figure.shape, Shape::Button);
        // A pixel short: the GPU is cut and lights up no more; the mark
        // lights up its own fill.
        for style in [
            Style::Labels,
            Style::Graphs,
            Style::Curves,
            Style::Capsules,
            Style::Figures,
        ] {
            let whole = lay_out(&groups, 48, 1., look(style), &Even, None);
            let room = whole.width - 1;
            let short = lay_out_within(&groups, 48, 1., look(style), &Even, None, room);
            assert_eq!(short.lit(&reading("gpu")), None, "{style:?}");
            assert!(short.lit(&reading("network")).is_some(), "{style:?}");
            let mark = short.lit(&Target::More).unwrap();
            let more = short.more.as_ref().unwrap().rect;
            assert_eq!(
                (mark.rects, mark.shape),
                (vec![more], Shape::Button),
                "{style:?}"
            );
        }
        // No room for any: nothing lights up.
        let none = lay_out_within(&groups, 48, 1., look(Style::Labels), &Even, None, 20);
        assert!(none.lit.is_empty());
    }

    #[test]
    fn readings_of_one_device_next_to_one_another_make_a_block() {
        use super::{Shape, Target};
        let reading = |key: &str| Target::Reading(key.into());
        let parameter = |name: &str, key: &str| keyed(after(1, "CPU", name, "50%"), key);
        // Two rows of labels: CPU over its temperature, its power over the
        // memory, then the GPU over its temperature and the battery alone.
        let groups = vec![
            keyed(single("CPU", "1%"), "cpu"),
            parameter("T", "cpuTemperature"),
            parameter("W", "cpuPower"),
            keyed(single("MEM", "3%"), "memory"),
            keyed(single("GPU", "4%"), "gpu@1"),
            keyed(after(2, "GPU", "T", "60"), "gpuTemperature@1"),
            keyed(single("BAT", "90%"), "battery"),
        ];
        let labels = lay_out(&groups, 48, 1., look(Style::Labels), &Even, None);
        let spot = |key: &str| {
            let spot = labels
                .spots
                .iter()
                .find(|spot| spot.reading == reading(key));
            spot.unwrap().rect
        };
        // Its first reading stands for the block wherever the pointer is.
        for key in ["cpu", "cpuTemperature", "cpuPower"] {
            let [left, top, ..] = spot(key);
            assert_eq!(labels.at(left, top), Some(&reading("cpu")), "{key}");
            assert_eq!(labels.block(&reading(key)), Some(&reading("cpu")), "{key}");
        }
        let [left, top, ..] = spot("memory");
        assert_eq!(labels.at(left, top), Some(&reading("memory")));
        assert_eq!(
            labels.at(spot("gpuTemperature@1")[0], 47),
            Some(&reading("gpu@1"))
        );
        assert_eq!(labels.at(spot("battery")[0], 0), Some(&reading("battery")));
        // Its room: both rows of the first column and the top of the next.
        let room = labels.span(&reading("cpuPower")).unwrap();
        assert_eq!(room, [0, 0, spot("cpuPower")[2], 48]);
        // It lights up as one shape: the first column whole, and the top
        // row across into the next, the gap between them too, but not the
        // memory under it.
        let glow = labels.lit(&reading("cpuTemperature")).unwrap();
        assert_eq!(
            (glow.target.clone(), glow.shape),
            (reading("cpu"), Shape::Button)
        );
        let lit = |x: i32, y: i32| {
            glow.rects.iter().any(|[left, top, right, bottom]| {
                (*left..*right).contains(&x) && (*top..*bottom).contains(&y)
            })
        };
        let memory = labels.lit(&reading("memory")).unwrap().bounds();
        let power = labels.lit.iter().filter(|lit| lit.target == reading("cpu"));
        let power = power
            .map(|lit| lit.rect)
            .max_by_key(|rect| rect[0])
            .unwrap();
        assert!(lit(power[0] - 1, power[1]) && lit(power[0] - 3, power[3] - 1));
        assert!(!lit(memory[0], memory[1]) && !lit(memory[0] - 3, memory[1]));
        let gpu = labels.lit(&reading("gpu@1")).unwrap();
        assert_eq!(gpu.rects.len(), 2);
        // Another device of a kind, or a reading of the device apart from
        // the others, makes a block of its own.
        let apart = vec![
            keyed(single("CPU", "1%"), "cpu"),
            keyed(single("MEM", "3%"), "memory"),
            parameter("T", "cpuTemperature"),
            keyed(single("GPU", "4%"), "gpu@1"),
            keyed(single("GPU", "5%"), "gpu@2"),
        ];
        let apart = lay_out(&apart, 48, 1., look(Style::Labels), &Even, None);
        for key in ["cpu", "memory", "cpuTemperature", "gpu@1", "gpu@2"] {
            assert_eq!(apart.block(&reading(key)), Some(&reading(key)), "{key}");
        }
        // GPU memory ranks applications by memory, not load: a block of its
        // own between the GPU's other readings (issue #703).
        let memory = vec![
            keyed(single("GPU", "4%"), "gpu"),
            keyed(after(1, "GPU", "VRAM", "2 GB"), "gpuMemory"),
            keyed(after(1, "GPU", "T", "60"), "gpuTemperature"),
            keyed(after(1, "GPU", "W", "90"), "gpuPower"),
        ];
        let memory = lay_out(&memory, 48, 1., look(Style::Labels), &Even, None);
        let blocks = ["gpu", "gpuMemory", "gpuTemperature", "gpuPower"]
            .map(|key| memory.block(&reading(key)).cloned());
        assert_eq!(
            blocks,
            ["gpu", "gpuMemory", "gpuTemperature", "gpuTemperature"].map(|key| Some(reading(key)))
        );
        // Capsules and tiles keep apart, and light up together.
        let capsules = lay_out(&groups, 48, 1., look(Style::Capsules), &Even, None);
        let pills = capsules.lit(&reading("cpuPower")).unwrap();
        let shown = capsules.pills[..3].iter().map(|pill| pill.rect);
        assert_eq!((pills.rects, pills.shape), (shown.collect(), Shape::Pill));
    }

    #[test]
    fn a_reading_opens_a_card_where_its_device_does() {
        use crate::monitor_projection::tone;
        use crate::reading_card::Device;
        use argus_core::monitors::Metric;
        let mut devices: Vec<(Tone, Device)> = Vec::new();
        for metric in Metric::ALL {
            let (tone, device) = (tone(metric), Device::of(metric));
            assert_eq!(tone.carded(), device.is_some(), "{metric:?}");
            // One tone, one kind of card.
            if let Some(device) = device {
                match devices.iter().find(|(known, _)| *known == tone) {
                    Some((_, known)) => assert_eq!(*known, device, "{metric:?}"),
                    None => devices.push((tone, device)),
                }
            }
        }
    }

    #[test]
    fn one_row_of_labels_shows_both_rates_of_a_pair_or_neither() {
        let groups = vec![
            keyed(single("CPU", "1%"), "cpu"),
            keyed(rates("1 KB/s", "2 KB/s"), "network"),
        ];
        let look = Look {
            rows: 1,
            ..look(Style::Labels)
        };
        let whole = lay_out(&groups, 48, 1., look, &Even, None);
        // Room for CPU's column and the received rate's but not the sent
        // rate's: both go.
        let short = lay_out_within(&groups, 48, 1., look, &Even, None, whole.width - 1);
        assert_eq!(short.cut, ["network"]);
        assert_eq!(texts(&short.runs), ["CPU", "1%"]);
        assert_eq!(short.more.map(|more| more.run.text), Some("+1".into()));
    }

    #[test]
    fn a_disk_keeps_its_position_across_rate_columns() {
        let groups = [
            keyed(single("CPU", "1%"), "cpu"),
            keyed(rates("1 KB/s", "2 KB/s"), "disk@b"),
            keyed(rates("3 KB/s", "4 KB/s"), "network"),
            keyed(rates("5 KB/s", "6 KB/s"), "disk@a"),
            keyed(single("A", "30%"), "diskActive@a"),
            keyed(single("T", "40 °C"), "diskTemperature@a"),
        ];
        let positions = |groups: &[Group]| {
            columns(groups, 2)
                .iter()
                .map(|column| column.iter().map(|(_, place)| *place).collect::<Vec<_>>())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            positions(&groups),
            [vec![0], vec![1, 1], vec![2, 2], vec![3, 3], vec![4, 5]]
        );
        let singles = [groups[0].clone(), groups[2].clone(), groups[4].clone()];
        assert_eq!(positions(&singles), [vec![0], vec![1, 1], vec![2]]);
    }

    #[test]
    fn a_device_is_not_parted_by_a_column_already_open() {
        let of = |keys: &[&str]| {
            keys.iter()
                .map(|key| match *key {
                    "network" => keyed(rates("1 KB/s", "2 KB/s"), key),
                    _ => keyed(single(key, "1%"), key),
                })
                .collect::<Vec<_>>()
        };
        let positions = |keys: &[&str]| {
            columns(&of(keys), 2)
                .iter()
                .map(|column| column.iter().map(|(_, place)| *place).collect::<Vec<_>>())
                .collect::<Vec<_>>()
        };
        // The memory alone, then the GPU over its temperature.
        assert_eq!(
            positions(&["cpu", "cpuTemperature", "memory", "gpu", "gpuTemperature"]),
            [vec![0, 1], vec![2], vec![3, 4]]
        );
        // What is left over of a device shares its column.
        assert_eq!(
            positions(&["cpu", "cpuTemperature", "cpuPower", "memory", "gpu"]),
            [vec![0, 1], vec![2, 3], vec![4]]
        );
        // Two GPUs are two devices; a reading apart from its device's
        // others is on its own.
        assert_eq!(
            positions(&["memory", "gpu@1", "gpu@2", "gpuTemperature@2"]),
            [vec![0, 1], vec![2, 3]]
        );
        assert_eq!(
            positions(&["cpu", "memory", "cpuTemperature", "network", "gpu"]),
            [vec![0, 1], vec![2, 4], vec![3, 3]]
        );
        assert_eq!(
            positions(&["cpu", "network", "gpu", "gpuTemperature"]),
            [vec![0], vec![1, 1], vec![2, 3]]
        );
        // Cut short in the middle of a device, the readings left stay
        // where they are among all of them.
        let groups = of(&["memory", "gpu", "gpuTemperature", "network"]);
        for style in [Style::Labels, Style::Graphs] {
            let whole = lay_out(&groups, 48, 1., look(style), &Even, None);
            let gpu = whole.runs.iter().find(|run| run.text == "gpu").unwrap();
            let short = lay_out_within(&groups, 48, 1., look(style), &Even, None, gpu.x + 110);
            assert_eq!(short.cut, ["gpuTemperature", "network"], "{style:?}");
            let kept = short.runs.iter().find(|run| run.text == "gpu").unwrap();
            assert_eq!(kept.x, gpu.x, "{style:?}");
            assert!(short.width <= gpu.x + 110, "{style:?}");
        }
    }

    #[test]
    fn a_rates_mark_stands_right_before_its_value() {
        use std::time::{Duration, Instant};
        let start = Instant::now();
        // The room from the mark to the present value, less the gap both
        // styles keep there.
        let apart = |layout: &Layout| {
            let mark = layout.runs.iter().find(|run| run.text == "↓").unwrap();
            let value = layout.runs.iter().find(|run| run.text == "1").unwrap();
            value.x - mark.x - 10
        };
        for style in [
            Style::Labels,
            Style::Graphs,
            Style::Curves,
            Style::Capsules,
            Style::Figures,
        ] {
            let mut reserve = super::Reserve::default();
            let mut at = |down: &str, up: &str, seconds: u64| {
                let groups = [keyed(rates(down, up), "network")];
                let now = start + Duration::from_secs(seconds);
                let reserve = Some((&mut reserve, now));
                lay_out(&groups, 48, 1., look(style), &Even, reserve)
            };
            let close = apart(&at("1 KB/s", "1 KB/s", 0));
            assert!((0..=5).contains(&close), "{style:?} {close}");
            // A peak holds the mark for a moment, so that it does not move
            // with every sample, then lets it go; the width stays.
            let peak = at("250.5 KB/s", "1 KB/s", 1);
            let after = at("1 KB/s", "1 KB/s", 2);
            assert_eq!(after.width, peak.width, "{style:?}");
            assert_eq!(apart(&after), close + 40, "{style:?}");
            let later = at("1 KB/s", "1 KB/s", 9);
            assert_eq!(later.width, peak.width, "{style:?}");
            assert_eq!(apart(&later), close, "{style:?}");
        }
    }

    #[test]
    fn a_reading_without_a_name_takes_no_room_for_one() {
        let named = keyed(single("CPU", "41%"), "cpu");
        let mut bare = named.clone();
        bare.cells[0].label.clear();
        for style in [
            Style::Labels,
            Style::Graphs,
            Style::Curves,
            Style::Capsules,
            Style::Figures,
        ] {
            let of = |group: &Group| {
                lay_out(
                    std::slice::from_ref(group),
                    48,
                    1.,
                    look(style),
                    &Even,
                    None,
                )
            };
            let (named, bare) = (of(&named), of(&bare));
            assert!(bare.runs.iter().all(|run| !run.text.is_empty()));
            assert_eq!(bare.runs.len(), named.runs.len() - 1, "{style:?}");
            // The name and the gap after it go; a figure is no wider than
            // its value anyway.
            if style == Style::Figures {
                assert_eq!(bare.width, named.width);
                // Its capitals in the middle of the height.
                assert_eq!(values(&bare.runs)[0].baseline, 24 + 7);
            } else {
                assert!(bare.width < named.width - 30, "{style:?}");
            }
            let column = super::lay_out_column(
                std::slice::from_ref(&keyed(
                    {
                        let mut group = single("CPU", "41%");
                        group.cells[0].label.clear();
                        group
                    },
                    "cpu",
                )),
                48,
                1.,
                look(style),
                &Even,
                None,
                480,
            );
            assert!(column.runs.iter().all(|run| !run.text.is_empty()));
        }
    }

    #[test]
    fn single_readings_pair_up_and_rates_keep_their_own_column() {
        let groups = vec![
            single("CPU", "1%"),
            rates("1 KB/s", "2 KB/s"),
            single("MEM", "3%"),
            single("GPU", "4%"),
        ];
        assert_eq!(
            names(&columns(&groups, 2)),
            [vec!["CPU", "MEM"], vec!["↓", "↑"], vec!["GPU"]]
        );
        // One row: every reading in a column of its own, in order.
        assert_eq!(
            names(&columns(&groups, 1)),
            [vec!["CPU"], vec!["↓"], vec!["↑"], vec!["MEM"], vec!["GPU"]]
        );
        assert!(columns(&[], 2).is_empty());
    }

    #[test]
    fn labels_keep_the_width_of_their_widest_value_and_rows_centre() {
        let groups = vec![single("CPU", "1%"), single("MEM", "45%")];
        let layout = lay_out(&groups, 48, 1., look(Style::Labels), &Even, None);
        // Padding 2, name 30, gap 2, the widest value "100%" 40, padding 2.
        assert_eq!(layout.width, 2 + 30 + 2 + 40 + 2);
        assert_eq!(layout.font, 15);
        assert!(layout.tiles.is_empty());
        // Two rows of 20 px in the middle of 48, the capitals centred.
        let shown = values(&layout.runs);
        assert_eq!((shown[0].x, shown[0].baseline), (2 + 30 + 2 + 20, 4 + 15));
        assert_eq!((shown[1].x, shown[1].baseline), (2 + 30 + 2 + 10, 24 + 15));
        // The same readings with other values keep the size.
        let busier = vec![single("CPU", "100%"), single("MEM", "99%")];
        assert_eq!(
            lay_out(&busier, 48, 1., look(Style::Labels), &Even, None).width,
            layout.width
        );
        // The live column needs only the width of "45%".
        let mut reserve = super::Reserve::default();
        let held = lay_out(
            &groups,
            48,
            1.,
            look(Style::Labels),
            &Even,
            Some((&mut reserve, std::time::Instant::now())),
        );
        assert_eq!(held.width, layout.width - 10);
        // A taskbar too low for two rows sets them side by side, everything
        // smaller: 13 px text, padding 2, gap 2, 3 between columns.
        let low = lay_out(&groups, 30, 1., look(Style::Labels), &Even, None);
        assert_eq!(low.font, 13);
        assert_eq!(low.width, 2 + 72 + 3 + 72 + 2);
        assert!(low.runs.iter().all(|run| run.baseline == 6 + 13));
        // Windows 10's 40 px taskbar still takes two rows of 13 px.
        let lower = lay_out(&groups, 40, 1., look(Style::Labels), &Even, None);
        assert_eq!(lower.font, 13);
        assert_eq!(
            values(&lower.runs)[1].baseline - values(&lower.runs)[0].baseline,
            17
        );
        // At 150 % everything grows with the scale, and a taller taskbar
        // grows it too, within bounds.
        assert_eq!(font_size(1.5), 23);
        assert_eq!(size_scale(72, 1.5), 1.5);
        assert_eq!(size_scale(56, 1.), 56. / 48.);
        assert_eq!(size_scale(100, 1.), 1.25);
    }

    #[test]
    fn labels_follow_their_row_size_and_colour_settings() {
        let mut uptime = single("Up", "5 d 14 h");
        uptime.tone = Tone::Plain;
        let groups = vec![single("CPU", "1%"), single("MEM", "45%")];
        let two = lay_out(&groups, 48, 1., look(Style::Labels), &Even, None);
        let one = lay_out(
            &groups,
            48,
            1.,
            Look {
                rows: 1,
                ..look(Style::Labels)
            },
            &Even,
            None,
        );
        // Two rows put the second reading under the first; one row sets
        // them side by side.
        assert_ne!(values(&two.runs)[0].baseline, values(&two.runs)[1].baseline);
        assert_eq!(values(&one.runs)[0].baseline, values(&one.runs)[1].baseline);
        // Values match the taskbar ink by default, or take their device's
        // colour when enabled; uptime has no device colour and stays ink,
        // and a high value stays amber either way.
        assert_eq!(values(&two.runs)[0].paint, Paint::Monochrome);
        let colored = lay_out(
            &[groups[0].clone(), uptime],
            48,
            1.,
            Look {
                value_color_mode: ColorMode::Colored,
                ..look(Style::Labels)
            },
            &Even,
            None,
        );
        assert_eq!(values(&colored.runs)[0].paint, Paint::Tone(Tone::Cpu));
        assert_eq!(values(&colored.runs)[1].paint, Paint::Monochrome);
        let mut high = groups.clone();
        high[0].cells[0].level = Level::High;
        for value_color_mode in [ColorMode::Monochrome, ColorMode::Colored] {
            let amber = lay_out(
                &high,
                48,
                1.,
                Look {
                    value_color_mode,
                    ..look(Style::Labels)
                },
                &Even,
                None,
            );
            assert_eq!(values(&amber.runs)[0].paint, Paint::High);
        }
        let mut critical = groups.clone();
        critical[0].cells[0].level = Level::Critical;
        let red = lay_out(&critical, 48, 1., look(Style::Labels), &Even, None);
        assert_eq!(values(&red.runs)[0].paint, Paint::Critical);
        // Large text keeps two rows on Windows 11's 48 px and Windows 10's
        // 40 px taskbars when two rows are chosen, and falls back to one row
        // on a low 30 px taskbar.
        for height in [48, 40] {
            let large = lay_out(
                &groups,
                height,
                1.,
                Look {
                    size: TaskbarSize::Large,
                    ..look(Style::Labels)
                },
                &Even,
                None,
            );
            let medium = lay_out(&groups, height, 1., look(Style::Labels), &Even, None);
            assert!(large.font > medium.font, "{height}");
            assert_ne!(
                values(&large.runs)[0].baseline,
                values(&large.runs)[1].baseline,
                "{height}"
            );
        }
        let large_low = lay_out(
            &groups,
            30,
            1.,
            Look {
                size: TaskbarSize::Large,
                ..look(Style::Labels)
            },
            &Even,
            None,
        );
        assert_eq!(
            values(&large_low.runs)[0].baseline,
            values(&large_low.runs)[1].baseline
        );
        let small = lay_out(
            &groups,
            48,
            1.,
            Look {
                size: TaskbarSize::Small,
                ..look(Style::Labels)
            },
            &Even,
            None,
        );
        assert!(small.font < two.font);
        // The tile styles grow with the size too.
        let tiles = lay_out(
            &groups,
            48,
            1.,
            Look {
                size: TaskbarSize::Large,
                ..look(Style::Curves)
            },
            &Even,
            None,
        );
        let medium_tiles = lay_out(&groups, 48, 1., look(Style::Curves), &Even, None);
        assert!(
            tiles.tiles[0].rect[3] - tiles.tiles[0].rect[1]
                > medium_tiles.tiles[0].rect[3] - medium_tiles.tiles[0].rect[1]
        );
    }

    #[test]
    fn default_labels_follow_the_style_and_allow_color_overrides() {
        let groups = [single("CPU", "1%"), rates("1 KB/s", "2 KB/s")];
        for style in [
            Style::Labels,
            Style::Graphs,
            Style::Curves,
            Style::Capsules,
            Style::Figures,
        ] {
            for (mode, expected) in [
                (ColorMode::Monochrome, (Paint::Monochrome, Shade::Full)),
                (ColorMode::Colored, (Paint::Tone(Tone::Cpu), Shade::Full)),
                (ColorMode::Custom, (Paint::Custom([1, 2, 3]), Shade::Full)),
            ] {
                let look = Look {
                    label_color_mode: mode,
                    label_color: [1, 2, 3],
                    ..look(style)
                };
                let horizontal = lay_out(&groups, 48, 1., look, &Even, None);
                let vertical = super::lay_out_column(&groups, 48, 1., look, &Even, None, 480);
                for layout in [horizontal, vertical] {
                    let label = layout.runs.iter().find(|run| run.text == "CPU").unwrap();
                    assert_eq!((label.paint, label.shade), expected);
                }
            }
        }
    }

    #[test]
    fn sensor_gap_text_stays_muted_in_every_style() {
        let mut gap = single("CPU", "Off");
        gap.cells[0].quiet = true;
        let groups = [gap];
        for style in [
            Style::Labels,
            Style::Graphs,
            Style::Curves,
            Style::Capsules,
            Style::Figures,
        ] {
            let look = Look {
                value_color_mode: ColorMode::Custom,
                ..look(style)
            };
            for layout in [
                lay_out(&groups, 48, 1., look, &Even, None),
                super::lay_out_column(&groups, 48, 1., look, &Even, None, 480),
            ] {
                let hint = layout.runs.iter().find(|run| run.text == "Off").unwrap();
                assert_eq!((hint.paint, hint.shade), (Paint::Ink, Shade::Unit));
            }
        }
    }

    #[test]
    fn value_color_modes_apply_to_all_styles_and_preserve_alerts() {
        let mut hot = single("GPU", "90%");
        hot.cells[0].level = Level::High;
        let groups = [single("CPU", "1%"), hot];
        for style in [
            Style::Labels,
            Style::Graphs,
            Style::Curves,
            Style::Capsules,
            Style::Figures,
        ] {
            let device = Paint::Tone(Tone::Cpu);
            for (mode, expected) in [
                (ColorMode::Monochrome, Paint::Monochrome),
                (ColorMode::Colored, device),
                (ColorMode::Custom, Paint::Custom([4, 5, 6])),
            ] {
                let look = Look {
                    value_color_mode: mode,
                    value_color: [4, 5, 6],
                    ..look(style)
                };
                let horizontal = lay_out(&groups, 48, 1., look, &Even, None);
                let vertical = super::lay_out_column(&groups, 48, 1., look, &Even, None, 480);
                let short = lay_out(&groups, 30, 1., look, &Even, None);
                for (layout, expected) in [
                    (horizontal, expected),
                    (vertical, expected),
                    (short, expected),
                ] {
                    let value = |prefix: &str| {
                        layout
                            .runs
                            .iter()
                            .find(|run| run.value && run.text.starts_with(prefix))
                            .unwrap()
                            .paint
                    };
                    assert_eq!(value("1"), expected);
                    assert_eq!(value("90"), Paint::High);
                }
            }
        }
    }

    #[test]
    fn graphs_set_two_rows_each_over_its_reading_s_curve() {
        let mut groups = vec![single("CPU", "1%"), rates("1 KB/s", "2 KB/s")];
        groups[1].cells[1].level = Level::High;
        // One row asked for, two rows laid out: each reading keeps its own.
        let layout = lay_out(
            &groups,
            48,
            1.,
            Look {
                rows: 1,
                ..look(Style::Graphs)
            },
            &Even,
            None,
        );
        assert!(layout.tiles.is_empty());
        assert_eq!(layout.bands.len(), 3);
        assert_eq!(layout.bands[0].history, [0.2, 0.6, 0.4]);
        assert_eq!(layout.bands[0].paint, Paint::Tone(Tone::Cpu));
        // A lone cell sits in the middle row, the pair in both.
        assert_eq!(layout.bands[0].curve[1], 14);
        assert_eq!(layout.bands[1].curve[1], 4);
        assert_eq!(layout.bands[2].curve[1], 24);
        // A pair's two rates keep their own curves, one to a row.
        assert_eq!(layout.bands[1].history, [0.1, 0.2]);
        assert_eq!(layout.bands[2].history, [0.2, 0.4]);
        // Each rate's curve takes its own level, not the pair's highest.
        assert_eq!(layout.bands[1].paint, Paint::Tone(Tone::Network));
        assert_eq!(layout.bands[2].paint, Paint::High);
        // The names and values are still the labels' own.
        assert!(texts(&layout.runs).contains(&"CPU"));
        assert!(texts(&layout.runs).contains(&"1%"));
    }

    #[test]
    fn curves_set_each_reading_on_a_tile_over_its_curve() {
        let groups = vec![single("CPU", "1%"), rates("1 KB/s", "2 KB/s")];
        let layout = lay_out(&groups, 48, 1., look(Style::Curves), &Even, None);
        assert_eq!(layout.tiles.len(), 2);
        // Name 30 and the widest figure "100" with its unit "%", 40, inside
        // 4 px either side and 5 apart; tiles 40 px high in the middle.
        assert_eq!(layout.tiles[0].rect, [5, 4, 5 + 83, 44]);
        assert_eq!(layout.tiles[0].curve, [6, 24, 87, 43]);
        assert_eq!(layout.tiles[0].paint, Paint::Tone(Tone::Cpu));
        assert_eq!(layout.tiles[0].history, [0.2, 0.6, 0.4]);
        // A pair of rates: its marks, then the widest "999.9 MB/s".
        assert_eq!(layout.tiles[1].rect, [90, 4, 90 + 122, 44]);
        assert_eq!(layout.tiles[1].curve[1], 4 + 29);
        assert_eq!(layout.width, 212 + 5);
        // The unit is smaller and quieter than its figure.
        let unit = layout.runs.iter().find(|run| run.text == "%").unwrap();
        assert_eq!((unit.size, unit.shade), (12, Shade::Unit));
        // Other values keep the tiles where they are; a high one turns the
        // tile's curve amber.
        let mut busier = vec![single("CPU", "100%"), rates("999.9 MB/s", "0 KB/s")];
        busier[0].cells[0].level = Level::High;
        let again = lay_out(&busier, 48, 1., look(Style::Curves), &Even, None);
        assert_eq!(
            again.tiles.iter().map(|tile| tile.rect).collect::<Vec<_>>(),
            layout
                .tiles
                .iter()
                .map(|tile| tile.rect)
                .collect::<Vec<_>>()
        );
        assert_eq!(again.tiles[0].paint, Paint::High);
    }

    #[test]
    fn figures_set_a_large_figure_under_a_name_in_its_colour() {
        let layout = lay_out(
            &[single("CPU", "41%")],
            48,
            1.,
            look(Style::Figures),
            &Even,
            None,
        );
        let name = &layout.runs[0];
        assert_eq!((name.size, name.baseline), (12, 24 - 5));
        assert_eq!(name.paint, Paint::Tone(Tone::Cpu));
        let figure = values(&layout.runs)[0];
        assert_eq!(
            (figure.text.as_str(), figure.size, figure.baseline),
            ("41", 20, 24 + 14)
        );
        // Both lie in the middle of the 40 px the widest value takes, the
        // figure with its unit.
        assert_eq!(layout.width, 5 + 40 + 5);
        assert_eq!((name.x, figure.x), (5 + 5, 5 + 5));
        let one = lay_out(
            &[single("CPU", "7%")],
            48,
            1.,
            look(Style::Figures),
            &Even,
            None,
        );
        assert_eq!((one.runs[0].x, values(&one.runs)[0].x), (5 + 5, 5 + 10));
        // Each column fits both its name and its current reading.
        let mut reserve = super::Reserve::default();
        let now = std::time::Instant::now();
        let held = lay_out(
            &[single("CPU", "41%"), single("GPU", "7%")],
            48,
            1.,
            look(Style::Figures),
            &Even,
            Some((&mut reserve, now)),
        );
        assert_eq!(held.width, 5 + 30 + 3 + 30 + 5);
        // A taskbar too low for two rows shows labels instead.
        let low = lay_out(
            &[single("CPU", "41%")],
            30,
            1.,
            look(Style::Figures),
            &Even,
            None,
        );
        assert!(low.runs.iter().all(|run| run.size == 13));
    }

    #[test]
    fn a_parameter_goes_by_its_name_where_its_device_shows() {
        // CPU, its temperature, the memory, then the GPU's temperature
        // after the GPU.
        let groups = vec![
            first(1, "CPU", "41%"),
            after(1, "CPU", "Temp", "59 °C"),
            first(3, "RAM", "40%"),
            first(4, "GPU", "94%"),
            after(4, "GPU", "Temp", "48 °C"),
        ];
        // In colour, each after its device's reading.
        for style in [Style::Figures, Style::Capsules, Style::Curves] {
            let layout = lay_out(&groups, 48, 1., look(style), &Even, None);
            assert_eq!(
                texts(&layout.runs)
                    .into_iter()
                    .filter(|text| text.chars().all(char::is_alphabetic))
                    .collect::<Vec<_>>(),
                ["CPU", "Temp", "RAM", "GPU", "Temp"],
                "{style:?}"
            );
        }
        // In labels, two rows: only under its device's reading; the GPU's
        // temperature opens a column of its own and names the GPU.
        let labels = lay_out(&groups, 48, 1., look(Style::Labels), &Even, None);
        let names = labels
            .runs
            .iter()
            .filter(|run| !run.value)
            .map(|run| run.text.as_str())
            .collect::<Vec<_>>();
        assert_eq!(names, ["CPU", "Temp", "RAM", "GPU", "GPU"]);
        // In one row, right after it.
        let low = lay_out(&groups, 30, 1., look(Style::Labels), &Even, None);
        let names = low
            .runs
            .iter()
            .filter(|run| !run.value)
            .map(|run| run.text.as_str())
            .collect::<Vec<_>>();
        assert_eq!(names, ["CPU", "Temp", "RAM", "GPU", "Temp"]);
    }

    #[test]
    fn a_high_value_turns_amber_and_its_name_keeps_its_colour() {
        let mut busy = single("GPU", "94%");
        busy.tone = Tone::Gpu;
        busy.cells[0].level = Level::High;
        let figures = lay_out(&[busy.clone()], 48, 1., look(Style::Figures), &Even, None);
        assert_eq!(figures.runs[0].paint, Paint::Tone(Tone::Gpu));
        assert!(
            values(&figures.runs)
                .iter()
                .all(|run| run.paint == Paint::High)
        );
        let capsules = lay_out(&[busy.clone()], 48, 1., look(Style::Capsules), &Even, None);
        assert_eq!(capsules.pills[0].paint, Paint::Tone(Tone::Gpu));
        assert!(
            values(&capsules.runs)
                .iter()
                .all(|run| run.paint == Paint::High)
        );
        // Labels name it in its colour too, as strongly as figures do.
        let labels = lay_out(&[busy], 48, 1., look(Style::Labels), &Even, None);
        assert_eq!(
            (labels.runs[0].paint, labels.runs[0].shade),
            (Paint::Tone(Tone::Gpu), Shade::Full)
        );
        assert!(
            values(&labels.runs)
                .iter()
                .all(|run| run.paint == Paint::High)
        );
    }

    #[test]
    fn labels_name_a_reading_in_its_colour_and_one_of_no_device_plainly() {
        let mut uptime = single("Up", "5 d 14 h");
        uptime.tone = Tone::Plain;
        let groups = vec![single("CPU", "41%"), rates("1 KB/s", "2 KB/s"), uptime];
        // Two rows, and one on a low taskbar.
        for height in [48, 30] {
            let layout = lay_out(&groups, height, 1., look(Style::Labels), &Even, None);
            let mut names = layout
                .runs
                .iter()
                .filter(|run| !run.value)
                .map(|run| (run.text.as_str(), run.paint, run.shade))
                .collect::<Vec<_>>();
            names.sort_by_key(|(text, ..)| *text);
            assert_eq!(
                names,
                [
                    ("CPU", Paint::Tone(Tone::Cpu), Shade::Full),
                    ("Up", Paint::Monochrome, Shade::Full),
                    ("↑", Paint::Tone(Tone::Network), Shade::Full),
                    ("↓", Paint::Tone(Tone::Network), Shade::Full),
                ],
                "{height}"
            );
            // The values keep the text's own colour by default.
            assert!(
                values(&layout.runs)
                    .iter()
                    .all(|run| run.paint == Paint::Monochrome)
            );
        }
    }

    #[test]
    fn capsules_line_up_in_one_row_and_keep_their_width() {
        let groups = vec![single("CPU", "1%"), rates("1 KB/s", "2 KB/s")];
        let layout = lay_out(&groups, 48, 1., look(Style::Capsules), &Even, None);
        assert_eq!(layout.pills.len(), 2);
        // 30 px high in the middle of 48. Inside 5, a dot of 6 and 4, the
        // name 30 and 4, the widest "100%" 40, inside 5: 94.
        assert_eq!(layout.pills[0].rect, [5, 9, 5 + 94, 39]);
        assert_eq!(layout.pills[0].dot, Some(([13., 24.], 3.)));
        assert_eq!(layout.pills[0].paint, Paint::Tone(Tone::Cpu));
        let (name, value) = (&layout.runs[0], values(&layout.runs)[0]);
        assert_eq!(value.x, name.x + 30 + 4 + 20);
        // Rates share one: each arrow 10 and 4 before the widest
        // "999.9 MB/s" 100, 3 between them.
        assert_eq!(
            layout.pills[1].rect,
            [101, 9, 101 + 5 + 114 + 3 + 114 + 5, 39]
        );
        assert!(layout.pills[1].dot.is_none());
        // Other values keep the capsules where they are.
        let busier = vec![single("CPU", "100%"), rates("999.9 MB/s", "0 KB/s")];
        assert_eq!(
            lay_out(&busier, 48, 1., look(Style::Capsules), &Even, None).pills,
            layout.pills
        );
    }

    #[test]
    fn a_low_taskbar_shrinks_capsules_instead_of_downgrading_them() {
        // Windows 11 26H2's "small" taskbar: 32 px on a 125% display
        // (issue 1271).
        let groups = vec![single("CPU", "1%")];
        let low = lay_out(&groups, 32, 1.25, look(Style::Capsules), &Even, None);
        assert_eq!(low.pills.len(), 1, "the capsule kept its pill");
        let pill = low.pills[0].rect;
        // The pill follows the bar down instead of the 0.85 floor: at
        // pill_scale's 0.6 it is 23 px, centred in the bar.
        assert_eq!(pill[3] - pill[1], 23);
        assert!(pill[1] >= 0 && pill[3] <= 32);
        // The text follows too, instead of the floor's 15 px.
        assert!(values(&low.runs)[0].size < 15);
        // The dot stays inside its pill.
        let dot = low.pills[0].dot.unwrap().0;
        assert!(dot[1] > pill[1] as f32 && dot[1] < pill[3] as f32);
        // The two-row styles still downgrade to labels on the same bar:
        // two-row graphs keep their curves in `bands`, not in `tiles`, so
        // an empty `bands` is what rules out their curves still showing.
        let graphs = lay_out(&groups, 32, 1.25, look(Style::Graphs), &Even, None);
        assert!(graphs.tiles.is_empty());
        assert!(
            graphs.bands.is_empty(),
            "graphs kept their curves on a low taskbar"
        );
        assert_eq!(graphs.font, font_size(size_scale(32, 1.25)));
    }

    #[test]
    fn compact_layout_keeps_all_readings_and_shortens_both_orientations() {
        let groups = [
            keyed(single("CPU", "45%"), "cpu"),
            keyed(single("RAM", "88%"), "memory"),
            keyed(rates("1.2 MB/s", "0 KB/s"), "disk"),
        ];
        for style in [
            Style::Labels,
            Style::Graphs,
            Style::Curves,
            Style::Capsules,
            Style::Figures,
        ] {
            let normal = look(style);
            let compact = Look {
                density: Density::Compact,
                ..normal
            };
            let loose = Look {
                density: Density::Loose,
                ..normal
            };
            for scale in [1., 1.25, 1.5, 2.] {
                let across = (48_f32 * scale).round() as i32;
                let row = |look| lay_out(&groups, across, scale, look, &Even, None);
                let column =
                    |look| super::lay_out_column(&groups, across, scale, look, &Even, None, 4096);
                let (wide, short) = (row(normal), row(compact));
                assert!(short.width < wide.width, "{style:?}");
                let type_sizes = |layout: &Layout| {
                    layout
                        .runs
                        .iter()
                        .map(|run| (run.text.clone(), run.size))
                        .collect::<Vec<_>>()
                };
                assert_eq!(short.font, wide.font);
                assert_eq!(type_sizes(&short), type_sizes(&wide));
                assert_eq!(short.spots.len(), groups.len());
                for spot in &short.spots {
                    let [l, t, r, b] = spot.rect;
                    assert_eq!(short.at((l + r) / 2, (t + b) / 2), Some(&spot.target));
                }
                let (tall, tight) = (column(normal), column(compact));
                assert!(tight.height < tall.height, "{style:?}");
                assert_eq!(type_sizes(&tight), type_sizes(&tall));
                assert_eq!(tight.spots.len(), groups.len());
                let (roomy, airy) = (row(loose), column(loose));
                assert!(roomy.width > wide.width, "{style:?}");
                assert_eq!(type_sizes(&roomy), type_sizes(&wide));
                assert!(airy.height > tall.height, "{style:?}");
                assert_eq!(type_sizes(&airy), type_sizes(&tall));
            }
        }
    }

    const STYLES: [Style; 5] = [
        Style::Labels,
        Style::Graphs,
        Style::Curves,
        Style::Capsules,
        Style::Figures,
    ];

    /// `look` with `gap` set by hand to `width`.
    fn with_gap(look: Look, gap: Gap, width: u8) -> Look {
        let mut gaps = look.gaps;
        gaps.set(gap, Some(width));
        Look { gaps, ..look }
    }

    #[test]
    fn a_gap_set_as_its_style_has_it_moves_nothing() {
        use super::gap_width;
        let groups = [
            keyed(single("CPU", "45%"), "cpu"),
            keyed(single("CPU", "62 °C"), "cpuTemperature"),
            keyed(single("RAM", "88%"), "memory"),
            keyed(rates("1.2 MB/s", "0 KB/s"), "disk"),
        ];
        for style in STYLES {
            for density in Density::ALL {
                let look = Look {
                    density,
                    ..look(style)
                };
                let row = |look| lay_out(&groups, 48, 1., look, &Even, None);
                let column = |look| super::lay_out_column(&groups, 76, 1., look, &Even, None, 4096);
                // The gaps that are whole pixels in the style and the same
                // wherever it has them.
                for (gap, vertical) in [
                    (Gap::Edge, false),
                    (Gap::Groups, false),
                    (Gap::Edge, true),
                    (Gap::Groups, true),
                ] {
                    let usual = gap_width(look, gap, vertical).unwrap();
                    let set = with_gap(look, gap, usual);
                    assert_eq!(gap_width(set, gap, vertical), Some(usual));
                    if vertical {
                        assert_eq!(column(set), column(look), "{style:?} {gap:?}");
                    } else {
                        assert_eq!(row(set), row(look), "{style:?} {gap:?}");
                    }
                }
                if style != Style::Curves && style != Style::Capsules {
                    let rows = with_gap(look, Gap::Rows, 5);
                    if density != Density::Loose {
                        assert_eq!(row(rows), row(look), "{style:?}");
                    }
                }
            }
        }
        // One row of labels has none between rows, and tiles no choice.
        let one = Look {
            rows: 1,
            ..look(Style::Labels)
        };
        assert_eq!(gap_width(one, Gap::Rows, false), None);
        assert_eq!(gap_width(look(Style::Curves), Gap::Rows, false), None);
    }

    #[test]
    fn a_gap_is_pointed_out_where_it_is_and_nowhere_else() {
        use super::{gap_places, gap_width};
        let groups = [
            keyed(single("CPU", "45%"), "cpu"),
            keyed(single("CPU", "62 °C"), "cpuTemperature"),
            keyed(single("RAM", "88%"), "memory"),
        ];
        for style in STYLES {
            let look = look(style);
            let laid = lay_out(&groups, 48, 1., look, &Even, None);
            let texts = laid.runs.iter().map(|run| {
                let wide = Even.width(&run.text, run.size, run.value);
                (run.x, run.x + wide, run.baseline - 2)
            });
            let texts = texts.collect::<Vec<_>>();
            for gap in Gap::ALL {
                let places = gap_places(&groups, 48, 1., look, gap, &Even);
                if gap_width(look, gap, false).is_none() {
                    assert!(places.is_empty(), "{style:?} {gap:?}");
                    continue;
                }
                for [left, top, right, bottom] in &places {
                    assert!(left < right && top < bottom, "{style:?} {gap:?}");
                    assert!(*left >= 0 && *right <= laid.width, "{style:?} {gap:?}");
                    // It covers no text.
                    for (from, to, at) in &texts {
                        let over = from < right && to > left && at > top && at < bottom;
                        assert!(!over, "{style:?} {gap:?}");
                    }
                }
                let count = match gap {
                    Gap::Edge => Some(2),
                    Gap::Groups => Some(1),
                    _ => None,
                };
                if let Some(count) = count {
                    assert_eq!(places.len(), count, "{style:?} {gap:?}");
                }
            }
        }
        // Between the two readings of one device, not before the other.
        for style in [Style::Curves, Style::Capsules, Style::Figures] {
            let look = look(style);
            let within = gap_places(&groups, 48, 1., look, Gap::Within, &Even);
            let laid = lay_out(&groups, 48, 1., look, &Even, None);
            assert!(!within.is_empty(), "{style:?}");
            let centre = |place: usize| {
                let [left, _, right, _] = laid.lit[place].rect;
                (left + right) / 2
            };
            for [left, _, right, _] in within {
                assert!(left >= centre(0) && right <= centre(1), "{style:?}");
            }
        }
    }

    #[test]
    fn devices_and_the_readings_of_one_are_set_apart_on_their_own() {
        let groups = [
            keyed(single("CPU", "45%"), "cpu"),
            keyed(single("CPU", "62 °C"), "cpuTemperature"),
            keyed(single("RAM", "88%"), "memory"),
        ];
        for style in [Style::Curves, Style::Capsules, Style::Figures] {
            let usual = look(style);
            let row = |look| lay_out(&groups, 48, 1., look, &Even, None);
            let column = |look| super::lay_out_column(&groups, 76, 1., look, &Even, None, 4096);
            let edge = |layout: &Layout, place: usize| layout.lit[place].rect;
            for (gap, moved) in [(Gap::Within, [20, 20]), (Gap::Groups, [0, 20])] {
                let at = super::gap_width(usual, gap, false).unwrap();
                let (before, after) = (row(usual), row(with_gap(usual, gap, at + 20)));
                assert_eq!(after.width, before.width + 20, "{style:?}");
                for (place, moved) in moved.into_iter().enumerate() {
                    let centre = |layout: &Layout| {
                        let [left, _, right, _] = edge(layout, place + 1);
                        (left + right) / 2
                    };
                    assert_eq!(centre(&after), centre(&before) + moved, "{style:?} {gap:?}");
                }
                let at = super::gap_width(usual, gap, true).unwrap();
                let (before, after) = (column(usual), column(with_gap(usual, gap, at + 20)));
                // A wide taskbar sets everything larger, its gaps too.
                let px = |width: u8| (f32::from(width) * size_scale(76, 1.)).round() as i32;
                assert_eq!(after.height - before.height, px(at + 20) - px(at));
                // Each gap still belongs to the readings beside it.
                for layout in [&before, &after] {
                    for pair in layout.spots.windows(2) {
                        assert_eq!(pair[0].rect[3], pair[1].rect[1]);
                    }
                }
            }
        }
    }

    #[test]
    fn a_unit_is_as_far_from_its_figure_as_set() {
        let groups = [
            keyed(single("CPU", "45%"), "cpu"),
            keyed(single("CPU", "62 °C"), "cpuTemperature"),
        ];
        for style in STYLES {
            for vertical in [false, true] {
                let ends = |width| {
                    let look = with_gap(look(style), Gap::Unit, width);
                    let layout = if vertical {
                        super::lay_out_column(&groups, 120, 1., look, &Even, None, 4096)
                    } else {
                        lay_out(&groups, 48, 1., look, &Even, None)
                    };
                    ["45", "62"].map(|figure| {
                        let at = layout
                            .runs
                            .iter()
                            .position(|run| run.text == figure)
                            .unwrap();
                        // Its unit is the one drawn beside it.
                        let unit = [at.wrapping_sub(1), at + 1]
                            .into_iter()
                            .filter_map(|at| layout.runs.get(at))
                            .find(|run| matches!(run.text.as_str(), "%" | "°C"))
                            .unwrap();
                        unit.x - layout.runs[at].x - 20
                    })
                };
                assert_eq!(ends(0), [0, 0], "{style:?}");
                let across = if vertical { 120 } else { 48 };
                let set = (6. * size_scale(across, 1.)).round() as i32;
                assert_eq!(ends(6), [set, set], "{style:?}");
            }
        }
    }

    #[test]
    fn readings_keep_to_the_side_chosen() {
        // Each column as wide as its widest value; the present ones narrower.
        let groups = [
            keyed(single("CPU", "5%"), "cpu"),
            keyed(single("RAM", "8%"), "memory"),
            keyed(rates("1 KB/s", "2 KB/s"), "disk"),
        ];
        for style in STYLES {
            for vertical in [false, true] {
                let extent = |align| {
                    let look = Look {
                        align,
                        ..look(style)
                    };
                    let layout = if vertical {
                        super::lay_out_column(&groups, 160, 1., look, &Even, None, 4096)
                    } else {
                        lay_out(&groups, 48, 1., look, &Even, None)
                    };
                    let value = layout.runs.iter().find(|run| run.text.starts_with('5'));
                    (value.unwrap().x, layout.width)
                };
                let [left, middle, right] = [Align::Left, Align::Center, Align::Right].map(&extent);
                assert_eq!([left.1, middle.1], [right.1; 2]);
                assert_eq!(extent(Align::Auto).1, right.1);
                if super::aligns(style, vertical) {
                    assert!(left.0 < middle.0 && middle.0 < right.0, "{style:?}");
                } else {
                    assert_eq!([left, middle], [right; 2], "{style:?}");
                }
            }
        }
    }

    #[test]
    fn what_stands_between_devices_lies_in_their_gap() {
        let groups = [
            keyed(single("CPU", "45%"), "cpu"),
            keyed(single("CPU", "62 °C"), "cpuTemperature"),
            keyed(single("RAM", "88%"), "memory"),
            keyed(rates("1.2 MB/s", "0 KB/s"), "disk"),
        ];
        for style in STYLES {
            for (separator, dot) in [(Separator::Line, false), (Separator::Dot, true)] {
                for width in [0, 2, 30] {
                    let look = Look {
                        separator,
                        ..with_gap(look(style), Gap::Groups, width)
                    };
                    let row = lay_out(&groups, 48, 1., look, &Even, None);
                    let column = super::lay_out_column(&groups, 76, 1., look, &Even, None, 4096);
                    for (layout, [from, to]) in [(&row, [0, 2]), (&column, [1, 3])] {
                        assert_eq!(layout.dividers.len(), 2, "{style:?}");
                        for divider in &layout.dividers {
                            assert_eq!(divider.dot, dot);
                            assert!(divider.rect[from] < divider.rect[to]);
                            // Clear of what lights up on either side.
                            for lit in &layout.lit {
                                assert!(
                                    lit.rect[to] <= divider.rect[from]
                                        || lit.rect[from] >= divider.rect[to],
                                    "{style:?} {lit:?} {divider:?}"
                                );
                            }
                        }
                    }
                    // Each stands in a seam, which nothing shown reaches into.
                    assert_eq!(row.seams.len(), 2, "{style:?}");
                    for (divider, [left, _, right, _]) in row.dividers.iter().zip(&row.seams) {
                        assert!(*left <= divider.rect[0] && divider.rect[2] <= *right);
                        // What lights up may reach a little into it.
                        let texts = row.runs.iter().map(|run| {
                            let width = Even.width(&run.text, run.size, run.value);
                            [run.x, run.x + width]
                        });
                        let tiles = row.tiles.iter().map(|tile| tile.rect);
                        let pills = row.pills.iter().map(|pill| pill.rect);
                        let boxes = tiles.chain(pills).map(|rect| [rect[0], rect[2]]);
                        for [from, to] in texts.chain(boxes) {
                            assert!(to <= *left || from >= *right, "{style:?} {from}–{to}");
                        }
                    }
                    // Cut short, those between the readings left go too.
                    let short = lay_out_within(&groups, 48, 1., look, &Even, None, row.width - 1);
                    assert!(short.dividers.len() < 2, "{style:?}");
                    assert_eq!(short.seams.len(), short.dividers.len(), "{style:?}");
                    for divider in &short.dividers {
                        assert!(divider.rect[2] < short.width);
                    }
                }
            }
        }
    }

    #[test]
    fn rate_units_keep_their_right_edges_while_the_peak_is_held() {
        use super::Reserve;
        use std::time::{Duration, Instant};
        let start = Instant::now();
        let edges = |layout: &Layout| {
            let mut edges = layout
                .runs
                .iter()
                .filter(|run| run.value && run.text.ends_with("/s"))
                .map(|run| (run.x + Even.width(&run.text, run.size, true), run.baseline))
                .collect::<Vec<_>>();
            edges.sort_unstable();
            edges
        };
        for style in [
            Style::Labels,
            Style::Graphs,
            Style::Capsules,
            Style::Figures,
            Style::Curves,
        ] {
            for scale in [1., 1.25, 1.5] {
                for density in Density::ALL {
                    let mut reserve = Reserve::default();
                    let mut at = |text, seconds| {
                        lay_out(
                            &[rates(text, "1 KB/s")],
                            (48. * scale) as i32,
                            scale,
                            Look {
                                density,
                                rows: 2,
                                ..look(style)
                            },
                            &Even,
                            Some((&mut reserve, start + Duration::from_secs(seconds))),
                        )
                    };
                    let peak = at("999.9 MB/s", 0);
                    let held = at("0 KB/s", 60);
                    let narrow = at("0 KB/s", 61);
                    let right = edges(&peak);
                    assert_eq!(right.len(), 2, "{style:?}");
                    assert_eq!(right, edges(&held), "{style:?}");
                    if style != Style::Capsules {
                        assert_eq!(right[0].0, right[1].0, "{style:?}");
                    }
                    if style != Style::Curves {
                        assert!(narrow.width < peak.width, "{style:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn changing_density_never_reuses_the_other_unit_gap() {
        use super::Reserve;
        use std::time::{Duration, Instant};
        let mut reserve = Reserve::default();
        let start = Instant::now();
        for (seconds, density, watts, rate) in [
            (0, Density::Standard, "95 W", "719.2 MB/s"),
            (1, Density::Compact, "0 W", "0 KB/s"),
            (2, Density::Compact, "357 W", "1023.99 GB/s"),
            (64, Density::Compact, "19 W", "129.7 MB/s"),
            (65, Density::Standard, "19 W", "0 KB/s"),
        ] {
            let mut power = keyed(single("CPU", watts), "cpuPower");
            power.cells[0].widest = "888 W".into();
            let mut pair = keyed(rates(rate, "0 KB/s"), "disk");
            for cell in &mut pair.cells {
                cell.widest = "1023.99 MB/s".into();
            }
            let groups = [power, pair];
            let look = Look {
                density,
                ..look(Style::Labels)
            };
            let now = start + Duration::from_secs(seconds);
            let live = lay_out(&groups, 48, 1., look, &Even, Some((&mut reserve, now)));
            let (inner, spacing, margins) = if density == Density::Compact {
                (1, 0, 3)
            } else {
                (2, 1, 7)
            };
            let power_slot = 30 + inner + watts.replace(' ', "").len() as i32 * 10 + spacing;
            let rate_chars = if seconds == 2 {
                8
            } else {
                rate.replace(' ', "").len() as i32
            };
            let rate_slot = 10 + inner + rate_chars * 10 + spacing;
            assert_eq!(live.width, power_slot + rate_slot + margins);
        }
    }

    #[test]
    fn live_readings_keep_hit_targets_and_overflow_until_the_peak_expires() {
        use super::Reserve;
        use std::time::{Duration, Instant};

        let readings = |cpu, down, up| {
            vec![
                keyed(single("CPU", cpu), "cpu"),
                keyed(rates(down, up), "disk"),
                keyed(single("RAM", cpu), "memory"),
                keyed(rates(up, down), "network"),
            ]
        };
        let idle = readings("1%", "0 KB/s", "0 KB/s");
        let busy = readings("100%", "999.9 MB/s", "1.23 GB/s");
        let missing = readings("9%", "—", "—");
        let marks = |layout: &Layout| {
            layout
                .runs
                .iter()
                .filter(|run| matches!(run.text.as_str(), "↓" | "↑" | "CPU" | "RAM"))
                .map(|run| (run.x, run.baseline))
                .collect::<Vec<_>>()
        };
        for style in [
            Style::Labels,
            Style::Graphs,
            Style::Curves,
            Style::Capsules,
            Style::Figures,
        ] {
            for (rows, density) in [
                (1, Density::Standard),
                (2, Density::Standard),
                (1, Density::Compact),
                (2, Density::Compact),
                (2, Density::Loose),
            ] {
                let look = Look {
                    rows,
                    density,
                    ..look(style)
                };
                let full = lay_out(&busy, 48, 1., look, &Even, None);
                for room in [full.width, full.width - 1] {
                    let mut reserve = Reserve::default();
                    let start = Instant::now();
                    let fresh = |sample: &[Group]| {
                        lay_out_within(
                            sample,
                            48,
                            1.,
                            look,
                            &Even,
                            Some((&mut Reserve::default(), start)),
                            room,
                        )
                    };
                    let low = fresh(&idle);
                    let peak = fresh(&busy);
                    if room == full.width && style != Style::Curves {
                        assert!(low.width < peak.width);
                    }
                    for (seconds, sample) in [(0, &idle), (1, &busy), (2, &missing), (62, &idle)] {
                        let now = start + Duration::from_secs(seconds);
                        let live = lay_out_within(
                            sample,
                            48,
                            1.,
                            look,
                            &Even,
                            Some((&mut reserve, now)),
                            room,
                        );
                        let expected = if seconds == 1 || seconds == 2 {
                            &peak
                        } else {
                            &low
                        };
                        assert_eq!(live.width, expected.width, "{style:?} {rows} {room}");
                        assert_eq!(live.cut, expected.cut);
                        assert_eq!(live.more, expected.more);
                        assert_eq!(live.spots, expected.spots);
                        assert_eq!(live.lit, expected.lit);
                        assert_eq!(marks(&live), marks(expected));
                    }
                }
            }
        }
    }

    #[test]
    fn a_reading_keeps_its_own_room_when_another_takes_its_place() {
        use super::Reserve;
        use std::time::{Duration, Instant};
        let reading = |key: &str, value: &str| {
            let mut group = single("RAM", value);
            group.cells[0].key = key.into();
            group
        };
        let (share, used) = (reading("memory", "73%"), reading("memoryUsed", "23.3 GB"));
        let start = Instant::now();
        let later = start + Duration::from_secs(1);
        for style in [Style::Figures, Style::Capsules, Style::Labels] {
            // The amount in use alone, then its share added before it: the
            // share, where the amount was, keeps only its own room.
            let mut reserve = Reserve::default();
            lay_out(
                std::slice::from_ref(&used),
                48,
                1.,
                look(style),
                &Even,
                Some((&mut reserve, start)),
            );
            let both = [share.clone(), used.clone()];
            let after = lay_out(
                &both,
                48,
                1.,
                look(style),
                &Even,
                Some((&mut reserve, later)),
            );
            let fresh = lay_out(
                &both,
                48,
                1.,
                look(style),
                &Even,
                Some((&mut Reserve::default(), later)),
            );
            assert_eq!(after.width, fresh.width, "{style:?}");
        }
    }

    #[test]
    fn values_written_another_way_drop_the_room_of_the_old_writing() {
        use super::Reserve;
        use std::time::{Duration, Instant};
        let rate = |value: &str, widest: &str| {
            let mut group = single("↓", value);
            group.cells[0].key = "network".into();
            group.cells[0].widest = widest.into();
            group
        };
        let plain = [rate("12.4 MB/s", "999.9 MB/s")];
        let brief = [rate("12M", "999M")];
        let start = Instant::now();
        let later = start + Duration::from_secs(1);
        for style in [Style::Figures, Style::Capsules, Style::Labels] {
            // Rates written briefly a second after plain ones take the room
            // of the brief at once, not of the plain for a minute.
            let mut reserve = Reserve::default();
            let at = |reserve: &mut Reserve, now: Instant, groups: &[Group]| {
                lay_out(groups, 48, 1., look(style), &Even, Some((reserve, now))).width
            };
            let wide = at(&mut reserve, start, &plain);
            let after = at(&mut reserve, later, &brief);
            assert!(after < wide, "{style:?}");
            assert_eq!(
                after,
                at(&mut Reserve::default(), later, &brief),
                "{style:?}"
            );
            // The plain writing's widths are dropped a minute after it last
            // showed, not kept until the text size changes.
            at(&mut reserve, start + Duration::from_secs(62), &brief);
            assert_eq!(reserve.widths.len(), 1, "{style:?}");
        }
    }

    #[test]
    fn capsules_keep_the_peak_for_a_minute_and_drop_it_on_a_font_change() {
        use super::Reserve;
        use std::time::{Duration, Instant};
        let mut reserve = Reserve::default();
        let start = Instant::now();
        let mut width = |value: &str, seconds: u64| {
            let layout = lay_out(
                &[single("CPU", value)],
                48,
                1.,
                look(Style::Capsules),
                &Even,
                Some((&mut reserve, start + Duration::from_secs(seconds))),
            );
            layout.pills[0].rect[2] - layout.pills[0].rect[0]
        };
        let narrow = width("1%", 0);
        assert_eq!(narrow, 74);
        assert_eq!(width("100%", 1), narrow + 20);
        assert_eq!(width("100%", 5), narrow + 20);
        assert_eq!(width("1%", 30), narrow + 20);
        assert_eq!(width("1%", 65), narrow + 20);
        assert_eq!(width("1%", 66), narrow);
        // Changing the text size drops widths measured for the old size at
        // once rather than holding them for a minute.
        lay_out(
            &[single("CPU", "100%")],
            48,
            1.,
            Look {
                size: TaskbarSize::Large,
                ..look(Style::Capsules)
            },
            &Even,
            Some((&mut reserve, start + Duration::from_secs(70))),
        );
        let small = lay_out(
            &[single("CPU", "1%")],
            48,
            1.,
            Look {
                size: TaskbarSize::Small,
                ..look(Style::Capsules)
            },
            &Even,
            Some((&mut reserve, start + Duration::from_secs(71))),
        );
        let fresh_small = lay_out(
            &[single("CPU", "1%")],
            48,
            1.,
            Look {
                size: TaskbarSize::Small,
                ..look(Style::Capsules)
            },
            &Even,
            Some((&mut Reserve::default(), start + Duration::from_secs(71))),
        );
        assert_eq!(small.width, fresh_small.width);
    }

    #[test]
    fn capsules_remeasure_widths_when_their_value_size_changes_with_height() {
        use super::Reserve;
        use std::time::Instant;
        // Even ignores size; count each character at its drawn size so the
        // 33 -> 32 px change of the capsule's value size is visible in widths.
        struct Proportional;
        impl Fonts for Proportional {
            fn width(&self, text: &str, size: i32, _value: bool) -> i32 {
                text.chars().count() as i32 * size
            }
            fn cap(&self, size: i32) -> f32 {
                Even.cap(size)
            }
        }
        let now = Instant::now();
        let mut reserve = Reserve::default();
        let at = |height: i32, reserve: &mut Reserve| {
            lay_out(
                &[single("CPU", "74%")],
                height,
                1.,
                look(Style::Capsules),
                &Proportional,
                Some((reserve, now)),
            )
        };
        let taller = at(33, &mut reserve);
        assert!(!reserve.widths.is_empty());
        let shorter = at(32, &mut reserve);
        let fresh = at(32, &mut Reserve::default());
        // font_size(scale) stays 10 from 33 to 32 px, while the capsule's
        // 14 px value shrinks from 10 to 9 px: widths kept from the taller
        // bar would be too wide and could hide a reading that now fits.
        assert_eq!(taller.font, shorter.font);
        assert!(taller.width > fresh.width);
        assert_eq!(shorter.width, fresh.width);
    }

    #[test]
    fn units_part_from_their_figures() {
        assert_eq!(split("12.4 MB/s"), ("12.4", " MB/s"));
        assert_eq!(split("40% TDP"), ("40", "% TDP"));
        assert_eq!(split("—"), ("—", ""));
        // An uptime stays whole.
        assert_eq!(split("5 d 14 h"), ("5 d 14 h", ""));
    }
}
