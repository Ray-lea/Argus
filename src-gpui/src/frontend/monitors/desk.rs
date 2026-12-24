//! How the desktop monitor draws its readings, in its window and in the
//! style previews on the components page: a panel of groups, one device's
//! readings to a group, as a list, curves or gauges; or a strip along a
//! screen edge, wrapping between groups where the display is too narrow.
use super::*;
use crate::settings::{DeskGrouping, DeskLayout, DeskStyle};
use gpui_kit::component::{ActiveTheme, ThemeMode};
use gpui_kit::gpui::ceil_to_device_pixel;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

pub(in crate::frontend) use argus_view_logic::monitor_projection::{
    CURVE_SAMPLES, Curve, groups, panel_width, pieces,
};

/// What the monitor draws: its readings, their curves (none unless it
/// shows curves) and how; and, in its window, where it drew each group.
pub(in crate::frontend) struct Drawn<'a> {
    pub gauges: &'a [Gauge],
    pub curves: &'a [Curve],
    pub style: DeskStyle,
    pub grouping: DeskGrouping,
    pub value_color: Option<[u8; 3]>,
    pub spots: Option<Spots>,
}

thread_local! {
    static VALUE_COLOR: Cell<Option<[u8; 3]>> = const { Cell::new(None) };
}

fn custom_hsla([r, g, b]: [u8; 3]) -> Hsla {
    gpui_kit::gpui::rgba((u32::from(r) << 24) | (u32::from(g) << 16) | (u32::from(b) << 8) | 0xFF)
        .into()
}

/// Where the groups were drawn, each by its first reading's key: what the
/// pointer can rest on in the monitor's window (`shell::desk::set_spots`).
pub(in crate::frontend) type Spots = Rc<RefCell<Vec<(String, Bounds<Pixels>)>>>;

/// Notes where the group it is the last child of is drawn.
fn spot_probe(spots: &Spots, reading: String) -> Canvas<()> {
    let spots = spots.clone();
    canvas(
        move |bounds, _, _| spots.borrow_mut().push((reading, bounds)),
        |_, _, _, _| {},
    )
    .absolute()
    .inset_0()
}

/// How a value is drawn: its figures and its units, in pixels at the
/// theme's base font size; figures in the display face when `display`.
#[derive(Clone, Copy)]
struct Face {
    figure: f32,
    unit: f32,
    display: bool,
}

/// A group's first reading.
const BIG: Face = Face {
    figure: 20.,
    unit: 12.5,
    display: true,
};
/// Rates beside a group's name.
const RATE: Face = Face {
    figure: 16.,
    unit: 11.5,
    display: true,
};
/// Rates in a tile, and values in the strip.
const TALL: Face = Face {
    figure: 17.,
    unit: 12.,
    display: true,
};
/// The other readings of a group.
const SMALL: Face = Face {
    figure: 14.,
    unit: 11.5,
    display: false,
};
/// The other readings beside a curve.
const KEYED: Face = Face {
    figure: 13.5,
    unit: 11.5,
    display: false,
};

/// Bounded thread-local cache of measured text widths for the desktop monitor
/// and its style previews, avoiding 40–70 DirectWrite `layout_line` calls per sample.
const MAX_WIDTH_ENTRIES: usize = 512;

thread_local! {
    static WIDTH_CACHE: RefCell<HashMap<u64, (String, f32)>> = RefCell::new(HashMap::new());
}

pub(super) fn clear_width_cache() {
    WIDTH_CACHE.with_borrow_mut(|cache| *cache = HashMap::new());
}

/// The width of `text` at `size`, in the display face when `display`.
fn text_width(
    text: &str,
    size: f32,
    weight: FontWeight,
    display: bool,
    window: &Window,
    cx: &App,
) -> f32 {
    if text.is_empty() {
        return 0.;
    }
    let font_px = theme::font(size);
    let key = super::super::charts::hash_of((
        argus_core::i18n::locale().tag(),
        f32::from(font_px).to_bits(),
        window.scale_factor().to_bits(),
        display,
        weight.0.to_bits(),
        text,
    ));
    if let Some(cached) = WIDTH_CACHE.with_borrow(|cache| {
        cache
            .get(&key)
            .filter(|(saved, _)| saved == text)
            .map(|(_, width)| *width)
    }) {
        return cached;
    }
    let mut run = theme::text_run(text, weight, cx);
    if display {
        run.font.family = theme::display_font();
    }
    let width = f32::from(
        window
            .text_system()
            .layout_line(text, font_px, &[run], None)
            .width,
    )
    .ceil();
    WIDTH_CACHE.with_borrow_mut(|cache| {
        if cache.len() >= MAX_WIDTH_ENTRIES {
            cache.clear();
        }
        cache.insert(key, (text.to_owned(), width));
    });
    width
}

