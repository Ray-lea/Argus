//! Time-series adapter for GPUI's native plot primitives. Unknown samples remain gaps.
use super::*;
mod composition;
mod geometry;
mod hatch;
mod raster;
mod rate;
mod sprites;
mod worker;
pub(in crate::frontend) use hatch::{Hatch, HatchLabel, label_image};
pub(in crate::frontend) use raster::{
    memory_snapshot, release_all as release_textures, sparkline_image,
};
pub(in crate::frontend) use rate::{
    RateScale, ceiling as rate_ceiling, label as rate_ceiling_label,
};
pub(in crate::frontend) use sprites::release_sparklines;
pub(super) fn retained(cx: &App) -> [argus_core::diagnostics::memory::Estimate; 2] {
    [sprites::retained_sparks(), raster::retained_rasters(cx)]
}

pub(super) fn raster_metrics() -> (u64, u64, usize) {
    raster::metrics()
}
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::plot::{
    Plot, PlotElement,
    tooltip::{Tooltip, TooltipState},
};
use gpui_kit::gpui::Axis;

use super::units::{ByteUnit, ByteUnitExt, GIGA};
#[derive(Clone, Copy)]
pub(super) enum ChartHeight {
    Fixed(Pixels),
    Fill,
}
impl From<Pixels> for ChartHeight {
    fn from(value: Pixels) -> Self {
        Self::Fixed(value)
    }
}

#[derive(Clone)]
pub struct Series {
    pub name: String,
    pub points: Arc<Vec<(f64, Option<f64>)>>,
    pub color: Hsla,
    pub format: MetricFormat,
    /// A secondary series: dashed line, usually without an area fill.
    pub dashed: bool,
    /// Area fill opacity at the chart's top, fading to nothing at its bottom.
    pub fill: f32,
    /// A layer over the chart's other series that comes and goes (`Line::layer`).
    layer: bool,
    geometry: Runs,
    /// A band's lower edge, run for run with `geometry` (its upper edge).
    band: Option<Runs>,
    geometry_key: u64,
    /// Identifies the data shown (series key and transform); 0 when unnamed.
    source: u64,
}
/// A series' known samples, split into runs at its unknown ones.
type Runs = Arc<Vec<Vec<(f64, f64)>>>;
/// Default area opacity under a solid line.
pub(in crate::frontend) const FILL: f32 = 0.3;
/// Opacity of a compact chart's secondary series: a solid line, as dashes
/// break up at preview sizes.
const COMPACT_SECONDARY: f32 = 0.55;
/// One series a chart draws, read from the live timeline.
#[derive(Clone, PartialEq)]
pub(in crate::frontend) struct Line {
    pub key: String,
    pub color: Hsla,
    pub dashed: bool,
    pub fill: f32,
    /// Name in the hover readout; single-series charts usually omit it.
    pub label: Option<String>,
    /// Multiplier applied to every sample, after taking the magnitude when `absolute`.
    pub factor: f64,
    pub absolute: bool,
    pub layer: bool,
}
impl Line {
    pub(in crate::frontend) fn new(key: impl Into<String>, color: Hsla) -> Self {
        Self {
            key: key.into(),
            color,
            dashed: false,
            fill: FILL,
            label: None,
            factor: 1.,
            absolute: false,
            layer: false,
        }
    }
    /// Charts the magnitude of each sample times `factor` (a signed milliwatt rate as watts).
    pub(in crate::frontend) fn magnitude(mut self, factor: f64) -> Self {
        self.absolute = true;
        self.factor = factor;
        self
    }
    /// A secondary series in the same color: dashed and without fill.
    pub(in crate::frontend) fn dashed(mut self) -> Self {
        self.dashed = true;
        self.fill = 0.;
        self
    }
    pub(in crate::frontend) fn fill(mut self, fill: f32) -> Self {
        self.fill = fill;
        self
    }
    pub(in crate::frontend) fn label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }
    /// A layer over the chart's other series that the user shows or hides
    /// (kernel time under a usage curve). It is not part of what identifies
    /// the chart's data: while the texture with or without it is drawn, the
    /// one on screen stays, so the layer fades in and out over a curve that
    /// never leaves.
    pub(in crate::frontend) fn layer(mut self) -> Self {
        self.layer = true;
        self
    }
}
/// How a chart's top is chosen.
#[derive(Clone, Copy, PartialEq)]
pub(in crate::frontend) enum Scale {
    Fixed(f64),
    /// A configured disk or network throughput step in the displayed unit.
    Rate(RateScale),
    /// A round number (watts and the like), at least `floor`, labelled in `unit`.
    Round {
        floor: f64,
        unit: &'static str,
    },
}
pub(in crate::frontend) type ClickTimeHandler = Rc<dyn Fn(f64, bool, &mut Window, &mut App)>;
pub(in crate::frontend) type ClearPinHandler = Rc<dyn Fn(&mut Window, &mut App)>;
pub(in crate::frontend) type ClickEndHandler = Rc<dyn Fn(bool, &mut Window, &mut App)>;

