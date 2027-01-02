//! The page's state: the window on screen and how it follows the clock, the
//! lanes, the cursor and selection, drags in progress, and the data at hand.
use super::readings::{Channel, Reading};
use super::series::{DAY, HOUR, MINUTE, Points, SECOND, min_span};
use super::transition::{Crossfade, OverlayFade, Reveal, ease_in_out, fade_in};
use crate::frontend::held::{GivenPoints, Heard};
use crate::frontend::theme::ease_out as ease;
use argus_core::history::{HistoryFrame, HistoryTable};
use argus_core::watch::WatchView;
use argus_view_logic::history_presets;
use gpui_kit::gpui::{Bounds, Pixels, Point};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

/// Direct input (wheel, keys) and layout changes (ranges, lanes) ease over these.
pub(super) const FAST: Duration = Duration::from_millis(167);
pub(super) const SLOW: Duration = Duration::from_millis(250);
/// How many answers for other windows are kept (`HistoryState::stash`).
const STASHED: usize = 4;
/// The narrowest a lane can be dragged, its title included.
pub(super) const MIN_LANE: f32 = 46.;
/// The lanes as a list arranged by dragging (`reorder`), each by its id.
pub(super) const LANES: &str = "history-lanes";

/// Whose readings the page draws: the system's recorded history, or one run
/// of an observed program (`watch_points`). Each has a state of its own; the
/// one not shown waits in `Desktop::history_parked`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::frontend) enum Source {
    #[default]
    System,
    Watch,
}

impl Source {
    /// Both, in the order the page's control offers them.
    pub(in crate::frontend) const ALL: [Source; 2] = [Source::System, Source::Watch];

    /// The name test controls and the page's control know the source by.
    pub(in crate::frontend) const fn as_str(self) -> &'static str {
        match self {
            Source::System => "system",
            Source::Watch => "watch",
        }
    }

    /// The source of that name: the system's history for any other.
    pub(in crate::frontend) fn named(name: &str) -> Source {
        Source::ALL
            .into_iter()
            .find(|source| source.as_str() == name)
            .unwrap_or_default()
    }

    /// Where this source keeps preference `name` ("range", "lanes", "band",
    /// "split"): the system history's keys as they always were, the
    /// observation's under `watch.`.
    pub(super) fn pref(self, name: &str) -> String {
        match (self, name) {
            (Source::System, "range") => "historyRange".into(),
            (Source::System, name) => format!("history.{name}"),
            (Source::Watch, name) => format!("watch.{name}"),
        }
    }
}

/// The observed run the page draws, and when it ran: from its first record to
/// its last, or on to the present while it runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct WatchRun {
    pub(super) pid: u32,
    pub(super) created: i64,
    pub(super) first: i64,
    pub(super) last: i64,
    pub(super) live: bool,
}

/// A preset range in the range menu, or one picked by its ends.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Range {
    /// The last so long, following the clock.
    Last(i64),
    /// Everything recorded, following the clock.
    All,
    Today,
    /// A start chosen in the picker, with the end following the clock.
    Since(i64),
    /// Fixed ends, picked in the range picker.
    Fixed(i64, i64),
}

/// The ranges a saved preference names: the drop-down's, and those it
/// offered before (kept for preferences saved then, and named as they were
/// when "Custom…" picks as long a range).
pub(super) const PRESETS: [(&str, i64); 8] = [
    ("5m", 5 * MINUTE),
    ("1h", HOUR),
    ("3h", 3 * HOUR),
    ("6h", 6 * HOUR),
    ("1d", DAY),
    ("3d", 3 * DAY),
    ("7d", 7 * DAY),
    ("30d", 30 * DAY),
];

impl Range {
    /// The saved preference (`historyRange`).
    pub(super) fn parse(saved: &str) -> Self {
        if saved == "all" {
            return Self::All;
        }
        PRESETS
            .iter()
            .find(|(id, _)| *id == saved)
            .map_or(Self::Last(5 * MINUTE), |(_, length)| Self::Last(*length))
    }
    pub(super) fn id(self) -> Option<&'static str> {
        match self {
            Self::Last(length) => PRESETS
                .iter()
                .find(|(_, l)| *l == length)
                .map(|(id, _)| *id),
            Self::All => Some("all"),
            Self::Today | Self::Since(_) | Self::Fixed(..) => None,
        }
    }

    fn start(self, end: i64, first: Option<i64>) -> FollowStart {
        let (from, minimum) = match self {
            Self::Last(span) => return FollowStart::Last(span),
            Self::All => match first {
                Some(first) => (first, 5 * MINUTE),
                None => return FollowStart::Last(DAY),
            },
            Self::Today => (super::picker::day_start(end), SECOND),
            Self::Since(from) | Self::Fixed(from, _) => (from, SECOND),
        };
        if from <= end - minimum {
            FollowStart::At(from)
        } else {
            FollowStart::Last(minimum)
        }
    }
}

/// A following window either keeps its duration or grows from a timestamp.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum FollowStart {
    At(i64),
    Last(i64),
}

impl FollowStart {
    fn time(self, end: i64) -> i64 {
        match self {
            Self::At(from) => from,
            Self::Last(span) => end - span,
        }
    }

