//! The taskbar monitor down a vertical taskbar: each reading a stack of
//! short lines across the taskbar's width, its name over its value, in each
//! of the five styles:
//!
//! - labels: the name over the value;
//! - figures: the same, the figure larger;
//! - curves: a tile per reading, its name and value over its recent curve;
//! - graphs: the same as labels, with each reading's recent curve behind its
//!   lines (and each rate of a pair with its own);
//! - capsules: a capsule per reading, a dot in its device's colour before
//!   its name.
//!
//! A pair of rates stacks its two, each under its arrow. A value too wide
//! for the column with its unit beside its figure takes the unit up to its
//! name's line ("↓ MB/s" over "12.4"), or onto a line of its own under the
//! figure where the name leaves no room for it, rather than set the name
//! too small to read; a large figure is first set up to a fifth smaller to
//! keep its unit, and a figure wider than the column is set smaller. All of
//! it follows the widest value a reading may take, so that the column
//! keeps its height as the values change. A value lies at the right of
//! its recent width, centred in the column; a large figure, itself in the
//! column's middle under its name. A curve chosen over a style lies behind
//! the lines of its reading and a bar under them; a card or a capsule goes
//! behind a group. Aligned otherwise, the lines of labels
//! and figures keep to a side of the column or its middle. A taskbar
//! narrower than 32 px (at 100 %) shows nothing.
use super::{
    Align, Band, BarGraph, BarPlate, Between, Cell, Divider, Drawn, Fonts, Gap, Group, Layout, Lit,
    Look, Mark, Meter, Paint, Pill, Reserve, Run, Shade, Shape, Spot, Style, Target, Tile, UnitSet,
    aligned, aligns, curve_paint, figure, figure_width, font_size, held, keys, label_paint,
    shape_of, size_scale, split, together, value_paint,
};
use std::time::Instant;

/// Lays out `groups` in `look` down a vertical taskbar `width` pixels wide
/// at `scale`, its sizes following the width as a horizontal taskbar's
/// follow its height (`size_scale`); labels, graphs, capsules and figures
/// keep recent widths in `reserve` when given one. Only the readings that
/// fit in `room` pixels down the taskbar show, the first ones. Nothing to
/// show, or a taskbar too narrow, leaves the layout empty (no width).
pub fn lay_out_column(
    groups: &[Group],
    width: i32,
    scale: f32,
    look: Look,
    fonts: &impl Fonts,
    mut reserve: Option<(&mut Reserve, Instant)>,
    room: i32,
) -> Layout {
    let narrow = width < (32. * scale).round() as i32;
    let scale = size_scale(width, scale) * look.size.factor();
    let layout = Layout {
        width,
        font: font_size(scale),
        opacity: look.opacity.clamp(60, 100),
        vertical: true,
        ..Layout::default()
    };
    if narrow || groups.iter().all(|group| group.cells.is_empty()) {
        return Layout {
            width: 0,
            cut: keys(groups, 0..groups.len()),
            ..layout
        };
    }
    if let Some((reserve, now)) = reserve.as_mut() {
        reserve.start(layout.font, *now);
    }
    let style = look.style;
    let (key, reserve) = match style {
        Style::Labels | Style::Graphs => ("column-labels", reserve),
        Style::Figures => ("column-figures", reserve),
        Style::Capsules => ("column-capsules", reserve),
        // A curve's tile keeps the room of its widest value, as on a
        // horizontal taskbar.
        Style::Curves => ("column-curves", None),
    };
    let px = |logical: f32| (logical * scale).round() as i32;
    let mut column = Column {
        fonts,
        reserve,
        scale,
        look,
        key: look.key(key, look.unit(0, px)),
        align: if aligns(style, true) {
            look.align
        } else {
            Align::Auto
        },
        width,
        left: 0,
        right: width,
        y: 0,
        layout,
        ends: Vec::new(),
        between: Between::new(look, true, px),
        gap: 0,
        joined: false,
        first: 0,
    };
    let pad = match style {
        Style::Labels | Style::Graphs => column.labels(groups),
        Style::Figures => column.figures(groups),
        Style::Curves => column.curves(groups),
        Style::Capsules => column.capsules(groups),
    };
    // The readings that fit, each whole (a tile or a capsule each), and
    // under them the mark counting the others, in the middle of the
    // column; where the mark leaves room for none, those that fit without
    // it.
    let count = column.ends.len();
    let mark = Mark::at(scale, i32::MAX);
    let across = width - 2 * column.px(3.);
    let gap = column.between.groups();
    let under = |fit: usize| {
        let (text, size) = mark.measure(fonts, count - fit);
        let end = column.ends[fit - 1].whole();
        (size <= across && end + gap + mark.tall + pad <= room).then_some((fit, text, size))
    };
    let fits = |fit: usize| column.ends[fit - 1].whole() + pad <= room;
    let (fit, more) = if fits(count) {
        (count, None)
    } else if let Some((fit, text, size)) = (1..count).rev().find_map(under) {
        (fit, Some((text, size)))
    } else {
        ((1..count).rev().find(|&fit| fits(fit)).unwrap_or(0), None)
    };
    column.plates(groups, fit);
    let Column {
        mut layout, ends, ..
    } = column;
    layout.cut = keys(groups, ends[fit..].iter().map(|end| end.place));
    let Some(end) = fit.checked_sub(1).and_then(|last| ends.get(last)) else {
        layout.lit.clear();
        layout.width = 0;
        return layout;
    };
    layout.height = end.whole() + pad;
    if let Some((text, size)) = more {
        let y = end.whole() + gap;
        layout.more = Some(mark.place(fonts, text, [(width - size) / 2, y], size));
        layout.height = y + mark.tall + pad;
    }
    layout.spots = spots_down(
        groups,
        &ends[..fit],
        gap,
        [width, layout.height],
        layout.more.is_some(),
    );
    layout.light_shown(groups);
    layout
}

/// Where a reading ends down the column, and the gap before it; what was
/// laid out by then, and its group's place.
struct End {
    y: i32,
    gap: i32,
    /// It goes with the reading before it.
    joined: bool,
    /// How far what lies behind it reaches below it.
    tail: i32,
    drawn: Drawn,
    place: usize,
}

impl End {
    /// Where it ends with what lies behind it.
    fn whole(&self) -> i32 {
        self.y + self.tail
    }
}

/// The spots of the readings `ends` ends (each whole, by its group's
/// place), each reaching halfway into the gaps above and below it, the
/// first from the top and the last to the bottom at `height`, or to the
/// mark `gap` under it where `more`, whose spot takes the rest.
fn spots_down(
    groups: &[Group],
    ends: &[End],
    gap: i32,
    [width, height]: [i32; 2],
    more: bool,
) -> Vec<Spot> {
    let mut spots = Vec::with_capacity(ends.len() + 1);
    let mut top = 0;
    for (index, end) in ends.iter().enumerate() {
        let bottom = match ends.get(index + 1) {
            Some(next) => end.y + next.gap / 2,
            None if more => end.whole() + gap / 2,
            None => height,
        };
        if let Some(cell) = groups.get(end.place).and_then(|group| group.cells.first()) {
            spots.push(Spot {
                target: Target::Reading(cell.key.clone()),
                reading: Target::Reading(cell.key.clone()),
                rect: [0, top, width, bottom],
            });
        }
        top = bottom;
    }
    if more {
        spots.push(Spot {
            target: Target::More,
            reading: Target::More,
            rect: [0, top, width, height],
        });
    }
    spots
}

