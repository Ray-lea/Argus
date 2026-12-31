use std::collections::{BTreeMap, BTreeSet};

use argus_core::monitors::{
    Align, BarGraph, BarPlate, ColorMode, DEFAULT_LABEL_COLOR, DEFAULT_VALUE_COLOR, DESK_ZOOM,
    Density, DeskArrange, DeskColorMode, DeskColumns, DeskGraph, DeskGrouping, DeskLayout,
    DeskStyle, DesktopLook, DesktopMonitor, Gap, Gaps, Limit, MAX_AVERAGE, MAX_CORNER,
    MONITOR_OPACITIES, Metric, MonitorGroup, Reading, SavedLook, Separator, TASKBAR_FONT_WEIGHTS,
    TILES_WIDTH, TaskbarLook, TaskbarMonitor, TaskbarPlace, TaskbarSize, TaskbarStyle, Thresholds,
    ValueFormat, desk_name_key, font_family, normalize_hex_color, taskbar_names, taskbar_swapped,
};
use serde::{Deserialize, Serialize};

/// Kept in the order given, each entry at most once.
fn distinct<T: PartialEq>(items: Vec<T>) -> Vec<T> {
    let mut kept = Vec::with_capacity(items.len());
    for item in items {
        if !kept.contains(&item) {
            kept.push(item);
        }
    }
    kept
}

/// Changes to a monitor's gaps, by their names (`Gap::name`), one by one
/// over those saved: a width, or none for the one of its density. Boxed, as
/// the commands that carry a patch are as large as the largest.
pub type GapChanges = Box<BTreeMap<String, Option<u8>>>;

/// Changes `density` and the `gaps` over it: another density puts back
/// those set by hand, and those changed with it go over that.
fn space(
    density: Option<Density>,
    changes: Option<GapChanges>,
    gaps: &mut Gaps,
    set: impl FnOnce(Density),
) {
    if let Some(density) = density {
        *gaps = Gaps::default();
        set(density);
    }
    for (name, width) in *changes.unwrap_or_default() {
        if let Some(gap) = Gap::parse(&name) {
            gaps.set(gap, width);
        }
    }
}

/// Partial update to [`DesktopMonitor`].
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct DesktopMonitorPatch {
    pub enabled: Option<bool>,
    pub metrics: Option<Vec<Reading>>,
    pub order: Option<Vec<Metric>>,
    /// Its readings grouped by hand, in place of the groups and the readings
    /// it had; none leaves each device's a group.
    pub groups: Option<Vec<MonitorGroup>>,
    pub layout: Option<DeskLayout>,
    pub style: Option<DeskStyle>,
    pub grouping: Option<DeskGrouping>,
    pub plate: Option<DeskGrouping>,
    pub corner: Option<u8>,
    /// Which side every tile keeps its values to, and the groups that keep
    /// to another, as `graph` and `graphs`.
    pub align: Option<Align>,
    pub aligns: Option<BTreeMap<String, Option<Align>>>,
    pub topmost: Option<bool>,
    pub locked: Option<bool>,
    pub click_through: Option<bool>,
    pub card: Option<bool>,
    pub value_color_mode: Option<DeskColorMode>,
    pub value_color: Option<String>,
    pub opacity: Option<u8>,
    pub background: Option<u8>,
    pub zoom: Option<u8>,
    pub tiles_width: Option<u16>,
    pub columns: Option<DeskColumns>,
    /// How dense it is, its gaps going back to those of that density; and
    /// gaps changed over it.
    pub density: Option<Density>,
    pub gaps: Option<GapChanges>,
    /// What every tile shows beside its values; the devices that show
    /// another go back to it.
    pub graph: Option<DeskGraph>,
    /// Devices' own graphs, one by one over those saved, by group: one, or
    /// none for what every tile shows.
    pub graphs: Option<BTreeMap<String, Option<DeskGraph>>>,
    /// The same of single readings; these too go back with `graph`.
    pub drawn: Option<BTreeMap<String, Option<DeskGraph>>>,
    /// How every tile sets its readings out, and groups' own ways, as
    /// `graph` and `graphs`.
    pub arrange: Option<DeskArrange>,
    pub arranges: Option<BTreeMap<String, Option<DeskArrange>>>,
    /// Devices whose tile takes the room of two (true) or of one, one by
    /// one over those saved.
    pub widen: Option<BTreeMap<String, bool>>,
    /// Devices' and readings' own names, and pairs turned round, one by one
    /// over those saved, as in `TaskbarMonitorPatch`.
    pub retitle: Option<BTreeMap<String, Option<String>>>,
    pub rename: Option<BTreeMap<String, Option<String>>>,
    pub swap: Option<BTreeMap<String, bool>>,
    /// Readings' own colours, those shown without their units (true) or
    /// with them, and those put beside their tile's name, kept from there or
    /// (none) as it is of itself; one by one, by reading.
    pub tones: Option<BTreeMap<String, Option<String>>>,
    pub unitless: Option<BTreeMap<String, bool>>,
    pub raised: Option<BTreeMap<String, Option<bool>>>,
    /// The family to set the text in; empty for the default.
    pub font: Option<String>,
    pub format: Option<ValueFormat>,
    /// Every look of one's own, in place of those saved.
    pub looks: Option<Vec<SavedLook<DesktopLook>>>,
    pub position: Option<[i32; 2]>,
    /// Forget a manual placement. Omitting both fields leaves it alone.
    pub reset_position: bool,
}

/// Puts `changes` over what `kept` holds: a value, or none to take it out.
fn change<T>(kept: &mut BTreeMap<String, T>, changes: BTreeMap<String, Option<T>>) {
    for (key, value) in changes {
        match value {
            Some(value) => kept.insert(key, value),
            None => kept.remove(&key),
        };
    }
}