/// Captions, frame and readout around a chart.
#[derive(Clone, Default)]
pub(in crate::frontend) struct Look {
    /// Top-left caption; with it the chart shows captions above and below its frame.
    pub caption: Option<String>,
    /// Top-right scale label; derived from the scale when omitted.
    pub top: Option<String>,
    /// Border and grid lines.
    pub frame: bool,
    /// Hover readout.
    pub tooltip: bool,
    /// Readout format for every series.
    pub format: Option<MetricFormat>,
    /// Smallest height of a filling chart's frame.
    pub min_height: Option<Pixels>,
    /// Legend entries under the chart: label and whether its swatch is dashed.
    pub legend: Vec<(String, bool)>,
    /// A legend entry drawn part way in or out, by index, with its opacity.
    pub legend_fade: Option<(usize, f32)>,
    /// Animate the secondary curve independently of the base curve.
    pub layer_opacity: Option<Rc<Cell<f32>>>,
    /// What the chart layer draws over the curve.
    pub overlay: Option<Rc<Overlay>>,
    /// Pinned sample timestamp (Unix ms) highlighted with a vertical cursor.
    pub pinned_at: Option<f64>,
    /// Text badge shown in the chart header while a historical sample is pinned.
    pub pinned_label: Option<String>,
    /// Highlights the frame border when this chart is the active inspected unit.
    pub selected: bool,
    /// Callback invoked with `(timestamp_ms, is_scrub)` on left-click or drag-scrub.
    pub on_click_time: Option<ClickTimeHandler>,
    /// Callback invoked when the user clicks the quick "Back to live" header button.
    pub on_clear_pin: Option<ClearPinHandler>,
    /// Optional focus handle for the chart-header "Back to live" button.
    pub clear_pin_focus: Option<FocusHandle>,
    /// Callback invoked on left mouse release with `was_click` (`true` if not dragged).
    pub on_click_end: Option<ClickEndHandler>,
    /// Optional test anchor name registered for automated window-probe tests.
    pub test_anchor: Option<SharedString>,
}
/// What the chart layer draws over a curve, in the box around the plot (a
/// vital card): the chart layer draws curves over the page, so text that the
/// curve passes under is drawn here, after it. Painted when the layer draws
/// in full; the frames that only move curves keep it as painted.
pub(in crate::frontend) struct Overlay {
    /// Follow the enclosing card through a partial reveal, even when its
    /// layout and chart placement are replayed from the previous frame.
    pub opacity: Rc<Cell<f32>>,
    /// Where the plot's edges sit inside the box.
    pub inset: Edges<Pixels>,
    /// Fractions of the plot where ink starts to appear and reaches full opacity.
    pub curve_fade: (f32, f32),
    pub build: Box<dyn Fn() -> AnyElement>,
}
impl Look {
    /// A framed chart with captions and a readout.
    pub(in crate::frontend) fn boxed(caption: impl Into<String>) -> Self {
        Self {
            caption: Some(caption.into()),
            frame: true,
            tooltip: true,
            ..Self::default()
        }
    }
    pub(in crate::frontend) fn top(mut self, top: impl Into<String>) -> Self {
        self.top = Some(top.into());
        self
    }
    pub(in crate::frontend) fn format(mut self, format: MetricFormat) -> Self {
        self.format = Some(format);
        self
    }
    pub(in crate::frontend) fn min_height(mut self, height: Pixels) -> Self {
        self.min_height = Some(height);
        self
    }
    pub(in crate::frontend) fn legend(mut self, entries: Vec<(String, bool)>) -> Self {
        self.legend = entries;
        self
    }
    /// Draws legend entry `index` at `opacity`, as the layer it names fades.
    pub(in crate::frontend) fn legend_fade(mut self, index: usize, opacity: f32) -> Self {
        self.legend_fade = Some((index, opacity));
        self
    }
    pub(in crate::frontend) fn pinned_at(mut self, timestamp: Option<f64>) -> Self {
        self.pinned_at = timestamp;
        self
    }
    pub(in crate::frontend) fn pinned_label(mut self, label: Option<String>) -> Self {
        self.pinned_label = label;
        self
    }
    pub(in crate::frontend) fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }
    pub(in crate::frontend) fn on_click_time(
        mut self,
        handler: impl Fn(f64, bool, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click_time = Some(Rc::new(handler));
        self
    }
    pub(in crate::frontend) fn on_clear_pin(
        mut self,
        handler: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_clear_pin = Some(Rc::new(handler));
        self
    }
    pub(in crate::frontend) fn clear_pin_focus(mut self, focus: FocusHandle) -> Self {
        self.clear_pin_focus = Some(focus);
        self
    }
    pub(in crate::frontend) fn on_click_end(
        mut self,
        handler: impl Fn(bool, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click_end = Some(Rc::new(handler));
        self
    }
    pub(in crate::frontend) fn test_anchor(mut self, anchor: impl Into<SharedString>) -> Self {
        self.test_anchor = Some(anchor.into());
        self
    }
}
impl Series {
    pub(in crate::frontend) fn dashed(mut self, dashed: bool) -> Self {
        self.dashed = dashed;
        self
    }
    pub(in crate::frontend) fn fill(mut self, fill: f32) -> Self {
        self.fill = fill;
        self
    }
    pub(in crate::frontend) fn layer(mut self, layer: bool) -> Self {
        self.layer = layer;
        self
    }
    pub(in crate::frontend) fn new(
        name: String,
        points: Vec<(f64, Option<f64>)>,
        color: Hsla,
        format: MetricFormat,
    ) -> Self {
        let geometry = Arc::new(segments(&points));
        let geometry_key = raster::geometry_key(&geometry);
        Self {
            name,
            points: Arc::new(points),
            color,
            format,
            dashed: false,
            fill: FILL,
            layer: false,
            geometry,
            band: None,
            geometry_key,
            source: 0,
        }
    }
    /// A band from the lower to the upper value at each time, filled evenly at
    /// its `fill` opacity and drawn without a line (the history page's range
    /// from lowest to highest). A time where either is unknown breaks it.
    pub(in crate::frontend) fn band(
        name: String,
        points: Vec<(f64, Option<(f64, f64)>)>,
        color: Hsla,
        format: MetricFormat,
    ) -> Self {
        let known =
            |v: Option<(f64, f64)>| v.filter(|(low, high)| low.is_finite() && high.is_finite());
        let upper = points
            .iter()
            .map(|(at, v)| (*at, known(*v).map(|v| v.1)))
            .collect::<Vec<_>>();
        let lower = points
            .iter()
            .map(|(at, v)| (*at, known(*v).map(|v| v.0)))
            .collect::<Vec<_>>();
        let mut series = Self::new(name, upper, color, format);
        let lower = Arc::new(segments(&lower));
        series.geometry_key = hash_of((series.geometry_key, raster::geometry_key(&lower)));
        series.band = Some(lower);
        series.fill = 0.13;
        series
    }
    /// Names the data shown: a texture drawn for other data is never shown for it.
    pub(in crate::frontend) fn source(mut self, source: u64) -> Self {
        self.source = source;
        self
    }
}
#[derive(Clone, Copy, PartialEq)]
pub enum MetricFormat {
    Percent,
    /// Whole percent, as the performance charts read.
    RoundPercent,
    Memory,
    /// Gigabytes with one decimal, "12.3 GB".
    Gigabytes,
    Rate,
    /// A byte rate with its unit always shown.
    ByteRate,
    Count,
    Network(bool),
    /// A network rate in the chosen unit, then in the other one.
    NetworkAlt(bool),
    /// Watts: one decimal below ten, whole above.
    Watts,
    /// Whole degrees Celsius.
    Celsius,
    Unit(&'static str, usize),
}
impl MetricFormat {
    pub(in crate::frontend) fn value(self, value: f64) -> String {
        match self {
            Self::Percent => format!("{}%", theme::cpu(value)),
            Self::RoundPercent => format!("{}%", value.round()),
            Self::Memory => theme::memory(value),
            Self::Gigabytes => {
                let units = ByteUnit::current();
                format!("{} {}", units.gigabytes(value), units.symbol(GIGA))
            }
            Self::Rate => theme::bytes(value, true),
            Self::ByteRate => byte_rate(value),
            Self::Count => theme::count(value),
            Self::Network(bits) => theme::network(value, bits),
            Self::NetworkAlt(bits) => tr!(
                "performance.withAlt",
                value = net_rate(value, bits),
                alt = net_rate(value, !bits)
            ),
            Self::Watts => format!("{} W", units::watts(value)),
            Self::Celsius => format!("{} °C", value.round()),
            Self::Unit(unit, digits) => crate::regional::number!("{value:.digits$} {unit}"),
        }
    }
}
/// A byte rate with its unit always shown: "0 KB/s", "312 KB/s", "1.2 MB/s".
pub(in crate::frontend) fn byte_rate(bytes: f64) -> String {
    ByteUnit::current().rate_shown(bytes)
}
/// A rate in bits per second, the unit links and broadband plans are sold in.
pub(in crate::frontend) fn bit_rate(bytes: f64) -> String {
    let bits = bytes * 8.;
    if bits < 1. {
        "0 Kbps".into()
    } else if bits < 1e6 {
        crate::regional::number!("{:.*} Kbps", if bits < 1e4 { 1 } else { 0 }, bits / 1e3)
    } else if bits < 1e9 {
        crate::regional::number!("{:.*} Mbps", if bits < 1e7 { 2 } else { 1 }, bits / 1e6)
    } else {
        crate::regional::number!("{:.2} Gbps", bits / 1e9)
    }
}
/// A network rate in the chosen unit.
pub(in crate::frontend) fn net_rate(bytes: f64, bits: bool) -> String {
    if bits {
        bit_rate(bytes)
    } else {
        byte_rate(bytes)
    }
}
/// Floating-point slack, so 30.000000000004 rounds to 30, not 40.
const EPSILON: f64 = 1e-9;
/// The least whole number at or above `x`, at least 1; above ten, the least multiple of ten.
pub(in crate::frontend) fn round_ceiling(x: f64) -> f64 {
    if x.is_nan() || x <= 1. {
        return 1.;
    }
    let whole = (x - EPSILON).ceil();
    if whole <= 10. {
        whole
    } else {
        (x / 10. - EPSILON).ceil() * 10.
    }
}
/// Maps a pointer `x` coordinate within a chart's `bounds` to a timestamp in `[start, end]`.
pub(in crate::frontend) fn click_time_at(
    x: Pixels,
    bounds: Bounds<Pixels>,
    start: f64,
    end: f64,
) -> f64 {
    let width = f32::from(bounds.size.width);
    if !width.is_finite() || width <= 0. {
        return end;
    }
    let ratio = ((f32::from(x - bounds.left())) / width).clamp(0., 1.) as f64;
    start + ratio * (end - start)
}
/// The time a live chart spans at the current refresh interval: "60 s", "2 min".
pub(in crate::frontend) fn span_label(interval: u64) -> String {
    let seconds = motion::config()["chartSamples"]
        .as_f64()
        .expect("chart samples")
        * interval as f64
        / 1000.;
    if seconds >= 120. {
        theme::quantity("performance.span.minutes", seconds / 60.)
    } else {
        theme::quantity("performance.span.seconds", seconds)
    }
}
/// Seconds as the hover readout shows them: tenths below ten.
fn ago(seconds: f64) -> String {
    if seconds < 10. {
        let tenths = (seconds * 10.).round() / 10.;
        if tenths.fract() == 0. {
            crate::regional::number!("{tenths:.0}")
        } else {
            crate::regional::number!("{tenths:.1}")
        }
    } else {
        format!("{}", seconds.round())
    }
}
#[derive(Clone)]
pub struct TimePlot {
    pub id: SharedString,
    pub series: Arc<Vec<Series>>,
    pub start: f64,
    pub end: f64,
    pub max: f64,
    pub min: f64,
    pub interactive: bool,
    /// Grid lines in the first series' color.
    pub grid: bool,
    pub fill: bool,
    pub(in crate::frontend) curve_fade: Option<(f32, f32)>,
    pub(in crate::frontend) background_separate: bool,
    /// The visible charts in the layer together cover a large device area.
    pub(in crate::frontend) large_chart_layer: bool,
    /// Many charts are active simultaneously (e.g. 32–256 logical CPU cores),
    /// so rasterize at native device scale instead of 2× supersampling.
    pub(in crate::frontend) dense_grid: bool,
    /// Smooth monotone curves; history charts join their points with straight lines.
    pub smooth: bool,
    /// Vertical lines at these times, in this colour, drawn into the curve's
    /// texture under the series: they move with a curve that glides by
    /// moving its texture (history's clock ticks).
    pub ticks: Option<(Arc<Vec<f64>>, Hsla)>,
    /// Stretches hatched and named in the texture over the ticks and under
    /// the series, for the same reason (history's gaps).
    pub(in crate::frontend) hatch: Option<Arc<Hatch>>,
    pub geometry_start: f64,
    pub measured_width: Rc<Cell<f32>>,
    pub live_clock: Option<Rc<RefCell<motion::Clock>>>,
    pub image_surface: Rc<RefCell<raster::Surface>>,
    /// Dash phase per series and sample time, so dashes keep their place as the curve scrolls.
    pub dash_phases: raster::DashPhases,
    /// A new top eases in: the top shown before, the target, and when the change began.
    pub rescale: Rc<Cell<Rescale>>,
    /// When the hover readout's text last read the curve, kept from sample to sample.
    pub readout: Rc<Cell<ReadoutClock>>,
    /// Captions drawn inside the frame, over the curve (set by the chart layer).
    pub(in crate::frontend) captions: Option<Rc<FrameCaptions>>,
    /// A texture that lands draws only the cached view the plot is drawn in
    /// (the history page's chart card), not the views around it: drawing
    /// the whole page for it held the page's entrance still.
    pub(in crate::frontend) redraw_alone: bool,
    /// The incoming curve has zero opacity. Start its raster in prepaint,
    /// but do not block the UI thread for an invisible first frame.
    pub(in crate::frontend) prewarming: bool,
    /// How long a window the texture is drawn for, from `geometry_start`,
    /// when it is not the one shown: a curve drawn once for a window and
    /// moved and scaled as the window shown eases to or from it (the history
    /// page's range switch). None draws the window shown.
    pub(in crate::frontend) raster_span: Option<f64>,
    /// How far each bend of a straight line is rounded, in pixels: the
    /// history page's steps; none elsewhere.
    pub(in crate::frontend) corner: f32,
    /// Pinned sample timestamp (Unix ms) drawn as a vertical cursor over the plot.
    pub(in crate::frontend) pinned_at: Option<f64>,
}
/// How often a hover readout's text follows a curve gliding under a resting
/// pointer, as the interface's text timer: its dots ride the curve on every
/// frame, while the text reads it ten times a second, and at once when a
/// sample arrives or the pointer moves.
const READOUT_EVERY: Duration = Duration::from_millis(100);
/// When a live chart's hover readout last read the curve, and for what.
#[derive(Clone, Copy, Default)]
pub(in crate::frontend) struct ReadoutClock {
    /// The pointer's x, the drawing's first time (a new one for every
    /// sample) and the chart mode the text was read for.
    key: Option<(u32, u64, motion::Mode)>,
    /// The window end the text was read at, and when.
    end: f64,
    read: Option<Instant>,
}
/// A chart's captions drawn inside its frame, over the curve and under the
/// readout in performance cards at most 640 px high, where the chart box
/// keeps only its frame.
pub(in crate::frontend) struct FrameCaptions {
    /// Name and top value, at the frame's top.
    top: (String, String),
    /// Time span and zero, at its bottom.
    bottom: (String, String),
    color: Hsla,
}
/// Where frame captions sit: the interface's 7 px from the chart box's sides,
/// 4 px from its top and 3 px from its bottom, less the frame's 1 px border
/// (the plot's bounds are inside it).
const CAPTION_INSET_X: f32 = 6.;
const CAPTION_INSET_TOP: f32 = 3.;
const CAPTION_INSET_BOTTOM: f32 = 2.;
impl FrameCaptions {
    /// The two caption rows, laid out across `bounds` (the plot's).
    fn rows(&self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) -> Vec<AnyElement> {
        let width = (bounds.size.width - px(2. * CAPTION_INSET_X)).max(px(0.));
        let family = cx.theme().font_family.clone();
        [(&self.top, true), (&self.bottom, false)]
            .into_iter()
            .map(|((left, right), top)| {
                // As the captions above and below a frame, at 11 instead of 12,
                // and as they, left to right over the time axis.
                let row = div()
                    .w(width)
                    .flex()
                    .justify_between()
                    .gap_3()
                    .font_family(family.clone())
                    .font_features(theme::tabular())
                    .text_size(theme::font(11.))
                    .line_height(relative(1.4))
                    .text_color(self.color)
                    .child(div().min_w_0().truncate().child(left.clone()))
                    .child(div().flex_shrink_0().child(right.clone()));
                let mut row = physical(row).into_any_element();
                let height = row
                    .layout_as_root(
                        size(AvailableSpace::Definite(width), AvailableSpace::MinContent),
                        window,
                        cx,
                    )
                    .height;
                let y = if top {
                    bounds.top() + px(CAPTION_INSET_TOP)
                } else {
                    bounds.bottom() - px(CAPTION_INSET_BOTTOM) - height
                };
                row.prepaint_at(point(bounds.left() + px(CAPTION_INSET_X), y), window, cx);
                row
            })
            .collect()
    }
}
pub(in crate::frontend) fn hash_of(value: impl std::hash::Hash) -> u64 {
    use std::hash::Hasher;
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}
fn content(series: &[Series]) -> u64 {
    // A layer shown or hidden leaves the chart the same chart.
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    let mut count = 0usize;
    for s in series.iter().filter(|s| !s.layer) {
        s.source.hash(&mut hasher);
        count += 1;
    }
    count.hash(&mut hasher);
    hasher.finish()
}
/// How long a chart takes to ease to a new range or composition.
const RESCALE: Duration = Duration::from_millis(420);
#[derive(Clone, Copy, Default)]
pub(in crate::frontend) struct Rescale {
    from: f64,
    to: f64,
    start: Option<Instant>,
}
impl Rescale {
    /// The top on screen at `now`: geometric, easing out, with an eased scale transition.
    fn at(&self, now: Instant) -> Option<f64> {
        let start = self.start?;
        let progress = now.saturating_duration_since(start).as_secs_f64() / RESCALE.as_secs_f64();
        if progress >= 1. || self.from <= 0. || self.to <= 0. || self.from == self.to {
            return None;
        }
        let eased = 1. - (1. - progress.max(0.)).powi(3);
        Some(self.from * (self.to / self.from).powf(eased))
    }
}
impl TimePlot {
    /// Identifies the data the chart shows: a texture drawn for other series,
    /// such as the previously selected device's, is never shown.
    pub(in crate::frontend) fn content(&self) -> u64 {
        content(&self.series)
    }
    /// How far a texture drawn for `max` stretches to the top on screen: the
    /// easing top while a rescale runs, else the chart's own (a texture still
    /// waiting for its redraw after a scale change).
    pub(in crate::frontend) fn rescale_factor(&self, max: f64, now: Instant) -> f32 {
        let shown = self.rescale.get().at(now).unwrap_or(self.max);
        Some((max / shown) as f32)
            .filter(|k| k.is_finite() && *k > 0.)
            .unwrap_or(1.)
    }
    /// Moves the curve this plot last painted, laid out at `bounds`, to the
    /// window ending at `end`, without drawing anything again: in a frame
    /// callback, while nothing else draws. False when it must be drawn
    /// instead (the window drew since, the texture is not painted yet, or it
    /// would leave its clip).
    pub(in crate::frontend) fn glide(
        &self,
        bounds: Bounds<Pixels>,
        end: f64,
        window: &mut Window,
    ) -> bool {
        self.image_surface
            .borrow()
            .translate(self, bounds, end, window)
    }
}
pub(super) struct ChartEntry {
    plot: Rc<RefCell<TimePlot>>,
    revision: ChartRevision,
    /// The desktop render that last built the chart; a chart that skipped one
    /// was off screen and appears afresh.
    shown: u64,
}
#[derive(Clone)]
pub(super) struct Placement {
    bounds: Bounds<Pixels>,
    mask: Bounds<Pixels>,
    plot: Rc<RefCell<TimePlot>>,
    slide: Option<DeviceSlide>,
    /// Captions the chart layer draws inside the frame.
    captions: Option<Rc<FrameCaptions>>,
    overlay: Option<Rc<Overlay>>,
    fade: Option<Rc<LayerFade>>,
    /// The live transforms the page draws the chart and its surroundings
    /// inside, outermost first (`shift::live`): the chart layer draws the
    /// curve inside the same ones, so that it moves, scales and fades with
    /// its frame in every frame.
    lives: Vec<Live>,
}
impl Placement {
    /// Whether the chart layer draws this chart other than at its laid-out place.
    fn transformed(&self) -> bool {
        self.slide.is_some() || !self.lives.is_empty() || self.fade.is_some()
    }
}

/// Two temporary curve textures share a plot's clock, scale and clip. Their
/// distinct plot IDs keep the combined texture out of both raster caches.
/// The next page render after the fade returns to the single ordinary plot.
struct LayerFade {
    opacity: Rc<Cell<f32>>,
    base_id: SharedString,
    layer_id: SharedString,
    base: Arc<Vec<Series>>,
    layer: Arc<Vec<Series>>,
    surface: Rc<RefCell<raster::Surface>>,
}

impl LayerFade {
    fn new(plot: &TimePlot, opacity: Rc<Cell<f32>>) -> Self {
        let (layer, base) = plot.series.iter().cloned().partition(|s| s.layer);
        Self {
            opacity,
            base_id: format!("{}-base", plot.id).into(),
            layer_id: format!("{}-layer", plot.id).into(),
            base: Arc::new(base),
            layer: Arc::new(layer),
            surface: Default::default(),
        }
    }

    fn curves(&self, mut base: TimePlot) -> Div {
        let mut layer = base.clone();
        base.id = self.base_id.clone();
        base.series = self.base.clone();
        layer.id = self.layer_id.clone();
        layer.series = self.layer.clone();
        layer.image_surface = self.surface.clone();
        layer.interactive = false;
        layer.captions = None;
        div().relative().size_full().child(base).child(
            div()
                .absolute()
                .inset_0()
                .opacity(self.opacity.get())
                .child(layer),
        )
    }
}

/// The plot's frame and local clip move with the device. Its scroll viewport stays put.
#[derive(Clone)]
pub(super) struct DeviceSlide {
    pub(super) offset: Point<Pixels>,
    pub(super) viewport: Rc<Cell<Bounds<Pixels>>>,
}
pub(super) type Placements = Rc<RefCell<HashMap<String, Placement>>>;

const DEVICE_PREVIEW: &str = "device-preview-";

/// The chart of device `id`'s row in the performance page's device list.
pub(in crate::frontend) fn device_preview(id: &str) -> String {
    format!("{DEVICE_PREVIEW}{id}")
}

/// Keeps of `charts` (by chart id) all but the previews of devices missing
/// from `present`.
fn retain_present_previews<V>(charts: &mut HashMap<String, V>, present: &HashSet<&str>) {
    charts.retain(|chart, _| {
        chart
            .strip_prefix(DEVICE_PREVIEW)
            .is_none_or(|device| present.contains(device))
    });
}

/// A live transform the page draws a chart inside (`shift::live`), and the
/// point it is anchored at: in window coordinates, written when the page
/// prepaints, so that the chart layer, which paints later, reads this
/// layout's (the page replays its paint while the transform changes).
#[derive(Clone)]
pub(super) struct Live {
    pub(super) transform: LiveTransform,
    pub(super) anchor: Rc<Cell<Point<Pixels>>>,
}

/// Paints `f` inside `lives` (outermost first), their anchors moved by
/// `translation`: drawn inside a move by the same amount, so that a point
/// lands where the page draws it (`live(p) + translation`).
fn with_lives(
    lives: &[Live],
    translation: Point<Pixels>,
    window: &mut Window,
    f: impl FnOnce(&mut Window),
) {
    match lives.split_first() {
        None => f(window),
        Some((live, rest)) => {
            window.with_live_transform(&live.transform, live.anchor.get() + translation, |window| {
                with_lives(rest, translation, window, f)
            })
        }
    }
}

// One animation entity owns all plot surfaces. Layout still belongs to Desktop;
// chart frames reuse its measured rectangles and never build a flex subtree.
pub(super) struct ChartLayer {
    placements: Placements,
    clock: Rc<RefCell<motion::Clock>>,
    active: Rc<RefCell<HashSet<String>>>,
    /// Where the entering page is drawn, from where it is laid out (`shift.rs`).
    shift: Rc<Cell<Point<Pixels>>>,
    pane: Rc<super::fade::PaneFade>,
    /// Animations of live transforms, stepped before each frame (`shift::LiveMotions`).
    motions: Rc<super::shift::LiveMotions>,
    last_end: f64,
    pixel_ends: HashMap<String, f64>,
    pixel_timer: Option<(Instant, Task<()>)>,
    last_balanced_at: Option<Instant>,
    composition: Option<WeakEntity<composition::Bar>>,
    pub(super) fast_frames: u64,
    pub(super) frozen_groups: HashSet<String>,
}
impl ChartLayer {
    pub(super) fn diagnostics(&self, window: &Window) -> Vec<Value> {
        let active = self.active.borrow();
        let placements = self.placements.borrow();
        let clock = self.clock.borrow();
        let now = clock.end(Instant::now());
        let mut plots = active.iter().filter_map(|id| {
            let placement = placements.get(id)?;
            let plot = placement.plot.borrow();
            let clip = placement.bounds.intersect(&placement.mask);
            let surface = plot.image_surface.borrow();
            Some(serde_json::json!({
                "chart":id,"transformed":placement.transformed(),"range":[plot.min,plot.max],
                "hovered":plot.interactive && clip.contains(&window.mouse_position()),
                "clip":[f32::from(clip.left()),f32::from(clip.top()),f32::from(clip.size.width),f32::from(clip.size.height)],
                "surface":surface.diagnostics(&plot, placement.bounds, plot_end(&plot, &clock, now))
            }))
        }).collect::<Vec<_>>();
        plots.sort_by(|a, b| a["chart"].as_str().cmp(&b["chart"].as_str()));
        plots
    }

    pub(super) fn new(
        placements: Placements,
        clock: Rc<RefCell<motion::Clock>>,
        active: Rc<RefCell<HashSet<String>>>,
        shift: Rc<Cell<Point<Pixels>>>,
        pane: Rc<super::fade::PaneFade>,
        motions: Rc<super::shift::LiveMotions>,
    ) -> Self {
        Self {
            pane,
            motions,
            placements,
            clock,
            active,
            shift,
            last_end: f64::NAN,
            pixel_ends: HashMap::new(),
            pixel_timer: None,
            last_balanced_at: None,
            composition: None,
            fast_frames: 0,
            frozen_groups: HashSet::new(),
        }
    }

    /// Time until the earliest active non-frozen chart reaches its next pixel
    /// step in `Mode::Pixel`, or `Duration::ZERO` when a step is already due.
    fn next_pixel_delay(&self, clock: &motion::Clock, now_instant: Instant) -> Option<Duration> {
        let now = clock.end(now_instant);
        let ceiling = clock.end(now_instant + Duration::from_secs(3600));
        let placements = self.placements.borrow();
        let mut min_ms = f64::INFINITY;
        for key in self.active.borrow().iter() {
            if self.frozen_groups.contains(chart_group(key)) {
                continue;
            }
            let Some(placement) = placements.get(key) else {
                continue;
            };
            let plot = placement.plot.borrow();
            let current = plot_end(&plot, clock, now);
            if self.pixel_ends.get(key.as_str()) != Some(&current) {
                return Some(Duration::ZERO);
            }
            let step = (plot.end - plot.start) / f64::from(plot.measured_width.get().max(1.));
            if !step.is_finite() || step <= 0. {
                return Some(Duration::ZERO);
            }
            let next = current + step;
            if next <= ceiling {
                min_ms = min_ms.min((next - now).max(0.));
            } else if now < ceiling {
                min_ms = min_ms.min((ceiling - now).max(0.));
            }
        }
        min_ms
            .is_finite()
            .then(|| Duration::from_secs_f64(min_ms / 1000.))
    }

    pub(super) fn advance(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let clock = self.clock.borrow();
        let now = clock.end(Instant::now());
        let changed = if clock.mode == motion::Mode::Pixel {
            let placements = self.placements.borrow();
            let active = self.active.borrow();
            let mut changed = false;
            for key in active.iter() {
                if self.frozen_groups.contains(chart_group(key)) {
                    continue;
                }
                let Some(placement) = placements.get(key) else {
                    continue;
                };
                let plot = placement.plot.borrow();
                let end = plot_end(&plot, &clock, now);
                if let Some(prev) = self.pixel_ends.get_mut(key.as_str()) {
                    if *prev != end {
                        *prev = end;
                        changed = true;
                    }
                } else {
                    self.pixel_ends.insert(key.clone(), end);
                    changed = true;
                }
            }
            if self.pixel_ends.len() > 64 {
                self.pixel_ends.retain(|k, _| active.contains(k));
            }
            changed
        } else {
            self.last_end != now
        };
        self.last_end = now;
        if changed {
            if let Some(bar) = &self.composition
                && !bar
                    .upgrade()
                    .is_some_and(|bar| bar.read(cx).advance(bar.entity_id(), window))
            {
                self.composition = None;
            }
            // Fast texture updates use layout coordinates. Repaint while the entire page moves.
            if self.shift.get() != Point::default() {
                cx.notify();
                return;
            }
            let placements = self.placements.borrow();
            let fast = self.active.borrow().iter().all(|key| {
                if self.frozen_groups.contains(chart_group(key)) {
                    return true;
                }
                let Some(placement) = placements.get(key) else {
                    return true;
                };
                // A surface update would place the curve at its laid-out
                // bounds, outside the live transforms it is drawn inside.
                if placement.transformed() {
                    return false;
                }
                let clip = placement.bounds.intersect(&placement.mask);
                if clip.is_empty() {
                    return true;
                }
                let plot = placement.plot.borrow();
                if plot.pinned_at.is_some()
                    || (plot.interactive && clip.contains(&window.mouse_position()))
                {
                    return false;
                }
                let end = plot_end(&plot, &clock, now);
                plot.image_surface
                    .borrow()
                    .translate(&plot, placement.bounds, end, window)
            });
            if fast {
                self.fast_frames = self.fast_frames.wrapping_add(1);
            } else {
                cx.notify();
            }
        }
    }
}
/// Paints text over a curve with grayscale antialiasing. Windows moves the
/// curves in compositor layers and keeps what stays put over them in a layer
/// of its own, with one alpha per pixel: that cannot hold the coverage per
/// colour channel of a subpixel glyph, which the window draws otherwise, on
/// Mica as on an opaque background, and one such glyph over the curves keeps
/// all of them out of the compositor. A glyph takes its mode when it is
/// painted.
fn layered_text<R>(cx: &mut App, paint: impl FnOnce(&mut App) -> R) -> R {
    let mode = cx.text_rendering_mode();
    if matches!(
        mode,
        TextRenderingMode::GrayscaleSoft | TextRenderingMode::GrayscaleHybrid
    ) {
        return paint(cx);
    }
    cx.set_text_rendering_mode(TextRenderingMode::Grayscale);
    let result = paint(cx);
    cx.set_text_rendering_mode(mode);
    result
}
/// `child` painted with [`layered_text`]: for text over the curves that the
/// chart layer does not paint itself. The hover readout is a deferred draw,
/// and its translucent box lets the curves through.
pub(in crate::frontend) fn layered(child: impl IntoElement) -> Layered {
    Layered(child.into_any_element())
}
pub(in crate::frontend) struct Layered(AnyElement);
impl Element for Layered {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.0.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.0.prepaint(window, cx);
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        layered_text(cx, |cx| self.0.paint(window, cx));
    }
}
fn chart_group(id: &str) -> &'static str {
    if id.starts_with("vital-") {
        "vitals"
    } else if id.starts_with("details-") {
        "details"
    } else {
        "other"
    }
}
/// A chart the layer prepainted this frame, ready to paint.
struct Drawn {
    element: AnyElement,
    clip: Bounds<Pixels>,
    /// The plot again, for its grid (painted before every curve).
    background: TimePlot,
    bounds: Bounds<Pixels>,
    alpha: f32,
    lives: Vec<Live>,
    translation: Point<Pixels>,
    overlay: Option<DrawnOverlay>,
}
/// A chart's overlay, prepainted in the box around the plot.
struct DrawnOverlay {
    element: AnyElement,
    clip: Bounds<Pixels>,
}
fn plot_end(plot: &TimePlot, clock: &motion::Clock, now: f64) -> f64 {
    if clock.mode == motion::Mode::Pixel {
        let step = (plot.end - plot.start) / f64::from(plot.measured_width.get().max(1.));
        plot.geometry_start + ((now - plot.geometry_start) / step).floor() * step
    } else {
        now
    }
}
impl Render for ChartLayer {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Every frame draws this layer: the live transforms take this frame's
        // values here, before the cached views that paint them replay.
        self.motions.tick(Instant::now(), cx);
        let motions = self.motions.clone();
        let placements = self.placements.clone();
        let clock = self.clock.clone();
        let active = self.active.clone();
        let page_shift = self.shift.clone();
        let pane = self.pane.clone();
        div().absolute().inset_0().child(
            canvas(
                move |bounds, window, cx| {
                    // A provisional layout can have a different plot size. Keep its
                    // raster out of the cache used by the first visible frame.
                    if window.is_layout_only() {
                        return Vec::new();
                    }
                    // A view may have started an animation in this frame.
                    if motions.active() {
                        window.request_animation_frame();
                    }
                    // Read the current offset after the cached desktop has rendered.
                    let shift = page_shift.get();
                    let pane_charts = pane.charts.borrow();
                    let placements = placements.borrow();
                    let clock = clock.borrow();
                    let now = clock.end(Instant::now());
                    let mut elements = Vec::new();
                    let active = active.borrow();
                    if clock.mode == motion::Mode::Off && !active.is_empty() {
                        window.mark_sample_only_charts();
                    }
                    let dense_grid = active.len() >= 32;
                    let large_chart_layer = cfg!(target_os = "windows") && {
                        let area: f32 = active
                            .iter()
                            .filter_map(|key| placements.get(key))
                            .map(|p| {
                                let visible = p.bounds.intersect(&p.mask).intersect(&bounds);
                                f32::from(visible.size.width).max(0.)
                                    * f32::from(visible.size.height).max(0.)
                            })
                            .sum();
                        area * window.scale_factor().powi(2) >= geometry::LARGE_PLOT_PIXELS
                    };
                    for key in active.iter() {
                        let Some(placement) = placements.get(key) else {
                            continue;
                        };
                        let (moved, mask) = if let Some(slide) = &placement.slide {
                            (
                                placement.bounds + slide.offset,
                                (placement.mask + slide.offset).intersect(&slide.viewport.get()),
                            )
                        } else {
                            (placement.bounds, placement.mask)
                        };
                        // Curves and their overlaid text fade with their own container.
                        let alpha = if pane_charts.contains(key) {
                            pane.opacity()
                        } else if let Some(overlay) = &placement.overlay {
                            overlay.opacity.get()
                        } else {
                            1.
                        };
                        let plot_bounds = moved + shift;
                        let mut clip = plot_bounds.intersect(&(mask + shift)).intersect(&bounds);
                        if let Some(overlay) = &placement.overlay {
                            let left = plot_bounds.left() - overlay.inset.left;
                            let width =
                                plot_bounds.size.width + overlay.inset.left + overlay.inset.right;
                            let hidden = (left + width * overlay.curve_fade.0).min(clip.right());
                            if hidden > clip.left() {
                                clip = Bounds::from_corners(
                                    point(hidden, clip.top()),
                                    clip.bottom_right(),
                                );
                            }
                        }
                        if clip.size.width <= px(0.) || clip.size.height <= px(0.) {
                            continue;
                        }
                        // The live transforms' anchors move with the chart, as
                        // the page draws them inside the same move.
                        let translation = plot_bounds.origin - placement.bounds.origin;
                        let mut plot = placement.plot.borrow().clone();
                        plot.captions = placement.captions.clone();
                        plot.curve_fade =
                            placement.overlay.as_ref().map(|overlay| overlay.curve_fade);
                        let span = plot.end - plot.start;
                        plot.end = plot_end(&plot, &clock, now);
                        plot.start = plot.end - span;
                        plot.background_separate = true;
                        // The overview strip is shallow even on a 4K desktop. Apply the
                        // grid's per-tile density threshold to its individual cards.
                        plot.large_chart_layer = large_chart_layer || placement.overlay.is_some();
                        plot.dense_grid = dense_grid;
                        let background = plot.clone();
                        let frame = div().size_full().opacity(alpha);
                        let mut element = match &placement.fade {
                            Some(fade) => frame.child(fade.curves(plot)),
                            None => frame.child(plot),
                        }
                        .into_any_element();
                        window.with_content_mask(Some(ContentMask { bounds: clip }), |window| {
                            element.layout_as_root(plot_bounds.size.into(), window, cx);
                            element.prepaint_at(plot_bounds.origin, window, cx);
                        });
                        let overlay = placement.overlay.as_ref().map(|overlay| {
                            let inset = overlay.inset;
                            let frame = Bounds::from_corners(
                                plot_bounds.origin - point(inset.left, inset.top),
                                plot_bounds.bottom_right() + point(inset.right, inset.bottom),
                            );
                            let clip = frame.intersect(&(mask + shift)).intersect(&bounds);
                            let mut element = div()
                                .size_full()
                                .opacity(alpha)
                                .child((overlay.build)())
                                .into_any_element();
                            window.with_content_mask(
                                Some(ContentMask { bounds: clip }),
                                |window| {
                                    element.layout_as_root(frame.size.into(), window, cx);
                                    element.prepaint_at(frame.origin, window, cx);
                                },
                            );
                            DrawnOverlay { element, clip }
                        });
                        elements.push(Drawn {
                            element,
                            clip,
                            background,
                            bounds: plot_bounds,
                            alpha,
                            lives: placement.lives.clone(),
                            translation,
                            overlay,
                        });
                    }
                    elements
                },
                |bounds, elements, window, cx| {
                    // Grids are static, even though their data moves.
                    // Paint every backdrop before the shared animated layer.
                    for drawn in &elements {
                        if !drawn.background.background_separate {
                            continue;
                        }
                        with_lives(&drawn.lives, drawn.translation, window, |window| {
                            window.with_content_mask(
                                Some(ContentMask { bounds: drawn.clip }),
                                |window| {
                                    drawn.background.paint_base(
                                        drawn.bounds,
                                        drawn.alpha,
                                        window,
                                        cx,
                                    )
                                },
                            )
                        });
                    }
                    let mut overlays = Vec::new();
                    // Only overlapping ink participates in GPUI's draw orders.
                    // A scrolling pane beside the charts must not change their
                    // shared order as rows enter or leave its viewport. A live
                    // transform can move a replayed plot beyond its layout clip.
                    let curve_bounds = elements
                        .iter()
                        .map(|drawn| {
                            if drawn.lives.is_empty() {
                                drawn.clip
                            } else {
                                bounds
                            }
                        })
                        .reduce(|area, clip| area.union(&clip));
                    let Some(curve_bounds) = curve_bounds else {
                        return;
                    };
                    window.paint_reserved_layer(curve_bounds, |window| {
                        for mut drawn in elements {
                            with_lives(&drawn.lives, drawn.translation, window, |window| {
                                window.with_content_mask(
                                    Some(ContentMask { bounds: drawn.clip }),
                                    |window| layered_text(cx, |cx| drawn.element.paint(window, cx)),
                                )
                            });
                            if let Some(overlay) = drawn.overlay {
                                overlays.push((overlay, drawn.lives, drawn.translation));
                            }
                        }
                    });
                    // Outside the curves' layer, so that they take a later
                    // draw order than the curves they cover. Windows composes
                    // the moving curves apart only while what stays put is
                    // drawn over all that moves under it.
                    for (mut overlay, lives, translation) in overlays {
                        with_lives(&lives, translation, window, |window| {
                            window.with_content_mask(
                                Some(ContentMask {
                                    bounds: overlay.clip,
                                }),
                                |window| layered_text(cx, |cx| overlay.element.paint(window, cx)),
                            )
                        });
                    }
                },
            )
            .size_full(),
        )
    }
}