/// `width` rounded up to whole device pixels at `scale`, for a box that
/// holds a text that wide: a width given as it is gets rounded to the
/// nearest device pixel, which can be less than the text needs ("内存" at
/// 13 px is 32.5 device pixels at 125 %, its box 32), and a truncated text
/// then ends in an ellipsis.
fn whole_pixels(width: f32, scale: f32) -> f32 {
    ceil_to_device_pixel(width, scale) / scale
}

/// The room between pieces of a value: before a unit, and before a figure
/// after one ("5 天 14 小时").
fn spacing(unit: bool) -> f32 {
    if unit { 2. } else { 4. }
}

/// How wide `text` draws as a value in `size`.
fn value_width(text: &str, size: Face, window: &Window, cx: &App) -> f32 {
    pieces(text)
        .iter()
        .enumerate()
        .map(|(index, (piece, unit))| {
            let gap = if index == 0 { 0. } else { spacing(*unit) };
            gap + if *unit {
                text_width(piece, size.unit, FontWeight::MEDIUM, false, window, cx)
            } else {
                text_width(
                    piece,
                    size.figure,
                    FontWeight::SEMIBOLD,
                    size.display,
                    window,
                    cx,
                )
            }
        })
        .sum()
}

/// A value: figures in `color`, units smaller in `unit` (the same colour
/// when the reading is high), on one baseline, left to right in any interface.
fn value(text: &str, size: Face, color: Hsla, unit: Hsla) -> Div {
    let display = size.display.then(theme::display_font);
    let value = div()
        .flex()
        .flex_none()
        .items_baseline()
        .whitespace_nowrap()
        .children(
            pieces(text)
                .into_iter()
                .enumerate()
                .map(|(index, (piece, is_unit))| {
                    div()
                        .when(index > 0, |piece| piece.ml(px(spacing(is_unit))))
                        .text_size(theme::font(if is_unit { size.unit } else { size.figure }))
                        .font_weight(if is_unit {
                            FontWeight::MEDIUM
                        } else {
                            FontWeight::SEMIBOLD
                        })
                        .text_color(if is_unit { unit } else { color })
                        .when_some(display.clone().filter(|_| !is_unit), |piece, face| {
                            piece.font_family(face)
                        })
                        .child(piece)
                }),
        );
    left_to_right(value).flex_none()
}

/// The colour of a value at `level`: amber when high, red when critical,
/// none while normal.
fn level_color(level: Level, p: &Palette) -> Option<Hsla> {
    match level {
        Level::Normal => None,
        Level::High => Some(p.heat),
        Level::Critical => Some(p.danger),
    }
}

/// A value at `level`: figures and units in its colour when it has one.
fn leveled(text: &str, level: Level, size: Face, p: &Palette) -> Div {
    match level_color(level, p).or_else(|| VALUE_COLOR.get().map(custom_hsla)) {
        Some(color) => value(text, size, color, color),
        None => value(text, size, p.ink, p.muted),
    }
}

/// A gauge's single value, amber when high, red when critical.
fn reading(gauge: &Gauge, size: Face, p: &Palette) -> Div {
    if let Some(part) = gauge.parts.first()
        && part.quiet
    {
        return value(&part.text, size, p.muted, p.muted);
    }
    let text = gauge.parts.first().map_or("", |part| part.text.as_str());
    leveled(text, gauge.level, size, p)
}

/// The width a gauge's single value keeps: its widest text's.
fn reserve(gauge: &Gauge, size: Face, window: &Window, cx: &App) -> f32 {
    gauge.parts.first().map_or(0., |part| {
        value_width(&part.widest, size, window, cx).max(value_width(&part.text, size, window, cx))
    })
}

/// The colour of a gauge's device, or amber when it is high, red when
/// critical.
fn tint(gauge: &Gauge, p: &Palette) -> Hsla {
    level_color(gauge.level, p).unwrap_or_else(|| metric_color(gauge.reading.metric, *p))
}

/// What a reading is called beside its group's first: the metric's option
/// on the components page ("温度", "用量").
fn option(gauge: &Gauge) -> String {
    label(&format!(
        "components.metric.{}.option",
        metric_key(gauge.reading.metric)
    ))
}

/// A reading's name, truncated.
fn name(text: impl Into<SharedString>, size: f32, p: &Palette) -> Div {
    div()
        .min_w_0()
        .truncate()
        .text_size(theme::font(size))
        .text_color(p.muted)
        .child(text.into())
}

/// A bar of `height` px filled to the gauge's fraction; an empty dashed
/// slot where the value says why there is none.
fn bar(gauge: &Gauge, height: f32, p: &Palette) -> Div {
    if gauge.parts.first().is_some_and(|part| part.quiet) {
        return div()
            .flex_1()
            .min_w(px(28.))
            .h(px(height))
            .rounded(px(height / 2.))
            .border_1()
            .border_dashed()
            .border_color(p.stroke_strong);
    }
    div()
        .flex_1()
        .min_w(px(28.))
        .h(px(height))
        .rounded(px(height / 2.))
        .bg(p.stroke_strong)
        .overflow_hidden()
        .child(
            div()
                .h_full()
                .w(relative(gauge.fraction.unwrap_or(0.) as f32))
                .rounded(px(height / 2.))
                .bg(tint(gauge, p)),
        )
}

