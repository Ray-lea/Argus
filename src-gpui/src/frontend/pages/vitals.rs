//! The vitals band over the process list: a card per resource with its figure,
//! readings and recent curve.
//!
//! The curve fills its card under a headroom that holds the top of its scale,
//! and fades out to the left under the card's text. The chart layer draws
//! curves over the page, so it also draws the text above them (`charts::Overlay`).
//! The page lays the same text out with transparent ink for its tooltips and test anchors.
use super::*;
use crate::frontend::state::ProcessChromeMeasurement;
use crate::frontend::units::{ByteUnit, ByteUnitExt, GIGA};
use charts::{Line, Look, Overlay, Scale};
use gpui_kit::gpui::{linear_color_stop, linear_gradient, transparent_black};

/// Where a card's tooltip wraps, as the table's own tips do: a sentence
/// or two stays inside a window that isn't maximized.
const TIP_WIDTH: f32 = 420.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BandMode {
    Auto,
    Show,
    Hide,
}
impl BandMode {
    fn parse(value: &str) -> Self {
        match value {
            "show" => Self::Show,
            "hide" => Self::Hide,
            _ => Self::Auto,
        }
    }
    /// The table rows the band leaves room for: ten for Automatic, and
    /// always the rows down to the first process (group headings included).
    fn minimum_rows(self, rows_through_first_process: usize) -> usize {
        match self {
            Self::Auto => 10.max(rows_through_first_process),
            Self::Show | Self::Hide => rows_through_first_process,
        }
    }

    /// Whether the band shows over a process page `page` tall, where it
    /// needs `minimum` (the band, the header and `minimum_rows`). Always
    /// shown gives way only while the window leaves no room for a process.
    /// Before the page was first laid out (`None`), the band counts on the
    /// room it has in most windows.
    fn visible(self, page: Option<Pixels>, minimum: Pixels) -> bool {
        self != Self::Hide && page.is_none_or(|height| height >= minimum)
    }
}

/// Which transition the band's height follows: a new one once the page's
/// height is known, so the first render that knows it shows the band as it
/// is then, without easing from the guess made before.
fn band_transition(measured: bool) -> (&'static str, &'static str) {
    (
        "process-vitals-height",
        if measured { "measured" } else { "unmeasured" },
    )
}

/// Keep the sparkline below the readings even at the largest text setting.
fn card_height(shadcn: bool) -> Pixels {
    if !shadcn {
        return theme::dimension("vitalsHeight");
    }
    theme::dimension("vitalsHeight")
        + (theme::text_growth(12., 2.8)
            + theme::text_growth(f32::from(theme::dimension("figureSize")), 1.05))
        .max(px(0.))
}

impl Desktop {
    fn vitals_mode(&self) -> BandMode {
        BandMode::parse(&self.prefs.get::<String>("vitalsMode", "auto".into()))
    }

    fn table_height_below_vitals(&self, mode: BandMode) -> Pixels {
        let rows_through_first_process = self
            .process
            .rows
            .iter()
            .position(|row| row.section.is_none())
            .map_or(1, |index| index + 1);
        tables::process_table_height(mode.minimum_rows(rows_through_first_process))
    }

    fn vitals_page_minimum(&self, mode: BandMode) -> Pixels {
        card_height(self.nav.palette.shadcn) + px(10.) + self.table_height_below_vitals(mode)
    }

    /// The process table's least height: its header and the rows down to
    /// the first process.
    pub(in crate::frontend) fn minimum_process_table_height(&self) -> Pixels {
        self.table_height_below_vitals(BandMode::Show)
    }

