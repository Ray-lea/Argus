//! The desktop monitor's tiles: one a device, over its recent curve, with a
//! bar right under its value, or with neither. As many stand in a row as
//! the width chosen holds, each row filled; in a strip each is as wide as
//! its values. A tile that has the room writes its other readings in
//! columns with their names, one that does not under its value.
use super::blocks::{
    Behind, Inks, MARK_GAP, REST, Shown, curve, figures, flow, rate_warning_width, reserved, rest,
    rest_width, shared_unit, track, trailing_warning, warning, written, written_width,
};
use super::*;
use crate::settings::DeskGraph;
use argus_view_logic::desk_blocks::{Block, Cell as Value, tile_rows};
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

/// The room of a mark `mark` wide and of what lies between it and its
/// value; none for a value whose mark is hidden.
fn marked(mark: f32) -> f32 {
    if mark > 0. { mark + MARK_GAP } else { 0. }
}

/// What every tile is drawn with.
struct Tiles<'a> {
    i: Inks,
    s: Spaces,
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
        .children(rows.into_iter().map(|row| {
            div()
                .flex()
                .items_stretch()
                .gap(px(gap))
                .children(row.into_iter().map(|(index, span)| {
                    let block = &shown.blocks[index];
                    let wide = column * span as f32 + gap * (span - 1) as f32;
                    tiles
                        .tile(block, wide, span > 1)
                        // Alone in its row it takes what room there is: the
                        // components page shows it wider than it is.
                        .map(|tile| match columns {
                            1 => tile.flex_1().min_w_0(),
                            _ => tile.w(px(wide)).flex_none(),
                        })
                        .children(spot(shown, block))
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
        p,
        window,
        cx,
    };
    let blocks = shown
        .blocks
        .iter()
        .map(|block| tiles.piece(block).children(spot(shown, block)))
        .collect();
    flow(blocks, room, spaces.groups, spaces.edge, extent)
}

/// Notes where `block` is drawn, in the monitor's window.
fn spot(shown: &Shown, block: &Block) -> Option<Canvas<()>> {
    let spots = shown.spots.as_ref()?;
    Some(spot_probe(spots, block.first.clone()))
}

impl Tiles<'_> {
    fn color(&self, block: &Block) -> Hsla {
        metric_color(block.metric, *self.p)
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
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(self.s.apart(HEAD_GAP)))
                .h(theme::font(17.))
                .child(self.title(block, room))
                .children(beside.map(|value| rest(value, REST, &self.i)))
        })
    }

    /// A tile `width` wide; `spans` more than one column.
    fn tile(&self, block: &Block, width: f32, spans: bool) -> Div {
        let inner = width - 2. * (self.s.inside + 1.);
        let content = match block.graph {
            DeskGraph::Bar => self.barred(block, inner, spans),
            _ => self.plotted(block, inner, spans),
        };
        self.i
            .tiled(div())
            .relative()
            .overflow_hidden()
            .child(content)
    }

    /// The value of a block of one, ▲ after it past a limit.
    fn single(&self, value: &Value, size: Face) -> Div {
        div()
            .flex()
            .flex_none()
            .items_baseline()
            .child(written(
                &value.text,
                value,
                size,
                FontWeight::SEMIBOLD,
                &self.i,
            ))
            .children(warning(value.level, 10., &self.i).map(|mark| mark.ml(px(7.)).self_center()))
    }

    /// One of a pair: its mark, `mark` wide, then its value, written `text`.
    fn half(&self, value: &Value, text: &str, size: Face, mark: f32) -> Div {
        div()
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
            .children(trailing_warning(value, &self.i))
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
    fn foot(&self, values: &[&Value]) -> Option<Div> {
        (!values.is_empty()).then(|| {
            div()
                .flex()
                .flex_wrap()
                .gap_x(px(self.s.apart(FOOT_GAP)))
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
            let columns =
                div()
                    .flex()
                    .flex_none()
                    .gap(px(gap))
                    .children(block.rest.iter().zip(widths).map(|(value, width)| {
                        let name = value.name.clone();
                        div()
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
                                        warning(value.level, 8., &self.i)
                                            .map(|mark| mark.mr(px(3.))),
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
                            )
                    }));
            (columns, taken)
        })
    }

    /// A tile over its curve, or without one: its name, its value, its
    /// other readings.
    fn plotted(&self, block: &Block, inner: f32, spans: bool) -> Div {
        let pair = block.main.len() > 1;
        let wide = spans && inner > 240.;
        let size = if wide { VALUE_WIDE } else { VALUE };
        let marks = self.mark_width(block);
        // The room its values take at their widest, for the readings beside
        // them and for the curve behind them.
        let value_widths = block
            .main
            .iter()
            .map(|value| {
                let (size, mark) = if pair {
                    (PAIR, marked(marks) + rate_warning_width(value))
                } else {
                    (size, 0.)
                };
                mark + reserved(value, size, FontWeight::SEMIBOLD, self.window, self.cx)
            })
            .collect::<Vec<_>>();
        let (gap, apart) = (self.s.within, self.s.apart(HALVES_GAP));
        let values_width = if pair && wide {
            value_widths.iter().sum::<f32>() + apart
        } else {
            value_widths.iter().copied().fold(0., f32::max)
        };
        let columns = wide
            .then(|| self.columns(block, inner - values_width - gap))
            .flatten();
        let (columns, columns_width) = match columns {
            Some((columns, width)) => (Some(columns), width + gap),
            None => (None, 0.),
        };
        // One temperature stands beside the name, where the tile has one.
        let (beside, under) = self.split(block, columns.is_some());
        // The lines leave their usual gaps themselves.
        let more = self.s.more();
        let values = if pair {
            div()
                .flex()
                .mt(px(1.))
                .when(!wide, |values| values.flex_col().gap(px(more.max(0.))))
                .when(wide, |values| values.gap(px(apart)))
                .children(block.main.iter().zip(&value_widths).map(|(value, width)| {
                    self.half(value, &value.text, PAIR, marks)
                        .h(theme::font(if wide { 26. } else { 19. }))
                        .items_center()
                        .when(wide, |half| half.min_w(px(*width)))
                }))
        } else {
            div()
                .flex()
                .items_center()
                .h(theme::font(28.))
                .children(block.main.first().map(|value| self.single(value, size)))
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
        let (side, edge) = (self.s.inside, self.edge());
        let text = div()
            .relative()
            .flex()
            .justify_between()
            .gap(px(gap))
            .px(px(side))
            .py(px(edge))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .children(head)
                    .child(div().when(has_head, |line| line.mt(px(more))).child(values))
                    .children(self.foot(&under).map(|foot| foot.mt(px(more)))),
            )
            .children(columns);
        let title_height = f32::from(theme::font(17.));
        let behind = Behind {
            side: side + values_width.max(foot_width.min(inner)).min(inner * 0.72),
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
                tile.child(
                    curve(block.curve.clone(), behind, self.color(block))
                        .absolute()
                        .inset_0(),
                )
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
        // The first temperature without a name: its unit says enough.
        let beside = rest
            .iter()
            .position(|value| value.mark.is_empty() && value.text.contains('°'))
            .map(|at| rest.remove(at));
        (beside, rest)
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
                self.s.apart(HEAD_GAP) + reserved(value, VALUE_BAR, weight, self.window, self.cx)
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
                        div()
                            .flex()
                            .flex_none()
                            .items_baseline()
                            .children(
                                warning(value.level, 9., &self.i)
                                    .map(|mark| mark.mr(px(5.)).self_center()),
                            )
                            .child(written(
                                &value.text,
                                value,
                                VALUE_BAR,
                                FontWeight::SEMIBOLD,
                                &self.i,
                            ))
                    }))
                });
        let bars = if pair {
            let (size, abreast) = self.halves(block, unit.is_some(), inner);
            div()
                .flex()
                .when(!abreast, |bars| bars.flex_col().gap(px(self.s.rows)))
                .when(abreast, |bars| bars.gap(px(self.s.apart(HALVES_GAP))))
                .children(block.main.iter().map(|value| {
                    let text = match &unit {
                        Some(_) => figures(&value.text),
                        None => value.text.clone(),
                    };
                    div()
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
                        .child(track(value, 6., color, &self.i).mt(px(3.)))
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
            None => self.foot(&under),
        };
        div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .gap(px(self.s.rows))
            .px(px(self.s.inside))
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
                    div()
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
                        })
                }))
        })
    }

    /// A tile of the strip, as wide as its values at their widest.
    fn piece(&self, block: &Block) -> Div {
        let color = self.color(block);
        let bars = block.graph == DeskGraph::Bar;
        let pair = block.main.len() > 1;
        let (beside, under) = self.split(block, false);
        let room = |value: &Value, size: Face| {
            reserved(value, size, FontWeight::SEMIBOLD, self.window, self.cx)
        };
        let bar = |value: &Value| track(value, 5., color, &self.i).mt(px(2.));
        let values = div()
            .flex()
            .items_start()
            .gap(px(self.s.within))
            .line_height(theme::font(23.))
            .children(block.main.iter().map(|value| {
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
                    (self.single(value, VALUE_STRIP), room(value, VALUE_STRIP))
                };
                // Each of a pair over its own bar.
                div()
                    .min_w(px(width))
                    .child(shown)
                    .when(bars && pair && value.bar, |half| half.child(bar(value)))
            }))
            .children(under.iter().map(|value| {
                rest(value, REST, &self.i).min_w(px(rest_width(value, REST, self.window, self.cx)))
            }));
        let behind = Behind {
            side: f32::MAX,
            band: 0.,
        };
        let text = div()
            .relative()
            .flex()
            .flex_col()
            .justify_center()
            .px(px(self.s.inside))
            .py(px(self.edge()))
            .children(self.head(block, f32::MAX, beside))
            .child(values)
            // A single value's goes under all the tile holds.
            .when(bars && !pair, |tile| {
                tile.children(block.main.first().filter(|value| value.bar).map(bar))
            });
        self.i
            .tiled(div())
            .overflow_hidden()
            .when(block.curve.iter().any(|series| series.len() > 1), |tile| {
                tile.child(
                    curve(block.curve.clone(), behind, color)
                        .absolute()
                        .inset_0(),
                )
            })
            .child(text)
    }
}
