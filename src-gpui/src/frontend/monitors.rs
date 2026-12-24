//! The monitors outside the main window, fed by the desktop's samples: the
//! desktop monitor, a small window of live readings drawn here (its window
//! as the system sees it is `shell::desk`), and the taskbar monitor, whose
//! readings the shell draws on the taskbar (`shell::taskbar`). Each shows
//! the readings its settings name, in their order: a metric of the
//! default device, or of one GPU, disk or network adapter of several.
use super::pages::components::{TASKBAR_STYLES, TaskbarChoice};
use super::*;
use crate::native_runtime::{Fixed, Stretch};
use crate::settings::{
    DeskLayout, DeskStyle, DesktopMonitor, Metric, Reading, TaskbarStyle, ValueFormat, taskbar_name,
};
use argus_view_logic::desk_blocks::{Block, blocks, dragged_columns, dragged_width};
use argus_view_logic::units::ByteUnit;
use argus_view_logic::value_format::PRESETS;
use desk::{Curve, Drawn, Inks, Shown};
use std::collections::BTreeSet;

mod desk;

pub(in crate::frontend) use argus_view_logic::heat::{Heat, Level};
pub(in crate::frontend) use argus_view_logic::monitor_projection::*;

/// The colour of a metric's bar: its device's.
pub(in crate::frontend) fn metric_color(metric: Metric, p: Palette) -> Hsla {
    match metric {
        Metric::Cpu | Metric::CpuTemperature | Metric::CpuClock | Metric::CpuPower => p.cpu,
        Metric::Memory | Metric::MemoryUsed | Metric::MemoryTemperature => p.memory,
        Metric::Gpu
        | Metric::GpuTemperature
        | Metric::GpuHotspot
        | Metric::GpuMemoryTemperature
        | Metric::GpuMemory
        | Metric::GpuClock
        | Metric::GpuPower
        | Metric::GpuFan => p.gpu,
        Metric::Disk | Metric::DiskActive | Metric::DiskTemperature => p.io,
        Metric::Network => p.network,
        Metric::Battery | Metric::BatteryPower => p.battery,
        Metric::BoardFan | Metric::Uptime => p.muted,
    }
}

/// The desktop monitor's window, once made.
#[derive(Clone)]
pub(in crate::frontend) struct Open {
    window: AnyWindowHandle,
    view: Entity<DeskMonitor>,
}

/// What the taskbar monitor's panel shows (`tray::Kind::Monitor`).
#[derive(Clone, Default)]
pub(in crate::frontend) struct TaskbarPanel {
    /// The chosen style, as saved.
    pub style: String,
    /// The monitor's look in each style (`TASKBAR_STYLES`), where it could
    /// be drawn.
    pub previews: Vec<Option<Arc<RenderImage>>>,
    /// The taskbar's colour, under the previews.
    pub ground: Hsla,
    /// The display scale the previews were drawn at.
    pub scale: f32,
    pub kinds: Vec<super::pages::components::PanelKind>,
    /// The displays to choose from (key, name), the primary one first; none
    /// with one display and none chosen elsewhere.
    pub displays: Vec<(String, String)>,
    /// The display chosen, by its key; empty for the primary one.
    pub display: String,
}

impl PartialEq for TaskbarPanel {
    fn eq(&self, other: &Self) -> bool {
        self.style == other.style
            && self.ground == other.ground
            && self.scale == other.scale
            && self.kinds == other.kinds
            && self.displays == other.displays
            && self.display == other.display
            && self.previews.len() == other.previews.len()
            && self
                .previews
                .iter()
                .zip(&other.previews)
                .all(|(a, b)| match (a, b) {
                    (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                    (None, None) => true,
                    _ => false,
                })
    }
}

/// One of the two monitors: which of them readings are chosen or arranged
/// for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::frontend) enum Monitor {
    Desktop,
    Taskbar,
}

/// A change to the monitors' settings: one monitor's, or the limits that
/// colour their readings.
#[derive(Clone)]
pub(in crate::frontend) enum MonitorPatch {
    Desktop(crate::settings::DesktopMonitorPatch),
    Taskbar(crate::settings::TaskbarMonitorPatch),
    Thresholds(crate::settings::ThresholdsPatch),
}

impl MonitorPatch {
    /// Changes the settings held as the host will have changed them once the
    /// patch is saved.
    pub(in crate::frontend) fn apply_to_held(&self, settings: &mut crate::settings::Settings) {
        match self {
            Self::Desktop(patch) => patch.clone().apply(&mut settings.desktop_monitor),
            Self::Taskbar(patch) => patch.clone().apply(&mut settings.taskbar_monitor),
            Self::Thresholds(patch) => patch.clone().apply(&mut settings.thresholds),
        }
    }

    pub(in crate::frontend) fn into_command(self) -> crate::app_command::AppCommand {
        match self {
            Self::Desktop(patch) => crate::app_command::AppCommand::SetDesktopMonitor(patch),
            Self::Taskbar(patch) => crate::app_command::AppCommand::SetTaskbarMonitor(patch),
            Self::Thresholds(patch) => crate::app_command::AppCommand::SetThresholds(patch),
        }
    }
}

#[derive(Default)]
pub(in crate::frontend) struct QueuedMonitorChanges {
    pub(in crate::frontend) desktop: Option<crate::settings::DesktopMonitorPatch>,
    pub(in crate::frontend) taskbar: Option<crate::settings::TaskbarMonitorPatch>,
    pub(in crate::frontend) thresholds: Option<crate::settings::ThresholdsPatch>,
}

impl QueuedMonitorChanges {
    fn is_empty(&self) -> bool {
        self.desktop.is_none() && self.taskbar.is_none() && self.thresholds.is_none()
    }

    fn take_next(&mut self) -> Option<MonitorPatch> {
        self.desktop
            .take()
            .map(MonitorPatch::Desktop)
            .or_else(|| self.taskbar.take().map(MonitorPatch::Taskbar))
            .or_else(|| self.thresholds.take().map(MonitorPatch::Thresholds))
    }

    fn push(&mut self, patch: MonitorPatch) {
        match patch {
            MonitorPatch::Desktop(next) => match &mut self.desktop {
                Some(existing) => existing.merge(next),
                None => self.desktop = Some(next),
            },
            MonitorPatch::Taskbar(next) => match &mut self.taskbar {
                Some(existing) => existing.merge(next),
                None => self.taskbar = Some(next),
            },
            MonitorPatch::Thresholds(next) => match &mut self.thresholds {
                Some(existing) => existing.merge(next),
                None => self.thresholds = Some(next),
            },
        }
    }
}

/// What the components page shows of the taskbar monitor: its look in each
/// style and in each format on offer, and the taskbar's colour under them.
pub(in crate::frontend) struct PagePreviews {
    pub styles: Vec<Option<Arc<RenderImage>>>,
    pub formats: Vec<Option<Arc<RenderImage>>>,
    pub ground: Hsla,
}

#[derive(Default)]
pub(in crate::frontend) struct Monitors {
    desk: Option<Open>,
    /// The desktop monitor's window is being made: GPUI opens windows from a
    /// task. Settings changed meanwhile apply once it is there.
    desk_opening: bool,
    /// A sample came in: the desktop monitor opened as its saved settings
    /// say (`Desktop::refresh_monitors`). Only changes to them open or
    /// close it otherwise.
    sampled: bool,
    /// Changes to a monitor made while a settings change was on its way
    /// (readings chosen or arranged, its look): latest fields per monitor,
    /// sent once that change has come back.
    queued: QueuedMonitorChanges,
    /// The taskbar monitor's look in each style, for its panel and the
    /// components page, and what they were drawn for: the latest first, at
    /// most two (the panel's display and the main window's may differ in
    /// scale).
    previews: Vec<(u64, Vec<Option<Arc<RenderImage>>>)>,
    /// The previews the components page last showed in the main window.
    page_previews: Vec<Option<Arc<RenderImage>>>,
    /// The main window handle where `page_previews` were uploaded.
    main_window: Option<AnyWindowHandle>,
    /// How long the readings have been past their limits, for those whose
    /// colour waits for a hold (`settle`): both monitors read it.
    heat: Heat,
    /// The taskbar's latest values, for a format that averages them.
    recent: Recent,
    /// The taskbar monitor's labels in each format on offer, for the
    /// components page, and what they were drawn for.
    format_previews: Option<(u64, Vec<Option<Arc<RenderImage>>>)>,
    /// The components page shows the choices of a format of one's own.
    pub(in crate::frontend) format_open: bool,
    /// Bytes per second per unit when the cached threshold inputs were filled.
    pub(in crate::frontend) threshold_rate_scales: Option<[f64; 2]>,
    /// How wide the thresholds' table is under its card's title, logical
    /// pixels, as last laid out; 0 before (`Desktop::thresholds_compact`).
    pub(in crate::frontend) threshold_width: Rc<Cell<f32>>,
    /// The values the taskbar monitor was last given, for a test's checks.
    taskbar_values: Vec<Vec<String>>,
    /// The names the taskbar monitor was last given, for a test's checks:
    /// a label and a parameter's name per value, a list per reading.
    taskbar_labels: Vec<Vec<[String; 2]>>,
    /// The readings the taskbar monitor was last given, for the card of
    /// those it has no room for.
    taskbar_rows: Vec<TaskbarRow>,
    /// What the components page asks a name for.
    pub(in crate::frontend) naming: Option<Naming>,
    /// That reading on the taskbar under the name typed so far, and what it
    /// was drawn for.
    name_preview: Option<(u64, Option<Arc<RenderImage>>)>,
    /// The taskbar monitor with its text in the family the font dialog
    /// shows (`font_preview`), and what it was drawn for.
    font_preview: Option<(u64, Option<Arc<RenderImage>>)>,
    /// The slider of the taskbar monitor's offset on the components page,
    /// made once and kept (`pages::components::offset`).
    pub(in crate::frontend) offset_slider: Option<Entity<gpui_kit::component::slider::SliderState>>,
    /// Those of the desktop monitor's sizes, likewise
    /// (`pages::components::desk`).
    pub(in crate::frontend) desk_sliders: HashMap<
        super::pages::components::DeskSlide,
        Entity<gpui_kit::component::slider::SliderState>,
    >,
    /// How far down the preview of the tiles is there, where they are higher
    /// than its room.
    pub(in crate::frontend) preview_scroll: ScrollHandle,
}