#[derive(PartialEq)]
struct ChartRevision {
    sequence: u64,
    lines: Vec<Line>,
    scale: Option<Scale>,
    interval: u64,
    language: argus_core::i18n::Revision,
    mode: motion::Mode,
    paused: bool,
    interactive: bool,
    grid: bool,
    format: Option<MetricFormat>,
    network_bits: bool,
    byte_unit: ByteUnit,
    pinned_at: Option<u64>,
}
/// Grid lines and frames in the chart's own color.
const GRID_OPACITY: f32 = 0.13;
const FRAME_OPACITY: f32 = 0.45;
/// The top-right caption a scale implies.
fn scale_label(scale: Option<Scale>, max: f64) -> Option<String> {
    match scale? {
        Scale::Rate(rate) => Some(rate_ceiling_label(max, rate.bits())),
        Scale::Round { unit, .. } => Some(format!("{max} {unit}")),
        Scale::Fixed(_) => None,
    }
}
impl IntoElement for TimePlot {
    type Element = PlotElement<Self>;
    fn into_element(self) -> Self::Element {
        PlotElement::new(self)
    }
}
fn segments(points: &[(f64, Option<f64>)]) -> Vec<Vec<(f64, f64)>> {
    let mut runs = Vec::new();
    let mut run = Vec::new();
    for &(at, value) in points {
        if let Some(value) = value.filter(|v| v.is_finite()) {
            run.push((at, value));
        } else if !run.is_empty() {
            runs.push(std::mem::take(&mut run));
        }
    }
    if !run.is_empty() {
        runs.push(run);
    }
    runs
}
impl TimePlot {
    /// Grid lines, at `alpha` of their own opacity.
    fn paint_base(&self, bounds: Bounds<Pixels>, alpha: f32, window: &mut Window, cx: &mut App) {
        let width = f32::from(bounds.size.width);
        let height = f32::from(bounds.size.height);
        if self.grid {
            let color = self
                .series
                .first()
                .map(|s| s.color)
                .unwrap_or(cx.theme().border);
            for (count, vertical) in [
                (
                    theme::design()["layout"]["chartGridRows"].as_u64().unwrap(),
                    false,
                ),
                (
                    theme::design()["layout"]["chartGridColumns"]
                        .as_u64()
                        .unwrap(),
                    true,
                ),
            ] {
                // The frame already draws the four outside edges.
                for index in 1..count {
                    let fraction = index as f32 / count as f32;
                    let origin = if vertical {
                        point(bounds.left() + px(width * fraction), bounds.top())
                    } else {
                        point(bounds.left(), bounds.top() + px(height * fraction))
                    };
                    let size = if vertical {
                        size(px(1.), bounds.size.height)
                    } else {
                        size(bounds.size.width, px(1.))
                    };
                    window.paint_rule(
                        if vertical {
                            Axis::Vertical
                        } else {
                            Axis::Horizontal
                        },
                        Bounds::new(origin, size),
                        color.opacity(GRID_OPACITY * alpha),
                    );
                }
            }
        }
    }
}
impl Plot for TimePlot {
    fn prepaint(
        &mut self,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) -> Vec<AnyElement> {
        self.measured_width
            .set(f32::from(bounds.size.width) * window.scale_factor());
        raster::prepare(self, bounds, window, cx);
        // Laid out only when the chart layer draws in full; the frames that
        // just move the curve keep them as painted.
        match self.captions.clone() {
            Some(captions) => captions.rows(bounds, window, cx),
            None => vec![],
        }
    }
    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone().into())
    }
    fn interactive(&self) -> bool {
        self.interactive
    }
    fn paint(&mut self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        if !self.background_separate {
            self.paint_base(bounds, 1., window, cx);
        }
        raster::paint(self, bounds, window, cx);
        if let Some(at) = self.pinned_at {
            let (start, end, span) = self.live_window();
            if at >= start && at <= end && span > 0. {
                let ratio = ((at - start) / span).clamp(0., 1.) as f32;
                let x = bounds.left() + px(f32::from(bounds.size.width) * ratio);
                let accent = self
                    .series
                    .first()
                    .map(|s| s.color)
                    .unwrap_or_else(|| Palette::current(cx).accent);
                let band_w = px(10.);
                let band_left = (x - band_w / 2.).max(bounds.left());
                let band_right = (x + band_w / 2.).min(bounds.right());
                if band_right > band_left {
                    window.paint_quad(gpui_kit::gpui::fill(
                        Bounds::from_corners(
                            point(band_left, bounds.top()),
                            point(band_right, bounds.bottom()),
                        ),
                        accent.opacity(0.14),
                    ));
                }
                let line_x = x.clamp(bounds.left(), (bounds.right() - px(1.5)).max(bounds.left()));
                window.paint_rule(
                    Axis::Vertical,
                    Bounds::new(
                        point(line_x, bounds.top()),
                        size(px(1.5), bounds.size.height),
                    ),
                    accent.opacity(0.95),
                );
                if let Some(series) = self.series.first()
                    && let Some(value) = curve_at(&series.points, at)
                {
                    let surface = self.image_surface.borrow();
                    let y = match &surface.image {
                        Some(image) => image.curve_y(self, bounds, value),
                        None => bounds.top() + self.y_of(value, bounds),
                    };
                    let ring = Palette::current(cx).tip;
                    raster::paint_dot(window, point(x, y), accent, ring);
                }
            }
        }
    }
    fn tooltip_state(
        &self,
        position: Point<Pixels>,
        bounds: Bounds<Pixels>,
        _cx: &App,
    ) -> Option<TooltipState> {
        let (start, _, span) = self.live_window();
        let width = f32::from(bounds.size.width).max(1.);
        let at = start + (f32::from(position.x) / width) as f64 * span;
        let dots = self
            .series
            .iter()
            .filter_map(|s| {
                curve_at(&s.points, at).map(|v| point(position.x, self.y_of(v, bounds)))
            })
            .collect::<Vec<_>>();
        if dots.is_empty() {
            return None;
        }
        Some(TooltipState::new(
            f32::from(position.x).max(0.) as usize,
            point(position.x, position.y),
            dots,
        ))
    }
    fn tooltip(
        &self,
        _state: &TooltipState,
        cursor: Point<Pixels>,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        let (start, end, span) = self.live_window();
        let width = f32::from(bounds.size.width).max(1.);
        let x = cursor.x.clamp(px(0.), bounds.size.width);
        // The cursor line is laid out at `x`, snapped to a device pixel and a
        // device pixel or so wide (rounding as layout does); the curve is read
        // at its middle, where the dots sit.
        let scale = window.scale_factor();
        let device = |v: f32| (v - 0.5).ceil();
        let line = (device(f32::from(x) * scale) + device(scale).max(1.) / 2.) / scale;
        let at = start + (line / width) as f64 * span;
        let read = |at: f64| {
            self.series
                .iter()
                .filter_map(|s| curve_at(&s.points, at).map(|v| (s, v)))
                .collect::<Vec<_>>()
        };
        // The dots sit on the curve as drawn this frame; the text reads it on
        // the readout's own clock (see `readout_end`).
        let dots = read(at);
        let now = Instant::now();
        let mut end_read = self.readout_end(x, end, false, now);
        let mut rows = read(at + (end_read - end));
        if rows.is_empty() && end_read != end {
            // The curve under the cursor only just began: read it now.
            end_read = self.readout_end(x, end, true, now);
            rows = read(at);
        }
        if rows.is_empty() || dots.is_empty() {
            return None;
        }
        let (end, at) = (end_read, at + (end_read - end));
        // Age counted from now: a moving trace keeps its age at a fixed point.
        let reference = match &self.live_clock {
            Some(clock) if clock.borrow().mode != motion::Mode::Off => {
                let interval = span
                    / (motion::config()["chartSamples"]
                        .as_f64()
                        .expect("chart samples")
                        - 1.)
                        .max(1.);
                end + interval * motion::config()["chartLagIntervals"].as_f64().expect("lag")
                    + motion::config()["chartLagSlackMs"]
                        .as_f64()
                        .expect("lag slack")
            }
            _ => end,
        };
        let age = ago(((reference - at) / 1000.).max(0.));
        let theme = cx.theme();
        let ink = theme.foreground;
        let muted = theme.muted_foreground;
        let palette = Palette::current(cx);
        let flip = x > bounds.size.width / 2.;
        let mut tip = div()
            .absolute()
            .top(px(6.))
            .map(|d| {
                if flip {
                    d.right(bounds.size.width - x + px(10.))
                } else {
                    d.left(x + px(10.))
                }
            })
            .px(px(9.))
            .py(px(5.))
            .border_1()
            .border_color(palette.stroke_strong)
            .rounded(px(6.))
            .bg(palette.tip)
            .text_size(theme::font(12.))
            .whitespace_nowrap()
            .flex()
            .flex_col()
            .child(div().text_color(muted).child(if age == "0" {
                label("performance.chart.latest")
            } else {
                tr!("performance.chart.ago", seconds = age)
            }));
        // The dots follow the curve as this frame draws it: at the
        // height the texture places it (`ImageSurface::curve_y`, read in
        // paint, after the plot placed its texture), at fractional pixels.
        let plot = self.clone();
        let ring = palette.tip;
        let marks = dots
            .into_iter()
            .map(|(series, value)| (series.color, value))
            .collect::<Vec<_>>();
        let dots = canvas(
            |_, _, _| {},
            move |_, _, window, _| {
                let surface = plot.image_surface.borrow();
                for &(color, value) in &marks {
                    let y = match &surface.image {
                        Some(surface) => surface.curve_y(&plot, bounds, value),
                        None => bounds.top() + plot.y_of(value, bounds),
                    };
                    raster::paint_dot(window, point(bounds.left() + px(line), y), color, ring);
                }
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();
        for (series, value) in rows {
            tip = tip.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(swatch(series.color, series.dashed, px(12.)))
                    .child(div().text_color(ink).child(series.name.clone()))
                    .child(
                        div()
                            .ml_auto()
                            .pl(px(8.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(ink)
                            .child(series.format.value(value)),
                    ),
            );
        }
        let overlay = Tooltip::new(cursor, bounds.size)
            .appearance(false)
            .glide(false)
            .child(
                div()
                    .absolute()
                    .left(x)
                    .top_0()
                    .w(px(1.))
                    .h(bounds.size.height)
                    .bg(ink.opacity(0.3)),
            )
            .child(dots)
            .child(layered(tip));
        Some(physical(overlay).into_any_element())
    }
}
impl TimePlot {
    /// The window on screen in this frame: the chart layer moves a live
    /// chart's window to the scroll clock before drawing it, and its texture
    /// is placed by that same window, so the readout reads the curve where it
    /// is drawn (reading the clock again here could land on the next pixel
    /// step).
    fn live_window(&self) -> (f64, f64, f64) {
        let span = (self.end - self.start).max(1.);
        (self.end - span, self.end, span)
    }
    /// The window end the hover readout's text reads the curve at, for the
    /// pointer at `x` with the window ending at `end` this frame. While the
    /// curve glides (fluid and balanced) the text holds for `READOUT_EVERY`
    /// unless the pointer moves, a sample arrives or the mode changes.
    /// Pixel and off modes move the curve a pixel or a sample at a time, so the
    /// text follows each step, as there. `fresh` reads anew regardless.
    fn readout_end(&self, x: Pixels, end: f64, fresh: bool, now: Instant) -> f64 {
        let Some(clock) = &self.live_clock else {
            return end;
        };
        let mode = clock.borrow().mode;
        // The layer moves `start` and `end` on every frame; the drawing's
        // first time changes only with the data.
        let key = (f32::from(x).to_bits(), self.geometry_start.to_bits(), mode);
        let shown = self.readout.get();
        let held = !fresh
            && matches!(mode, motion::Mode::Fluid | motion::Mode::Balanced)
            && shown.key == Some(key)
            && shown
                .read
                .is_some_and(|read| now.saturating_duration_since(read) < READOUT_EVERY);
        if held {
            return shown.end;
        }
        self.readout.set(ReadoutClock {
            key: Some(key),
            end,
            read: Some(now),
        });
        end
    }
    /// The height a value is drawn at, as the raster lays it out.
    fn y_of(&self, value: f64, bounds: Bounds<Pixels>) -> Pixels {
        let height = f32::from(bounds.size.height);
        let stroke = f32::from(theme::dimension("chartStrokeWidth"));
        px(height
            - ((value - self.min) / (self.max - self.min).max(f64::EPSILON)) as f32
                * (height - stroke / 2.))
    }
}
/// A legend or readout swatch: a short line, dashed for a secondary series.
pub(in crate::frontend) fn swatch(color: Hsla, dashed: bool, width: Pixels) -> AnyElement {
    if !dashed {
        return div()
            .w(width)
            .h(px(2.))
            .bg(color)
            .flex_shrink_0()
            .into_any_element();
    }
    let dash = px(4.);
    let gap = px(3.);
    let count = ((f32::from(width) + f32::from(gap)) / f32::from(dash + gap)).ceil() as usize;
    div()
        .w(width)
        .h(px(2.))
        .flex()
        .gap(gap)
        .overflow_hidden()
        .flex_shrink_0()
        .children((0..count).map(|_| div().w(dash).h_full().flex_shrink_0().bg(color)))
        .into_any_element()
}
impl Desktop {
    /// Drops the device-list charts of devices the machine no longer has
    /// (`present`, listed or hidden): each removed drive, adapter or battery
    /// otherwise kept its chart state and placement for the rest of the
    /// session. A device that comes back builds its chart afresh.
    pub(in crate::frontend) fn forget_gone_previews<'a>(
        &self,
        present: impl IntoIterator<Item = &'a str>,
    ) {
        let present = present.into_iter().collect::<HashSet<_>>();
        let mut entries = self.charts.entries.borrow_mut();
        retain_present_previews(&mut entries, &present);
        let previews = entries
            .keys()
            .filter(|id| id.starts_with(DEVICE_PREVIEW))
            .count();
        self.charts.preview_count.set(previews);
        drop(entries);
        retain_present_previews(&mut self.charts.placements.borrow_mut(), &present);
    }

    /// Reclaim large grids when changing devices. The device list still
    /// needs its previews, including ones scrolled out of view.
    pub(in crate::frontend) fn prune_inactive_charts(&self) {
        let entries_len = self.charts.entries.borrow().len();
        let active = self.charts.active.borrow();
        let previews = self.charts.preview_count.get();
        if entries_len
            <= active
                .len()
                .saturating_add(previews)
                .saturating_add(16)
                .max(32)
        {
            return;
        }
        let keep = |id: &String| id.starts_with(DEVICE_PREVIEW) || active.contains(id);
        self.charts.entries.borrow_mut().retain(|id, _| keep(id));
        self.charts.placements.borrow_mut().retain(|id, _| keep(id));
    }

    /// The performance page has been gone for several frames. Drop its
    /// series, placements and device previews, preserving the charts of
    /// other regions (such as process details) that are still displayed.
    pub(in crate::frontend) fn release_inactive_charts(&self) {
        let active = self.charts.active.borrow();
        let mut entries = self.charts.entries.borrow_mut();
        entries.retain(|id, _| active.contains(id));
        self.charts.preview_count.set(
            entries
                .keys()
                .filter(|id| id.starts_with(DEVICE_PREVIEW))
                .count(),
        );
        let mut placements = self.charts.placements.borrow_mut();
        placements.retain(|id, _| active.contains(id));
        entries.shrink_to(16);
        placements.shrink_to(16);
    }

    /// How many series chart `id` draws, layers included (test control `inspectLayout`).
    pub(in crate::frontend) fn chart_series(&self, id: &str) -> Option<usize> {
        self.charts
            .entries
            .borrow()
            .get(id)
            .map(|entry| entry.plot.borrow().series.len())
    }
    pub(in crate::frontend) fn chart_bounds(&self, id: &str) -> Option<Bounds<Pixels>> {
        self.charts
            .placements
            .borrow()
            .get(id)
            .map(|placement| placement.bounds)
    }
    fn chart_frame(
        &self,
        plot_rc: Rc<RefCell<TimePlot>>,
        height: ChartHeight,
        look: &Look,
    ) -> AnyElement {
        let plot = plot_rc.borrow();
        let id = plot.id.to_string();
        let placements = self.charts.placements.clone();
        let placed_plot = plot_rc.clone();
        let slide = self.charts.slide.clone();
        let lives = self.charts.lives.borrow().clone();
        let overlay = look.overlay.clone();
        let fade = look
            .layer_opacity
            .as_ref()
            .map(|opacity| Rc::new(LayerFade::new(&plot, opacity.clone())));
        // The name and top above the frame, the span and zero below it; in a
        // short performance card, inside the frame (drawn by the chart layer).
        let captions = look.caption.as_ref().map(|caption| {
            let top = look.top.clone().unwrap_or_else(|| {
                look.format
                    .or_else(|| plot.series.first().map(|s| s.format))
                    .map(|format| format.value(plot.max))
                    .unwrap_or_default()
            });
            (
                (caption.clone(), top),
                (span_label(self.interval), "0".to_owned()),
            )
        });
        let (outside, inside) = match captions {
            Some(((left, right), bottom)) if self.charts.captions_inside.get() => {
                let left = match &look.pinned_label {
                    Some(badge) => format!("{left} · {badge}"),
                    None => left,
                };
                (
                    None,
                    Some(Rc::new(FrameCaptions {
                        top: (left, right),
                        bottom,
                        color: self.nav.palette.muted,
                    })),
                )
            }
            captions => (captions, None),
        };
        let click_id = id.clone();
        let move_id = id.clone();
        let back_id = format!("{id}-back-to-live");
        let placeholder = canvas(
            move |bounds, window, _| {
                placements.borrow_mut().insert(
                    id.clone(),
                    Placement {
                        bounds,
                        mask: window.content_mask().bounds,
                        plot: placed_plot.clone(),
                        slide: slide.clone(),
                        captions: inside.clone(),
                        overlay: overlay.clone(),
                        fade: fade.clone(),
                        lives: lives.clone(),
                    },
                );
            },
            |_, _, _, _| {},
        )
        .size_full();
        let color = plot
            .series
            .first()
            .map(|s| s.color)
            .unwrap_or(self.nav.palette.accent);
        let flexible = !matches!(height, ChartHeight::Fixed(_));
        let caption_row = |(left, right): (String, String)| {
            div()
                .flex()
                .flex_shrink_0()
                .justify_between()
                .gap_3()
                .my(px(2.))
                .text_size(theme::font(12.))
                .text_color(self.nav.palette.muted)
                .child(div().min_w_0().truncate().child(left))
                .child(div().flex_shrink_0().child(right))
        };
        let mut frame = div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .when(flexible, |d| d.flex_1())
            .when(!flexible, |d| d.flex_shrink_0());
        let (top, bottom) = outside.unzip();
        if let Some((left, right)) = top {
            // Its value at the end of the scale, over the bottom row's.
            let pinned_label = look.pinned_label.clone();
            let clear_pin = look.on_clear_pin.clone();
            let clear_pin_focus = look.clear_pin_focus.clone();
            let top_row = if pinned_label.is_some() || clear_pin.is_some() {
                let p = self.nav.palette;
                div()
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .my(px(2.))
                    .text_size(theme::font(12.))
                    .text_color(p.muted)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .min_w_0()
                            .child(div().min_w_0().truncate().child(left))
                            .when_some(pinned_label, |el, badge| {
                                el.child(
                                    div()
                                        .flex_shrink_0()
                                        .px(px(6.))
                                        .py(px(1.))
                                        .rounded(px(4.))
                                        .bg(color.opacity(0.14))
                                        .border_1()
                                        .border_color(color.opacity(0.4))
                                        .text_size(theme::font(11.))
                                        .text_color(p.ink)
                                        .font_features(theme::tabular())
                                        .child(badge),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .flex_shrink_0()
                            .when_some(clear_pin, |el, on_clear| {
                                let clear_text = label("performance.unitPanel.backToLive");
                                el.child(
                                    Button::new(SharedString::from(back_id))
                                        .when_some(clear_pin_focus, |b, focus| {
                                            b.track_focus(&focus)
                                        })
                                        .accessibility_label(clear_text.clone())
                                        .cursor_pointer()
                                        .px(px(6.))
                                        .py(px(1.))
                                        .rounded(px(4.))
                                        .border_1()
                                        .border_color(color.opacity(0.4))
                                        .text_size(theme::font(11.))
                                        .text_color(p.ink)
                                        .hover(move |s| s.bg(color.opacity(0.18)))
                                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                            cx.stop_propagation();
                                        })
                                        .on_click(move |_, window, cx| {
                                            on_clear(window, cx);
                                        })
                                        .child(clear_text),
                                )
                            })
                            .child(div().flex_shrink_0().child(right)),
                    )
            } else {
                caption_row((left, right))
            };
            frame = frame.child(physical(top_row));
        }
        let click_time = look.on_click_time.clone();
        let click_end = look.on_click_end.clone();
        let click_placements = self.charts.placements.clone();
        let move_placements = self.charts.placements.clone();
        let scrub_down = Rc::clone(&self.perf.chart_scrub_origin);
        let scrub_move = Rc::clone(&self.perf.chart_scrub_origin);
        let scrub_up = Rc::clone(&self.perf.chart_scrub_origin);
        let scrub_up_out = Rc::clone(&self.perf.chart_scrub_origin);
        let down_owner_id = click_id.clone();
        let move_owner_id = move_id.clone();
        let up_owner_id = click_id.clone();
        let up_out_owner_id = click_id.clone();
        let test_anchor = look.test_anchor.clone();
        let border_opacity = if look.selected { 0.85 } else { FRAME_OPACITY };
        frame = frame.child(
            div()
                .w_full()
                // An overlay is drawn over the box around the plot, which the
                // plot's own clip would cut off; the curve keeps to the plot.
                .when(look.overlay.is_none(), |d| d.overflow_hidden())
                .map(|d| match height {
                    ChartHeight::Fixed(height) => d.h(height),
                    ChartHeight::Fill => d.flex_1().min_h(
                        look.min_height
                            .unwrap_or(theme::dimension("chartMinHeight")),
                    ),
                })
                .map(|d| {
                    let inner = if look.frame {
                        div()
                            .relative()
                            .size_full()
                            .overflow_hidden()
                            .border_1()
                            .border_color(color.opacity(border_opacity))
                            .rounded(px(4.))
                            .child(placeholder)
                    } else {
                        div().relative().size_full().child(placeholder)
                    };
                    let inner = inner
                        .when(self.options.test, |el| {
                            el.when_some(test_anchor, |el, anchor| {
                                el.child(layout::anchor_probe(anchor, self.nav.anchors.clone()))
                            })
                        })
                        .when_some(click_time, |el, on_click| {
                            let on_move = on_click.clone();
                            let time_for = |placements: &Placements, id: &str, x: Pixels| {
                                let (bounds, plot_rc) = placements
                                    .borrow()
                                    .get(id)
                                    .map(|p| (p.bounds, p.plot.clone()))?;
                                let plot = plot_rc.borrow();
                                let span = (plot.end - plot.start).max(1.);
                                let end = match &plot.live_clock {
                                    Some(clock) => {
                                        let clock = clock.borrow();
                                        plot_end(&plot, &clock, clock.end(Instant::now()))
                                    }
                                    None => plot.end,
                                };
                                Some(click_time_at(x, bounds, end - span, end))
                            };
                            let time_for_move = time_for;
                            el.cursor(gpui_kit::gpui::CursorStyle::Crosshair)
                                .on_mouse_down(MouseButton::Left, move |event, window, cx| {
                                    let Some(at) =
                                        time_for(&click_placements, &click_id, event.position.x)
                                    else {
                                        return;
                                    };
                                    *scrub_down.borrow_mut() =
                                        Some((down_owner_id.clone(), event.position.x));
                                    cx.stop_propagation();
                                    on_click(at, false, window, cx);
                                })
                                .on_mouse_move(move |event: &MouseMoveEvent, window, cx| {
                                    let owned = scrub_move
                                        .borrow()
                                        .as_ref()
                                        .is_some_and(|(owner, _)| owner == &move_owner_id);
                                    if event.pressed_button != Some(MouseButton::Left) || !owned {
                                        return;
                                    }
                                    let Some(at) =
                                        time_for_move(&move_placements, &move_id, event.position.x)
                                    else {
                                        return;
                                    };
                                    cx.stop_propagation();
                                    on_move(at, true, window, cx);
                                })
                                .on_mouse_up(MouseButton::Left, move |event, window, cx| {
                                    let start_x = {
                                        let mut slot = scrub_up.borrow_mut();
                                        if slot
                                            .as_ref()
                                            .is_some_and(|(owner, _)| owner == &up_owner_id)
                                        {
                                            slot.take().map(|(_, x)| x)
                                        } else {
                                            None
                                        }
                                    };
                                    if let Some(start_x) = start_x
                                        && let Some(on_end) = &click_end
                                    {
                                        let was_click = (event.position.x - start_x).abs() < px(4.);
                                        on_end(was_click, window, cx);
                                    }
                                })
                                .on_mouse_up_out(MouseButton::Left, move |_, _, _| {
                                    let mut slot = scrub_up_out.borrow_mut();
                                    if slot
                                        .as_ref()
                                        .is_some_and(|(owner, _)| owner == &up_out_owner_id)
                                    {
                                        *slot = None;
                                    }
                                })
                        });
                    if look.frame {
                        // Put the opaque matte behind the antialiased border. The rectangular
                        // plot clip can include corner texels that a rounded fill leaves clear.
                        d.bg(self.nav.palette.chart_surface).child(inner)
                    } else {
                        d.child(inner)
                    }
                }),
        );
        if let Some(bottom) = bottom {
            // Under the time axis, which runs left to right in any interface.
            frame = frame.child(physical(caption_row(bottom)));
        }
        if !look.legend.is_empty() {
            frame = frame.child(
                self.legend_faded(
                    look.legend
                        .iter()
                        .map(|(name, dashed)| (name.clone(), color, *dashed))
                        .collect(),
                    look.legend_fade,
                ),
            );
        }
        drop(plot);
        frame.into_any_element()
    }
    /// Lines under a chart naming its series, each with its stroke.
    pub(in crate::frontend) fn legend(&self, entries: Vec<(String, Hsla, bool)>) -> AnyElement {
        self.legend_faded(entries, None)
    }
    /// A legend whose entry `fade.0` is drawn at opacity `fade.1`. The entry
    /// keeps its place, so the others do not move as it comes and goes.
    fn legend_faded(
        &self,
        entries: Vec<(String, Hsla, bool)>,
        fade: Option<(usize, f32)>,
    ) -> AnyElement {
        div()
            .flex()
            .flex_wrap()
            .flex_shrink_0()
            .gap_x_4()
            .mt(px(6.))
            .text_size(theme::font(12.))
            .text_color(self.nav.palette.muted)
            .children(
                entries
                    .into_iter()
                    .enumerate()
                    .map(|(index, (name, color, dashed))| {
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .when_some(
                                fade.filter(|(faded, _)| *faded == index),
                                |entry, (_, opacity)| entry.opacity(opacity),
                            )
                            .child(swatch(color, dashed, px(14.)))
                            .child(name)
                    }),
            )
            .into_any_element()
    }
    /// A live chart with the legacy shorthand: solid series, the first one's name and scale as captions.
    pub(in crate::frontend) fn chart(
        &self,
        id: &str,
        keys: &[(&str, Hsla)],
        maximum: Option<f64>,
        height: impl Into<ChartHeight>,
        interactive: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let height = height.into();
        let axes = interactive
            && match height {
                ChartHeight::Fill => true,
                ChartHeight::Fixed(height) => height >= theme::dimension("chartMinHeight"),
            };
        let lines = keys
            .iter()
            .map(|(key, color)| {
                Line::new(*key, *color).label(series_name(self.snapshot.as_deref(), key))
            })
            .collect::<Vec<_>>();
        let look = Look {
            caption: axes.then(|| {
                lines
                    .first()
                    .and_then(|line| line.label.clone())
                    .unwrap_or_default()
            }),
            frame: interactive,
            tooltip: interactive,
            ..Look::default()
        };
        self.chart_view(id, &lines, maximum.map(Scale::Fixed), height, look, cx)
    }
    /// A live chart of `lines` read from the timeline, scaled by `scale` (a round top when none).
    pub(in crate::frontend) fn chart_view(
        &self,
        id: &str,
        lines: &[Line],
        scale: Option<Scale>,
        height: impl Into<ChartHeight>,
        mut look: Look,
        _cx: &mut Context<Self>,
    ) -> AnyElement {
        let height = height.into();
        let bits = self.prefs.get::<String>("netUnit", "bytes".into()) == "bits";
        // Dashes break up at preview sizes: a compact chart's secondary series is
        // a fainter solid line without fill.
        let compacted;
        let lines = if look.caption.is_none() && lines.iter().any(|l| l.dashed) {
            compacted = lines
                .iter()
                .cloned()
                .map(|mut line| {
                    if line.dashed {
                        line.dashed = false;
                        line.fill = 0.;
                        line.color = line.color.opacity(COMPACT_SECONDARY);
                    }
                    line
                })
                .collect::<Vec<_>>();
            &compacted[..]
        } else {
            lines
        };
        let revision = ChartRevision {
            sequence: self.sequence,
            lines: lines.to_vec(),
            scale,
            interval: self.interval,
            language: argus_core::i18n::revision(),
            mode: self.charts.clock.borrow().mode,
            paused: self.paused || self.control_paused,
            interactive: look.tooltip,
            grid: look.frame,
            format: look.format,
            network_bits: bits,
            byte_unit: ByteUnit::current(),
            pinned_at: look.pinned_at.map(f64::to_bits),
        };
        self.charts.active.borrow_mut().insert(id.into());
        let render = self.nav.render_count.get();
        let mut entries = self.charts.entries.borrow_mut();
        // Built in the previous desktop render too: on screen without a break.
        let continuous = entries
            .get(id)
            .is_some_and(|entry| entry.shown.wrapping_add(1) >= render);
        if let Some(entry) = entries.get_mut(id) {
            entry.shown = render;
            if entry.revision == revision {
                let plot = entry.plot.clone();
                drop(entries);
                if look.top.is_none() {
                    look.top = scale_label(scale, plot.borrow().max);
                }
                return self.chart_frame(plot, height, &look);
            }
        }
        let end = self.snapshot.as_ref().map_or(0., |s| s.timestamp as f64);
        let span = self.interval as f64
            * (motion::config()["chartSamples"]
                .as_f64()
                .expect("chart samples")
                - 1.);
        let start = end - span;
        let series = lines
            .iter()
            .map(|line| {
                let key = line.key.as_str();
                let stable = self
                    .snapshot
                    .as_deref()
                    .and_then(|s| model::SeriesKey::from_path(s, key))
                    .or_else(|| model::SeriesKey::parse(key));
                let source = hash_of((&stable, line.factor.to_bits(), line.absolute));
                let mut points = stable
                    .as_ref()
                    .and_then(|stable| self.charts.timeline.points(stable))
                    .unwrap_or_default();
                if line.factor != 1. || line.absolute {
                    for (_, value) in &mut points {
                        *value =
                            value.map(|v| (if line.absolute { v.abs() } else { v }) * line.factor);
                    }
                }
                Series::new(
                    line.label.clone().unwrap_or_default(),
                    points,
                    line.color,
                    look.format.unwrap_or_else(|| {
                        if key.contains(".nics.") || key == "totals.network" {
                            MetricFormat::Network(bits)
                        } else {
                            series_format(key)
                        }
                    }),
                )
                .dashed(line.dashed)
                .fill(line.fill)
                .layer(line.layer)
                .source(source)
            })
            .collect::<Vec<_>>();
        let content = content(&series);
        let observed = series
            .iter()
            .flat_map(|s| s.points.iter().filter_map(|(_, v)| *v))
            .filter(|v| v.is_finite())
            .fold(0f64, f64::max);
        let max = match scale {
            Some(Scale::Fixed(max)) => max.max(f64::EPSILON),
            Some(Scale::Rate(rate)) => rate_ceiling(observed, rate),
            Some(Scale::Round { floor, .. }) => round_ceiling(observed.max(floor)),
            None => nice_max(observed),
        };
        let min = series
            .iter()
            .flat_map(|s| s.points.iter().filter_map(|p| p.1))
            .fold(0., f64::min);
        // The same series again without a break: a new top eases in. Anything
        // else (a first display, another device, a return to the page) starts
        // at its own top.
        let previous_max = entries
            .get(id)
            .filter(|entry| continuous && entry.plot.borrow().content() == content)
            .map(|entry| entry.plot.borrow().max);
        let rescale = entries
            .get(id)
            .map(|entry| entry.plot.borrow().rescale.clone())
            .unwrap_or_default();
        let readout = entries
            .get(id)
            .map(|entry| entry.plot.borrow().readout.clone())
            .unwrap_or_default();
        let now = Instant::now();
        let moving = self.charts.clock.borrow().mode != motion::Mode::Off
            && !(self.paused || self.control_paused);
        match previous_max {
            Some(previous) if previous != max && moving => {
                let shown = rescale.get().at(now).unwrap_or(previous);
                rescale.set(Rescale {
                    from: shown,
                    to: max,
                    start: Some(now),
                });
            }
            Some(previous) if previous == max => {}
            _ => rescale.set(Rescale {
                from: max,
                to: max,
                start: None,
            }),
        }
        let (width, image_surface, dash_phases) = entries
            .get(id)
            .map(|entry| {
                let plot = entry.plot.borrow();
                (
                    plot.measured_width.clone(),
                    plot.image_surface.clone(),
                    // Dash phases belong to the series they were measured on.
                    if plot.content() == content {
                        plot.dash_phases.clone()
                    } else {
                        Default::default()
                    },
                )
            })
            .unwrap_or_else(|| {
                (
                    Rc::new(Cell::new(1.)),
                    Default::default(),
                    Default::default(),
                )
            });
        let plot = TimePlot {
            id: id.to_owned().into(),
            series: Arc::new(series),
            start,
            end,
            max,
            min,
            interactive: look.tooltip,
            grid: look.frame,
            fill: true,
            curve_fade: None,
            background_separate: false,
            large_chart_layer: false,
            dense_grid: false,
            smooth: true,
            ticks: None,
            hatch: None,
            geometry_start: start,
            measured_width: width,
            live_clock: Some(self.charts.clock.clone()),
            image_surface,
            dash_phases,
            rescale,
            readout,
            captions: None,
            redraw_alone: false,
            prewarming: false,
            raster_span: None,
            corner: 0.,
            pinned_at: look.pinned_at,
        };
        let plot_rc = if let Some(entry) = entries.get_mut(id) {
            *entry.plot.borrow_mut() = plot;
            entry.revision = revision;
            entry.plot.clone()
        } else {
            let plot_rc = Rc::new(RefCell::new(plot));
            if id.starts_with(DEVICE_PREVIEW) {
                self.charts
                    .preview_count
                    .set(self.charts.preview_count.get().saturating_add(1));
            }
            entries.insert(
                id.into(),
                ChartEntry {
                    plot: plot_rc.clone(),
                    revision,
                    shown: render,
                },
            );
            plot_rc
        };
        drop(entries);
        if look.top.is_none() {
            look.top = scale_label(scale, max);
        }
        self.chart_frame(plot_rc, height, &look)
    }
    pub(in crate::frontend) fn apply_motion(&mut self, cx: &mut Context<Self>) {
        let system = crate::platform::system_motion();
        let motion = self
            .prefs
            .get::<Option<bool>>("motion.ui", None)
            .unwrap_or(system);
        cx.set_reduce_motion(!motion);
        self.nav.icon_motions.set_still(!motion);
        // Reduced motion scrolls without a glide: the wheel, page keys and
        // track clicks land in the next frame instead of following the spring.
        gpui_kit::gpui::smooth_scroll::set_curve(if motion {
            gpui_kit::gpui::smooth_scroll::WheelCurve::Spring
        } else {
            gpui_kit::gpui::smooth_scroll::WheelCurve::Immediate
        });
        // Native window transitions have their own choice, independent of the UI.
        crate::window_motion::set_enabled(
            self.host
                .get_window("main")
                .and_then(|window| window.hwnd().ok()),
            self.prefs
                .get::<Option<bool>>("motion.window", None)
                .unwrap_or(system),
        );
        let saved = self
            .prefs
            .get::<Option<String>>("motion.chartMode", None)
            .or_else(|| {
                (self.prefs.get::<Option<bool>>("motion.charts", None) == Some(false))
                    .then(|| "off".into())
            });
        self.charts.clock.borrow_mut().mode = motion::Mode::parse(
            saved
                .as_deref()
                .unwrap_or(if system { "fluid" } else { "off" }),
        );
        if self.options.fixture.is_some() && !self.fixture_samples {
            self.charts.clock.borrow_mut().set_paused(true);
        }
        if let Some(layer) = &self.charts.layer {
            layer.update(cx, |layer, _| {
                layer.pixel_timer = None;
                layer.last_balanced_at = None;
            });
        }
    }
    pub(in crate::frontend) fn schedule_chart_tick(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The history page's curves glide on a tick of their own.
        self.schedule_history_glide(window, cx);
        let active = matches!(self.nav.page, Page::Processes | Page::Performance)
            && (self.options.fixture.is_none() || self.fixture_samples)
            && self.host.get_window("main").is_some_and(|w| {
                w.is_visible().unwrap_or(false) && !w.is_minimized().unwrap_or(false)
            });
        if !active || !self.charts.clock.borrow().moving() || self.charts.active.borrow().is_empty()
        {
            if let Some(layer) = &self.charts.layer {
                layer.update(cx, |layer, _| layer.pixel_timer = None);
            }
            return;
        }
        if self.charts.tick_queued {
            return;
        }
        let mode = self.charts.clock.borrow().mode;
        let refresh = motion::frame_period(motion::Mode::Fluid, window.refresh_interval(cx));
        if mode == motion::Mode::Pixel
            && let Some(layer) = self.charts.layer.clone()
        {
            let now_instant = Instant::now();
            let delay = layer
                .read(cx)
                .next_pixel_delay(&self.charts.clock.borrow(), now_instant);
            match delay {
                None => {
                    layer.update(cx, |layer, _| layer.pixel_timer = None);
                    return;
                }
                Some(delay) if delay > refresh => {
                    let due = now_instant + delay;
                    if layer
                        .read(cx)
                        .pixel_timer
                        .as_ref()
                        .is_some_and(|(existing, _)| *existing <= due + Duration::from_millis(2))
                    {
                        return;
                    }
                    let task = cx.spawn_in(window, async move |this, cx| {
                        cx.background_executor().timer(delay).await;
                        let _ = this.update_in(cx, |this, window, cx| {
                            if let Some(layer) = &this.charts.layer {
                                layer.update(cx, |layer, _| layer.pixel_timer = None);
                            }
                            this.schedule_chart_tick(window, cx);
                        });
                    });
                    layer.update(cx, |layer, _| layer.pixel_timer = Some((due, task)));
                    return;
                }
                Some(_) => {
                    layer.update(cx, |layer, _| layer.pixel_timer = None);
                }
            }
        } else if let Some(layer) = &self.charts.layer {
            layer.update(cx, |layer, _| layer.pixel_timer = None);
        }

        let every = (motion::frame_period(mode, Some(refresh)).as_secs_f64()
            / refresh.as_secs_f64())
        .round()
        .clamp(1., 16.) as u8;
        let vblanks = if every > 1 {
            self.charts
                .layer
                .as_ref()
                .and_then(|layer| layer.read(cx).last_balanced_at)
                .map_or(1, |last| {
                    let target = refresh * u32::from(every);
                    let remaining = target.saturating_sub(last.elapsed());
                    ((remaining.as_secs_f64() / refresh.as_secs_f64())
                        .round()
                        .clamp(1., f64::from(every))) as u8
                })
        } else {
            1
        };
        self.charts.tick_queued = true;
        let owner = cx.entity().downgrade();
        window.on_next_frame_after_vblanks(vblanks, move |window, cx| {
            let _ = owner.update(cx, |this, cx| {
                this.charts.tick_queued = false;
                this.charts.frame = this.charts.frame.wrapping_add(1);
                let mode = this.charts.clock.borrow().mode;
                let refresh =
                    motion::frame_period(motion::Mode::Fluid, window.refresh_interval(cx));
                let every = (motion::frame_period(mode, Some(refresh)).as_secs_f64()
                    / refresh.as_secs_f64())
                .round()
                .clamp(1., 16.) as u32;
                let due = if every > 1 {
                    let now = Instant::now();
                    this.charts
                        .layer
                        .as_ref()
                        .and_then(|layer| layer.read(cx).last_balanced_at)
                        .is_none_or(|last| {
                            now.saturating_duration_since(last) + refresh / 2 >= refresh * every
                        })
                } else {
                    true
                };
                if due {
                    if every > 1
                        && let Some(layer) = &this.charts.layer
                    {
                        let now = Instant::now();
                        layer.update(cx, |layer, _| layer.last_balanced_at = Some(now));
                    }
                    this.animate_charts(window, cx);
                }
                this.schedule_chart_tick(window, cx);
            });
        });
    }
    fn animate_charts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.charts.clock.borrow().moving() {
            return;
        }
        if let Some(layer) = &self.charts.layer {
            layer.update(cx, |layer, cx| layer.advance(window, cx));
        }
    }
}

