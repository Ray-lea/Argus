//! The desktop monitor's matrix: a line a device, its name and its values
//! in columns, those of single values apart from those of pairs; no
//! curves and no bars. It is as wide as its readings at their widest: with
//! the first two of each device, with all of them, or with all in two
//! columns; in a strip each device takes two lines, and so do the two rates
//! of a pair beside its name. A device's mark turns
//! into a ▲ once one of its readings is past a limit.
use super::blocks::{
    Inks, MARK_GAP, REST, Shown, figures, flow, reserved, rest, rest_marked, rest_width,
    shared_unit, stacked, warning, written, written_width,
};
use super::stack::Lettering;
use super::*;
use crate::settings::{DeskColumns, Gap};
use argus_view_logic::desk_blocks::{Block, Cell as Value, together};
use argus_view_logic::desk_spacing::Spaces;

/// A line's height with the usual gap between lines.
const LINE: f32 = 22.;
/// A device's mark, and what lies between it and its name.
const MARK: f32 = 8.;
/// The names' column: as wide as the longest, within these. A name of one's
/// own always fits; only an adapter's may be cut short.
const NAMES: std::ops::RangeInclusive<f32> = 0.0..=160.0;
const TITLE: f32 = 12.5;

const MAIN: Face = Face {
    figure: 13.5,
    unit: 11.,
    display: false,
};
const SMALL: Face = Face {
    figure: 12.5,
    unit: 11.,
    display: false,
};
const STRIP: Face = Face {
    figure: 14.,
    unit: 11.5,
    display: false,
};
/// Rates over one another in a strip, and those after a device's first.
const RATES: Lettering = Lettering {
    face: MAIN,
    weights: [FontWeight::SEMIBOLD, FontWeight::NORMAL],
    mark: (11., FontWeight::NORMAL),
};
const OTHER_RATES: Lettering = Lettering {
    face: REST,
    weights: [FontWeight::NORMAL; 2],
    mark: (11., FontWeight::NORMAL),
};
/// The two lines of a strip.
const LINES: [f32; 2] = [17., 18.];

/// The columns of some of the devices: how wide the names, the first values
/// and each of those after them are, and what the lines take in all. A pair
/// has columns apart from the single values', which would else all take a
/// rate's width.
struct Columns {
    names: f32,
    single: f32,
    pair: f32,
    after_single: Vec<f32>,
    after_pair: Vec<f32>,
    width: f32,
}

/// The time since the start alone in its line: it is far wider than any
/// other first value, and nothing follows it.
fn lone_uptime(block: &Block) -> bool {
    block.metric == Metric::Uptime && block.rest.is_empty()
}

impl Columns {
    // Align the two directions across devices without making short
    // percentages take a rate's width.
    fn leading(&self, block: &Block) -> f32 {
        if block.main.len() > 1 {
            self.pair
        } else if lone_uptime(block) {
            0.
        } else {
            self.single
        }
    }

    /// How wide the columns after the first are for `block`.
    fn after(&self, block: &Block) -> &[f32] {
        if block.main.len() > 1 {
            &self.after_pair
        } else {
            &self.after_single
        }
    }
}

/// The values of `block` after its first in the form shown.
fn others(block: &Block, form: DeskColumns) -> Vec<&Value> {
    let rest = block.main.iter().skip(1).chain(&block.rest);
    match form {
        DeskColumns::Brief => rest.take(1).collect(),
        _ => rest.collect(),
    }
}

/// The room the second of a pair takes: as the first is written, and a
/// reading like any other for the rest.
fn other_width(block: &Block, value: &Value, window: &Window, cx: &App) -> f32 {
    let (size, weight) = if block.main.iter().any(|main| main.key == value.key) {
        (MAIN, FontWeight::SEMIBOLD)
    } else if value.rate_warning {
        // The device already shows the triangle. Allow for the stronger
        // weight when either rate crosses the limit.
        (SMALL, FontWeight::SEMIBOLD)
    } else {
        (SMALL, FontWeight::NORMAL)
    };
    mark_width(value, window, cx) + reserved(value, size, weight, window, cx)
}