/// A reading the taskbar monitor shows, as the card of those it has no
/// room for lists it: its key (`Reading::text`), its name as the desktop
/// monitor's, its values as the taskbar writes them, and its metric, for
/// its device's colour.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::frontend) struct TaskbarRow {
    pub key: String,
    pub name: String,
    pub value: String,
    pub metric: Metric,
}

impl TaskbarRow {
    /// `gauge` as the taskbar shows it, its pair of rates the other way up
    /// where `swapped` names it.
    fn of(gauge: &Gauge, swapped: &BTreeSet<String>) -> Self {
        let key = gauge.reading.text();
        let mut parts = gauge.parts.iter().collect::<Vec<_>>();
        if swapped.contains(&key) {
            parts.reverse();
        }
        // A pair's rates each after its mark ("↓ 1.2 MB/s  ↑ 349 KB/s").
        let value = parts
            .into_iter()
            .map(|part| {
                if part.mark.is_empty() {
                    part.text.clone()
                } else {
                    format!("{} {}", part.mark, part.text)
                }
            })
            .collect::<Vec<_>>()
            .join("  ");
        Self {
            key: gauge.reading.text(),
            name: gauge.name.clone(),
            value,
            metric: gauge.reading.metric,
        }
    }
}

/// The taskbar's colour, light or dark, under the previews of the monitor.
pub(in crate::frontend) fn taskbar_ground(light: bool) -> Hsla {
    let [red, green, blue, _] = crate::shell::taskbar_color(light).to_le_bytes();
    Rgba {
        r: f32::from(red) / 255.,
        g: f32::from(green) / 255.,
        b: f32::from(blue) / 255.,
        a: 1.,
    }
    .into()
}

/// The monitor's format `format` for the previews: as the latest sample
/// alone.
fn preview_format(format: &ValueFormat) -> ValueFormat {
    ValueFormat {
        average: 1,
        ..*format
    }
}

/// `groups` as the taskbar monitor would draw them in `look`, their text in
/// `family` (`crate::shell::taskbar_preview`), as an image for the window.
fn taskbar_image(
    groups: &[crate::shell::TaskbarGroup],
    look: crate::shell::TaskbarLook,
    family: &str,
    light: bool,
    scale: f32,
) -> Option<Arc<RenderImage>> {
    let (width, height, pixels) =
        crate::shell::taskbar_preview(groups, look, family, light, scale)?;
    let buffer = image::RgbaImage::from_raw(width, height, pixels)?;
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(buffer)])))
}

/// What a name of one's own is given to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::frontend) enum Named {
    /// A reading on the taskbar, by `Reading::text`.
    Taskbar,
    /// A device in the desktop monitor's tiles or matrix, by `Block::key`.
    DeskDevice,
    /// A value of one, by `desk_name_of`.
    DeskValue,
}

/// A name being given: to what, by the key it is kept under, what that is
/// called in full, what it goes by without a name of its own (none for the
/// taskbar's, which depends on what stands beside it: `usual_name`), and the
/// control it was asked from, which the box opens beside.
pub(in crate::frontend) struct Naming {
    pub of: Named,
    pub key: String,
    pub title: String,
    pub usual: Option<String>,
    pub anchor: String,
}

fn quantized_fraction(value: Option<f64>) -> Option<u16> {
    value.map(|v| (v.clamp(0., 1.) * 1024.).round() as u16)
}

/// Whether two gauge lists draw identically in `(layout, style)`.
/// Sub-pixel `f64` drift in `fraction` (or in styles that never draw bars)
/// must not schedule a full GPUI layout and paint pass every second.
fn gauges_visually_equal(a: &[Gauge], b: &[Gauge], layout: DeskLayout, style: DeskStyle) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let draws_bars = !matches!((layout, style), (DeskLayout::Panel, DeskStyle::Curves));
    let group_starts = if draws_bars && (layout == DeskLayout::Strip || style == DeskStyle::Gauges)
    {
        desk::groups(a)
    } else {
        Vec::new()
    };
    // What shows of a value: not a rate's raw figure, which changes with
    // every sample under the same text.
    let parts_alike = |left: &Gauge, right: &Gauge| {
        left.parts.len() == right.parts.len()
            && left
                .parts
                .iter()
                .zip(&right.parts)
                .enumerate()
                .all(|(at, (l, r))| {
                    l.mark == r.mark
                        && l.text == r.text
                        && l.quiet == r.quiet
                        && l.widest == r.widest
                        && pair_level(left, at) == pair_level(right, at)
                })
    };
    for (index, (left, right)) in a.iter().zip(b).enumerate() {
        if left.reading != right.reading
            || left.name != right.name
            || !parts_alike(left, right)
            || left.bar != right.bar
            || left.level != right.level
            || left.trend.is_some() != right.trend.is_some()
        {
            return false;
        }
        if !draws_bars || !left.bar {
            continue;
        }
        let visible_bar = match (layout, style) {
            (DeskLayout::Strip, _) => group_starts.iter().any(|range| range.start == index),
            (DeskLayout::Panel, DeskStyle::Gauges) => {
                left.parts.len() != 2 && group_starts.iter().any(|range| range.start == index)
            }
            (DeskLayout::Panel, DeskStyle::List) => left.parts.len() == 1,
            (DeskLayout::Panel, DeskStyle::Curves) => false,
            // Drawn from their blocks (`Content::alike`).
            (DeskLayout::Panel, DeskStyle::Tiles | DeskStyle::Matrix) => false,
        };
        if visible_bar && quantized_fraction(left.fraction) != quantized_fraction(right.fraction) {
            return false;
        }
    }
    true
}

/// Whether two curve lists draw identically when `DeskStyle::Curves` is active.
fn curves_visually_equal(a: &[Curve], b: &[Curve], layout: DeskLayout, style: DeskStyle) -> bool {
    if !(layout == DeskLayout::Panel && style == DeskStyle::Curves) {
        return true;
    }
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).all(|(ca, cb)| {
        ca.len() == cb.len()
            && ca.iter().zip(cb).all(|(sa, sb)| {
                sa.len() == sb.len()
                    && sa.iter().zip(sb).all(|(va, vb)| {
                        let qa = (va.clamp(0., 1.) * 512.).round() as u16;
                        let qb = (vb.clamp(0., 1.) * 512.).round() as u16;
                        qa == qb
                    })
            })
    })
}

/// How the list, the curves and the gauges draw `gauges` as `look` says,
/// over a background `background` opaque.
fn drawn<'a>(
    gauges: &'a [Gauge],
    curves: &'a [Curve],
    look: &DesktopMonitor,
    background: f32,
    spots: Option<desk::Spots>,
) -> Drawn<'a> {
    Drawn {
        gauges,
        curves,
        style: look.style,
        grouping: look.grouping,
        value_color: (look.value_color_mode == crate::settings::ColorMode::Custom)
            .then(|| crate::settings::parse_hex_color(&look.value_color))
            .flatten(),
        background,
        spots,
    }
}

/// What the desktop monitor draws of a sample.
struct Content {
    gauges: Vec<Gauge>,
    /// The readings' recent values, by gauge, in the curves' style.
    curves: Vec<Curve>,
    /// The readings by device, for the tiles and the matrix.
    blocks: Vec<Block>,
}

impl Content {
    /// Whether both draw the same as `settings` say.
    fn alike(&self, other: &Self, settings: &DesktopMonitor) -> bool {
        if settings.style.blocks() {
            return self.blocks == other.blocks;
        }
        let (layout, style) = (settings.layout, settings.style);
        gauges_visually_equal(&self.gauges, &other.gauges, layout, style)
            && curves_visually_equal(&self.curves, &other.curves, layout, style)
    }
}

/// An edge of the monitor being dragged: the other one, where it stays, and
/// how wide the content is to get, logical pixels.
struct Stretching {
    fixed: Fixed,
    width: f32,
    /// The button went up: once the window is that wide, it is over.
    done: bool,
}

pub(in crate::frontend) struct DeskMonitor {
    content: Content,
    settings: DesktopMonitor,
    hwnd: crate::shell::WindowHandle,
    /// The content's size as last laid out, logical pixels.
    measured: Rc<Cell<(f32, f32)>>,
    /// The size and scale the window was last given; none until it first
    /// showed.
    placed: Option<(f32, f32, f32)>,
    stretching: Option<Stretching>,
}

impl DeskMonitor {
    fn new(
        settings: DesktopMonitor,
        content: Content,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (hwnd, changes) = crate::shell::desk::install(window);
        cx.spawn_in(window, async move |this, cx| {
            while changes.recv().await.is_ok() {
                if this.update_in(cx, Self::displays_changed).is_err() {
                    break;
                }
            }
        })
        .detach();
        let this = Self {
            content,
            settings,
            hwnd,
            measured: Rc::new(Cell::new((0., 0.))),
            placed: None,
            stretching: None,
        };
        this.dress(window, cx);
        this
    }

    /// Gives the window its zoom, and lets what lies behind it through while
    /// its background is not all of it: the system then draws no edge and no
    /// shadow around it, which would outline the content (`render` draws an
    /// edge that fades).
    fn dress(&self, window: &mut Window, cx: &mut App) {
        window.set_content_zoom(f32::from(self.settings.zoom) / 100., cx);
        let solid = desk::background(&self.settings) >= 1.;
        window.set_background_appearance(if solid {
            WindowBackgroundAppearance::Opaque
        } else {
            WindowBackgroundAppearance::Transparent
        });
        crate::shell::desk::set_framed(self.hwnd, solid);
    }