/// The sizes of a reading's text: its name, its figure and its unit, and
/// the least its figure is set to keep its unit beside it.
#[derive(Clone, Copy)]
struct Sizes {
    name: i32,
    value: i32,
    unit: i32,
    least: i32,
    /// Its value lies in the middle of the column under its name, rather
    /// than at the right of the room it keeps.
    centred: bool,
}

/// A reading's name line: its text, set in a value's weight (a rate's
/// arrow) or a name's, how it shows, and whether a dot in its device's
/// colour comes first (capsules).
struct Name<'t> {
    text: &'t str,
    value: bool,
    paint: Paint,
    shade: Shade,
    dot: Option<Paint>,
}

/// Where a value's unit goes.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Unit {
    /// After its figure (or no unit).
    Beside,
    /// After its name, on the line above.
    Up,
    /// On a line of its own under the figure.
    Below,
}

/// How a value is set: where its unit goes, and its figure's size.
struct Fit {
    unit: Unit,
    size: i32,
}

/// Lays lines down the column from the top, each centred between `left`
/// and `right`.
struct Column<'a, F: Fonts> {
    fonts: &'a F,
    reserve: Option<(&'a mut Reserve, Instant)>,
    scale: f32,
    look: Look,
    /// The style, where a value keeps its room (`Cell::kept`).
    key: String,
    /// Which side its lines keep to; none as the style has them.
    align: Align,
    /// The column's whole width; its lines lie between `left` and `right`.
    width: i32,
    left: i32,
    right: i32,
    /// Where the next line starts.
    y: i32,
    /// What is laid out so far.
    layout: Layout,
    /// Where each reading laid out ends.
    ends: Vec<End>,
    /// The space between two readings, and what stands in it.
    between: Between,
    /// The space before the reading being laid out, and whether it goes
    /// with the one before.
    gap: i32,
    joined: bool,
    /// Where the first reading starts.
    first: i32,
}

/// A line's height for text `size` pixels high.
fn line(size: i32) -> i32 {
    (size as f32 * 1.2).round() as i32
}

/// A value's unit and its widest value's, without the space before them;
/// empty where they have none.
fn units(cell: &Cell) -> (&str, &str) {
    (
        split(&cell.value).1.trim_start(),
        split(&cell.widest).1.trim_start(),
    )
}