fn mark_width(value: &Value, window: &Window, cx: &App) -> f32 {
    if value.mark.is_empty() {
        0.
    } else {
        MARK_GAP + text_width(&value.mark, 11.5, FontWeight::NORMAL, false, window, cx)
    }
}

/// The first value of `block` as written, its unit left to the second of a
/// pair that shares it; and the room it keeps.
fn leading(block: &Block, window: &Window, cx: &App) -> (String, f32) {
    let first = &block.main[0];
    let (text, room) = if shared_unit(&block.main).is_some() {
        let room = written_width(
            &figures(&first.widest),
            MAIN,
            FontWeight::SEMIBOLD,
            window,
            cx,
        );
        (figures(&first.text), room)
    } else {
        (
            first.text.clone(),
            reserved(first, MAIN, FontWeight::SEMIBOLD, window, cx),
        )
    };
    (text, mark_width(first, window, cx) + room)
}

fn columns(
    blocks: &[Block],
    form: DeskColumns,
    spaces: &Spaces,
    window: &Window,
    cx: &App,
) -> Columns {
    let names = blocks
        .iter()
        .map(|block| text_width(&block.brief, TITLE, FontWeight::MEDIUM, false, window, cx))
        .fold(*NAMES.start(), f32::max)
        .min(*NAMES.end());
    let scale = window.scale_factor();
    let mut columns = Columns {
        names: whole_pixels(names, scale),
        single: 0.,
        pair: 0.,
        after_single: Vec::new(),
        after_pair: Vec::new(),
        width: 0.,
    };
    for block in blocks {
        let after = if block.main.len() > 1 {
            &mut columns.after_pair
        } else {
            &mut columns.after_single
        };
        for (at, value) in others(block, form).into_iter().enumerate() {
            let room = whole_pixels(other_width(block, value, window, cx), scale);
            match after.get_mut(at) {
                Some(column) => *column = column.max(room),
                None => after.push(room),
            }
        }
        let room = whole_pixels(leading(block, window, cx).1, scale);
        if block.main.len() > 1 {
            columns.pair = columns.pair.max(room);
        } else if lone_uptime(block) {
            columns.width = columns.width.max(room);
        } else {
            columns.single = columns.single.max(room);
        }
    }
    let values = blocks
        .iter()
        .map(|block| {
            let count = others(block, form).len();
            let after = columns.after(block)[..count].iter();
            columns.leading(block) + after.map(|column| spaces.within + column).sum::<f32>()
        })
        .fold(columns.width, f32::max);
    columns.width = MARK + columns.names + spaces.within + values;
    columns
}

/// `blocks` as the form shows them: in one column, or in two of which the
/// first is the longer.
fn halves(blocks: &[Block], form: DeskColumns) -> Vec<&[Block]> {
    match form {
        DeskColumns::Double if blocks.len() > 1 => {
            let (one, two) = blocks.split_at(blocks.len().div_ceil(2));
            vec![one, two]
        }
        _ => vec![blocks],
    }
}

/// How wide the matrix is in `form`.
pub(super) fn width(
    blocks: &[Block],
    form: DeskColumns,
    spaces: &Spaces,
    window: &Window,
    cx: &App,
) -> f32 {
    let halves = halves(blocks, form);
    let gaps = spaces.groups * (halves.len() - 1) as f32;
    let lines = halves
        .into_iter()
        .map(|half| columns(half, form, spaces, window, cx).width)
        .sum::<f32>();
    whole_pixels(2. * spaces.edge + gaps + lines, window.scale_factor())
}

/// How wide each form is, for an edge dragged from one to another.
pub(in crate::frontend) fn widths(
    blocks: &[Block],
    spaces: &Spaces,
    window: &Window,
    cx: &App,
) -> [(DeskColumns, f32); 3] {
    [DeskColumns::Brief, DeskColumns::Full, DeskColumns::Double]
        .map(|form| (form, width(blocks, form, spaces, window, cx)))
}