    fn displays_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((width, height, _)) = self.placed
            && crate::shell::desk::reposition(self.hwnd, self.settings.position)
        {
            // Moving can synchronously change the platform DPI. Measure the
            // frame at that scale and use the same anchor as on first show.
            window.bounds_changed(cx);
            self.placed = None;
            self.place(width, height, window, cx);
        }
    }

    fn set(
        &mut self,
        settings: DesktopMonitor,
        content: Content,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let window_attrs = |s: &DesktopMonitor| {
            let stretches = s.stretches();
            (
                (s.locked, s.opacity, s.click_through, s.topmost),
                (s.position, stretches),
            )
        };
        let restyled = window_attrs(&settings) != window_attrs(&self.settings);
        let look = |s: &DesktopMonitor| {
            (
                (s.layout, s.style, s.grouping, s.value_color_mode),
                (s.background, s.zoom, s.tiles_width, s.columns),
            )
        };
        let relooked = look(&settings) != look(&self.settings)
            || settings.value_color != self.settings.value_color;
        let redressed =
            (settings.background, settings.zoom) != (self.settings.background, self.settings.zoom);
        let drawn_changed = relooked || !content.alike(&self.content, &settings);
        self.settings = settings;
        self.content = content;
        if redressed {
            self.dress(window, cx);
        }
        if drawn_changed {
            cx.notify();
        }
        if restyled && let Some((width, height, _)) = self.placed {
            self.place(width, height, window, cx);
        }
    }

    fn set_content(&mut self, content: Content, cx: &mut Context<Self>) {
        let changed = !content.alike(&self.content, &self.settings);
        self.content = content;
        if changed {
            cx.notify();
        }
    }

    /// An edge was dragged: the content takes the nearest width it offers,
    /// at once, and the edge across stays where it is. What to save, once
    /// the button went up.
    fn stretch(
        &mut self,
        stretch: &Stretch,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<crate::settings::DesktopMonitorPatch> {
        let scale = window.scale_factor();
        let asked = stretch.width as f32 / scale;
        let (width, changed) = if self.settings.style == DeskStyle::Matrix {
            let widths = desk::matrix_widths(&self.content.blocks, window, cx);
            let columns = dragged_columns(asked, widths, self.settings.columns);
            let changed = std::mem::replace(&mut self.settings.columns, columns) != columns;
            let width = widths
                .into_iter()
                .find(|(form, _)| *form == columns)
                .map_or(asked, |(_, width)| width);
            (width, changed)
        } else {
            let width = dragged_width(asked);
            let changed = std::mem::replace(&mut self.settings.tiles_width, width) != width;
            (f32::from(width), changed)
        };
        if changed {
            cx.notify();
        }
        self.stretching = Some(Stretching {
            fixed: stretch.fixed,
            width,
            done: stretch.done,
        });
        if !stretch.done {
            return None;
        }
        let (_, y) = crate::shell::desk::position(self.hwnd);
        let (wide, _) = crate::shell::desk::client_size(width, 0., scale);
        let position = [stretch.fixed.left(wide), y];
        self.settings.position = Some(position);
        self.stretched();
        let matrix = self.settings.style == DeskStyle::Matrix;
        Some(crate::settings::DesktopMonitorPatch {
            position: Some(position),
            columns: matrix.then_some(self.settings.columns),
            tiles_width: (!matrix).then_some(self.settings.tiles_width),
            ..Default::default()
        })
    }

    /// Forgets the edge dragged once the button is up and the window as
    /// wide as it is to get.
    fn stretched(&mut self) {
        let placed = self.placed.map(|(width, _, _)| width);
        self.stretching.take_if(|stretching| {
            stretching.done && placed.is_some_and(|width| (width - stretching.width).abs() < 0.5)
        });
    }

    /// Gives the window `width` × `height` logical pixels and its settings:
    /// where it opens the first time; later where it is, keeping the edge
    /// across from one being dragged, or else its right edge when it sits on
    /// the right half of its display; always inside that display's work
    /// area.
    fn place(&mut self, width: f32, height: f32, window: &mut Window, cx: &mut Context<Self>) {
        let scale = window.scale_factor();
        let (wide, tall) = crate::shell::desk::client_size(width, height, scale);
        let (x, y) = match self.placed {
            Some(_) if let Some(stretching) = &self.stretching => {
                let (_, y) = crate::shell::desk::position(self.hwnd);
                crate::shell::desk::stretched(stretching.fixed.left(wide), y, wide, tall)
            }
            Some((before, _, at)) => {
                let (x, y) = crate::shell::desk::position(self.hwnd);
                crate::shell::desk::resized(x, y, (before * at).round() as i32, wide, tall)
            }
            None => crate::shell::desk::origin(
                self.settings.position,
                wide,
                tall,
                (MARGIN * scale).round() as i32,
            ),
        };
        crate::shell::desk::show(self.hwnd, &self.settings, x, y, wide, tall);
        self.placed = Some((width, height, scale));
        self.stretched();
        crate::shell::set_desktop_monitor_shown(true);
        window.bounds_changed(cx);
        window.refresh();
    }

    /// The content was laid out: the window follows its size, and its
    /// scale when it moved to another display.
    fn settle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (width, height) = self.measured.get();
        if width <= 0. || height <= 0. {
            return;
        }
        let scale = window.scale_factor();
        if self.placed.is_none_or(|(placed_width, placed_height, at)| {
            state::measurement_changed(px(placed_width), px(width), scale)
                || state::measurement_changed(px(placed_height), px(height), scale)
                || (at - scale).abs() > 0.001
        }) {
            self.place(width, height, window, cx);
        }
    }

    /// How wide a strip may grow, logical pixels: its display's work area
    /// less a margin at either side.
    fn room(&self, scale: f32) -> f32 {
        let at = match self.placed {
            Some(_) => Some(crate::shell::desk::position(self.hwnd)),
            None => self.settings.position.map(|[x, y]| (x, y)),
        };
        (crate::shell::desk::work_width(at) as f32 / scale - 2. * MARGIN).max(200.)
    }
}

impl Render for DeskMonitor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::current(cx);
        let measured = self.measured.clone();
        let owner = cx.entity().downgrade();
        let scale = window.scale_factor();
        let placed = self.placed;
        let settings = &self.settings;
        // What a strip takes; a panel takes its width and its content's height.
        let extent = Rc::new(Cell::new(None));
        // Where the groups are drawn, for the pointer resting on them.
        let spots = desk::Spots::default();
        let strip = settings.layout == DeskLayout::Strip;
        let (width, content) = if settings.style.blocks() {
            let shown = Shown {
                blocks: &self.content.blocks,
                look: settings,
                inks: Inks::new(settings, &p),
                spots: Some(spots.clone()),
            };
            let width = if strip {
                self.room(scale)
            } else {
                desk::blocks_width(&shown, window, cx)
            };
            let content = if strip {
                desk::blocks_strip(&shown, width, extent.clone(), &p, window, cx)
            } else {
                desk::blocks_panel(&shown, width, &p, window, cx)
            };
            (width, content)
        } else {
            let shown = drawn(
                &self.content.gauges,
                &self.content.curves,
                settings,
                desk::background(settings),
                Some(spots.clone()),
            );
            if strip {
                let room = self.room(scale);
                (
                    room,
                    desk::strip(&shown, room, extent.clone(), &p, window, cx),
                )
            } else {
                let width = desk::panel_width(settings.style);
                (width, desk::panel(&shown, Some(width), &p, window, cx))
            }
        };
        let background = desk::background(settings);
        // The system rounds the window's corners at its own scale.
        let corner = px(8. * 100. / f32::from(settings.zoom.max(1)));
        div()
            .id("desktop-monitor")
            .role(Role::Group)
            .aria_label(label("components.desktop.title"))
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(desk::ground(settings, &p, cx))
            .text_color(p.ink)
            .text_size(theme::font(13.))
            .line_height(theme::line_height())
            .font_features(theme::tabular())
            .when(background < 1., |monitor| {
                // The round corners and the edge the system no longer gives
                // it, the edge as faint as the background is.
                monitor.rounded(corner).child(
                    div()
                        .absolute()
                        .inset_0()
                        .rounded(corner)
                        .border_1()
                        .border_color(p.stroke_strong.opacity(background)),
                )
            })
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .w(px(width))
                    .child(content)
                    .child(
                        canvas(
                            move |bounds, window, cx| {
                                let scale = window.scale_factor();
                                // Reached after the groups: where they are is known.
                                let physical =
                                    |value: Pixels| (f32::from(value) * scale).round() as i32;
                                crate::shell::desk::set_spots(
                                    spots
                                        .borrow()
                                        .iter()
                                        .map(|(reading, group)| crate::shell::desk::Spot {
                                            reading: reading.clone(),
                                            rect: [
                                                physical(group.left()),
                                                physical(group.top()),
                                                physical(group.right()),
                                                physical(group.bottom()),
                                            ],
                                        })
                                        .collect(),
                                );
                                let size = extent.get().unwrap_or((
                                    f32::from(bounds.size.width),
                                    f32::from(bounds.size.height),
                                ));
                                let moved = placed.is_none_or(|(width, height, at)| {
                                    state::measurement_changed(px(width), px(size.0), scale)
                                        || state::measurement_changed(px(height), px(size.1), scale)
                                        || (at - scale).abs() > 0.001
                                });
                                let before = measured.get();
                                let resized =
                                    state::measurement_changed(px(before.0), px(size.0), scale)
                                        || state::measurement_changed(
                                            px(before.1),
                                            px(size.1),
                                            scale,
                                        );
                                if resized {
                                    measured.set(size);
                                }
                                if resized || moved {
                                    let owner = owner.clone();
                                    window.defer(cx, move |window, cx| {
                                        let _ =
                                            owner.update(cx, |this, cx| this.settle(window, cx));
                                    });
                                }
                            },
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .inset_0(),
                    ),
            )
    }
}

