//! What the desktop monitor's tiles, matrix and plain strip share: their
//! colours over a background of any opacity, a value with its mark, and the
//! bars and curves of a block (`desk_blocks`). Colour is left to the bars and the
//! curves; text is amber or red only past a limit, under a ▲ then.
use super::stack::{Lettering, Texts};
use super::*;
use crate::settings::DeskGrouping;
use argus_view_logic::desk_blocks::{Block, Cell as Value, STEPS, tiles_width};
use argus_view_logic::desk_spacing::Spaces;
use gpui_kit::gpui::ContentMask;

/// The blocks to draw and how; and, in the monitor's window, where each
/// was drawn.
pub(in crate::frontend) struct Shown<'a> {
    pub blocks: &'a [Block],
    pub look: &'a DesktopMonitor,
    pub inks: Inks,
    pub spots: Option<Spots>,
}

/// The colours of the monitor over a background `background` opaque.
#[derive(Clone, Copy)]
pub(in crate::frontend) struct Inks {
    tile: Hsla,
    line: Hsla,
    track: Hsla,
    muted: Hsla,
    faint: Hsla,
    /// A value while no limit is past: the text's, or one's own.
    value: Hsla,
    /// How a normal value is colored, and the palette its modes ask of.
    mode: DeskColorMode,
    palette: Palette,
    high: Hsla,
    critical: Hsla,
    /// Behind the text once little lies under it: dark under light text.
    halo: Option<Hsla>,
    /// What tiles have behind them, and how far its corners are rounded.
    plate: DeskGrouping,
    corner: f32,
}

/// How wide the panel is, logical pixels: as chosen for the tiles, as wide
/// as its readings at their widest for the matrix.
pub(in crate::frontend) fn width(shown: &Shown, window: &Window, cx: &App) -> f32 {
    let spaces = &Spaces::of(shown.look);
    match shown.look.style {
        DeskStyle::Matrix => matrix::width(shown.blocks, shown.look.columns, spaces, window, cx),
        _ => tiles_width(shown.look.tiles_width, spaces),
    }
}

/// The tiles in rows across `width`, or the matrix, as wide as it is.
pub(in crate::frontend) fn panel(
    shown: &Shown,
    width: f32,
    p: &Palette,
    window: &Window,
    cx: &App,
) -> Div {
    match shown.look.style {
        DeskStyle::Matrix => matrix::panel(shown, p, window, cx),
        _ => tiles::panel(shown, width, p, window, cx),
    }
}

/// The strip in the tiles', the matrix's or the plain look, going on under
/// its first row at `room` pixels; `extent` learns the width and height it
/// takes.
pub(in crate::frontend) fn strip(
    shown: &Shown,
    room: f32,
    extent: Rc<Cell<Option<(f32, f32)>>>,
    p: &Palette,
    window: &Window,
    cx: &App,
) -> Div {
    match shown.look.style {
        DeskStyle::Matrix => matrix::strip(shown, room, extent, p, window, cx),
        DeskStyle::Plain => plain::strip(shown, room, extent, window, cx),
        _ => tiles::strip(shown, room, extent, p, window, cx),
    }
}

impl Inks {
    pub fn new(look: &DesktopMonitor, p: &Palette) -> Self {
        let background = background(look);
        let own = (look.value_color_mode == crate::settings::DeskColorMode::Custom)
            .then(|| crate::settings::parse_hex_color(&look.value_color))
            .flatten()
            .map(custom_hsla);
        let bare = background < HALO_BELOW;
        Self {
            tile: p.layer_strong.opacity(background),
            line: p.stroke.opacity(background),
            track: p.stroke_strong,
            muted: if bare { p.ink.opacity(0.86) } else { p.muted },
            faint: if bare { p.ink.opacity(0.74) } else { p.faint },
            value: own.unwrap_or(p.ink),
            mode: look.value_color_mode,
            palette: *p,
            high: p.heat,
            critical: p.danger,
            halo: halo(background, p),
            plate: look.plate,
            corner: f32::from(look.corner),
        }
    }