/// A device's mark: a stroke in its colour, a ▲ once a reading of it is
/// past a limit.
fn mark(block: &Block, height: f32, i: &Inks, p: &Palette) -> Div {
    let level = block
        .main
        .iter()
        .chain(&block.rest)
        .map(|value| value.level)
        .max_by_key(|level| match level {
            Level::Normal => 0,
            Level::High => 1,
            Level::Critical => 2,
        })
        .unwrap_or_default();
    let stroke = || {
        div().w(px(3.)).h(px(height)).rounded(px(1.5)).bg(own_color(
            block.main[0].tone,
            block.metric,
            p,
        ))
    };
    div()
        .flex_none()
        .w(px(MARK))
        .flex()
        .items_center()
        .child(warning(level, 7., i).unwrap_or_else(stroke))
}

/// A value of the first size: its mark, then `text`.
fn first(value: &Value, text: &str, size: Face, i: &Inks) -> Div {
    let line = div()
        .flex()
        .flex_none()
        .items_baseline()
        .when(!value.mark.is_empty(), |line| {
            line.child(
                i.write(value.mark.clone(), 11.5, FontWeight::NORMAL, i.title())
                    .mr(px(MARK_GAP)),
            )
        })
        .child(written(text, value, size, FontWeight::SEMIBOLD, i));
    noted(line, || value.key.clone())
}

/// The matrix in the form chosen.
pub(super) fn panel(shown: &Shown, p: &Palette, window: &Window, cx: &App) -> Div {
    let form = shown.look.columns;
    let i = &shown.inks;
    let spaces = &Spaces::of(shown.look);
    let tall = theme::font(LINE + spaces.more());
    let line = |block: &Block, columns: &Columns| {
        let (text, _) = leading(block, window, cx);
        let drawn = div()
            .relative()
            .flex()
            .items_baseline()
            .gap(px(spaces.within))
            .spaced(Gap::Within, spaces.within)
            // The smaller unit has a different baseline. A missing rate
            // has no unit and must not shorten the row.
            .h(tall)
            .line_height(tall)
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .w(px(MARK + columns.names))
                    .child(mark(block, 11., i, p))
                    .child(i.cut(i.write(
                        block.brief.clone(),
                        TITLE,
                        FontWeight::MEDIUM,
                        i.title(),
                    ))),
            )
            .child(
                div()
                    .flex()
                    .flex_none()
                    // Anchor both marks at their column starts. Only a lone
                    // value follows the right edge of the first column.
                    .when(block.main.len() == 1, |column| column.justify_end())
                    .min_w(px(columns.leading(block)))
                    .child(first(&block.main[0], &text, MAIN, i)),
            )
            .children(
                others(block, form)
                    .into_iter()
                    .enumerate()
                    .map(|(at, value)| {
                        let room = columns.after(block)[at];
                        if block.main.iter().any(|main| main.key == value.key) {
                            // A pair's second value starts its column with its mark,
                            // as the first does; any other ends it.
                            first(value, &value.text, MAIN, i).min_w(px(room))
                        } else {
                            // Its ▲ is the device's: here the colour is enough.
                            let plain = Value {
                                level: Level::Normal,
                                ..value.clone()
                            };
                            match i.level(value.level) {
                                Some(_) => first(value, &value.text, SMALL, i),
                                None => rest(&plain, SMALL, i),
                            }
                            .justify_end()
                            .min_w(px(room))
                        }
                    }),
            );
        set_down(drawn, shown.spots.as_ref(), block.first.clone())
    };
    let halves = halves(shown.blocks, form);
    div()
        .w(px(width(shown.blocks, form, spaces, window, cx)))
        .flex()
        .items_start()
        .gap(px(spaces.groups))
        .px(px(spaces.edge))
        // The lines' own height leaves some room over them and under them.
        .py(px((spaces.edge - 3.).max(0.)))
        .children(halves.into_iter().map(|half| {
            let columns = columns(half, form, spaces, window, cx);
            div()
                .flex()
                .flex_none()
                .flex_col()
                .spaced(Gap::Rows, spaces.rows)
                .w(px(columns.width))
                .children(half.iter().map(|block| line(block, &columns)))
        }))
}