/// A pair direction's bar filled to its own fraction. Any non-zero rate keeps
/// a 3 px sliver so slow traffic still shows on a fast link.
fn part_bar(gauge: &Gauge, at: usize, height: f32, p: &Palette) -> Div {
    let fraction = gauge
        .part_fractions
        .get(at)
        .copied()
        .flatten()
        .unwrap_or(0.) as f32;
    div()
        .flex_1()
        .min_w(px(28.))
        .h(px(height))
        .rounded(px(height / 2.))
        .bg(p.stroke_strong)
        .overflow_hidden()
        .when(fraction > 0., |track| {
            track.child(
                div()
                    .h_full()
                    .w(relative(fraction))
                    .min_w(px(3.))
                    .rounded(px(height / 2.))
                    .bg(tint(gauge, p)),
            )
        })
}

/// A direction's name beside its bar ("Receive", "Send" on the network).
fn direction_label(gauge: &Gauge, at: usize) -> String {
    if gauge.reading.metric == Metric::Network {
        argus_core::i18n::text(if at == 0 {
            "performance.network.receive"
        } else {
            "performance.network.send"
        })
    } else {
        gauge.parts[at].mark.clone()
    }
}

/// Rate `at` of a pair: its mark in the device's colour, then its value,
/// coloured when it is the faster past a limit (`pair_level`).
fn rate(gauge: &Gauge, at: usize, size: Face, p: &Palette) -> Div {
    let part = &gauge.parts[at];
    div()
        .flex()
        .flex_none()
        .items_baseline()
        .justify_end()
        .gap(px(4.))
        .child(
            div()
                .text_size(theme::font(13.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(metric_color(gauge.reading.metric, *p))
                .child(part.mark.clone()),
        )
        .child(leveled(&part.text, pair_level(gauge, at), size, p))
}

/// Every rate of a pair, side by side.
fn rates(gauge: &Gauge, size: Face, p: &Palette) -> Div {
    div()
        .flex()
        .gap(px(6.))
        .children((0..gauge.parts.len()).map(|at| rate(gauge, at, size, p)))
}

/// The room a rate of a pair keeps.
fn rate_width(part: &Part, size: Face, window: &Window, cx: &App) -> f32 {
    text_width(&part.mark, 13., FontWeight::SEMIBOLD, false, window, cx)
        + 4.
        + value_width(&part.widest, size, window, cx).max(value_width(&part.text, size, window, cx))
}

/// The other readings of a group, `columns` to a row: a name over a value.
fn stats(gauges: &[&Gauge], columns: u16, p: &Palette) -> Div {
    div()
        .grid()
        .grid_cols(columns)
        .gap(px(6.))
        .children(gauges.iter().map(|gauge| {
            let shown = match gauge.parts.as_slice() {
                [_] => reading(gauge, SMALL, p).into_any_element(),
                _ => rates(gauge, SMALL, p).into_any_element(),
            };
            div()
                .flex()
                .flex_col()
                .min_w_0()
                .child(name(option(gauge), 12., p).line_height(theme::font(16.)))
                .child(div().h(theme::font(19.)).flex().items_center().child(shown))
        }))
}

/// The panel's floor under its cards and tiles: a step darker than them.
fn floor(cx: &App) -> Hsla {
    theme::token("monitor-floor", cx.theme().mode == ThemeMode::Dark)
}

/// What the monitor's window shows under its content.
pub(in crate::frontend) fn ground(
    layout: DeskLayout,
    style: DeskStyle,
    grouping: DeskGrouping,
    p: &Palette,
    cx: &App,
) -> Hsla {
    match (layout, style, grouping) {
        (DeskLayout::Panel, DeskStyle::Gauges, _) | (DeskLayout::Panel, _, DeskGrouping::Cards) => {
            floor(cx)
        }
        _ => widgets::solid(p.flyout),
    }
}

/// The panel: its groups in `style`, set apart by `grouping`; `width`
/// pixels wide, or as wide as it is given (a preview).
pub(in crate::frontend) fn panel(
    shown: &Drawn,
    width: Option<f32>,
    p: &Palette,
    window: &Window,
    cx: &App,
) -> Div {
    VALUE_COLOR.set(shown.value_color);
    let ranges = groups(shown.gauges);
    let sized = |panel: Div| match width {
        Some(width) => panel.w(px(width)),
        None => panel.w_full(),
    };
    if shown.style == DeskStyle::Gauges {
        let count = ranges.len();
        return sized(div())
            .flex()
            .flex_wrap()
            .gap(px(6.))
            .p(px(6.))
            .children(ranges.into_iter().enumerate().map(|(index, range)| {
                // A tile left alone in the last row takes the whole row.
                let wide = index + 1 == count && count % 2 == 1;
                let gauges = &shown.gauges[range];
                tile(gauges, wide, p)
                    .relative()
                    .when_some(shown.spots.as_ref(), |tile, spots| {
                        tile.child(spot_probe(spots, gauges[0].reading.text()))
                    })
            }));
    }
    // The room inside a group, for the names before bars.
    let inner = width.unwrap_or(panel_width(shown.style)) - 32.;
    let grouping = shown.grouping;
    let container = match grouping {
        DeskGrouping::Cards => div().p(px(6.)).gap(px(6.)),
        DeskGrouping::Stripes => div()
            .pt(px(10.))
            .pb(px(10.))
            .pl(px(10.))
            .pr(px(12.))
            .gap(px(12.)),
        DeskGrouping::Rules => div().px(px(12.)),
    };
    sized(container)
        .flex()
        .flex_col()
        .children(ranges.into_iter().enumerate().map(|(index, range)| {
            let gauges = &shown.gauges[range.clone()];
            let content = match shown.style {
                DeskStyle::Curves => {
                    let curve = shown.curves.get(range.start).cloned().unwrap_or_default();
                    curves_group(gauges, curve, grouping, p)
                }
                _ => list_group(gauges, inner, p, window, cx),
            };
            let curves = shown.style == DeskStyle::Curves;
            let group = div().relative().flex_none().overflow_hidden();
            match grouping {
                DeskGrouping::Cards => group
                    .bg(p.layer_strong)
                    .border_1()
                    .border_color(p.stroke)
                    .rounded(px(6.))
                    .when(!curves, |group| group.px(px(10.)).py(px(8.))),
                DeskGrouping::Stripes => group.pl(px(11.)).child(
                    div()
                        .absolute()
                        .left_0()
                        .top(px(2.))
                        .bottom(px(2.))
                        .w(px(3.))
                        .rounded(px(1.5))
                        .bg(metric_color(gauges[0].reading.metric, *p)),
                ),
                DeskGrouping::Rules => group
                    .when(!curves, |group| group.py(px(8.)))
                    .when(index > 0, |group| {
                        group.border_t_1().border_color(p.stroke_strong)
                    }),
            }
            .child(content)
            .when_some(shown.spots.as_ref(), |group, spots| {
                group.child(spot_probe(spots, gauges[0].reading.text()))
            })
        }))
}

/// A group of the list: rows of label, bar and value with bars starting and
/// ending together — single-value bars, and each direction of a pair with
/// bars of its own (network Receive and Send). Address readings get a
/// full-width label-left value-right line (like Rainmeter's `IP Address`);
/// the remaining readings sit in three columns under them.
fn list_group(gauges: &[Gauge], inner: f32, p: &Palette, window: &Window, cx: &App) -> Div {
    let first = &gauges[0];
    let pair_barred = |gauge: &Gauge| gauge.parts.len() == 2 && gauge.part_fractions.len() == 2;
    let single_barred = |gauge: &Gauge| gauge.bar && gauge.parts.len() == 1;
    let is_ip = |gauge: &Gauge| matches!(gauge.reading.metric, Metric::IpAddress | Metric::LocalIp);
    // (gauge index, direction index for a pair bar).
    let mut bars: Vec<(usize, Option<usize>)> = Vec::new();
    let mut push_bars = |index: usize, gauge: &Gauge| {
        if pair_barred(gauge) {
            bars.push((index, Some(0)));
            bars.push((index, Some(1)));
        } else if single_barred(gauge) {
            bars.push((index, None));
        }
    };
    push_bars(0, first);
    for (index, gauge) in gauges[1..].iter().enumerate() {
        push_bars(index + 1, gauge);
    }
    drop(push_bars);
    let ips = gauges[1..]
        .iter()
        .filter(|gauge| is_ip(gauge) && !pair_barred(gauge))
        .collect::<Vec<_>>();
    let rest = gauges[1..]
        .iter()
        .filter(|gauge| !single_barred(gauge) && !pair_barred(gauge) && !is_ip(gauge))
        .collect::<Vec<_>>();

    let part_label_width = |gauge: &Gauge, at: usize| {
        text_width(
            &gauge.parts[at].mark,
            12.,
            FontWeight::SEMIBOLD,
            false,
            window,
            cx,
        ) + 4.
            + text_width(
                &direction_label(gauge, at),
                12.,
                FontWeight::NORMAL,
                false,
                window,
                cx,
            )
    };
    let label_width = |(index, part): &(usize, Option<usize>)| {
        let gauge = &gauges[*index];
        match part {
            Some(at) => part_label_width(gauge, *at),
            None if *index == 0 => {
                text_width(&first.name, 13., FontWeight::NORMAL, false, window, cx)
            }
            None => text_width(&option(gauge), 12., FontWeight::NORMAL, false, window, cx),
        }
    };
    // The names before bars share a column, and the values another of at
    // least 64 px, so that the panel's bars end together.
    let names = whole_pixels(
        bars.iter()
            .map(label_width)
            .chain(ips.iter().map(|gauge| {
                text_width(&option(gauge), 12., FontWeight::NORMAL, false, window, cx)
            }))
            .fold(0., f32::max),
        window.scale_factor(),
    )
    .min(inner * 0.5);
    let part_value_width = |gauge: &Gauge, at: usize| {
        let part = &gauge.parts[at];
        value_width(&part.widest, SMALL, window, cx).max(value_width(&part.text, SMALL, window, cx))
    };
    let values = bars
        .iter()
        .map(|(index, part)| {
            let gauge = &gauges[*index];
            match part {
                Some(at) => part_value_width(gauge, *at),
                None if *index == 0 => reserve(gauge, BIG, window, cx),
                None => reserve(gauge, SMALL, window, cx),
            }
        })
        .chain(ips.iter().map(|gauge| reserve(gauge, SMALL, window, cx)))
        .fold(64., f32::max);

    let line = |label: Div, middle: Option<Div>, value: Div, height: f32| {
        div()
            .flex()
            .items_center()
            .gap(px(10.))
            .h(theme::font(height))
            .child(label.w(px(names)).flex_none())
            .child(match middle {
                Some(bar) => bar,
                None => div().flex_1(),
            })
            .child(
                div()
                    .w(px(values))
                    .flex_none()
                    .flex()
                    .justify_end()
                    .child(value),
            )
    };
    let mut group = div().flex().flex_col();
    if first.parts.len() == 1 && !single_barred(first) {
        // A single value without a scale (such as an IP address on its own)
        // is not in `bars`; draw its label-left value-right line first.
        group = group.child(line(
            name(first.name.clone(), 13., p),
            None,
            reading(first, BIG, p),
            28.,
        ));
    } else if first.parts.len() == 2 {
        if pair_barred(first) {
            group = group.child(div().flex().items_center().h(theme::font(24.)).child(name(
                first.name.clone(),
                13.,
                p,
            )));
        } else if let [one, two] = first.parts.as_slice() {
            group = group.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .h(theme::font(28.))
                    .child(name(first.name.clone(), 13., p).flex_1())
                    .children([one, two].into_iter().enumerate().map(|(at, part)| {
                        rate(first, at, RATE, p).min_w(px(rate_width(part, RATE, window, cx)))
                    })),
            );
        }
    }
    for (index, part) in &bars {
        let gauge = &gauges[*index];
        if let Some(at) = part {
            let label = div()
                .flex()
                .items_center()
                .gap(px(4.))
                .min_w_0()
                .child(
                    div()
                        .flex_none()
                        .text_size(theme::font(12.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(metric_color(gauge.reading.metric, *p))
                        .child(gauge.parts[*at].mark.clone()),
                )
                .child(name(direction_label(gauge, *at), 12., p));
            group = group.child(line(
                label,
                Some(part_bar(gauge, *at, 5., p)),
                leveled(&gauge.parts[*at].text, pair_level(gauge, *at), SMALL, p),
                22.,
            ));
        } else if *index == 0 {
            group = group.child(line(
                name(first.name.clone(), 13., p),
                Some(bar(gauge, 6., p)),
                reading(gauge, BIG, p),
                28.,
            ));
        } else {
            group = group.child(line(
                name(option(gauge), 12., p),
                Some(bar(gauge, 5., p)),
                reading(gauge, SMALL, p),
                22.,
            ));
        }
    }
    for gauge in ips {
        group = group.child(line(
            name(option(gauge), 12., p),
            None,
            reading(gauge, SMALL, p),
            22.,
        ));
    }
    group.when(!rest.is_empty(), |group| {
        group.child(stats(&rest, 3, p).mt(px(4.)).mb(px(2.)))
    })
}

/// A group of the curves: its names and values on the left, its first
/// reading's last minute on the right over the group's whole height, from
/// 0 at its bottom to full scale at its top.
fn curves_group(gauges: &[Gauge], curve: Curve, grouping: DeskGrouping, p: &Palette) -> Div {
    let first = &gauges[0];
    let head = match first.parts.as_slice() {
        [_, _] => div()
            .flex()
            .items_start()
            .gap(px(8.))
            .child(
                name(first.name.clone(), 13., p)
                    .flex_1()
                    .h(theme::font(28.))
                    .flex()
                    .items_center(),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_end()
                    .child(
                        div()
                            .h(theme::font(28.))
                            .flex()
                            .items_center()
                            .child(rate(first, 0, RATE, p)),
                    )
                    .child(
                        div()
                            .h(theme::font(22.))
                            .flex()
                            .items_center()
                            .child(rate(first, 1, RATE, p)),
                    ),
            ),
        _ => div()
            .flex()
            .items_center()
            .gap(px(8.))
            .min_h(theme::font(28.))
            // The value leaves it little room: a long name goes on to a
            // second line rather than being cut short.
            .child(
                name(first.name.clone(), 13., p)
                    .flex_1()
                    .whitespace_normal()
                    .line_clamp(2),
            )
            .child(reading(first, BIG, p)),
    };
    let text = div()
        .flex()
        .flex_col()
        .justify_center()
        .min_w_0()
        .child(head)
        .children(gauges[1..].iter().map(|gauge| {
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.))
                .h(theme::font(19.))
                .child(name(option(gauge), 12., p))
                .child(match gauge.parts.as_slice() {
                    [_] => reading(gauge, KEYED, p),
                    _ => rates(gauge, KEYED, p),
                })
        }));
    let text = match grouping {
        DeskGrouping::Cards => text.px(px(10.)).py(px(8.)),
        DeskGrouping::Stripes => text.pr(px(10.)),
        DeskGrouping::Rules => text.pr(px(10.)).py(px(8.)),
    };
    // A reading kept nowhere over time (uptime) has no curve.
    if first.trend.is_none() {
        return div().flex().child(text.flex_1());
    }
    let color = metric_color(first.reading.metric, *p);
    let grid = p.stroke;
    div()
        .flex()
        .min_h(px(52.))
        .child(text.w(px(148.)).flex_none())
        .child(
            div()
                .relative()
                .flex_1()
                .min_w_0()
                .border_l_1()
                .border_color(grid)
                .child(plot(curve, color, grid).absolute().inset_0()),
        )
}

/// Paints `curve` over its bounds: scale lines at a quarter, half and
/// three quarters; the first series as a line over a fading area, the
/// second (what a pair sends or writes) as a fainter line.
fn plot(curve: Curve, color: Hsla, grid: Hsla) -> Canvas<()> {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let height = f32::from(bounds.size.height);
            let width = f32::from(bounds.size.width);
            for quarter in [0.25, 0.5, 0.75] {
                let y = (bounds.top() + px(height * quarter)).floor();
                window.paint_quad(fill(
                    Bounds::new(point(bounds.left(), y), size(bounds.size.width, px(1.))),
                    grid,
                ));
            }
            // The newest sample at the right edge, a fixed step apart, so
            // that a curve with little history yet starts part way.
            let step = width / (CURVE_SAMPLES - 1) as f32;
            for (index, series) in curve.iter().enumerate() {
                if series.len() < 2 {
                    continue;
                }
                let count = series.len();
                let at = |i: usize, value: f32| {
                    point(
                        bounds.right() - px(step * (count - 1 - i) as f32),
                        bounds.top() + px(1. + (height - 2.) * (1. - value.clamp(0., 1.))),
                    )
                };
                if index == 0 {
                    let mut area = PathBuilder::fill();
                    area.move_to(point(at(0, 0.).x, bounds.bottom()));
                    for (i, value) in series.iter().enumerate() {
                        area.line_to(at(i, *value));
                    }
                    area.line_to(point(bounds.right(), bounds.bottom()));
                    area.close();
                    if let Ok(path) = area.build() {
                        window.paint_path(
                            path,
                            linear_gradient(
                                180.,
                                linear_color_stop(color.opacity(0.26), 0.),
                                linear_color_stop(color.opacity(0.04), 1.),
                            ),
                        );
                    }
                }
                let mut line = PathBuilder::stroke(px(if index == 0 { 2. } else { 1.5 }));
                for (i, value) in series.iter().enumerate() {
                    if i == 0 {
                        line.move_to(at(i, *value));
                    } else {
                        line.line_to(at(i, *value));
                    }
                }
                if let Ok(path) = line.build() {
                    window.paint_path(path, color.opacity(if index == 0 { 0.95 } else { 0.55 }));
                }
            }
        },
    )
}

