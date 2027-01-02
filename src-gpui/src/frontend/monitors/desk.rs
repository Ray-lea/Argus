//! How the desktop monitor draws its readings, in its window and in the
//! style previews on the components page: a panel of groups, one device's
//! readings to a group, as tiles, a matrix, a list, curves or gauges; or a
//! strip along a screen edge, wrapping between groups where the display is
//! too narrow. The tiles, the matrix and the strip's plain style draw blocks
//! (`blocks`), the others the readings themselves, here.
use super::*;
use crate::frontend::theme::Chosen;
use crate::settings::{DeskColorMode, DeskGrouping, DeskLayout, DeskStyle, Gap};
use gpui_kit::component::{ActiveTheme, ThemeMode};
use gpui_kit::gpui::{Text, ceil_to_device_pixel};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

mod blocks;
mod matrix;
mod plain;
mod ring;
mod stack;
mod staging;
mod tiles;

pub(in crate::frontend) use blocks::{
    Inks, Shown, panel as blocks_panel, strip as blocks_strip, width as blocks_width,
};
pub(in crate::frontend) use matrix::widths as matrix_widths;

use argus_core::monitors::desk_name_of;
pub(in crate::frontend) use argus_view_logic::monitor_projection::{CURVE_SAMPLES, Curve, pieces};
use ring::ring;
use staging::{Spaced as _, noted, noted_part, set_down};
pub(in crate::frontend) use staging::{Staging, desk_group_key, desk_value_key, stage};

/// What the monitor draws: its readings, their curves (none unless it
/// shows curves) and how; and, in its window, where it drew each group.
/// The tiles and the matrix take a `Shown` instead.
pub(in crate::frontend) struct Drawn<'a> {
    pub gauges: &'a [Gauge],
    /// Which of them go together.
    pub groups: Vec<std::ops::Range<usize>>,
    pub curves: &'a [Curve],
    pub style: DeskStyle,
    pub grouping: DeskGrouping,
    /// How a normal value is colored; `value_color` is its custom color.
    pub value_mode: DeskColorMode,
    /// How far the corners of its cards are rounded, pixels.
    pub corner: f32,
    pub spaces: Spaces,
    pub value_color: Option<[u8; 3]>,
    /// How opaque the background is, 0–1.
    pub background: f32,
    /// A strip sets the two rates of a pair over one another.
    pub stacked: bool,
    pub spots: Option<Spots>,
}

/// How a normal value is drawn: the mode in force, and the custom color
/// when the mode is custom.
#[derive(Clone, Copy)]
struct ValuePaint {
    mode: DeskColorMode,
    custom: Option<[u8; 3]>,
}

thread_local! {
    static VALUE_PAINT: Cell<ValuePaint> = const {
        Cell::new(ValuePaint {
            mode: DeskColorMode::Monochrome,
            custom: None,
        })
    };
    /// Behind the text of the list, the curves, the gauges and their strip.
    static HALO: Cell<Option<Hsla>> = const { Cell::new(None) };
    /// The family of one's own everything is set in, if any.
    static FAMILY: RefCell<Option<SharedString>> = const { RefCell::new(None) };
}

/// Sets what is drawn and measured from here on in the family of `look`, or
/// in the interface's while the system lacks that; the element that holds it
/// takes the one returned.
pub(in crate::frontend) fn set_family(look: &DesktopMonitor) -> Option<SharedString> {
    let family = match crate::frontend::pages::monitor_family(&look.font) {
        Chosen::Applied(family) => Some(family),
        _ => None,
    };
    FAMILY.set(family.clone());
    family
}

/// The family of the figures drawn large.
fn display_family() -> SharedString {
    FAMILY.with_borrow(|family| family.clone().unwrap_or_else(theme::display_font))
}

/// How opaque the monitor's background is, 0–1. A window that cannot let
/// anything through (`--opaque-window`) has all of it.
pub(in crate::frontend) fn background(look: &DesktopMonitor) -> f32 {
    if gpui_kit::gpui::windows_opaque_window_requested() {
        1.
    } else {
        f32::from(look.background.min(100)) / 100.
    }
}

/// Below this the background no longer carries the text by itself: it has a
/// halo, and muted text is written as the rest is, a little fainter.
const HALO_BELOW: f32 = 0.6;

