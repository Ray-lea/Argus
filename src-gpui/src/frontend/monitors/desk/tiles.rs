//! The desktop monitor's tiles: one a device, over its recent curve, with a
//! bar right under its value, or with neither. As many stand in a row as
//! the width chosen holds, each row filled; in a strip each is as wide as
//! its values. A tile that has the room writes its other readings in
//! columns with their names, one that does not under its value. A curve can
//! keep to the end of the tile instead, a ring stand before the value, and
//! the values keep to the middle or the other side.
use super::blocks::{
    Behind, Inks, MARK_GAP, REST, Shown, curve, figures, flow, rate_warning_width, reserved, rest,
    rest_width, shared_unit, stacked, track, trailing_warning, warning, written, written_width,
};
use super::stack::Lettering;
use super::*;
use crate::settings::{Align, DeskArrange, DeskGraph, Gap};
use argus_view_logic::desk_blocks::{Block, Cell as Value, STEPS, abreast, tile_rows, together};
use argus_view_logic::desk_spacing::Spaces;

const TITLE: f32 = 12.5;

const fn display(figure: f32, unit: f32) -> Face {
    Face {
        figure,
        unit,
        display: true,
    }
}

/// A tile's value over a curve, and where the tile takes the room of two.
const VALUE: Face = display(23., 12.);
const VALUE_WIDE: Face = display(26., 12.);
/// Beside its name, over a bar.
const VALUE_BAR: Face = display(18., 11.5);
const VALUE_STRIP: Face = display(19., 12.);
/// One of a pair.
const PAIR: Face = display(15.5, 11.5);
const PAIR_BAR: Face = display(15., 11.5);
/// Two rates over one another in a strip, and those after a tile's first.
const RATES: Lettering = Lettering {
    face: display(13.5, 11.),
    weights: [FontWeight::SEMIBOLD, FontWeight::NORMAL],
    mark: (11., FontWeight::NORMAL),
};
const OTHER_RATES: Lettering = Lettering {
    face: REST,
    weights: [FontWeight::NORMAL; 2],
    mark: (11., FontWeight::NORMAL),
};
/// The line of each, and how much lower they reach than one value does.
const RATE_LINE: f32 = 14.5;
const LOWER: f32 = 4.;
/// The other readings in columns of their own.
const COLUMN: Face = Face {
    figure: 13.5,
    unit: 11.5,
    display: false,
};
const COLUMN_BAR: Face = Face {
    figure: 12.5,
    unit: 11.,
    display: false,
};
/// Between a tile's name and what stands beside it, and between readings
/// after one another; as they usually are, the density sets them wider or
/// narrower (`Spaces::apart`).
const HEAD_GAP: f32 = 7.;
const FOOT_GAP: f32 = 7.;
/// Between the two of a pair, and between readings each over its bar.
const HALVES_GAP: f32 = 8.;

/// A ring before a tile's value: how large, how thick and how far from it.
const RING: [f32; 2] = [44., 5.];
const RING_GAP: f32 = 10.;
/// How much of a tile a curve at its end takes, and how wide it is in a
/// strip.
const SIDE: f32 = 0.54;
const SIDE_STRIP: f32 = 56.;

/// `row` with what is in it kept to the side `align` says.
fn kept(align: Align, row: Div) -> Div {
    match align {
        Align::Auto | Align::Left => row,
        Align::Center => row.justify_center(),
        Align::Right => row.justify_end(),
    }
}

/// The room of a mark `mark` wide and of what lies between it and its
/// value; none for a value whose mark is hidden.
fn marked(mark: f32) -> f32 {
    if mark > 0. { mark + MARK_GAP } else { 0. }
}

/// What every tile is drawn with.
struct Tiles<'a> {
    i: Inks,
    s: Spaces,
    /// Two rates stand over one another.
    stacked: bool,
    p: &'a Palette,
    window: &'a Window,
    cx: &'a App,
}

/// The tiles in rows across `width`.
pub(super) fn panel(shown: &Shown, width: f32, p: &Palette, window: &Window, cx: &App) -> Div {
    let spaces = Spaces::of(shown.look);
    let tiles = Tiles {
        i: shown.inks,
        s: spaces,
        stacked: false,
        p,
        window,
        cx,
    };
    let wide = shown.blocks.iter().map(|b| b.wide).collect::<Vec<_>>();
    let (columns, rows) = tile_rows(width, &spaces, &wide);
    let gap = spaces.groups;
    let column = (width - 2. * spaces.edge - gap * (columns - 1) as f32) / columns as f32;
    div()
        .w(px(width))
        .flex()
        .flex_col()
        .gap(px(gap))
        .p(px(spaces.edge))
        .children(rows.into_iter().enumerate().map(|(at, row)| {
            div()
                .relative()
                .flex()
                .items_stretch()
                .gap(px(gap))
                .children(tiles.i.rule().filter(|_| at > 0).map(|color| {
                    let line = div().absolute().left_0().right_0().h(px(1.)).bg(color);
                    line.top(px(-(gap / 2.).ceil()))
                }))
                .children(row.into_iter().map(|(index, span)| {
                    let block = &shown.blocks[index];
                    let wide = column * span as f32 + gap * (span - 1) as f32;
                    // Alone in its row it takes what room there is: the
                    // components page shows it wider than it is.
                    let tile = tiles.tile(block, wide, span > 1);
                    let tile = match columns {
                        1 => tile.flex_1().min_w_0(),
                        _ => tile.w(px(wide)).flex_none(),
                    };
                    set_down(tile, shown.spots.as_ref(), block.first.clone())
                }))
        }))
}