    /// A normal value of `metric`: its device's under **by device**, a
    /// calm green under **by level**, the chosen colour under **custom**,
    /// the text's otherwise.
    pub fn normal(&self, metric: Metric) -> Hsla {
        match self.mode {
            DeskColorMode::Device => metric_color(metric, self.palette),
            DeskColorMode::Level => self.palette.ok,
            DeskColorMode::Monochrome | DeskColorMode::Custom => self.value,
        }
    }

    /// The same for the readings after a block's first: as faint as units.
    pub fn quiet(&self) -> Self {
        Self {
            value: self.muted,
            ..*self
        }
    }

    pub fn level(&self, level: Level) -> Option<Hsla> {
        match level {
            Level::Normal => None,
            Level::High => Some(self.high),
            Level::Critical => Some(self.critical),
        }
    }

    pub fn title(&self) -> Hsla {
        self.muted
    }

    pub fn faint(&self) -> Hsla {
        self.faint
    }

    /// A tile's box: a card, a stripe in `color` at its start, or neither;
    /// each as large.
    pub fn tiled(&self, tile: Div, color: Hsla) -> Div {
        let tile = tile.border_1().rounded(px(self.corner));
        match self.plate {
            DeskGrouping::Cards => tile.bg(self.tile).border_color(self.line),
            DeskGrouping::Stripes => tile.border_color(gpui_kit::transparent_black()).child(
                div()
                    .absolute()
                    .left_0()
                    .top(px(4.))
                    .bottom(px(4.))
                    .w(px(3.))
                    .rounded(px(1.5))
                    .bg(color),
            ),
            DeskGrouping::Rules | DeskGrouping::Plain => {
                tile.border_color(gpui_kit::transparent_black())
            }
        }
    }

    /// The least a tile keeps clear at its sides: more than its stripe takes.
    pub fn clear(&self) -> f32 {
        match self.plate {
            DeskGrouping::Stripes => 8.,
            _ => 0.,
        }
    }

    /// The line between two rows of tiles, where they have one.
    pub fn rule(&self) -> Option<Hsla> {
        (self.plate == DeskGrouping::Rules).then_some(self.track)
    }

    pub fn corner(&self) -> f32 {
        self.corner
    }

    /// The colour of a bar's or a ring's empty part.
    pub fn track(&self) -> Hsla {
        self.track
    }

    /// `line` cut short with an ellipsis where it does not fit. The box that
    /// cuts it leaves its halo a pixel on either side.
    pub fn cut(&self, line: Div) -> Div {
        div()
            .flex_shrink_1()
            .min_w_0()
            .overflow_hidden()
            .mx(px(-1.))
            .px(px(1.))
            .child(line.min_w_0().text_ellipsis())
    }

    /// `text` in `color`, over its halo where it needs one.
    pub fn write(
        &self,
        text: impl Into<SharedString>,
        size: f32,
        weight: FontWeight,
        color: Hsla,
    ) -> Div {
        let line = div()
            .flex_none()
            .whitespace_nowrap()
            .text_size(theme::font(size))
            .font_weight(weight)
            .text_color(color);
        haloed(line, text.into(), self.halo)
    }
}

/// `text` without its unit, where another value beside it writes it.
pub(super) fn figures(text: &str) -> String {
    pieces(text)
        .into_iter()
        .filter(|(_, unit)| !unit)
        .map(|(piece, _)| piece)
        .collect::<Vec<_>>()
        .join(" ")
}

/// Only share a fixed unit (two fans). A rate can change units independently
/// of its partner, so each keeps its own unit and the space for it.
pub(super) fn shared_unit(values: &[Value]) -> Option<String> {
    let unit = |value: &Value| match pieces(&value.text).as_slice() {
        [(_, false), (unit, true)] => Some(unit.clone()),
        _ => None,
    };
    match values {
        [one, two] if one.metric == Metric::BoardFan => {
            unit(one).filter(|of| unit(two).as_ref() == Some(of))
        }
        _ => None,
    }
}