/// The value the drawn curve passes through at `at`: the same monotone cubic the
/// raster strokes, so a readout's dot sits on the line. Unknown samples stay gaps.
fn curve_at(points: &[(f64, Option<f64>)], at: f64) -> Option<f64> {
    let known = |index: usize| {
        points
            .get(index)
            .and_then(|p| p.1.filter(|v| v.is_finite()).map(|v| (p.0, v)))
    };
    let right = points.partition_point(|p| p.0 < at);
    if right == 0 || right >= points.len() {
        return known(right).filter(|p| p.0 == at).map(|p| p.1);
    }
    let (before, after) = (known(right - 1)?, known(right)?);
    // Tangents depend only on neighbouring slopes, so four points reproduce the run's.
    let middle = Slope::between(before, after);
    let left = right
        .checked_sub(2)
        .and_then(known)
        .map_or(middle.value, |p| Slope::between(p, before).tangent(middle));
    let right = known(right + 1).map_or(middle.value, |p| middle.tangent(Slope::between(after, p)));
    let span = middle.span;
    let t = ((at - before.0) / span).clamp(0., 1.);
    let (t2, t3) = (t * t, t * t * t);
    Some(
        (2. * t3 - 3. * t2 + 1.) * before.1
            + (t3 - 2. * t2 + t) * span * left
            + (-2. * t3 + 3. * t2) * after.1
            + (t3 - t2) * span * right,
    )
}