impl<F: Fonts> Column<'_, F> {
    fn px(&self, logical: f32) -> i32 {
        (logical * self.scale).round() as i32
    }

    /// The width of `gap` in this style.
    fn gap(&self, gap: Gap) -> i32 {
        self.px(self.look.gap(gap, true))
    }

    /// A width at the density: compact, standard and loose.
    fn dense(&self, widths: [f32; 3]) -> i32 {
        self.px(self.look.dense(widths))
    }

    /// How a unit `size` pixels high is set after its figure.
    fn unit(&self, size: i32) -> UnitSet {
        self.look.unit(size, |logical| self.px(logical))
    }

    /// How far what lies behind `group` reaches above and below it.
    fn inside(&self, group: &Group) -> i32 {
        self.px(self.look.inside(group, true))
    }

    /// Moves down over the gap before the reading of the group at `place`,
    /// if one was laid out before it, with what stands between two devices.
    fn space(&mut self, groups: &[Group], place: usize) {
        let inside = self.inside(&groups[place]);
        let Some(last) = self.ends.last() else {
            self.y += inside;
            self.first = self.y;
            return;
        };
        self.joined = together(groups, last.place, place);
        self.gap = self.between.gap(self.joined);
        if !self.joined {
            if let Some(([top, bottom], [left, right], dot)) =
                self.between.mark(last.whole(), self.width / 2)
            {
                self.layout.dividers.push(Divider {
                    rect: [left, top, right, bottom],
                    dot,
                });
            }
            self.gap += last.tail + inside;
        }
        self.y += self.gap;
    }

    /// Keeps the first `fit` readings and puts what lies behind each group
    /// of them there, across the column.
    fn plates(&mut self, groups: &[Group], fit: usize) {
        let drawn = fit.checked_sub(1).map(|last| self.ends[last].drawn);
        self.layout.keep(drawn.unwrap_or_default());
        let (left, right) = (self.px(3.), self.width - self.px(3.));
        let mut from = self.first;
        for (index, end) in self.ends[..fit].iter().enumerate() {
            if index > 0 && !end.joined {
                from = self.ends[index - 1].y + end.gap;
            }
            if self.ends[..fit]
                .get(index + 1)
                .is_some_and(|next| next.joined)
            {
                continue;
            }
            let group = &groups[end.place];
            if end.tail > 0 {
                self.layout.pills.push(Pill {
                    rect: [left, from - end.tail, right, end.whole()],
                    dot: None,
                    paint: group.paint(),
                    plate: self.look.plate(group),
                });
            }
        }
    }

    /// Makes room for the lines of `group` across the column, in labels and
    /// figures: narrower on what lies behind them.
    fn beside(&mut self, group: &Group) {
        let side = match self.look.plate(group) {
            BarPlate::None => self.px(4.),
            _ => self.px(6.),
        };
        (self.left, self.right) = (side, self.width - side);
        self.align = self.look.side(group);
    }

    /// What is drawn of `group`'s values where its lines, from `top` on, are
    /// all there is of it: a curve behind them, or a bar under them.
    fn draw(&mut self, group: &Group, top: i32) {
        let paint = curve_paint(group);
        match self.look.graph(group) {
            BarGraph::None => {}
            BarGraph::Curve => self.layout.bands.push(Band {
                curve: [self.left, top, self.right, self.y],
                history: group.history.clone(),
                paint,
            }),
            BarGraph::Bar => self.bar(group, paint),
        }
    }

    /// A bar for how far `group`'s value (or one rate of a pair) goes, under
    /// what is laid out.
    fn bar_for(&mut self, group: &Group, row: Option<usize>, paint: Paint) {
        let top = self.y + self.px(2.).max(1);
        self.y = top + self.px(3.).max(1);
        self.layout.meters.push(Meter {
            rect: [self.left, top, self.right, self.y],
            share: group.share(row),
            paint,
        });
    }

    /// A bar for how far `group`'s value goes, under what is laid out.
    fn bar(&mut self, group: &Group, paint: Paint) {
        self.bar_for(group, None, paint);
    }

    /// A reading's sizes from their logical pixels.
    fn sizes(&self, name: f32, value: f32, unit: f32, least: f32) -> Sizes {
        Sizes {
            name: self.px(name),
            value: self.px(value),
            unit: self.px(unit),
            least: self.px(least),
            centred: false,
        }
    }

    /// The baseline of text `size` high on a line `height` high from the
    /// current one's top: the capitals' middle on the line's middle.
    fn baseline(&self, height: i32, size: i32) -> i32 {
        self.y + ((height as f32 + self.fonts.cap(size)) / 2.).round() as i32
    }

    /// The largest size up to `size`, but at least 8 px at 100 %, that sets
    /// what `width` measures no wider than `room`.
    fn shrink(&self, size: i32, room: i32, width: impl Fn(i32) -> i32) -> i32 {
        let least = self.px(8.).min(size);
        let wide = width(size);
        if wide <= room {
            return size;
        }
        let mut size =
            ((size as f32 * room as f32 / wide.max(1) as f32).floor() as i32).clamp(least, size);
        while size > least && width(size) > room {
            size -= 1;
        }
        size
    }

    /// How `cell`'s value fits the column, as its widest and its present
    /// value both would: with its unit beside its figure, the figure set
    /// smaller down to `sizes.least`; else with its unit after its name,
    /// where the name's line has room for it, or on a line of its own; the
    /// figure as large as fits. A value without a unit is set as small as
    /// it needs.
    fn fit(&self, cell: &Cell, name: &Name, sizes: Sizes) -> Fit {
        let fonts = self.fonts;
        let room = self.right - self.left;
        let unit = self.unit(sizes.unit);
        let whole = |size: i32| {
            figure_width(fonts, &cell.widest, size, unit).max(figure_width(
                fonts,
                &cell.value,
                size,
                unit,
            ))
        };
        let mut size = sizes.value;
        while size > sizes.least && whole(size) > room {
            size -= 1;
        }
        let units = units(cell);
        if whole(size) <= room || (units.0.is_empty() && units.1.is_empty()) {
            return Fit {
                unit: Unit::Beside,
                size: self.shrink(size, room, whole),
            };
        }
        let size = self.shrink(sizes.value, room, |size| {
            fonts
                .width(split(&cell.widest).0, size, true)
                .max(fonts.width(split(&cell.value).0, size, true))
        });
        let up = self.name_widths(name, Some(units), sizes, sizes.name).0 <= room;
        Fit {
            unit: if up { Unit::Up } else { Unit::Below },
            size,
        }
    }

    /// One reading: its name's line (with its unit, when the value is too
    /// wide for it beside the figure and the name leaves room), then its
    /// value's, then its unit's when it has a line of its own. The dot's
    /// centre and radius, when its name has one.
    fn reading(
        &mut self,
        cell: &Cell,
        name: Name,
        paint: Paint,
        sizes: Sizes,
    ) -> Option<([f32; 2], f32)> {
        let fit = self.fit(cell, &name, sizes);
        let unit = (fit.unit == Unit::Up).then(|| units(cell));
        let dot = self.name_line(&name, unit, paint, sizes);
        self.value_line(cell, &fit, paint, sizes);
        if fit.unit == Unit::Below {
            self.unit_line(cell, paint, sizes);
        }
        dot
    }

    /// A name's line `size` high, with `unit` after it: its width, the
    /// name's width and the unit's size (as much smaller as the name).
    fn name_widths(
        &self,
        name: &Name,
        unit: Option<(&str, &str)>,
        sizes: Sizes,
        size: i32,
    ) -> (i32, i32, i32) {
        let (dot, dot_gap, unit_gap) = self.name_gaps(name);
        let unit_size = (sizes.unit * size + sizes.name / 2) / sizes.name.max(1);
        let text = self.fonts.width(name.text, size, name.value);
        let unit = unit.map_or(0, |(now, widest)| {
            self.fonts
                .width(now, unit_size, true)
                .max(self.fonts.width(widest, unit_size, true))
        });
        // The dot, the name and the unit, each that shows a gap after the
        // one before.
        let mut total = dot;
        if text > 0 {
            total += if dot > 0 { dot_gap } else { 0 } + text;
        }
        if unit > 0 {
            total += match (dot > 0, text > 0) {
                (_, true) => unit_gap,
                (true, false) => dot_gap,
                (false, false) => 0,
            } + unit;
        }
        (total, text, unit_size)
    }

    /// A name's dot (none without one), the gap after it and the gap
    /// before a unit.
    fn name_gaps(&self, name: &Name) -> (i32, i32, i32) {
        (
            name.dot.map_or(0, |_| self.px(6.)),
            self.px(4.),
            self.px(3.),
        )
    }

    /// Where a line `width` wide starts across the column.
    fn across(&self, width: i32) -> i32 {
        aligned(self.align, [self.left, self.right], width)
    }

    /// A name's line: a dot, the name, and the unit taken up from the
    /// value, centred together as the widest unit would be (so the name
    /// stays put as the unit changes); a name too wide alone is set
    /// smaller.
    fn name_line(
        &mut self,
        name: &Name,
        unit: Option<(&str, &str)>,
        unit_paint: Paint,
        sizes: Sizes,
    ) -> Option<([f32; 2], f32)> {
        let height = line(sizes.name);
        if name.text.is_empty() && name.dot.is_none() && unit.is_none() {
            return None;
        }
        let room = self.right - self.left;
        let (dot, dot_gap, unit_gap) = self.name_gaps(name);
        let size = self.shrink(sizes.name, room, |size| {
            self.name_widths(name, unit, sizes, size).0
        });
        let (total, text, unit_size) = self.name_widths(name, unit, sizes, size);
        let baseline = self.baseline(height, size);
        let mut x = self.across(total);
        let mut centre = None;
        if dot > 0 {
            let radius = dot as f32 / 2.;
            centre = Some((
                [x as f32 + radius, self.y as f32 + height as f32 / 2.],
                radius,
            ));
            x += dot + dot_gap;
        }
        if text > 0 {
            self.layout.runs.push(Run {
                text: name.text.to_owned(),
                x,
                baseline,
                size,
                value: name.value,
                paint: name.paint,
                shade: name.shade,
            });
            x += text + unit_gap;
        }
        if let Some((now, _)) = unit.filter(|(now, _)| !now.is_empty()) {
            self.layout.runs.push(Run {
                text: now.to_owned(),
                x,
                baseline,
                size: unit_size,
                value: true,
                paint: unit_paint,
                shade: Shade::Unit,
            });
        }
        self.y += height;
        centre
    }

    /// A value's line: its figure, with its unit unless that has a line of
    /// its own, at the right of the room the value keeps, which is centred;
    /// or itself centred (`Sizes::centred`) or aligned.
    fn value_line(&mut self, cell: &Cell, fit: &Fit, paint: Paint, sizes: Sizes) {
        let height = line(sizes.value);
        let fonts = self.fonts;
        let unit = self.unit(sizes.unit);
        let alone = fit.unit != Unit::Beside;
        let shown = |value: &str| {
            if alone {
                fonts.width(split(value).0, fit.size, true)
            } else {
                figure_width(fonts, value, fit.size, unit)
            }
        };
        let (now, widest) = (shown(&cell.value), shown(&cell.widest));
        let room = if sizes.centred || self.align != Align::Auto {
            now
        } else {
            let room = held(&mut self.reserve, cell.kept(&self.key), now, widest);
            room.kept.min(self.right - self.left)
        };
        let right = self.across(room) + room;
        let baseline = self.baseline(height, fit.size);
        if alone {
            self.layout.runs.push(Run {
                text: split(&cell.value).0.to_owned(),
                x: right - now,
                baseline,
                size: fit.size,
                value: true,
                paint,
                shade: cell.value_shade(),
            });
        } else {
            figure(
                &mut self.layout.runs,
                fonts,
                cell,
                right,
                baseline,
                fit.size,
                unit,
                paint,
            );
        }
        self.y += height;
    }

    /// A unit's line of its own, under its figure: centred, smaller and
    /// quieter, as beside it. An unknown value shows none, but keeps the
    /// line.
    fn unit_line(&mut self, cell: &Cell, paint: Paint, sizes: Sizes) {
        let height = line(sizes.unit);
        let unit = units(cell).0;
        if !unit.is_empty() {
            let width = self.fonts.width(unit, sizes.unit, true);
            self.layout.runs.push(Run {
                text: unit.to_owned(),
                x: self.across(width),
                baseline: self.baseline(height, sizes.unit),
                size: sizes.unit,
                value: true,
                paint,
                shade: Shade::Unit,
            });
        }
        self.y += height;
    }

    /// A pair of rates, each under its arrow, a little apart; when `draw`
    /// is set, each rate gets its own curve behind its lines or bar under
    /// them.
    fn rates_drawn(&mut self, group: &Group, sizes: Sizes, draw: bool) {
        let graph = if draw {
            self.look.graph(group)
        } else {
            BarGraph::None
        };
        for (row, cell) in group.cells.iter().enumerate() {
            if row > 0 {
                self.y += self.px(self.look.gap_or(Gap::Within, [1., 3., 5.]));
            }
            let row_top = self.y;
            let (lbl_paint, lbl_shade) = label_paint(self.look, group);
            let name = Name {
                text: &cell.label,
                value: true,
                paint: lbl_paint,
                shade: lbl_shade,
                dot: None,
            };
            self.reading(cell, name, value_paint(cell, group, self.look), sizes);
            let paint = Paint::of(cell.level).unwrap_or(group.paint());
            match graph {
                BarGraph::None => {}
                BarGraph::Curve => {
                    let history = group.pair.get(row).unwrap_or(&group.history);
                    self.layout.bands.push(Band {
                        curve: [self.left, row_top, self.right, self.y],
                        history: history.clone(),
                        paint,
                    });
                }
                BarGraph::Bar => self.bar_for(group, Some(row), paint),
            }
        }
    }

    /// A pair of rates, each under its arrow, a
    /// little apart.
    fn rates(&mut self, group: &Group, sizes: Sizes) {
        self.rates_drawn(group, sizes, false);
    }

    /// The reading of the group at `place` laid out: where it ends, for the
    /// column to end there.
    fn ended(&mut self, place: usize, group: &Group) {
        self.ends.push(End {
            y: self.y,
            gap: self.gap,
            joined: self.joined,
            tail: self.inside(group),
            drawn: self.layout.drawn(),
            place,
        });
    }

    /// Notes what lights up of `group`'s reading under the pointer.
    fn light(&mut self, group: &Group, rect: [i32; 4], shape: Shape) {
        if let Some(first) = group.cells.first() {
            self.layout.lit.push(Lit {
                target: Target::Reading(first.key.clone()),
                reading: Target::Reading(first.key.clone()),
                rect,
                shape,
            });
        }
    }

    /// Notes that the text of `group`'s reading, from `top` down to the
    /// line laid out last, lights up under the pointer across the column
    /// and a little above and below, no further than halfway to the next
    /// reading.
    fn light_text(&mut self, group: &Group, top: i32) {
        let around = self.px(4.).min(self.between.least() / 2);
        let side = match self.look.plate(group) {
            BarPlate::None => 0,
            _ => self.px(3.),
        };
        let rect = [side, top - around, self.width - side, self.y + around];
        self.light(group, rect, Shape::Button);
    }

    /// Labels: a name over its value. The padding
    /// at the column's ends.
    fn labels(&mut self, groups: &[Group]) -> i32 {
        let sizes = self.sizes(12., 14., 11., 14.);
        let pad = self.gap(Gap::Edge);
        self.y = pad;
        let mut before: Option<&Cell> = None;
        for (place, group) in groups
            .iter()
            .enumerate()
            .filter(|(_, group)| !group.cells.is_empty())
        {
            self.space(groups, place);
            self.beside(group);
            let top = self.y;
            match group.cells.as_slice() {
                [cell] => {
                    let (paint, shade) = label_paint(self.look, group);
                    let name = Name {
                        text: cell.tag_after(before),
                        value: false,
                        paint,
                        shade,
                        dot: None,
                    };
                    self.reading(cell, name, value_paint(cell, group, self.look), sizes);
                    self.draw(group, top);
                }
                _ => self.rates_drawn(group, sizes, true),
            }
            self.light_text(group, top);
            before = group.cells.last();
            self.ended(place, group);
        }
        pad
    }

    /// Figures: a small name over a large figure; a
    /// pair of rates as labels set them. The padding at the column's ends.
    fn figures(&mut self, groups: &[Group]) -> i32 {
        // A large figure is set up to a fifth smaller to keep its unit
        // beside it.
        let large = Sizes {
            centred: true,
            ..self.sizes(11., 20., 12., 16.)
        };
        let body = self.sizes(12., 14., 11., 14.);
        let pad = self.gap(Gap::Edge);
        self.y = pad;
        for (place, group) in groups
            .iter()
            .enumerate()
            .filter(|(_, group)| !group.cells.is_empty())
        {
            self.space(groups, place);
            self.beside(group);
            let top = self.y;
            match group.cells.as_slice() {
                [cell] => {
                    let (lbl_paint, lbl_shade) = label_paint(self.look, group);
                    let name = Name {
                        text: cell.tag(),
                        value: false,
                        paint: lbl_paint,
                        shade: lbl_shade,
                        dot: None,
                    };
                    self.reading(cell, name, value_paint(cell, group, self.look), large);
                }
                _ => self.rates(group, body),
            }
            self.draw(group, top);
            self.light_text(group, top);
            self.ended(place, group);
        }
        pad
    }

    /// Curves: a tile per reading, its name and value over its recent
    /// curve; a pair of rates over theirs. The padding at the column's
    /// ends.
    fn curves(&mut self, groups: &[Group]) -> i32 {
        let sizes = self.sizes(11., 13., 11., 13.);
        let (side, inside, pad, curve) = (
            self.px(3.),
            self.px(3.),
            self.gap(Gap::Edge),
            self.dense([10., 14., 16.]),
        );
        let (left, right) = (side, self.right - side);
        (self.left, self.right) = (left + inside, right - inside);
        self.y = pad;
        for (place, group) in groups
            .iter()
            .enumerate()
            .filter(|(_, group)| !group.cells.is_empty())
        {
            self.space(groups, place);
            let top = self.y;
            let (graph, plate) = (self.look.graph(group), self.look.plate(group));
            // Its text keeps clear of a capsule's round ends.
            let ends = match plate {
                BarPlate::Capsule => self.dense([8., 11., 14.]),
                _ => self.dense([2., 4., 6.]),
            };
            self.y += ends;
            match group.cells.as_slice() {
                [cell] => {
                    let (lbl_paint, lbl_shade) = label_paint(self.look, group);
                    let name = Name {
                        text: cell.tag(),
                        value: false,
                        paint: lbl_paint,
                        shade: lbl_shade,
                        dot: None,
                    };
                    self.reading(cell, name, value_paint(cell, group, self.look), sizes);
                }
                _ => self.rates(group, sizes),
            }
            let from = self.y;
            let paint = curve_paint(group);
            let round = match (graph, plate) {
                (BarGraph::Curve, BarPlate::Capsule) => {
                    self.y += curve + self.px(4.);
                    self.px(8.)
                }
                (BarGraph::Curve, _) => {
                    self.y += curve;
                    1
                }
                (BarGraph::Bar, _) => {
                    self.bar(group, paint);
                    self.y += ends;
                    1
                }
                (BarGraph::None, _) => {
                    self.y += ends;
                    1
                }
            };
            self.layout.tiles.push(Tile {
                rect: [left, top, right, self.y],
                curve: [left + round, from, right - round, self.y - round],
                history: if graph == BarGraph::Curve {
                    group.history.clone()
                } else {
                    Vec::new()
                },
                paint,
                plate,
            });
            let shape = shape_of(plate, Shape::Tile);
            self.light(group, [left, top, right, self.y], shape);
            self.ended(place, group);
        }
        pad
    }

    /// Capsules: a capsule per reading, a dot in its device's colour
    /// before its name over its value; a pair of rates share one, each
    /// under its arrow. The padding at the column's ends.
    fn capsules(&mut self, groups: &[Group]) -> i32 {
        let sizes = self.sizes(11., 14., 11., 14.);
        let (side, inside, pad, ends) = (
            self.px(3.),
            self.px(3.),
            self.gap(Gap::Edge),
            self.dense([4., 7., 9.]),
        );
        let (left, right) = (side, self.right - side);
        (self.left, self.right) = (left + inside, right - inside);
        self.y = pad;
        for (place, group) in groups
            .iter()
            .enumerate()
            .filter(|(_, group)| !group.cells.is_empty())
        {
            self.space(groups, place);
            let top = self.y;
            self.y += ends;
            // The dot keeps the device's colour even when the value is amber.
            let paint = group.paint();
            let dot = match group.cells.as_slice() {
                [cell] => {
                    let (lbl_paint, lbl_shade) = label_paint(self.look, group);
                    let name = Name {
                        text: cell.tag(),
                        value: false,
                        paint: lbl_paint,
                        shade: lbl_shade,
                        dot: Some(paint),
                    };
                    self.reading(cell, name, value_paint(cell, group, self.look), sizes)
                }
                _ => {
                    self.rates(group, sizes);
                    None
                }
            };
            self.draw(group, top + ends);
            self.y += ends;
            let plate = self.look.plate(group);
            self.layout.pills.push(Pill {
                rect: [left, top, right, self.y],
                dot,
                paint,
                plate,
            });
            let shape = shape_of(plate, Shape::Button);
            self.light(group, [left, top, right, self.y], shape);
            self.ended(place, group);
        }
        pad
    }
}