/// A tile of the gauges: a ring for its first reading when that has a
/// scale, its name and value beside; its other readings in two columns
/// (four when it takes a whole row).
fn tile(gauges: &[Gauge], wide: bool, p: &Palette) -> Div {
    let first = &gauges[0];
    let top = match first.parts.as_slice() {
        [_, _] => div()
            .flex()
            .flex_col()
            .min_w_0()
            .child(name(first.name.clone(), 13., p))
            .child(
                div()
                    .flex()
                    .when(wide, |rates| rates.gap(px(24.)))
                    .when(!wide, |rates| rates.flex_col())
                    .children([0, 1].map(|at| {
                        div()
                            .h(theme::font(24.))
                            .flex()
                            .items_center()
                            .child(rate(first, at, TALL, p))
                    })),
            ),
        _ => div()
            .flex()
            .items_center()
            .gap(px(10.))
            .min_w_0()
            .when(first.bar, |top| {
                top.child(ring(first.fraction, tint(first, p), p.stroke_strong))
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .min_w_0()
                    // Beside the ring, a name too long for its line goes on
                    // to a second rather than being cut short.
                    .child(
                        name(first.name.clone(), 13., p)
                            .whitespace_normal()
                            .line_clamp(2),
                    )
                    .child(
                        div()
                            .h(theme::font(26.))
                            .flex()
                            .items_center()
                            .child(reading(first, BIG, p)),
                    ),
            ),
    };
    let rest = gauges[1..].iter().collect::<Vec<_>>();
    div()
        .flex_grow(1.)
        // Two to a row where each gets 140 px, else one (a narrow preview).
        .flex_basis(px(140.))
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(8.))
        .p(px(10.))
        .bg(p.layer_strong)
        .border_1()
        .border_color(p.stroke)
        .rounded(px(6.))
        .child(top)
        .when(!rest.is_empty(), |tile| {
            tile.child(stats(&rest, if wide { 4 } else { 2 }, p))
        })
}