    pub(super) fn at(self, end: f64) -> f64 {
        match self {
            Self::At(from) => from as f64,
            Self::Last(span) => end - span as f64,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct FlowWindow {
    pub(super) start: FollowStart,
    pub(super) sample_end: f64,
}

impl FlowWindow {
    /// The texture is built at the sampling cadence and fitted to the
    /// displayed window between samples.
    pub(super) fn raster(self) -> (f64, Option<f64>) {
        let from = self.start.at(self.sample_end);
        (from, Some((self.sample_end - from).max(1.)))
    }

    /// Rasterize the incoming range once per sample. Its position and scale
    /// still follow the interpolated window on every frame. Stay within
    /// the strip's overscan even if the sampling clock has fallen behind.
    pub(super) fn incoming((from, to): (i64, i64), sample: Option<i64>) -> (f64, Option<f64>) {
        let span = (to - from).max(1);
        let end = sample
            .filter(|t| t.abs_diff(to) <= (span / 16) as u64)
            .unwrap_or(to);
        Self {
            start: FollowStart::Last(span),
            sample_end: end as f64,
        }
        .raster()
    }
}

/// What the process table lists: one moment's processes, or a range's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum TableMode {
    Moment,
    Range,
}

#[derive(Clone, Debug)]
pub(super) struct Lane {
    pub(super) id: u64,
    pub(super) reading: String,
    /// A second reading on the right axis.
    pub(super) overlay: Option<String>,
    /// Share of the lanes' height, and the share drawn while it changes.
    pub(super) weight: f32,
    pub(super) shown: f32,
    from: f32,
    started: Option<Instant>,
    pub(super) removing: bool,
}

impl Lane {
    fn new(id: u64, reading: String, overlay: Option<String>, weight: f32) -> Self {
        Self {
            id,
            reading,
            overlay,
            weight,
            shown: weight,
            from: weight,
            started: None,
            removing: false,
        }
    }
    /// How much of it is there, 0 to 1, while it comes or goes.
    pub(super) fn presence(&self) -> f32 {
        let full = if self.removing {
            self.from
        } else {
            self.weight
        };
        if full <= 0. {
            0.
        } else {
            (self.shown / full).clamp(0., 1.)
        }
    }
}

/// Where the pointer is over the lanes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Hover {
    /// Window coordinates.
    pub(super) position: Point<Pixels>,
    pub(super) lane: u64,
    /// The time under the pointer.
    pub(super) at: i64,
}

/// Where a dragged reading or lane lands.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Drop {
    /// Onto a lane's plot: overlaid on the right axis.
    Overlay(u64),
    /// Between lanes, or below the last: a new lane at this index.
    Insert(usize),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Brush {
    Start,
    End,
    Move { grab: i64 },
}

#[derive(Clone, Debug)]
pub(super) enum Drag {
    /// Selecting a range on the lanes, from `start` (both are times).
    Select { start: i64, moved: bool, x: f32 },
    /// A divider between lanes `index` and `index + 1`.
    Divider {
        index: usize,
        y: f32,
        weights: (f32, f32),
        height: f32,
    },
    /// The splitter between the chart and the table.
    Split { y: f32, split: f32, height: f32 },
    /// The navigator's window, over the range as it was when the drag began.
    Brush { mode: Brush, extent: (i64, i64) },
    /// A reading from the tabs or the list (`dropping`), with the lanes as
    /// they were once it has left its place.
    Reading {
        id: String,
        start: Point<Pixels>,
        at: Point<Pixels>,
        target: Option<Drop>,
        before: Option<Rc<super::dropping::Before>>,
    },
    /// A lane by its grip (`lanes_order` has where it is).
    Lane {
        id: u64,
        start: Point<Pixels>,
        moved: bool,
    },
    /// A preset's tab, among those of its kind (`presets::Strip`).
    Preset {
        id: String,
        start: Point<Pixels>,
        moved: bool,
    },
}

/// Where things were laid out in the last frame, for the pointer.
#[derive(Clone, Debug, Default)]
pub(super) struct Geometry {
    /// The lanes' area: headers, plots and dividers.
    pub(super) area: Bounds<Pixels>,
    /// Each lane: its id, its whole box, its plot.
    pub(super) lanes: Vec<(u64, Bounds<Pixels>, Bounds<Pixels>)>,
    /// The navigator's track.
    pub(super) track: Bounds<Pixels>,
    /// The chart card and the page's content, for the splitter.
    pub(super) content: Bounds<Pixels>,
    /// The table card's head (title, notice) and foot, as tall as they
    /// wrapped: the card keeps room for them and three rows.
    pub(super) table_head: Pixels,
    pub(super) table_foot: Pixels,
}

impl Geometry {
    /// The plot's left edge and width, the same for every lane.
    pub(super) fn plot_x(&self) -> Option<(f32, f32)> {
        let (_, _, plot) = self.lanes.first()?;
        Some((f32::from(plot.left()), f32::from(plot.size.width).max(1.)))
    }
}

/// A curve moved with the clock between draws: the plot as the chart card
/// drew it, and where it was laid out (written when it prepaints).
pub(super) struct Glide {
    pub(super) plot: crate::frontend::charts::TimePlot,
    pub(super) bounds: Rc<std::cell::Cell<Bounds<Pixels>>>,
    pub(super) start: FollowStart,
}

/// While the window glides with the clock in the fluid and balanced chart
/// modes: the curves the chart card drew, when it drew them, and how long
/// the window takes to move a step. The curves' textures move on every
/// frame; the labels, gaps and marks the card lays out move a step at a
/// time, when the card is drawn again.
pub(super) struct Gliding {
    pub(super) plots: Vec<Glide>,
    /// When the window ended at `end`: when the card was drawn, or when the
    /// page's slide it was drawn during ends.
    pub(super) drawn: Instant,
    pub(super) end: f64,
    pub(super) step: Duration,
}

impl Gliding {
    /// Where the window ends at `now` while the textures alone move; none
    /// once it has moved a step and the card is to be drawn again.
    pub(super) fn end_at(&self, now: Instant) -> Option<f64> {
        let elapsed = now.saturating_duration_since(self.drawn);
        (elapsed < self.step).then_some(self.end + elapsed.as_secs_f64() * 1000.)
    }
}

/// The displayed window moving towards the target.
#[derive(Clone, Copy, Debug)]
struct Tween {
    from: (f64, f64),
    started: Instant,
    duration: Duration,
    /// Waiting for a new range's points (`HOLD` at most): the window stays
    /// where it was until they land, and then eases there with them.
    held: bool,
    /// Easing in as well as out: a range switch, whose zoom starts and ends
    /// gently (the curves' textures keep up with it), where direct input
    /// answers at once.
    smooth: bool,
    /// The navigator's range when the change began.
    extent_from: (f64, f64),
}

pub(in crate::frontend) struct HistoryState {
    /// Whose readings these are.
    pub(super) source: Source,
    /// The observed run drawn (`Source::Watch`), once the observation is read.
    pub(super) run: Option<WatchRun>,
    /// Following the newest readings: the window's end stays on the clock.
    pub(super) follow: bool,
    pub(super) range: Range,
    /// The navigator's range; while following it ends at the clock.
    pub(super) extent: (i64, i64),
    /// The window asked for, and the one drawn while it eases there.
    pub(super) view: (i64, i64),
    shown: (f64, f64),
    /// The navigator's range as drawn: easing with the window from the range
    /// before a switch to the new one.
    extent_shown: (f64, f64),
    /// A range switch cross-fading the curves, while it does.
    pub(super) fading: Option<Crossfade>,
    /// Keep drawing ticks separately across a burst of range switches.
    pub(super) separate_ticks_until: Option<Instant>,
    /// Counts range switches: the curves of each switch are plots of their
    /// own (their textures cached apart), so that those of the window before
    /// it keep theirs while they fade out.
    pub(super) generation: u64,
    tween: Option<Tween>,
    pub(super) lanes: Vec<Lane>,
    /// The lane the observation's tabs change the reading of. The system's
    /// history has none: its tabs are whole layouts (`presets`).
    pub(super) active: u64,
    next_lane: u64,
    /// The layouts the lanes are of (`Source::System`).
    pub(super) presets: super::presets::PresetState,
    pub(super) pin: Option<i64>,
    /// The lane the moment was pinned in: its line and mark are drawn there.
    pub(super) pin_lane: Option<u64>,
    /// Each lane's overlay as last drawn, and those coming in or going.
    pub(super) overlays_seen: std::collections::HashMap<u64, Option<String>>,
    pub(super) overlay_fades: std::collections::HashMap<u64, OverlayFade>,
    pub(super) selection: Option<(i64, i64)>,
    pub(super) mode: TableMode,
    pub(super) hover: Option<Hover>,
    pub(super) band: bool,
    /// The chart card's share of the page's height.
    pub(super) split: f32,
    pub(super) drag: Option<Drag>,
    pub(super) geometry: Rc<RefCell<Geometry>>,
    /// What was recorded, and the readings that makes.
    pub(super) channels: Vec<Channel>,
    pub(super) readings: Vec<Reading>,
    /// The points of the window on screen (and some way either side).
    pub(super) points: Option<Rc<Points>>,
    /// The navigator's overview of the whole range.
    pub(super) overview: Option<Rc<Points>>,
    /// The points an answer for another window replaced: drawn with the new
    /// ones (`Points::spliced`) while the window eases from the one to the
    /// other.
    pub(super) previous: Option<Rc<Points>>,
    /// Answers for other windows, newest first: the ranges switched away
    /// from, and those the range's drop-down read ahead. Taken up again when
    /// a window they cover is asked for.
    pub(super) stash: Vec<Rc<Points>>,
    pub(super) prepare_range: Option<gpui_kit::gpui::Task<()>>,
    /// The wait for a held window's points: since when, and the timer that
    /// ends it (`HOLD`).
    pub(super) hold_wait: Option<(Instant, gpui_kit::gpui::Task<()>)>,
    /// Where the curves end while following a range in buckets (`reveal_to`),
    /// and whether that moved in the last draw.
    pub(super) reveal: Reveal,
    pub(super) reveal_moving: bool,
    /// Each lane's axes easing to new ranges, by lane.
    pub(super) axes: std::collections::HashMap<u64, super::axes::AxisEase>,
    /// Whether an axis was easing in the last draw.
    pub(super) axes_moving: bool,
    /// The page came into view and is yet to be drawn with the
    /// readings asked for then. Until it is, axes, overlays and the newest
    /// bucket go straight to where they belong: what they would ease from is
    /// left over from when the page was last shown, or from no readings.
    pub(super) arriving: bool,
    /// The table's processes: of a moment (`history_frame`; nothing when no
    /// frame is recorded there), or of a range (`history_table`).
    pub(super) frame: Heard<Rc<HistoryFrame>>,
    pub(super) table: Option<Rc<HistoryTable>>,
    /// The earliest record, for "All".
    pub(super) first: Option<i64>,
    /// A short note over the lanes ("Back to the latest"), and when it shows until.
    pub(super) toast: Option<(String, Instant)>,
    /// The range picker, while it is open.
    pub(super) picker: Option<super::picker::Picker>,
    /// The reading chooser, while it is open.
    pub(super) chooser: Option<super::chooser::Chooser>,
    /// While the window glides with the clock: where the curves' textures
    /// start (lanes, navigator), the window drawn when the newest reading came
    /// in; the window on screen is a little ahead and moves them.
    pub(super) flow_windows: Option<(FlowWindow, FlowWindow)>,
    /// The curves the chart card draws, collected while it renders.
    pub(super) glides: Vec<Glide>,
    /// While the curves glide frame by frame.
    pub(super) gliding: Option<Gliding>,
    /// Timestamp of the last balanced-mode glide step so multi-vblank waits
    /// stay paced when other events wake the window early.
    pub(super) last_glide_at: Option<Instant>,
    /// What the range pill says for a range picked by name (today, yesterday,
    /// custom ends), a locale key; none for the drop-down's ranges.
    pub(super) range_name: Option<&'static str>,
    /// Restored from the preferences once.
    pub(super) restored: bool,
    /// Theme and language the readings' names and colours were made for.
    pub(super) catalogue_key: (bool, argus_core::i18n::Revision),
    /// The sampler shares each adapter's immutable info across snapshots.
    pub(super) catalogue_gpus: Vec<std::sync::Arc<argus_core::hardware::GpuInfo>>,
    pub(super) catalogue_npus: Vec<String>,
    /// Whether there was a battery, and the disk with Windows on it, when the
    /// built-in presets were made; none before the first sample.
    pub(super) catalogue_devices: Option<(bool, Option<String>)>,
    /// When each query was last sent, and what the table's answer is for.
    pub(super) channels_asked: Option<Instant>,
    pub(super) range_asked: Option<Instant>,
    pub(super) points_asked: Option<Instant>,
    /// The window's points were wanted while a query was on its way.
    pub(super) points_again: bool,
    pub(super) overview_asked: Option<Instant>,
    pub(super) frame_at: Option<i64>,
    /// Table rows expanded to their instances, by name.
    pub(super) expanded: std::collections::HashSet<String>,
    /// What each process name is, for the table's categories, and the
    /// categories folded (`history.foldedSections`).
    pub(super) kinds: Kinds,
    pub(super) folded: std::collections::HashSet<String>,
    /// A lane dragged by its grip, and the lanes gliding aside (`LANES`).
    pub(super) lanes_order: crate::frontend::reorder::Reorder,
    /// The lanes that do not fit the card scroll there.
    pub(super) lanes_scroll: gpui_kit::gpui::ScrollHandle,
    /// Scroll handle of the virtualized history process table.
    pub(super) table_scroll: gpui_kit::gpui::UniformListScrollHandle,
    /// Memoized grouped/sorted rows of the history process table.
    pub(super) table_cache: Option<super::table::CachedHistoryTable>,
    /// The fixture's points that `points` were last made from.
    pub(super) fixture_points: Option<Rc<GivenPoints>>,
    /// The observation a fixture's `points` were last made from.
    pub(super) fixture_watch: Heard<WatchView>,
    /// The table's selected row (name, or name and PID).
    pub(super) selected: Option<String>,
    /// The process table's keyboard focus, made with its first drawing: while
    /// it holds the focus, the selected row is the node assistive technology
    /// follows.
    pub(super) table_focus: Option<gpui_kit::gpui::FocusHandle>,
    /// The processes the tooltip ranks, for the point (start, span) they were asked for.
    pub(super) tip: Option<((i64, i64), super::tip::TipAnswer)>,
    pub(super) tip_for: Option<(i64, i64)>,
    tip_kind: super::tip::TipList,
    /// Distinguishes different process lists requested at the same time.
    pub(super) tip_generation: u64,
    /// Each process's trend over the window, for the table in moment mode.
    pub(super) trends: Option<(RangeAsked, Rc<HistoryTable>)>,
    /// Just the other live window during a back-and-forth range switch.
    pub(super) previous_trends: Option<(RangeAsked, Rc<HistoryTable>)>,
    /// The process drawn on the lanes as a dashed curve, by name, and its
    /// readings over the window by trend key.
    pub(super) curve: Option<String>,
    pub(super) curves: std::collections::HashMap<&'static str, Trends>,
    /// The last range wanted for each answer key, including a change made during a read.
    pub(super) ranges_asked:
        std::collections::HashMap<crate::frontend::answers::Answer, RangeAsked>,
}

#[derive(Clone, Copy)]
pub(super) struct RangeAsked {
    pub(super) range: (i64, i64),
    pub(super) trend: &'static str,
    pub(super) following: Option<FollowStart>,
    pub(super) at: Instant,
}

/// A range table with the window it was asked for, which the answer does
/// not name: each process's trend spreads evenly across it.
pub(super) struct Trends {
    pub(super) from: i64,
    pub(super) to: i64,
    pub(super) table: Rc<HistoryTable>,
}

/// The process page's categories, which the table takes when sorted by name.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Section {
    Apps,
    Background,
    Windows,
}