#[derive(Clone, Copy)]
struct Slope {
    span: f64,
    value: f64,
}

impl Slope {
    fn between(a: (f64, f64), b: (f64, f64)) -> Self {
        let span = (b.0 - a.0).max(f64::EPSILON);
        Self {
            span,
            value: (b.1 - a.1) / span,
        }
    }

    fn tangent(self, next: Self) -> f64 {
        if self.value * next.value > 0. {
            let left = 2. * next.span + self.span;
            let right = next.span + 2. * self.span;
            (left + right) / (left / self.value + right / next.value)
        } else {
            0.
        }
    }
}

/// Both Hermite tangents per segment. The next slope suffices to finish
/// the current segment, including on a long, unevenly sampled curve.
fn curve_tangents(points: &[(f64, f64)]) -> impl Iterator<Item = (f64, f64)> {
    let mut slopes = points
        .windows(2)
        .map(|p| Slope::between(p[0], p[1]))
        .peekable();
    let mut previous = None;
    std::iter::from_fn(move || {
        let slope = slopes.next()?;
        let left = previous.unwrap_or(slope.value);
        let right = slopes
            .peek()
            .map_or(slope.value, |&next| slope.tangent(next));
        previous = Some(right);
        Some((left, right))
    })
}

#[cfg(test)]
fn smooth_run(points: &[(f64, f64)]) -> Vec<(f64, f64)> {
    if points.len() < 2 {
        return points.to_vec();
    }
    let spans = points
        .windows(2)
        .map(|pair| pair[1].0 - pair[0].0)
        .collect::<Vec<_>>();
    let subdivisions = 12;
    let mut geometry = Vec::with_capacity((points.len() - 1) * subdivisions + 1);
    for (index, (left, right)) in curve_tangents(points).enumerate() {
        let (x, y) = points[index];
        let (end_x, end_y) = points[index + 1];
        for step in 0..subdivisions {
            let t = step as f64 / subdivisions as f64;
            let t2 = t * t;
            let t3 = t2 * t;
            let value = (2. * t3 - 3. * t2 + 1.) * y
                + (t3 - 2. * t2 + t) * spans[index] * left
                + (-2. * t3 + 3. * t2) * end_y
                + (t3 - t2) * spans[index] * right;
            geometry.push((x + (end_x - x) * t, value.clamp(y.min(end_y), y.max(end_y))));
        }
    }
    geometry.push(*points.last().unwrap());
    geometry
}