/// Puts the changes `newer` over those of a patch.
fn more<T>(changes: &mut Option<BTreeMap<String, T>>, newer: Option<BTreeMap<String, T>>) {
    if let Some(newer) = newer {
        changes.get_or_insert_default().extend(newer);
    }
}

/// Puts each key in `kept` (true) or takes it out.
fn mark(kept: &mut BTreeSet<String>, changes: BTreeMap<String, bool>) {
    for (key, on) in changes {
        if on {
            kept.insert(key);
        } else {
            kept.remove(&key);
        }
    }
}

/// `changes` under their readings as saved (`Reading::text`); those of a
/// reading this version does not know go.
fn by_reading<T>(changes: BTreeMap<String, T>) -> BTreeMap<String, T> {
    changes
        .into_iter()
        .filter_map(|(key, change)| Some((Reading::parse(&key)?.text(), change)))
        .collect()
}

/// What turns the entries of `now` into those of `then`: those `then` has,
/// and none for those it lacks.
fn back_to<T: Clone>(
    now: &BTreeMap<String, T>,
    then: &BTreeMap<String, T>,
) -> Option<BTreeMap<String, Option<T>>> {
    let gone = now.keys().map(|key| (key.clone(), None));
    let kept = then
        .iter()
        .map(|(key, value)| (key.clone(), Some(value.clone())));
    Some(gone.chain(kept).collect())
}

/// The same for the keys marked.
fn marked_as(now: &BTreeSet<String>, then: &BTreeSet<String>) -> Option<BTreeMap<String, bool>> {
    let gone = now.iter().map(|key| (key.clone(), false));
    let kept = then.iter().map(|key| (key.clone(), true));
    Some(gone.chain(kept).collect())
}

/// The gaps set by hand in `gaps`, over those of the density they go with.
fn gaps_as(gaps: &Gaps) -> Option<GapChanges> {
    let set = Gap::ALL
        .into_iter()
        .filter_map(|gap| Some((gap.name().to_owned(), Some(gaps.get(gap)?))));
    Some(Box::new(set.collect()))
}

/// Puts the readings chosen `newer` over those of a patch. New groups say
/// which readings they are of, so that readings chosen before them no longer
/// count; readings chosen after groups go into those.
fn choose(
    (metrics, groups): (&mut Option<Vec<Reading>>, &mut Option<Vec<MonitorGroup>>),
    newer: (Option<Vec<Reading>>, Option<Vec<MonitorGroup>>),
) {
    let regrouped = newer.1.as_ref().is_some_and(|groups| !groups.is_empty());
    if newer.0.is_some() || regrouped {
        *metrics = newer.0;
    }
    if newer.1.is_some() {
        *groups = newer.1;
    }
}

impl DesktopMonitorPatch {
    /// What makes a monitor that is as `now` as it was `then`, but for
    /// whether it shows and where its window is.
    pub fn restoring(now: &DesktopMonitor, then: &DesktopMonitor) -> Self {
        Self {
            metrics: Some(then.metrics.clone()),
            order: Some(then.order.clone()),
            groups: Some(then.groups.clone()),
            aligns: back_to(&BTreeMap::new(), &then.aligns),
            topmost: Some(then.topmost),
            locked: Some(then.locked),
            click_through: Some(then.click_through),
            card: Some(then.card),
            graphs: back_to(&BTreeMap::new(), &then.graphs),
            drawn: back_to(&BTreeMap::new(), &then.drawn),
            arranges: back_to(&BTreeMap::new(), &then.arranges),
            widen: marked_as(&now.wide, &then.wide),
            retitle: back_to(&now.titles, &then.titles),
            rename: back_to(&now.names, &then.names),
            swap: marked_as(&now.swapped, &then.swapped),
            tones: back_to(&now.tones, &then.tones),
            unitless: marked_as(&now.unitless, &then.unitless),
            raised: back_to(&now.raised, &then.raised),
            looks: Some(then.looks.clone()),
            ..Self::look(then.into())
        }
    }

    /// Gives a monitor `look`. What is set for all readings at once puts
    /// back what was set for single ones.
    pub fn look(look: DesktopLook) -> Self {
        Self {
            layout: Some(look.layout),
            style: Some(look.style),
            grouping: Some(look.grouping),
            plate: Some(look.plate),
            corner: Some(look.corner),
            align: Some(look.align),
            graph: Some(look.graph),
            arrange: Some(look.arrange),
            columns: Some(look.columns),
            density: Some(look.density),
            gaps: gaps_as(&look.gaps),
            tiles_width: Some(look.tiles_width),
            zoom: Some(look.zoom),
            background: Some(look.background),
            opacity: Some(look.opacity),
            font: Some(look.font),
            value_color_mode: Some(look.value_color_mode),
            value_color: Some(look.value_color),
            format: Some(look.format),
            ..Self::default()
        }
    }

    /// Puts the look of a monitor that is as `now` back to how its style
    /// comes.
    pub fn plain(now: &DesktopMonitor) -> Self {
        let mut then = now.clone();
        then.plain();
        Self::restoring(now, &then)
    }

    pub fn valid(&self) -> bool {
        self.opacity
            .is_none_or(|value| MONITOR_OPACITIES.contains(&value))
            && self.background.is_none_or(|value| value <= 100)
            && self.zoom.is_none_or(|value| DESK_ZOOM.contains(&value))
            && self
                .tiles_width
                .is_none_or(|value| TILES_WIDTH.contains(&value))
            && self.corner.is_none_or(|value| value <= MAX_CORNER)
            && self
                .format
                .is_none_or(|format| (1..=MAX_AVERAGE).contains(&format.average))
    }