impl Section {
    pub(super) const ALL: [Section; 3] = [Section::Apps, Section::Background, Section::Windows];

    pub(super) fn key(self) -> &'static str {
        match self {
            Section::Apps => "apps",
            Section::Background => "background",
            Section::Windows => "windows",
        }
    }

    /// The category of running instances, as the process page decides it
    /// (`model::SectionKind::of`): an app when one is, Windows' when all
    /// are ones Task Manager lists as Windows'.
    pub(super) fn of(app: bool, windows: bool) -> Self {
        if app {
            Section::Apps
        } else if windows {
            Section::Windows
        } else {
            Section::Background
        }
    }
}

/// What the process names seen running are, so that the table sorts records
/// into the process page's categories, which they do not keep: names that
/// owned a taskbar window at some point, and names whose running instances
/// were all Windows' own when last seen. Learned from the samples and kept
/// in the preferences (`history.kinds`), so that programs no longer running
/// sort the same; a name never seen counts as a background process.
///
/// What the marks after a name say of its program (`name_marks`) is kept the
/// same way, as it was when last seen.
#[derive(Default)]
pub(super) struct Kinds {
    apps: std::collections::HashSet<String>,
    windows: std::collections::HashSet<String>,
    x86: std::collections::HashSet<String>,
    /// Their signature did not verify.
    invalid: std::collections::HashSet<String>,
    /// They were not signed.
    unsigned: std::collections::HashSet<String>,
    pub(super) loaded: bool,
    pub(super) version: u64,
}

/// What the running instances of a name tell of its program: whether any is
/// so, None when that was not read of one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Told {
    pub x86: Option<bool>,
    pub invalid: Option<bool>,
    pub unsigned: Option<bool>,
}

impl Told {
    pub(super) fn add(&mut self, process: &argus_core::ProcessRow) {
        use argus_core::signatures::State;
        use argus_view_logic::name_marks;
        let any = |told: &mut Option<bool>, now: bool| *told = Some(*told == Some(true) || now);
        if process.facts.architecture.is_some() {
            any(&mut self.x86, name_marks::x86(process));
        }
        if process
            .signature
            .as_deref()
            .is_some_and(|signature| signature.state != State::Unknown)
        {
            any(&mut self.invalid, name_marks::invalid(process));
            any(&mut self.unsigned, name_marks::unsigned(process));
        }
    }
}

/// The marks of a name as last seen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Marked {
    pub x86: bool,
    pub invalid: bool,
    pub unsigned: bool,
}

impl Kinds {
    /// The most names kept of each kind.
    const MOST: usize = 2000;

    pub(super) fn from_saved(saved: &Value) -> Self {
        let names = |key: &str| {
            saved[key]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .take(Self::MOST)
                .map(str::to_lowercase)
                .collect()
        };
        Self {
            apps: names("apps"),
            windows: names("windows"),
            x86: names("x86"),
            invalid: names("invalid"),
            unsigned: names("unsigned"),
            loaded: true,
            version: 1,
        }
    }

    pub(super) fn saved(&self) -> Value {
        let sorted = |set: &std::collections::HashSet<String>| {
            let mut names = set.iter().cloned().collect::<Vec<_>>();
            names.sort();
            names
        };
        json!({
            "apps": sorted(&self.apps),
            "windows": sorted(&self.windows),
            "x86": sorted(&self.x86),
            "invalid": sorted(&self.invalid),
            "unsigned": sorted(&self.unsigned),
        })
    }

    fn folded_name(name: &str) -> std::borrow::Cow<'_, str> {
        if name.is_ascii() && !name.bytes().any(|b| b.is_ascii_uppercase()) {
            std::borrow::Cow::Borrowed(name)
        } else {
            std::borrow::Cow::Owned(name.to_lowercase())
        }
    }

    /// Notes what the instances of `name` running now are. True when that
    /// changed what the name is.
    pub(super) fn note(&mut self, name: &str, app: bool, windows: bool) -> bool {
        let name = Self::folded_name(name);
        let mut changed = false;
        if app && !self.apps.contains(name.as_ref()) && self.apps.len() < Self::MOST {
            self.apps.insert(name.clone().into_owned());
            changed = true;
        }
        if windows {
            if !self.windows.contains(name.as_ref()) && self.windows.len() < Self::MOST {
                self.windows.insert(name.into_owned());
                changed = true;
            }
        } else {
            changed |= self.windows.remove(name.as_ref());
        }
        if changed {
            self.version = self.version.wrapping_add(1);
        }
        changed
    }

    pub(super) fn section(&self, name: &str) -> Section {
        let name = Self::folded_name(name);
        Section::of(
            self.apps.contains(name.as_ref()),
            self.windows.contains(name.as_ref()),
        )
    }

    /// Notes what the instances of `name` running now tell of its program;
    /// what was read of none of them stays as noted before. True when that
    /// changed what the name is.
    pub(super) fn note_marks(&mut self, name: &str, told: Told) -> bool {
        let name = Self::folded_name(name);
        let mut changed = false;
        for (names, told) in [
            (&mut self.x86, told.x86),
            (&mut self.invalid, told.invalid),
            (&mut self.unsigned, told.unsigned),
        ] {
            changed |= match told {
                None => false,
                Some(true) => {
                    !names.contains(name.as_ref())
                        && names.len() < Self::MOST
                        && names.insert(name.clone().into_owned())
                }
                Some(false) => names.remove(name.as_ref()),
            };
        }
        if changed {
            self.version = self.version.wrapping_add(1);
        }
        changed
    }

    /// What the marks after `name` say of it, as last seen.
    pub(super) fn marked(&self, name: &str) -> Marked {
        let name = Self::folded_name(name);
        Marked {
            x86: self.x86.contains(name.as_ref()),
            invalid: self.invalid.contains(name.as_ref()),
            unsigned: self.unsigned.contains(name.as_ref()),
        }
    }

    pub(super) fn clear(&mut self) {
        self.apps.clear();
        self.windows.clear();
        self.x86.clear();
        self.invalid.clear();
        self.unsigned.clear();
        self.version = self.version.wrapping_add(1);
    }
}

impl HistoryState {
    pub(super) fn keep_trends(&mut self, table: Rc<HistoryTable>, visible: bool) {
        use crate::frontend::answers::Answer;
        let Some(&asked) = self.ranges_asked.get(&Answer::HistoryTrends) else {
            return;
        };
        let old = self.trends.replace((asked, table));
        if !visible || asked.following.is_none() {
            self.previous_trends = None;
        } else if let Some((prior, table)) = old
            && prior.following.is_some()
            && prior.following != asked.following
        {
            self.previous_trends = Some((prior, table));
        }
    }

    pub(in crate::frontend) fn retained(&self) -> [argus_core::diagnostics::memory::Estimate; 2] {
        use argus_core::diagnostics::memory::Estimate;
        let mut series = Estimate::default();
        for p in self
            .points
            .iter()
            .chain(&self.overview)
            .chain(&self.stash)
            .chain(
                self.previous
                    .iter()
                    .filter(|old| !self.stash.iter().any(|kept| Rc::ptr_eq(old, kept))),
            )
        {
            series += Estimate::vector(&p.ts);
            series.bytes += Estimate::vector(&p.span).bytes
                + Estimate::vector(&p.frame).bytes
                + Estimate::vector(&p.peak).bytes
                + Estimate::vector(&p.gaps).bytes
                + Estimate::map(&p.columns).bytes;
            for column in p.columns.values() {
                series.bytes += Estimate::vector(&column.mean).bytes
                    + Estimate::vector(&column.low).bytes
                    + Estimate::vector(&column.high).bytes;
            }
        }
        let mut rows = Estimate::default();
        if let Some(frame) = self.frame.get() {
            rows += Estimate::vector(&frame.processes);
        }
        if let Some(cache) = &self.table_cache {
            rows += cache.retained();
        }
        for table in self
            .table
            .iter()
            .chain(
                self.trends
                    .iter()
                    .chain(&self.previous_trends)
                    .map(|(_, table)| table),
            )
            .chain(self.curves.values().map(|c| &c.table))
        {
            let list = &table.processes;
            rows += Estimate::vector(list);
            let bytes: usize = list
                .iter()
                .take(16)
                .map(|p| p.name.capacity() + Estimate::vector(&p.trend).bytes)
                .sum();
            rows.bytes += bytes * list.len() / list.len().clamp(1, 16);
        }
        [series, rows]
    }

    pub(super) fn request_tip(
        &mut self,
        point: (i64, i64),
        kind: super::tip::TipList,
    ) -> Option<u64> {
        if self.tip_for == Some(point) && self.tip_kind == kind {
            return None;
        }
        self.tip_for = Some(point);
        self.tip_kind = kind;
        self.tip_generation = self.tip_generation.wrapping_add(1);
        Some(self.tip_generation)
    }

    /// Drops transient render caches and hover/glide scratch when leaving the history page.
    pub(in crate::frontend) fn release_detached(&mut self) {
        // Keep the current window for re-entry. Other ranges and the outgoing
        // half of the cross-fade can be rebuilt from the local history.
        self.previous = None;
        self.stash.clear();
        self.prepare_range = None;
        self.previous_trends = None;
        self.separate_ticks_until = None;
        self.table_cache = None;
        self.gliding = None;
        self.glides.clear();
        self.glides.shrink_to_fit();
        self.hover = None;
        self.tip = None;
        self.tip_for = None;
        self.picker = None;
        self.chooser = None;
    }