#[cfg(test)]
mod tests {
    use super::lay_out_column as lay_out_in;
    use crate::taskbar_layout::{
        Cell, Fonts, Group, Layout, Look, Paint, Reserve, Run, Shade, Tone,
    };
    use argus_core::monitors::{TaskbarSize, TaskbarStyle as Style};
    use std::time::{Duration, Instant};

    fn look(style: Style) -> Look {
        Look {
            style,
            ..Look::default()
        }
    }

    /// Laid out with all the room it takes.
    fn lay_out_column(
        groups: &[Group],
        width: i32,
        scale: f32,
        style: Style,
        fonts: &Scaled,
        reserve: Option<(&mut Reserve, Instant)>,
    ) -> Layout {
        lay_out_in(groups, width, scale, look(style), fonts, reserve, i32::MAX)
    }

    #[test]
    fn only_the_first_readings_that_fit_the_room_show() {
        let groups = readings("41%", "12.4 MB/s");
        for style in STYLES {
            let whole = lay_out_column(&groups, 48, 1., style, &Scaled, None);
            // Room for all but the last reading by a pixel: the rates go,
            // their tile or capsule with them.
            let short = lay_out_in(
                &groups,
                48,
                1.,
                look(style),
                &Scaled,
                None,
                whole.height - 1,
            );
            assert!(short.width > 0 && short.height < whole.height, "{style:?}");
            assert!(short.runs.iter().all(|run| run.text != "↓"), "{style:?}");
            assert_eq!(short.runs, whole.runs[..short.runs.len()], "{style:?}");
            assert_eq!(
                short.tiles.len() + short.pills.len(),
                whole.tiles.len().min(2) + whole.pills.len().min(2)
            );
            // Exactly its height holds it all; too little for one, none.
            assert_eq!(
                lay_out_in(&groups, 48, 1., look(style), &Scaled, None, whole.height),
                whole
            );
            assert_eq!(
                lay_out_in(&groups, 48, 1., look(style), &Scaled, None, 20).width,
                0
            );
        }
        // Labels: CPU ends at 6 + 31, and with its padding takes 43.
        let one = lay_out_in(&groups, 48, 1., look(Style::Labels), &Scaled, None, 43);
        assert_eq!((one.height, one.runs.len()), (43, 3));
    }