    pub fn merge(&mut self, newer: Self) {
        if newer.enabled.is_some() {
            self.enabled = newer.enabled;
        }
        choose(
            (&mut self.metrics, &mut self.groups),
            (newer.metrics, newer.groups),
        );
        if newer.order.is_some() {
            self.order = newer.order;
        }
        if newer.layout.is_some() {
            self.layout = newer.layout;
        }
        if newer.style.is_some() {
            self.style = newer.style;
        }
        if newer.grouping.is_some() {
            self.grouping = newer.grouping;
        }
        if newer.plate.is_some() {
            self.plate = newer.plate;
        }
        if newer.corner.is_some() {
            self.corner = newer.corner;
        }
        if newer.align.is_some() {
            self.align = newer.align;
            self.aligns = None;
        }
        more(&mut self.aligns, newer.aligns);
        if newer.topmost.is_some() {
            self.topmost = newer.topmost;
        }
        if newer.locked.is_some() {
            self.locked = newer.locked;
        }
        if newer.click_through.is_some() {
            self.click_through = newer.click_through;
        }
        if newer.card.is_some() {
            self.card = newer.card;
        }
        if newer.value_color_mode.is_some() {
            self.value_color_mode = newer.value_color_mode;
        }
        if newer.value_color.is_some() {
            self.value_color = newer.value_color;
        }
        if newer.opacity.is_some() {
            self.opacity = newer.opacity;
        }
        if newer.background.is_some() {
            self.background = newer.background;
        }
        if newer.zoom.is_some() {
            self.zoom = newer.zoom;
        }
        if newer.tiles_width.is_some() {
            self.tiles_width = newer.tiles_width;
        }
        if newer.columns.is_some() {
            self.columns = newer.columns;
        }
        if newer.density.is_some() {
            self.density = newer.density;
            // In place of the gaps changed before.
            self.gaps = None;
        }
        if let Some(gaps) = newer.gaps {
            self.gaps.get_or_insert_default().extend(*gaps);
        }
        if newer.graph.is_some() {
            self.graph = newer.graph;
            // In place of the devices' and readings' own chosen before.
            self.graphs = None;
            self.drawn = None;
        }
        more(&mut self.graphs, newer.graphs);
        more(&mut self.drawn, newer.drawn);
        if newer.arrange.is_some() {
            self.arrange = newer.arrange;
            self.arranges = None;
        }
        more(&mut self.arranges, newer.arranges);
        more(&mut self.widen, newer.widen);
        more(&mut self.retitle, newer.retitle);
        more(&mut self.rename, newer.rename);
        more(&mut self.swap, newer.swap);
        more(&mut self.tones, newer.tones);
        more(&mut self.unitless, newer.unitless);
        more(&mut self.raised, newer.raised);
        if newer.font.is_some() {
            self.font = newer.font;
        }
        if newer.format.is_some() {
            self.format = newer.format;
        }
        if newer.looks.is_some() {
            self.looks = newer.looks;
        }
        if newer.position.is_some() || newer.reset_position {
            self.position = newer.position;
            self.reset_position = newer.reset_position;
        }
    }

    pub fn apply(self, monitor: &mut DesktopMonitor) {
        if let Some(enabled) = self.enabled {
            monitor.enabled = enabled;
        }
        if let Some(groups) = self.groups {
            monitor.set_groups(groups);
        }
        if let Some(metrics) = self.metrics {
            monitor.set_metrics(distinct(metrics));
        }
        if let Some(order) = self.order {
            monitor.order = distinct(order);
        }
        if let Some(layout) = self.layout {
            monitor.layout = layout;
        }
        if let Some(style) = self.style {
            monitor.style = style;
        }
        if let Some(grouping) = self.grouping {
            monitor.grouping = grouping;
        }
        if let Some(plate) = self.plate {
            monitor.plate = plate;
        }
        if let Some(corner) = self.corner {
            monitor.corner = corner;
        }
        if let Some(align) = self.align {
            monitor.align = align;
            monitor.aligns.clear();
        }
        change(&mut monitor.aligns, self.aligns.unwrap_or_default());
        if let Some(topmost) = self.topmost {
            monitor.topmost = topmost;
        }
        if let Some(locked) = self.locked {
            monitor.locked = locked;
        }
        if let Some(click_through) = self.click_through {
            monitor.click_through = click_through;
        }
        if let Some(card) = self.card {
            monitor.card = card;
        }
        if let Some(mode) = self.value_color_mode {
            monitor.value_color_mode = mode;
        }
        if let Some(color) = self.value_color {
            monitor.value_color =
                normalize_hex_color(&color).unwrap_or_else(|| DEFAULT_VALUE_COLOR.to_owned());
        }
        if let Some(opacity) = self.opacity {
            monitor.opacity = opacity;
        }
        if let Some(background) = self.background {
            monitor.background = background;
        }
        if let Some(zoom) = self.zoom {
            monitor.zoom = zoom;
        }
        if let Some(width) = self.tiles_width {
            monitor.tiles_width = width;
        }
        if let Some(columns) = self.columns {
            monitor.columns = columns;
        }
        space(self.density, self.gaps, &mut monitor.gaps, |density| {
            monitor.density = density;
        });
        if let Some(graph) = self.graph {
            monitor.graph = graph;
            monitor.graphs.clear();
            monitor.drawn.clear();
        }
        if let Some(graphs) = self.graphs {
            change(&mut monitor.graphs, graphs);
        }
        change(
            &mut monitor.drawn,
            by_reading(self.drawn.unwrap_or_default()),
        );
        if let Some(arrange) = self.arrange {
            monitor.arrange = arrange;
            monitor.arranges.clear();
        }
        if let Some(arranges) = self.arranges {
            change(&mut monitor.arranges, arranges);
        }
        if let Some(widen) = self.widen {
            mark(&mut monitor.wide, widen);
        }
        if let Some(retitle) = self.retitle {
            change(&mut monitor.titles, retitle);
        }
        if let Some(rename) = self.rename {
            let rename = rename
                .into_iter()
                .filter_map(|(key, name)| Some((desk_name_key(&key)?, name)))
                .collect();
            change(&mut monitor.names, rename);
        }
        if let Some(swap) = self.swap {
            mark(&mut monitor.swapped, by_reading(swap));
        }
        change(
            &mut monitor.tones,
            by_reading(self.tones.unwrap_or_default()),
        );
        mark(
            &mut monitor.unitless,
            by_reading(self.unitless.unwrap_or_default()),
        );
        change(
            &mut monitor.raised,
            by_reading(self.raised.unwrap_or_default()),
        );
        if let Some(font) = self.font {
            monitor.font = font;
        }
        if let Some(format) = self.format {
            monitor.format = format;
        }
        if let Some(looks) = self.looks {
            monitor.looks = looks;
        }
        monitor.sanitize();
        if self.position.is_some() || self.reset_position {
            monitor.position = self.position;
        }
    }
}