/// A value: its figures, then its unit smaller, on one baseline, left to
/// right in any interface; past a limit both in its colour.
pub(super) fn written(text: &str, value: &Value, size: Face, weight: FontWeight, i: &Inks) -> Div {
    let level = i.level(value.level);
    // A reading with no sample shows the dash whatever the mode: it is not a
    // normal value, so it keeps the muted tone instead of the mode's.
    let missing = text == argus_core::i18n::text("format.missing");
    let figure = if value.quiet {
        i.faint
    } else if missing {
        i.muted
    } else {
        level.unwrap_or_else(|| i.normal(value.metric))
    };
    let unit = level.unwrap_or(i.muted);
    let display = (size.display && !value.quiet).then(display_family);
    let shown = div().flex().flex_none().items_baseline().children(
        pieces(text)
            .into_iter()
            .enumerate()
            .map(|(index, (piece, is_unit))| {
                // A reason in words is no unit.
                let (size, color, weight) = if value.quiet {
                    (size.unit, i.faint, FontWeight::NORMAL)
                } else if is_unit {
                    (size.unit, unit, FontWeight::NORMAL)
                } else {
                    (size.figure, figure, weight)
                };
                i.write(piece, size, weight, color)
                    .when(index > 0, |piece| {
                        piece.ml(px(if is_unit { 2.5 } else { 4. }))
                    })
                    .when_some(display.clone().filter(|_| !is_unit), |piece, face| {
                        piece.font_family(face)
                    })
            }),
    );
    left_to_right(shown).flex_none()
}

/// How wide `written` draws `text`.
pub(super) fn written_width(
    text: &str,
    size: Face,
    weight: FontWeight,
    window: &Window,
    cx: &App,
) -> f32 {
    pieces(text)
        .iter()
        .enumerate()
        .map(|(index, (piece, unit))| {
            let gap = match (index, unit) {
                (0, _) => 0.,
                (_, true) => 2.5,
                _ => 4.,
            };
            gap + if *unit {
                text_width(piece, size.unit, FontWeight::NORMAL, false, window, cx)
            } else {
                text_width(piece, size.figure, weight, size.display, window, cx)
            }
        })
        .sum()
}

/// The room a value keeps: what its widest text takes, or its own where
/// that is wider.
pub(super) fn reserved(
    value: &Value,
    size: Face,
    weight: FontWeight,
    window: &Window,
    cx: &App,
) -> f32 {
    written_width(&value.widest, size, weight, window, cx).max(written_width(
        &value.text,
        size,
        weight,
        window,
        cx,
    ))
}

/// The face of the readings after a block's first.
pub(super) const REST: Face = Face {
    figure: 11.5,
    unit: 11.5,
    display: false,
};
/// The room between a mark and its value.
pub(super) const MARK_GAP: f32 = 3.;

const WARNING_SIZE: f32 = 8.;
const WARNING_GAP: f32 = 3.;

/// Keep the triangle's slot when the other direction is faster or the
/// rate drops below its limit. Unconfigured rates use no extra space.
pub(super) fn rate_warning_width(value: &Value) -> f32 {
    if value.rate_warning {
        WARNING_SIZE + WARNING_GAP
    } else {
        0.
    }
}

pub(super) fn trailing_warning(value: &Value, i: &Inks) -> Option<Div> {
    warning(value.level, WARNING_SIZE, i).map(|mark| mark.ml(px(WARNING_GAP)).self_center())
}