    /// Keep the displayed table for re-entry. Forget the other mode's
    /// answer and request marker together so it can be read again.
    pub(in crate::frontend) fn release_unused_answers(&mut self) {
        use crate::frontend::answers::Answer;
        self.previous_trends = None;
        match self.mode {
            TableMode::Moment => {
                self.table = None;
                self.ranges_asked.remove(&Answer::HistoryTable);
            }
            TableMode::Range => {
                self.trends = None;
                self.ranges_asked.remove(&Answer::HistoryTrends);
                self.frame = Heard::NotYet;
                self.frame_at = None;
            }
        }
        if self
            .points
            .as_ref()
            .is_some_and(|points| points.from <= self.extent.0 && points.to >= self.extent.1)
        {
            self.overview = None;
            self.overview_asked = None;
        }
    }
}

impl Default for HistoryState {
    fn default() -> Self {
        let table_scroll = gpui_kit::gpui::UniformListScrollHandle::new();
        table_scroll.0.borrow().base_handle.isolate_glides();
        Self {
            source: Source::System,
            run: None,
            follow: true,
            range: Range::Last(5 * MINUTE),
            extent: (0, 5 * MINUTE),
            view: (0, 5 * MINUTE),
            shown: (0., (5 * MINUTE) as f64),
            tween: None,
            extent_shown: (0., 0.),
            fading: None,
            separate_ticks_until: None,
            generation: 0,
            lanes: vec![Lane::new(1, "cpu".into(), None, 1.)],
            active: 1,
            next_lane: 2,
            presets: Default::default(),
            pin: None,
            pin_lane: None,
            overlays_seen: Default::default(),
            overlay_fades: Default::default(),
            selection: None,
            mode: TableMode::Moment,
            hover: None,
            band: true,
            split: 0.6,
            drag: None,
            geometry: Rc::default(),
            channels: Vec::new(),
            readings: Vec::new(),
            points: None,
            overview: None,
            previous: None,
            stash: Vec::new(),
            prepare_range: None,
            hold_wait: None,
            reveal: Reveal::default(),
            reveal_moving: false,
            axes: Default::default(),
            axes_moving: false,
            arriving: true,
            frame: Heard::NotYet,
            table: None,
            first: None,
            toast: None,
            picker: None,
            chooser: None,
            flow_windows: None,
            glides: Vec::new(),
            gliding: None,
            last_glide_at: None,
            range_name: None,
            restored: false,
            catalogue_key: (false, argus_core::i18n::Revision::default()),
            catalogue_gpus: Vec::new(),
            catalogue_npus: Vec::new(),
            catalogue_devices: None,
            channels_asked: None,
            range_asked: None,
            points_asked: None,
            points_again: false,
            overview_asked: None,
            frame_at: None,
            expanded: Default::default(),
            kinds: Kinds::default(),
            folded: Default::default(),
            lanes_order: Default::default(),
            lanes_scroll: gpui_kit::gpui::ScrollHandle::new(),
            table_scroll,
            table_cache: None,
            fixture_points: None,
            fixture_watch: Heard::NotYet,
            selected: None,
            table_focus: None,
            tip: None,
            tip_for: None,
            tip_kind: super::tip::TipList::Nothing,
            tip_generation: 0,
            trends: None,
            previous_trends: None,
            curve: None,
            curves: Default::default(),
            ranges_asked: Default::default(),
        }
    }
}

impl HistoryState {
    /// Whose readings these are.
    pub(in crate::frontend) fn source(&self) -> Source {
        self.source
    }

    /// The observation's state: a lane of the private working set with the
    /// private commit over it, over the whole run.
    pub(in crate::frontend) fn watch() -> Self {
        Self {
            source: Source::Watch,
            lanes: vec![Lane::new(1, "memory".into(), Some("commit".into()), 1.)],
            ..Self::default()
        }
    }

    /// Draws `run` from now on: another run forgets what was read for the
    /// one before and takes up the saved range again over its own records
    /// (`history_restore`). Whether the run changed.
    pub(super) fn set_run(&mut self, run: Option<WatchRun>) -> bool {
        let same = self.run.map(|r| (r.pid, r.created)) == run.map(|r| (r.pid, r.created));
        self.first = run.map(|run| run.first);
        self.run = run;
        if same {
            return false;
        }
        self.points = None;
        self.overview = None;
        self.previous = None;
        self.stash.clear();
        self.pin = None;
        self.pin_lane = None;
        self.selection = None;
        self.hover = None;
        self.tip = None;
        self.tip_for = None;
        self.points_asked = None;
        self.overview_asked = None;
        self.follow = true;
        self.restored = false;
        true
    }

    pub(super) fn span(&self) -> i64 {
        (self.view.1 - self.view.0).max(SECOND)
    }

    pub(super) fn needs_long_preview(&self, generation: u64) -> bool {
        self.source == Source::System
            && self.generation == generation
            && self.follow
            && self.span() <= HOUR
            && self
                .first
                .is_some_and(|first| first < self.view.1.saturating_sub(DAY))
            && self.points.is_some()
    }

    /// The window drawn in the last frame.
    pub(super) fn shown_now(&self) -> (f64, f64) {
        self.shown
    }
    /// The navigator's range drawn in the last frame.
    pub(super) fn extent_shown(&self) -> (f64, f64) {
        if self.extent_shown.1 > self.extent_shown.0 {
            self.extent_shown
        } else {
            (self.extent.0 as f64, self.extent.1 as f64)
        }
    }
    pub(super) fn length(&self) -> i64 {
        (self.extent.1 - self.extent.0).max(SECOND)
    }

    /// While following, ties the window and the range to `clock`: the newest
    /// reading's time. Ranges over six hours move a minute at a time.
    pub(super) fn anchor(&mut self, clock: i64) {
        if !self.follow {
            return;
        }
        let (view, extent) = self.follow_starts(clock);
        let end = if clock - view.time(clock) > 6 * HOUR {
            clock.div_euclid(MINUTE) * MINUTE
        } else {
            clock
        };
        self.extent = (extent.time(end), end);
        self.view = (view.time(end).max(self.extent.0), end);
    }

    pub(super) fn follow_starts(&self, end: i64) -> (FollowStart, FollowStart) {
        let extent = self.range.start(end, self.first);
        let view = if self.view == self.extent || self.span() >= end - extent.time(end) {
            extent
        } else {
            FollowStart::Last(self.span())
        };
        (view, extent)
    }

    pub(super) fn show_flow(&mut self, end: f64, sample: i64) {
        let (view, extent) = self.follow_starts(end.floor() as i64);
        self.shown = (view.at(end), end);
        self.extent_shown = (extent.at(end), end);
        let window = |start| FlowWindow {
            start,
            sample_end: sample as f64,
        };
        self.flow_windows = Some((window(view), window(extent)));
    }

    /// The window drawn now, easing towards the target; whether it still moves.
    pub(super) fn shown(&mut self, now: Instant, motion: bool) -> ((f64, f64), bool) {
        let target = (self.view.0 as f64, self.view.1 as f64);
        let extent = (self.extent.0 as f64, self.extent.1 as f64);
        self.fading = None;
        let Some(tween) = self.tween.filter(|_| motion) else {
            self.tween = None;
            self.shown = target;
            self.extent_shown = extent;
            return (target, false);
        };
        // Waiting for the new range's points: still where it was.
        if tween.held {
            self.shown = tween.from;
            self.extent_shown = tween.extent_from;
            return (tween.from, false);
        }
        let progress = (now.saturating_duration_since(tween.started).as_secs_f64()
            / tween.duration.as_secs_f64().max(1e-6))
        .clamp(0., 1.);
        let e = f64::from(if tween.smooth {
            ease_in_out(progress as f32)
        } else {
            ease(progress as f32)
        });
        self.shown = super::series::zoom_between(tween.from, target, e);
        self.extent_shown = super::series::zoom_between(tween.extent_from, extent, e);
        self.fading = (tween.smooth && progress < 1.).then(|| {
            // Narrowing, the new curves cover only the end of the window shown
            // (their points are read for the window they go to): they come in
            // as they cover it, the old ones holding the rest until then.
            let cover = ((target.1 - target.0) * 1.25 / (self.shown.1 - self.shown.0).max(1.))
                .min(1.) as f32;
            let covered = ((cover - 0.5) / 0.5).clamp(0., 1.);
            Crossfade {
                from: tween.from,
                extent_from: tween.extent_from,
                alpha: fade_in(progress as f32).min(covered * covered * (3. - 2. * covered)),
            }
        });
        if progress >= 1. {
            if tween.smooth {
                self.separate_ticks_until = Some(now + Duration::from_millis(100));
            }
            self.tween = None;
        }
        (self.shown, self.tween.is_some())
    }

    /// Puts the window and the lanes where they are going, without easing:
    /// for a page coming into view. Eased from where it was when the page was
    /// last shown, or from nowhere the first time, the window swept the time
    /// axis across all that lies between while the page slid in.
    pub(super) fn settle(&mut self) {
        self.tween = None;
        self.fading = None;
        self.separate_ticks_until = None;
        self.previous = None;
        self.extent_shown = (self.extent.0 as f64, self.extent.1 as f64);
        self.shown = (self.view.0 as f64, self.view.1 as f64);
        self.lanes.retain(|lane| !lane.removing);
        for lane in &mut self.lanes {
            lane.shown = lane.weight;
            lane.from = lane.weight;
            lane.started = None;
        }
    }

    /// Moves the target, the drawn window easing there from where it is.
    fn retarget(&mut self, duration: Duration) {
        self.tween = (!duration.is_zero()).then(|| Tween {
            from: self.shown,
            started: Instant::now(),
            duration,
            held: false,
            smooth: false,
            extent_from: self.extent_shown,
        });
        if duration.is_zero() {
            self.shown = (self.view.0 as f64, self.view.1 as f64);
        }
    }

    /// Eases to the window asked for once its points land, or `HOLD` has
    /// passed (`release_hold`).
    fn retarget_held(&mut self, duration: Duration) {
        self.retarget(duration);
        if let Some(tween) = &mut self.tween {
            tween.held = true;
            tween.smooth = true;
        }
    }