/// Partial update to [`TaskbarMonitor`].
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TaskbarMonitorPatch {
    pub enabled: Option<bool>,
    pub metrics: Option<Vec<Reading>>,
    pub order: Option<Vec<Metric>>,
    /// As `DesktopMonitorPatch::groups`.
    pub groups: Option<Vec<MonitorGroup>>,
    pub place: Option<TaskbarPlace>,
    /// The offset beside the tray, pixels at 100 % scale, the other side's
    /// kept.
    pub tray_offset: Option<u16>,
    /// The offset at the taskbar's start, the other side's kept.
    pub start_offset: Option<u16>,
    /// Its style, as it comes: what it draws and puts behind the readings
    /// is the style's own again.
    pub style: Option<TaskbarStyle>,
    /// What it draws of its values in place of what its style does; the
    /// readings with their own go back to it. Then those with their own,
    /// one by one over those saved: one, or none for that of the rest.
    pub graph: Option<BarGraph>,
    pub graphs: Option<BTreeMap<String, Option<BarGraph>>>,
    /// What it puts behind the readings, and the groups with something
    /// else, in the same way.
    pub plate: Option<BarPlate>,
    pub plates: Option<BTreeMap<String, Option<BarPlate>>>,
    /// Those with a graph, and with a plate, of their own go back to the
    /// rest's: a `graph` or `plate` did that before a `style` took its place
    /// (`merge`).
    pub graphs_back: bool,
    pub plates_back: bool,
    /// As `DesktopMonitorPatch`'s.
    pub tones: Option<BTreeMap<String, Option<String>>>,
    pub unitless: Option<BTreeMap<String, bool>>,
    pub looks: Option<Vec<SavedLook<TaskbarLook>>>,
    pub size: Option<TaskbarSize>,
    pub rows: Option<u8>,
    /// How dense it is, its gaps going back to those of that density; and
    /// gaps changed over it.
    pub density: Option<Density>,
    pub gaps: Option<GapChanges>,
    pub align: Option<Align>,
    /// Groups that keep to another side than `align` says, as `plates`.
    pub aligns: Option<BTreeMap<String, Option<Align>>>,
    pub separator: Option<Separator>,
    pub label_color_mode: Option<ColorMode>,
    pub label_color: Option<Box<str>>,
    pub value_color_mode: Option<ColorMode>,
    pub value_color: Option<Box<str>>,
    pub opacity: Option<u8>,
    pub card: Option<bool>,
    pub display: Option<String>,
    pub format: Option<ValueFormat>,
    /// Every reading's own name, in place of those saved.
    pub names: Option<BTreeMap<String, String>>,
    /// Readings' own names changed one by one over those saved, by reading:
    /// a name (an empty one to show none), or none for the usual one. A
    /// change that failed to save is then not saved with the next.
    pub rename: Option<BTreeMap<String, Option<String>>>,
    /// Every pair of rates shown the other way up, in place of those saved.
    pub swapped: Option<BTreeSet<String>>,
    /// Pairs of rates turned the other way up (true) or back, one by one
    /// over those saved, as `rename` changes names.
    pub swap: Option<BTreeMap<String, bool>>,
    /// The family to set the text in; empty for the default.
    pub font: Option<String>,
    pub font_weight: Option<u16>,
}

impl TaskbarMonitorPatch {
    /// What makes a monitor that is as `now` as it was `then`, but for
    /// whether it shows. One that had no place chosen keeps the one it has:
    /// there is no taking a choice back.
    pub fn restoring(now: &TaskbarMonitor, then: &TaskbarMonitor) -> Self {
        Self {
            metrics: Some(then.metrics.clone()),
            order: Some(then.order.clone()),
            groups: Some(then.groups.clone()),
            place: then.place,
            tray_offset: Some(then.offsets.of(TaskbarPlace::Tray)),
            start_offset: Some(then.offsets.of(TaskbarPlace::Start)),
            graphs: back_to(&now.graphs, &then.graphs),
            plates: back_to(&now.plates, &then.plates),
            aligns: back_to(&BTreeMap::new(), &then.aligns),
            tones: back_to(&now.tones, &then.tones),
            unitless: marked_as(&now.unitless, &then.unitless),
            looks: Some(then.looks.clone()),
            card: Some(then.card),
            display: Some(then.display.clone()),
            names: Some(then.names.clone()),
            swapped: Some(then.swapped.clone()),
            ..Self::look(then.into())
        }
    }

    /// Gives a monitor `look`.
    pub fn look(look: TaskbarLook) -> Self {
        let density = if look.compact_layout {
            Density::Compact
        } else if look.loose_layout {
            Density::Loose
        } else {
            Density::Standard
        };
        Self {
            style: Some(look.style),
            graph: look.graph,
            plate: look.plate,
            size: Some(look.size),
            rows: Some(look.rows),
            density: Some(density),
            gaps: gaps_as(&look.gaps),
            align: Some(look.align),
            separator: Some(look.separator),
            font: Some(look.font),
            font_weight: Some(look.font_weight),
            label_color_mode: Some(look.label_color_mode),
            label_color: Some(look.label_color.into()),
            value_color_mode: Some(look.value_color_mode),
            value_color: Some(look.value_color.into()),
            opacity: Some(look.opacity),
            format: Some(look.format),
            ..Self::default()
        }
    }