/// The two rates of a pair over one another, each `lines` high: as a
/// block's first values, or as quiet as the readings after them where their
/// figures are no heavier than those.
pub(super) fn stacked(
    pair: [&Value; 2],
    letters: Lettering,
    lines: [f32; 2],
    i: &Inks,
    window: &Window,
    cx: &App,
) -> [Div; 2] {
    let Lettering {
        face,
        weights: [figures, units],
        mark: (size, heavy),
    } = letters;
    let columns = stack::Columns::of(
        pair.map(|value| Texts {
            mark: &value.mark,
            value: &value.text,
            widest: &value.widest,
        }),
        letters,
        pair.iter().any(|value| value.rate_warning),
        window,
        cx,
    );
    let i = &match figures == FontWeight::NORMAL {
        true => i.quiet(),
        false => *i,
    };
    let missing = argus_core::i18n::text("format.missing");
    let row = |value: &Value, high: f32| {
        let level = i.level(value.level);
        let (figure, unit) = stack::parted(&value.text);
        let color = level.unwrap_or(match value.text == missing {
            true => i.muted,
            false => i.normal(value.metric),
        });
        let drawn = i.write(figure, face.figure, figures, color);
        let drawn = match face.display {
            true => drawn.font_family(display_family()),
            false => drawn,
        };
        let plain = level.unwrap_or(i.muted);
        let line = stack::Line {
            mark: i.write(value.mark.clone(), size, heavy, plain),
            figure: drawn,
            unit: i.write(unit, face.unit, units, plain),
            warning: warning(value.level, stack::WARNING, i),
        };
        noted(columns.line(high, line), || value.key.clone())
    };
    [row(pair[0], lines[0]), row(pair[1], lines[1])]
}

/// A secondary reading on one line. The warning follows a rate so its
/// direction stays put, and precedes other readings.
pub(super) fn rest(value: &Value, size: Face, i: &Inks) -> Div {
    rest_marked(value, size, i, true)
}

/// The same, with a ▲ of its own only when `marked`: beside that of its
/// device its colour is enough.
pub(super) fn rest_marked(value: &Value, size: Face, i: &Inks, marked: bool) -> Div {
    let quiet = size.figure <= REST.figure;
    let shown = if quiet && i.level(value.level).is_none() {
        // As small as a unit, it is as faint as one.
        written(&value.text, value, size, FontWeight::NORMAL, &i.quiet())
    } else {
        written(&value.text, value, size, FontWeight::NORMAL, i)
    };
    let line = div()
        .flex()
        .flex_none()
        .items_baseline()
        .when(marked && !value.rate_warning, |line| {
            line.children(
                warning(value.level, WARNING_SIZE, i)
                    .map(|mark| mark.mr(px(WARNING_GAP)).self_center()),
            )
        })
        .when(!value.mark.is_empty(), |line| {
            line.child(
                i.write(value.mark.clone(), 11.5, FontWeight::NORMAL, i.muted)
                    .mr(px(MARK_GAP)),
            )
        })
        .child(shown)
        .when(value.rate_warning, |line| {
            line.children(trailing_warning(value, i))
        });
    noted(line, || value.key.clone())
}

/// How wide `rest` draws `value` at its widest, including a rate's warning.
pub(super) fn rest_width(value: &Value, size: Face, window: &Window, cx: &App) -> f32 {
    let mark = if value.mark.is_empty() {
        0.
    } else {
        MARK_GAP + text_width(&value.mark, 11.5, FontWeight::NORMAL, false, window, cx)
    };
    mark + reserved(value, size, FontWeight::NORMAL, window, cx) + rate_warning_width(value)
}

/// ▲, `size` pixels across, for a value past a limit.
pub(super) fn warning(level: Level, size: f32, i: &Inks) -> Option<Div> {
    i.level(level).map(|color| triangle(size, color))
}

pub(super) fn triangle(size: f32, color: Hsla) -> Div {
    let mark = canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let mut path = PathBuilder::fill();
            path.move_to(point(bounds.center().x, bounds.top()));
            path.line_to(point(bounds.right(), bounds.bottom()));
            path.line_to(point(bounds.left(), bounds.bottom()));
            path.close();
            if let Ok(path) = path.build() {
                window.paint_path(path, color);
            }
        },
    )
    .size_full();
    div().flex_none().w(px(size)).h(px(size * 0.88)).child(mark)
}