/// The tiles in a strip, going on under its first row at `room` pixels.
pub(super) fn strip(
    shown: &Shown,
    room: f32,
    extent: Rc<Cell<Option<(f32, f32)>>>,
    p: &Palette,
    window: &Window,
    cx: &App,
) -> Div {
    let spaces = Spaces::of(shown.look);
    let tiles = Tiles {
        i: shown.inks,
        s: spaces,
        stacked: shown.look.stacks(),
        p,
        window,
        cx,
    };
    let blocks = shown
        .blocks
        .iter()
        .enumerate()
        .map(|(at, block)| {
            let rule = tiles.i.rule().filter(|_| at > 0).map(|color| {
                let line = div().absolute().left_0().w(px(1.)).bg(color);
                line.top(px(2.)).bottom(px(2.))
            });
            let piece = tiles.piece(block).children(rule);
            set_down(piece, shown.spots.as_ref(), block.first.clone())
        })
        .collect();
    let (apart, around) = ([spaces.groups; 2], [spaces.edge; 2]);
    flow(blocks, room, apart, around, extent)
}

impl Tiles<'_> {
    fn color(&self, block: &Block) -> Hsla {
        let tone = block.main.first().and_then(|value| value.tone);
        own_color(tone, block.metric, self.p)
    }

    /// A tile's padding at its sides.
    fn inside(&self) -> f32 {
        self.s.inside.max(self.i.clear())
    }

    /// Over a tile's content and under it: the line's own height leaves a
    /// little more there than beside it.
    fn edge(&self) -> f32 {
        self.s.inside - 1.
    }

    /// What `block` is called: its short title where `room` does not hold
    /// the whole one.
    fn title(&self, block: &Block, room: f32) -> Div {
        let weight = FontWeight::MEDIUM;
        let whole = text_width(&block.title, TITLE, weight, false, self.window, self.cx) <= room;
        let title = if whole { &block.title } else { &block.brief };
        self.i
            .cut(self.i.write(title.clone(), TITLE, weight, self.i.title()))
    }

    /// The line over a tile's value: its name, in `room`, and the reading
    /// `beside` it; none where the name is hidden and nothing stands beside.
    fn head(&self, block: &Block, room: f32, beside: Option<&Value>) -> Option<Div> {
        (!block.title.is_empty() || beside.is_some()).then(|| {
            let head = div().flex().items_center();
            let head = match beside {
                Some(_) => head.justify_between(),
                None => kept(block.align, head),
            };
            head.gap(px(self.s.apart(HEAD_GAP)))
                .h(theme::font(17.))
                .child(self.title(block, room))
                .children(beside.map(|value| rest(value, REST, &self.i)))
        })
    }

    /// A tile `width` wide; `spans` more than one column.
    fn tile(&self, block: &Block, width: f32, spans: bool) -> Div {
        let inner = width - 2. * (self.inside() + 1.);
        // A ring where its value has a limit and leaves the room for one, a
        // bar where it does not.
        let limited = block.main.iter().any(|value| value.bar);
        let graph = match block.graph {
            DeskGraph::Ring if !limited => DeskGraph::None,
            DeskGraph::Ring if !self.holds_ring(block, inner, spans) => DeskGraph::Bar,
            graph => graph,
        };
        let content = match (block.arrange, graph) {
            (DeskArrange::Side, _) => self.beside(block, inner),
            (DeskArrange::Lines, _) => self.lines(block, inner),
            (_, DeskGraph::Bar) if block.align == Align::Left => self.barred(block, inner, spans),
            _ => self.plotted(block, inner, spans, graph),
        };
        self.i
            .tiled(div(), self.color(block))
            .relative()
            .overflow_hidden()
            .child(content)
    }

    /// What stands before `value`, where its device's name does not tell
    /// what it is.
    fn mark(&self, value: &Value) -> Option<Div> {
        (!value.mark.is_empty()).then(|| {
            self.i
                .write(value.mark.clone(), 11.5, FontWeight::NORMAL, self.i.title())
                .mr(px(MARK_GAP))
        })
    }

    /// The value of a block of one, ▲ after it past a limit.
    fn single(&self, value: &Value, size: Face) -> Div {
        let single = div()
            .flex()
            .flex_none()
            .items_baseline()
            .children(self.mark(value))
            .child(written(
                &value.text,
                value,
                size,
                FontWeight::SEMIBOLD,
                &self.i,
            ))
            .children(warning(value.level, 10., &self.i).map(|mark| mark.ml(px(7.)).self_center()));
        noted(single, || value.key.clone())
    }

    /// One of a pair: its mark, `mark` wide, then its value, written `text`.
    fn half(&self, value: &Value, text: &str, size: Face, mark: f32) -> Div {
        let half = div()
            .flex()
            .flex_none()
            .items_baseline()
            .when(mark > 0., |half| {
                half.child(
                    self.i
                        .write(value.mark.clone(), 11.5, FontWeight::NORMAL, self.i.title())
                        .min_w(px(mark))
                        .mr(px(MARK_GAP)),
                )
            })
            .child(written(text, value, size, FontWeight::SEMIBOLD, &self.i))
            .children(trailing_warning(value, &self.i));
        noted(half, || value.key.clone())
    }

    fn mark_width(&self, block: &Block) -> f32 {
        block
            .main
            .iter()
            .map(|value| {
                text_width(
                    &value.mark,
                    11.5,
                    FontWeight::NORMAL,
                    false,
                    self.window,
                    self.cx,
                )
            })
            .fold(0., f32::max)
    }

    /// The readings after a block's first in one or more lines.
    fn foot(&self, values: &[&Value], align: Align) -> Option<Div> {
        (!values.is_empty()).then(|| {
            kept(align, div().flex())
                .flex_wrap()
                .gap_x(px(self.s.apart(FOOT_GAP)))
                .spaced(Gap::Within, FOOT_GAP)
                .children(values.iter().map(|value| {
                    rest(value, REST, &self.i)
                        .min_w(px(rest_width(value, REST, self.window, self.cx)))
                        .h(theme::font(16.))
                        .items_center()
                }))
        })
    }

    /// A column a reading, its name over its value, where `room` holds
    /// them all; and how wide they are together.
    fn columns(&self, block: &Block, room: f32) -> Option<(Div, f32)> {
        let width = |value: &Value| {
            text_width(
                &value.name,
                11.5,
                FontWeight::NORMAL,
                false,
                self.window,
                self.cx,
            )
            .max(reserved(
                value,
                COLUMN,
                FontWeight::SEMIBOLD,
                self.window,
                self.cx,
            ))
        };
        let widths = block.rest.iter().map(width).collect::<Vec<_>>();
        let gap = self.s.within;
        let taken = widths.iter().sum::<f32>() + gap * (widths.len() as f32 - 1.);
        (!widths.is_empty() && taken <= room).then(|| {
            let columns = div()
                .flex()
                .flex_none()
                .gap(px(gap))
                .spaced(Gap::Within, gap)
                .children(block.rest.iter().zip(widths).map(|(value, width)| {
                    let name = value.name.clone();
                    let column = div()
                        .flex()
                        .flex_col()
                        .items_end()
                        .min_w(px(width))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .h(theme::font(17.))
                                .children(
                                    warning(value.level, 8., &self.i).map(|mark| mark.mr(px(3.))),
                                )
                                .child(self.i.write(
                                    name,
                                    11.5,
                                    FontWeight::NORMAL,
                                    self.i.title(),
                                )),
                        )
                        .child(
                            written(&value.text, value, COLUMN, FontWeight::SEMIBOLD, &self.i)
                                .h(theme::font(19.)),
                        );
                    noted(column, || value.key.clone())
                }));
            (columns, taken)
        })
    }

    /// Whether a tile with `inner` pixels inside shows its values beside
    /// each other and larger.
    fn roomy(inner: f32, spans: bool) -> bool {
        spans && inner > 240.
    }

    /// The room the values of `block` take at their widest, each and all.
    fn value_widths(&self, block: &Block, wide: bool) -> (Vec<f32>, f32) {
        let pair = block.main.len() > 1;
        let marks = self.mark_width(block);
        let widths = block
            .main
            .iter()
            .map(|value| {
                let (size, mark) = if pair {
                    (PAIR, marked(marks) + rate_warning_width(value))
                } else {
                    (if wide { VALUE_WIDE } else { VALUE }, marked(marks))
                };
                mark + reserved(value, size, FontWeight::SEMIBOLD, self.window, self.cx)
            })
            .collect::<Vec<_>>();
        let all = if pair && wide {
            widths.iter().sum::<f32>() + self.s.apart(HALVES_GAP)
        } else {
            widths.iter().copied().fold(0., f32::max)
        };
        (widths, all)
    }

    /// Whether a tile with `inner` pixels inside holds a ring before the
    /// values of `block`.
    fn holds_ring(&self, block: &Block, inner: f32, spans: bool) -> bool {
        let (_, values) = self.value_widths(block, Self::roomy(inner, spans));
        values + RING[0] + RING_GAP <= inner
    }

    /// A ring `size` pixels across for `values`: one filled as far as the
    /// first goes towards its limit, and one inside it for the second.
    fn dial(&self, values: &[&Value], [size, stroke]: [f32; 2], color: Hsla) -> Div {
        let dial = div().relative().flex_none().w(px(size)).h(px(size));
        dial.children(values.iter().take(2).enumerate().map(|(at, value)| {
            let within = at as f32 * (stroke + 1.5);
            let fill = value.fill.map(|fill| f64::from(fill) / f64::from(STEPS));
            let color = self.i.level(value.level).unwrap_or(match at {
                0 => color,
                _ => color.opacity(0.6),
            });
            ring([size - 2. * within, stroke], fill, color, self.i.track())
                .absolute()
                .top(px(within))
                .left(px(within))
        }))
    }

    /// A tile over its curve, or without one: its name, its value, its
    /// other readings; its ring before these, or its bars under its values.
    fn plotted(&self, block: &Block, inner: f32, spans: bool, graph: DeskGraph) -> Div {
        let pair = block.main.len() > 1;
        let wide = Self::roomy(inner, spans);
        let size = if wide { VALUE_WIDE } else { VALUE };
        let marks = self.mark_width(block);
        let (align, color) = (block.align, self.color(block));
        let whole = inner;
        let ringed = graph == DeskGraph::Ring;
        let inner = if ringed {
            inner - RING[0] - RING_GAP
        } else {
            inner
        };
        // For the readings beside the values and for the curve behind them.
        let (value_widths, values_width) = self.value_widths(block, wide);
        let (gap, apart) = (self.s.within, self.s.apart(HALVES_GAP));
        let columns = wide
            .then(|| self.columns(block, inner - values_width - gap))
            .flatten();
        let (columns, columns_width) = match columns {
            Some((columns, width)) => (Some(columns), width + gap),
            None => (None, 0.),
        };
        // One temperature stands beside the name, where the tile has one.
        let (beside, mut under) = self.split(block, columns.is_some());
        // Beside a ring there may be no room for both: the name keeps it.
        let beside = beside.filter(|value| {
            let weight = FontWeight::MEDIUM;
            let name = text_width(&block.brief, TITLE, weight, false, self.window, self.cx);
            let holds = !ringed || name + self.beside_width(Some(value)) <= inner;
            if !holds {
                under.push(value);
            }
            holds
        });
        // The lines leave their usual gaps themselves.
        let more = self.s.more();
        let barred = graph == DeskGraph::Bar;
        let under_value = |value: &Value| {
            (barred && value.bar).then(|| track(value, 6., color, &self.i).mt(px(3.)))
        };
        let values = if pair {
            // Kept to another side they stay under each other still.
            let least = |width: f32| match align {
                _ if wide => width,
                Align::Auto | Align::Left => 0.,
                Align::Center | Align::Right => values_width,
            };
            let values = div()
                .flex()
                .mt(px(1.))
                .when(!wide, |values| {
                    let values = values.flex_col().gap(px(more.max(0.)));
                    values.spaced(Gap::Rows, self.s.rows)
                })
                .when(wide, |values| {
                    kept(align, values.gap(px(apart))).spaced(Gap::Within, apart)
                });
            let values = match align {
                _ if wide || barred => values,
                Align::Auto | Align::Left => values,
                Align::Center => values.items_center(),
                Align::Right => values.items_end(),
            };
            values.children(block.main.iter().zip(&value_widths).map(|(value, width)| {
                let half = self
                    .half(value, &value.text, PAIR, marks)
                    .h(theme::font(if wide { 26. } else { 19. }))
                    .items_center()
                    .when(least(*width) > 0., |half| half.min_w(px(least(*width))))
                    .when(align == Align::Right, |half| half.justify_end());
                match under_value(value) {
                    Some(bar) => div()
                        .when(wide, |half| half.flex_1())
                        .child(kept(align, div().flex()).child(half))
                        .child(bar),
                    None => half,
                }
            }))
        } else {
            let line = kept(align, div().flex())
                .items_center()
                .h(theme::font(28.))
                .children(block.main.first().map(|value| self.single(value, size)));
            match block.main.first().and_then(under_value) {
                Some(bar) => div().child(line).child(bar),
                None => line,
            }
        };
        let foot_width = under
            .iter()
            .map(|value| rest_width(value, REST, self.window, self.cx))
            .sum::<f32>()
            + self.s.apart(FOOT_GAP) * under.len().saturating_sub(1) as f32;
        let head = self.head(
            block,
            inner - columns_width - self.beside_width(beside),
            beside,
        );
        let has_columns = columns.is_some();
        let has_head = head.is_some();
        let (side, edge) = (self.inside(), self.edge());
        let main = |column: Div| {
            column
                .children(head)
                .child(div().when(has_head, |line| line.mt(px(more))).child(values))
        };
        let column = || {
            let column = div().flex().flex_col().flex_1().min_w_0();
            column.spaced(Gap::Rows, self.s.rows)
        };
        let foot = self.foot(&under, align).map(|foot| foot.mt(px(more)));
        let main = if ringed {
            let dial = self.dial(&block.main.iter().collect::<Vec<_>>(), RING, color);
            let line = div().flex().items_center().gap(px(RING_GAP)).child(dial);
            column().child(line.child(main(column())))
        } else {
            main(column())
        };
        let text = div()
            .relative()
            .flex()
            .justify_between()
            .gap(px(gap))
            .spaced(Gap::Within, gap)
            .px(px(side))
            .py(px(edge))
            .child(main.children(foot))
            .children(columns);
        let title_height = f32::from(theme::font(17.));
        let ends = graph == DeskGraph::Side;
        // How far the text reaches, from where the curve starts.
        let reach = side + values_width.max(foot_width.min(inner));
        let starts = (whole + 2. * side) * (1. - SIDE);
        let behind = Behind {
            corner: self.i.corner(),
            side: match align {
                Align::Center | Align::Right => f32::MAX,
                _ if ends && reach <= starts => f32::MIN,
                _ if ends => reach - starts,
                _ => side + values_width.max(foot_width.min(inner)).min(inner * 0.72),
            },
            band: if has_columns {
                edge + f32::from(theme::font(36.))
            } else if beside.is_some() {
                edge + title_height
            } else {
                0.
            },
        };
        div()
            .size_full()
            .when(block.curve.iter().any(|series| series.len() > 1), |tile| {
                let curve = curve(block.curve.clone(), behind, color).absolute();
                tile.child(match ends {
                    true => curve.top_0().bottom_0().right_0().w(relative(SIDE)),
                    false => curve.inset_0(),
                })
            })
            .child(text)
    }

    /// What a reading beside a tile's name takes of its line.
    fn beside_width(&self, beside: Option<&Value>) -> f32 {
        beside.map_or(0., |value| {
            self.s.apart(HEAD_GAP) + rest_width(value, REST, self.window, self.cx)
        })
    }

    /// The other readings of a block: a temperature for beside its name,
    /// and those for under its value; none when columns show them.
    fn split<'b>(&self, block: &'b Block, shown: bool) -> (Option<&'b Value>, Vec<&'b Value>) {
        if shown {
            return (None, Vec::new());
        }
        let mut rest = block.rest.iter().collect::<Vec<_>>();
        let raised = block.raised.filter(|at| *at < rest.len());
        (raised.map(|at| rest.remove(at)), rest)
    }

    /// How the pair of `block` stands over its bars in `inner` pixels: side
    /// by side in the largest size both halves hold at their widest, or, in
    /// a tile too narrow for any, one under the other.
    fn halves(&self, block: &Block, shared: bool, inner: f32) -> (Face, bool) {
        const SIZES: [Face; 3] = [PAIR_BAR, display(13.5, 10.5), display(12.5, 10.)];
        let half = (inner - self.s.apart(HALVES_GAP)) / 2.;
        let holds = |size: &Face| {
            block.main.iter().all(|value| {
                let mark = text_width(
                    &value.mark,
                    11.5,
                    FontWeight::NORMAL,
                    false,
                    self.window,
                    self.cx,
                );
                let digits = shared.then(|| figures(&value.widest));
                let room = written_width(
                    digits.as_deref().unwrap_or(&value.widest),
                    *size,
                    FontWeight::SEMIBOLD,
                    self.window,
                    self.cx,
                );
                mark + MARK_GAP + room <= half
            })
        };
        match SIZES.into_iter().find(holds) {
            Some(size) => (size, true),
            None => (PAIR_BAR, false),
        }
    }

    /// A tile with bars, each right under the value it belongs to and as
    /// wide as the tile or as its half of it. One taller than it needs, for
    /// the tile beside it, has what is left below: the bars of a row line up.
    fn barred(&self, block: &Block, inner: f32, spans: bool) -> Div {
        let color = self.color(block);
        let pair = block.main.len() > 1;
        let columns = (spans && !pair)
            .then(|| self.bar_columns(block, inner, color))
            .flatten();
        let (beside, under) = if pair {
            self.split(block, false)
        } else {
            (None, block.rest.iter().collect())
        };
        let unit = shared_unit(&block.main);
        // What the name leaves room for on its line.
        let taken = if pair {
            self.beside_width(beside)
                + unit.as_ref().map_or(0., |unit| {
                    6. + text_width(unit, 11., FontWeight::NORMAL, false, self.window, self.cx)
                })
        } else {
            block.main.first().map_or(0., |value| {
                let weight = FontWeight::SEMIBOLD;
                self.s.apart(HEAD_GAP)
                    + marked(self.mark_width(block))
                    + reserved(value, VALUE_BAR, weight, self.window, self.cx)
            })
        };
        let head =
            div()
                .flex()
                .items_baseline()
                .justify_between()
                .gap(px(self.s.apart(HEAD_GAP)))
                .line_height(theme::font(if pair { 18. } else { 21. }))
                .child(
                    div()
                        .flex()
                        .items_baseline()
                        .gap(px(6.))
                        .min_w_0()
                        .child(self.title(block, inner - taken))
                        .children(unit.clone().map(|unit| {
                            self.i.write(unit, 11., FontWeight::NORMAL, self.i.faint())
                        })),
                )
                .children(beside.map(|value| rest(value, REST, &self.i)))
                .when(!pair, |head| {
                    head.children(block.main.first().map(|value| {
                        let single = div()
                            .flex()
                            .flex_none()
                            .items_baseline()
                            .children(
                                warning(value.level, 9., &self.i)
                                    .map(|mark| mark.mr(px(5.)).self_center()),
                            )
                            .children(self.mark(value))
                            .child(written(
                                &value.text,
                                value,
                                VALUE_BAR,
                                FontWeight::SEMIBOLD,
                                &self.i,
                            ));
                        noted(single, || value.key.clone())
                    }))
                });
        let bars = if pair {
            let (size, abreast) = self.halves(block, unit.is_some(), inner);
            div()
                .flex()
                .when(!abreast, |bars| {
                    bars.flex_col()
                        .gap(px(self.s.rows))
                        .spaced(Gap::Rows, self.s.rows)
                })
                .when(abreast, |bars| {
                    bars.gap(px(self.s.apart(HALVES_GAP)))
                        .spaced(Gap::Within, HALVES_GAP)
                })
                .children(block.main.iter().map(|value| {
                    let text = match &unit {
                        Some(_) => figures(&value.text),
                        None => value.text.clone(),
                    };
                    let half = div()
                        .when(abreast, |half| half.flex_1())
                        .min_w_0()
                        .child(
                            div()
                                .flex()
                                .items_baseline()
                                .justify_between()
                                .gap(px(MARK_GAP))
                                .line_height(theme::font(19.))
                                .child(self.i.write(
                                    value.mark.clone(),
                                    11.5,
                                    FontWeight::NORMAL,
                                    self.i.title(),
                                ))
                                .child(written(&text, value, size, FontWeight::SEMIBOLD, &self.i)),
                        )
                        .child(track(value, 6., color, &self.i).mt(px(3.)));
                    noted(half, || value.key.clone())
                }))
        } else {
            div().children(
                block
                    .main
                    .first()
                    .filter(|value| value.bar)
                    .map(|value| track(value, 6., color, &self.i)),
            )
        };
        let foot = match columns {
            Some(columns) => Some(columns),
            None => self.foot(&under, Align::Left),
        };
        div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .gap(px(self.s.rows))
            .spaced(Gap::Rows, self.s.rows)
            .px(px(self.inside()))
            .py(px(self.edge()))
            // A pair's name may be hidden, with nothing beside it.
            .when(
                !pair || !block.title.is_empty() || unit.is_some() || beside.is_some(),
                |tile| tile.child(head),
            )
            .child(bars)
            .children(foot)
    }

    /// A column a reading, its name before its value, a bar under both where
    /// it has a limit; none where `room` does not hold them all.
    fn bar_columns(&self, block: &Block, room: f32, color: Hsla) -> Option<Div> {
        let gap = self.s.apart(HALVES_GAP);
        let widths = block
            .rest
            .iter()
            .map(|value| {
                let regular = FontWeight::NORMAL;
                let name = text_width(&value.name, 11.5, regular, false, self.window, self.cx);
                name + MARK_GAP + reserved(value, COLUMN_BAR, regular, self.window, self.cx)
            })
            .collect::<Vec<_>>();
        let taken = widths.iter().sum::<f32>() + gap * (widths.len() as f32 - 1.);
        (!widths.is_empty() && taken <= room).then(|| {
            div()
                .flex()
                .gap(px(gap))
                .children(block.rest.iter().zip(widths).map(|(value, width)| {
                    let column = div()
                        .w(px(width))
                        .flex_grow(1.)
                        .flex_shrink_0()
                        .child(
                            div()
                                .flex()
                                .items_baseline()
                                .justify_between()
                                .gap(px(MARK_GAP))
                                .line_height(theme::font(17.))
                                .child(self.i.write(
                                    value.name.clone(),
                                    11.5,
                                    FontWeight::NORMAL,
                                    self.i.title(),
                                ))
                                .child(written(
                                    &value.text,
                                    value,
                                    COLUMN_BAR,
                                    FontWeight::NORMAL,
                                    &self.i,
                                )),
                        )
                        .when(value.bar && !value.quiet, |column| {
                            column.child(track(value, 4., color, &self.i).mt(px(2.)))
                        });
                    noted(column, || value.key.clone())
                }))
        })
    }

    /// What a tile that shows its values alike has under one of them, the
    /// one at `index`: a bar, a ring or its recent values, `height` high.
    fn drawn_under(&self, block: &Block, index: usize, value: &Value, height: f32) -> Option<Div> {
        let color = own_color(value.tone, value.metric, self.p);
        match value.graph {
            DeskGraph::None => None,
            DeskGraph::Ring => Some(div().h(px(height)).flex().items_center().when(
                value.bar && !value.quiet,
                |line| {
                    let stroke = (height / 5.).round();
                    line.child(self.dial(&[value], [height, stroke], color))
                },
            )),
            DeskGraph::Bar => Some(
                div()
                    .h(px(height))
                    .flex()
                    .items_center()
                    .when(value.bar && !value.quiet, |bar| {
                        bar.child(track(value, 5., color, &self.i))
                    }),
            ),
            DeskGraph::Curve | DeskGraph::Side => {
                let series = block.curve.get(index).cloned().unwrap_or_default();
                // Beside the text rather than behind it.
                let behind = Behind {
                    side: f32::MIN,
                    band: 0.,
                    corner: 6.,
                };
                Some(
                    div()
                        .relative()
                        .h(px(height))
                        .child(curve(vec![series], behind, color).absolute().inset_0()),
                )
            }
        }
    }

    /// The name over a tile's values where they are alike.
    fn over(&self, block: &Block, inner: f32) -> Option<Div> {
        self.head(block, inner, None)
            .map(|head| head.mb(px(self.s.more().max(0.))))
    }

    /// A tile that shows its values alike, in columns of one width: each its
    /// name over its value, and what the tile draws under that.
    fn beside(&self, block: &Block, inner: f32) -> Div {
        const SIZES: [Face; 3] = [PAIR, display(13.5, 10.5), display(12.5, 10.)];
        let gap = self.s.within;
        let cells = block.cells().collect::<Vec<_>>();
        let name = |value: &Value| {
            let normal = FontWeight::NORMAL;
            text_width(&value.name, 11.5, normal, false, self.window, self.cx)
        };
        let room = |size: Face| {
            let value = |value: &&Value| {
                rate_warning_width(value)
                    + reserved(value, size, FontWeight::SEMIBOLD, self.window, self.cx)
            };
            cells.iter().map(value).fold(0., f32::max)
        };
        // As large as leaves two beside each other, where any size does.
        let size = SIZES
            .into_iter()
            .find(|size| abreast(cells.len(), room(*size), gap, inner) > 1)
            .unwrap_or(PAIR);
        let columns = abreast(cells.len(), room(size), gap, inner);
        let width = ((inner - gap * (columns - 1) as f32) / columns as f32).max(0.);
        let each = |(index, value): (usize, &&Value)| {
            let caption = if name(value) <= width || value.brief.is_empty() {
                &value.name
            } else {
                &value.brief
            };
            let cell = div()
                .w(px(width))
                .flex_none()
                .child(
                    kept(block.align, div().flex())
                        .h(theme::font(16.))
                        .items_center()
                        .child(self.i.cut(self.i.write(
                            caption.clone(),
                            11.5,
                            FontWeight::NORMAL,
                            self.i.title(),
                        ))),
                )
                .child(
                    kept(block.align, div().flex())
                        .h(theme::font(20.))
                        .items_center()
                        .child(written(
                            &value.text,
                            value,
                            size,
                            FontWeight::SEMIBOLD,
                            &self.i,
                        ))
                        .children(trailing_warning(value, &self.i)),
                )
                .children(
                    self.drawn_under(
                        block,
                        index,
                        value,
                        match value.graph {
                            DeskGraph::Curve | DeskGraph::Side => 18.,
                            DeskGraph::Ring => 22.,
                            DeskGraph::None | DeskGraph::Bar => 7.,
                        },
                    )
                    .map(|drawn| match value.graph {
                        DeskGraph::Ring => kept(block.align, drawn),
                        _ => drawn,
                    }),
                );
            noted(cell, || value.key.clone())
        };
        let cells = cells.iter().enumerate().map(each).collect::<Vec<_>>();
        self.even(block, inner).child(
            div()
                .flex()
                .flex_wrap()
                .gap_x(px(gap))
                .gap_y(px(self.s.rows + 2.))
                .spaced(Gap::Within, gap)
                .spaced(Gap::Rows, self.s.rows)
                .children(cells),
        )
    }

    /// What a tile's values, alike, stand in: under its name.
    fn even(&self, block: &Block, inner: f32) -> Div {
        div()
            .relative()
            .flex()
            .flex_col()
            .spaced(Gap::Rows, self.s.rows)
            .px(px(self.inside()))
            .py(px(self.edge()))
            .children(self.over(block, inner))
    }

    /// A tile that shows its values alike, a line each: its name, what the
    /// tile draws of it, and its value at the end.
    fn lines(&self, block: &Block, inner: f32) -> Div {
        let gap = self.s.apart(HALVES_GAP);
        let normal = FontWeight::NORMAL;
        let widest = |width: &dyn Fn(&Value) -> f32| block.cells().map(width).fold(0., f32::max);
        let values = widest(&|value| {
            rate_warning_width(value)
                + reserved(value, COLUMN, FontWeight::SEMIBOLD, self.window, self.cx)
        });
        let names =
            widest(&|value| text_width(&value.name, 12., normal, false, self.window, self.cx));
        let names = whole_pixels(
            names.min((inner - values - gap).max(0.)),
            self.window.scale_factor(),
        );
        // What is left between the two is for the bars or curves.
        let between = inner - names - values - 2. * gap;
        let line = |(index, value): (usize, &Value)| {
            let drawn = (between >= 24.)
                .then(|| self.drawn_under(block, index, value, 14.))
                .flatten()
                .map(|drawn| match value.graph {
                    DeskGraph::Ring => drawn.justify_end(),
                    _ => drawn,
                });
            let line =
                div()
                    .flex()
                    .items_center()
                    .gap(px(gap))
                    .spaced(Gap::Within, gap)
                    .h(theme::font(20. + self.s.more()))
                    .child(
                        div()
                            .flex()
                            .map(|name| match &drawn {
                                Some(_) => name.flex_none().w(px(names)),
                                None => name.flex_1().min_w_0(),
                            })
                            .child(self.i.cut(self.i.write(
                                value.name.clone(),
                                12.,
                                normal,
                                self.i.title(),
                            ))),
                    )
                    .children(drawn.map(|drawn| drawn.flex_1().min_w_0()))
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .justify_end()
                            .min_w(px(values))
                            .child(written(
                                &value.text,
                                value,
                                COLUMN,
                                FontWeight::SEMIBOLD,
                                &self.i,
                            ))
                            .children(trailing_warning(value, &self.i)),
                    );
            noted(line, || value.key.clone())
        };
        self.even(block, inner)
            .children(block.cells().enumerate().map(line).collect::<Vec<_>>())
    }

    /// A tile of the strip, as wide as its values at their widest.
    fn piece(&self, block: &Block) -> Div {
        let color = self.color(block);
        let limited = |value: &Value| value.bar && value.graph == DeskGraph::Bar;
        // All of them alike, or its first and the others after it.
        let alike = block.arrange != DeskArrange::Lead;
        let pair = alike || block.main.len() > 1;
        let leading = if alike {
            block.cells().collect::<Vec<_>>()
        } else {
            block.main.iter().collect()
        };
        let (beside, under) = self.split(block, alike);
        let room = |value: &Value, size: Face| {
            reserved(value, size, FontWeight::SEMIBOLD, self.window, self.cx)
        };
        let bar = |value: &Value| {
            let color = own_color(value.tone, value.metric, self.p);
            track(value, 5., color, &self.i).mt(px(2.))
        };
        let leading = together(leading, self.stacked);
        let under = together(under, self.stacked);
        // Two lines of rates are higher than the one value beside them.
        let tall = (leading.iter().chain(&under)).any(|(_, other)| other.is_some());
        let rates = |pair: [&Value; 2], letters: Lettering, bars: bool| {
            let lines = [RATE_LINE; 2];
            let rows = stacked(pair, letters, lines, &self.i, self.window, self.cx);
            let rows = rows.into_iter().zip(pair).map(|(row, value)| {
                let bar = (bars && limited(value)).then(|| {
                    let color = own_color(value.tone, value.metric, self.p);
                    track(value, 3., color, &self.i)
                });
                div().child(row).children(bar)
            });
            div().flex().flex_col().flex_none().children(rows)
        };
        let values = div()
            .flex()
            .map(|values| match tall {
                true => values.items_center(),
                false => values.items_start(),
            })
            .gap(px(self.s.within))
            .spaced(Gap::Within, self.s.within)
            .line_height(theme::font(23.))
            .children(leading.iter().map(|(value, other)| {
                if let Some(other) = other {
                    return rates([value, other], RATES, true);
                }
                let (shown, width) = if pair {
                    let mark = text_width(
                        &value.mark,
                        11.5,
                        FontWeight::NORMAL,
                        false,
                        self.window,
                        self.cx,
                    );
                    (
                        self.half(value, &value.text, PAIR, mark),
                        marked(mark) + room(value, PAIR) + rate_warning_width(value),
                    )
                } else {
                    (
                        self.single(value, VALUE_STRIP),
                        marked(self.mark_width(block)) + room(value, VALUE_STRIP),
                    )
                };
                // Each of a pair over its own bar.
                div()
                    .min_w(px(width))
                    .child(shown)
                    .when(pair && limited(value), |half| half.child(bar(value)))
            }))
            .children(under.iter().map(|(value, other)| match other {
                Some(other) => rates([value, other], OTHER_RATES, false),
                None => rest(value, REST, &self.i).min_w(px(rest_width(
                    value,
                    REST,
                    self.window,
                    self.cx,
                ))),
            }));
        // Behind all of the text, or after it.
        let ends = block.graph == DeskGraph::Side;
        let behind = Behind {
            side: if ends { f32::MIN } else { f32::MAX },
            band: 0.,
            corner: self.i.corner(),
        };
        let first = block.main.first();
        let dial = first
            .filter(|value| block.graph == DeskGraph::Ring && !alike && value.bar)
            .map(|_| self.dial(&block.main.iter().collect::<Vec<_>>(), [32., 4.], color));
        let text = div()
            .flex()
            .flex_col()
            .justify_center()
            .children(self.head(block, f32::MAX, beside))
            .child(values)
            // A single value's goes under all the tile holds.
            .when(!pair, |tile| {
                tile.children(first.filter(|value| limited(value)).map(bar))
            });
        let recent = block.leading_curve();
        let curved = recent.iter().any(|series| series.len() > 1);
        let after = if ends && curved { SIDE_STRIP } else { 0. };
        self.i
            .tiled(div(), color)
            .overflow_hidden()
            .when(curved, |tile| {
                let curve = curve(recent.to_vec(), behind, color).absolute();
                tile.child(match ends {
                    true => curve.top_0().bottom_0().right_0().w(px(SIDE_STRIP)),
                    false => curve.inset_0(),
                })
            })
            .child(
                div()
                    .relative()
                    .flex()
                    // Without a ring its lines keep to those of the tiles
                    // beside it, which may be higher.
                    .map(|inside| match dial {
                        Some(_) => inside.items_center().h_full(),
                        None => inside.items_start(),
                    })
                    .gap(px(RING_GAP))
                    .pl(px(self.inside()))
                    .pr(px(self.inside() + after))
                    .pt(px(self.edge()))
                    .pb(px(match tall {
                        true => (self.edge() - LOWER).max(1.),
                        false => self.edge(),
                    }))
                    .children(dial)
                    .child(text),
            )
    }
}