    /// The switch whose curves are the window's own: the one before the
    /// latest while the window waits for the points of the new range.
    pub(super) fn drawn_generation(&self) -> u64 {
        if self.held_since().is_some() {
            self.generation.wrapping_sub(1)
        } else {
            self.generation
        }
    }

    /// Since when the window has waited for its points, while it does.
    pub(super) fn held_since(&self) -> Option<Instant> {
        self.tween
            .filter(|tween| tween.held)
            .map(|tween| tween.started)
    }

    /// The new range's points landed, or have been waited for long enough:
    /// the window eases there from now. Whether it was waiting.
    pub(super) fn release_hold(&mut self) -> bool {
        self.hold_wait = None;
        match &mut self.tween {
            Some(tween) if tween.held => {
                tween.held = false;
                tween.started = Instant::now();
                true
            }
            _ => false,
        }
    }

    /// Where the curves end while following a range in buckets: at the newest
    /// complete bucket (`settled`), the bucket still filling left out (its
    /// value moved with every reading). One that completes is drawn on over
    /// `REVEAL`; a jump (another range, a gap, the first answer) shows at
    /// once. Whether it still moves.
    pub(super) fn reveal_to(
        &mut self,
        settled: i64,
        bucket: i64,
        now: Instant,
        motion: bool,
    ) -> (i64, bool) {
        let target = settled as f64;
        if self.reveal.to != target {
            let shown = self.reveal.at(now);
            let step = target - self.reveal.to;
            self.reveal = if motion && step > 0. && step <= 3. * bucket as f64 && shown < target {
                Reveal {
                    from: shown,
                    to: target,
                    started: Some(now),
                }
            } else {
                Reveal {
                    from: target,
                    to: target,
                    started: None,
                }
            };
        }
        let shown = self.reveal.at(now);
        (shown.round() as i64, shown < self.reveal.to)
    }

    /// The points an answer for another window replaces: drawn with it while
    /// the window eases, and kept for a return to their window.
    pub(super) fn set_aside(&mut self, old: Rc<Points>) {
        self.previous = Some(old.clone());
        self.stash_points(old);
    }

    /// Keeps points for another window, in place of any for the same query.
    pub(super) fn stash_points(&mut self, points: Rc<Points>) {
        self.stash
            .retain(|kept| !kept.matches(points.bucket, points.origin, &points.keys));
        self.stash.insert(0, points);
        self.stash.truncate(STASHED);
    }

    /// A cross-fade draws the two ranges separately. Only a continuous
    /// zoom needs a series spliced across the old and new windows.
    pub(super) fn drawn_points(&self) -> Option<Rc<Points>> {
        match (&self.points, &self.previous) {
            (Some(points), Some(previous)) if self.fading.is_none() => {
                Some(Rc::new(points.spliced(previous)))
            }
            (points, _) => points.clone(),
        }
    }

    /// Shows `a..b`, no longer following.
    pub(super) fn set_window(&mut self, a: i64, b: i64, duration: Duration) {
        self.follow = false;
        self.view = (a, b);
        self.retarget(duration);
    }

    /// Keeps the window's end, at a new width.
    pub(super) fn set_span(&mut self, span: i64, duration: Duration) {
        self.view = (self.view.1 - span, self.view.1);
        self.retarget(duration);
    }

    /// A range from the menu: the last so long (or everything), following the
    /// clock; or fixed ends, unless they reach the present.
    pub(super) fn set_range(&mut self, range: Range, clock: i64) {
        self.generation = self.generation.wrapping_add(1);
        self.range = range;
        self.range_name = None;
        self.pin = None;
        self.selection = None;
        self.mode = TableMode::Moment;
        match range {
            Range::Last(_) | Range::All | Range::Today | Range::Since(_) => {
                self.follow = true;
                self.extent = (range.start(clock, self.first).time(clock), clock);
                self.view = self.extent;
            }
            Range::Fixed(from, to) => {
                self.follow = false;
                self.extent = (from, to.max(from + MINUTE));
                self.view = self.extent;
            }
        }
        // Longer the more the scale changes, so that the zoom keeps a pace the
        // eye can follow: from 250 ms, 30 ms more for each doubling, up to
        // 420 ms (five minutes to three hours and beyond).
        let was = (self.shown.1 - self.shown.0).max(1.);
        let will = ((self.view.1 - self.view.0) as f64).max(1.);
        let doublings = (will / was).max(was / will).log2();
        self.retarget_held(SLOW + Duration::from_secs_f64((doublings * 0.03).clamp(0., 0.17)));
    }

    /// Fixed ends from the range picker, not following the clock.
    pub(super) fn set_fixed(&mut self, from: i64, to: i64) {
        self.set_range(Range::Fixed(from, to), to);
    }

    /// Back to the newest readings, following them, at the width shown.
    pub(super) fn go_latest(&mut self, clock: i64) {
        let length = self.length();
        // Fixed ends give way to as long a range following the clock.
        if let Range::Fixed(..) = self.range {
            self.range = Range::Last(length);
            self.range_name = None;
        }
        self.follow = true;
        self.pin = None;
        self.selection = None;
        self.mode = TableMode::Moment;
        self.anchor(clock);
        self.retarget(SLOW);
    }

    /// Stops following where the window is.
    pub(super) fn pause(&mut self) {
        self.follow = false;
    }

    /// Zooms by `factor` about `at` (the time under the pointer), which keeps
    /// its place, and holds the window there: the wheel, following or not.
    /// Whether the window changed (at the whole range, zooming out does not).
    pub(super) fn zoom_at(&mut self, factor: f64, at: i64, duration: Duration) -> bool {
        let length = self.length();
        let narrowest = min_span(length);
        let span = ((self.span() as f64 * factor).round() as i64).clamp(narrowest, length);
        let (a, b) = self.view;
        let at = at.clamp(a, b);
        let ratio = (at - a) as f64 / (b - a).max(1) as f64;
        let from = (at - (span as f64 * ratio).round() as i64)
            .clamp(self.extent.0, (self.extent.1 - span).max(self.extent.0));
        if (from, from + span) == (a, b) {
            return false;
        }
        self.set_window(from, from + span, duration);
        true
    }

    /// Zooms by `factor` around `at`; while following the end stays on the clock.
    pub(super) fn zoom(&mut self, factor: f64, at: i64, duration: Duration) {
        let length = self.length();
        let narrowest = min_span(length);
        let span = ((self.span() as f64 * factor).round() as i64).clamp(narrowest, length);
        if self.follow {
            self.set_span(span, duration);
            return;
        }
        let (a, b) = self.view;
        let at = at.clamp(a, b);
        let ratio = (at - a) as f64 / (b - a).max(1) as f64;
        let mut from = at - (span as f64 * ratio).round() as i64;
        from = from.clamp(self.extent.0, (self.extent.1 - span).max(self.extent.0));
        self.set_window(from, from + span, duration);
    }

    /// Moves the window by `dt` inside the range; this pauses following.
    pub(super) fn pan(&mut self, dt: i64, duration: Duration) {
        let span = self.span();
        let from = self.panned(dt);
        self.set_window(from, from + span, duration);
    }

    /// Where the window starts moved by `dt` inside the range.
    fn panned(&self, dt: i64) -> i64 {
        let span = self.span();
        (self.view.0 + dt).clamp(self.extent.0, (self.extent.1 - span).max(self.extent.0))
    }

    /// Moves the window by `dt` as `pan` does, but only when it moves: a
    /// touchpad brushed sideways at the range's end keeps following.
    pub(super) fn pan_if_moved(&mut self, dt: i64, duration: Duration) -> bool {
        if self.panned(dt) == self.view.0 {
            return false;
        }
        self.pan(dt, duration);
        true
    }

    /// The whole range again.
    pub(super) fn reset_zoom(&mut self) {
        if self.follow {
            self.set_span(self.length(), SLOW);
        } else {
            self.set_window(self.extent.0, self.extent.1, SLOW);
        }
    }

    pub(super) fn clear_cursor(&mut self) -> bool {
        if self.pin.is_none() && self.selection.is_none() {
            return false;
        }
        self.pin = None;
        self.selection = None;
        self.mode = TableMode::Moment;
        true
    }

    /// Shows the selection across the lanes; one too narrow widens to the
    /// narrowest window around its middle.
    pub(super) fn zoom_selection(&mut self) {
        let Some((mut a, mut b)) = self.selection else {
            return;
        };
        let narrowest = min_span(self.length());
        if b - a < narrowest {
            let middle = (a + b) / 2;
            a = middle - narrowest / 2;
            b = middle + narrowest / 2;
        }
        self.selection = None;
        self.mode = TableMode::Range;
        self.set_window(a.max(self.extent.0), b.min(self.extent.1), SLOW);
    }

    // ---- Lanes ------------------------------------------------------------------

    pub(super) fn live_lanes(&self) -> impl Iterator<Item = &Lane> {
        self.lanes.iter().filter(|lane| !lane.removing)
    }

    pub(super) fn active_lane(&self) -> &Lane {
        self.live_lanes()
            .find(|lane| lane.id == self.active)
            .or_else(|| self.live_lanes().next())
            .unwrap_or(&self.lanes[0])
    }

    /// The lane whose reading the navigator draws and the table's trend
    /// follows: the topmost one, in the observation the one its tabs change.
    pub(super) fn lead_lane(&self) -> &Lane {
        match self.source {
            Source::System => self.live_lanes().next().unwrap_or(&self.lanes[0]),
            Source::Watch => self.active_lane(),
        }
    }

    /// The lanes as a preset's layout keeps them.
    pub(super) fn layout_lanes(&self) -> Vec<history_presets::Lane> {
        self.live_lanes()
            .map(|lane| history_presets::Lane {
                reading: lane.reading.clone(),
                overlay: lane.overlay.clone(),
                weight: lane.weight,
            })
            .collect()
    }