    /// Measures the page area, which the process page fills, on every page
    /// and while the processes load: the process page's first render then
    /// already knows whether the band fits.
    pub(in crate::frontend) fn page_height_observer(
        &self,
        window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let height = self.process.page_height.clone();
        let minimum = self.vitals_page_minimum(self.vitals_mode());
        let measure_regular =
            self.nav.page == Page::Processes && !self.compact_process_toolbar(window);
        let regular_chrome = self.process.regular_chrome.clone();
        let top_navigation = self.navigation_at_top(window);
        let bar_width = self.page_bar_width(window);
        let minimum_table = self.minimum_process_table_height();
        let owner = cx.entity().downgrade();
        canvas(
            move |bounds, window, cx| {
                let fits = |page: Option<Pixels>| page.map(|page| page >= minimum);
                let previous = height.replace(Some(bounds.size.height));
                let needs_compact_toolbar = if measure_regular {
                    let viewport = window.viewport_size();
                    let chrome = ProcessChromeMeasurement {
                        bar_width,
                        reserved_height: viewport.height - bounds.size.height,
                        top_navigation,
                    };
                    regular_chrome.replace(Some(chrome)) != Some(chrome)
                        && bounds.size.height < minimum_table
                } else {
                    false
                };
                if needs_compact_toolbar || fits(previous) != fits(Some(bounds.size.height)) {
                    if needs_compact_toolbar {
                        window.defer_presentation_until_layout();
                    }
                    let owner = owner.clone();
                    // Observe the full page, never the table enlarged by hiding the
                    // band. Only crossing the budget, or a regular bar that leaves
                    // no process row, needs a new page render.
                    window.defer(cx, move |_, cx| {
                        let _ = owner.update(cx, |this, cx| {
                            if this.nav.page == Page::Processes {
                                cx.notify();
                            }
                        });
                    });
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0()
        .into_any_element()
    }

    fn show_vitals_band(&self) -> bool {
        let mode = self.vitals_mode();
        mode.visible(
            self.process.page_height.get(),
            self.vitals_page_minimum(mode),
        )
    }

    pub(in crate::frontend) fn vitals_band(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // Keep the charts at their full size while revealing their viewport;
        // raster dimensions and history never shrink with the accordion.
        let card = card_height(self.nav.palette.shadcn);
        let full = card + px(10.);
        let available = self.process.page_height.get().map_or(full, |height| {
            (height - self.minimum_process_table_height()).clamp(px(0.), full)
        });
        let target = if self.show_vitals_band() {
            full
        } else {
            px(0.)
        };
        let height = gpui_kit::base::motion::transition(
            band_transition(self.process.page_height.get().is_some()),
            target,
            theme::transition_slow(cx),
            window,
            cx,
        )
        .clamp(px(0.), available);
        let content = (height > px(0.)).then(|| {
            self.region(
                regions::RegionKind::Vitals,
                StyleRefinement::default().w_full().h(card).flex_shrink_0(),
                cx,
            )
        });
        let anchors = self.nav.anchors.clone();
        div()
            .relative()
            .w_full()
            .h(height)
            .flex_shrink_0()
            // At rest the band keeps its usual compositing path. Once closed,
            // omitting the region unregisters its charts and their frame ticks.
            .when(height < full, |d| d.overflow_hidden())
            .children(content)
            .when(self.options.test, |d| {
                d.child(
                    canvas(
                        move |bounds, _, _| {
                            anchors.borrow_mut().insert("vitals-band".into(), bounds);
                        },
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .inset_0(),
                )
            })
            .into_any_element()
    }

    /// `inspectLayout.vitals`. `scale` is the window's scale factor: layout
    /// puts the band's edges on whole device pixels, so at a fractional scale
    /// its height comes to rest up to one device pixel from the target (138
    /// reads 137.6 at 125 %), and the band counts as settled within that.
    pub(in crate::frontend) fn vitals_band_state(&self, scale: f32) -> Value {
        let shown = self.nav.page == Page::Processes && self.show_vitals_band();
        let height = if self.nav.page == Page::Processes {
            self.nav
                .anchors
                .borrow()
                .get("vitals-band")
                .map_or(0., |b| f32::from(b.size.height))
        } else {
            0.
        };
        let target = if shown {
            f32::from(card_height(self.nav.palette.shadcn)) + 10.
        } else {
            0.
        };
        json!({"targetVisible":shown,"items":self.process.rows.iter().filter(|row|row.section.is_none()).count(),"height":height,"target":target,
            "pageHeight":self.process.page_height.get().map(f32::from),"requiredHeight":f32::from(self.vitals_page_minimum(self.vitals_mode())),
            "settled":(height-target).abs()<1./scale,
            "activeCharts":self.charts.active.borrow().iter().filter(|key|key.starts_with("vital-")).count()})
    }
}

/// Keep text measurement, chart masking and the two drawing paths in sync.
#[derive(Clone, Copy)]
struct CardStyle {
    padding: f32,
    label_top: f32,
    figure_weight: FontWeight,
    curve_fade: (f32, f32),
    scale_line: f32,
}

fn card_style(separate: bool) -> CardStyle {
    if separate {
        CardStyle {
            padding: 12.,
            label_top: 12.,
            figure_weight: FontWeight::SEMIBOLD,
            curve_fade: (0.05, 0.52),
            scale_line: 0.16,
        }
    } else {
        CardStyle {
            padding: 16.,
            label_top: 3.,
            figure_weight: FontWeight(330.),
            curve_fade: (0.22, 0.66),
            scale_line: 0.3,
        }
    }
}
/// The plot's bottom over the card's: the band's rounded bottom corners
/// leave the window's backdrop showing, where curves would stand out of the
/// band and Windows would draw them again with every frame. The curves meet
/// the cards' sides.
const BASELINE: f32 = 8.;
const CARD_GAP: f32 = 10.;
/// The curve's area fill at the top of the card, fading out downwards.
const FILL: f32 = 0.2;

/// A vitals card before layout: id, device to open, series, colour, scale top
/// and its label, figure and unit, readings and the figure's tooltip.
struct Card {
    id: &'static str,
    device: String,
    key: &'static str,
    color: Hsla,
    top: f64,
    scale: String,
    figure: String,
    unit: String,
    readings: Readings,
    figure_tip: Option<String>,
}
enum Readings {
    /// One line, with its tooltip.
    Detail(String, Option<String>),
    /// Readings with their test anchors and tooltips (value, hint), in a font
    /// that fits the card.
    Metrics(Vec<(&'static str, (String, String))>, Pixels),
}
/// A vital card's text, laid out alike by the page and by the chart layer.
struct Face {
    index: usize,
    name: String,
    color: Hsla,
    figure: String,
    unit: String,
    figure_size: Pixels,
    unit_size: Pixels,
    figure_tip: Option<String>,
    readings: Readings,
    /// Where the scale's top is drawn, and its label in the headroom above.
    top: Pixels,
    scale: Option<String>,
    family: SharedString,
    display: SharedString,
    palette: Palette,
}
fn tabular() -> FontFeatures {
    FontFeatures(Arc::new(vec![("tnum".into(), 1)]))
}
impl Face {
    /// The text, filling the card: name, figure and readings. With `desktop`
    /// it takes transparent ink and its hit targets, as the page lays it out;
    /// without, it is drawn as it is, over the curve.
    fn body(&self, desktop: Option<&Desktop>) -> Div {
        let ink = |color: Hsla| {
            if desktop.is_some() {
                transparent_black()
            } else {
                color
            }
        };
        let tip = |text: &Option<String>| text.clone().filter(|_| desktop.is_some());
        let p = &self.palette;
        let style = card_style(p.shadcn);
        let small = theme::font(12.);
        let name = div()
            .flex()
            .items_center()
            .gap(px(6.))
            .h(small * 1.4)
            .text_size(small)
            .when(p.shadcn, |d| d.font_weight(theme::LABEL_WEIGHT))
            .text_color(ink(if p.shadcn { p.ink } else { p.muted }))
            .whitespace_nowrap()
            .child(
                div()
                    .flex_shrink_0()
                    .size(px(6.))
                    .rounded_full()
                    .bg(ink(self.color)),
            )
            .child(self.name.clone());
        // A figure and its unit read left to right in any interface.
        let figure = div()
            .id(("vital-figure", self.index))
            .flex()
            .items_baseline()
            .min_w_0()
            .overflow_hidden()
            .whitespace_nowrap()
            .font_family(self.display.clone())
            .font_features(tabular())
            .child(
                div()
                    .text_size(self.figure_size)
                    .font_weight(style.figure_weight)
                    .line_height(relative(1.05))
                    .text_color(ink(p.ink))
                    .child(self.figure.clone()),
            )
            .child(
                div()
                    .ml(px(3.))
                    .text_size(self.unit_size)
                    .text_color(ink(p.muted))
                    .child(self.unit.clone()),
            )
            .when_some(tip(&self.figure_tip), |d, tip| {
                d.tooltip(move |window, cx| {
                    widgets::wrapping_tooltip(tip.clone().into(), px(TIP_WIDTH), window, cx)
                })
            });
        let readings = match &self.readings {
            Readings::Detail(text, hint) => div()
                .id(("vital-detail", self.index))
                .min_w_0()
                .truncate()
                .text_size(small)
                .font_features(tabular())
                .text_color(ink(p.muted))
                .child(text.clone())
                .when_some(tip(hint), |d, hint| {
                    d.tooltip(move |window, cx| {
                        widgets::wrapping_tooltip(hint.clone().into(), px(TIP_WIDTH), window, cx)
                    })
                })
                .into_any_element(),
            Readings::Metrics(metrics, font) => div()
                .flex()
                .gap(*font * 0.75)
                .h(*font * 1.4)
                .min_w_0()
                .overflow_hidden()
                .children(metrics.iter().map(|(id, reading)| {
                    match desktop {
                        Some(desktop) => desktop
                            .vital_metric(id, reading.clone(), *font)
                            .into_any_element(),
                        None => div()
                            .flex_shrink_0()
                            .h(*font * 1.4)
                            .text_size(*font)
                            .font_features(tabular())
                            .text_color(p.muted)
                            .child(reading.0.clone())
                            .into_any_element(),
                    }
                }))
                .into_any_element(),
        };
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .pt(px(11.))
            .px(px(style.padding))
            .flex()
            .flex_col()
            .gap(px(5.))
            .overflow_hidden()
            .font_family(self.family.clone())
            .line_height(relative(1.4))
            .child(name)
            .child(left_to_right(figure))
            .child(readings)
    }
    /// The scale's top line across the card and its label in the headroom
    /// above. The page draws them, under the curve, which keeps below them:
    /// what the chart layer draws over the curve Windows has to blend into
    /// every frame of the moving curve it covers.
    fn scale(&self) -> Div {
        let style = card_style(self.palette.shadcn);
        div()
            .absolute()
            .inset_0()
            .child(
                div()
                    .absolute()
                    .top(self.top - px(0.5))
                    .left_0()
                    .right_0()
                    .h(px(1.))
                    .bg(linear_gradient(
                        90.,
                        linear_color_stop(self.color.opacity(0.), style.curve_fade.0),
                        linear_color_stop(self.color.opacity(style.scale_line), style.curve_fade.1),
                    )),
            )
            .when_some(self.scale.clone(), |d, scale| {
                d.child(
                    div()
                        .absolute()
                        .top(px(style.label_top))
                        .right(px(style.padding))
                        .font_family(self.family.clone())
                        .text_size(theme::font(11.))
                        .line_height(relative(1.4))
                        .font_features(tabular())
                        .text_color(if self.palette.shadcn {
                            self.palette.faint
                        } else {
                            self.palette.muted
                        })
                        .whitespace_nowrap()
                        .child(scale),
                )
            })
    }
}
impl Desktop {
    pub(in crate::frontend) fn vitals(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(snapshot) = self.snapshot.as_ref() else {
            return div().into_any_element();
        };
        let p = self.nav.palette;
        let sys = &snapshot.system;
        let hw = &snapshot.hardware;
        let cpu_metrics = [
            (
                "vital-cpu-frequency",
                hw.cpu_mhz.map(|v| {
                    (
                        crate::regional::number!("{:.2} GHz", f64::from(v) / 1000.),
                        label("performance.cpu.speed"),
                    )
                }),
            ),
            (
                "vital-cpu-temperature",
                performance::cpu_temperature(hw).map(|v| {
                    (
                        crate::regional::number!("{v:.0} °C"),
                        label("common.resource.temperature"),
                    )
                }),
            ),
            (
                "vital-cpu-power",
                performance::cpu_power(&hw.power)
                    .map(|(v, source)| (format!("{} W", charts::watts(v)), label(source))),
            ),
        ];
        let disk = model::disk_rate(&hw.disks);
        let busiest = hw
            .disks
            .iter()
            .filter_map(|disk| Some((disk, disk.active?)))
            .max_by(|(_, a), (_, b)| a.total_cmp(b))
            .map(|(disk, _)| disk);
        // The busiest GPU; the first one listed while they are equally busy.
        let gpu =
            hw.gpus.iter().fold(
                None::<&argus_core::hardware::GpuStats>,
                |busiest, g| match busiest {
                    Some(b) if g.util <= b.util => Some(b),
                    _ => Some(g),
                },
            );
        let rx = hw.nics.iter().map(|n| n.rx as f64).sum::<f64>();
        let tx = hw.nics.iter().map(|n| n.tx as f64).sum::<f64>();
        let bits = self.prefs.get::<String>("netUnit", "bytes".into()) == "bits";
        // Overview charts share throughput steps with device and history charts.
        let peak = |key: &model::SeriesKey| self.charts.timeline.max_value(key);
        let units = ByteUnit::current();
        let gb = |bytes: f64| units.gigabytes(bytes);
        let gb_symbol = units.symbol(GIGA);
        let split = |value: String| -> (String, String) {
            value
                .split_once(' ')
                .map(|(figure, unit)| (figure.to_owned(), unit.to_owned()))
                .unwrap_or((value, String::new()))
        };
        let disk_value = split(
            disk.map(charts::byte_rate)
                .unwrap_or_else(|| label("format.missing")),
        );
        let net_value = split(if rx + tx < 1. {
            theme::idle_rate(bits)
        } else {
            theme::network(rx + tx, bits)
        });
        let mem_total = (sys.mem_total as f64).max(1.);
        let mem_used = sys.mem_used as f64;
        let mem_percent = (mem_used / mem_total * 100.).round();
        let disk_top =
            charts::rate_ceiling(peak(&model::SeriesKey::TotalsDisk), charts::RateScale::Disk);
        let net_top = charts::rate_ceiling(
            peak(&model::SeriesKey::TotalsNetwork),
            charts::RateScale::Network(bits),
        );
        let known = |metrics: Vec<(&'static str, Option<(String, String)>)>| {
            Readings::Metrics(
                metrics
                    .into_iter()
                    .filter_map(|(id, reading)| Some((id, reading?)))
                    .collect(),
                theme::font(12.),
            )
        };
        let mut cards = vec![
            Card {
                id: "cpu",
                device: "cpu".into(),
                key: "system.cpu",
                color: p.cpu,
                top: 100.,
                scale: "100%".into(),
                figure: format!("{}", f64::from(sys.cpu).round()),
                unit: "%".into(),
                readings: known(cpu_metrics.into()),
                figure_tip: None,
            },
            Card {
                id: "memory",
                device: "memory".into(),
                key: "system.memUsed",
                color: p.memory,
                top: mem_total,
                scale: format!("{} {gb_symbol}", gb(mem_total)),
                figure: gb(mem_used),
                unit: format!("/ {} {gb_symbol}", gb(mem_total)),
                // Whole-system usage, unlike the process rows' private working sets.
                readings: Readings::Detail(
                    format!("{mem_percent}%"),
                    Some(label("processes.memoryScope.vital")),
                ),
                figure_tip: Some(label("processes.memoryScope.vital")),
            },
            Card {
                id: "disk",
                device: format!(
                    "disk:{}",
                    busiest
                        .or_else(|| hw.disks.first())
                        .map_or(0, |d| d.info.index)
                ),
                key: "totals.disk",
                color: p.io,
                top: disk_top,
                scale: charts::rate_ceiling_label(disk_top, false),
                figure: disk_value.0,
                unit: disk_value.1,
                readings: Readings::Detail(
                    busiest
                        .and_then(|d| d.active)
                        .map(|active| {
                            tr!(
                                "processes.vitals.diskActive",
                                value = f64::from(active).round() as u64
                            )
                        })
                        .unwrap_or_default(),
                    None,
                ),
                figure_tip: None,
            },
            Card {
                id: "network",
                device: format!(
                    "nic:{}",
                    hw.nics
                        .first()
                        .map(|n| n.info.id.as_str())
                        .unwrap_or_default()
                ),
                key: "totals.network",
                color: p.network,
                top: net_top,
                scale: charts::rate_ceiling_label(net_top, bits),
                figure: net_value.0,
                unit: net_value.1,
                readings: Readings::Detail(
                    tr!(
                        "processes.vitals.netRates",
                        received = theme::network(rx, bits),
                        sent = theme::network(tx, bits)
                    ),
                    Some(label("processes.vitals.netTitle")),
                ),
                figure_tip: None,
            },
        ];
        if let Some(gpu) = gpu {
            let power = gpu
                .board_power
                .map(|v| format!("{} W", charts::watts(f64::from(v))))
                .or_else(|| {
                    gpu.power
                        .filter(|v| *v > 0.)
                        .map(|v| crate::regional::number!("{:.0}% TDP", f64::from(v)))
                })
                .map(|v| (v, label("performance.gpu.power")));
            // Where the GPU figure comes from: Windows engines, process engines or NVML.
            let source = gpu.util_source.as_str();
            cards.push(Card {
                id: "gpu",
                device: format!("gpu:{}", gpu.info.id),
                key: "totals.gpu",
                color: p.gpu,
                top: 100.,
                scale: "100%".into(),
                figure: format!("{}", f64::from(gpu.util).round()),
                unit: "%".into(),
                readings: known(vec![
                    (
                        "vital-gpu-temperature",
                        gpu.temperature.map(|v| {
                            (
                                crate::regional::number!("{:.0} °C", f64::from(v)),
                                label("performance.gpu.temperature"),
                            )
                        }),
                    ),
                    ("vital-gpu-power", power),
                ]),
                figure_tip: Some(label(&format!("performance.gpu.utilSource.{source}"))),
            });
        }
        let count = cards.len();
        // The figures fit their card, which large text or scale can make
        // narrow: `clamp(16px, 33cqw, 34rem / 13)` of the card's content width,
        // the unit `clamp(9px, 15cqw, 15rem / 13)`. The band spans the page
        // inside its margins and border; the CPU card is 1.3 parts.
        let navigation = if self.navigation_at_top(window) {
            px(0.)
        } else {
            px(self.visible_side_nav_width(window))
        };
        let style = card_style(p.shadcn);
        let gap = if !p.shadcn {
            px(0.)
        } else if window.viewport_size().width - navigation < px(740.) {
            px(4.)
        } else {
            px(CARD_GAP)
        };
        let band_width = window.viewport_size().width
            - navigation
            - px(if p.shadcn { 24. } else { 26. })
            - gap * count.saturating_sub(1) as f32;
        let parts = cards
            .iter()
            .map(|card| if card.id == "cpu" { 1.3 } else { 1. })
            .sum::<f32>();
        let fit = |id: &str, index: usize| {
            let share = if id == "cpu" { 1.3 } else { 1. } / parts.max(1.);
            let border = if p.shadcn {
                2.
            } else if index > 0 {
                1.
            } else {
                0.
            };
            let content = (band_width * share - px(2. * style.padding + border)).max(px(0.));
            (
                (content * 0.33)
                    .min(theme::font_dimension("figureSize"))
                    .max(px(16.)),
                (content * 0.15).min(theme::font(15.)).max(px(9.)),
                content,
            )
        };
        let card_height = card_height(p.shadcn);
        let height = card_height - px(2. + BASELINE);
        let headroom = if p.shadcn {
            // Separate cards reserve all three lines above the sparkline.
            (px(style.label_top + 10.)
                + theme::font(12.) * 2.8
                + theme::font_dimension("figureSize") * 1.05)
                .min(height - px(24.))
        } else {
            px(style.label_top) + theme::font(11.) * 1.4 + px(2.)
        };
        let stroke = theme::dimension("chartStrokeWidth");
        let stretch = f64::from(f32::from(height - stroke / 2.))
            / f64::from(f32::from(height - headroom).max(1.));
        let family = cx.theme().font_family.clone();
        let display = theme::display_font();
        // Paint interaction colors on the opaque card, in both full and composited frames.
        let hover = p.chart_surface.blend(p.hover);
        let press = p.chart_surface.blend(p.press);
        let mut band = div()
            .flex()
            .flex_shrink_0()
            .h(card_height)
            .mx(px(12.))
            .when(p.shadcn, |band| band.gap(gap))
            .when(!p.shadcn, |band| {
                band.border_1()
                    .border_color(p.stroke)
                    .rounded(px(8.))
                    .bg(p.chart_surface)
            });
        for (index, card) in cards.into_iter().enumerate() {
            let Card {
                id,
                device,
                key,
                color,
                top,
                scale,
                figure,
                unit,
                readings,
                figure_tip,
            } = card;
            // A card opens a device the performance page's list shows.
            let device = self.device_target(id, device);
            let (figure_size, unit_size, content) = fit(id, index);
            let compact_memory = id == "memory"
                && self.vital_figure_width(&figure, figure_size, &unit, unit_size, window, cx)
                    > content;
            let readings = match readings {
                Readings::Metrics(metrics, small) => {
                    // Smaller text before cut readings, as the card narrows.
                    let needed = metrics
                        .iter()
                        .map(|(_, (value, _))| self.vital_text_width(value, small, window, cx))
                        .sum::<Pixels>()
                        + small * 0.75 * metrics.len().saturating_sub(1) as f32;
                    let ratio = (f32::from(content) / f32::from(needed).max(1.)).min(1.);
                    Readings::Metrics(metrics, (small * ratio).max(px(9.)).min(small))
                }
                detail => detail,
            };
            let name = if matches!(id, "cpu" | "gpu") {
                id.to_uppercase()
            } else {
                label(&format!("common.resource.{id}"))
            };
            let show_scale = !p.shadcn
                || content
                    >= self.vital_text_width(&name, theme::font(12.), window, cx)
                        + self.vital_text_width(&scale, theme::font(11.), window, cx)
                        + px(20.);
            // Keep the total in the tooltip when neither the figure nor the scale can show it.
            let figure_tip = if compact_memory && !show_scale {
                figure_tip.map(|hint| format!("{figure} {unit}\n{hint}"))
            } else {
                figure_tip
            };
            let unit = if compact_memory {
                gb_symbol.to_string()
            } else {
                unit
            };
            // Rate units can take up almost half a narrow card. Keep the 3 px gap fixed.
            let (figure_size, unit_size) = if p.shadcn && matches!(id, "disk" | "network") {
                let width =
                    self.vital_figure_width(&figure, figure_size, &unit, unit_size, window, cx);
                let ratio =
                    (f32::from(content - px(3.)) / f32::from(width - px(3.)).max(1.)).clamp(0., 1.);
                (
                    (figure_size * ratio).max(px(12.)),
                    (unit_size * ratio).max(px(8.)),
                )
            } else {
                (figure_size, unit_size)
            };
            let face = Rc::new(Face {
                index,
                name: name.clone(),
                color,
                figure,
                unit,
                figure_size,
                unit_size,
                figure_tip,
                readings,
                top: headroom,
                scale: show_scale.then_some(scale),
                family: family.clone(),
                display: display.clone(),
                palette: p,
            });
            let overlay = Rc::new(Overlay {
                inset: Edges {
                    bottom: px(BASELINE),
                    ..Edges::default()
                },
                curve_fade: style.curve_fade,
                build: Box::new({
                    let face = face.clone();
                    move || physical(face.body(None)).into_any_element()
                }),
            });
            let plot = self.chart_view(
                &format!("vital-{id}"),
                &[Line::new(key, color).fill(FILL)],
                Some(Scale::Fixed(top * stretch)),
                height,
                Look {
                    overlay: Some(overlay),
                    ..Look::default()
                },
                cx,
            );
            let open = tr!("processes.vitals.open", device = name);
            // Its text over the faded start of its curve, whose time runs left
            // to right in any interface, so the newest readings stay in view.
            band = band.child(physical(
                Button::new(format!("vital-{id}"))
                    .relative()
                    .flex_1()
                    .when(id == "cpu", |b| b.flex_grow(1.3))
                    .min_w_0()
                    .h_full()
                    .when(p.shadcn, |b| {
                        b.border_1()
                            .border_color(p.stroke)
                            .rounded(px(9.))
                            .bg(p.chart_surface)
                    })
                    .when(!p.shadcn, |b| {
                        b.when(index == 0, |b| b.rounded_l(px(7.)))
                            .when(index + 1 == count, |b| b.rounded_r(px(7.)))
                            .when(index > 0, |b| b.border_l_1().border_color(p.stroke))
                    })
                    .hover(move |s| s.bg(hover))
                    .active(move |s| s.bg(press))
                    .accessibility_label(open.clone())
                    .tooltip(move |window, cx| widgets::tooltip(open.clone(), window, cx))
                    .child(
                        div()
                            .absolute()
                            .top_0()
                            .left_0()
                            .right_0()
                            .bottom(px(BASELINE))
                            .child(plot),
                    )
                    .child(face.scale())
                    .child(face.body(Some(self)))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.act(FrontendAction::Device(device.clone()), window, cx)
                    })),
            ));
        }
        band.into_any_element()
    }
    /// A card's figure and unit as `Face::body` draws them: in the display
    /// face, the unit 3 px after the figure.
    fn vital_figure_width(
        &self,
        figure: &str,
        figure_size: Pixels,
        unit: &str,
        unit_size: Pixels,
        window: &Window,
        cx: &App,
    ) -> Pixels {
        let width = |text: &str, size: Pixels, weight: FontWeight| {
            let mut run = theme::text_run(text, weight, cx);
            run.font.family = theme::display_font();
            run.font.features = tabular();
            window
                .text_system()
                .layout_line(text, size, &[run], None)
                .width
        };
        width(
            figure,
            figure_size,
            card_style(self.nav.palette.shadcn).figure_weight,
        ) + px(3.)
            + width(unit, unit_size, FontWeight::NORMAL)
    }
    /// The width of a reading at `size`, in tabular figures.
    fn vital_text_width(&self, text: &str, size: Pixels, window: &Window, cx: &App) -> Pixels {
        let mut run = theme::text_run(text, FontWeight::NORMAL, cx);
        run.font.features = tabular();
        window
            .text_system()
            .layout_line(text, size, &[run], None)
            .width
    }
    /// A reading as the page lays it out: transparent (the chart layer draws
    /// it), with its tooltip and test anchor.
    fn vital_metric(
        &self,
        id: &str,
        (value, hint): (String, String),
        font: Pixels,
    ) -> Stateful<Div> {
        let anchors = self.nav.anchors.clone();
        let key: SharedString = id.to_owned().into();
        let hint = format!("{hint}\n{value}");
        div()
            .id(key.clone())
            .flex_shrink_0()
            .h(font * 1.4)
            .text_size(font)
            .text_color(transparent_black())
            .font_features(tabular())
            .child(value)
            .tooltip(move |window, cx| widgets::tooltip(hint.clone(), window, cx))
            // Measured over the reading's own box: `on_prepaint`'s probe sits
            // where the flow leaves it, under the text.
            .when(self.options.test, |d| {
                d.child(
                    canvas(
                        move |bounds, _, _| {
                            anchors.borrow_mut().insert(key.clone(), bounds);
                        },
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .inset_0(),
                )
            })
    }
}

#[cfg(test)]
mod band_tests {
    use super::{BandMode, band_transition};
    use gpui_kit::px;

    #[test]
    fn the_overview_reserves_a_process_row_including_its_group_headings() {
        assert_eq!(BandMode::Show.minimum_rows(1), 1);
        assert_eq!(BandMode::Show.minimum_rows(3), 3);
        assert_eq!(BandMode::Auto.minimum_rows(3), 10);
        for (height, show, auto) in [
            (229., false, false),
            (230., true, false),
            (499., true, false),
            (500., true, true),
        ] {
            assert_eq!(BandMode::Show.visible(Some(px(height)), px(230.)), show);
            assert_eq!(BandMode::Auto.visible(Some(px(height)), px(500.)), auto);
            assert!(!BandMode::Hide.visible(Some(px(height)), px(230.)));
        }
        assert_eq!(BandMode::parse("show"), BandMode::Show);
        assert_eq!(BandMode::parse("hide"), BandMode::Hide);
        for saved in ["", "auto", "invalid"] {
            assert_eq!(BandMode::parse(saved), BandMode::Auto);
        }
    }

    #[test]
    fn the_first_render_shows_the_band_settled() {
        let minimum = px(480.);
        // Before the page is measured, Automatic shows the band rather than
        // growing it from nothing once the height arrives.
        assert!(BandMode::Auto.visible(None, minimum));
        assert!(BandMode::Show.visible(None, minimum));
        assert!(!BandMode::Hide.visible(None, minimum));
        // The first measured render starts a transition of its own, which
        // adopts its first target at once; later changes ease in it.
        assert_ne!(band_transition(false), band_transition(true));
        assert_eq!(band_transition(true), band_transition(true));
    }
}