/// A ring 46 px across filled clockwise from the top to `fraction`.
fn ring(fraction: Option<f64>, color: Hsla, track: Hsla) -> impl IntoElement {
    const STROKE: f32 = 6.;
    let fraction = fraction.unwrap_or(0.).clamp(0., 1.) as f32;
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let center = bounds.center();
            let radius = f32::from(bounds.size.width) / 2. - STROKE / 2.;
            let at = |angle: f32, radius: f32| {
                point(
                    center.x + px(radius * angle.cos()),
                    center.y + px(radius * angle.sin()),
                )
            };
            let tau = std::f32::consts::TAU;
            let arc = |from: f32, sweep: f32| {
                let mut path = PathBuilder::stroke(px(STROKE));
                let steps = ((sweep / tau) * 72.).ceil().max(2.) as usize;
                for step in 0..=steps {
                    let point = at(from + sweep * step as f32 / steps as f32, radius);
                    if step == 0 {
                        path.move_to(point);
                    } else {
                        path.line_to(point);
                    }
                }
                path.build().ok()
            };
            // Round ends, as the strokes end square.
            let dot = |angle: f32| {
                let middle = at(angle, radius);
                let mut path = PathBuilder::fill();
                for step in 0..=24 {
                    let around = tau * step as f32 / 24.;
                    let point = point(
                        middle.x + px(STROKE / 2. * around.cos()),
                        middle.y + px(STROKE / 2. * around.sin()),
                    );
                    if step == 0 {
                        path.move_to(point);
                    } else {
                        path.line_to(point);
                    }
                }
                path.close();
                path.build().ok()
            };
            if let Some(path) = arc(0., tau) {
                window.paint_path(path, track);
            }
            if fraction > 0. {
                let start = -tau / 4.;
                let sweep = tau * fraction;
                if let Some(path) = arc(start, sweep) {
                    window.paint_path(path, color);
                }
                for angle in [start, start + sweep] {
                    if let Some(path) = dot(angle) {
                        window.paint_path(path, color);
                    }
                }
            }
        },
    )
    .size(px(46.))
    .flex_none()
}