    /// Shows other lanes altogether (another preset's): new ones, so that
    /// none eases from what the lanes before them showed.
    pub(super) fn replace_lanes(&mut self, lanes: &[history_presets::Lane]) {
        if lanes.is_empty() {
            return;
        }
        let first = self.next_lane;
        self.lanes = lanes
            .iter()
            .zip(first..)
            .map(|(lane, id)| {
                Lane::new(id, lane.reading.clone(), lane.overlay.clone(), lane.weight)
            })
            .collect();
        self.next_lane = first + self.lanes.len() as u64;
        self.active = first;
        self.pin_lane = None;
        self.overlays_seen.clear();
        self.overlay_fades.clear();
    }

    /// Brings the lanes to `lanes` (a change taken back, a default given
    /// back): those showing the same reading stay, new ones grow in and the
    /// others shrink away.
    pub(super) fn adjust_lanes(&mut self, lanes: &[history_presets::Lane], motion: bool) {
        if lanes.is_empty() {
            return;
        }
        let now = Instant::now();
        let same_count = self.live_lanes().count() == lanes.len();
        let mut old: Vec<Option<Lane>> = std::mem::take(&mut self.lanes)
            .into_iter()
            .map(Some)
            .collect();
        // One still shrinking away comes back from there.
        let mut kept: Vec<Option<Lane>> = lanes
            .iter()
            .map(|wanted| {
                let shows = |lane: &Option<Lane>, removing: bool| {
                    lane.as_ref()
                        .is_some_and(|l| l.removing == removing && l.reading == wanted.reading)
                };
                let at = old
                    .iter()
                    .position(|lane| shows(lane, false))
                    .or_else(|| old.iter().position(|lane| shows(lane, true)))?;
                old[at].take()
            })
            .collect();
        // As many as before: a lane showed another reading.
        if same_count {
            for kept in kept.iter_mut().filter(|lane| lane.is_none()) {
                let left = old
                    .iter_mut()
                    .find(|lane| lane.as_ref().is_some_and(|l| !l.removing));
                *kept = left.and_then(Option::take);
            }
        }
        for (wanted, lane) in lanes.iter().zip(kept) {
            let mut lane = lane.unwrap_or_else(|| {
                let id = self.next_lane;
                self.next_lane += 1;
                let mut lane = Lane::new(id, String::new(), None, wanted.weight);
                lane.shown = 0.;
                lane.removing = true;
                lane
            });
            lane.reading.clone_from(&wanted.reading);
            lane.overlay.clone_from(&wanted.overlay);
            let weight = std::mem::replace(&mut lane.weight, wanted.weight);
            // Coming (back) grows, and goes on growing; another height is
            // taken at once.
            let grows = motion && lane.removing;
            let growing = motion && lane.started.is_some() && lane.weight == weight;
            lane.removing = false;
            if grows || !growing {
                lane.from = if grows { lane.shown } else { lane.weight };
                lane.shown = lane.from;
                lane.started = grows.then_some(now);
            }
            self.lanes.push(lane);
        }
        if motion {
            for (at, lane) in old.into_iter().enumerate() {
                let Some(mut lane) = lane else { continue };
                if !lane.removing {
                    lane.removing = true;
                    lane.from = lane.shown;
                    lane.weight = 0.;
                    lane.started = Some(now);
                }
                self.lanes.insert(at.min(self.lanes.len()), lane);
            }
        }
    }

    /// A new lane showing `reading` at `index`, growing in.
    pub(super) fn insert_lane(&mut self, reading: String, index: usize, motion: bool) {
        let id = self.next_lane;
        self.next_lane += 1;
        let mut lane = Lane::new(id, reading, None, 1.);
        if motion {
            lane.shown = 0.;
            lane.from = 0.;
            lane.started = Some(Instant::now());
        }
        self.lanes.insert(index.min(self.lanes.len()), lane);
        self.active = id;
    }

    /// Removes a lane, shrinking it away; the last one stays.
    pub(super) fn remove_lane(&mut self, id: u64, motion: bool) {
        if self.live_lanes().count() < 2 {
            return;
        }
        if let Some(lane) = self.lanes.iter_mut().find(|lane| lane.id == id) {
            lane.removing = true;
            lane.from = lane.shown;
            lane.weight = 0.;
            lane.started = Some(Instant::now());
            if !motion {
                lane.shown = 0.;
            }
        }
        if !motion {
            self.lanes
                .retain(|lane| !(lane.removing && lane.shown <= 0.));
        }
        let next = self.live_lanes().next().map(|lane| lane.id);
        if self.active == id
            && let Some(next) = next
        {
            self.active = next;
        }
    }

    /// Shows `reading` in the active lane, or makes active the lane that shows it.
    pub(super) fn show(&mut self, reading: &str) {
        let owner = self
            .live_lanes()
            .find(|lane| lane.reading == reading)
            .map(|lane| lane.id);
        if let Some(owner) = owner {
            self.active = owner;
            return;
        }
        let active = self.active_lane().id;
        self.set_reading(active, reading);
    }

    pub(super) fn set_reading(&mut self, lane: u64, reading: &str) {
        if let Some(lane) = self.lanes.iter_mut().find(|l| l.id == lane) {
            lane.reading = reading.into();
            if lane.overlay.as_deref() == Some(reading) {
                lane.overlay = None;
            }
            self.active = lane.id;
        }
    }

    pub(super) fn set_overlay(&mut self, lane: u64, reading: Option<String>) {
        if let Some(lane) = self.lanes.iter_mut().find(|l| l.id == lane) {
            lane.overlay = reading.filter(|r| *r != lane.reading);
            self.active = lane.id;
        }
    }

    /// Moves the lane `id` to `index` (counted before it is taken out).
    /// Puts the lanes in `order` (by id), as a drag arranged them; any not in
    /// it keep their turn after those that are.
    pub(super) fn arrange_lanes(&mut self, order: &[u64]) {
        let turn = |lane: &Lane| {
            order
                .iter()
                .position(|id| *id == lane.id)
                .unwrap_or(order.len())
        };
        self.lanes.sort_by_key(turn);
    }

    /// Steps the lanes' heights; whether any still moves.
    pub(super) fn step_lanes(&mut self, now: Instant, motion: bool) -> bool {
        let mut moving = false;
        for lane in &mut self.lanes {
            let Some(started) = lane.started else {
                continue;
            };
            let progress = if motion {
                (now.saturating_duration_since(started).as_secs_f32() / SLOW.as_secs_f32())
                    .clamp(0., 1.)
            } else {
                1.
            };
            lane.shown = lane.from + (lane.weight - lane.from) * ease(progress);
            if progress >= 1. {
                lane.shown = lane.weight;
                lane.started = None;
            } else {
                moving = true;
            }
        }
        self.lanes
            .retain(|lane| !(lane.removing && lane.started.is_none() && lane.shown <= 0.));
        moving
    }

    /// The lanes as the preference keeps them.
    pub(super) fn saved_lanes(&self) -> Value {
        json!(self
            .live_lanes()
            .map(|lane| json!({"reading": lane.reading, "overlay": lane.overlay, "weight": lane.weight}))
            .collect::<Vec<_>>())
    }

    /// Lanes from the preference; none saved keeps the default.
    pub(super) fn restore_lanes(&mut self, saved: &Value) {
        self.next_lane = 1;
        self.replace_lanes(&history_presets::read_lanes(saved));
        // None saved: the lanes there are keep their ids.
        let last = self.lanes.iter().map(|lane| lane.id).max().unwrap_or(0);
        self.next_lane = last + 1;
    }