    /// As `DesktopMonitorPatch::plain`.
    pub fn plain(now: &TaskbarMonitor) -> Self {
        let mut then = now.clone();
        then.plain();
        Self::restoring(now, &then)
    }

    /// Sets `side`'s offset alone.
    pub fn offset(side: TaskbarPlace, offset: u16) -> Self {
        match side {
            TaskbarPlace::Tray => Self {
                tray_offset: Some(offset),
                ..Self::default()
            },
            TaskbarPlace::Start => Self {
                start_offset: Some(offset),
                ..Self::default()
            },
        }
    }

    pub fn valid(&self) -> bool {
        self.opacity
            .is_none_or(|value| MONITOR_OPACITIES.contains(&value))
            && self
                .font_weight
                .is_none_or(|value| TASKBAR_FONT_WEIGHTS.contains(&value))
            && self
                .format
                .is_none_or(|format| (1..=MAX_AVERAGE).contains(&format.average))
    }

    pub fn merge(&mut self, newer: Self) {
        if newer.enabled.is_some() {
            self.enabled = newer.enabled;
        }
        choose(
            (&mut self.metrics, &mut self.groups),
            (newer.metrics, newer.groups),
        );
        if newer.order.is_some() {
            self.order = newer.order;
        }
        if newer.place.is_some() {
            self.place = newer.place;
        }
        if newer.tray_offset.is_some() {
            self.tray_offset = newer.tray_offset;
        }
        if newer.start_offset.is_some() {
            self.start_offset = newer.start_offset;
        }
        if newer.style.is_some() {
            self.style = newer.style;
            // In place of what was drawn over the one before.
            self.graphs_back |= self.graph.take().is_some();
            self.plates_back |= self.plate.take().is_some();
        }
        if newer.graph.is_some() || newer.graphs_back {
            self.graph = newer.graph.or(self.graph);
            self.graphs_back |= newer.graphs_back;
            self.graphs = None;
        }
        more(&mut self.graphs, newer.graphs);
        if newer.plate.is_some() || newer.plates_back {
            self.plate = newer.plate.or(self.plate);
            self.plates_back |= newer.plates_back;
            self.plates = None;
        }
        more(&mut self.plates, newer.plates);
        more(&mut self.tones, newer.tones);
        more(&mut self.unitless, newer.unitless);
        if newer.looks.is_some() {
            self.looks = newer.looks;
        }
        if newer.size.is_some() {
            self.size = newer.size;
        }
        if newer.rows.is_some() {
            self.rows = newer.rows;
        }
        if newer.density.is_some() {
            self.density = newer.density;
            // In place of the gaps changed before.
            self.gaps = None;
        }
        if let Some(gaps) = newer.gaps {
            self.gaps.get_or_insert_default().extend(*gaps);
        }
        if newer.align.is_some() {
            self.align = newer.align;
            self.aligns = None;
        }
        more(&mut self.aligns, newer.aligns);
        if newer.separator.is_some() {
            self.separator = newer.separator;
        }
        if newer.label_color_mode.is_some() {
            self.label_color_mode = newer.label_color_mode;
        }
        if newer.label_color.is_some() {
            self.label_color = newer.label_color;
        }
        if newer.value_color_mode.is_some() {
            self.value_color_mode = newer.value_color_mode;
        }
        if newer.value_color.is_some() {
            self.value_color = newer.value_color;
        }
        if newer.opacity.is_some() {
            self.opacity = newer.opacity;
        }
        if newer.card.is_some() {
            self.card = newer.card;
        }
        if newer.display.is_some() {
            self.display = newer.display;
        }
        if newer.format.is_some() {
            self.format = newer.format;
        }
        if newer.names.is_some() {
            self.names = newer.names;
            // In place of the names changed one by one before.
            self.rename = None;
        }
        if let Some(rename) = newer.rename {
            self.rename.get_or_insert_default().extend(rename);
        }
        if newer.swapped.is_some() {
            self.swapped = newer.swapped;
            self.swap = None;
        }
        if let Some(swap) = newer.swap {
            self.swap.get_or_insert_default().extend(swap);
        }
        if newer.font.is_some() {
            self.font = newer.font;
        }
        if newer.font_weight.is_some() {
            self.font_weight = newer.font_weight;
        }
    }