/// What lies behind the text over a background `background` opaque: dark
/// under light text, light under dark, the stronger the less there is of
/// the background; none while that carries the text.
fn halo(background: f32, p: &Palette) -> Option<Hsla> {
    let shade = if p.dark { 0. } else { 1. };
    (background < HALO_BELOW).then(|| hsla(0., 0., shade, 0.75 * (1. - background / HALO_BELOW)))
}

/// `line` with `text` in it, over `halo` where there is one: under the text
/// and a little below it, softening the edge on either side.
fn haloed(line: Div, text: SharedString, halo: Option<Hsla>) -> Div {
    let Some(halo) = halo else {
        return line.child(text);
    };
    line.relative()
        .children([(-0.75, 0.25), (0.75, 0.25), (0., 1.)].map(|(x, y)| {
            div()
                .absolute()
                .left(px(x))
                .top(px(y))
                // As wide as the text itself, not less by the offset.
                .w_full()
                .text_color(halo)
                .child(Text::new_inaccessible(text.clone()))
        }))
        .child(text)
}

/// `p` for the list, the curves, the gauges and their strip over a
/// background `background` opaque: what lies under the text fades with it.
fn faded(p: &Palette, background: f32) -> Palette {
    let mut p = *p;
    p.layer_strong = p.layer_strong.opacity(background);
    p.stroke = p.stroke.opacity(background);
    if background < HALO_BELOW {
        p.muted = p.ink.opacity(0.86);
    }
    p
}