fn drop_page_previews_from_window(
    previews: &mut Vec<Option<Arc<RenderImage>>>,
    window: &mut Window,
) {
    let old = std::mem::take(previews);
    previews.shrink_to_fit();
    let mut dropped = false;
    for image in old.into_iter().flatten() {
        let _ = window.drop_image(image);
        dropped = true;
    }
    if dropped {
        window.invalidate_render_cache();
    }
}

fn release_page_previews(
    previews: &mut Vec<Option<Arc<RenderImage>>>,
    main_window: Option<AnyWindowHandle>,
    window: Option<&mut Window>,
    cx: &mut App,
) {
    if previews.is_empty() {
        return;
    }
    let Some(handle) = main_window else {
        previews.clear();
        previews.shrink_to_fit();
        return;
    };
    if let Some(window) = window.filter(|window| window.window_handle() == handle) {
        drop_page_previews_from_window(previews, window);
        return;
    }
    let _ = handle.update(cx, |_, window, _| {
        drop_page_previews_from_window(previews, window);
    });
}

impl Desktop {
    /// What the settings hold of a monitor's readings: those it shows, and
    /// the order they were arranged in.
    pub(in crate::frontend) fn monitor_readings(
        &self,
        monitor: Monitor,
    ) -> (&[Reading], &[Metric]) {
        let settings = &self.held.settings;
        match monitor {
            Monitor::Desktop => (
                &settings.desktop_monitor.metrics,
                &settings.desktop_monitor.order,
            ),
            Monitor::Taskbar => (
                &settings.taskbar_monitor.metrics,
                &settings.taskbar_monitor.order,
            ),
        }
    }

    pub(in crate::frontend) fn bits(&self) -> bool {
        self.prefs.get::<String>("netUnit", "bytes".into()) == "bits"
    }

    /// The gauges of `readings` in the latest sample, coloured by the limits
    /// and held as their holds say: what a monitor shows.
    fn monitor_gauges(&mut self, readings: &[Reading]) -> Vec<Gauge> {
        let mut shown = self.preview_gauges(readings);
        settle(
            &mut self.monitors.heat,
            &mut shown,
            std::time::Instant::now(),
        );
        shown
    }

    /// The gauges of `readings` coloured at once: what a preview shows. A
    /// value only the kernel sensors give says why it is missing.
    pub(in crate::frontend) fn preview_gauges(&self, readings: &[Reading]) -> Vec<Gauge> {
        let mut shown = gauges(
            self.snapshot.as_deref(),
            readings,
            self.bits(),
            &self.held.settings.thresholds,
        );
        argus_view_logic::monitor_projection::mark_sensor_gaps(
            &mut shown,
            self.snapshot.as_deref(),
            self.missing_sensor_gap(),
        );
        shown
    }

    /// Releases cached taskbar preview bitmaps, DirectWrite preview state, and
    /// uploaded main-window preview atlas tiles when no longer shown.
    pub(in crate::frontend) fn release_monitor_caches(
        &mut self,
        keep_page_previews: bool,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        self.monitors.previews.clear();
        self.monitors.previews.shrink_to_fit();
        self.monitors.format_previews = None;
        crate::shell::clear_preview_painter();
        if !keep_page_previews {
            self.monitors.name_preview = None;
            self.monitors.font_preview = None;
            release_page_previews(
                &mut self.monitors.page_previews,
                self.monitors.main_window,
                window,
                cx,
            );
        }
    }

    pub(in crate::frontend) fn publish_monitor_state(&self) {
        crate::memory_report::monitors(
            self.held.settings.desktop_monitor.enabled,
            self.monitors.desk.is_some(),
            self.held.settings.taskbar_monitor.enabled,
        );
    }

    /// Shows, rearranges or closes the monitors as the settings now say.
    pub(in crate::frontend) fn sync_monitors(
        &mut self,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        self.sync_desk_monitor(cx);
        self.refresh_taskbar_monitor();
        if !self.held.settings.taskbar_monitor.enabled && self.nav.page != Page::Components {
            self.release_monitor_caches(false, window, cx);
        }
        // The taskbar monitor's panel follows its settings.
        self.refresh_tray(cx);
    }

    /// Shows, rearranges or closes the desktop monitor as the settings now
    /// say.
    fn sync_desk_monitor(&mut self, cx: &mut Context<Self>) {
        // The first sample also comes here, without a settings change.
        self.update_desk_monitor(cx);
        self.publish_monitor_state();
    }

    fn update_desk_monitor(&mut self, cx: &mut Context<Self>) {
        let desktop = self.held.settings.desktop_monitor.clone();
        let wanted = desktop.shown();
        if !wanted {
            if let Some(Open { window, .. }) = self.monitors.desk.take() {
                crate::shell::set_desktop_monitor_shown(false);
                desk::clear_width_cache();
                let _ = window.update(cx, |_, window, _| window.remove_window());
                cx.spawn(async move |_, cx| {
                    cx.background_executor()
                        .timer(Duration::from_millis(50))
                        .await;
                    crate::memory_pressure::decommit_unused_heaps();
                })
                .detach();
            }
            return;
        }
        let gauges = self.monitor_gauges(&desktop.metrics);
        let content = self.desk_content(&desktop, gauges);
        match self.monitors.desk.clone() {
            Some(Open { window, view }) => {
                let _ = window.update(cx, |_, window, cx| {
                    view.update(cx, |view, cx| view.set(desktop, content, window, cx))
                });
            }
            None if self.monitors.desk_opening => {}
            None => self.open_desk_monitor(desktop, content, cx),
        }
    }

    /// What the desktop monitor draws of `gauges` as `settings` say: with
    /// their recent values where it shows them.
    fn desk_content(&self, settings: &DesktopMonitor, gauges: Vec<Gauge>) -> Content {
        let timeline = &self.charts.timeline;
        if settings.style.blocks() {
            return Content {
                blocks: blocks(&gauges, Some(timeline), settings),
                gauges,
                curves: Vec::new(),
            };
        }
        let curved = settings.layout == DeskLayout::Panel && settings.style == DeskStyle::Curves;
        let curves = if curved {
            gauges
                .iter()
                .map(|gauge| desk_curve(timeline, gauge))
                .collect()
        } else {
            Vec::new()
        };
        Content {
            gauges,
            curves,
            blocks: Vec::new(),
        }
    }