    #[test]
    fn under_the_readings_that_fit_a_mark_counts_the_others() {
        let groups = readings("41%", "12.4 MB/s");
        for style in STYLES {
            let whole = lay_out_column(&groups, 48, 1., style, &Scaled, None);
            assert!(whole.cut.is_empty() && whole.more.is_none(), "{style:?}");
            let short = lay_out_in(
                &groups,
                48,
                1.,
                look(style),
                &Scaled,
                None,
                whole.height - 1,
            );
            assert_eq!(short.cut, ["network"], "{style:?}");
            let more = short.more.as_ref().expect("a mark");
            assert_eq!(more.run.text, "+1");
            // Under the last reading shown, in the middle of the width.
            let [left, top, right, bottom] = more.rect;
            assert!((left + right - 48).abs() <= 1, "{style:?}");
            assert!(bottom < short.height && short.height < whole.height);
            assert!(short.runs.iter().all(|run| run.baseline < top), "{style:?}");
        }
        // Room for CPU alone: it shows without the mark, which would leave
        // room for none.
        let one = lay_out_in(&groups, 48, 1., look(Style::Labels), &Scaled, None, 43);
        assert_eq!(one.cut, ["RAM", "network"]);
        assert_eq!(one.more, None);
        // Room for none: every reading is cut.
        let none = lay_out_in(&groups, 48, 1., look(Style::Labels), &Scaled, None, 20);
        assert_eq!(none.cut, ["CPU", "RAM", "network"]);
    }