pub(super) fn series_format(key: &str) -> MetricFormat {
    if key.starts_with("hardware.power.") || key.ends_with("Watts") {
        return MetricFormat::Unit("W", 1);
    }
    if key.ends_with("Celsius") {
        return MetricFormat::Unit("°C", 1);
    }
    let field = key.rsplit('.').next().unwrap_or(key);
    if key.contains(".engines.")
        || key.contains(".cores.")
        || matches!(
            field,
            "cpu" | "cpuKernel" | "util" | "percent" | "active" | "battery" | "gpu" | "npu"
        )
    {
        MetricFormat::Percent
    } else if matches!(field, "mem" | "memUsed" | "dedicatedUsed" | "sharedUsed") {
        MetricFormat::Memory
    } else if matches!(
        field,
        "rx" | "tx" | "read" | "write" | "disk" | "network" | "net"
    ) {
        MetricFormat::Rate
    } else {
        MetricFormat::Count
    }
}
fn series_name(snapshot: Option<&argus_core::Snapshot>, key: &str) -> String {
    let field = key.rsplit('.').next().unwrap_or(key);
    let name = match field {
        "packageCelsius" => "common.resource.temperature",
        "packageWatts" | "package" => "performance.cpu.packagePower",
        "cores" if key.starts_with("hardware.power.") => "performance.cpu.corePower",
        "cpu" => "common.resource.cpu",
        "cpuKernel" => "performance.cpu.kernel",
        "mem" | "memUsed" => "common.resource.memory",
        "disk" => "common.resource.disk",
        "net" | "network" => "common.resource.network",
        "npu" => "common.resource.npu",
        "util" if key.contains(".npus.") => "common.resource.npu",
        "gpu" | "util" => "common.resource.gpu",
        "rx" => "performance.network.receive",
        "tx" => "performance.network.send",
        "read" => "performance.disk.read",
        "write" => "performance.disk.write",
        "active" => "performance.disk.activeTime",
        "percent" | "battery" => "performance.battery.level",
        "dedicatedUsed" => "performance.gpu.dedicatedMemory",
        "sharedUsed" => "performance.gpu.sharedMemory",
        _ => "",
    };
    if !name.is_empty() {
        return label(name);
    }
    let parts = key.split('.').collect::<Vec<_>>();
    if key.starts_with("system.cores.") {
        return tr!("performance.cpu.coreName", index = field);
    }
    if parts.len() == 5
        && parts[1] == "gpus"
        && parts[3] == "engines"
        && let (Ok(gpu), Ok(engine)) = (parts[2].parse::<usize>(), parts[4].parse::<usize>())
    {
        return snapshot
            .and_then(|s| s.hardware.gpus.get(gpu))
            .and_then(|g| g.info.engines.get(engine))
            .map(String::as_str)
            .unwrap_or_default()
            .into();
    }
    label("common.resource.cpu")
}
pub(in crate::frontend) fn nice_max(value: f64) -> f64 {
    if value <= 0. {
        return 1.;
    }
    let unit = 10f64.powf(value.log10().floor());
    (value / unit).ceil() * unit
}
#[cfg(test)]
mod tests {
    use super::{
        MetricFormat, READOUT_EVERY, Series, TimePlot, device_preview, nice_max,
        retain_present_previews, segments, smooth_run,
    };
    use crate::frontend::motion;
    use gpui_kit::gpui::{px, rgb};
    use std::{
        cell::{Cell, RefCell},
        collections::{HashMap, HashSet},
        rc::Rc,
        time::{Duration, Instant},
    };
    fn live_plot(clock: Rc<RefCell<motion::Clock>>) -> TimePlot {
        TimePlot {
            id: "readout-test".into(),
            series: vec![Series::new(
                String::new(),
                vec![(0., Some(30.)), (1000., Some(60.))],
                rgb(0x28b8e0).into(),
                MetricFormat::Percent,
            )]
            .into(),
            start: 0.,
            end: 1000.,
            max: 100.,
            min: 0.,
            interactive: true,
            grid: false,
            fill: false,
            curve_fade: None,
            background_separate: false,
            large_chart_layer: false,
            dense_grid: false,
            smooth: true,
            ticks: None,
            hatch: None,
            geometry_start: 0.,
            measured_width: Rc::new(Cell::new(100.)),
            live_clock: Some(clock),
            image_surface: Default::default(),
            dash_phases: Default::default(),
            rescale: Default::default(),
            readout: Default::default(),
            captions: None,
            redraw_alone: false,
            prewarming: false,
            raster_span: None,
            corner: 0.,
            pinned_at: None,
        }
    }
    #[test]
    fn click_time_maps_pointer_x_and_clamps_bounds() {
        use super::click_time_at;
        use gpui_kit::gpui::{Bounds, point, size};
        let bounds = Bounds::new(point(px(100.), px(20.)), size(px(200.), px(100.)));
        assert_eq!(click_time_at(px(50.), bounds, 1_000., 61_000.), 1_000.);
        assert_eq!(click_time_at(px(100.), bounds, 1_000., 61_000.), 1_000.);
        assert_eq!(click_time_at(px(200.), bounds, 1_000., 61_000.), 31_000.);
        assert_eq!(click_time_at(px(300.), bounds, 1_000., 61_000.), 61_000.);
        assert_eq!(click_time_at(px(450.), bounds, 1_000., 61_000.), 61_000.);
        // Zero-width chart safely returns window end.
        let empty = Bounds::new(point(px(0.), px(0.)), size(px(0.), px(100.)));
        assert_eq!(click_time_at(px(10.), empty, 1_000., 61_000.), 61_000.);
    }
    #[test]
    fn readout_text_reads_a_gliding_curve_ten_times_a_second() {
        let clock = Rc::new(RefCell::new(motion::Clock::new(motion::Mode::Fluid)));
        let mut plot = live_plot(clock.clone());
        let start = Instant::now();
        let after = |ms| start + Duration::from_millis(ms);
        assert_eq!(plot.readout_end(px(40.), 1000., false, start), 1000.);
        // The next frames: the text still reads where it did.
        assert_eq!(plot.readout_end(px(40.), 1006., false, after(6)), 1000.);
        assert_eq!(plot.readout_end(px(40.), 1099., false, after(99)), 1000.);
        // The pointer moves, or a sample arrives: it reads at once.
        assert_eq!(plot.readout_end(px(41.), 1012., false, after(12)), 1012.);
        plot.geometry_start += 1000.;
        assert_eq!(plot.readout_end(px(41.), 1018., false, after(18)), 1018.);
        assert_eq!(plot.readout_end(px(41.), 1024., true, after(24)), 1024.);
        let next = start + Duration::from_millis(24) + READOUT_EVERY;
        assert_eq!(plot.readout_end(px(41.), 1130., false, next), 1130.);
        // A curve moving a pixel (or a sample) at a time is read at each step.
        clock.borrow_mut().mode = motion::Mode::Pixel;
        assert_eq!(plot.readout_end(px(41.), 1131., false, next), 1131.);
        assert_eq!(plot.readout_end(px(41.), 1132., false, next), 1132.);
    }
    #[test]
    fn smoothing_preserves_peaks_and_uneven_sample_times() {
        let points = [
            (0., 0.),
            (3., 15.),
            (10., 100.),
            (37., 20.),
            (40., 20.),
            (100., 80.),
        ];
        let readings = points.map(|(at, value)| (at, Some(value)));
        let curve = smooth_run(&points);
        for point in points {
            assert!(curve.contains(&point));
        }
        for (at, value) in curve {
            assert!((super::curve_at(&readings, at).unwrap() - value).abs() < 1e-8);
            let right = points.partition_point(|p| p.0 < at).min(points.len() - 1);
            let left = right.saturating_sub(1);
            assert!(value >= points[left].1.min(points[right].1) - 1e-8);
            assert!(value <= points[left].1.max(points[right].1) + 1e-8);
        }
    }
    #[test]
    pub(in crate::frontend) fn unavailable_readings_split_the_line() {
        let runs = segments(&[(1., Some(2.)), (2., None), (3., Some(4.))]);
        assert_eq!(runs.len(), 2);
        assert_eq!(runs[0].len(), 1);
        assert_eq!(runs[1].len(), 1);
    }
    #[test]
    fn previews_of_devices_gone_from_the_machine_leave_the_chart_maps() {
        // Network adapters come and go, each under an id of its own (its
        // LUID). After every pass of the device list the maps hold the
        // other charts and the previews of the devices present, no more.
        let mut charts = HashMap::<String, Rc<()>>::new();
        let others = ["cpu-overall-plot", "cpu-0", "vital-network", "details-cpu"];
        for id in others {
            charts.insert(id.into(), Rc::default());
        }
        let disk = Rc::new(());
        charts.insert(device_preview("disk:0"), disk.clone());
        for luid in 0..32 {
            let nic = format!("nic:{luid}");
            let present = ["cpu", "memory", "disk:0", nic.as_str()];
            retain_present_previews(&mut charts, &present.into_iter().collect::<HashSet<_>>());
            for device in present {
                charts.entry(device_preview(device)).or_default();
            }
            assert_eq!(charts.len(), others.len() + present.len(), "after {nic}");
        }
        // A device still present keeps its own state; one plugged in again
        // starts afresh.
        assert!(Rc::ptr_eq(&charts[&device_preview("disk:0")], &disk));
        assert!(!charts.contains_key(&device_preview("nic:0")));
    }
    #[test]
    pub(in crate::frontend) fn scale_never_clips_the_observed_peak() {
        for peak in [0., 0.2, 4., 11., 999., 1025.] {
            assert!(nice_max(peak) >= peak);
        }
    }
}