/// A bar `height` high filled as far as its value goes towards its limit,
/// or its track alone while the value is unknown.
pub(super) fn track(value: &Value, height: f32, color: Hsla, i: &Inks) -> Div {
    let fill = value.fill.map(|fill| f32::from(fill) / f32::from(STEPS));
    div()
        .w_full()
        .h(px(height))
        .rounded(px(height / 2.))
        .bg(i.track)
        .overflow_hidden()
        .children(fill.map(|fill| {
            div()
                .h_full()
                .w(relative(fill))
                .rounded(px(height / 2.))
                .bg(i.level(value.level).unwrap_or(color))
        }))
}

/// Where a tile's text lies over its curve, from its top left corner: the
/// lines are fainter there. `side` reaches down the whole tile, `band`
/// across its top. And how far the tile's corners are rounded there.
#[derive(Clone, Copy)]
pub(super) struct Behind {
    pub side: f32,
    pub band: f32,
    pub corner: f32,
}

/// How far a tile's corners are rounded of themselves: no further, a line
/// may end in them.
const USUAL_CORNER: f32 = 6.;

/// How strong a line is behind text, and how far it takes to come back.
const FAINT: f32 = 0.26;
const FADE: f32 = 30.;

/// Paints a block's recent values over the whole of its bounds, their top
/// the upper limit: the first series over an even area, the second (what a
/// pair sends or writes) fainter.
pub(super) fn curve(series: Vec<Vec<u16>>, behind: Behind, color: Hsla) -> Canvas<()> {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let (left, right) = (f32::from(bounds.left()), f32::from(bounds.right()));
            let (top, bottom) = (f32::from(bounds.top()), f32::from(bounds.bottom()));
            let step = (right - left) / (CURVE_SAMPLES - 1) as f32;
            let place = |series: &[u16]| {
                let count = series.len();
                // Corners rounder than the usual would leave the ends of a
                // line outside the tile.
                let round = behind.corner;
                let inside = move |(x, y): &(f32, f32)| {
                    let across = (left + round - x).max(x - (right - round)).max(0.);
                    let down = (top + round - y).max(y - (bottom - round)).max(0.);
                    round <= USUAL_CORNER || across.hypot(down) <= round
                };
                series
                    .iter()
                    .enumerate()
                    .map(move |(index, value)| {
                        let up = f32::from(*value) / f32::from(STEPS);
                        (
                            right - step * (count - 1 - index) as f32,
                            top + 1. + (bottom - top - 2.) * (1. - up),
                        )
                    })
                    .filter(inside)
                    .collect::<Vec<_>>()
            };
            if let Some(first) = series.first().filter(|series| series.len() > 1)
                && let Some(path) = area(&place(first), [left, right], bottom, behind.corner)
            {
                window.paint_path(path, color.opacity(0.11));
            }
            // The first series is drawn last, over the other.
            for (index, series) in series.iter().enumerate().rev() {
                if series.len() < 2 {
                    continue;
                }
                let points = place(series);
                if points.len() < 2 {
                    continue;
                }
                let (width, strength) = if index == 0 { (1.5, 1.) } else { (1.25, 0.5) };
                let mut line = PathBuilder::stroke(px(width));
                for (at, (x, y)) in points.iter().enumerate() {
                    let point = point(px(*x), px(*y));
                    if at == 0 {
                        line.move_to(point);
                    } else {
                        line.line_to(point);
                    }
                }
                let Ok(path) = line.build() else {
                    continue;
                };
                // The gradient runs over the path's own bounds.
                let start = points[0].0;
                let span = (right - start).max(1.);
                let at = |x: f32| ((left + x - start) / span).clamp(0., 1.);
                let (from, to) = (at(behind.side), at(behind.side + FADE));
                let faded = linear_gradient(
                    90.,
                    linear_color_stop(color.opacity(FAINT * strength), from),
                    linear_color_stop(color.opacity(strength), to.max(from + 0.001)),
                );
                let within = |from: f32, to: f32| ContentMask {
                    bounds: Bounds::from_corners(
                        point(bounds.left(), px(from)),
                        point(bounds.right(), px(to)),
                    ),
                };
                let edge = (top + behind.band).min(bottom);
                if behind.band > 0. {
                    window.with_content_mask(Some(within(top, edge)), |window| {
                        window.paint_path(path.clone(), color.opacity(FAINT * strength));
                    });
                }
                window.with_content_mask(Some(within(edge, bottom)), |window| {
                    window.paint_path(path, faded);
                });
            }
        },
    )
}