    #[test]
    fn spots_stack_the_readings_and_the_mark_down_the_column() {
        use super::Target;
        let groups = readings("41%", "12.4 MB/s");
        let reading = |key: &str| Some(Target::Reading(key.into()));
        for style in STYLES {
            let whole = lay_out_column(&groups, 48, 1., style, &Scaled, None);
            // Every point of the column lies in one, the first from the top
            // and the last to the bottom.
            for y in 0..whole.height {
                assert!(whole.at(0, y).is_some() && whole.at(47, y).is_some());
            }
            assert_eq!(whole.at(24, 0).cloned(), reading("CPU"), "{style:?}");
            let last = whole.at(24, whole.height - 1).cloned();
            assert_eq!(last, reading("network"), "{style:?}");
            assert_eq!(whole.at(24, whole.height), None);
            // The mark's spot under the readings that fit.
            let room = whole.height - 1;
            let short = lay_out_in(&groups, 48, 1., look(style), &Scaled, None, room);
            let mark = short.at(24, short.height - 1);
            assert_eq!(mark, Some(&Target::More), "{style:?}");
        }
    }

    #[test]
    fn a_reading_lights_up_across_the_column_or_its_own_tile_or_capsule() {
        use super::{Shape, Target};
        let groups = readings("41%", "12.4 MB/s");
        let reading = |key: &str| Target::Reading(key.into());
        for style in STYLES {
            let whole = lay_out_column(&groups, 48, 1., style, &Scaled, None);
            for key in ["CPU", "network"] {
                let lit = whole.lit(&reading(key)).unwrap();
                let [_, top, _, bottom] = whole.span(&reading(key)).unwrap();
                let [lit_left, lit_top, lit_right, lit_bottom] = lit.bounds();
                assert!(top <= lit_top && lit_bottom <= bottom, "{style:?} {key}");
                match style {
                    Style::Curves => assert_eq!(lit.shape, Shape::Tile),
                    Style::Capsules => assert_eq!(lit.shape, Shape::Pill),
                    // Across the whole width: the drawing keeps it clear of
                    // the taskbar's edges.
                    _ => assert_eq!(
                        (lit.shape, lit_left, lit_right),
                        (Shape::Button, 0, 48),
                        "{style:?}"
                    ),
                }
            }
            assert!(whole.lit(&Target::More).is_none(), "{style:?}");
            // A pixel short: the rates are cut and light up no more; the
            // mark lights up its own fill.
            let room = whole.height - 1;
            let short = lay_out_in(&groups, 48, 1., look(style), &Scaled, None, room);
            assert_eq!(short.lit(&reading("network")), None, "{style:?}");
            let mark = short.lit(&Target::More).unwrap();
            assert_eq!(mark.rects, [short.more.as_ref().unwrap().rect], "{style:?}");
        }
        let curves = lay_out_column(&groups, 48, 1., Style::Curves, &Scaled, None);
        let tile = curves.lit(&reading("CPU")).unwrap();
        assert_eq!(tile.rects, [curves.tiles[0].rect]);
        let capsules = lay_out_column(&groups, 48, 1., Style::Capsules, &Scaled, None);
        let pill = capsules.lit(&reading("network")).unwrap();
        assert_eq!(pill.rects, [capsules.pills[2].rect]);
    }

    #[test]
    fn readings_of_one_device_down_the_column_light_up_as_one() {
        use super::{Shape, Target};
        let reading = |key: &str| Target::Reading(key.into());
        let keyed = |label: &str, key: &str, tone: Tone| {
            let mut group = single(label, "41%", "100%", tone);
            group.cells[0].key = key.into();
            group
        };
        let groups = vec![
            keyed("CPU", "cpu", Tone::Cpu),
            keyed("Temp", "cpuTemperature", Tone::Cpu),
            keyed("RAM", "memory", Tone::Memory),
        ];
        let labels = lay_out_column(&groups, 48, 1., Style::Labels, &Scaled, None);
        let cpu = labels.span(&reading("cpu")).unwrap();
        assert_eq!(labels.span(&reading("cpuTemperature")), Some(cpu));
        assert_eq!(labels.at(24, cpu[3] - 1), Some(&reading("cpu")));
        assert_eq!(labels.at(24, cpu[3]), Some(&reading("memory")));
        // The two readings' lines and the gap between them: one shape.
        let lit = labels.lit(&reading("cpuTemperature")).unwrap();
        assert_eq!(
            (lit.target.clone(), lit.shape),
            (reading("cpu"), Shape::Button)
        );
        assert_eq!(lit.rects.len(), 3);
        let [first, second, gap] = [lit.rects[0], lit.rects[1], lit.rects[2]];
        assert_eq!((gap[1], gap[3]), (first[3], second[1]));
        assert_eq!((gap[0], gap[2]), (0, 48));
        // Capsules keep apart, lit together.
        let capsules = lay_out_column(&groups, 48, 1., Style::Capsules, &Scaled, None);
        let pills = capsules.lit(&reading("cpu")).unwrap();
        assert_eq!(
            pills.rects,
            [capsules.pills[0].rect, capsules.pills[1].rect]
        );
    }

    /// Every character `size` × 0.6 wide; capitals 0.7 of the size high.
    struct Scaled;

    impl Fonts for Scaled {
        fn width(&self, text: &str, size: i32, _value: bool) -> i32 {
            text.chars().count() as i32 * size * 6 / 10
        }

        fn cap(&self, size: i32) -> f32 {
            size as f32 * 0.7
        }
    }

    fn single(label: &str, value: &str, widest: &str, tone: Tone) -> Group {
        Group {
            cells: vec![Cell {
                label: label.into(),
                key: label.into(),
                value: value.into(),
                widest: widest.into(),
                ..Cell::default()
            }],
            tone,
            history: vec![0.2, 0.6, 0.4],
            ..Group::default()
        }
    }

    fn rates(down: &str, up: &str) -> Group {
        let rate = |label: &str, value: &str| Cell {
            label: label.into(),
            key: "network".into(),
            value: value.into(),
            widest: "999.9 MB/s".into(),
            ..Cell::default()
        };
        Group {
            cells: vec![rate("↓", down), rate("↑", up)],
            tone: Tone::Network,
            history: vec![0.1, 0.3],
            ..Group::default()
        }
    }

    fn readings(cpu: &str, down: &str) -> Vec<Group> {
        vec![
            single("CPU", cpu, "100%", Tone::Cpu),
            single("RAM", "72%", "100%", Tone::Memory),
            rates(down, "860 KB/s"),
        ]
    }