    pub fn apply(self, monitor: &mut TaskbarMonitor) {
        if let Some(enabled) = self.enabled {
            monitor.enabled = enabled;
        }
        if let Some(groups) = self.groups {
            monitor.set_groups(groups);
        }
        if let Some(metrics) = self.metrics {
            monitor.set_metrics(distinct(metrics));
        }
        if let Some(order) = self.order {
            monitor.order = distinct(order);
        }
        if let Some(place) = self.place {
            monitor.place = Some(place);
        }
        if let Some(offset) = self.tray_offset {
            monitor.offsets = monitor.offsets.with(TaskbarPlace::Tray, offset);
        }
        if let Some(offset) = self.start_offset {
            monitor.offsets = monitor.offsets.with(TaskbarPlace::Start, offset);
        }
        if let Some(style) = self.style {
            monitor.style = style;
            (monitor.graph, monitor.plate) = (None, None);
        }
        if self.graphs_back {
            monitor.graphs.clear();
        }
        if self.plates_back {
            monitor.plates.clear();
        }
        if let Some(graph) = self.graph {
            monitor.graph = Some(graph);
            monitor.graphs.clear();
        }
        change(
            &mut monitor.graphs,
            by_reading(self.graphs.unwrap_or_default()),
        );
        if let Some(plate) = self.plate {
            monitor.plate = Some(plate);
            monitor.plates.clear();
        }
        change(&mut monitor.plates, self.plates.unwrap_or_default());
        change(
            &mut monitor.tones,
            by_reading(self.tones.unwrap_or_default()),
        );
        mark(
            &mut monitor.unitless,
            by_reading(self.unitless.unwrap_or_default()),
        );
        if let Some(looks) = self.looks {
            monitor.looks = looks;
        }
        if let Some(size) = self.size {
            monitor.size = size;
        }
        if let Some(rows) = self.rows {
            monitor.rows = rows.clamp(1, 2);
        }
        let mut gaps = monitor.gaps;
        space(self.density, self.gaps, &mut gaps, |density| {
            monitor.set_density(density);
        });
        monitor.gaps = gaps;
        if let Some(align) = self.align {
            monitor.align = align;
            monitor.aligns.clear();
        }
        change(&mut monitor.aligns, self.aligns.unwrap_or_default());
        if let Some(separator) = self.separator {
            monitor.separator = separator;
        }
        if let Some(mode) = self.label_color_mode {
            monitor.label_color_mode = mode;
        }
        if let Some(color) = self.label_color {
            monitor.label_color =
                normalize_hex_color(&color).unwrap_or_else(|| DEFAULT_LABEL_COLOR.to_owned());
        }
        if let Some(mode) = self.value_color_mode {
            monitor.value_color_mode = mode;
        }
        if let Some(color) = self.value_color {
            monitor.value_color =
                normalize_hex_color(&color).unwrap_or_else(|| DEFAULT_VALUE_COLOR.to_owned());
        }
        if let Some(opacity) = self.opacity {
            monitor.opacity = opacity;
        }
        if let Some(card) = self.card {
            monitor.card = card;
        }
        if let Some(display) = self.display {
            monitor.display = display;
        }
        if let Some(format) = self.format {
            monitor.format = format;
        }
        if let Some(names) = self.names {
            monitor.names = taskbar_names(&names);
        }
        if let Some(rename) = self.rename {
            change(&mut monitor.names, by_reading(rename));
            monitor.names = taskbar_names(&monitor.names);
        }
        if let Some(swapped) = self.swapped {
            monitor.swapped = taskbar_swapped(&swapped);
        }
        if let Some(swap) = self.swap {
            mark(&mut monitor.swapped, by_reading(swap));
            monitor.swapped = taskbar_swapped(&monitor.swapped);
        }
        if let Some(font) = self.font {
            monitor.font = font_family(&font).unwrap_or_default();
        }
        if let Some(weight) = self.font_weight {
            monitor.font_weight = weight;
        }
        monitor.sanitize();
    }
}

/// Changes to the limits: those of a metric (`Metric::name`) set, or put
/// back to the built-in ones (none); `reset` first puts back all of them.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ThresholdsPatch {
    pub reset: bool,
    pub limits: BTreeMap<String, Option<Limit>>,
}

impl ThresholdsPatch {
    /// Only metrics with limits, and limits that can be used as given.
    pub fn valid(&self) -> bool {
        self.limits
            .keys()
            .all(|name| Metric::LIMITED.iter().any(|metric| metric.name() == *name))
            && self
                .limits
                .values()
                .flatten()
                .all(|limit| limit.sanitized() == *limit)
    }

    pub fn merge(&mut self, newer: Self) {
        if newer.reset {
            // Putting all back makes the changes before it moot.
            *self = newer;
        } else {
            self.limits.extend(newer.limits);
        }
    }