/// The area under `points` down to `bottom`, its lower corners round as the
/// tile's are, `corner` pixels.
fn area(points: &[(f32, f32)], [left, right]: [f32; 2], bottom: f32, corner: f32) -> Option<Path> {
    let at = |x: f32, y: f32| point(px(x), px(y));
    let (first, last) = (points.first()?, points.last()?);
    if corner > USUAL_CORNER {
        // Down along the corners from where the line ends inside them.
        let down = |x: f32| {
            let across = (left + corner - x).max(x - (right - corner)).max(0.);
            bottom - corner + (corner * corner - across * across).max(0.).sqrt()
        };
        let ends = [last.0, first.0].map(|x| x.clamp(left, right));
        const STEPS: usize = 12;
        let mut path = PathBuilder::fill();
        path.move_to(at(first.0, first.1));
        for (x, y) in &points[1..] {
            path.line_to(at(*x, *y));
        }
        let turn = |from: f32, to: f32, path: &mut PathBuilder| {
            for step in 0..=STEPS {
                let x = from + (to - from) * step as f32 / STEPS as f32;
                path.line_to(at(x, down(x)));
            }
        };
        let (start, end) = (left + corner, right - corner);
        turn(ends[0], ends[0].min(end), &mut path);
        turn(ends[1].max(start), ends[1], &mut path);
        path.close();
        return path.build().ok();
    }
    let round = |y: f32| corner.min((bottom - y).max(0.));
    let mut path = PathBuilder::fill();
    path.move_to(at(first.0, first.1));
    for (x, y) in &points[1..] {
        path.line_to(at(*x, *y));
    }
    let corner = round(last.1);
    path.line_to(at(last.0, bottom - corner));
    path.curve_to(at(last.0 - corner, bottom), at(last.0, bottom));
    // A history that starts part way across has no corner of the tile's.
    let corner = if first.0 <= left + 1. {
        round(first.1)
    } else {
        0.
    };
    path.line_to(at(first.0 + corner, bottom));
    path.curve_to(at(first.0, bottom - corner), at(first.0, bottom));
    path.close();
    path.build().ok()
}

/// `groups` one after the other and as wide as they are, going on in a row
/// under the first at `room` pixels, so far apart beside each other and over
/// each other; `extent` learns the width and height they take with the room
/// around them, at either side and over and under them.
pub(super) fn flow(
    groups: Vec<Div>,
    room: f32,
    [beside, over]: [f32; 2],
    [sides, ends]: [f32; 2],
    extent: Rc<Cell<Option<(f32, f32)>>>,
) -> Div {
    let right = Rc::new(Cell::new(0_f32));
    let probe = |right: Rc<Cell<f32>>| {
        canvas(
            move |bounds, _, _| right.set(right.get().max(f32::from(bounds.right()))),
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0()
    };
    let children = groups
        .into_iter()
        .map(|group| group.relative().flex_none().child(probe(right.clone())))
        .collect::<Vec<_>>();
    div()
        .relative()
        .w(px(room))
        .flex()
        .flex_wrap()
        .items_stretch()
        .gap_x(px(beside))
        .gap_y(px(over))
        .px(px(sides))
        .py(px(ends))
        .children(children)
        .child(
            // Reached after the groups: where they end is known.
            canvas(
                move |bounds, _, _| {
                    let width = right.get() - f32::from(bounds.left()) + sides;
                    extent.set(Some((width, f32::from(bounds.size.height))));
                },
                |_, _, _, _| {},
            )
            .absolute()
            .inset_0(),
        )
}