/// The matrix in a strip: each device its name over its first value or
/// pair, then its other readings over one another, two to a column. Rates
/// that stand over one another have a column of their own after the name,
/// which then is over the reading that follows them.
pub(super) fn strip(
    shown: &Shown,
    room: f32,
    extent: Rc<Cell<Option<(f32, f32)>>>,
    p: &Palette,
    window: &Window,
    cx: &App,
) -> Div {
    let i = &shown.inks;
    let spaces = Spaces::of(shown.look);
    let small = REST;
    let upper = || {
        div()
            .flex()
            .items_baseline()
            .gap(px(6.))
            .h(theme::font(LINES[0]))
            .line_height(theme::font(LINES[0]))
    };
    let lower = || {
        div()
            .flex()
            .items_baseline()
            .gap(px(spaces.within))
            .spaced(Gap::Within, spaces.within)
            .h(theme::font(LINES[1]))
            .line_height(theme::font(LINES[1]))
    };
    let column = |over: Option<Div>, under: Option<Div>| {
        div()
            .flex()
            .flex_col()
            .flex_none()
            .child(upper().children(over))
            .child(lower().children(under))
    };
    let rates = |pair: [&Value; 2], letters: Lettering| {
        div()
            .flex()
            .flex_col()
            .flex_none()
            .children(stacked(pair, letters, LINES, i, window, cx))
    };
    let over_each_other = shown.look.stacks();
    let blocks = shown
        .blocks
        .iter()
        .map(|block| {
            let other = |value: &Value| {
                rest(value, small, i).min_w(px(rest_width(value, small, window, cx)))
            };
            // Beside a pair's name, or under it, the next reading has room.
            let (near, after) = match (block.main.as_slice(), block.rest.as_slice()) {
                ([one, _], [near, after @ ..]) if one.paired && !near.paired => (Some(near), after),
                (_, after) => (None, after),
            };
            let unit = shared_unit(&block.main);
            let name = i.write(block.brief.clone(), 12., FontWeight::MEDIUM, i.title());
            let main = || {
                lower().children(block.main.iter().map(|value| {
                    let (text, widest) = if unit.is_some() {
                        (figures(&value.text), figures(&value.widest))
                    } else {
                        (value.text.clone(), value.widest.clone())
                    };
                    let room = written_width(&widest, STRIP, FontWeight::SEMIBOLD, window, cx);
                    first(value, &text, STRIP, i).min_w(px(mark_width(value, window, cx) + room))
                }))
            };
            let head = match block.main.as_slice() {
                [one, two] if one.paired && over_each_other => {
                    let rates = rates([one, two], RATES).ml(px(3.));
                    // The device's mark stands right before it.
                    let under = near.map(|value| {
                        let room = rest_width(value, small, window, cx);
                        rest_marked(value, small, i, false).min_w(px(room))
                    });
                    vec![column(Some(name), under), rates]
                }
                _ => {
                    let unit = unit.as_ref();
                    let unit =
                        unit.map(|unit| i.write(unit.clone(), 11., FontWeight::NORMAL, i.faint()));
                    let head = upper().child(name).children(unit).children(near.map(other));
                    vec![div().flex().flex_col().child(head).child(main())]
                }
            };
            // Two to a column, one left over beside the first value; rates
            // over one another are two already.
            let mut others = Vec::new();
            let mut waiting: Option<&Value> = None;
            for (value, rate) in together(after, over_each_other) {
                match (rate, waiting.take()) {
                    (Some(rate), left) => {
                        others.extend(left.map(|left| column(None, Some(other(left)))));
                        others.push(rates([value, rate], OTHER_RATES));
                    }
                    (None, Some(over)) => {
                        others.push(column(Some(other(over)), Some(other(value))));
                    }
                    (None, None) => waiting = Some(value),
                }
            }
            others.extend(waiting.map(|left| column(None, Some(other(left)))));
            let group = div()
                .flex()
                .items_center()
                .px(px(2.))
                .child(mark(block, 29., i, p))
                .child(
                    div()
                        .flex()
                        .gap(px(spaces.within))
                        .spaced(Gap::Within, spaces.within)
                        .children(head)
                        .children(others),
                );
            set_down(group, shown.spots.as_ref(), block.first.clone())
        })
        .collect();
    let (apart, around) = ([spaces.groups; 2], [spaces.edge; 2]);
    flow(blocks, room, apart, around, extent)
}