    fn run<'a>(layout: &'a Layout, text: &str) -> &'a Run {
        layout
            .runs
            .iter()
            .find(|run| run.text == text)
            .unwrap_or_else(|| panic!("no run {text:?} in {:?}", layout.runs))
    }

    fn right(run: &Run) -> i32 {
        run.x + Scaled.width(&run.text, run.size, run.value)
    }

    const STYLES: [Style; 5] = [
        Style::Labels,
        Style::Graphs,
        Style::Figures,
        Style::Curves,
        Style::Capsules,
    ];

    #[test]
    fn readings_stack_a_name_over_its_value_across_the_width() {
        let layout = lay_out_column(
            &readings("41%", "12.4 MB/s"),
            48,
            1.,
            Style::Labels,
            &Scaled,
            None,
        );
        assert!(layout.vertical);
        assert_eq!(layout.width, 48);
        // The name centred: "CPU" 21 px at 12 px in 48.
        let name = run(&layout, "CPU");
        assert_eq!(
            (name.x, name.size, name.paint),
            (13, 12, Paint::Tone(Tone::Cpu))
        );
        // Its value under it, the widest "100%" (25 + 6) centred and the
        // value at its right.
        let figure = run(&layout, "41");
        assert!(figure.baseline > name.baseline);
        assert_eq!(right(run(&layout, "%")), (48 + 31) / 2);
        assert_eq!(figure.size, 14);
        // Lines of 14 and 17 px, 6 px from the top, 3 apart.
        assert_eq!(name.baseline, 6 + 11);
        assert_eq!(run(&layout, "RAM").baseline, 6 + 14 + 17 + 3 + 11);
        // Every run inside the column, 4 px from its edges.
        for run in &layout.runs {
            assert!(run.x >= 4 && right(run) <= 44, "{run:?}");
        }
        // Six lines and the pair's 3 px apart: two readings, two rates.
        assert_eq!(layout.height, 6 + 4 * (14 + 17) + 3 + 3 + 3 + 6);
    }

    #[test]
    fn a_rate_too_wide_for_its_unit_takes_it_up_beside_its_arrow() {
        let layout = lay_out_column(
            &readings("41%", "12.4 MB/s"),
            48,
            1.,
            Style::Labels,
            &Scaled,
            None,
        );
        let (arrow, unit) = (run(&layout, "↓"), run(&layout, "MB/s"));
        assert_eq!(arrow.baseline, unit.baseline);
        assert_eq!(
            (arrow.paint, unit.shade),
            (Paint::Tone(Tone::Network), Shade::Unit)
        );
        // The figure alone below, set smaller: the widest "999.9" is 42 px
        // at 14 px, 39 at 13.
        let figure = run(&layout, "12.4");
        assert!(figure.baseline > arrow.baseline);
        assert_eq!(figure.size, 13);
        assert_eq!(right(figure), (48 + 39) / 2);
        // A wider taskbar has room for the unit beside it, everything set
        // a quarter larger.
        let wide = lay_out_column(
            &readings("41%", "12.4 MB/s"),
            120,
            1.,
            Style::Labels,
            &Scaled,
            None,
        );
        assert_eq!(run(&wide, "12.4").size, 18);
        assert!(run(&wide, " MB/s").baseline > run(&wide, "↓").baseline);
        assert_eq!(run(&wide, " MB/s").baseline, run(&wide, "12.4").baseline);
    }

    #[test]
    fn changing_values_keep_the_column_and_its_names_where_they_are() {
        for style in STYLES {
            let calm = lay_out_column(&readings("1%", "0 KB/s"), 48, 1., style, &Scaled, None);
            let busy = lay_out_column(
                &readings("100%", "999.9 MB/s"),
                48,
                1.,
                style,
                &Scaled,
                None,
            );
            assert_eq!(calm.height, busy.height, "{style:?}");
            assert_eq!(
                calm.tiles.iter().map(|tile| tile.rect).collect::<Vec<_>>(),
                busy.tiles.iter().map(|tile| tile.rect).collect::<Vec<_>>()
            );
            assert_eq!(calm.pills, busy.pills, "{style:?}");
            for text in ["↓", "↑"] {
                assert_eq!(run(&calm, text).x, run(&busy, text).x, "{style:?} {text}");
            }
        }
    }

    #[test]
    fn the_right_edge_tracks_the_recent_maximum_in_a_vertical_column() {
        let mut reserve = Reserve::default();
        let start = Instant::now();
        let mut lay = |cpu: &str, seconds: u64| {
            lay_out_column(
                &[single("CPU", cpu, "100%", Tone::Cpu)],
                48,
                1.,
                Style::Labels,
                &Scaled,
                Some((&mut reserve, start + Duration::from_secs(seconds))),
            )
        };
        // The 14 px slot expands to 31 px, then shrinks after a minute.
        assert_eq!(right(run(&lay("7%", 0), "%")), (48 + 14) / 2);
        assert_eq!(right(run(&lay("100%", 5), "%")), (48 + 31) / 2);
        assert_eq!(right(run(&lay("7%", 30), "%")), (48 + 31) / 2);
        assert_eq!(right(run(&lay("7%", 66), "%")), (48 + 14) / 2);
    }

    #[test]
    fn tiles_and_capsules_fill_the_width_one_under_another() {
        let groups = readings("41%", "12.4 MB/s");
        let curves = lay_out_column(&groups, 48, 1., Style::Curves, &Scaled, None);
        assert_eq!(curves.tiles.len(), 3);
        for pair in curves.tiles.windows(2) {
            assert_eq!(pair[1].rect[1] - pair[0].rect[3], 2);
        }
        let tile = &curves.tiles[0];
        assert_eq!((tile.rect[0], tile.rect[2]), (3, 45));
        // The curve along the tile's bottom, under the text.
        assert_eq!(tile.curve[3], tile.rect[3] - 1);
        assert!(
            curves
                .runs
                .iter()
                .filter(|run| run.baseline < tile.rect[3])
                .all(|run| run.baseline <= tile.curve[1])
        );
        assert_eq!(curves.height, curves.tiles[2].rect[3] + 4);
        let capsules = lay_out_column(&groups, 48, 1., Style::Capsules, &Scaled, None);
        assert_eq!(capsules.pills.len(), 3);
        // A dot before a reading's name, none for rates.
        let (dot, radius) = capsules.pills[0].dot.unwrap();
        assert_eq!(radius, 3.);
        assert!(dot[0] + radius < run(&capsules, "CPU").x as f32);
        assert!(capsules.pills[2].dot.is_none());
    }

    #[test]
    fn figures_set_the_figure_as_large_as_fits() {
        let layout = lay_out_column(
            &readings("41%", "1 KB/s"),
            48,
            1.,
            Style::Figures,
            &Scaled,
            None,
        );
        // "100" at 20 px (36) and "%" at 12 (7) would take 43 of 40: the
        // figure is set at 18 px (32), its unit kept beside it.
        assert_eq!(run(&layout, "41").size, 18);
        assert_eq!(run(&layout, "%").baseline, run(&layout, "41").baseline);
        // On a wider taskbar it keeps its full size, a quarter larger.
        let wide = lay_out_column(
            &readings("41%", "1 KB/s"),
            72,
            1.,
            Style::Figures,
            &Scaled,
            None,
        );
        assert_eq!(run(&wide, "41").size, 25);
        assert_eq!(run(&wide, "%").baseline, run(&wide, "41").baseline);
    }

    #[test]
    fn a_unit_goes_up_beside_its_name_or_onto_a_line_under_its_figure() {
        // "RAM" (21) and "GB" (13) fit 40 with 3 between: the unit goes up,
        // the widest figure "999.9" set at 13 px to fit.
        let used = single("RAM", "23.3 GB", "999.9 GB", Tone::Memory);
        let layout = lay_out_column(&[used], 48, 1., Style::Labels, &Scaled, None);
        assert_eq!(run(&layout, "GB").baseline, run(&layout, "RAM").baseline);
        assert_eq!(run(&layout, "23.3").size, 13);
        // "Clock" (36) leaves no room for "GHz" (19): the unit takes a line
        // of its own under the figure, centred, and the name keeps 12 px.
        let clock = single("Clock", "4.52 GHz", "8.88 GHz", Tone::Cpu);
        let layout = lay_out_column(&[clock], 48, 1., Style::Labels, &Scaled, None);
        let (name, figure, unit) = (
            run(&layout, "Clock"),
            run(&layout, "4.52"),
            run(&layout, "GHz"),
        );
        assert_eq!((name.size, figure.size), (12, 14));
        assert!(unit.baseline > figure.baseline && figure.baseline > name.baseline);
        assert_eq!((unit.x, unit.shade), ((48 - 19) / 2, Shade::Unit));
        // Lines of 14, 17 and 13 px.
        assert_eq!(layout.height, 6 + 14 + 17 + 13 + 6);
    }

    #[test]
    fn a_value_without_a_unit_is_set_smaller_and_a_narrow_taskbar_shows_nothing() {
        let mut uptime = single("Up", "5 d 14 h", "99 d 23 h", Tone::Plain);
        uptime.cells[0].key = "uptime".into();
        let layout = lay_out_column(&[uptime.clone()], 48, 1., Style::Labels, &Scaled, None);
        let value = run(&layout, "5 d 14 h");
        // "99 d 23 h" is 9 characters: 7 px fit 37 of 40, kept at 8.
        assert_eq!(value.size, 8);
        assert_eq!(run(&layout, "Up").paint, Paint::Monochrome);
        assert_eq!(
            lay_out_column(&[uptime], 30, 1., Style::Labels, &Scaled, None).width,
            0
        );
        assert_eq!(
            lay_out_column(&[], 48, 1., Style::Labels, &Scaled, None).width,
            0
        );
    }

    #[test]
    fn vertical_column_follows_size_opacity_and_label_colour() {
        let groups = readings("41%", "12.4 MB/s");
        let medium = lay_out_in(
            &groups,
            48,
            1.,
            look(Style::Labels),
            &Scaled,
            None,
            i32::MAX,
        );
        let large = lay_out_in(
            &groups,
            48,
            1.,
            Look {
                size: TaskbarSize::Large,
                value_color_mode: argus_core::monitors::ColorMode::Colored,
                opacity: 70,
                ..look(Style::Labels)
            },
            &Scaled,
            None,
            i32::MAX,
        );
        assert!(large.font > medium.font);
        assert_eq!(large.opacity, 70);
        assert_eq!(run(&medium, "41").paint, Paint::Monochrome);
        assert_eq!(run(&large, "41").paint, Paint::Tone(Tone::Cpu));
        assert_eq!(run(&large, "12.4").paint, Paint::Tone(Tone::Network));
    }

    #[test]
    fn graphs_puts_a_band_behind_each_reading_and_each_rate_down_the_column() {
        use crate::taskbar_layout::Level;

        let mut net = rates("12.4 MB/s", "860 KB/s");
        net.pair = vec![vec![0.1, 0.8], vec![0.3, 0.5]];
        net.cells[0].level = Level::High;

        let clock = single("Clock", "4.52 GHz", "8.88 GHz", Tone::Cpu);
        let groups = vec![single("CPU", "41%", "100%", Tone::Cpu), clock, net];

        // Narrow 48 px column: rates move their unit up beside the arrow, and
        // "Clock" moves "GHz" onto a line of its own under the figure. Every
        // reading and each rate gets its own band spanning its lines.
        let narrow = lay_out_column(&groups, 48, 1., Style::Graphs, &Scaled, None);
        assert!(narrow.tiles.is_empty() && narrow.pills.is_empty());
        assert_eq!(narrow.bands.len(), 4);
        assert_eq!(narrow.bands[0].paint, Paint::Tone(Tone::Cpu));
        assert_eq!(narrow.bands[1].paint, Paint::Tone(Tone::Cpu));
        assert_eq!(narrow.bands[2].paint, Paint::High);
        assert_eq!(narrow.bands[2].history, [0.1, 0.8]);
        assert_eq!(narrow.bands[3].paint, Paint::Tone(Tone::Network));
        assert_eq!(narrow.bands[3].history, [0.3, 0.5]);
        // Bands stay within the column margins and do not overlap vertically.
        for band in &narrow.bands {
            assert_eq!((band.curve[0], band.curve[2]), (4, 44));
            assert!(band.curve[1] < band.curve[3]);
        }
        for pair in narrow.bands.windows(2) {
            assert!(pair[0].curve[3] < pair[1].curve[1], "{pair:?}");
        }
        // The 3-line "Clock / 4.52 / GHz" band is taller than 2-line "CPU / 41%".
        let cpu_h = narrow.bands[0].curve[3] - narrow.bands[0].curve[1];
        let clock_h = narrow.bands[1].curve[3] - narrow.bands[1].curve[1];
        assert!(clock_h > cpu_h);

        // Truncating the pair of rates drops both of their bands together.
        let short = lay_out_in(
            &groups,
            48,
            1.,
            look(Style::Graphs),
            &Scaled,
            None,
            narrow.height - 1,
        );
        assert_eq!(short.cut, ["network"]);
        assert_eq!(short.bands.len(), 2);

        // Too narrow (< 32 px) degrades cleanly to empty with no bands.
        let too_narrow = lay_out_column(&groups, 30, 1., Style::Graphs, &Scaled, None);
        assert_eq!(too_narrow.width, 0);
        assert!(too_narrow.bands.is_empty());

        // Vertical graphs keeps recent value widths in Reserve, like labels.
        let mut reserve = Reserve::default();
        let start = Instant::now();
        let mut lay = |cpu: &str, seconds: u64| {
            lay_out_column(
                &[single("CPU", cpu, "100%", Tone::Cpu)],
                94,
                1.25,
                Style::Graphs,
                &Scaled,
                Some((&mut reserve, start + Duration::from_secs(seconds))),
            )
        };
        let initial = right(run(&lay("7%", 0), "%"));
        let grown = right(run(&lay("100%", 5), "%"));
        let held_wide = right(run(&lay("7%", 30), "%"));
        let shrunk = right(run(&lay("7%", 66), "%"));
        assert!(grown > initial);
        assert_eq!(held_wide, grown);
        assert_eq!(shrunk, initial);
    }
}