    pub fn apply(self, thresholds: &mut Thresholds) {
        if self.reset {
            thresholds.0.clear();
        }
        for (name, limit) in self.limits {
            match limit.filter(|limit| *limit != Limit::default()) {
                Some(limit) => {
                    thresholds.0.insert(name, limit);
                }
                None => {
                    thresholds.0.remove(&name);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn changed(patch: DesktopMonitorPatch, monitor: &DesktopMonitor) -> DesktopMonitor {
        let mut monitor = monitor.clone();
        patch.apply(&mut monitor);
        monitor
    }

    #[test]
    fn the_last_drag_or_reset_wins_without_changing_the_rest_of_the_monitor() {
        let saved = DesktopMonitor {
            enabled: true,
            locked: true,
            position: Some([-500, 40]),
            ..Default::default()
        };
        let drag = DesktopMonitorPatch {
            position: Some([300, 200]),
            ..Default::default()
        };
        let reset = DesktopMonitorPatch {
            reset_position: true,
            ..Default::default()
        };
        let mut pending = drag.clone();
        pending.merge(reset);
        pending.merge(DesktopMonitorPatch::default());
        let mut expected = saved.clone();
        expected.position = None;
        assert_eq!(changed(pending.clone(), &saved), expected);

        pending.merge(drag);
        expected.position = Some([300, 200]);
        assert_eq!(changed(pending, &saved), expected);
    }

    /// Readings and groups changed while a change is on its way to be saved:
    /// what is saved then is as if each had been saved by itself.
    #[test]
    fn readings_and_groups_changed_one_after_the_other_are_both_kept() {
        let read = |texts: &[&str]| {
            let readings = texts.iter().map(|text| Reading::parse(text).unwrap());
            readings.collect::<Vec<_>>()
        };
        let grouped = |texts: &[&str]| DesktopMonitorPatch {
            groups: Some(vec![MonitorGroup::new("mine", read(texts))]),
            ..Default::default()
        };
        let chosen = |texts: &[&str]| DesktopMonitorPatch {
            metrics: Some(read(texts)),
            ..Default::default()
        };
        let ungrouped = DesktopMonitorPatch {
            groups: Some(Vec::new()),
            ..Default::default()
        };
        let start = DesktopMonitor::default();
        for steps in [
            [grouped(&["cpu", "gpu"]), chosen(&["cpu", "network"])],
            [chosen(&["cpu", "network"]), grouped(&["cpu", "in:network"])],
            [chosen(&["cpu", "network"]), ungrouped],
        ] {
            let mut apart = start.clone();
            let mut together = DesktopMonitorPatch::default();
            for step in steps {
                step.clone().apply(&mut apart);
                together.merge(step);
            }
            assert_eq!(changed(together, &start), apart);
            assert_eq!(apart.metrics, read(&["cpu", "network"]));
        }
    }

    /// A graph or a plate for all takes those of single readings and groups
    /// away, also where a style chosen right after it takes its place.
    #[test]
    fn a_style_after_a_graph_for_all_brings_none_of_the_single_ones_back() {
        let start = TaskbarMonitor {
            graphs: [("cpu".to_owned(), BarGraph::Curve)].into(),
            plates: [("cpu".to_owned(), BarPlate::Card)].into(),
            ..Default::default()
        };
        let for_all = TaskbarMonitorPatch {
            graph: Some(BarGraph::Bar),
            plate: Some(BarPlate::Capsule),
            ..Default::default()
        };
        let styled = TaskbarMonitorPatch {
            style: Some(TaskbarStyle::Labels),
            ..Default::default()
        };
        let single = TaskbarMonitorPatch {
            graphs: Some([("gpu".to_owned(), Some(BarGraph::Curve))].into()),
            ..Default::default()
        };
        for steps in [
            vec![for_all.clone(), styled.clone()],
            vec![for_all.clone(), styled.clone(), single.clone()],
            vec![styled.clone(), for_all.clone()],
            vec![single, styled],
        ] {
            let mut apart = start.clone();
            let mut together = TaskbarMonitorPatch::default();
            for step in steps {
                step.clone().apply(&mut apart);
                together.merge(step);
            }
            let mut merged = start.clone();
            together.clone().apply(&mut merged);
            assert_eq!(merged, apart);
            // Also where the changes waiting are merged once more.
            let mut again = TaskbarMonitorPatch::default();
            again.merge(together);
            let mut merged = start.clone();
            again.apply(&mut merged);
            assert_eq!(merged, apart);
        }
    }

    /// Every field but whether they show, and the desktop's place, goes back:
    /// a field added later and left out of the restoring patch fails here.
    #[test]
    fn a_monitor_goes_back_to_how_it_was() {
        let one = |key: &str, value: &str| BTreeMap::from([(key.to_owned(), value.to_owned())]);
        let mut gaps = Gaps::default();
        gaps.set(Gap::Groups, Some(9));
        let metrics = [Metric::Gpu, Metric::Network].map(Reading::from).to_vec();
        let groups = vec![MonitorGroup::new("gpu", metrics.clone())];
        let usual = DesktopMonitor::default();
        let changed = DesktopMonitor {
            enabled: true,
            metrics: metrics.clone(),
            order: vec![Metric::Network, Metric::Gpu],
            groups: groups.clone(),
            layout: DeskLayout::Strip,
            style: DeskStyle::Matrix,
            grouping: DeskGrouping::Rules,
            plate: DeskGrouping::Plain,
            corner: 12,
            align: Align::Center,
            aligns: [("gpu".to_owned(), Align::Right)].into(),
            topmost: !usual.topmost,
            locked: !usual.locked,
            click_through: !usual.click_through,
            card: !usual.card,
            value_color_mode: DeskColorMode::Custom,
            value_color: "#112233".into(),
            opacity: MONITOR_OPACITIES[1],
            background: 40,
            zoom: 120,
            tiles_width: 400,
            columns: DeskColumns::Double,
            density: Density::Loose,
            gaps,
            graph: DeskGraph::Bar,
            graphs: [("gpu".to_owned(), DeskGraph::None)].into(),
            drawn: [("gpu".to_owned(), DeskGraph::Ring)].into(),
            arrange: DeskArrange::Lines,
            arranges: [("gpu".to_owned(), DeskArrange::Side)].into(),
            wide: ["gpu".to_owned()].into(),
            titles: one("gpu", "Graphics"),
            names: one("network", "in"),
            swapped: ["network".to_owned()].into(),
            tones: one("gpu", "#ABCDEF"),
            unitless: ["gpu".to_owned()].into(),
            raised: [("gpu".to_owned(), true)].into(),
            font: "Consolas".into(),
            format: ValueFormat {
                brief: true,
                ..usual.format
            },
            looks: vec![SavedLook {
                name: "Mine".into(),
                look: DesktopLook::from(&usual),
            }],
            position: Some([1, 2]),
        };
        for (now, then) in [(&usual, &changed), (&changed, &usual)] {
            let mut back = now.clone();
            let patch = DesktopMonitorPatch::restoring(now, then);
            assert!(patch.valid());
            patch.apply(&mut back);
            let expected = DesktopMonitor {
                enabled: now.enabled,
                position: now.position,
                ..then.clone()
            };
            assert_eq!(back, expected);
        }

        let usual = TaskbarMonitor::default();
        let mut changed = TaskbarMonitor {
            enabled: true,
            metrics,
            order: vec![Metric::Network, Metric::Gpu],
            groups,
            place: Some(TaskbarPlace::Start),
            offsets: usual.offsets.with(TaskbarPlace::Tray, 7),
            style: TaskbarStyle::Figures,
            graph: Some(BarGraph::Bar),
            graphs: [("gpu".to_owned(), BarGraph::None)].into(),
            plate: Some(BarPlate::Card),
            plates: [("gpu".to_owned(), BarPlate::Capsule)].into(),
            aligns: [("gpu".to_owned(), Align::Center)].into(),
            tones: one("gpu", "#ABCDEF"),
            unitless: ["gpu".to_owned()].into(),
            looks: vec![SavedLook {
                name: "Mine".into(),
                look: TaskbarLook::from(&usual),
            }],
            size: TaskbarSize::Large,
            font: "Consolas".into(),
            font_weight: 700,
            rows: 1,
            compact_layout: false,
            loose_layout: true,
            gaps,
            align: Align::Right,
            separator: Separator::Dot,
            label_color_mode: ColorMode::Custom,
            label_color: "#112233".into(),
            value_color_mode: ColorMode::Custom,
            value_color: "#445566".into(),
            opacity: MONITOR_OPACITIES[1],
            card: !usual.card,
            display: "display".into(),
            format: ValueFormat {
                brief: true,
                ..usual.format
            },
            names: one("gpu", ""),
            swapped: ["network".to_owned()].into(),
        };
        let mut back = usual.clone();
        let patch = TaskbarMonitorPatch::restoring(&usual, &changed);
        assert!(patch.valid());
        patch.apply(&mut back);
        changed.enabled = false;
        assert_eq!(back, changed);
        TaskbarMonitorPatch::restoring(&back.clone(), &usual).apply(&mut back);
        let expected = TaskbarMonitor {
            place: changed.place,
            ..usual
        };
        assert_eq!(back, expected);
    }

    #[test]
    fn a_graph_for_every_device_takes_the_place_of_their_own() {
        let one = |graph| DesktopMonitorPatch {
            graphs: Some([("cpu".to_owned(), graph)].into()),
            ..Default::default()
        };
        let all = |graph| DesktopMonitorPatch {
            graph: Some(graph),
            ..Default::default()
        };
        // One device's, then every device's: the first is over.
        let mut patch = one(Some(DeskGraph::Bar));
        patch.merge(all(DeskGraph::None));
        let monitor = changed(patch, &DesktopMonitor::default());
        assert_eq!(monitor.graph_of("cpu"), DeskGraph::None);
        // The other way round, that device keeps its own.
        let mut patch = all(DeskGraph::None);
        patch.merge(one(Some(DeskGraph::Bar)));
        let monitor = changed(patch, &DesktopMonitor::default());
        assert_eq!(monitor.graph_of("cpu"), DeskGraph::Bar);
        assert_eq!(monitor.graph_of("memory"), DeskGraph::None);
        // One saved goes back to what every device shows.
        let back = changed(one(None), &monitor);
        assert_eq!(back.graph_of("cpu"), DeskGraph::None);
        assert!(back.graphs.is_empty());
    }

    #[test]
    fn devices_and_values_are_named_and_turned_one_by_one() {
        let named = |key: &str, name: Option<&str>| {
            Some(BTreeMap::from([(key.to_owned(), name.map(str::to_owned))]))
        };
        let mut patch = DesktopMonitorPatch {
            retitle: named("cpu", Some(" Processor ")),
            rename: named("network", Some("in")),
            ..Default::default()
        };
        patch.merge(DesktopMonitorPatch {
            rename: named("+network", Some("out")),
            swap: Some([("network".to_owned(), true), ("cpu".to_owned(), true)].into()),
            widen: Some([("gpu".to_owned(), true)].into()),
            ..Default::default()
        });
        assert!(patch.valid());
        let monitor = changed(patch, &DesktopMonitor::default());
        assert_eq!(monitor.titles["cpu"], "Processor");
        assert_eq!(
            monitor.names.keys().collect::<Vec<_>>(),
            ["+network", "network"]
        );
        // Only a pair turns round.
        assert_eq!(monitor.swapped, ["network".to_owned()].into());
        assert!(monitor.wide.contains("gpu"));
        let usual = DesktopMonitorPatch {
            retitle: named("cpu", None),
            rename: named("network", None),
            swap: Some([("network".to_owned(), false)].into()),
            widen: Some([("gpu".to_owned(), false)].into()),
            ..Default::default()
        };
        let monitor = changed(usual, &monitor);
        assert!(monitor.titles.is_empty() && monitor.swapped.is_empty());
        assert!(monitor.wide.is_empty());
        assert_eq!(monitor.names.len(), 1);
        // An empty name is kept: it shows none, not the usual one.
        let hidden = DesktopMonitorPatch {
            retitle: named("network", Some(" ")),
            rename: named("network", Some("")),
            ..Default::default()
        };
        let monitor = changed(hidden, &monitor);
        assert_eq!(monitor.titles["network"], "");
        assert_eq!(monitor.names["network"], "");
    }

    #[test]
    fn cards_on_hover_are_turned_off_for_one_monitor_at_a_time() {
        use argus_core::monitors::TaskbarMonitor;
        // Settings saved before the choice existed open them.
        let mut desktop: DesktopMonitor = serde_json::from_str(r#"{"enabled":true}"#).unwrap();
        let mut taskbar: TaskbarMonitor = serde_json::from_str(r#"{"enabled":true}"#).unwrap();
        assert!(desktop.card && taskbar.card);
        // A change waiting to be sent keeps it when another joins it.
        let mut off = DesktopMonitorPatch {
            card: Some(false),
            ..Default::default()
        };
        off.merge(DesktopMonitorPatch {
            locked: Some(true),
            ..Default::default()
        });
        off.apply(&mut desktop);
        assert!(!desktop.card && desktop.locked);
        let mut off = TaskbarMonitorPatch::default();
        off.merge(TaskbarMonitorPatch {
            card: Some(false),
            ..Default::default()
        });
        off.apply(&mut taskbar);
        assert!(!taskbar.card);
        // Other changes leave it as it is.
        TaskbarMonitorPatch {
            rows: Some(1),
            ..Default::default()
        }
        .apply(&mut taskbar);
        assert!(!taskbar.card);
    }

    #[test]
    fn sizes_out_of_range_are_refused() {
        let valid = |patch: DesktopMonitorPatch| patch.valid();
        for background in [0, 100] {
            assert!(valid(DesktopMonitorPatch {
                background: Some(background),
                ..Default::default()
            }));
        }
        assert!(!valid(DesktopMonitorPatch {
            background: Some(101),
            ..Default::default()
        }));
        assert!(!valid(DesktopMonitorPatch {
            zoom: Some(*DESK_ZOOM.end() + 1),
            ..Default::default()
        }));
        assert!(!valid(DesktopMonitorPatch {
            tiles_width: Some(*TILES_WIDTH.start() - 1),
            ..Default::default()
        }));
    }
}