    /// Resizes lanes `index` and `index + 1` by `dy` pixels of a lanes' area
    /// `height` tall; neither gets narrower than `MIN_LANE`.
    pub(super) fn resize(&mut self, index: usize, (a, b): (f32, f32), dy: f32, height: f32) {
        let sum: f32 = self
            .live_lanes()
            .map(|lane| lane.weight)
            .sum::<f32>()
            .max(1e-3);
        let per_pixel = sum / height.max(1.);
        let narrowest = MIN_LANE * per_pixel;
        let mut first = a + dy * per_pixel;
        let mut second = b - dy * per_pixel;
        if first < narrowest {
            second -= narrowest - first;
            first = narrowest;
        }
        if second < narrowest {
            first -= narrowest - second;
            second = narrowest;
        }
        let ids = self
            .lanes
            .iter()
            .filter(|lane| !lane.removing)
            .map(|lane| lane.id)
            .collect::<Vec<_>>();
        for (id, weight) in [(ids.get(index), first), (ids.get(index + 1), second)] {
            if let Some(lane) = id.and_then(|id| self.lanes.iter_mut().find(|lane| lane.id == *id))
            {
                lane.weight = weight.max(narrowest);
                lane.shown = lane.weight;
                lane.from = lane.weight;
                lane.started = None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Gliding, HistoryState, Kinds, Marked, Range, Section, TableMode, Told};
    use crate::frontend::pages::history::series::{HOUR, MINUTE, SECOND};
    use std::time::Duration;

    const NOW: i64 = 1_800_000_000_000;

    #[test]
    fn long_preview_requires_a_live_short_plot_and_an_unchanged_range() {
        let mut state = HistoryState::default();
        state.set_range(Range::Last(5 * MINUTE), NOW);
        let generation = state.generation;
        state.first = Some(NOW - 72 * HOUR);
        assert!(!state.needs_long_preview(generation));
        state.points = Some(super::Points::default().into());
        assert!(state.needs_long_preview(generation));
        state.first = Some(NOW - HOUR);
        assert!(!state.needs_long_preview(generation));
        state.first = Some(NOW - 72 * HOUR);
        state.set_range(Range::Last(HOUR), NOW);
        assert!(!state.needs_long_preview(generation));
        state.follow = false;
        assert!(!state.needs_long_preview(state.generation));
    }

    #[test]
    fn curves_drawn_during_the_slide_glide_on_from_where_they_stand() {
        let now = std::time::Instant::now();
        let slide = Duration::from_millis(250);
        // Drawn at the start of the slide for the window at its end.
        let gliding = Gliding {
            plots: Vec::new(),
            drawn: now + slide,
            end: 1000.,
            step: Duration::from_millis(50),
        };
        assert_eq!(gliding.end_at(now), Some(1000.));
        assert_eq!(gliding.end_at(now + slide), Some(1000.));
        assert_eq!(
            gliding.end_at(now + slide + Duration::from_millis(10)),
            Some(1010.)
        );
        assert_eq!(gliding.end_at(now + slide * 2), None);
    }

    #[test]
    fn incoming_curve_reuses_the_sample_until_another_lands() {
        use super::FlowWindow;
        let span = 5 * MINUTE;
        let at = |t, sample| FlowWindow::incoming((t - span, t), sample);
        let start = at(NOW, Some(NOW));
        assert_eq!(start, at(NOW + 420, Some(NOW)));
        assert_ne!(start, at(NOW + SECOND, Some(NOW + SECOND)));
        assert_eq!(at(NOW, None), at(NOW, Some(NOW - MINUTE)));
        assert_ne!(at(NOW + 420, None), start);
    }

    #[test]
    fn only_smooth_range_switches_defer_the_glide_texture() {
        let mut state = HistoryState::default();
        state.set_range(Range::Last(5 * MINUTE), NOW);
        assert!(state.release_hold());
        let now = std::time::Instant::now();
        assert!(state.shown(now, true).1);
        assert!(state.separate_ticks_until.is_none());
        let end = now + Duration::from_secs(1);
        assert!(!state.shown(end, true).1);
        assert!(state.separate_ticks_until.is_some_and(|until| until > end));
        state.settle();
        state.set_range(Range::Last(3 * HOUR), NOW);
        assert!(!state.shown(end, false).1);
        assert!(state.separate_ticks_until.is_none());
    }

    #[test]
    fn leaving_history_keeps_the_current_table_query_and_reopens_the_other() {
        use crate::frontend::answers::Answer;
        let mut state = HistoryState::default();
        let now = std::time::Instant::now();
        let request = |state: &mut HistoryState, answer| {
            state.range_request(&answer, (0, NOW), "cpu", false, false, now)
        };
        assert!(request(&mut state, Answer::HistoryTable).is_some());
        assert!(request(&mut state, Answer::HistoryTrends).is_some());
        state.mode = TableMode::Moment;
        state.release_unused_answers();
        assert!(request(&mut state, Answer::HistoryTable).is_some());
        assert!(request(&mut state, Answer::HistoryTrends).is_none());
        state.mode = TableMode::Range;
        state.release_unused_answers();
        assert!(request(&mut state, Answer::HistoryTable).is_none());
        assert!(request(&mut state, Answer::HistoryTrends).is_some());
    }

    #[test]
    fn outgoing_range_is_shared_and_dropped_on_page_exit() {
        let mut state = HistoryState::default();
        let mut old = super::Points::default();
        old.ts.push(NOW);
        state.set_aside(old.into());
        let previous = state.previous.as_ref().unwrap();
        assert!(std::rc::Rc::ptr_eq(previous, &state.stash[0]));
        let weak = std::rc::Rc::downgrade(previous);
        assert_eq!(state.retained()[0].count, 1);
        state.points = Some(Default::default());
        state.release_detached();
        assert!(weak.upgrade().is_none());
        assert!(std::rc::Rc::ptr_eq(
            state.points.as_ref().unwrap(),
            &state.drawn_points().unwrap()
        ));
    }

    #[test]
    fn stale_frame_reopens_the_latest_moment_for_one_request() {
        use crate::app_command::PendingCommand;
        use crate::frontend::answers::Answer;
        let mut history = HistoryState::default();
        let cache = Some(&Answer::HistoryFrame);
        let first = history.frame_request(10).unwrap().pending();
        // The backend skips the second read while the first owns its answer key.
        assert!(history.frame_request(20).is_some());
        assert!(history.retry_table_read(&first, cache));
        let retry = history.frame_request(20).unwrap().pending();
        assert!(matches!(retry, PendingCommand::HistoryFrame { ts: 20 }));
        assert!(!history.retry_table_read(&retry, cache));
        assert!(history.frame_request(20).is_none());
    }

    #[test]
    fn stale_range_or_trend_reopens_only_its_own_query() {
        use crate::app_command::AppCommand;
        use crate::frontend::answers::Answer;
        let now = std::time::Instant::now();
        let mut history = HistoryState::default();
        for cache in [
            Answer::HistoryTable,
            Answer::HistoryTrends,
            Answer::HistoryCurve("cpu".into()),
        ] {
            for (range, trend) in [((10, 30), "cpu"), ((20, 40), "mem")] {
                let first = history
                    .range_request(&cache, range, trend, false, false, now)
                    .unwrap()
                    .pending();
                let current = |history: &mut HistoryState| {
                    history.range_request(&cache, (20, 40), "cpu", false, true, now)
                };
                assert!(current(&mut history).is_some());
                assert!(history.retry_table_read(&first, Some(&cache)));
                let retry = current(&mut history).unwrap();
                assert!(
                    matches!(&retry, AppCommand::HistoryTable { from: 20, to: 40, trend, points }
                    if trend == "cpu" && *points == super::super::range_points(&cache))
                );
                assert!(!history.retry_table_read(&retry.pending(), Some(&cache)));
                assert!(current(&mut history).is_none());
            }
        }
    }

    #[test]
    fn returning_to_a_live_trend_keeps_its_original_refresh_time() {
        use crate::frontend::answers::Answer;
        use std::rc::Rc;
        let mut history = HistoryState::default();
        let key = Answer::HistoryTrends;
        let now = std::time::Instant::now();
        let short = Rc::new(super::HistoryTable::default());
        let long = Rc::new(super::HistoryTable::default());
        let ask = |s: &mut HistoryState, span, seconds, trend| {
            s.set_range(Range::Last(span), NOW + seconds * SECOND);
            s.range_request(
                &key,
                s.view,
                trend,
                true,
                false,
                now + Duration::from_secs(seconds as u64),
            )
        };
        assert!(ask(&mut history, 5 * MINUTE, 0, "cpu").is_some());
        history.keep_trends(short.clone(), true);
        assert!(ask(&mut history, 72 * HOUR, 1, "cpu").is_some());
        history.keep_trends(long.clone(), true);
        assert!(ask(&mut history, 5 * MINUTE, 2, "cpu").is_none());
        assert!(Rc::ptr_eq(&history.trends.as_ref().unwrap().1, &short));
        assert!(ask(&mut history, 72 * HOUR, 3, "cpu").is_none());
        assert!(Rc::ptr_eq(&history.trends.as_ref().unwrap().1, &long));
        assert!(ask(&mut history, 5 * MINUTE, 10, "cpu").is_some());
        history.keep_trends(short, true);
        assert!(ask(&mut history, 72 * HOUR, 11, "mem").is_some());
        history.release_detached();
        assert!(history.previous_trends.is_none());
        history.keep_trends(long, false);
        assert!(history.previous_trends.is_none());
    }

    #[test]
    fn following_clock_keeps_an_inflight_read_until_the_zoom_or_selection_changes() {
        use crate::frontend::answers::Answer;
        let cache = Answer::HistoryTable;
        let now = std::time::Instant::now();
        let later = now + Duration::from_secs(30);
        for preset in [Range::Last(HOUR), Range::Since(NOW - HOUR)] {
            let mut history = HistoryState::default();
            history.set_range(preset, NOW);
            let first = history
                .range_request(&cache, history.view, "cpu", true, false, now)
                .unwrap();
            history.anchor(NOW + 30 * SECOND);
            assert!(
                history
                    .range_request(&cache, history.view, "cpu", true, true, later)
                    .is_none()
            );
            assert!(!history.retry_table_read(&first.pending(), Some(&cache)));
            let refresh = history
                .range_request(&cache, history.view, "cpu", true, false, later)
                .unwrap();
            history.zoom(0.5, NOW, Duration::ZERO);
            assert!(
                history
                    .range_request(&cache, history.view, "cpu", true, true, later)
                    .is_some()
            );
            assert!(history.retry_table_read(&refresh.pending(), Some(&cache)));
            let fixed = (NOW - 2 * HOUR, NOW - HOUR);
            let fixed = history
                .range_request(&cache, fixed, "cpu", false, false, later)
                .unwrap();
            assert!(
                history
                    .range_request(&cache, history.view, "cpu", true, true, later)
                    .is_some()
            );
            assert!(history.retry_table_read(&fixed.pending(), Some(&cache)));
        }
    }

    #[test]
    fn changing_lanes_at_the_same_time_supersedes_the_pending_tooltip() {
        use super::super::tip::TipList;
        let point = (NOW, MINUTE);
        let mut state = HistoryState {
            hover: Some(super::Hover {
                position: Default::default(),
                lane: 1,
                at: NOW,
            }),
            ..HistoryState::default()
        };
        let cpu = state.request_tip(point, TipList::Processes("cpu")).unwrap();
        assert_eq!(state.request_tip(point, TipList::Processes("cpu")), None);
        let programs = state.request_tip(point, TipList::Programs).unwrap();
        assert_ne!(cpu, programs);
        state.release_detached();
        assert!(state.hover.is_none());
        assert!(state.tip_for.is_none());
        assert_ne!(
            state.request_tip(point, TipList::Programs).unwrap(),
            programs
        );
    }

    #[test]
    fn names_keep_the_category_they_were_seen_in() {
        let mut kinds = Kinds::default();
        assert!(kinds.note("Code.exe", true, false));
        assert!(kinds.note("svchost.exe", false, true));
        assert!(
            !kinds.note("code.exe", false, false),
            "an app stays one once it had a window"
        );
        assert_eq!(kinds.section("CODE.EXE"), Section::Apps);
        assert_eq!(kinds.section("svchost.exe"), Section::Windows);
        assert_eq!(kinds.section("never-seen.exe"), Section::Background);
        // Windows' own only while every instance seen is.
        assert!(kinds.note("svchost.exe", false, false));
        assert_eq!(kinds.section("svchost.exe"), Section::Background);
        let restored = Kinds::from_saved(&kinds.saved());
        assert_eq!(restored.section("code.exe"), Section::Apps);
        assert!(restored.loaded);
    }

    #[test]
    fn a_name_is_marked_as_last_seen_and_unread_keeps_it() {
        let x86 = |is| Told {
            x86: Some(is),
            ..Told::default()
        };
        let mut kinds = Kinds::default();
        assert!(kinds.note_marks("Setup.exe", x86(true)));
        assert!(!kinds.note_marks("setup.exe", x86(true)));
        assert!(kinds.marked("SETUP.EXE").x86);
        assert!(
            !kinds.note_marks("setup.exe", Told::default()),
            "unread keeps the name"
        );
        assert!(kinds.marked("setup.exe").x86);
        assert!(kinds.note_marks(
            "setup.exe",
            Told {
                invalid: Some(false),
                unsigned: Some(true),
                ..Told::default()
            }
        ));
        let both = Marked {
            x86: true,
            invalid: false,
            unsigned: true,
        };
        assert_eq!(kinds.marked("setup.exe"), both);
        assert_eq!(Kinds::from_saved(&kinds.saved()).marked("setup.exe"), both);
        // A signed 64-bit build seen since takes the marks away.
        assert!(kinds.note_marks(
            "setup.exe",
            Told {
                x86: Some(false),
                invalid: Some(false),
                unsigned: Some(false),
            }
        ));
        assert_eq!(kinds.marked("setup.exe"), Marked::default());
        assert!(!kinds.note_marks("never-32.exe", x86(false)));
        // Saved before the names were kept: none is marked.
        let older = Kinds::from_saved(&serde_json::json!({"apps": ["code.exe"], "windows": []}));
        assert_eq!(older.marked("code.exe"), Marked::default());
        kinds.note_marks("setup.exe", x86(true));
        kinds.clear();
        assert_eq!(kinds.marked("setup.exe"), Marked::default());
    }

    #[test]
    fn instances_tell_what_was_read_of_any_of_them() {
        use argus_core::signatures::{Signature, State};
        let with = |state: Option<State>| argus_core::ProcessRow {
            signature: state.map(|state| std::sync::Arc::new(Signature::unnamed(state))),
            ..Default::default()
        };
        let mut told = Told::default();
        told.add(&with(None));
        told.add(&with(Some(State::Unknown)));
        assert_eq!(told, Told::default(), "nothing was read");
        told.add(&with(Some(State::Unsigned)));
        told.add(&with(Some(State::Embedded)));
        assert_eq!((told.unsigned, told.invalid), (Some(true), Some(false)));
        assert_eq!(told.x86, None);
    }

    #[test]
    fn following_ties_the_window_to_the_clock_and_zoom_keeps_its_end() {
        let mut state = HistoryState::default();
        state.set_range(Range::Last(HOUR), NOW);
        state.anchor(NOW + 7 * SECOND);
        assert_eq!(state.view, (NOW + 7 * SECOND - HOUR, NOW + 7 * SECOND));
        state.zoom(0.5, NOW, Duration::ZERO);
        assert!(state.follow);
        assert_eq!(state.view.1, NOW + 7 * SECOND);
        assert_eq!(state.span(), HOUR / 2);
        // The narrowest window is a fifth of the range.
        state.zoom(0.01, NOW, Duration::ZERO);
        assert_eq!(state.span(), 10 * MINUTE);
    }

    #[test]
    fn panning_pauses_and_only_going_back_to_the_latest_follows_again() {
        let mut state = HistoryState::default();
        state.set_range(Range::Last(HOUR), NOW);
        state.zoom(0.5, NOW, Duration::ZERO);
        state.pan(-10 * MINUTE, Duration::ZERO);
        assert!(!state.follow);
        // Back to the far right is still paused.
        state.pan(HOUR, Duration::ZERO);
        assert!(!state.follow);
        assert_eq!(state.view.1, NOW);
        state.anchor(NOW + MINUTE);
        assert_eq!(state.view.1, NOW, "a paused window stays put");
        state.pin = Some(NOW - MINUTE);
        state.go_latest(NOW + MINUTE);
        assert!(state.follow && state.pin.is_none());
        assert_eq!(state.view, (NOW + MINUTE - HOUR / 2, NOW + MINUTE));
        assert_eq!(state.mode, TableMode::Moment);
    }

    #[test]
    fn all_records_keep_the_full_window_as_records_arrive_and_expire() {
        let mut state = HistoryState::default();
        state.set_range(Range::All, NOW);
        state.first = Some(NOW - 8 * HOUR + 13 * SECOND);
        state.anchor(NOW + 29 * SECOND);
        assert_eq!(state.extent, (state.first.unwrap(), NOW));
        assert_eq!(state.view, state.extent);
        state.first = Some(NOW - 10 * MINUTE);
        state.anchor(NOW + SECOND);
        assert_eq!(state.view, (NOW - 10 * MINUTE, NOW + SECOND));
        assert_eq!(state.view, state.extent);

        state.zoom(0.5, NOW, Duration::ZERO);
        let span = state.span();
        state.anchor(NOW + 2 * MINUTE);
        assert_eq!(state.view, (NOW + 2 * MINUTE - span, NOW + 2 * MINUTE));
        assert_eq!(state.extent.0, NOW - 10 * MINUTE);
        let end = state.view.1 as f64 + 0.75;
        state.show_flow(end, NOW + 2 * MINUTE + SECOND);
        assert_eq!(state.shown_now(), (end - span as f64, end));
        assert_eq!(state.extent_shown(), ((NOW - 10 * MINUTE) as f64, end));
        state.reset_zoom();
        state.pause();
        let paused = state.view;
        state.anchor(NOW + 3 * MINUTE);
        assert_eq!(state.view, paused);
        state.go_latest(NOW + 3 * MINUTE);
        assert_eq!(state.view, (NOW - 10 * MINUTE, NOW + 3 * MINUTE));
        assert_eq!(state.view, state.extent);
    }

    #[test]
    fn a_new_observation_rolls_for_five_minutes_then_keeps_its_first_record() {
        let mut state = HistoryState::watch();
        assert_eq!(state.range, Range::Last(5 * MINUTE));
        state.first = Some(NOW);
        state.set_range(Range::All, NOW);
        state.anchor(NOW + 4 * MINUTE);
        assert_eq!(state.view, (NOW - MINUTE, NOW + 4 * MINUTE));
        state.anchor(NOW + 6 * MINUTE);
        assert_eq!(state.view, (NOW, NOW + 6 * MINUTE));
        let end = (NOW + 6 * MINUTE) as f64 + 0.5;
        state.show_flow(end, NOW + 6 * MINUTE + SECOND);
        assert_eq!(state.shown_now(), (NOW as f64, end));
        assert_eq!(state.shown_now(), state.extent_shown());
    }

    #[test]
    fn custom_start_and_today_keep_their_calendar_boundaries() {
        let mut state = HistoryState::default();
        let midnight = super::super::picker::day_start(NOW);
        state.set_range(Range::Today, midnight - SECOND);
        state.anchor(midnight + 10 * SECOND);
        assert_eq!(state.view, (midnight, midnight + 10 * SECOND));
        state.zoom(0.5, midnight, Duration::ZERO);
        assert_eq!(state.view, state.extent);
        state.set_range(Range::Since(NOW - HOUR), NOW);
        state.anchor(NOW + MINUTE);
        assert_eq!(state.view, (NOW - HOUR, NOW + MINUTE));
        assert_eq!(state.view, state.extent);
    }

    #[test]
    fn saved_ranges_read_back_and_unknown_ones_fall_back() {
        assert_eq!(Range::parse("1d"), Range::Last(24 * HOUR));
        assert_eq!(Range::parse("all"), Range::All);
        assert_eq!(Range::parse("nonsense"), Range::Last(5 * MINUTE));
    }

    #[test]
    fn lanes_keep_their_order_and_at_least_one() {
        let mut state = HistoryState::default();
        state.insert_lane("memUsed".into(), 1, false);
        state.insert_lane("disk".into(), 2, false);
        state.arrange_lanes(&[3, 1, 2]);
        assert_eq!(
            state
                .lanes
                .iter()
                .map(|l| l.reading.as_str())
                .collect::<Vec<_>>(),
            ["disk", "cpu", "memUsed"]
        );
        state.show("memUsed");
        assert_eq!(state.active, 2);
        state.remove_lane(1, false);
        state.remove_lane(2, false);
        assert_eq!(state.lanes.len(), 1);
        state.remove_lane(3, false);
        assert_eq!(state.lanes.len(), 1, "the last lane stays");
        let saved = state.saved_lanes();
        let mut restored = HistoryState::default();
        restored.restore_lanes(&saved);
        assert_eq!(restored.lanes[0].reading, "disk");
    }

    #[test]
    fn a_change_taken_back_keeps_the_lanes_that_stay() {
        use argus_view_logic::history_presets::Lane;
        let of = |readings: &[&str]| {
            let lanes = readings.iter().map(|reading| Lane::new(reading, None, 1.));
            lanes.collect::<Vec<_>>()
        };
        let shown = |state: &HistoryState| {
            let lanes = state.live_lanes();
            lanes
                .map(|lane| (lane.id, lane.reading.clone()))
                .collect::<Vec<_>>()
        };
        let mut state = HistoryState::default();
        state.replace_lanes(&of(&["cpu", "memUsed", "disk"]));
        let before = shown(&state);
        assert_ne!(before[0].0, 1, "lanes of their own");
        state.remove_lane(before[1].0, true);
        // Brought back while it still shrinks, and after it is gone.
        state.adjust_lanes(&of(&["cpu", "memUsed", "disk"]), true);
        assert_eq!(shown(&state), before);
        state.remove_lane(before[1].0, false);
        state.adjust_lanes(&of(&["cpu", "memUsed", "disk"]), false);
        let after = shown(&state);
        assert_eq!((&after[0], &after[2]), (&before[0], &before[2]));
        assert!(state.lanes.iter().all(|lane| lane.presence() == 1.));
        // Another reading in a lane is the same lane.
        state.adjust_lanes(&of(&["cpu", "network", "disk"]), true);
        assert_eq!(state.lanes[1].id, after[1].0);
        state.adjust_lanes(&of(&["disk"]), true);
        assert_eq!(shown(&state), [before[2].clone()]);
        assert_eq!(state.lanes.len(), 3, "the others shrink away");
        state.step_lanes(std::time::Instant::now() + Duration::from_secs(1), true);
        assert_eq!(state.lanes.len(), 1);
    }
}