pub(in crate::frontend) fn custom_hsla([r, g, b]: [u8; 3]) -> Hsla {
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
    let family = FAMILY.with_borrow(Clone::clone);
    let key = super::super::charts::hash_of((
        (argus_core::i18n::shown_tag(), &family),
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
    if let Some(family) = family {
        run.font.family = family;
    } else if display {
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
    let display = size.display.then(display_family);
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
                    let line = div()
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
                        });
                    haloed(line, piece.into(), HALO.get())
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

/// The colours of a normal value in `gauge`'s device: figures, then units.
fn normal_colors(gauge: &Gauge, p: &Palette) -> (Hsla, Hsla) {
    let paint = VALUE_PAINT.get();
    match paint.mode {
        DeskColorMode::Monochrome => (p.ink, p.muted),
        DeskColorMode::Device => {
            let device = metric_color(gauge.reading.metric, *p);
            (device, device)
        }
        DeskColorMode::Level => (p.ok, p.ok),
        DeskColorMode::Custom => paint.custom.map_or((p.ink, p.muted), |rgb| {
            let custom = custom_hsla(rgb);
            (custom, custom)
        }),
    }
}

/// The colours of a value: its level's when it has one, otherwise its
/// device's under the mode in force.
fn value_colors(gauge: &Gauge, level: Level, p: &Palette) -> (Hsla, Hsla) {
    level_color(level, p).map_or_else(|| normal_colors(gauge, p), |color| (color, color))
}

/// A value at `level` in `gauge`'s device's colour.
fn leveled(text: &str, gauge: &Gauge, level: Level, size: Face, p: &Palette) -> Div {
    // A reading with no sample shows the dash whatever the mode: it is not
    // a normal value, so it keeps the muted tone instead of the mode's.
    if text == argus_core::i18n::text("format.missing") {
        return value(text, size, p.muted, p.muted);
    }
    let (color, unit) = value_colors(gauge, level, p);
    value(text, size, color, unit)
}

/// A gauge's single value, amber when high, red when critical.
fn reading(gauge: &Gauge, size: Face, p: &Palette) -> Div {
    if let Some(part) = gauge.parts.first()
        && part.quiet
    {
        return value(&part.text, size, p.muted, p.muted);
    }
    let text = gauge.parts.first().map_or("", |part| part.text.as_str());
    leveled(text, gauge, gauge.level, size, p)
}

/// The width a gauge's single value keeps: its widest text's.
fn reserve(gauge: &Gauge, size: Face, window: &Window, cx: &App) -> f32 {
    gauge.parts.first().map_or(0., |part| {
        value_width(&part.widest, size, window, cx).max(value_width(&part.text, size, window, cx))
    })
}

/// The colour of a reading: its own, or its device's.
fn own_color(tone: Option<[u8; 3]>, metric: Metric, p: &Palette) -> Hsla {
    tone.map_or_else(|| metric_color(metric, *p), custom_hsla)
}

fn gauge_color(gauge: &Gauge, p: &Palette) -> Hsla {
    own_color(gauge.tone, gauge.reading.metric, p)
}

/// The colour of a gauge, or amber when it is high, red when critical.
fn tint(gauge: &Gauge, p: &Palette) -> Hsla {
    level_color(gauge.level, p).unwrap_or_else(|| gauge_color(gauge, p))
}

/// A reading's name, truncated.
fn name(text: impl Into<SharedString>, size: f32, p: &Palette) -> Div {
    let line = div()
        .min_w_0()
        .truncate()
        .text_size(theme::font(size))
        .text_color(p.muted);
    haloed(line, text.into(), HALO.get())
}

/// A group's own name, in its device's colour once the panel colors by
/// device or by state: the line a group is read by.
fn group_name(text: impl Into<SharedString>, size: f32, gauge: &Gauge, p: &Palette) -> Div {
    let name = name(text, size, p);
    match VALUE_PAINT.get().mode {
        DeskColorMode::Device | DeskColorMode::Level => {
            name.text_color(metric_color(gauge.reading.metric, *p))
        }
        _ => name,
    }
}

/// `name` where its column is as wide as it is, as in the strip: not cut at
/// its box, past which what lies under it over a clear background reaches.
fn uncut(mut name: Div) -> Div {
    let overflow = &mut name.style().overflow;
    overflow.x = Some(Overflow::Visible);
    overflow.y = Some(Overflow::Visible);
    name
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

/// Rate `at` of a pair: its mark in the device's colour, then its value,
/// coloured when it is the faster past a limit (`pair_level`).
fn rate(gauge: &Gauge, at: usize, size: Face, p: &Palette) -> Div {
    let part = &gauge.parts[at];
    let line = div()
        .flex()
        .flex_none()
        .items_baseline()
        .gap(px(4.))
        .child(haloed(
            div()
                .text_size(theme::font(13.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(gauge_color(gauge, p)),
            part.mark.clone().into(),
            HALO.get(),
        ))
        .child(leveled(&part.text, gauge, pair_level(gauge, at), size, p));
    noted_part(line, gauge, at)
}

/// Keep the marks at the start of equal columns, including when one
/// direction is idle. Fit the type to the column, never to a sample.
fn rate_columns(gauge: &Gauge, room: f32, p: &Palette, window: &Window, cx: &App) -> [Div; 2] {
    let mark = gauge
        .parts
        .iter()
        .map(|part| text_width(&part.mark, 13., FontWeight::SEMIBOLD, false, window, cx))
        .fold(0., f32::max);
    let width = |size| mark + 4. + value_width(&gauge.parts[0].widest, size, window, cx);
    let size = [RATE, SMALL]
        .into_iter()
        .find(|size| width(*size) <= room)
        .unwrap_or(Face {
            figure: 12.5,
            unit: 10.5,
            display: false,
        });
    let column = whole_pixels(width(size), window.scale_factor());
    [0, 1].map(|at| rate(gauge, at, size, p).min_w(px(column)))
}

/// The other readings of a group, `columns` to a row and `gap` apart: a name
/// over a value.
fn stats(gauges: &[&Gauge], columns: u16, gap: f32, p: &Palette) -> Div {
    div()
        .grid()
        .grid_cols(columns)
        .gap(px(gap))
        .spaced(Gap::Within, gap)
        .children(gauges.iter().map(|gauge| {
            let cell = div()
                .flex()
                .flex_col()
                .min_w_0()
                .child(name(gauge.caption.clone(), 12., p).line_height(theme::font(16.)));
            let row = || div().h(theme::font(19.)).flex().items_center();
            if gauge.parts.len() == 1 {
                let cell = cell.child(row().child(reading(gauge, SMALL, p)));
                return noted_part(cell, gauge, 0);
            }
            // A disk's rates can follow its activity or temperature.
            cell.col_span(columns).child(
                div()
                    .flex()
                    .when(columns == 2, |pair| pair.flex_col())
                    .children([0, 1].map(|at| {
                        row()
                            .when(columns != 2, |row| row.flex_1())
                            .child(rate(gauge, at, SMALL, p))
                    })),
            )
        }))
}

/// The panel's floor under its cards and tiles: a step darker than them.
fn floor(cx: &App) -> Hsla {
    theme::token("monitor-floor", cx.theme().mode == ThemeMode::Dark)
}

/// What the monitor's window shows under its content.
pub(in crate::frontend) fn ground(look: &DesktopMonitor, p: &Palette, cx: &App) -> Hsla {
    let ground = match (look.layout, look.style, look.grouping) {
        // Cards stand on a floor; the matrix has none of its own.
        (_, DeskStyle::Tiles, _) if look.plate == DeskGrouping::Cards => floor(cx),
        (_, DeskStyle::Tiles, _) => widgets::solid(p.flyout),
        (_, DeskStyle::Matrix, _) if p.dark => floor(cx),
        (_, DeskStyle::Matrix, _) => widgets::solid(p.flyout),
        (DeskLayout::Panel, DeskStyle::Gauges, _) | (DeskLayout::Panel, _, DeskGrouping::Cards) => {
            floor(cx)
        }
        _ => widgets::solid(p.flyout),
    };
    ground.opacity(background(look))
}

/// The panel: its groups in `style`, set apart by `grouping`; `width`
/// pixels wide.
pub(in crate::frontend) fn panel(
    shown: &Drawn,
    width: f32,
    p: &Palette,
    window: &Window,
    cx: &App,
) -> Div {
    VALUE_PAINT.set(ValuePaint {
        mode: shown.value_mode,
        custom: shown.value_color,
    });
    HALO.set(halo(shown.background, p));
    let p = &faded(p, shown.background);
    let spaces = &shown.spaces;
    let ranges = shown.groups.clone();
    let sized = |panel: Div| panel.w(px(width));
    if shown.style == DeskStyle::Gauges {
        let count = ranges.len();
        return sized(div())
            .flex()
            .flex_wrap()
            .gap(px(spaces.groups))
            .p(px(spaces.edge))
            .children(ranges.into_iter().enumerate().map(|(index, range)| {
                // A tile left alone in the last row takes the whole row.
                let wide = index + 1 == count && count % 2 == 1;
                let gauges = &shown.gauges[range];
                let tile = tile(gauges, wide, spaces, p)
                    .rounded(px(shown.corner))
                    .relative();
                set_down(tile, shown.spots.as_ref(), gauges[0].reading.text())
            }));
    }
    let grouping = shown.grouping;
    let (edge, inside) = (px(spaces.edge), px(spaces.inside));
    // Over a card's content and under it, a little less than beside it; and
    // over and under a line between groups.
    let over = match grouping {
        DeskGrouping::Rules => px(spaces.groups / 2.),
        _ => px((spaces.inside - 2.).max(0.)),
    };
    // The room inside a group, for the names before bars.
    let inner = width - 2. * spaces.beside(grouping);
    let container = match grouping {
        DeskGrouping::Cards => div().p(edge).gap(px(spaces.groups)),
        DeskGrouping::Stripes => div()
            .p(edge)
            .pr(px(spaces.edge + 2.))
            .gap(px(spaces.groups)),
        DeskGrouping::Rules => div().px(edge),
        DeskGrouping::Plain => div().p(edge).gap(px(spaces.groups)),
    };
    sized(container)
        .flex()
        .flex_col()
        .children(ranges.into_iter().enumerate().map(|(index, range)| {
            let gauges = &shown.gauges[range.clone()];
            let content = match shown.style {
                DeskStyle::Curves => {
                    let curve = shown.curves.get(range.start).cloned().unwrap_or_default();
                    let text = curves_text(gauges, spaces, p, window, cx);
                    let text = match grouping {
                        DeskGrouping::Cards => text.px(inside).py(over),
                        DeskGrouping::Stripes | DeskGrouping::Plain => text.pr(px(10.)),
                        DeskGrouping::Rules => text.pr(px(10.)).py(over),
                    };
                    let wide = match grouping {
                        DeskGrouping::Cards => 128. + 2. * spaces.inside,
                        _ => 148.,
                    };
                    curves_group(&gauges[0], curve, text, wide, p)
                }
                _ => list_group(gauges, inner, spaces, p, window, cx),
            };
            let curves = shown.style == DeskStyle::Curves;
            let group = div().relative().flex_none();
            // Close lines are lower than their figures' own height, which
            // goes over the edge of a group without padding.
            let padded = matches!(grouping, DeskGrouping::Cards | DeskGrouping::Rules);
            let group = group.when(padded, |group| group.overflow_hidden());
            let group = match grouping {
                DeskGrouping::Cards => group
                    .bg(p.layer_strong)
                    .border_1()
                    .border_color(p.stroke)
                    .rounded(px(shown.corner))
                    .when(!curves, |group| group.px(inside).py(over)),
                DeskGrouping::Stripes => group.pl(px(11.)).child(
                    div()
                        .absolute()
                        .left_0()
                        .top(px(2.))
                        .bottom(px(2.))
                        .w(px(3.))
                        .rounded(px(1.5))
                        .bg(gauge_color(&gauges[0], p)),
                ),
                DeskGrouping::Rules => group
                    .when(!curves, |group| group.py(over))
                    .when(index > 0, |group| {
                        group.border_t_1().border_color(p.stroke_strong)
                    }),
                DeskGrouping::Plain => group,
            };
            let first = gauges[0].reading.text();
            set_down(group.child(content), shown.spots.as_ref(), first)
        }))
}

/// A group of the list: its first reading's name, bar and value; a row
/// with a bar for each other reading that has a scale, the bars starting
/// and ending together; the rest in three columns under them.
fn list_group(
    gauges: &[Gauge],
    inner: f32,
    spaces: &Spaces,
    p: &Palette,
    window: &Window,
    cx: &App,
) -> Div {
    let first = &gauges[0];
    let more = spaces.more();
    let barred = |gauge: &&Gauge| gauge.bar && gauge.parts.len() == 1;
    let rows = gauges[1..].iter().filter(barred).collect::<Vec<_>>();
    let rest = gauges[1..]
        .iter()
        .filter(|gauge| !barred(gauge))
        .collect::<Vec<_>>();
    let mut group = div().flex().flex_col().spaced(Gap::Rows, spaces.rows);
    if first.parts.len() == 2 {
        // Reserve the localized label before choosing the fixed rate columns.
        // Long custom names can still elide without moving either rate.
        let label = whole_pixels(
            text_width(&first.name, 13., FontWeight::NORMAL, false, window, cx),
            window.scale_factor(),
        )
        .clamp(30., 72.);
        let gap = if label > 30. { 6. } else { 10. };
        let room = (inner - label) / 2. - gap;
        group = group.child(
            div()
                .flex()
                .items_center()
                .gap(px(gap))
                .h(theme::font(28. + more))
                .child(group_name(first.name.clone(), 13., first, p).flex_1())
                .children(rate_columns(first, room, p, window, cx)),
        );
    }
    let single = first.parts.len() == 1;
    // The names before bars share a column, and the values another of at
    // least 64 px, so that the panel's bars end together.
    let names = whole_pixels(
        rows.iter()
            .map(|gauge| text_width(&gauge.caption, 12., FontWeight::NORMAL, false, window, cx))
            .chain(
                single.then(|| text_width(&first.name, 13., FontWeight::NORMAL, false, window, cx)),
            )
            .fold(0., f32::max),
        window.scale_factor(),
    )
    .min(inner * 0.5);
    let values = rows
        .iter()
        .map(|gauge| reserve(gauge, SMALL, window, cx))
        .chain(single.then(|| reserve(first, BIG, window, cx)))
        .fold(64., f32::max);
    // The memory's amount under its share: the figure says more, a second bar
    // would not.
    let repeated = |gauge: &Gauge| {
        gauges
            .iter()
            .take_while(|before| !std::ptr::eq(*before, gauge))
            .any(|before| gauge.same_bar_as(before))
    };
    let line = |label: Div, gauge: &Gauge, height: f32, value: Div, bar_height: f32| {
        let line = div()
            .flex()
            .items_center()
            .gap(px(10.))
            .h(theme::font(height + more))
            .child(label.w(px(names)).flex_none())
            .child(if gauge.bar && !repeated(gauge) {
                bar(gauge, bar_height, p)
            } else {
                div().flex_1()
            })
            .child(
                div()
                    .w(px(values))
                    .flex_none()
                    .flex()
                    .justify_end()
                    .child(value),
            );
        noted_part(line, gauge, 0)
    };
    if single {
        group = group.child(line(
            group_name(first.name.clone(), 13., first, p),
            first,
            28.,
            reading(first, BIG, p),
            6.,
        ));
    }
    for gauge in rows {
        group = group.child(line(
            name(gauge.caption.clone(), 12., p),
            gauge,
            22.,
            reading(gauge, SMALL, p),
            5.,
        ));
    }
    group.when(!rest.is_empty(), |group| {
        let rows = stats(&rest, 3, spaces.within, p);
        group.child(rows.mt(px(spaces.rows)).mb(px(2.)))
    })
}

/// The names and values of a group of the curves, one line under another.
fn curves_text(gauges: &[Gauge], spaces: &Spaces, p: &Palette, window: &Window, cx: &App) -> Div {
    let first = &gauges[0];
    let more = spaces.more();
    let pair = |label: Div, gauge: &Gauge| {
        let [one, two] = rate_columns(gauge, 90., p, window, cx);
        div()
            .flex()
            .items_start()
            .gap(px(8.))
            .child(
                label
                    .flex_1()
                    .mt(theme::font(4.))
                    .line_height(theme::font(20.))
                    .whitespace_normal()
                    .line_clamp(2),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(div().h(theme::font(28.)).flex().items_center().child(one))
                    .child(
                        div()
                            .h(theme::font(22. + more))
                            .flex()
                            .items_center()
                            .child(two),
                    ),
            )
    };
    let head = match first.parts.as_slice() {
        [_, _] => pair(group_name(first.name.clone(), 13., first, p), first),
        _ => {
            let head = div()
                .flex()
                .items_center()
                .gap(px(8.))
                .min_h(theme::font(28.))
                // The value leaves it little room: a long name goes on to a
                // second line rather than being cut short.
                .child(
                    group_name(first.name.clone(), 13., first, p)
                        .flex_1()
                        .whitespace_normal()
                        .line_clamp(2),
                )
                .child(reading(first, BIG, p));
            noted_part(head, first, 0)
        }
    };
    div()
        .flex()
        .flex_col()
        .justify_center()
        .min_w_0()
        .spaced(Gap::Rows, spaces.rows)
        .child(head)
        .children(gauges[1..].iter().map(|gauge| {
            if gauge.parts.len() == 2 {
                return pair(name(gauge.caption.clone(), 13., p), gauge);
            }
            let line = div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.))
                .h(theme::font(19. + more))
                .child(name(gauge.caption.clone(), 12., p))
                .child(reading(gauge, KEYED, p));
            noted_part(line, gauge, 0)
        }))
}

/// A group of the curves: its names and values on the left, `wide` pixels
/// of it, the last minute of its `first` reading on the right over the
/// group's whole height, from 0 at its bottom to full scale at its top.
fn curves_group(first: &Gauge, curve: Curve, text: Div, wide: f32, p: &Palette) -> Div {
    // A reading kept nowhere over time (uptime) has no curve.
    if first.trend.is_none() {
        return div().flex().child(text.flex_1());
    }
    let color = gauge_color(first, p);
    let grid = p.stroke;
    div()
        .flex()
        .min_h(px(52.))
        .child(text.w(px(wide)).flex_none())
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
fn tile(gauges: &[Gauge], wide: bool, spaces: &Spaces, p: &Palette) -> Div {
    let first = &gauges[0];
    let top = match first.parts.as_slice() {
        [_, _] => div()
            .flex()
            .flex_col()
            .min_w_0()
            .child(group_name(first.name.clone(), 13., first, p))
            .child(
                div()
                    .flex()
                    .when(wide, |rates| rates.gap(px(24.)))
                    .when(!wide, |rates| rates.flex_col())
                    .children([0, 1].map(|at| {
                        div()
                            .h(theme::font(24.))
                            .flex()
                            .when(wide, |row| row.flex_1())
                            .items_center()
                            .child(rate(first, at, TALL, p))
                    })),
            ),
        _ => {
            let top = div()
                .flex()
                .items_center()
                .gap(px(10.))
                .min_w_0()
                .when(first.bar, |top| {
                    top.child(ring(
                        [46., 6.],
                        first.fraction,
                        tint(first, p),
                        p.stroke_strong,
                    ))
                })
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .min_w_0()
                        // Beside the ring, a name too long for its line goes
                        // on to a second rather than being cut short.
                        .child(
                            group_name(first.name.clone(), 13., first, p)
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
                );
            noted_part(top, first, 0)
        }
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
        .p(px(spaces.inside))
        .bg(p.layer_strong)
        .border_1()
        .border_color(p.stroke)
        .child(top)
        .when(!rest.is_empty(), |tile| {
            let columns = if wide { 4 } else { 2 };
            tile.child(stats(&rest, columns, spaces.within, p))
        })
}

/// Where the strip's groups were laid out, by index, for the lines between
/// them and its size.
pub(in crate::frontend) type Placed = Rc<RefCell<Vec<Option<Bounds<Pixels>>>>>;

/// Rates over one another in the strip.
const STRIP_RATES: stack::Lettering = stack::Lettering {
    face: Face {
        figure: 15.,
        unit: 11.5,
        display: true,
    },
    weights: [FontWeight::SEMIBOLD, FontWeight::MEDIUM],
    mark: (12., FontWeight::SEMIBOLD),
};
/// The two lines of a reading in the strip: its name and its value.
const STRIP_LINES: [f32; 2] = [16., 22.];

/// The rates of `gauge`, a pair, over one another: as high together as a
/// name over its value.
fn strip_rates(gauge: &Gauge, p: &Palette, window: &Window, cx: &App) -> Div {
    let texts = [0, 1].map(|at| {
        let part = &gauge.parts[at];
        stack::Texts {
            mark: &part.mark,
            value: &part.text,
            widest: &part.widest,
        }
    });
    let limited =
        (gauge.bounds).is_some_and(|bounds| bounds.high.is_some() || bounds.critical.is_some());
    let columns = stack::Columns::of(texts, STRIP_RATES, limited, window, cx);
    let stack::Lettering {
        face,
        weights: [figures, units],
        mark: (size, heavy),
    } = STRIP_RATES;
    let write = |text: String, size: f32, weight: FontWeight, color: Hsla| {
        let line = div()
            .flex_none()
            .whitespace_nowrap()
            .text_size(theme::font(size))
            .font_weight(weight)
            .text_color(color);
        haloed(line, text.into(), HALO.get())
    };
    let row = |at: usize| {
        let part = &gauge.parts[at];
        let level = pair_level(gauge, at);
        let past = level_color(level, p);
        let (color, plain) = match part.text == argus_core::i18n::text("format.missing") {
            true => (p.muted, p.muted),
            false => value_colors(gauge, level, p),
        };
        let (figure, unit) = stack::parted(&part.text);
        let mark = past.unwrap_or_else(|| gauge_color(gauge, p));
        let line = stack::Line {
            mark: write(part.mark.clone(), size, heavy, mark),
            figure: write(figure, face.figure, figures, color).font_family(display_family()),
            unit: write(unit, face.unit, units, plain),
            warning: past.map(|color| blocks::triangle(stack::WARNING, color)),
        };
        let high = (STRIP_LINES[0] + STRIP_LINES[1]) / 2.;
        noted_part(columns.line(high, line), gauge, at)
    };
    div()
        .flex()
        .flex_col()
        .flex_none()
        .children([row(0), row(1)])
}

/// The strip: each group a meter for its first reading when that has a
/// scale, then a name over a value for each reading, or the name and the
/// two rates of a pair over one another; a line between groups in a row. It
/// wraps between groups at `room` pixels; `extent` learns the width and
/// height it takes, and `spots` where each group is.
pub(in crate::frontend) fn strip(
    shown: &Drawn<'_>,
    room: f32,
    extent: Rc<Cell<Option<(f32, f32)>>>,
    p: &Palette,
    window: &Window,
    cx: &App,
) -> Div {
    VALUE_PAINT.set(ValuePaint {
        mode: shown.value_mode,
        custom: shown.value_color,
    });
    HALO.set(halo(shown.background, p));
    let p = &faded(p, shown.background);
    let gauges = shown.gauges;
    let spaces = shown.spaces;
    let ranges = shown.groups.clone();
    let placed: Placed = Rc::new(RefCell::new(vec![None; ranges.len()]));
    let line = p.stroke_strong;
    // A reading's own name shows in blocks only.
    let usual = std::collections::BTreeMap::new();
    let cell = |label: Div, value: Div, width: f32| {
        div()
            .flex()
            .flex_col()
            .child(label.h(theme::font(STRIP_LINES[0])).flex().items_center())
            .child(
                div()
                    .h(theme::font(STRIP_LINES[1]))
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
            let under = |at: usize| shown.stacked && goes_unnamed(gauges, at, &usual);
            let cells = gauges.iter().enumerate().flat_map(|(at, gauge)| {
                let title = if at == 0 {
                    gauge.name.clone()
                } else {
                    gauge.caption.clone()
                };
                match gauge.parts.as_slice() {
                    // It stands under the name of the rates before it.
                    [_] if under(at) => Vec::new(),
                    [_, _] if shown.stacked => {
                        let label = match at {
                            0 => uncut(group_name(title, 12., gauge, p)),
                            _ => uncut(name(title, 12., p)),
                        };
                        let warm = gauges.get(at + 1).filter(|_| under(at + 1));
                        let warm = warm.map(|gauge| {
                            let room = reserve(gauge, TALL, window, cx);
                            let value = reading(gauge, TALL, p);
                            // Without its unit it says what is missing.
                            let value = match gauge.parts[0].value {
                                Some(_) => value,
                                None => div()
                                    .flex()
                                    .items_baseline()
                                    .gap(px(4.))
                                    .child(uncut(name(gauge.caption.clone(), 12., p)))
                                    .child(value),
                            };
                            (noted_part(value, gauge, 0), room)
                        });
                        let (value, room) = warm.unwrap_or((div(), 0.));
                        vec![
                            cell(label, value, room),
                            strip_rates(gauge, p, window, cx).ml(px(2.)),
                        ]
                    }
                    [_] => vec![noted_part(
                        cell(
                            match at {
                                0 => uncut(group_name(title, 12., gauge, p)),
                                _ => uncut(name(title, 12., p)),
                            },
                            reading(gauge, TALL, p),
                            reserve(gauge, TALL, window, cx),
                        ),
                        gauge,
                        0,
                    )],
                    parts => parts
                        .iter()
                        .enumerate()
                        .map(|(which, part)| {
                            let mark = haloed(
                                div()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(gauge_color(gauge, p)),
                                part.mark.clone().into(),
                                HALO.get(),
                            );
                            let shown = cell(
                                // The group's own cell carries its device's colour in
                                // every layout, paired rates included; the secondary
                                // label keeps the muted tone.
                                div()
                                    .flex()
                                    .gap(px(4.))
                                    .text_size(theme::font(12.))
                                    .text_color(p.muted)
                                    .when(which == 0, |row| {
                                        row.child(uncut(group_name(title.clone(), 12., gauge, p)))
                                    })
                                    .child(mark),
                                leveled(&part.text, gauge, pair_level(gauge, which), TALL, p),
                                value_width(&part.widest, TALL, window, cx)
                                    .max(value_width(&part.text, TALL, window, cx)),
                            );
                            noted_part(shown, gauge, which)
                        })
                        .collect(),
                }
            });
            let placed = placed.clone();
            let spots = shown.spots.clone();
            let key = first.reading.text();
            let group = div()
                .relative()
                .flex()
                .items_center()
                .gap(px(spaces.within))
                .spaced(Gap::Within, spaces.within)
                .px(px(9.))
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
                        },
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .inset_0(),
                );
            set_down(group, spots.as_ref(), key)
        })
        .collect();
    div()
        .relative()
        .w(px(room))
        .flex()
        .flex_wrap()
        .items_stretch()
        .gap(px(spaces.groups))
        .py(px(spaces.edge))
        // Each group has some room of its own beside it.
        .px(px((spaces.edge - 6.).max(0.)))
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
                        right - f32::from(bounds.left()) + (spaces.edge - 6.).max(0.),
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