    fn open_desk_monitor(
        &mut self,
        settings: DesktopMonitor,
        content: Content,
        cx: &mut Context<Self>,
    ) {
        let width = desk::panel_width(settings.style);
        let height = 120.;
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::centered(
                None,
                size(px(width), px(height)),
                cx,
            )),
            titlebar: Some(TitlebarOptions {
                title: Some(label("components.desktop.title").into()),
                appears_transparent: true,
                traffic_light_position: None,
            }),
            focus: false,
            show: false,
            kind: WindowKind::PopUp,
            is_movable: false,
            is_resizable: false,
            is_minimizable: false,
            window_background: WindowBackgroundAppearance::Opaque,
            ..Default::default()
        };
        let opened_with = settings.clone();
        // While Argus starts to the tray, the monitor may be the first
        // window to present.
        let creating = crate::graphics_startup::hold();
        let opened = gpui_kit::open_window(options, cx, move |window, cx| {
            crate::graphics_startup::opened(creating, window);
            let view = cx.new(|cx| DeskMonitor::new(settings, content, window, cx));
            // Laid out off screen first; it shows at its place once its
            // height is known. This runs before the first frame, which
            // GPUI draws before the window reaches `desk_monitor_opened`.
            view.update(cx, |view, cx| {
                crate::shell::desk::show(
                    view.hwnd,
                    &view.settings,
                    AWAY,
                    AWAY,
                    (width * window.scale_factor()).round() as i32,
                    (height * window.scale_factor()).round() as i32,
                );
                window.bounds_changed(cx);
                window.refresh();
            });
            view
        });
        self.monitors.desk_opening = true;
        cx.spawn(async move |this, cx| {
            let opened = opened.await;
            let _ = this.update(cx, |this, cx| {
                this.monitors.desk_opening = false;
                this.desk_monitor_opened(opened, opened_with, cx);
            });
        })
        .detach();
    }

    /// Keeps the window `open_desk_monitor` asked for, then applies the
    /// settings if they changed while it was being made.
    fn desk_monitor_opened(
        &mut self,
        opened: anyhow::Result<(AnyWindowHandle, Entity<DeskMonitor>)>,
        opened_with: DesktopMonitor,
        cx: &mut Context<Self>,
    ) {
        let (window, view) = match opened {
            Ok(opened) => opened,
            Err(error) => {
                argus_core::diagnostics::warn(
                    "desktop monitor creation",
                    argus_core::diagnostics::error_chain(error.as_ref()),
                );
                return;
            }
        };
        self.monitors.desk = Some(Open { window, view });
        if self.held.settings.desktop_monitor != opened_with {
            self.update_desk_monitor(cx);
        }
        // The memory report counts the window as the desktop monitor's.
        self.publish_monitor_state();
    }

    fn refresh_taskbar_monitor(&mut self) {
        let taskbar = &self.held.settings.taskbar_monitor;
        if !taskbar.enabled {
            // Averages start again once it shows again.
            self.monitors.recent = Recent::default();
            return;
        }
        let mut shown = self.preview_gauges(&taskbar.metrics);
        settle(
            &mut self.monitors.heat,
            &mut shown,
            std::time::Instant::now(),
        );
        let curves = matches!(taskbar.style, TaskbarStyle::Curves | TaskbarStyle::Graphs);
        let format = taskbar.format;
        write_values(
            &mut shown,
            &format,
            &mut self.monitors.recent,
            self.snapshot.as_ref().map(|snapshot| snapshot.seq),
        );
        // Only the styles that draw curves need the readings' recent values.
        let timeline = curves.then_some(&self.charts.timeline);
        let groups = with_swapped(
            with_names(taskbar_groups(&shown, timeline), &shown, &taskbar.names),
            &shown,
            &taskbar.swapped,
        );
        self.monitors.taskbar_rows = shown
            .iter()
            .map(|gauge| TaskbarRow::of(gauge, &taskbar.swapped))
            .collect();
        if self.options.test {
            self.monitors.taskbar_values = shown
                .iter()
                .map(|gauge| gauge.parts.iter().map(|part| part.text.clone()).collect())
                .collect();
            self.monitors.taskbar_labels = groups
                .iter()
                .map(|group| {
                    group
                        .cells
                        .iter()
                        .map(|cell| [cell.label.clone(), cell.name.clone()])
                        .collect()
                })
                .collect();
        }
        crate::shell::set_taskbar_readings(groups, format);
    }

    /// The readings the taskbar monitor has no room for, in its order, as
    /// it was last given them.
    pub(in crate::frontend) fn taskbar_cut_rows(&self) -> Vec<TaskbarRow> {
        let cut = crate::shell::taskbar_cut();
        self.monitors
            .taskbar_rows
            .iter()
            .filter(|row| cut.contains(&row.key))
            .cloned()
            .collect()
    }

    /// A monitor's metrics chosen on the components page: shown at once,
    /// in the page and by the monitor, and saved (`change_monitor`).
    pub(in crate::frontend) fn choose_metrics(
        &mut self,
        monitor: Monitor,
        metrics: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let metrics = metrics
            .iter()
            .filter_map(|reading| Reading::parse(reading))
            .collect::<Vec<_>>();
        let patch = match monitor {
            Monitor::Desktop => MonitorPatch::Desktop(crate::settings::DesktopMonitorPatch {
                metrics: Some(metrics),
                ..Default::default()
            }),
            Monitor::Taskbar => MonitorPatch::Taskbar(crate::settings::TaskbarMonitorPatch {
                metrics: Some(metrics),
                ..Default::default()
            }),
        };
        self.change_monitor(patch, window, cx);
    }

    /// A monitor's readings arranged in `order` (a kind or a reading
    /// dragged elsewhere): its readings follow, shown at once and saved.
    pub(in crate::frontend) fn arrange_readings(
        &mut self,
        monitor: Monitor,
        order: Vec<Metric>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (readings, _) = self.monitor_readings(monitor);
        let metrics = arrange(self.snapshot.as_deref(), &order, readings.to_vec());
        let patch = match monitor {
            Monitor::Desktop => MonitorPatch::Desktop(crate::settings::DesktopMonitorPatch {
                order: Some(order),
                metrics: Some(metrics),
                ..Default::default()
            }),
            Monitor::Taskbar => MonitorPatch::Taskbar(crate::settings::TaskbarMonitorPatch {
                order: Some(order),
                metrics: Some(metrics),
                ..Default::default()
            }),
        };
        self.change_monitor(patch, window, cx);
    }

    /// A change to a monitor's settings from the components page or
    /// a monitor's panel: shown at once, in the page and by the monitor, and
    /// saved. Settings changes go one at a time; a change made while one is
    /// on its way is saved after it, the latest of each field winning, so
    /// that quick clicks all count.
    pub(in crate::frontend) fn change_monitor(
        &mut self,
        patch: MonitorPatch,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        patch.apply_to_held(&mut self.held.settings.settings);
        if self.awaits(&Answer::Settings) {
            self.monitors.queued.push(patch);
        } else {
            self.request(
                patch.into_command(),
                Some(Answer::Settings),
                crate::app_command::RequestMeta::default(),
                window,
                cx,
            );
        }
        self.sync_monitors(Some(window), cx);
        cx.notify();
    }

    /// A settings change came back: changes made meanwhile stay shown over
    /// the settings it returned, and the next of them is sent.
    pub(in crate::frontend) fn send_queued_monitor_changes(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.monitors.queued.is_empty() {
            return;
        }
        let settings = &mut self.held.settings.settings;
        if let Some(desktop) = &self.monitors.queued.desktop {
            desktop.clone().apply(&mut settings.desktop_monitor);
        }
        if let Some(taskbar) = &self.monitors.queued.taskbar {
            taskbar.clone().apply(&mut settings.taskbar_monitor);
        }
        if let Some(thresholds) = &self.monitors.queued.thresholds {
            thresholds.clone().apply(&mut settings.thresholds);
        }
        if let Some(patch) = self.monitors.queued.take_next() {
            let command = patch.into_command();
            let meta = crate::app_command::RequestMeta::default();
            if self.settings_queue.waiting() > 0 {
                // A patch moved here earlier must be saved first.
                self.settings_queue.push(command, meta);
            } else {
                self.request(command, Some(Answer::Settings), meta, window, cx);
            }
        }
    }

    /// Whether changes to the monitors wait to be sent (`change_monitor`).
    pub(in crate::frontend) fn monitor_changes_waiting(&self) -> bool {
        !self.monitors.queued.is_empty()
    }

    /// The theme or language changed: the desktop monitor draws again, and
    /// the taskbar monitor's names follow.
    pub(in crate::frontend) fn restyle_monitors(&mut self, cx: &mut Context<Self>) {
        desk::clear_width_cache();
        self.monitors.previews.clear();
        self.monitors.format_previews = None;
        if let Some(Open { view, .. }) = self.monitors.desk.clone() {
            view.update(cx, |_, cx| cx.notify());
        }
        self.refresh_taskbar_monitor();
    }

    /// A new sample: the monitors that show follow it. The first opens the
    /// desktop monitor when its saved settings show it, as at a start: the
    /// settings are read before any sample, and nothing else opens it until
    /// they change (the taskbar monitor is attached by the shell as the
    /// main window is made).
    pub(in crate::frontend) fn refresh_monitors(&mut self, cx: &mut Context<Self>) {
        if !self.monitors.sampled {
            self.monitors.sampled = true;
            // After this update: a fixture's samples come in while the main
            // window is still being made.
            let this = cx.weak_entity();
            cx.defer(move |cx| {
                let _ = this.update(cx, |this, cx| this.sync_desk_monitor(cx));
            });
        } else if let Some(Open { view, .. }) = self.monitors.desk.clone() {
            let settings = &view.read(cx).settings;
            let gauges = self.monitor_gauges(&settings.metrics);
            let content = self.desk_content(settings, gauges);
            view.update(cx, |view, cx| view.set_content(content, cx));
        }
        self.refresh_taskbar_monitor();
        self.monitors.heat.sweep(std::time::Instant::now());
    }

    /// The desktop monitor was dragged, an item of its menu chosen, or the
    /// pointer rested on a group of readings or pressed there.
    pub(in crate::frontend) fn desktop_monitor_event(
        &mut self,
        event: &crate::native_runtime::DesktopMonitorEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::native_runtime::{DeskMenuAction, DesktopMonitorEvent};
        let current = &self.held.settings.desktop_monitor;
        let patch = match event {
            DesktopMonitorEvent::Rest => return self.desk_card(true, window, cx),
            DesktopMonitorEvent::Press => return self.desk_card(false, window, cx),
            DesktopMonitorEvent::Moved(position) => crate::settings::DesktopMonitorPatch {
                position: Some(*position),
                ..Default::default()
            },
            DesktopMonitorEvent::Stretch(stretch) => {
                let Some(Open { window: desk, view }) = self.monitors.desk.clone() else {
                    return;
                };
                let patch = desk.update(cx, |_, window, cx| {
                    view.update(cx, |view, cx| view.stretch(stretch, window, cx))
                });
                if let Ok(Some(patch)) = patch {
                    self.desk_look(patch, window, cx);
                }
                return;
            }
            DesktopMonitorEvent::Menu(DeskMenuAction::Topmost) => {
                crate::settings::DesktopMonitorPatch {
                    topmost: Some(!current.topmost),
                    ..Default::default()
                }
            }
            DesktopMonitorEvent::Menu(DeskMenuAction::Locked) => {
                crate::settings::DesktopMonitorPatch {
                    locked: Some(!current.locked),
                    ..Default::default()
                }
            }
            DesktopMonitorEvent::Menu(DeskMenuAction::Hide) => {
                crate::settings::DesktopMonitorPatch {
                    enabled: Some(false),
                    ..Default::default()
                }
            }
            DesktopMonitorEvent::Menu(DeskMenuAction::LookStrip) => {
                crate::settings::DesktopMonitorPatch {
                    layout: Some(DeskLayout::Strip),
                    ..Default::default()
                }
            }
            DesktopMonitorEvent::Menu(DeskMenuAction::LookPanel(style)) => {
                crate::settings::DesktopMonitorPatch {
                    layout: Some(DeskLayout::Panel),
                    style: Some(*style),
                    ..Default::default()
                }
            }
            DesktopMonitorEvent::Menu(DeskMenuAction::Settings) => {
                self.open_components("desktop", window, cx);
                crate::shell::show_main_at_page(&self.host);
                return;
            }
        };
        if patch.layout.is_some() {
            return self.desk_look(patch, window, cx);
        }
        self.request(
            crate::app_command::AppCommand::SetDesktopMonitor(patch),
            Some(Answer::Settings),
            crate::app_command::RequestMeta::default(),
            window,
            cx,
        );
    }

    /// A right click on the taskbar monitor: its panel opens over it, or
    /// closes when open (`panel`, where the shell would put it).
    pub(in crate::frontend) fn taskbar_monitor_event(
        &mut self,
        anchor: crate::shell::Anchor,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.tray_flyout(super::tray::Kind::Monitor, anchor, window, cx);
    }

    /// The readings the taskbar previews show, and a key to what they show
    /// of them but their values: the monitor's first two (CPU and memory
    /// while it shows none), under their own names, the other way up as it
    /// shows them, in its format and units.
    fn preview_readings(&self) -> (Vec<Reading>, u64) {
        let monitor = &self.held.settings.taskbar_monitor;
        let mut shown = monitor.metrics.iter().take(2).cloned().collect::<Vec<_>>();
        if shown.is_empty() {
            shown = vec![Reading::parse("cpu"), Reading::parse("memory")]
                .into_iter()
                .flatten()
                .collect();
        }
        let key = super::charts::hash_of((
            shown
                .iter()
                .map(|reading| {
                    let text = reading.text();
                    let name = monitor.names.get(&text).cloned();
                    let upside = monitor.swapped.contains(&text);
                    (text, name, upside)
                })
                .collect::<Vec<_>>(),
            (
                preview_format(&monitor.format),
                self.bits(),
                ByteUnit::current().key(),
            ),
        ));
        (shown, key)
    }

    /// `readings` as the taskbar monitor shows them (`preview_readings`),
    /// written as the latest sample alone.
    fn preview_groups(&self, readings: &[Reading]) -> Vec<crate::shell::TaskbarGroup> {
        let monitor = &self.held.settings.taskbar_monitor;
        let format = preview_format(&monitor.format);
        let mut shown = self.preview_gauges(readings);
        write_values(&mut shown, &format, &mut Recent::default(), None);
        with_swapped(
            with_names(
                taskbar_groups(&shown, Some(&self.charts.timeline)),
                &shown,
                &monitor.names,
            ),
            &shown,
            &monitor.swapped,
        )
    }

    /// The taskbar monitor's look in each style (`TASKBAR_STYLES`) at
    /// `scale`, where it could be drawn, and the taskbar's colour under it.
    /// They are drawn again only when what they show changed: the first two
    /// readings, the taskbar's colours and the display's scale, not their
    /// values.
    fn taskbar_previews(&mut self, scale: f32) -> (Vec<Option<Arc<RenderImage>>>, Hsla) {
        let monitor = &self.held.settings.taskbar_monitor;
        let light = crate::shell::taskbar_light();
        let (shown, readings) = self.preview_readings();
        let key = super::charts::hash_of((
            readings,
            String::from(monitor.size),
            monitor.rows,
            (
                monitor.label_color_mode,
                &monitor.label_color,
                monitor.value_color_mode,
                &monitor.value_color,
            ),
            monitor.opacity,
            (&monitor.font, monitor.font_weight),
            light,
            scale.to_bits(),
        ));
        let cache = &mut self.monitors.previews;
        match cache.iter().position(|(drawn, _)| *drawn == key) {
            Some(index) => {
                let entry = cache.remove(index);
                cache.insert(0, entry);
            }
            None => {
                let groups = self.preview_groups(&shown);
                let monitor = &self.held.settings.taskbar_monitor;
                let base = crate::shell::TaskbarLook::from(monitor);
                let previews = TASKBAR_STYLES
                    .iter()
                    .map(|style| {
                        let look = crate::shell::TaskbarLook {
                            style: TaskbarStyle::from(style.to_string()),
                            ..base
                        };
                        taskbar_image(&groups, look, &monitor.font, light, scale)
                    })
                    .collect();
                let cache = &mut self.monitors.previews;
                cache.insert(0, (key, previews));
                cache.truncate(2);
            }
        }
        (self.monitors.previews[0].1.clone(), taskbar_ground(light))
    }

    /// The taskbar monitor in its look with its text in `family` (empty for
    /// the default), for the font dialog: its first readings as the style
    /// previews show them. Drawn again only when what it shows changed; the
    /// image it replaces leaves the window's atlas at once, the last one
    /// once the dialog has closed (`page_previews`).
    pub(in crate::frontend) fn font_preview(
        &mut self,
        family: &str,
        window: &mut Window,
    ) -> Option<Arc<RenderImage>> {
        let scale = window.scale_factor();
        let monitor = &self.held.settings.taskbar_monitor;
        let light = crate::shell::taskbar_light();
        let look = crate::shell::TaskbarLook::from(monitor);
        let (shown, readings) = self.preview_readings();
        let drawn = super::charts::hash_of((
            readings,
            String::from(look.style),
            String::from(look.size),
            look.rows,
            (
                look.label_color_mode,
                look.label_color,
                look.value_color_mode,
                look.value_color,
            ),
            look.opacity,
            (family, look.font_weight),
            light,
            scale.to_bits(),
        ));
        if let Some((key, image)) = &self.monitors.font_preview
            && *key == drawn
        {
            return image.clone();
        }
        let groups = self.preview_groups(&shown);
        let image = taskbar_image(&groups, look, family, light, scale);
        let replaced = self.monitors.font_preview.replace((drawn, image.clone()));
        if let Some((_, Some(replaced))) = replaced {
            let _ = window.drop_image(replaced);
            window.invalidate_render_cache();
        }
        image
    }

    /// What the taskbar monitor's panel shows.
    pub(in crate::frontend) fn taskbar_panel(&mut self, scale: f32) -> TaskbarPanel {
        let (previews, ground) = self.taskbar_previews(scale);
        let monitor = &self.held.settings.taskbar_monitor;
        let displays = super::pages::components::display_choices(&monitor.display, false);
        TaskbarPanel {
            style: String::from(monitor.style),
            previews,
            ground,
            scale,
            kinds: self.taskbar_panel_kinds(),
            // The primary display and one other at least.
            displays: if displays.len() > 2 {
                displays
            } else {
                Vec::new()
            },
            display: monitor.display.clone(),
        }
    }

    /// The taskbar monitor's labels in each format on offer (`PRESETS`),
    /// on made-up readings, in its size, colours and opacity: drawn again
    /// only when what they show changed, as the styles' are.
    fn format_previews(&mut self, scale: f32) -> Vec<Option<Arc<RenderImage>>> {
        let monitor = &self.held.settings.taskbar_monitor;
        let light = crate::shell::taskbar_light();
        let bits = self.bits();
        // The made-up rates are every adapter's: the other way up as that
        // reading is.
        let swapped = monitor.swapped.clone();
        let key = super::charts::hash_of((
            String::from(monitor.size),
            (
                monitor.label_color_mode,
                &monitor.label_color,
                monitor.value_color_mode,
                &monitor.value_color,
            ),
            monitor.opacity,
            light,
            scale.to_bits(),
            bits,
            ByteUnit::current().key(),
            swapped.clone(),
            (&monitor.font, monitor.font_weight),
        ));
        if let Some((drawn, previews)) = &self.monitors.format_previews
            && *drawn == key
        {
            return previews.clone();
        }
        let look = crate::shell::TaskbarLook {
            style: TaskbarStyle::Labels,
            rows: 2,
            ..crate::shell::TaskbarLook::from(monitor)
        };
        let sample = format_sample(bits);
        let family = monitor.font.clone();
        let previews = PRESETS
            .iter()
            .map(|(_, format)| {
                let mut shown = sample.clone();
                write_values(&mut shown, format, &mut Recent::default(), None);
                let groups = with_swapped(taskbar_groups(&shown, None), &shown, &swapped);
                taskbar_image(&groups, look, &family, light, scale)
            })
            .collect::<Vec<_>>();
        self.monitors.format_previews = Some((key, previews.clone()));
        previews
    }

    /// The reading `key` (as saved) on the taskbar under `typed`, or under
    /// the name it goes by where its device shows anyway while that is
    /// empty, with its latest values written as the monitor writes them,
    /// in the labels style at `scale`: a single value on one row, a pair of
    /// rates on the monitor's rows. None once it no longer shows. Drawn
    /// again only when what it shows changed.
    pub(in crate::frontend) fn name_preview(
        &mut self,
        key: &str,
        typed: &str,
        scale: f32,
    ) -> Option<Arc<RenderImage>> {
        let monitor = &self.held.settings.taskbar_monitor;
        let index = monitor
            .metrics
            .iter()
            .position(|reading| reading.text() == key)?;
        let light = crate::shell::taskbar_light();
        let format = ValueFormat {
            average: 1,
            ..monitor.format
        };
        let base = crate::shell::TaskbarLook::from(monitor);
        let metrics = monitor.metrics.clone();
        let mut names = monitor.names.clone();
        match taskbar_name(typed) {
            Some(name) => names.insert(key.to_owned(), name),
            None => names.remove(key),
        };
        let swapped = monitor.swapped.clone();
        let family = monitor.font.clone();
        let (style, rows) = (monitor.style, monitor.rows);
        let named = names.contains_key(key);
        let mut shown = self.preview_gauges(&metrics);
        write_values(&mut shown, &format, &mut Recent::default(), None);
        let mut group = with_swapped(
            with_names(taskbar_groups(&shown, None), &shown, &names),
            &shown,
            &swapped,
        )
        .into_iter()
        .nth(index)?;
        // Alone, a value would go by its device's name: without a name of
        // its own it goes by the one it shows under where it stands on the
        // taskbar (issue #553).
        if let [cell] = group.cells.as_mut_slice()
            && !named
        {
            cell.label = usual_names(&shown, style, rows).swap_remove(index);
        }
        let look = crate::shell::TaskbarLook {
            style: TaskbarStyle::Labels,
            rows: if group.cells.len() > 1 { base.rows } else { 1 },
            ..base
        };
        let drawn = super::charts::hash_of((
            format!("{:?}", group.cells),
            look.rows,
            String::from(look.size),
            (
                look.label_color_mode,
                look.label_color,
                look.value_color_mode,
                look.value_color,
            ),
            look.opacity,
            (&family, look.font_weight),
            light,
            scale.to_bits(),
        ));
        if let Some((key, image)) = &self.monitors.name_preview
            && *key == drawn
        {
            return image.clone();
        }
        let image = taskbar_image(&[group], look, &family, light, scale);
        self.monitors.name_preview = Some((drawn, image.clone()));
        image
    }

    /// What the reading `key` (as saved) goes by on the taskbar without a
    /// name of its own (`usual_names`); nothing once it no longer shows.
    pub(in crate::frontend) fn usual_name(&self, key: &str) -> String {
        let monitor = &self.held.settings.taskbar_monitor;
        let metrics = &monitor.metrics;
        match metrics.iter().position(|reading| reading.text() == key) {
            Some(index) => usual_names(&self.preview_gauges(metrics), monitor.style, monitor.rows)
                .swap_remove(index),
            None => String::new(),
        }
    }

    /// The previews for the components page in the main window: the
    /// styles', the formats', and the taskbar's colour under them; those it
    /// no longer shows leave the window's atlas, the name box's among them
    /// (`name_preview`), each one drawn for a name typed before, and the font
    /// dialog's (`font_preview`) once it has closed.
    pub(in crate::frontend) fn page_previews(&mut self, window: &mut Window) -> PagePreviews {
        self.monitors.main_window = Some(window.window_handle());
        let (styles, ground) = self.taskbar_previews(window.scale_factor());
        let formats = self.format_previews(window.scale_factor());
        if self.monitors.naming.is_none() {
            self.monitors.name_preview = None;
        }
        if !self.choosing_taskbar_font() {
            self.monitors.font_preview = None;
        }
        let dialogs = [&self.monitors.name_preview, &self.monitors.font_preview]
            .map(|preview| preview.as_ref().and_then(|(_, image)| image.clone()));
        let previews = styles
            .iter()
            .chain(&formats)
            .cloned()
            .chain(dialogs)
            .collect::<Vec<_>>();
        let old = std::mem::replace(&mut self.monitors.page_previews, previews.clone());
        let mut dropped = false;
        for image in old.into_iter().flatten() {
            if !previews
                .iter()
                .flatten()
                .any(|new| Arc::ptr_eq(new, &image))
            {
                let _ = window.drop_image(image);
                dropped = true;
            }
        }
        if dropped {
            window.invalidate_render_cache();
        }
        PagePreviews {
            styles,
            formats,
            ground,
        }
    }

    /// A control of the taskbar monitor's panel, as if used, by the key the
    /// tests name it by (`taskbarPanel`); false when there is none.
    pub(in crate::frontend) fn choose_taskbar_item(
        &mut self,
        key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(choice) = self.taskbar_panel_choice(key) else {
            return false;
        };
        self.taskbar_choice(choice, window, cx);
        true
    }

    /// A control of the taskbar monitor's panel was used. A style or an
    /// order shows at once in the panel, before the settings come back.
    pub(in crate::frontend) fn taskbar_choice(
        &mut self,
        choice: TaskbarChoice,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let monitor = Monitor::Taskbar;
        match choice {
            TaskbarChoice::Style(style) => {
                if let Ok(style) = serde_json::from_value(json!(style)) {
                    self.change_monitor(
                        MonitorPatch::Taskbar(crate::settings::TaskbarMonitorPatch {
                            style: Some(style),
                            ..Default::default()
                        }),
                        window,
                        cx,
                    );
                }
            }
            TaskbarChoice::Readings(next) => self.choose_metrics(monitor, next, window, cx),
            TaskbarChoice::Kinds(kinds) => {
                let kinds = kinds.iter().map(String::as_str).collect::<Vec<_>>();
                let (_, saved) = self.monitor_readings(monitor);
                let order = with_kinds(saved, &kinds);
                self.arrange_readings(monitor, order, window, cx);
            }
            TaskbarChoice::Metrics(metrics) => {
                let metrics = super::pages::components::metrics_named(&metrics);
                let (_, saved) = self.monitor_readings(monitor);
                let order = with_metrics(saved, &metrics);
                self.arrange_readings(monitor, order, window, cx);
            }
            TaskbarChoice::Display(display) => {
                // The monitor leaves the panel behind on the taskbar it was on.
                self.close_tray_panel(cx);
                self.change_monitor(
                    MonitorPatch::Taskbar(crate::settings::TaskbarMonitorPatch {
                        display: Some(display),
                        ..Default::default()
                    }),
                    window,
                    cx,
                );
            }
            TaskbarChoice::Settings => {
                self.open_components("taskbar", window, cx);
                crate::shell::show_main_at_page(&self.host);
            }
            // The strip takes the panel's place once the monitor reports
            // where it lies (`taskbar_adjusted`).
            TaskbarChoice::Adjust => {
                crate::shell::taskbar_adjust(crate::shell::TaskbarAdjust::Start)
            }
            TaskbarChoice::Hide => self.request(
                crate::app_command::AppCommand::SetTaskbarMonitor(
                    crate::settings::TaskbarMonitorPatch {
                        enabled: Some(false),
                        ..Default::default()
                    },
                ),
                Some(Answer::Settings),
                crate::app_command::RequestMeta::default(),
                window,
                cx,
            ),
        }
    }

    /// The desktop monitor in `style` for the components page: the first two
    /// groups of its panel, as wide as it is given, or its strip in one row.
    pub(in crate::frontend) fn desk_preview(
        &self,
        style: DeskStyle,
        layout: DeskLayout,
        window: &Window,
        cx: &App,
    ) -> AnyElement {
        /// Wider than any card: the strip stays in one row.
        const ROOM: f32 = 2000.;
        let desktop = &self.held.settings.desktop_monitor;
        let all = self.preview_gauges(&desktop.metrics);
        let ranges = desk::groups(&all);
        let end = ranges
            .get(1)
            .or(ranges.first())
            .map_or(0, |range| range.end);
        // In that style over a whole background, its tiles under one
        // another, its matrix in its narrowest form.
        let look = DesktopMonitor {
            style,
            layout,
            background: 100,
            columns: crate::settings::DeskColumns::Brief,
            ..desktop.clone()
        };
        let content = self.desk_content(&look, all[..end].to_vec());
        let p = self.nav.palette;
        let strip = layout == DeskLayout::Strip;
        let panel = if style.blocks() {
            let shown = Shown {
                blocks: &content.blocks,
                look: &look,
                inks: Inks::new(&look, &p),
                spots: None,
            };
            if strip {
                desk::blocks_strip(&shown, ROOM, Rc::default(), &p, window, cx)
            } else {
                let width = f32::from(*crate::settings::TILES_WIDTH.start());
                desk::blocks_panel(&shown, width, &p, window, cx)
                    .when(style == DeskStyle::Tiles, |panel| panel.w_full())
            }
        } else {
            let shown = drawn(&content.gauges, &content.curves, &look, 1., None);
            if strip {
                desk::strip(&shown, ROOM, Rc::default(), &p, window, cx)
            } else {
                desk::panel(&shown, None, &p, window, cx)
            }
        };
        div()
            // Those that do not take the width they are given run on past
            // the card's edge.
            .map(|preview| {
                if strip || style == DeskStyle::Matrix {
                    preview.flex_none().min_w_full()
                } else {
                    preview.w_full()
                }
            })
            .rounded(px(6.))
            .overflow_hidden()
            .border_1()
            .border_color(p.stroke_strong)
            .bg(desk::ground(&look, &p, cx))
            .text_color(p.ink)
            .text_size(theme::font(13.))
            .line_height(theme::line_height())
            .font_features(theme::tabular())
            .child(panel)
            .into_any_element()
    }

    /// The desktop monitor's tiles or matrix as `desktop` has them, for
    /// the components page: with every reading, in a panel, over what is
    /// behind it.
    pub(in crate::frontend) fn desk_live_preview(
        &self,
        desktop: &DesktopMonitor,
        window: &Window,
        cx: &App,
    ) -> AnyElement {
        let gauges = self.preview_gauges(&desktop.metrics);
        let content = self.desk_content(desktop, gauges);
        let p = self.nav.palette;
        let shown = Shown {
            blocks: &content.blocks,
            look: desktop,
            inks: Inks::new(desktop, &p),
            spots: None,
        };
        let background = desk::background(desktop);
        let width = desk::blocks_width(&shown, window, cx);
        div()
            .flex_none()
            .rounded(px(8.))
            .overflow_hidden()
            .border_1()
            .border_color(p.stroke_strong.opacity(background))
            .bg(desk::ground(desktop, &p, cx))
            .text_color(p.ink)
            .text_size(theme::font(13.))
            .line_height(theme::line_height())
            .font_features(theme::tabular())
            .child(desk::blocks_panel(&shown, width, &p, window, cx))
            .into_any_element()
    }

    /// The desktop monitor's blocks as `look` has them, for the components
    /// page to list them, name them and choose what each shows.
    pub(in crate::frontend) fn desk_blocks(&self, look: &DesktopMonitor) -> Vec<Block> {
        blocks(&self.preview_gauges(&look.metrics), None, look)
    }

    /// What the tests read of the monitors (`inspectLayout.monitors`).
    pub(in crate::frontend) fn monitors_test_state(&self, cx: &App) -> Value {
        let desk = self.monitors.desk.as_ref().map(|open| {
            let view = open.view.read(cx);
            let (x, y) = crate::shell::desk::position(view.hwnd);
            json!({
                "visible": crate::shell::desk::visible(view.hwnd),
                "placed": view.placed.is_some(),
                "position": [x, y],
                "size": view.placed.map(|(width, height, _)| [width.round(), height.round()]),
                "onScreen": crate::shell::desk::on_screen(view.hwnd),
                "layout": view.settings.layout,
                "style": view.settings.style,
                "grouping": view.settings.grouping,
                "background": view.settings.background,
                "zoom": view.settings.zoom,
                "columns": view.settings.columns,
                "groups": desk::groups(&view.content.gauges).len(),
                "spots": crate::shell::desk::spot_count(),
                "curves": view.content.curves.iter().map(Vec::len).collect::<Vec<_>>(),
                // The tiles' or the matrix's devices: their names, what
                // each shows beside its values, and those values.
                "blocks": view.content.blocks.iter().map(|block| json!({
                    "key": block.key,
                    "title": block.title,
                    "graph": block.graph,
                    "wide": block.wide,
                    "curve": block.curve.iter().map(Vec::len).collect::<Vec<_>>(),
                    "values": block.main.iter().chain(&block.rest)
                        .map(|value| format!("{} {}", value.mark, value.text).trim().to_owned())
                        .collect::<Vec<_>>(),
                })).collect::<Vec<_>>(),
                "rows": view.content.gauges.iter().map(|gauge| json!({
                    "metric": gauge.reading.text(),
                    "values": gauge.parts.iter().map(|part| part.text.clone()).collect::<Vec<_>>(),
                    "level": match gauge.level {
                        Level::Normal => "normal",
                        Level::High => "high",
                        Level::Critical => "critical",
                    },
                })).collect::<Vec<_>>(),
            })
        });
        let settings = &self.held.settings;
        let taskbar = &settings.taskbar_monitor;
        let kinds = |order: &[Metric]| {
            arranged(order)
                .iter()
                .map(|kind| kind.key)
                .collect::<Vec<_>>()
        };
        let anchors = self.nav.anchors.borrow();
        let preview = anchors.get("desktopPreview");
        json!({
            "desktop": desk,
            // How high the preview on the components page is, and how far
            // below its top the slider of the width lies.
            "desktopPreview": preview.map(|preview| {
                let width = anchors.get("desktopWidth");
                json!({
                    "height": f32::from(preview.size.height),
                    "toWidth": width.map(|width| f32::from(width.top() - preview.top())),
                    "down": f32::from(self.monitors.preview_scroll.offset().y).abs(),
                })
            }),
            "taskbar": crate::shell::taskbar_monitor_rect(),
            "taskbarStyle": taskbar.style,
            "taskbarSize": String::from(taskbar.size),
            "taskbarRows": taskbar.rows,
            "taskbarValueColorMode": taskbar.value_color_mode,
            "colorPickerOpen": self.overlay.color_picker.is_some(),
            "taskbarOpacity": taskbar.opacity,
            "taskbarFormat": taskbar.format,
            // The values it was last given, in its format: a list per
            // reading.
            "taskbarValues": self.monitors.taskbar_values,
            "taskbarNames": taskbar.names,
            "taskbarSwapped": taskbar.swapped,
            // The names it was last given: a label and a parameter's name
            // per value, a list per reading.
            "taskbarLabels": self.monitors.taskbar_labels,
            // The readings it has no room for, by their keys.
            "taskbarCut": crate::shell::taskbar_cut(),
            "taskbarOffsets": taskbar.offsets,
            // The monitor being moved along the taskbar by hand.
            "taskbarAdjust": super::tray::inspect_adjusted(crate::shell::taskbar_adjusted()),
            // Where it lies, as the components page offers its offset
            // (`shell::taskbar_reach`), pixels at 100 % scale.
            "taskbarReach": crate::shell::taskbar_reach().map(|reach| json!({
                "side": String::from(reach.side),
                "vertical": reach.vertical,
                "offset": reach.offset,
                "whole": reach.whole,
                "most": reach.most,
            })),
            // What lit up under the pointer as it was last drawn: the key
            // of a block's first reading, or true for the mark; where in
            // its window, and each part (a block's readings' lines and the
            // gaps between them, its tiles or capsules).
            "taskbarLit": crate::shell::taskbar_lit().map(|(target, rect, parts)| json!({
                "target": match target {
                    crate::shell::TaskbarTarget::Reading(key) => json!(key),
                    crate::shell::TaskbarTarget::More => json!(true),
                },
                "rect": rect,
                "parts": parts,
            })),
            // The box asking a name, while open.
            "naming": self.monitors.naming.as_ref().map(|naming| json!({
                "of": match naming.of {
                    Named::Taskbar => "taskbar",
                    Named::DeskDevice => "deskDevice",
                    Named::DeskValue => "deskValue",
                },
                "reading": naming.key,
                "title": naming.title,
                "typed": self
                    .overlay
                    .inputs
                    .get(super::pages::components::NAME_BOX)
                    .map(|input| input.read(cx).value().to_string()),
            })),
            // The kinds of reading as arranged, for each monitor.
            "kinds": {
                "desktop": kinds(&settings.desktop_monitor.order),
                "taskbar": kinds(&taskbar.order),
            },
            "taskbarMetrics": taskbar.metrics,
            // The limits set on the components page, by reading.
            "thresholds": settings.thresholds,
            "taskbarDisplay": taskbar.display,
            "taskbarFont": taskbar.font,
            "taskbarOn": crate::shell::taskbar_monitor_on().map(|(display, fallback)| json!({"display": display, "fallback": fallback})),
            "displays": crate::shell::displays::displays().iter().map(|display| display.key.clone()).collect::<Vec<_>>(),
            "taskbarPanel": self.taskbar_panel_kinds().iter().map(|kind| json!({
                "kind": kind.key,
                "devices": kind.devices.iter().map(|device| json!({
                    "tab": device.tab,
                    "chosen": device.chosen,
                    "options": device.options.iter().map(|option| json!({"key": option.key, "on": option.on, "cut": option.cut})).collect::<Vec<_>>(),
                })).collect::<Vec<_>>(),
            })).collect::<Vec<_>>(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Gauge, Level, Part, curves_visually_equal, gauges_visually_equal, release_page_previews,
    };
    use crate::settings::{DeskLayout, DeskStyle, Reading};
    use gpui_kit::gpui::{RenderImage, Styled, px};
    use gpui_test::{AppContext, Context, IntoElement, Render, TestAppContext, Window, img};
    use std::sync::Arc;

    struct PreviewTile(Arc<RenderImage>);
    impl Render for PreviewTile {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            img(self.0.clone()).w(px(8.)).h(px(8.))
        }
    }

    fn sample_gauge(reading: &str, text: &str, fraction: Option<f64>) -> Gauge {
        Gauge {
            reading: Reading::parse(reading).unwrap(),
            name: reading.to_uppercase(),
            device: String::new(),
            short: reading.to_uppercase(),
            parts: vec![Part {
                mark: String::new(),
                text: text.into(),
                widest: "100%".into(),
                value: None,
                figure: None,
                quiet: false,
            }],
            fraction,
            bar: fraction.is_some(),
            level: Level::Normal,
            value: None,
            bounds: None,
            trend: None,
            pair: None,
        }
    }

    #[test]
    fn subpixel_fraction_jitter_does_not_invalidate_desktop_monitor() {
        let a = vec![
            sample_gauge("cpu", "42%", Some(0.420_00)),
            sample_gauge("cpuClock", "4.20 GHz", Some(0.700_00)),
        ];
        let b = vec![
            sample_gauge("cpu", "42%", Some(0.420_18)),
            sample_gauge("cpuClock", "4.20 GHz", Some(0.700_12)),
        ];
        assert!(gauges_visually_equal(
            &a,
            &b,
            DeskLayout::Panel,
            DeskStyle::List
        ));
        assert!(gauges_visually_equal(
            &a,
            &b,
            DeskLayout::Panel,
            DeskStyle::Gauges
        ));
        assert!(gauges_visually_equal(
            &a,
            &b,
            DeskLayout::Strip,
            DeskStyle::List
        ));

        // A real bar movement triggers a repaint in bar/ring styles, while
        // `DeskStyle::Curves` ignores `fraction` unless text or curves changed.
        let c = vec![
            sample_gauge("cpu", "42%", Some(0.424_5)),
            sample_gauge("cpuClock", "4.20 GHz", Some(0.700_0)),
        ];
        assert!(!gauges_visually_equal(
            &a,
            &c,
            DeskLayout::Panel,
            DeskStyle::List
        ));
        assert!(gauges_visually_equal(
            &a,
            &c,
            DeskLayout::Panel,
            DeskStyle::Curves
        ));

        let curve_a = vec![vec![vec![0.250_0, 0.500_0]]];
        let curve_b = vec![vec![vec![0.250_3, 0.500_2]]];
        let curve_c = vec![vec![vec![0.250_0, 0.512_0]]];
        assert!(curves_visually_equal(
            &curve_a,
            &curve_b,
            DeskLayout::Panel,
            DeskStyle::Curves
        ));
        assert!(!curves_visually_equal(
            &curve_a,
            &curve_c,
            DeskLayout::Panel,
            DeskStyle::Curves
        ));
    }

    #[test]
    fn releasing_page_previews_inside_main_window_update_drops_atlas_tiles() {
        let mut cx = TestAppContext::single();
        let buffer = image::RgbaImage::from_pixel(4, 4, image::Rgba([64, 128, 192, 255]));
        let tile = Arc::new(RenderImage::new(vec![image::Frame::new(buffer)]));
        let window = cx.add_window(|_, _| PreviewTile(tile.clone()));
        cx.update_window(window.into(), |_, window, cx| {
            window.draw(cx).clear(cx);
            assert!(window.has_image_atlas_entry(&tile));
        })
        .unwrap();

        let mut page_previews = vec![Some(tile.clone())];
        cx.update_window(window.into(), |_, window, cx| {
            let handle = window.window_handle();
            // Without `&mut Window`, a leased main window cannot be updated via handle;
            // `page_previews` must NOT be taken prematurely and orphaned in the atlas.
            release_page_previews(&mut page_previews, Some(handle), None, cx);
            assert_eq!(page_previews.len(), 1);
            assert!(window.has_image_atlas_entry(&tile));

            // Passing `Some(window)` inside the main window callback drops the atlas tile
            // and clears `page_previews`.
            release_page_previews(&mut page_previews, Some(handle), Some(window), cx);
            assert!(page_previews.is_empty());
            assert!(!window.has_image_atlas_entry(&tile));
        })
        .unwrap();
    }
}