/// Where the strip's groups were laid out, by index, for the lines between
/// them and its size.
pub(in crate::frontend) type Placed = Rc<RefCell<Vec<Option<Bounds<Pixels>>>>>;

/// The strip: each group a meter for its first reading when that has a
/// scale, then a name over a value for each reading; a line between groups
/// in a row. It wraps between groups at `room` pixels; `extent` learns the
/// width and height it takes, and `spots` where each group is.
pub(in crate::frontend) fn strip(
    shown: &Drawn<'_>,
    room: f32,
    extent: Rc<Cell<Option<(f32, f32)>>>,
    p: &Palette,
    window: &Window,
    cx: &App,
) -> Div {
    VALUE_COLOR.set(shown.value_color);
    let gauges = shown.gauges;
    let ranges = groups(gauges);
    let placed: Placed = Rc::new(RefCell::new(vec![None; ranges.len()]));
    let line = p.stroke_strong;
    let cell = |label: Div, value: Div, width: f32| {
        div()
            .flex()
            .flex_col()
            .child(label.h(theme::font(16.)).flex().items_center())
            .child(
                div()
                    .h(theme::font(22.))
                    .min_w(px(width))
                    .flex()
                    .items_center()
                    .child(value),
            )
    };
    // Made here, before the strip's own measure takes `placed`.
    let groups: Vec<Div> = ranges
        .into_iter()
        .enumerate()
        .map(|(index, range)| {
            let gauges = &gauges[range];
            let first = &gauges[0];
            let cells = gauges.iter().enumerate().flat_map(|(at, gauge)| {
                let title = if at == 0 {
                    gauge.name.clone()
                } else {
                    option(gauge)
                };
                match gauge.parts.as_slice() {
                    [_] => vec![cell(
                        name(title, 12., p),
                        reading(gauge, TALL, p),
                        reserve(gauge, TALL, window, cx),
                    )],
                    parts => parts
                        .iter()
                        .enumerate()
                        .map(|(which, part)| {
                            let mark = div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(metric_color(gauge.reading.metric, *p))
                                .child(part.mark.clone());
                            cell(
                                div()
                                    .flex()
                                    .gap(px(4.))
                                    .text_size(theme::font(12.))
                                    .text_color(p.muted)
                                    .when(which == 0, |label| label.child(title.clone()))
                                    .child(mark),
                                leveled(&part.text, pair_level(gauge, which), TALL, p),
                                value_width(&part.widest, TALL, window, cx)
                                    .max(value_width(&part.text, TALL, window, cx)),
                            )
                        })
                        .collect(),
                }
            });
            let placed = placed.clone();
            let spots = shown.spots.clone();
            let reading = first.reading.text();
            div()
                .relative()
                .flex()
                .items_center()
                .gap(px(14.))
                .px(px(16.))
                .when(first.bar, |group| {
                    group.child(
                        div()
                            .relative()
                            .flex_none()
                            .w(px(6.))
                            .h(px(36.))
                            .rounded(px(3.))
                            .bg(p.stroke_strong)
                            .overflow_hidden()
                            .child(
                                div()
                                    .absolute()
                                    .left_0()
                                    .right_0()
                                    .bottom_0()
                                    .h(relative(first.fraction.unwrap_or(0.) as f32))
                                    .rounded(px(3.))
                                    .bg(tint(first, p)),
                            ),
                    )
                })
                .children(cells)
                .child(
                    canvas(
                        move |bounds, _, _| {
                            if let Some(slot) = placed.borrow_mut().get_mut(index) {
                                *slot = Some(bounds);
                            }
                            if let Some(spots) = &spots {
                                spots.borrow_mut().push((reading, bounds));
                            }
                        },
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .inset_0(),
                )
        })
        .collect();
    div()
        .relative()
        .w(px(room))
        .flex()
        .flex_wrap()
        .items_stretch()
        .gap(px(8.))
        .py(px(8.))
        .px(px(2.))
        .children(groups)
        .child(
            canvas(
                move |bounds, _, _| {
                    // Reached after the groups: their places are known.
                    let placed = placed.borrow();
                    let right = placed
                        .iter()
                        .flatten()
                        .map(|group| f32::from(group.right()))
                        .fold(f32::from(bounds.left()), f32::max);
                    extent.set(Some((
                        right - f32::from(bounds.left()) + 2.,
                        f32::from(bounds.size.height),
                    )));
                    placed.clone()
                },
                move |_, placed, window, _| {
                    // A line before each group but the first of its row.
                    for pair in placed.windows(2) {
                        if let [Some(before), Some(group)] = pair
                            && (before.top() - group.top()).abs() < px(0.5)
                        {
                            window.paint_quad(fill(
                                Bounds::new(
                                    point(group.left(), group.top()),
                                    size(px(1.), group.size.height),
                                ),
                                line,
                            ));
                        }
                    }
                },
            )
            .absolute()
            .inset_0(),
        )
}

#[cfg(test)]
mod tests {
    use super::{pieces, whole_pixels};
    use gpui_kit::gpui::round_to_device_pixel;

    fn split(text: &str) -> Vec<(&str, bool)> {
        // Leaked for brevity: tests only.
        pieces(text)
            .into_iter()
            .map(|(piece, unit)| (&*Box::leak(piece.into_boxed_str()), unit))
            .collect()
    }

    #[test]
    fn values_split_into_figures_and_units() {
        assert_eq!(split("74%"), [("74", false), ("%", true)]);
        assert_eq!(split("3.94 GHz"), [("3.94", false), ("GHz", true)]);
        assert_eq!(split("3,94 GHz"), [("3,94", false), ("GHz", true)]);
        assert_eq!(
            split("5 天 14 小时"),
            [("5", false), ("天", true), ("14", false), ("小时", true)]
        );
        assert_eq!(split("42% TDP"), [("42", false), ("% TDP", true)]);
        // A space between digits groups thousands.
        assert_eq!(split("1 234 RPM"), [("1 234", false), ("RPM", true)]);
        assert_eq!(split("—"), [("—", false)]);
    }

    #[test]
    fn name_columns_hold_their_names_at_any_scale() {
        for scale in [1., 1.25, 1.5, 1.75, 2., 2.25, 2.5] {
            for width in (1..=400).map(|half| half as f32 / 2.) {
                // The device pixels a name this wide takes, and those GPUI
                // gives a box as wide as the column.
                let needed = width * scale;
                let given = round_to_device_pixel(whole_pixels(width, scale), scale);
                assert!(
                    given >= needed && given < needed + 1.,
                    "{width} px at {scale}: {given} device pixels for {needed}"
                );
            }
        }
    }
}
