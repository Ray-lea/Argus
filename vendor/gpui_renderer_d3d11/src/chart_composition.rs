//! Retain chart bitmaps in the compositor between complete GPUI paints.
use super::*;
use windows::Wdk::Graphics::Direct3D::{
    D3DKMT_CLOSEADAPTER, D3DKMT_OPENADAPTERFROMLUID, D3DKMT_QUERYADAPTERINFO, D3DKMT_WDDM_2_7_CAPS,
    D3DKMTCloseAdapter, D3DKMTOpenAdapterFromLuid, D3DKMTQueryAdapterInfo,
    KMTQAITYPE_WDDM_2_7_CAPS,
};
use windows::Win32::Foundation::{LUID, POINT};
use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONEAREST, MonitorFromWindow};
use windows_numerics::Matrix3x2;
#[path = "chart_backdrop.rs"]
mod backdrop;
use backdrop::Strip;
#[path = "chart_surface_pool.rs"]
mod chart_surface_pool;
#[path = "chart_foreground.rs"]
mod foreground;
#[path = "chart_readout.rs"]
mod readout;
use chart_surface_pool::{ChartSurfacePool, ChartSurfaces};
#[path = "chart_output.rs"]
mod chart_output;
use chart_output::WindowBitmap;
#[path = "chart_decisions.rs"]
mod chart_decisions;
#[path = "chart_skeleton.rs"]
mod chart_skeleton;
use chart_skeleton::{Look, Parent, Skeleton, Visuals};

#[derive(Clone, Copy, PartialEq, Eq)]
struct FrameKey {
    revision: u64,
    boundary: ChartBoundary,
    size: (u32, u32),
    opaque: bool,
}
const BAR_PHASES: u32 = 128;
const MAX_BAR_BYTES: u64 = 48 * 1024 * 1024;
const MAX_TREE_BYTES: u64 = 256 * 1024 * 1024;
/// The tree budget of an adapter that reports no dedicated memory.
const UNKNOWN_TREE_BYTES: u64 = 48 * 1024 * 1024;
/// Visuals and draws for a grouped foreground split at the chart clips.
const MAX_FOREGROUND_PIECES: usize = 64;

#[derive(Default)]
pub(super) struct ChartMotion {
    revision: u64,
    last_move: Option<std::time::Instant>,
    positions: Vec<(AtlasTile, Bounds<ScaledPixels>, Bounds<ScaledPixels>)>,
}

impl ChartMotion {
    pub(super) fn observe(&mut self, scene: &Scene, software: bool) {
        // A new sample can move the old tile before its replacement arrives.
        // On WARP a tree built for that single frame costs more than the draw.
        if software && scene.sample_only_charts {
            self.last_move = None;
            self.revision = 0;
            self.positions.clear();
            return;
        }
        if scene.paint_revision != 0 && scene.paint_revision == self.revision {
            self.last_move = Some(std::time::Instant::now());
            return;
        }
        self.revision = scene.paint_revision;
        // A hovered plot paints its dot on the curve every frame. The same
        // raster sliding in the same clip is still a compositor candidate.
        let mut count = 0;
        let mut moved = false;
        for s in scene.polychrome_sprites.iter().filter(|s| {
            s.pad == PolychromeSprite::IN_SCENE_AREA_FILTER
                || (scene.animated_order.is_some() && s.has_retained_bounds())
        }) {
            let current = (s.tile, s.content_mask.bounds, s.bounds);
            if let Some(previous) = self.positions.get_mut(count) {
                let (tile, clip, bounds) = *previous;
                moved |= tile == s.tile
                    && clip == s.content_mask.bounds
                    && bounds.size == s.bounds.size
                    && bounds.origin.y == s.bounds.origin.y
                    && bounds.origin.x != s.bounds.origin.x;
                *previous = current;
            } else {
                self.positions.push(current);
            }
            count += 1;
        }
        self.positions.truncate(count);
        if moved {
            self.last_move = Some(std::time::Instant::now());
        }
    }

    pub(super) fn recent(&self) -> bool {
        self.last_move
            .is_some_and(|at| at.elapsed() < std::time::Duration::from_secs(3))
    }
}

#[derive(Default)]
pub(super) struct ChartComposition {
    last_admission: &'static str,
    trace_adapter: Option<IDXGIAdapter3>,
    surface_pool: Option<ChartSurfacePool>,
    pool_release_pending: bool,
    tree: Option<Tree>,
    /// The visuals of a tree a complete frame replaced, for the next tree.
    spare: Option<Skeleton>,
    output: Option<ChartOutput>,
    /// Complete frames occupying the old tree's backing surface.
    flat: Option<chart_output::Handoff>,
    skipped: Option<FrameKey>,
    unavailable: bool,
    /// The software rasterizer draws the layers (`compositing_adapter`).
    software_device: bool,
    standard_sdr: Option<bool>,
    tree_budget: u64,
    used_since_hide: bool,
    filter: Option<Filter>,
    backdrop_scan: Option<backdrop::Scan>,
    scan_pool: Option<backdrop::ScanPool>,
    sparse_unavailable: bool,
    readouts_unavailable: bool,
    bars: Vec<(BarKey, IDCompositionSurface)>,
    foreground: Option<(FrameKey, ForegroundTexture)>,
    foreground_overlay: Option<(FrameKey, IDCompositionSurface)>,
    grouped_foreground: bool,
    dynamic_budget: Option<FrameKey>,
    dynamic_pool: Vec<DynamicImage>,
}

pub(super) fn separate_foreground(
    scene: &Scene,
    batches: Vec<PrimitiveBatch>,
) -> (Vec<PrimitiveBatch>, Vec<PrimitiveBatch>) {
    let (mut moving, mut foreground) = (Vec::new(), Vec::new());
    for batch in batches {
        macro_rules! split {
            ($range:expr, $dynamic:expr, $make:expr) => {{
                let range = $range;
                let mut start = range.start;
                while start < range.end {
                    let dynamic = ($dynamic)(start);
                    let mut end = start + 1;
                    while end < range.end && ($dynamic)(end) == dynamic {
                        end += 1;
                    }
                    if dynamic {
                        moving.push(($make)(start..end));
                    } else {
                        foreground.push(($make)(start..end));
                    }
                    start = end;
                }
            }};
        }
        match batch {
            PrimitiveBatch::Quads(range) => split!(
                range,
                |i| scene.retained_bars.contains_key(&i),
                PrimitiveBatch::Quads
            ),
            PrimitiveBatch::PolychromeSprites { texture_id, range } => {
                split!(
                    range,
                    |i: usize| scene.polychrome_sprites[i].has_retained_bounds(),
                    |range| { PrimitiveBatch::PolychromeSprites { texture_id, range } }
                )
            }
            other => foreground.push(other),
        }
    }
    (moving, foreground)
}

/// The graphics card the compositor moves retained charts on.
struct CompositingAdapter {
    luid: LUID,
    dedicated_memory: u64,
    /// The charts are drawn by the software rasterizer, not by this card.
    software_device: bool,
}

/// The rendering adapter itself or, for the software rasterizer, the hardware
/// adapter showing the window's monitor (the first with a display when none
/// does): the compositor moves the layers on that card, and the software
/// device draws them only when their content changes. `None` without such an
/// adapter.
fn compositing_adapter(device: &IDXGIDevice, hwnd: HWND) -> Option<CompositingAdapter> {
    let software =
        |desc: &DXGI_ADAPTER_DESC1| desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0;
    let found = |desc: DXGI_ADAPTER_DESC1, software_device| CompositingAdapter {
        luid: desc.AdapterLuid,
        dedicated_memory: desc.DedicatedVideoMemory as u64,
        software_device,
    };
    unsafe {
        let adapter: IDXGIAdapter1 = device.GetAdapter().ok()?.cast().ok()?;
        let desc = adapter.GetDesc1().ok()?;
        if !software(&desc) {
            return Some(found(desc, false));
        }
        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let factory = CreateDXGIFactory1::<IDXGIFactory1>().ok()?;
        let mut first = None;
        let mut index = 0;
        while let Ok(adapter) = factory.EnumAdapters1(index) {
            index += 1;
            let Ok(desc) = adapter.GetDesc1() else {
                continue;
            };
            if software(&desc) {
                continue;
            }
            let mut output = 0;
            while let Ok(display) = adapter.EnumOutputs(output) {
                output += 1;
                if display.GetDesc().is_ok_and(|d| d.Monitor == monitor) {
                    return Some(found(desc, true));
                }
                first.get_or_insert(desc);
            }
        }
        first.map(|desc| found(desc, true))
    }
}

// Both WDDM scheduler modes can move retained charts without drawing them
// into the swap chain on every frame. Keep the existing hardware capability gate.
fn chart_layers_supported(compositing: &CompositingAdapter) -> bool {
    unsafe {
        let mut adapter = D3DKMT_OPENADAPTERFROMLUID {
            AdapterLuid: compositing.luid,
            hAdapter: 0,
        };
        if D3DKMTOpenAdapterFromLuid(&mut adapter).is_err() {
            return false;
        }
        let mut caps = D3DKMT_WDDM_2_7_CAPS::default();
        let status = D3DKMTQueryAdapterInfo(&mut D3DKMT_QUERYADAPTERINFO {
            hAdapter: adapter.hAdapter,
            Type: KMTQAITYPE_WDDM_2_7_CAPS,
            pPrivateDriverData: (&raw mut caps).cast(),
            PrivateDriverDataSize: std::mem::size_of_val(&caps) as u32,
        });
        let _ = D3DKMTCloseAdapter(&D3DKMT_CLOSEADAPTER {
            hAdapter: adapter.hAdapter,
        });
        // HwSchSupported is bit zero, HwSchEnabled is bit one.
        let hardware_scheduling = status.is_ok() && caps.Anonymous.Value & 2 != 0;
        let clock = crate::compositor_clock::compositor_clock_available();
        let supported =
            status.is_ok() && caps.Anonymous.Value & 1 != 0 && (!hardware_scheduling || clock);
        if std::env::var_os("ARGUS_GPUI_DIAGNOSTICS").is_some() {
            println!(
                "{{\"event\":\"gpu-chart-policy\",\"queryOk\":{},\"supported\":{supported},\"hardwareScheduling\":{hardware_scheduling},\"compositorClock\":{clock},\"softwareDevice\":{}}}",
                status.is_ok(),
                compositing.software_device,
            );
        }
        supported
    }
}

fn standard_sdr_window(hwnd: HWND) -> bool {
    unsafe {
        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        // A fresh factory observes advanced-color changes on the same monitor.
        let Ok(factory) = CreateDXGIFactory1::<IDXGIFactory1>() else {
            return false;
        };
        let mut adapter_index = 0;
        while let Ok(adapter) = factory.EnumAdapters1(adapter_index) {
            let mut output_index = 0;
            while let Ok(output) = adapter.EnumOutputs(output_index) {
                if let Ok(desc) = output.cast::<IDXGIOutput6>().and_then(|o| o.GetDesc1())
                    && desc.Monitor == monitor
                    && desc.AttachedToDesktop.as_bool()
                {
                    return desc.ColorSpace == DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709;
                }
                output_index += 1;
            }
            adapter_index += 1;
        }
        false
    }
}

struct Tree {
    _layer_count: crate::memory_stats::Layers,
    key: FrameKey,
    layers: Vec<Layer>,
    visuals: Skeleton,
    stationary: Option<scene_cache::Snapshot>,
    bar_count: usize,
    clips: Vec<RECT>,
    /// Foreground surface protected from ordinary backdrop patches.
    overlay_bounds: Option<RECT>,
    overlay: Option<foreground::Overlay>,
}

impl Tree {
    /// Whether the next tree can take over this one's visuals. Readouts add
    /// visuals of their own to the group, and dynamic images keep their
    /// sheets in a pool of their own.
    fn spare(&self) -> bool {
        self.overlay.is_none()
            && !self
                .layers
                .iter()
                .any(|layer| matches!(layer.content, LayerContent::Dynamic(_)))
    }
}

fn backdrop_patch_clear(dirty: RECT, clips: &[RECT], overlay: Option<RECT>) -> bool {
    clips.iter().chain(overlay.as_ref()).all(|r| {
        dirty.left >= r.right
            || r.left >= dirty.right
            || dirty.top >= r.bottom
            || r.top >= dirty.bottom
    })
}

pub(super) struct BackdropPatch {
    key: FrameKey,
    stationary: scene_cache::Snapshot,
    rect: RECT,
    overlay: Option<foreground::OverlayPatch>,
}

impl BackdropPatch {
    pub(super) fn take_prefix_repair(&mut self) -> Option<(scene_cache::Snapshot, RECT)> {
        let overlay = self.overlay.as_mut()?;
        Some((overlay.prefix.take()?, overlay.backdrop?))
    }

    /// The part sourced from the complete frame. An overlay uses the clean prefix.
    pub(super) fn frame_rect(&self) -> RECT {
        if self.overlay.is_some() {
            RECT::default()
        } else {
            self.rect
        }
    }

    pub(super) fn foreground_only(&self) -> bool {
        self.overlay.as_ref().is_some_and(|p| p.backdrop.is_none())
    }
}

/// The backing bitmap and root stay attached while a marked chart alternates
/// between a complete paint and compositor-driven motion.
#[derive(Clone)]
struct ChartOutput {
    size: (u32, u32),
    root: IDCompositionVisual,
    bitmap: WindowBitmap,
}

struct Layer {
    content: LayerContent,
    position: Option<(f32, f32)>,
    /// An image layer's position less the shared offset when its own matrices
    /// were last set (`SharedShift`).
    base: Option<(f32, f32)>,
}

struct BlockLane {
    strip: Strip,
    sheet_x: u32,
    phase: Option<u32>,
    opacity: Option<f32>,
    lower: IDCompositionVisual,
    upper: IDCompositionVisual3,
}

enum LayerContent {
    Dynamic(DynamicImage),
    Image {
        index: usize,
        size: Size<ScaledPixels>,
        template: PolychromeSprite,
        y_phase: f32,
        first_row: u32,
        strips: Vec<Strip>,
        lanes: Vec<BlockLane>,
        transform: Option<IDCompositionMatrixTransform>,
        samples: f32,
        phases: Option<PhaseMotion>,
    },
    Bar {
        index: usize,
        key: BarKey,
        left: f32,
        bottom: f32,
        visual: IDCompositionVisual,
    },
}

struct DynamicImage {
    index: usize,
    template: PolychromeSprite,
    rect: RECT,
    bitmap: IDCompositionSurface,
    scratch: Option<ForegroundTexture>,
    painted: Bounds<ScaledPixels>,
}

fn dynamic_image_supported(s: &PolychromeSprite) -> bool {
    s.pad == PolychromeSprite::IN_SCENE_AREA_FILTER
        && s.opacity == 1.
        && s.grayscale == false.into()
        && s.corner_radii == Corners::default()
        && s.tile.bounds.size.width.0 > 0
        && s.tile.bounds.size.height.0 > 0
        && s.bounds.size.width.0.is_finite()
        && s.bounds.size.height.0.is_finite()
        && s.bounds.size.width.0 > 0.
        && s.bounds.size.height.0 > 0.
}

fn copy_dynamic_surface(
    bitmap: &IDCompositionSurface,
    devices: &DirectXRendererDevices,
    scratch: &ForegroundTexture,
    rect: RECT,
) -> Result<()> {
    let source = D3D11_BOX {
        left: 0,
        top: 0,
        front: 0,
        right: (rect.right - rect.left) as u32,
        bottom: (rect.bottom - rect.top) as u32,
        back: 1,
    };
    draw_surface(bitmap, devices, None, |target, at| {
        unsafe {
            devices.device_context.CopySubresourceRegion(
                target,
                0,
                at.x as u32,
                at.y as u32,
                0,
                &scratch.texture,
                0,
                Some(&source),
            );
        }
        Ok(())
    })
}

struct PhaseMotion {
    /// The layer's own part of the sparse phase motion (`SharedShift`).
    transform: IDCompositionMatrixTransform,
    /// What the sparse phase visuals hold: `transform`, then the shared offset.
    moving: IDCompositionTransform,
    reference_x: f32,
    stride: f32,
}

/// The offset that most image layers of a tree move by together. Their
/// visuals hold a group of the layer's own matrix and this translation, so a
/// frame of a scrolling grid sets two numbers for all of its charts instead of
/// one or two matrices for each (`place_layers`). A layer that moves otherwise
/// sets its own matrix so that the two add up to its position.
struct SharedShift {
    translate: IDCompositionTranslateTransform,
    /// The same offset for the sparse phase visuals of each stride: they move
    /// by 8 / stride of the distance.
    phases: Vec<(f32, IDCompositionTranslateTransform)>,
    offset: (f32, f32),
}

/// How far apart two layers' motions may be and still share the offset: well
/// below a level of any pixel, above the rounding of positions near 4096.
const SHARED_SHIFT_TOLERANCE: f32 = 1e-3;

fn near(a: (f32, f32), b: (f32, f32)) -> bool {
    (a.0 - b.0).abs() <= SHARED_SHIFT_TOLERANCE && (a.1 - b.1).abs() <= SHARED_SHIFT_TOLERANCE
}

impl SharedShift {
    fn new(dev: &IDCompositionDevice) -> Result<Self> {
        Ok(Self {
            translate: unsafe { dev.CreateTranslateTransform()? },
            phases: Vec::new(),
            offset: (0., 0.),
        })
    }

    /// The transform for a layer's visuals: `own`, then the shared offset.
    fn moving(
        &mut self,
        dev: &IDCompositionDevice,
        own: &IDCompositionMatrixTransform,
        stride: Option<f32>,
    ) -> Result<IDCompositionTransform> {
        let shared = match stride {
            None => self.translate.clone(),
            Some(stride) => match self.phases.iter().find(|(s, _)| *s == stride) {
                Some((_, translate)) => translate.clone(),
                None => {
                    let translate = unsafe { dev.CreateTranslateTransform()? };
                    self.phases.push((stride, translate.clone()));
                    translate
                }
            },
        };
        Ok(unsafe { dev.CreateTransformGroup(&[Some(own.cast()?), Some(shared.cast()?)])? })
    }

    fn set(&mut self, offset: (f32, f32)) -> Result<bool> {
        if offset == self.offset {
            return Ok(false);
        }
        unsafe {
            if offset.0 != self.offset.0 {
                self.translate.SetOffsetX2(offset.0)?;
                for (stride, translate) in &self.phases {
                    translate.SetOffsetX2(offset.0 * 8. / stride)?;
                }
            }
            if offset.1 != self.offset.1 {
                self.translate.SetOffsetY2(offset.1)?;
                for (_, translate) in &self.phases {
                    translate.SetOffsetY2(offset.1)?;
                }
            }
        }
        self.offset = offset;
        Ok(true)
    }
}

/// Moves the layers to where the scene draws them. The shared offset takes
/// the motion most image layers have in common since their own matrices were
/// set; only the others set theirs again.
fn place_layers(layers: &mut [Layer], shift: &mut SharedShift, scene: &Scene) -> Result<bool> {
    let moved = layers.iter().filter_map(|layer| {
        let (base, (x, y)) = (layer.base?, layer.image_position(scene)?);
        Some((x - base.0, y - base.1))
    });
    let mut changed = match common_motion(moved, shift.offset) {
        Some(offset) => shift.set(offset)?,
        None => false,
    };
    for layer in layers {
        changed |= layer.place(scene, shift.offset)?;
    }
    Ok(changed)
}

/// The motion most layers share, `current` of equally common ones.
fn common_motion(
    moved: impl Iterator<Item = (f32, f32)>,
    current: (f32, f32),
) -> Option<(f32, f32)> {
    // A scrolling grid usually has one shared translation.
    let mut motions = smallvec::SmallVec::<[((f32, f32), usize); 4]>::new();
    for moved in moved {
        match motions.iter_mut().find(|(at, _)| near(*at, moved)) {
            Some((_, count)) => *count += 1,
            None => motions.push((moved, 1)),
        }
    }
    let most = motions.iter().map(|(_, count)| *count).max()?;
    motions
        .iter()
        .filter(|(_, count)| *count == most)
        .map(|(at, _)| *at)
        .min_by_key(|at| !near(*at, current))
}

#[derive(Clone, Copy, PartialEq)]
struct BarKey {
    width: u32,
    height: u32,
    color: Hsla,
    corners: Corners<ScaledPixels>,
}

impl BarKey {
    fn new(bar: RetainedBar, quad: &Quad) -> Option<Self> {
        let width = bar.bounds.size.width.0;
        let height = bar.bounds.bottom().0 - bar.ceiling.0.floor();
        if !(1. ..=64.).contains(&width)
            || !(1. ..=120.).contains(&height)
            || bar.bounds.top().0 < bar.ceiling.0.floor() - 1e-3
        {
            return None;
        }
        let key = Self {
            width: width as u32,
            height: height.round() as u32,
            color: bar.color,
            corners: quad.corner_radii,
        };
        (key.bytes() <= MAX_BAR_BYTES).then_some(key)
    }

    fn bytes(self) -> u64 {
        4 * u64::from(self.width * BAR_PHASES) * u64::from((self.height + 1) * self.height)
    }
}

fn key(
    scene: &Scene,
    width: u32,
    height: u32,
    background: WindowBackgroundAppearance,
) -> Option<FrameKey> {
    Some(FrameKey {
        revision: scene.paint_revision,
        boundary: ChartBoundary::for_scene(scene)?,
        size: (width, height),
        opaque: matches!(background, WindowBackgroundAppearance::Opaque),
    })
}

fn clip(bounds: Bounds<ScaledPixels>, width: u32, height: u32) -> RECT {
    // GPUI's clip distances select pixels by their centers.
    let pixel = |v: ScaledPixels, max: u32| (v.0 - 0.5).ceil().clamp(0., max as f32) as i32;
    RECT {
        left: pixel(bounds.left(), width),
        top: pixel(bounds.top(), height),
        right: pixel(bounds.right(), width),
        bottom: pixel(bounds.bottom(), height),
    }
}

#[derive(Clone, Copy)]
struct ChartArea {
    bounds: RECT,
    group_bytes: u64,
    foreground_bytes: u64,
}

impl ChartArea {
    fn new(
        mut bounds: RECT,
        foreground: Option<RECT>,
        overlay: bool,
        split: bool,
        has_group: bool,
    ) -> Self {
        let mut foreground_bytes = 0;
        if let Some(f) = foreground {
            let (w, h) = ((f.right - f.left) as u64, (f.bottom - f.top) as u64);
            foreground_bytes = w.next_multiple_of(16) * h.next_multiple_of(16) * 4;
            if overlay {
                foreground_bytes += w * h * 4;
                if !split {
                    bounds = RECT {
                        left: bounds.left.min(f.left),
                        top: bounds.top.min(f.top),
                        right: bounds.right.max(f.right),
                        bottom: bounds.bottom.max(f.bottom),
                    };
                }
            }
        }
        let group_bytes = if has_group {
            (bounds.right - bounds.left) as u64 * (bounds.bottom - bounds.top) as u64 * 8
        } else {
            0
        };
        Self {
            bounds,
            group_bytes,
            foreground_bytes,
        }
    }

    fn bytes(self) -> u64 {
        self.group_bytes + self.foreground_bytes
    }
}

/// Cover the extra DComp visual and keep near-equal layouts stable as chart
/// rows change between samples. Retain a feasible inline plan on a tie.
fn prefer_overlay(
    inline: Option<u64>,
    overlay: u64,
    budget: u64,
    previously_grouped: bool,
) -> bool {
    if overlay > budget {
        return false;
    }
    let Some(inline) = inline.filter(|bytes| *bytes <= budget) else {
        return true;
    };
    let margin = if previously_grouped {
        (inline / 16).max(2 << 20)
    } else {
        (inline / 8).max(4 << 20)
    };
    inline.saturating_sub(overlay) >= margin
}

/// Splits `bounds` into disjoint rectangles inside `clips` and outside all of
/// them; `None` when that takes more than `limit` rectangles.
fn split_by_clips(bounds: RECT, clips: &[RECT], limit: usize) -> Option<(Vec<RECT>, Vec<RECT>)> {
    let (mut inside, mut outside, mut taken) = (Vec::new(), vec![bounds], Vec::<RECT>::new());
    for clip in clips {
        let part = RECT {
            left: clip.left.max(bounds.left),
            top: clip.top.max(bounds.top),
            right: clip.right.min(bounds.right),
            bottom: clip.bottom.min(bounds.bottom),
        };
        if part.left >= part.right || part.top >= part.bottom {
            continue;
        }
        let mut pieces = vec![part];
        for earlier in &taken {
            pieces = pieces
                .into_iter()
                .flat_map(|piece| subtract_rect(piece, *earlier))
                .collect();
        }
        inside.extend(pieces);
        outside = outside
            .into_iter()
            .flat_map(|piece| subtract_rect(piece, part))
            .collect();
        taken.push(part);
        if inside.len() + outside.len() > limit {
            return None;
        }
    }
    Some((inside, outside))
}

fn supported_image(s: &PolychromeSprite) -> bool {
    let in_scene = s.pad == PolychromeSprite::IN_SCENE_AREA_FILTER;
    let at_density = |scale: f32| {
        (s.bounds.size.width.0 * scale - s.tile.bounds.size.width.0 as f32).abs() < 0.01
            && (s.bounds.size.height.0 * scale - s.tile.bounds.size.height.0 as f32).abs() < 0.01
    };
    matches!(
        s.pad,
        PolychromeSprite::PREMULTIPLIED_AREA_FILTER | PolychromeSprite::IN_SCENE_AREA_FILTER
    ) && s.tile.bounds.size.width.0 > 0
        && (in_scene || s.tile.bounds.size.width.0 < 8192)
        && (s.bounds.bottom().0 - 0.5).ceil() > (s.bounds.top().0 - 0.5).ceil()
        && s.opacity == 1.
        && s.grayscale == false.into()
        && s.corner_radii == Corners::default()
        && (at_density(2.) || (in_scene && at_density(1.)))
}

// The first sampled pixel changes at a half-pixel boundary, including when
// two origins have almost identical fractional parts on opposite sides.
fn row_phase(top: f32) -> f32 {
    (top - 0.5).ceil() + 0.5 - top
}

impl Layer {
    fn compatible(&self, scene: &Scene, fresh: &scene_cache::FreshTiles) -> bool {
        // Reusing an atlas slot keeps its identity and geometry, but the
        // composition surface still holds the pixels from its previous upload.
        let reusable_sprite = |index: usize| {
            scene
                .polychrome_sprites
                .get(index)
                .filter(|s| !fresh.contains(&(s.tile.texture_id, s.tile.tile_id.0)))
        };
        match self.content {
            LayerContent::Dynamic(ref layer) => reusable_sprite(layer.index).is_some_and(|s| {
                let mut value = *s;
                value.bounds = layer.template.bounds;
                value == layer.template && dynamic_image_supported(s)
            }),
            LayerContent::Image {
                index,
                size,
                template,
                y_phase,
                ref strips,
                ..
            } => reusable_sprite(index).is_some_and(|s| {
                let mut value = *s;
                value.bounds.origin = template.bounds.origin;
                value == template
                    && s.bounds.size == size
                    && (row_phase(s.bounds.top().0) - y_phase).abs() <= 1e-5
                    && strips.iter().all(|strip| strip.fits(s.bounds))
            }),
            LayerContent::Bar {
                index,
                key,
                left,
                bottom,
                ..
            } => scene.retained_bars.get(&index).is_some_and(|bar| {
                BarKey::new(*bar, &scene.quads[index]) == Some(key)
                    && bar.bounds.left().0 == left
                    && (bar.bounds.bottom().0 - bottom).abs() < 1e-3
                    && bar.bounds.size.width.0 == key.width as f32
            }),
        }
    }

    /// Where an image layer's first sheet row goes in this scene.
    fn image_position(&self, scene: &Scene) -> Option<(f32, f32)> {
        match self.content {
            LayerContent::Image {
                index, first_row, ..
            } => {
                let b = scene.polychrome_sprites[index].bounds;
                Some((b.left().0, (b.top().0 - 0.5).ceil() + first_row as f32))
            }
            _ => None,
        }
    }

    /// Moves the layer to where the scene draws it, an image layer over the
    /// shared `offset` its visuals add to their own matrices.
    fn place(&mut self, scene: &Scene, offset: (f32, f32)) -> Result<bool> {
        if let Some((x, y)) = self.image_position(scene) {
            let LayerContent::Image {
                lanes,
                transform,
                phases,
                samples,
                ..
            } = &mut self.content
            else {
                unreachable!()
            };
            let mut changed = false;
            for lane in lanes {
                let (k0, blend) = lane.strip.block_phase(lane.strip.phase(x));
                if lane.phase != Some(k0) {
                    let first_place = lane.phase.is_none();
                    unsafe {
                        lane.lower
                            .SetOffsetX2(lane.strip.block_offset_x(lane.sheet_x, k0))?;
                        lane.upper
                            .SetOffsetX2(lane.strip.block_offset_x(lane.sheet_x, k0 + 1))?;
                        if first_place {
                            let top = lane.strip.clip.top as f32;
                            lane.lower.SetOffsetY2(top)?;
                            lane.upper.SetOffsetY2(top)?;
                        }
                    }
                    lane.phase = Some(k0);
                    changed = true;
                }
                if lane.opacity != Some(blend) {
                    unsafe {
                        lane.upper.SetOpacity2(blend)?;
                    }
                    lane.opacity = Some(blend);
                    changed = true;
                }
            }
            let Some(transform) = transform else {
                self.position = Some((x, y));
                return Ok(changed);
            };
            if self
                .base
                .is_some_and(|base| near((base.0 + offset.0, base.1 + offset.1), (x, y)))
            {
                self.position = Some((x, y));
                return Ok(changed);
            }
            let (x, y) = (x - offset.0, y - offset.1);
            unsafe {
                let matrix = |scale, dx| Matrix3x2 {
                    M11: scale,
                    M22: 1.,
                    M31: dx,
                    M32: y,
                    ..Default::default()
                };
                // A native sheet stores texel centres directly. The finer
                // phase sheets store their first sample at the origin.
                let origin = if *samples == 1. {
                    x
                } else {
                    x - 0.5 / *samples
                };
                transform.SetMatrix(&matrix(1. / *samples, origin))?;
                if let Some(phases) = phases {
                    phases.transform.SetMatrix(&matrix(
                        1. / phases.stride,
                        (x - phases.reference_x) * 8. / phases.stride,
                    ))?;
                }
            }
            self.base = Some((x, y));
            self.position = Some((x + offset.0, y + offset.1));
            return Ok(true);
        }
        let (x, y) = match self.content {
            LayerContent::Dynamic(_) => return Ok(false),
            LayerContent::Image { .. } => unreachable!(),
            LayerContent::Bar { index, key, .. } => {
                let bar = scene.retained_bars[&index];
                let phase = (bar.bounds.size.height.0 * BAR_PHASES as f32)
                    .round()
                    .clamp(0., (key.height * BAR_PHASES) as f32) as u32;
                (
                    bar.bounds.left().0 - (phase % BAR_PHASES * key.width) as f32,
                    bar.ceiling.0.floor() - (phase / BAR_PHASES * key.height) as f32,
                )
            }
        };
        let old = self.position;
        if old == Some((x, y)) {
            return Ok(false);
        }
        if let LayerContent::Bar { visual, .. } = &self.content {
            unsafe {
                if old.map(|p| p.0) != Some(x) {
                    visual.SetOffsetX2(x)?;
                }
                if old.map(|p| p.1) != Some(y) {
                    visual.SetOffsetY2(y)?;
                }
            }
        }
        self.position = Some((x, y));
        Ok(true)
    }
}

// Destination pixels integrate [y, y+1] in the original chart's coordinate
// system. Retain a transparent guard row on either side for interpolation.
fn filtered_rows(
    top: f32,
    height: f32,
    source_height: u32,
    ink: std::ops::Range<u32>,
) -> std::ops::Range<u32> {
    if ink.is_empty() || source_height == 0 {
        return 0..0;
    }
    let first = (top - 0.5).ceil();
    let last = (top + height - 0.5).ceil();
    let scale = height / source_height as f32;
    let start = ((top + ink.start as f32 * scale).floor() - 1.).clamp(first, last);
    let end = ((top + ink.end as f32 * scale).ceil() + 1.).clamp(first, last);
    (start - first) as u32..(end - first) as u32
}

fn surface(
    factory: &ChartSurfaces,
    devices: &DirectXRendererDevices,
    width: u32,
    height: u32,
    format: DXGI_FORMAT,
    alpha_mode: DXGI_ALPHA_MODE,
    paint: impl FnOnce(&ID3D11Texture2D, POINT) -> Result<()>,
) -> Result<IDCompositionSurface> {
    let surface = factory.surface(width, height, format, alpha_mode)?;
    draw_surface(&surface, devices, None, paint)?;
    Ok(surface)
}

pub(super) fn draw_surface(
    surface: &IDCompositionSurface,
    devices: &DirectXRendererDevices,
    rect: Option<RECT>,
    paint: impl FnOnce(&ID3D11Texture2D, POINT) -> Result<()>,
) -> Result<()> {
    unsafe {
        let mut offset = POINT::default();
        let update: IDXGISurface =
            surface.BeginDraw(rect.as_ref().map(std::ptr::from_ref), &mut offset)?;
        let result = update
            .cast()
            .map_err(anyhow::Error::from)
            .and_then(|target| paint(&target, offset));
        devices.device_context.OMSetRenderTargets(None, None);
        drop(update);
        let ended = surface.EndDraw();
        result?;
        ended?;
        Ok(())
    }
}

pub(super) fn copy_scene(
    surface: &IDCompositionSurface,
    devices: &DirectXRendererDevices,
    source: &ID3D11Texture2D,
    rect: Option<RECT>,
) -> Result<()> {
    let region = rect.map(|r| D3D11_BOX {
        left: r.left as u32,
        top: r.top as u32,
        right: r.right as u32,
        bottom: r.bottom as u32,
        front: 0,
        back: 1,
    });
    draw_surface(surface, devices, rect, |target, at| unsafe {
        devices.device_context.CopySubresourceRegion(
            target,
            0,
            at.x as u32,
            at.y as u32,
            0,
            source,
            0,
            region.as_ref().map(std::ptr::from_ref),
        );
        Ok(())
    })
}

fn viewport(x: f32, y: f32, w: u32, h: u32) -> D3D11_VIEWPORT {
    D3D11_VIEWPORT {
        TopLeftX: x,
        TopLeftY: y,
        Width: w as f32,
        Height: h as f32,
        MinDepth: 0.,
        MaxDepth: 1.,
    }
}

/// The quad of a chart filter or column scan pass, as a triangle strip of
/// five vertices: `chart_filter_vertex` puts the fifth on the fourth, so the
/// extra triangle has no area.
///
/// NVIDIA's Direct3D 11 driver takes a draw of exactly four strip vertices,
/// instanced or not, for a full-screen pass. For one that reads a texture
/// written shortly before, it records the versions of the target and of
/// those textures in about 21 KiB of its own heap blocks, and it released
/// none of them in half an hour. The strips and scans of one sample left
/// several: the process page grew by megabytes an hour (driver 32.0.16.2140,
/// RTX 4060 Laptop). No record is made for five vertices.
fn draw_filter_quad(ctx: &ID3D11DeviceContext) {
    unsafe { ctx.Draw(5, 0) }
}

struct Filter {
    vertex: ID3D11VertexShader,
    pixel: ID3D11PixelShader,
    columns: ID3D11PixelShader,
    params: ID3D11Buffer,
}

impl Filter {
    fn new(device: &ID3D11Device) -> Result<Self> {
        let vertex = shader_bytes(ShaderModule::ChartFilter, ShaderStage::Vertex)?;
        let pixel = shader_bytes(ShaderModule::ChartFilter, ShaderStage::Fragment)?;
        let columns = shader_bytes(ShaderModule::ChartBackdrop, ShaderStage::Fragment)?;
        Ok(Self {
            vertex: create_vertex_shader(device, vertex)?,
            pixel: create_fragment_shader(device, pixel)?,
            columns: create_fragment_shader(device, columns)?,
            params: create_constant_buffer::<[i32; 16]>(device)?
                .context("chart filter constants")?,
        })
    }

    fn image(
        &self,
        factory: &ChartSurfaces,
        devices: &DirectXRendererDevices,
        atlas: &DirectXAtlas,
        sprite: &PolychromeSprite,
        rows: &std::ops::Range<u32>,
        strips: &[Strip],
        prefix: &ID3D11ShaderResourceView,
        foreground: Option<&ID3D11ShaderResourceView>,
        foreground_origin: POINT,
        sparse: Option<RECT>,
    ) -> Result<IDCompositionSurface> {
        let tile = sprite.tile.bounds;
        let opaque = !strips.is_empty();
        let w = if opaque {
            strips.iter().map(|s| s.width).sum()
        } else {
            2 * tile.size.width.0 as u32 + 1
        };
        let top = sprite.bounds.top().0;
        let h = rows.end - rows.start;
        let y_scale = tile.size.height.0 as f32 / sprite.bounds.size.height.0;
        let view = atlas
            .get_texture_view(sprite.tile.texture_id)
            .context("chart atlas texture")?;
        let paint = |target: &ID3D11Texture2D, offset: POINT, pieces: &[Strip]| unsafe {
            let ctx = &devices.device_context;
            let mut rtv = None;
            devices
                .device
                .CreateRenderTargetView(target, None, Some(&mut rtv))?;
            ctx.OMSetRenderTargets(Some(&[rtv]), None);
            ctx.PSSetConstantBuffers(2, Some(&[Some(self.params.clone())]));
            ctx.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
            ctx.VSSetShader(&self.vertex, None);
            ctx.PSSetShader(&self.pixel, None);
            ctx.OMSetBlendState(None, None, u32::MAX);
            ctx.PSSetShaderResources(0, Some(&view));
            ctx.PSSetShaderResources(2, Some(&[opaque.then(|| prefix.clone())]));
            ctx.PSSetShaderResources(3, Some(&[foreground.cloned()]));
            let mut x = offset.x;
            let mut draw = |width, first, column, mode, samples| -> Result<()> {
                ctx.RSSetViewports(Some(&[viewport(x as f32, offset.y as f32, width, h)]));
                update_buffer(
                    ctx,
                    &self.params,
                    &[
                        tile.origin.x.0,
                        tile.origin.y.0,
                        tile.size.width.0,
                        tile.size.height.0,
                        x,
                        offset.y - rows.start as i32,
                        (row_phase(top) * y_scale).to_bits() as i32,
                        y_scale.to_bits() as i32,
                        first,
                        column,
                        (top - 0.5).ceil() as i32,
                        mode as i32 | if foreground.is_some() { i32::MIN } else { 0 },
                        foreground_origin.x,
                        foreground_origin.y,
                        sprite.coverage_tint as i32,
                        samples as i32,
                    ],
                )?;
                draw_filter_quad(ctx);
                x += width as i32;
                Ok(())
            };
            let block_lanes = sparse.is_none();
            let result = if opaque {
                pieces.iter().try_for_each(|s| {
                    let samples = if s.stride == 0 {
                        s.samples
                    } else if block_lanes {
                        s.block_pitch()
                    } else {
                        0
                    };
                    draw(s.width, s.first, s.column, s.stride.max(1), samples)
                })
            } else {
                draw(w, 0, 0, 0, 4)
            };
            ctx.PSSetShaderResources(0, Some(&[None]));
            ctx.PSSetShaderResources(2, Some(&[None]));
            ctx.PSSetShaderResources(3, Some(&[None]));
            result
        };
        if let Some(span) = sparse {
            let stride = strips
                .first()
                .context("missing sparse chart columns")?
                .stride;
            let width = ((span.right - span.left) as u32)
                .checked_mul(stride)
                .context("sparse chart width overflow")?;
            let bitmap = factory.virtual_surface(width, h)?;
            for strip in strips {
                let left = (strip.clip.left - span.left) * stride as i32;
                let update = RECT {
                    left,
                    top: 0,
                    right: left + strip.width as i32,
                    bottom: h as i32,
                };
                draw_surface(&bitmap, devices, Some(update), |t, at| {
                    paint(t, at, std::slice::from_ref(strip))
                })?;
            }
            Ok(bitmap)
        } else {
            surface(
                factory,
                devices,
                w,
                h,
                if opaque {
                    RENDER_TARGET_FORMAT
                } else {
                    DXGI_FORMAT_R16G16B16A16_FLOAT
                },
                if opaque {
                    DXGI_ALPHA_MODE_IGNORE
                } else {
                    DXGI_ALPHA_MODE_PREMULTIPLIED
                },
                |t, at| paint(t, at, strips),
            )
        }
    }

    fn foreground(
        &self,
        surface: &IDCompositionSurface,
        devices: &DirectXRendererDevices,
        prefix: &ID3D11ShaderResourceView,
        foreground: &ID3D11ShaderResourceView,
        origin: POINT,
        bounds: RECT,
    ) -> Result<()> {
        draw_surface(surface, devices, Some(bounds), |target, at| unsafe {
            let ctx = &devices.device_context;
            let mut view = None;
            devices
                .device
                .CreateRenderTargetView(target, None, Some(&mut view))?;
            ctx.OMSetRenderTargets(Some(&[view]), None);
            ctx.OMSetBlendState(None, None, u32::MAX);
            ctx.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
            ctx.VSSetShader(&self.vertex, None);
            ctx.PSSetShader(&self.columns, None);
            ctx.PSSetShaderResources(2, Some(&[Some(prefix.clone())]));
            ctx.PSSetShaderResources(3, Some(&[Some(foreground.clone())]));
            ctx.PSSetConstantBuffers(2, Some(&[Some(self.params.clone())]));
            let mut params = [0i32; 16];
            params[4] = at.x - bounds.left;
            params[5] = at.y - bounds.top;
            params[11] = 0x40000000;
            params[12] = origin.x;
            params[13] = origin.y;
            let result = update_buffer(ctx, &self.params, &params).map(|_| {
                ctx.RSSetViewports(Some(&[viewport(
                    at.x as f32,
                    at.y as f32,
                    (bounds.right - bounds.left) as u32,
                    (bounds.bottom - bounds.top) as u32,
                )]));
                draw_filter_quad(ctx);
            });
            ctx.PSSetShaderResources(2, Some(&[None]));
            ctx.PSSetShaderResources(3, Some(&[None]));
            result
        })
    }
}

/// Each cell is painted by the same quad shader as the swap chain. A moving
/// leading edge selects a cell, to within 1/256 of a physical pixel.
fn bar_sheet(
    factory: &ChartSurfaces,
    devices: &DirectXRendererDevices,
    globals: &mut DirectXGlobalElements,
    pipeline: &mut PipelineState<Quad>,
    key: BarKey,
    template: Quad,
) -> Result<IDCompositionSurface> {
    let w = key.width * BAR_PHASES;
    let h = key.height * (key.height + 1);
    surface(
        factory,
        devices,
        w,
        h,
        RENDER_TARGET_FORMAT,
        DXGI_ALPHA_MODE_PREMULTIPLIED,
        |target, offset| unsafe {
            let ctx = &devices.device_context;
            let mut desc = D3D11_TEXTURE2D_DESC::default();
            target.GetDesc(&mut desc);
            let mut view = None;
            devices
                .device
                .CreateRenderTargetView(target, None, Some(&mut view))?;
            let view = view.context("bar sheet render target")?;
            let rect = RECT {
                left: offset.x,
                top: offset.y,
                right: offset.x + w as i32,
                bottom: offset.y + h as i32,
            };
            ctx.cast::<ID3D11DeviceContext1>()?
                .ClearView(&view, &[0.; 4], Some(&[rect]));
            ctx.OMSetRenderTargets(Some(&[Some(view)]), None);
            ctx.RSSetViewports(Some(&[viewport(0., 0., desc.Width, desc.Height)]));
            let global = globals
                .global_params_buffer
                .as_ref()
                .context("bar viewport")?;
            globals.last_params = None;
            update_buffer(
                ctx,
                global,
                &[GlobalParams {
                    viewport_size: [desc.Width as f32, desc.Height as f32],
                    ..Default::default()
                }],
            )?;
            ctx.VSSetConstantBuffers(0, Some(slice::from_ref(&globals.global_params_buffer)));
            ctx.PSSetConstantBuffers(0, Some(slice::from_ref(&globals.global_params_buffer)));
            let batch = globals.batch_params.legacy.as_ref().context("bar batch")?;
            update_batch_start(ctx, batch, 0)?;
            ctx.VSSetConstantBuffers(1, Some(slice::from_ref(&globals.batch_params.legacy)));
            let mut quads = Vec::with_capacity((key.height * BAR_PHASES) as usize);
            for n in 1..=key.height * BAR_PHASES {
                let left = (offset.x as u32 + n % BAR_PHASES * key.width) as f32;
                let ceiling = (offset.y as u32 + n / BAR_PHASES * key.height) as f32;
                let bottom = ceiling + key.height as f32;
                let bounds = Bounds::from_corners(
                    point(
                        ScaledPixels(left),
                        ScaledPixels(bottom - n as f32 / BAR_PHASES as f32),
                    ),
                    point(ScaledPixels(left + key.width as f32), ScaledPixels(bottom)),
                );
                let bar = RetainedBar {
                    bounds,
                    ceiling: ScaledPixels(ceiling),
                    color: key.color,
                };
                if let Some((bounds, background)) = bar.paint() {
                    quads.push(Quad {
                        bounds,
                        background,
                        content_mask: ContentMask {
                            bounds: Bounds::from_corners(
                                point(ScaledPixels(left), ScaledPixels(ceiling)),
                                bar.bounds.bottom_right(),
                            ),
                        },
                        ..template
                    });
                }
            }
            pipeline.update_buffer(&devices.device, ctx, &quads)?;
            pipeline.draw(
                ctx,
                D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP,
                4,
                quads.len() as u32,
            )
        },
    )
}

fn child(
    comp: &IDCompositionDevice,
    root: &IDCompositionVisual,
    mask: RECT,
    bitmap: &IDCompositionSurface,
) -> Result<IDCompositionVisual> {
    unsafe {
        let clip = comp.CreateVisual()?;
        let rectangle = comp.CreateRectangleClip()?;
        rectangle.SetLeft2(mask.left as f32)?;
        rectangle.SetTop2(mask.top as f32)?;
        rectangle.SetRight2(mask.right as f32)?;
        rectangle.SetBottom2(mask.bottom as f32)?;
        clip.SetClip(&rectangle)?;
        let visual = comp.CreateVisual()?;
        visual.SetContent(bitmap)?;
        clip.AddVisual(&visual, false, None)?;
        root.AddVisual(&clip, false, None)?;
        Ok(visual)
    }
}

struct ForegroundTexture {
    size: (u32, u32),
    origin: windows::Win32::Foundation::POINT,
    texture: ID3D11Texture2D,
    target: ID3D11RenderTargetView,
    view: ID3D11ShaderResourceView,
}

impl D3D11Renderer {
    fn paint_foreground(
        &mut self,
        scene: &Scene,
        batches: &[PrimitiveBatch],
        bounds: RECT,
        previous: Option<ForegroundTexture>,
        backdrop: Option<&ID3D11Texture2D>,
    ) -> Result<ForegroundTexture> {
        let devices = self.devices.clone().context("foreground device")?;
        let size = (
            (bounds.right - bounds.left).max(1) as u32,
            (bounds.bottom - bounds.top).max(1) as u32,
        );
        let size = (size.0.next_multiple_of(16), size.1.next_multiple_of(16));
        let mut foreground = match previous.filter(|f| f.size == size) {
            Some(foreground) => foreground,
            None => unsafe {
                let desc = D3D11_TEXTURE2D_DESC {
                    Width: size.0,
                    Height: size.1,
                    MipLevels: 1,
                    ArraySize: 1,
                    Format: RENDER_TARGET_FORMAT,
                    SampleDesc: DXGI_SAMPLE_DESC {
                        Count: 1,
                        Quality: 0,
                    },
                    Usage: D3D11_USAGE_DEFAULT,
                    BindFlags: (D3D11_BIND_RENDER_TARGET | D3D11_BIND_SHADER_RESOURCE).0 as u32,
                    ..Default::default()
                };
                let (mut texture, mut target, mut view) = (None, None, None);
                devices
                    .device
                    .CreateTexture2D(&desc, None, Some(&mut texture))?;
                let texture = texture.context("foreground texture")?;
                devices
                    .device
                    .CreateRenderTargetView(&texture, None, Some(&mut target))?;
                devices
                    .device
                    .CreateShaderResourceView(&texture, None, Some(&mut view))?;
                ForegroundTexture {
                    size,
                    origin: Default::default(),
                    texture,
                    target: target.context("foreground target")?,
                    view: view.context("foreground view")?,
                }
            },
        };
        foreground.origin = windows::Win32::Foundation::POINT {
            x: bounds.left,
            y: bounds.top,
        };
        let offset = gpui::point(
            ScaledPixels(-(bounds.left as f32)),
            ScaledPixels(-(bounds.top as f32)),
        );
        let mut local = Scene::default();
        macro_rules! copy {
            ($field:ident, $range:expr) => {
                for item in &scene.$field[$range.clone()] {
                    let mut item = *item;
                    item.bounds = item.bounds + offset;
                    item.content_mask.bounds = item.content_mask.bounds + offset;
                    local.$field.push(item);
                }
            };
        }
        for batch in batches {
            match batch {
                PrimitiveBatch::Quads(range) => copy!(quads, range),
                PrimitiveBatch::Underlines(range) => copy!(underlines, range),
                PrimitiveBatch::MonochromeSprites { range, .. } => {
                    for item in &scene.monochrome_sprites[range.clone()] {
                        let mut item = *item;
                        item.transformation.translation[0] += offset.x.0;
                        item.transformation.translation[1] += offset.y.0;
                        item.content_mask.bounds = item.content_mask.bounds + offset;
                        local.monochrome_sprites.push(item);
                    }
                }
                // Over opaque ink of this surface only (`foreground::plan`):
                // their blend leaves the surface's alpha as it is.
                PrimitiveBatch::SubpixelSprites { range, .. } => {
                    for item in &scene.subpixel_sprites[range.clone()] {
                        let mut item = *item;
                        item.transformation.translation[0] += offset.x.0;
                        item.transformation.translation[1] += offset.y.0;
                        item.content_mask.bounds = item.content_mask.bounds + offset;
                        local.subpixel_sprites.push(item);
                    }
                }
                PrimitiveBatch::PolychromeSprites { range, .. } => copy!(polychrome_sprites, range),
                _ => anyhow::bail!("unsupported cached foreground batch"),
            }
        }
        let batches = local.batches().collect::<Vec<_>>();
        let resources = self.resources.as_mut().context("foreground resources")?;
        let target = resources.render_target.replace(foreground.texture.clone());
        let view = resources
            .render_target_view
            .replace(foreground.target.clone());
        let compose = std::mem::replace(&mut resources.compose_prefix, false);
        // A coverage image's ink dithers by window row, as a complete paint
        // draws it.
        let origin = std::mem::replace(&mut resources.target_origin, [bounds.left, bounds.top]);
        let viewport = std::mem::replace(
            &mut resources.viewport,
            D3D11_VIEWPORT {
                Width: size.0 as f32,
                Height: size.1 as f32,
                MinDepth: 0.,
                MaxDepth: 1.,
                ..Default::default()
            },
        );
        let work = self.work;
        self.pipelines.uploaded_revision = None;
        let result = (|| {
            self.pre_draw(&[0.; 4], Base::Clear)?;
            if let Some(backdrop) = backdrop {
                let source = D3D11_BOX {
                    left: bounds.left as u32,
                    top: bounds.top as u32,
                    front: 0,
                    right: bounds.right as u32,
                    bottom: bounds.bottom as u32,
                    back: 1,
                };
                unsafe {
                    devices.device_context.CopySubresourceRegion(
                        &foreground.texture,
                        0,
                        0,
                        0,
                        0,
                        backdrop,
                        0,
                        Some(&source),
                    );
                }
            }
            self.upload_scene_buffers(&local)?;
            self.globals.batch_params.prepare(
                &devices.device,
                &devices.device_context,
                &batches,
            )?;
            anyhow::ensure!(
                batches.iter().all(|b| matches!(
                    b,
                    PrimitiveBatch::Quads(_)
                        | PrimitiveBatch::Underlines(_)
                        | PrimitiveBatch::MonochromeSprites { .. }
                        | PrimitiveBatch::SubpixelSprites { .. }
                        | PrimitiveBatch::PolychromeSprites { .. }
                )),
                "unsupported cached foreground batch"
            );
            self.draw_batches(&local, &batches, 0..batches.len())?;
            Ok(())
        })();
        let resources = self.resources.as_mut().context("foreground resources")?;
        resources.render_target = target;
        resources.render_target_view = view;
        resources.compose_prefix = compose;
        resources.target_origin = origin;
        resources.viewport = viewport;
        unsafe {
            devices
                .device_context
                .OMSetRenderTargets(Some(slice::from_ref(&resources.render_target_view)), None);
        }
        self.globals.last_params = None;
        self.pipelines.uploaded_revision = None;
        self.work = work;
        result?;
        Ok(foreground)
    }

    #[cfg(test)]
    pub(super) fn plan_chart_backdrop(
        &mut self,
        scene: &Scene,
        background: WindowBackgroundAppearance,
    ) -> Option<BackdropPatch> {
        self.plan_chart_backdrop_cached(scene, background, &mut None)
    }

    pub(super) fn plan_chart_backdrop_cached(
        &mut self,
        scene: &Scene,
        background: WindowBackgroundAppearance,
        cached_stationary: &mut Option<Option<scene_cache::Snapshot>>,
    ) -> Option<BackdropPatch> {
        let comp = self.direct_composition.as_mut()?;
        let tree = comp.charts.tree.as_ref()?;
        let next = key(scene, self.width, self.height, background)?;
        if tree.key == next
            || tree.key.boundary != next.boundary
            || tree.key.size != next.size
            || tree.key.opaque != next.opaque
            || comp.charts.unavailable
            || comp.charts.standard_sdr != Some(true)
            || tree.bar_count != scene.retained_bars.len()
            || comp.charts.output.is_none()
            || !tree
                .layers
                .iter()
                .all(|layer| layer.compatible(scene, &self.fresh))
        {
            return None;
        }
        let stationary = match cached_stationary.take() {
            Some(cached) => cached?,
            None => scene_cache::Snapshot::stationary(scene)?,
        };
        if let Some(patch) =
            foreground::OverlayPatch::plan(scene, tree, self.resources.as_ref()?, next, &self.fresh)
        {
            return Some(BackdropPatch {
                key: next,
                stationary,
                rect: patch.backdrop.unwrap_or_default(),
                overlay: Some(patch),
            });
        }
        if comp.charts.software_device && tree.overlay.is_some() {
            // Rebuild the split foreground and retire any promoted dots
            // together when the ordinary overlay repair could not match.
            *cached_stationary = Some(Some(stationary));
            return None;
        }
        let Some(scene_cache::Repair::Region(rect)) = tree
            .stationary
            .as_ref()
            .and_then(|prev| stationary.repair(prev, self.width, self.height, &self.fresh))
        else {
            *cached_stationary = Some(Some(stationary));
            return None;
        };
        if !backdrop_patch_clear(rect, &tree.clips, tree.overlay_bounds) {
            *cached_stationary = Some(Some(stationary));
            return None;
        }
        Some(BackdropPatch {
            key: next,
            stationary,
            rect,
            overlay: None,
        })
    }

    pub(super) fn patch_chart_backdrop(
        &mut self,
        scene: &Scene,
        background: WindowBackgroundAppearance,
        patch: BackdropPatch,
    ) -> Result<bool> {
        if let Some(overlay) = &patch.overlay {
            if overlay.backdrop.is_none() {
                // The planner matched the retained prefix. The back buffer and
                // its damage history still describe the last frame drawn there.
                let r = self.resources.as_mut().context("chart foreground prefix")?;
                r.prefix_key = Some((patch.key.revision, patch.key.boundary, patch.key.opaque));
            }
            if self.resources.as_ref().and_then(|r| r.prefix_key)
                != Some((patch.key.revision, patch.key.boundary, patch.key.opaque))
            {
                return Ok(false);
            }
            let mut surface = self
                .direct_composition
                .as_mut()
                .and_then(|c| c.charts.tree.as_mut())
                .and_then(|t| t.overlay.take())
                .context("chart foreground overlay")?;
            let updated = match surface.readouts.place(self, &overlay.dots) {
                Ok(()) => self
                    .patch_chart_overlay(overlay, scene, &mut surface)
                    .map(|()| true),
                Err(error) => {
                    // Present the complete frame, then keep using chart layers with
                    // the readouts painted into their ordinary foreground.
                    log::warn!("Preparing optional chart readouts: {error:#}");
                    self.direct_composition
                        .as_mut()
                        .context("chart compositor")?
                        .charts
                        .readouts_unavailable = true;
                    Ok(false)
                }
            };
            self.direct_composition
                .as_mut()
                .and_then(|c| c.charts.tree.as_mut())
                .context("chart foreground tree")?
                .overlay = Some(surface);
            if !updated? {
                return Ok(false);
            }
        }
        let comp = self
            .direct_composition
            .as_mut()
            .context("chart backdrop composition")?;
        let output = comp
            .charts
            .output
            .as_ref()
            .context("chart backdrop output")?;
        if patch.rect.left < patch.rect.right && patch.rect.top < patch.rect.bottom {
            let r = self
                .resources
                .as_mut()
                .context("chart backdrop resources")?;
            if let Some(damage) = &mut r.backdrop_damage {
                damage.add(patch.rect);
            }
            let source = if patch.overlay.is_some() {
                r.prefix.as_ref()
            } else {
                r.render_target.as_ref()
            }
            .context("chart backdrop source")?;
            output.bitmap.copy(
                self.devices.as_ref().context("chart backdrop device")?,
                source,
                Some(patch.rect),
                None,
            )?;
        }
        let tree = comp.charts.tree.as_mut().context("chart backdrop tree")?;
        if let Some(patch) = patch.overlay {
            tree.overlay
                .as_mut()
                .context("chart foreground overlay")?
                .ink = patch.ink;
        } else {
            // An ordinary patch can bake detached foreground ink into the backdrop.
            tree.overlay = None;
        }
        if comp.charts.dynamic_budget == Some(tree.key) {
            comp.charts.dynamic_budget = Some(patch.key);
        }
        if comp.charts.skipped == Some(tree.key) {
            comp.charts.skipped = Some(patch.key);
        }
        tree.key = patch.key;
        tree.stationary = Some(patch.stationary);
        let mut comp = self
            .direct_composition
            .take()
            .context("chart backdrop commit")?;
        let updated = self.update_chart_tree_with(scene, background, &mut comp, true, &mut None);
        self.direct_composition = Some(comp);
        let updated = updated?;
        if updated {
            crate::frame_trace::record(
                15,
                (patch.rect.right - patch.rect.left) as u64
                    * (patch.rect.bottom - patch.rect.top) as u64,
            );
        }
        Ok(updated)
    }

    /// A cached tree and its next fully painted frame must enter the same
    /// compositor transaction stream. Reattaching the flip chain here can
    /// expose its last presented chart position for one refresh.
    pub(super) fn present_chart_frame(&mut self, scene: &Scene, uploaded: bool) -> Result<bool> {
        let Some(comp) = &mut self.direct_composition else {
            return Ok(false);
        };
        let Some(output) = &comp.charts.output else {
            return Ok(false);
        };
        // Hand the tree's last position to a complete frame atomically. Once
        // flat, present scrolling rows on the flip chain instead of copying
        // every dirty region into a second compositor bitmap on every frame.
        if self.scroll_blocks_charts && !comp.charts.moving_tree() {
            return Ok(false);
        }
        if comp.charts.unavailable
            || comp.charts.handoff_due(uploaded)
            || comp.charts.standard_sdr != Some(true)
            || output.size != (self.width, self.height)
            || !scene.surfaces.is_empty()
            || !scene
                .polychrome_sprites
                .iter()
                .any(|s| s.pad == PolychromeSprite::IN_SCENE_AREA_FILTER)
        {
            return Ok(false);
        }
        let r = self
            .resources
            .as_mut()
            .context("missing chart frame resources")?;
        let source = r
            .render_target
            .as_ref()
            .context("missing completed chart frame")?;
        let devices = self
            .devices
            .as_ref()
            .context("missing chart frame device")?;
        let tree = comp.charts.tree.as_mut();
        let previous = tree.as_ref().map(|t| t.key);
        // The tree's backing contains just the prefix. A second flat frame
        // can update the dirty regions of the preceding completed frame.
        let suffix = if output.bitmap.tracks_damage()
            && matches!(r.last, Some(Last::Cached { .. }))
            && r.prefix_key.is_some_and(|k| k.0 == scene.paint_revision)
            && r.suffix_snapshot.is_some()
        {
            r.suffix_damage
                .as_ref()
                .map(|rects| Damage::Rects(rects.clone()))
        } else {
            None
        };
        // A complete cached frame is the clean prefix plus its entire suffix.
        // Cover both the bitmap's old differences and the new suffix before
        // detaching the moving visuals in this commit.
        let mut changed = r.backdrop_damage.take();
        if let (Some(prior), Some(now)) = (&mut changed, &suffix) {
            prior.extend(now);
        } else {
            changed = None;
        }
        let dirty = if tree.is_none() {
            r.present_dirty.as_deref()
        } else {
            output.bitmap.partial(changed.as_ref())
        };
        output.bitmap.trace_copy("flat", dirty);
        crate::frame_trace::record(29, dirty.map_or(0, |d| d.len() as u64));
        if let Some(dirty) = dirty {
            for rect in dirty {
                output.bitmap.copy(devices, source, Some(*rect), None)?;
            }
        } else {
            output.bitmap.copy(devices, source, None, None)?;
        }
        crate::frame_trace::record(30, 0);
        unsafe {
            if let Some(tree) = tree {
                output.root.RemoveAllVisuals()?;
                output.root.SetContent(&output.bitmap.surface)?;
                if comp.charts.skipped == Some(tree.key) {
                    comp.charts.skipped = None;
                }
                // The next tree takes over these visuals: the sheets go now,
                // in this commit, as they went with the whole tree before.
                if tree.spare() {
                    tree.visuals.release_sheets(&output.bitmap.surface)?;
                }
            }
            crate::ui_activity::commit(|| comp.comp_device.Commit())?;
        }
        comp.charts
            .flat
            .get_or_insert_with(chart_output::Handoff::new)
            .committed();
        r.backdrop_damage = suffix;
        if let Some(tree) = comp.charts.tree.take() {
            let spare = tree.spare();
            comp.charts.dynamic_pool = tree
                .layers
                .into_iter()
                .filter_map(|layer| match layer.content {
                    LayerContent::Dynamic(dynamic) => Some(dynamic),
                    _ => None,
                })
                .collect();
            comp.charts.spare = spare.then_some(tree.visuals);
        }
        crate::frame_trace::record(8, u64::from(previous.is_some()));
        if diagnostics()
            && let Some(key) = previous
        {
            println!(
                "{{\"event\":\"gpu-chart-handoff\",\"revision\":{}}}",
                key.revision
            );
        }
        Ok(true)
    }

    #[cfg(test)]
    pub(super) fn prepare_dynamic_test(&mut self, scene: &Scene) {
        let charts = &mut self
            .direct_composition
            .as_mut()
            .expect("test compositor")
            .charts;
        charts.unavailable = false;
        charts.standard_sdr = Some(true);
        charts.dynamic_budget = key(
            scene,
            self.width,
            self.height,
            WindowBackgroundAppearance::Transparent,
        );
    }

    /// `batches` of `scene` drawn as a local surface whose first pixel is
    /// `bounds`' top left (`paint_foreground`).
    #[cfg(test)]
    pub(super) fn paint_local_test(
        &mut self,
        scene: &Scene,
        batches: &[PrimitiveBatch],
        bounds: RECT,
    ) -> Result<ID3D11Texture2D> {
        Ok(self
            .paint_foreground(scene, batches, bounds, None, None)?
            .texture)
    }

    #[cfg(test)]
    pub(super) fn dynamic_test_texture(&self) -> Option<(RECT, ID3D11Texture2D)> {
        self.direct_composition
            .as_ref()?
            .charts
            .tree
            .as_ref()?
            .layers
            .iter()
            .find_map(|layer| match &layer.content {
                LayerContent::Dynamic(d) => Some((d.rect, d.scratch.as_ref()?.texture.clone())),
                _ => None,
            })
    }

    pub fn release_hidden_chart_layers(&mut self) -> Result<bool> {
        self.atlas.finish_page_updates(false);
        if let Some(resources) = self.resources.as_mut() {
            resources.depth_stencil_view = None;
        }
        self.retired = None;
        self.local = Scene::default();
        self.local_batches = Vec::new();
        self.scroll_seen = Default::default();
        self.scroll_seq = 0;
        self.scroll_blocks_charts = false;
        self.scroll_blocks_until = None;
        self.fresh = Default::default();
        self.globals.batch_params.release_idle();
        if let Some(devices) = &self.devices {
            unsafe {
                // The bindings would otherwise keep the depth buffer and the
                // path buffers (t4-t5) alive after the views are dropped.
                devices.device_context.OMSetRenderTargets(None, None);
                devices
                    .device_context
                    .VSSetShaderResources(0, Some(&[None, None, None, None, None, None]));
                devices
                    .device_context
                    .PSSetShaderResources(0, Some(&[None, None, None, None, None, None]));
            }
            self.pipelines.shrink_idle(&devices.device)?;
        }
        if let Some(r) = self.resources.as_mut() {
            // Drop cached full-window prefix/scroll textures and CPU snapshots
            // regardless of whether chart layers ran on the last visible page.
            r.prefix_view = None;
            r.prefix = None;
            r.spare = Vec::new();
            r.scroll_scratch = Default::default();
            r.forget();
        }
        let Some(comp) = &mut self.direct_composition else {
            return Ok(self.swapchain_bind_pending);
        };
        comp.flat = None;
        // A full paint just before hiding may already have detached the tree.
        // Its releases still need to reach the compositor before the idle period.
        comp.charts.backdrop_scan = None;
        comp.charts.foreground = None;
        comp.charts.foreground_overlay = None;
        let had_overlay = comp.overlay.is_some();
        let need_force_render = comp.charts.used_since_hide || comp.charts.active() || had_overlay;
        if comp.charts.active() || had_overlay {
            unsafe {
                comp.comp_target.SetRoot(comp.swap_visual.as_ref())?;
                crate::ui_activity::commit(|| comp.comp_device.Commit())?;
            }
            if let Some(r) = self.resources.as_mut() {
                r.frames.showing_again();
            }
        }
        comp.overlay = None;
        comp.charts.deactivate();
        comp.charts.release_surface_pool("hidden");
        comp.charts.bars = Vec::new();
        comp.charts.dynamic_pool = Vec::new();
        comp.charts
            .commit_surface_releases(&comp.comp_device, need_force_render)?;
        comp.charts.used_since_hide = false;
        Ok(need_force_render)
    }

    #[cfg(test)]
    pub(super) fn update_chart_tree(
        &mut self,
        scene: &Scene,
        background: WindowBackgroundAppearance,
    ) -> Result<bool> {
        self.update_chart_tree_cached(scene, background, &mut None)
    }

    pub(super) fn update_chart_tree_cached(
        &mut self,
        scene: &Scene,
        background: WindowBackgroundAppearance,
        cached_stationary: &mut Option<Option<scene_cache::Snapshot>>,
    ) -> Result<bool> {
        self.release_expired_scroll_copy(std::time::Instant::now());
        let Some(mut comp) = self.direct_composition.take() else {
            return Ok(false);
        };
        let result =
            self.update_chart_tree_with(scene, background, &mut comp, false, cached_stationary);
        self.direct_composition = Some(comp);
        result
    }

    fn update_chart_tree_with(
        &mut self,
        scene: &Scene,
        background: WindowBackgroundAppearance,
        comp: &mut DirectComposition,
        commit_background: bool,
        cached_stationary: &mut Option<Option<scene_cache::Snapshot>>,
    ) -> Result<bool> {
        let Some(tree) = &mut comp.charts.tree else {
            return Ok(false);
        };
        let Some(next_key) = key(scene, self.width, self.height, background) else {
            return Ok(false);
        };
        if comp.charts.unavailable || comp.charts.standard_sdr != Some(true) {
            return Ok(false);
        }
        if tree.bar_count != scene.retained_bars.len() {
            comp.charts.skipped = None;
            return Ok(false);
        }
        if !tree
            .layers
            .iter()
            .all(|layer| layer.compatible(scene, &self.fresh))
        {
            return Ok(false);
        }
        if tree.key != next_key {
            if tree.key.boundary != next_key.boundary
                || tree.key.size != next_key.size
                || tree.key.opaque != next_key.opaque
            {
                return Ok(false);
            }
            let current_stationary = scene_cache::Snapshot::stationary(scene);
            let matched = tree
                .stationary
                .as_ref()
                .zip(current_stationary.as_ref())
                .is_some_and(|(a, b)| b.matches(a, &self.fresh));
            if !matched {
                *cached_stationary = Some(current_stationary);
                return Ok(false);
            }
            if comp.charts.dynamic_budget == Some(tree.key) {
                comp.charts.dynamic_budget = Some(next_key);
            }
            if comp.charts.skipped == Some(tree.key) {
                comp.charts.skipped = Some(next_key);
            }
            tree.key = next_key;
            if let Some(r) = &mut self.resources {
                r.prefix_key = Some((next_key.revision, next_key.boundary, next_key.opaque));
            }
            crate::frame_trace::record(14, 1);
        }
        if comp.charts.dynamic_budget != Some(tree.key)
            && tree
                .layers
                .iter()
                .any(|l| matches!(l.content, LayerContent::Dynamic(_)))
            && tree.layers.iter().all(|l| match &l.content {
                LayerContent::Dynamic(d) => supported_image(&scene.polychrome_sprites[d.index]),
                _ => true,
            })
        {
            comp.charts.skipped = None;
            return Ok(false);
        }
        let mut changed = false;
        let mut dynamic_pixels = 0u64;
        for layer in &mut tree.layers {
            if let LayerContent::Dynamic(dynamic) = &mut layer.content {
                let sprite = scene.polychrome_sprites[dynamic.index];
                if sprite.bounds != dynamic.painted {
                    let prefix = self
                        .resources
                        .as_ref()
                        .and_then(|r| r.prefix.clone())
                        .context("dynamic chart prefix")?;
                    let batches = [PrimitiveBatch::PolychromeSprites {
                        texture_id: sprite.tile.texture_id,
                        range: dynamic.index..dynamic.index + 1,
                    }];
                    let scratch = self.paint_foreground(
                        scene,
                        &batches,
                        dynamic.rect,
                        dynamic.scratch.take(),
                        Some(&prefix),
                    )?;
                    copy_dynamic_surface(
                        &dynamic.bitmap,
                        self.devices.as_ref().context("dynamic chart device")?,
                        &scratch,
                        dynamic.rect,
                    )?;
                    dynamic.scratch = Some(scratch);
                    dynamic.painted = sprite.bounds;
                    dynamic_pixels += (dynamic.rect.right - dynamic.rect.left) as u64
                        * (dynamic.rect.bottom - dynamic.rect.top) as u64;
                    changed = true;
                }
            }
        }
        changed |= place_layers(&mut tree.layers, &mut tree.visuals.shift, scene)?;
        if dynamic_pixels > 0 {
            crate::frame_trace::record(9, dynamic_pixels);
        }
        if changed || commit_background {
            unsafe {
                crate::ui_activity::commit(|| comp.comp_device.Commit())?;
            }
        }
        Ok(true)
    }

    #[cfg(test)]
    pub(super) fn install_chart_tree(
        &mut self,
        scene: &Scene,
        background: WindowBackgroundAppearance,
    ) -> Result<bool> {
        self.install_chart_tree_cached(scene, background, &mut None)
    }

    pub(super) fn install_chart_tree_cached(
        &mut self,
        scene: &Scene,
        background: WindowBackgroundAppearance,
        cached_stationary: &mut Option<Option<scene_cache::Snapshot>>,
    ) -> Result<bool> {
        let Some(mut comp) = self.direct_composition.take() else {
            return Ok(false);
        };
        let result = self.install_chart_tree_with(scene, background, &mut comp, cached_stationary);
        self.direct_composition = Some(comp);
        result
    }

    fn install_chart_tree_with(
        &mut self,
        scene: &Scene,
        background: WindowBackgroundAppearance,
        comp: &mut DirectComposition,
        cached_stationary: &mut Option<Option<scene_cache::Snapshot>>,
    ) -> Result<bool> {
        let Some(key) = key(scene, self.width, self.height, background) else {
            comp.charts.admission("no-boundary", 0, 0);
            return Ok(false);
        };
        static FORCE_DYNAMIC: OnceLock<bool> = OnceLock::new();
        if *FORCE_DYNAMIC.get_or_init(|| {
            std::env::var_os("ARGUS_GPUI_TEST_DYNAMIC_CHARTS").is_some()
                && std::env::args_os().any(|arg| arg == "--test")
        }) {
            comp.charts.dynamic_budget = Some(key);
        }
        if comp.charts.unavailable {
            comp.charts.admission("policy-or-device", 0, 0);
            return Ok(false);
        }
        if comp.charts.skipped == Some(key) {
            return Ok(false);
        }
        comp.charts.skipped = Some(key);
        if !*comp
            .charts
            .standard_sdr
            .get_or_insert_with(|| standard_sdr_window(self.hwnd))
        {
            comp.charts.admission("display-not-sdr", 0, 0);
            return Ok(false);
        }
        let r = self.resources.as_ref().context("missing chart resources")?;
        if r.prefix_key != Some((key.revision, key.boundary, key.opaque)) {
            comp.charts.admission("prefix-not-ready", 0, 0);
            return Ok(false);
        }
        let prefix = r.prefix.as_ref().context("chart background")?.clone();
        let prefix_view = r.prefix_view.as_ref().context("chart prefix view")?.clone();
        let prefix_generation = r.prefix_generation;
        let batches = split_batches(scene, Some(key.boundary.order));
        // Draw orders are spatial levels: unrelated later charts can have a
        // higher order than a tooltip. Only overlapping ink constrains hoisting.
        let (suffix, foreground_batches) = separate_foreground(
            scene,
            batches
                .into_iter()
                .skip_while(|b| !key.boundary.starts_suffix(scene, b))
                .collect(),
        );
        if diagnostics() && !foreground_batches.is_empty() {
            let kinds = foreground_batches
                .iter()
                .map(|b| match b {
                    PrimitiveBatch::Shadows(_) => "shadow",
                    PrimitiveBatch::Quads(_) => "quad",
                    PrimitiveBatch::Paths(_) => "path",
                    PrimitiveBatch::Underlines(_) => "underline",
                    PrimitiveBatch::MonochromeSprites { .. } => "mono",
                    PrimitiveBatch::SubpixelSprites { .. } => "lcd",
                    PrimitiveBatch::PolychromeSprites { .. } => "image",
                    PrimitiveBatch::NativeViews(_) => "native-view",
                    PrimitiveBatch::Surfaces(_) => "surface",
                })
                .collect::<Vec<_>>();
            let orders = foreground_batches
                .iter()
                .map(|b| batch_last_order(scene, b))
                .collect::<Vec<_>>();
            let moving = suffix
                .iter()
                .map(|b| batch_last_order(scene, b))
                .collect::<Vec<_>>();
            println!(
                "{{\"event\":\"gpu-chart-foreground-plan\",\"kinds\":{kinds:?},\"orders\":{orders:?},\"movingOrders\":{moving:?}}}"
            );
        }
        let Some(foreground) =
            foreground::plan(scene, &suffix, &foreground_batches, self.width, self.height)
        else {
            comp.charts.admission("foreground-order", 0, 0);
            if diagnostics() {
                println!(
                    "{{\"event\":\"gpu-chart-foreground-reject\",\"reason\":\"paint-order-or-type\"}}"
                );
            }
            return Ok(false);
        };
        let software_readout = comp.charts.software_device
            && foreground.detached.is_none()
            && foreground.near.is_some()
            && readout::has_marker(scene, &foreground_batches);
        let foreground_rect = foreground.paint_bounds(
            software_readout || (comp.charts.grouped_foreground && !comp.charts.software_device),
            self.width,
            self.height,
        );
        if foreground_rect.is_none() {
            comp.charts.foreground = None;
            comp.charts.foreground_overlay = None;
            comp.charts.grouped_foreground = false;
        } else {
            comp.charts.dynamic_pool.clear();
        }
        let mut bar_keys = Vec::new();
        let mut dynamic_images = std::collections::BTreeSet::new();
        let mut dynamic_bytes = 0u64;
        // Text over a curve splits its backdrop into many narrow columns, each
        // stored at every eighth-pixel phase. On the process overview that is
        // ten times the surface of curves over a uniform backdrop, and the
        // software rasterizer draws all of it again for each sample. As one
        // layer above the group, the foreground leaves the curves one backdrop.
        let mut grouped_foreground = comp.charts.software_device && foreground_rect.is_some();
        let mut images = 0;
        let mut image_bytes = 0u64;
        let mut untrimmed_bytes = 0u64;
        let mut image_rows = Vec::new();
        let mut masks = Vec::new();
        let mut marked_masks = Vec::new();
        let mut scan_regions = Vec::new();
        for b in &suffix {
            match b {
                PrimitiveBatch::PolychromeSprites { range, .. } => {
                    for i in range.clone() {
                        let s = &scene.polychrome_sprites[i];
                        let dynamic = foreground_rect.is_none()
                            && dynamic_image_supported(s)
                            && (!supported_image(s) || comp.charts.dynamic_budget == Some(key));
                        if (!supported_image(s) && !dynamic)
                            || self.atlas.get_texture_view(s.tile.texture_id).is_none()
                            || (foreground_rect.is_some()
                                && s.pad != PolychromeSprite::IN_SCENE_AREA_FILTER)
                        {
                            comp.charts.admission(
                                "incompatible-image",
                                s.bounds.size.height.0.to_bits() as u64,
                                s.tile.bounds.size.height.0 as u64,
                            );
                            // A rescale keeps its scene revision. Retry promotion
                            // when the eased image returns to its native density.
                            if s.pad == PolychromeSprite::IN_SCENE_AREA_FILTER
                                && (s.bounds.size.height.0 * 2.
                                    - s.tile.bounds.size.height.0 as f32)
                                    .abs()
                                    >= 0.01
                            {
                                comp.charts.skipped = None;
                            }
                            return Ok(false);
                        }
                        let mut rows = filtered_rows(
                            s.bounds.top().0,
                            s.bounds.size.height.0,
                            s.tile.bounds.size.height.0 as u32,
                            self.atlas.chart_rows(&s.tile),
                        );
                        let mut mask = clip(s.content_mask.bounds, self.width, self.height);
                        if dynamic && mask.left < mask.right && mask.top < mask.bottom {
                            let w = (mask.right - mask.left) as u64;
                            let h = (mask.bottom - mask.top) as u64;
                            dynamic_bytes +=
                                (w.next_multiple_of(16) * h.next_multiple_of(16) + w * h) * 4;
                            dynamic_images.insert(i);
                            marked_masks.push(masks.len());
                            scan_regions.push((i, mask));
                            masks.push(mask);
                            image_rows.push(0..h as u32);
                            images += 1;
                            continue;
                        }
                        if s.pad == PolychromeSprite::IN_SCENE_AREA_FILTER {
                            // Interaction/full paints use the same source-over operation in the
                            // scene. Promote only pixels that we can finish on an opaque backdrop.
                            static DISABLED: OnceLock<bool> = OnceLock::new();
                            if *DISABLED.get_or_init(|| {
                                std::env::var_os("ARGUS_GPUI_DISABLE_CHART_BACKDROP_CACHE")
                                    .is_some()
                            }) {
                                comp.charts.admission("backdrop-disabled", 0, 0);
                                return Ok(false);
                            }
                            let top = (s.bounds.top().0 - 0.5).ceil() as i32;
                            rows.start = rows.start.max(mask.top.saturating_sub(top).max(0) as u32);
                            rows.end = rows.end.min(mask.bottom.saturating_sub(top).max(0) as u32);
                            if rows.start > rows.end || mask.left >= mask.right {
                                rows = 0..0;
                            }
                            if !rows.is_empty() {
                                mask.top = top + rows.start as i32;
                                mask.bottom = top + rows.end as i32;
                                marked_masks.push(masks.len());
                                scan_regions.push((i, mask));
                            }
                        } else {
                            let width = 2 * s.tile.bounds.size.width.0 as u64 + 1;
                            image_bytes += width * u64::from(rows.end - rows.start) * 8;
                            let full_height = (s.bounds.bottom().0 - 0.5).ceil()
                                - (s.bounds.top().0 - 0.5).ceil();
                            untrimmed_bytes += width * full_height as u64 * 8;
                        }
                        masks.push(if rows.is_empty() {
                            RECT::default()
                        } else {
                            mask
                        });
                        images += usize::from(!rows.is_empty());
                        image_rows.push(rows);
                    }
                }
                PrimitiveBatch::Quads(range) => {
                    for i in range.clone() {
                        let Some(bar) = scene.retained_bars.get(&i) else {
                            return Ok(false);
                        };
                        let Some(k) = BarKey::new(*bar, &scene.quads[i]) else {
                            return Ok(false);
                        };
                        let region = Bounds::from_corners(
                            point(bar.bounds.left(), ScaledPixels(bar.ceiling.0.floor())),
                            bar.bounds.bottom_right(),
                        );
                        let bar_clip = clip(
                            region.intersect(&scene.quads[i].content_mask.bounds),
                            self.width,
                            self.height,
                        );
                        if foreground_rect.is_some_and(|f| {
                            f.left < bar_clip.right
                                && bar_clip.left < f.right
                                && f.top < bar_clip.bottom
                                && bar_clip.top < f.bottom
                        }) {
                            grouped_foreground = true;
                        }
                        masks.push(clip(
                            region.intersect(&scene.quads[i].content_mask.bounds),
                            self.width,
                            self.height,
                        ));
                        if !bar_keys.contains(&k) {
                            bar_keys.push(k);
                        }
                    }
                }
                _ => return Ok(false),
            }
        }
        let Some(chart_bounds) = masks
            .iter()
            .copied()
            .filter(|r| r.left < r.right && r.top < r.bottom)
            .reduce(|a, b| RECT {
                left: a.left.min(b.left),
                top: a.top.min(b.top),
                right: a.right.max(b.right),
                bottom: a.bottom.max(b.bottom),
            })
        else {
            comp.charts.admission("empty-chart-clips", 0, 0);
            return Ok(false);
        };
        // On the software rasterizer, a grouped foreground's layer covers only
        // the chart clips, where moving ink lies under it. Elsewhere the
        // backdrop holds the foreground, composed as the strips compose it:
        // the frame matches a complete paint there, and a backdrop patch
        // outside the clips keeps it. Graphics cards keep one overlay over
        // the entire foreground when that placement wins.
        let foreground_split = foreground_rect
            .filter(|_| grouped_foreground && comp.charts.software_device)
            .and_then(|f| split_by_clips(f, &masks, MAX_FOREGROUND_PIECES));
        // The backdrop scan below rejects any non-opaque pixel under these
        // sheets. With no translucent bars or foreground to blend, their
        // final BGRA colours can be placed directly over the root bitmap.
        let opaque_sheets = !comp.charts.software_device
            && foreground_rect.is_none()
            && bar_keys.is_empty()
            && dynamic_images.is_empty()
            && images == scan_regions.len()
            && i64::from(chart_bounds.right - chart_bounds.left)
                * i64::from(chart_bounds.bottom - chart_bounds.top)
                >= 1024 * 1024;
        let has_group = comp.swap_visual.is_some() && !opaque_sheets;
        let inline_area = ChartArea::new(chart_bounds, foreground_rect, false, false, has_group);
        let overlay_area = ChartArea::new(
            chart_bounds,
            foreground_rect,
            true,
            foreground_split.is_some(),
            has_group,
        );
        let mut placement = if grouped_foreground {
            overlay_area
        } else {
            inline_area
        };
        let bar_bytes = bar_keys.iter().map(|k| k.bytes()).sum::<u64>();
        let devices = self.devices.clone().context("missing chart device")?;
        let common_bytes =
            bar_bytes + u64::from(self.width) * u64::from(self.height) * 4 + dynamic_bytes;
        let budget = comp.charts.tree_budget;
        let available = budget.saturating_sub(common_bytes + image_bytes);
        let inline_admission = if comp.charts.software_device {
            None
        } else {
            foreground.inline_admission(chart_bounds, has_group, available)
        };
        if common_bytes + placement.bytes() > budget
            || inline_admission.is_some_and(|area| grouped_foreground || area.bytes() > available)
        {
            comp.charts
                .admission("minimum-storage", common_bytes + placement.bytes(), budget);
            return Ok(false);
        }
        let factory = comp.charts.surface_factory(
            &comp.comp_device,
            devices
                .dxgi_device
                .as_ref()
                .context("missing chart DXGI device")?,
            self.width,
            self.height,
        );
        if !comp.charts.used_since_hide {
            comp.charts.charge("factory");
        }
        if foreground_rect.is_some()
            && !comp
                .charts
                .foreground
                .as_ref()
                .is_some_and(|(k, _)| *k == key)
        {
            let previous = comp.charts.foreground.take().map(|(_, f)| f);
            let surface = self.paint_foreground(
                scene,
                &foreground_batches,
                foreground_rect.context("foreground bounds")?,
                previous,
                None,
            )?;
            comp.charts.foreground = Some((key, surface));
        }
        let foreground_origin = comp
            .charts
            .foreground
            .as_ref()
            .map(|(_, f)| f.origin)
            .unwrap_or_default();
        let prepare_overlay = |charts: &mut ChartComposition| -> Result<()> {
            if charts
                .foreground_overlay
                .as_ref()
                .is_some_and(|(k, _)| *k == key)
            {
                return Ok(());
            }
            let f = charts.foreground.as_ref().context("foreground texture")?;
            let bounds = foreground_rect.context("foreground bounds")?;
            let source = D3D11_BOX {
                left: 0,
                top: 0,
                front: 0,
                right: (bounds.right - bounds.left) as u32,
                bottom: (bounds.bottom - bounds.top) as u32,
                back: 1,
            };
            let bitmap = surface(
                &factory,
                &devices,
                source.right,
                source.bottom,
                RENDER_TARGET_FORMAT,
                DXGI_ALPHA_MODE_PREMULTIPLIED,
                |target, at| unsafe {
                    devices.device_context.CopySubresourceRegion(
                        target,
                        0,
                        at.x as u32,
                        at.y as u32,
                        0,
                        &f.1.texture,
                        0,
                        Some(&source),
                    );
                    Ok(())
                },
            )?;
            charts.foreground_overlay = Some((key, bitmap));
            Ok(())
        };
        let foreground_view = comp.charts.foreground.as_ref().map(|(_, f)| f.view.clone());
        // A grouped foreground stays out of the strips and their scan.
        let scan_foreground = foreground_view.as_ref().filter(|_| !grouped_foreground);
        let mut plans = backdrop::ImagePlans::default();
        if comp.charts.filter.is_none() {
            comp.charts.filter = Some(Filter::new(&devices.device)?);
        }
        if !scan_regions.is_empty() {
            // Only earlier ink could be erased by an opaque strip. Later bars
            // still blend over the chart in their original paint order.
            for &i in &marked_masks {
                let a = masks[i];
                if masks[..i].iter().any(|b| {
                    a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom
                }) {
                    comp.charts.admission("earlier-moving-ink", 0, 0);
                    if diagnostics() {
                        println!(
                            "{{\"event\":\"gpu-chart-backdrop-limit\",\"reason\":\"earlier-ink\"}}"
                        );
                    }
                    return Ok(false);
                }
            }
            let ChartComposition {
                ref filter,
                ref mut backdrop_scan,
                ref mut scan_pool,
                ..
            } = comp.charts;
            let filter = filter.as_ref().context("chart filter")?;
            // A moving readout starts a new paint before the previous scan
            // returns. Its bare columns still describe the exact same prefix
            // pixels. Paint today's foreground separately when it fits.
            let bare_scan = backdrop_scan.as_ref().is_some_and(|s| {
                s.key != key
                    && s.key.size == key.size
                    && s.key.opaque == key.opaque
                    && s.prefix_generation == prefix_generation
                    && s.regions == scan_regions
                    && foreground.detached.is_none()
                    && (!comp.charts.software_device || (software_readout && !s.with_foreground))
                    && overlay_area.bytes() <= available
            });
            if !bare_scan
                && !backdrop_scan.as_ref().is_some_and(|s| {
                    s.key == key
                        && s.regions == scan_regions
                        && s.prefix_generation == prefix_generation
                        && s.with_foreground == scan_foreground.is_some()
                })
            {
                *backdrop_scan = Some(backdrop::Scan::start(
                    key,
                    prefix_generation,
                    scan_regions,
                    &devices,
                    filter,
                    &prefix_view,
                    scan_foreground,
                    foreground_origin,
                    scan_pool,
                )?);
            }
            let retain_bands =
                !comp.charts.software_device && large_window(self.width, self.height);
            let result = backdrop_scan
                .as_ref()
                .context("chart backdrop scan")?
                .poll(&devices.device_context, retain_bands)?;
            let std::task::Poll::Ready(regions) = result else {
                comp.charts.skipped = None;
                comp.charts.admission("scan-pending", 0, 0);
                return Ok(false);
            };
            *backdrop_scan = None;
            let Some(regions) = regions else {
                comp.charts.admission("nonopaque-backdrop", 0, 0);
                if diagnostics() {
                    println!(
                        "{{\"event\":\"gpu-chart-backdrop-rejected\",\"revision\":{}}}",
                        key.revision
                    );
                }
                return Ok(false);
            };
            let base = common_bytes + image_bytes;
            let pack = |area: ChartArea, prefix_only| {
                backdrop::ImagePlans::pack(
                    &regions,
                    scene,
                    &dynamic_images,
                    prefix_only,
                    !comp.charts.sparse_unavailable,
                    budget.saturating_sub(base + area.bytes()),
                )
            };
            if bare_scan && foreground_rect.is_some() {
                placement = overlay_area;
                grouped_foreground = true;
            }
            let mut selected = pack(inline_admission.unwrap_or(placement), bare_scan);
            if bare_scan
                && grouped_foreground
                && selected
                    .as_ref()
                    .is_none_or(|p| placement.bytes() + p.bytes > available)
            {
                // The smaller inline layout needs a scan of the current ink.
                // This scan was consumed. Let this revision start its own.
                comp.charts.skipped = None;
                return Ok(false);
            }
            if inline_admission.is_some_and(|area| {
                selected
                    .as_ref()
                    .is_none_or(|p| area.bytes() + p.bytes > available)
            }) {
                comp.charts
                    .admission("foreground-budget", available, budget);
                return Ok(false);
            }
            // The bare prefix can only help where the foreground added column
            // boundaries. Its fixed allocations give a lower bound before packing.
            let inline = selected
                .as_ref()
                .map(|p| base + placement.bytes() + p.bytes);
            let was_grouped = comp.charts.grouped_foreground;
            if !bare_scan
                && scan_foreground.is_some()
                && regions.values().any(|(_, prefix)| prefix.is_some())
                && prefer_overlay(inline, base + overlay_area.bytes(), budget, was_grouped)
                && let Some(alternate) = pack(overlay_area, true)
            {
                let overlay = base + overlay_area.bytes() + alternate.bytes;
                let use_overlay = prefer_overlay(inline, overlay, budget, was_grouped);
                if diagnostics() {
                    println!(
                        "{{\"event\":\"gpu-chart-foreground-cost\",\"inlineBytes\":{},\"overlayBytes\":{overlay},\"budget\":{budget},\"preferOverlay\":{use_overlay}}}",
                        inline.unwrap_or(u64::MAX)
                    );
                }
                if use_overlay {
                    match prepare_overlay(&mut comp.charts) {
                        Ok(()) => {
                            selected = Some(alternate);
                            grouped_foreground = true;
                            placement = overlay_area;
                        }
                        Err(error) if inline.is_some_and(|n| n <= budget) => {
                            log::warn!("Creating optional chart foreground overlay: {error:#}");
                        }
                        Err(error) => return Err(error),
                    }
                }
            }
            let Some(selected) = selected else {
                comp.charts.admission("strip-limit", available, budget);
                if diagnostics() {
                    println!(
                        "{{\"event\":\"gpu-chart-backdrop-limit\",\"reason\":\"strip-count-or-width\"}}"
                    );
                }
                return Ok(false);
            };
            plans = selected;
            if retain_bands
                && bar_bytes <= MAX_BAR_BYTES
                && base + placement.bytes() + plans.bytes <= budget
            {
                plans.compact_rows(&regions, scene, grouped_foreground);
            }
        } else {
            comp.charts.backdrop_scan = None;
        }
        let backdrop::ImagePlans {
            images: mut composed,
            clips: opaque_strips,
            sparse_images,
            ..
        } = plans;
        image_bytes += plans.bytes;
        untrimmed_bytes += plans.untrimmed;
        let ChartArea {
            bounds: area,
            group_bytes,
            foreground_bytes,
        } = placement;
        let tree_bytes = image_bytes + common_bytes + placement.bytes();
        if (image_rows.is_empty() && bar_keys.is_empty())
            || bar_bytes > MAX_BAR_BYTES
            || tree_bytes > comp.charts.tree_budget
        {
            if tree_bytes > comp.charts.tree_budget
                && foreground_rect.is_none()
                && comp.charts.dynamic_budget != Some(key)
                && images > 0
            {
                comp.charts.dynamic_budget = Some(key);
                comp.charts.skipped = None;
            }
            if diagnostics() {
                println!(
                    "{{\"event\":\"gpu-chart-budget\",\"bytes\":{tree_bytes},\"limit\":{budget},\"imageBytes\":{image_bytes},\"barBytes\":{bar_bytes},\"groupBytes\":{group_bytes},\"foregroundBytes\":{foreground_bytes}}}"
                );
            }
            comp.charts.admission("tree-budget", tree_bytes, budget);
            return Ok(false);
        }
        if grouped_foreground {
            prepare_overlay(&mut comp.charts)?;
        } else {
            comp.charts.foreground_overlay = None;
        }
        comp.charts.grouped_foreground = grouped_foreground;
        let strip_foreground = foreground_view.as_ref().filter(|_| !grouped_foreground);
        let dev = &comp.comp_device;
        let charts = &mut comp.charts;
        // Reuse matching surfaces from the preceding flat-frame handoff. Drop
        // unmatched allocations before making replacements within the budget.
        let mut needed = std::collections::BTreeMap::new();
        for &i in &dynamic_images {
            let r = clip(
                scene.polychrome_sprites[i].content_mask.bounds,
                self.width,
                self.height,
            );
            *needed
                .entry((r.right - r.left, r.bottom - r.top))
                .or_insert(0usize) += 1;
        }
        charts.dynamic_pool.retain(|d| {
            let count = needed
                .entry((d.rect.right - d.rect.left, d.rect.bottom - d.rect.top))
                .or_default();
            if *count == 0 {
                false
            } else {
                *count -= 1;
                true
            }
        });
        charts.bars.retain(|(k, _)| bar_keys.contains(k));
        let filter = charts.filter.as_ref().context("chart filter")?;
        let alpha = if comp.swap_visual.is_none() {
            DXGI_ALPHA_MODE_IGNORE
        } else {
            DXGI_ALPHA_MODE_PREMULTIPLIED
        };
        let previous = charts.output.as_ref().filter(|frame| {
            (opaque_strips > 0 || !dynamic_images.is_empty()) && frame.size == key.size
        });
        let background = match previous {
            Some(frame) => frame.bitmap.clone(),
            None => WindowBitmap::new(&factory, self.width, self.height, alpha)?,
        };
        if previous.is_none() {
            charts.charge("backdrop-created");
        }
        let output = if opaque_strips == 0 && dynamic_images.is_empty() {
            None
        } else if let Some(frame) = previous {
            Some(frame.clone())
        } else {
            Some(ChartOutput {
                size: key.size,
                root: unsafe { dev.CreateVisual()? },
                bitmap: background.clone(),
            })
        };
        // Only the chart region needs an off-screen group. Keep the backdrop
        // and antialiased window corners outside it, painting each prefix pixel once.
        let viewport = RECT {
            left: 0,
            top: 0,
            right: self.width as i32,
            bottom: self.height as i32,
        };
        let mut visuals = Visuals::new(dev, charts.spare.take(), has_group.then_some(area))?;
        let backdrop = Look {
            content: &background.surface,
            linear: false,
            offset: Some((0., 0.)),
            opacity: Some(1.),
            transform: None,
        };
        if !has_group {
            visuals.root_content(&background.surface)?;
        } else {
            for outside in subtract_rect(viewport, area) {
                visuals.child(Parent::Root, outside, backdrop)?;
            }
            visuals.child(Parent::Group, area, backdrop)?;
            visuals.attach_group()?;
        }
        let mut layers = Vec::new();
        let opaque_images = composed.len() + dynamic_images.len();
        let dynamic_count = dynamic_images.len();
        let mut image_sheets = 0;
        let mut visual_count = 0;
        let chart_clips = masks.clone();
        let mut image_rows = image_rows.into_iter();
        let mut masks = masks.into_iter();
        for b in suffix {
            match b {
                PrimitiveBatch::PolychromeSprites { range, .. } => {
                    for i in range.clone() {
                        let s = &scene.polychrome_sprites[i];
                        let rows = image_rows.next().context("missing chart rows")?;
                        let mask = masks.next().context("missing chart clip")?;
                        if rows.is_empty() {
                            continue;
                        }
                        if dynamic_images.contains(&i) {
                            let batches = [PrimitiveBatch::PolychromeSprites {
                                texture_id: s.tile.texture_id,
                                range: i..i + 1,
                            }];
                            let previous = charts
                                .dynamic_pool
                                .iter()
                                .position(|d| {
                                    d.rect.right - d.rect.left == mask.right - mask.left
                                        && d.rect.bottom - d.rect.top == mask.bottom - mask.top
                                })
                                .map(|i| charts.dynamic_pool.swap_remove(i));
                            let (prior_scratch, prior_bitmap) =
                                previous.map_or((None, None), |d| (d.scratch, Some(d.bitmap)));
                            let scratch = self.paint_foreground(
                                scene,
                                &batches,
                                mask,
                                prior_scratch,
                                Some(&prefix),
                            )?;
                            let bitmap = match prior_bitmap {
                                Some(bitmap) => bitmap,
                                None => factory.surface(
                                    (mask.right - mask.left) as u32,
                                    (mask.bottom - mask.top) as u32,
                                    RENDER_TARGET_FORMAT,
                                    DXGI_ALPHA_MODE_PREMULTIPLIED,
                                )?,
                            };
                            copy_dynamic_surface(&bitmap, &devices, &scratch, mask)?;
                            visuals.child(
                                Parent::Group,
                                mask,
                                Look {
                                    content: &bitmap,
                                    linear: false,
                                    offset: Some((mask.left as f32, mask.top as f32)),
                                    opacity: Some(1.),
                                    transform: None,
                                },
                            )?;
                            layers.push(Layer {
                                position: None,
                                base: None,
                                content: LayerContent::Dynamic(DynamicImage {
                                    index: i,
                                    template: *s,
                                    rect: mask,
                                    bitmap,
                                    scratch: Some(scratch),
                                    painted: s.bounds,
                                }),
                            });
                            image_sheets += 1;
                            visual_count += 1;
                            continue;
                        }
                        let backdrop::Plan {
                            mut strips,
                            corrections: extra,
                        } = composed.remove(&i).unwrap_or_default();
                        let samples = strips
                            .iter()
                            .find(|s| s.stride == 0)
                            .map_or(4., |s| s.samples as f32);
                        let has_moving = strips.is_empty()
                            || strips.iter().any(|s| s.stride == 0)
                            || !extra.is_empty();
                        let (transform, moving, phases) = if has_moving {
                            let chart_skeleton::LayerMotion {
                                transform,
                                moving,
                                phases,
                            } = visuals.motion(extra.first().map(|strip| strip.stride as f32))?;
                            let phases = phases.map(|(stride, own, moving)| PhaseMotion {
                                transform: own,
                                moving,
                                reference_x: s.bounds.left().0.round(),
                                stride,
                            });
                            (Some(transform), Some(moving), phases)
                        } else {
                            (None, None, None)
                        };
                        let mut lanes = Vec::new();
                        let mut attach =
                            |bitmap: &IDCompositionSurface,
                             clip: RECT,
                             offset: Option<f32>,
                             opacity: Option<f32>,
                             motion: Option<&IDCompositionTransform>| {
                                let visual = visuals.child(
                                    Parent::Group,
                                    clip,
                                    Look {
                                        content: bitmap,
                                        linear: true,
                                        offset: offset.map(|x| (x, (clip.top - mask.top) as f32)),
                                        opacity,
                                        transform: motion,
                                    },
                                )?;
                                visual_count += 1;
                                Ok::<_, anyhow::Error>(visual)
                            };
                        for sheet in backdrop::sheets(&strips) {
                            let sheet_rows = sheet.first().map_or_else(
                                || rows.clone(),
                                |strip| {
                                    let first = rows.start + (strip.clip.top - mask.top) as u32;
                                    first..first + (strip.clip.bottom - strip.clip.top) as u32
                                },
                            );
                            let bitmap = filter.image(
                                &factory,
                                &devices,
                                &self.atlas,
                                s,
                                &sheet_rows,
                                sheet,
                                &prefix_view,
                                strip_foreground,
                                foreground_origin,
                                None,
                            )?;
                            image_sheets += 1;
                            if sheet.is_empty() {
                                let moving = moving.as_ref().context("missing chart transform")?;
                                attach(&bitmap, mask, Some(0.), Some(1.), Some(moving))?;
                            } else {
                                let mut x = 0;
                                for strip in sheet {
                                    if strip.stride > 0 {
                                        let lower =
                                            attach(&bitmap, strip.clip, None, Some(1.), None)?;
                                        let upper = attach(&bitmap, strip.clip, None, None, None)?
                                            .cast()?;
                                        lanes.push(BlockLane {
                                            strip: *strip,
                                            sheet_x: x,
                                            phase: None,
                                            opacity: None,
                                            lower,
                                            upper,
                                        });
                                    } else {
                                        let moving =
                                            moving.as_ref().context("missing chart transform")?;
                                        attach(
                                            &bitmap,
                                            strip.clip,
                                            Some((strip.first as f32 - x as f32) / samples),
                                            Some(1.),
                                            Some(moving),
                                        )?;
                                    }
                                    x += strip.width;
                                }
                            }
                        }
                        if let Some(&first) = extra.first() {
                            let motion =
                                phases.as_ref().context("missing sparse chart transform")?;
                            let bitmap = match filter.image(
                                &factory,
                                &devices,
                                &self.atlas,
                                s,
                                &rows,
                                &extra,
                                &prefix_view,
                                strip_foreground,
                                foreground_origin,
                                Some(mask),
                            ) {
                                Ok(surface) => surface,
                                Err(error) => {
                                    log::warn!("Creating sparse chart columns: {error:#}");
                                    charts.sparse_unavailable = true;
                                    charts.skipped = None;
                                    return Ok(false);
                                }
                            };
                            let phase = first.phase(s.bounds.left().0.round());
                            let offset = mask.left as f32 + 0.5 - (phase + 0.5) / motion.stride;
                            attach(&bitmap, mask, Some(offset), Some(1.), Some(&motion.moving))?;
                            image_sheets += 1;
                            // All exception columns have the same phase and vertical origin.
                            strips.push(first);
                        }
                        layers.push(Layer {
                            position: None,
                            base: None,
                            content: LayerContent::Image {
                                index: i,
                                size: s.bounds.size,
                                template: *s,
                                y_phase: row_phase(s.bounds.top().0),
                                first_row: rows.start,
                                strips,
                                lanes,
                                transform,
                                samples,
                                phases,
                            },
                        });
                    }
                }
                PrimitiveBatch::Quads(range) => {
                    for i in range.clone() {
                        let q = scene.quads[i];
                        let bar = scene.retained_bars[&i];
                        let k = BarKey::new(bar, &q).context("bar geometry")?;
                        if !charts.bars.iter().any(|(key, _)| *key == k) {
                            self.pipelines.uploaded_revision = None;
                            let bitmap = bar_sheet(
                                &factory,
                                &devices,
                                &mut self.globals,
                                &mut self.pipelines.quad_pipeline,
                                k,
                                q,
                            )?;
                            charts.bars.push((k, bitmap));
                        }
                        let bitmap = &charts
                            .bars
                            .iter()
                            .find(|(key, _)| *key == k)
                            .context("bar sheet")?
                            .1;
                        let visual = visuals.child(
                            Parent::Group,
                            masks.next().context("missing bar clip")?,
                            Look {
                                content: bitmap,
                                linear: false,
                                offset: None,
                                opacity: Some(1.),
                                transform: None,
                            },
                        )?;
                        visual_count += 1;
                        layers.push(Layer {
                            position: None,
                            base: None,
                            content: LayerContent::Bar {
                                visual,
                                index: i,
                                key: k,
                                left: bar.bounds.left().0,
                                bottom: bar.bounds.bottom().0,
                            },
                        });
                    }
                }
                _ => unreachable!(),
            }
        }
        place_layers(&mut layers, visuals.shift(), scene)?;
        if previous.is_none() {
            charts.charge("sheets-drawn");
        }
        let resources = self
            .resources
            .as_mut()
            .context("chart background resources")?;
        let stale = resources
            .backdrop_damage
            .take()
            .filter(|_| previous.is_some() && background.tracks_damage());
        foreground.copy_background(
            &background,
            &devices,
            &prefix,
            resources.render_target.as_ref(),
            stale,
        )?;
        if previous.is_none() {
            charts.charge("backdrop-updated");
        }
        let mut baked = (output.is_some() && background.tracks_damage()).then_some(Damage::NONE);
        if let (Some(damage), Some(rect)) = (&mut baked, foreground.detached) {
            damage.add(rect);
        }
        if diagnostics()
            && let Some(rect) = foreground.detached
        {
            println!(
                "{{\"event\":\"gpu-chart-static-island\",\"rect\":[{},{},{},{}],\"revision\":{}}}",
                rect.left, rect.top, rect.right, rect.bottom, key.revision
            );
        }
        // The backdrop holds the foreground wherever its own layer does not.
        let (overlay, composed_foreground) = match (&foreground_split, foreground_rect) {
            (Some((inside, outside)), _) => (inside.clone(), outside.clone()),
            (None, Some(bounds)) if grouped_foreground => (vec![bounds], Vec::new()),
            (None, Some(bounds)) => (Vec::new(), vec![bounds]),
            (None, None) => (Vec::new(), Vec::new()),
        };
        if let Some(view) = foreground_view.as_ref() {
            for &rect in &composed_foreground {
                if let Some(damage) = &mut baked {
                    damage.add(rect);
                }
                filter.foreground(
                    &background.surface,
                    &devices,
                    &prefix_view,
                    view,
                    foreground_origin,
                    rect,
                )?;
            }
        }
        if grouped_foreground
            && let (Some((_, bitmap)), Some(bounds)) = (&charts.foreground_overlay, foreground_rect)
        {
            for clip in overlay {
                visuals.child(
                    Parent::Group,
                    clip,
                    Look {
                        content: bitmap,
                        linear: false,
                        offset: Some((bounds.left as f32, bounds.top as f32)),
                        opacity: Some(1.),
                        transform: None,
                    },
                )?;
                visual_count += 1;
            }
        }
        let reused = visuals.reused;
        let skeleton = visuals.finish()?;
        unsafe {
            if let Some(frame) = &output {
                frame.root.RemoveAllVisuals()?;
                frame.root.SetContent(None::<&windows::core::IUnknown>)?;
                frame.root.AddVisual(skeleton.root(), false, None)?;
                if previous.is_none() {
                    comp.comp_target.SetRoot(&frame.root)?;
                }
            } else {
                comp.comp_target.SetRoot(skeleton.root())?;
            }
            crate::ui_activity::commit(|| dev.Commit())?;
        }
        resources.backdrop_damage = baked;
        if previous.is_none() {
            charts.charge("tree-committed");
        }
        crate::frame_trace::record(7, opaque_strips as u64);
        if diagnostics() {
            if dynamic_count > 0 {
                println!(
                    "{{\"event\":\"gpu-chart-dynamic\",\"images\":{dynamic_count},\"bytes\":{dynamic_bytes},\"budgetFallback\":{}}}",
                    charts.dynamic_budget == Some(key)
                );
            }
            println!(
                "{{\"event\":\"gpu-chart-layers\",\"images\":{images},\"layers\":{visual_count},\"imageSheets\":{image_sheets},\"bytes\":{tree_bytes},\"opaqueImages\":{opaque_images},\"opaqueStrips\":{opaque_strips},\"sparseImages\":{sparse_images},\"imageBytes\":{},\"untrimmedImageBytes\":{},\"barBytes\":{bar_bytes},\"groupBytes\":{group_bytes},\"foregroundBytes\":{foreground_bytes},\"foregroundGrouped\":{grouped_foreground},\"reusedVisuals\":{reused},\"revision\":{}}}",
                image_bytes, untrimmed_bytes, key.revision
            );
        }
        let group = skeleton.group().clone();
        let stationary = cached_stationary
            .take()
            .unwrap_or_else(|| scene_cache::Snapshot::stationary(scene));
        charts.output = output;
        charts.flat = None;
        charts.admission("installed", tree_bytes, budget);
        charts.tree = Some(Tree {
            _layer_count: crate::memory_stats::Layers::new(layers.len()),
            key,
            layers,
            visuals: skeleton,
            stationary,
            bar_count: scene.retained_bars.len(),
            clips: chart_clips,
            overlay_bounds: foreground_rect
                .filter(|_| grouped_foreground && (foreground_split.is_none() || software_readout)),
            overlay: (grouped_foreground
                && foreground.detached.is_none()
                && (!charts.software_device || software_readout))
                .then(|| {
                    foreground::Overlay::new(
                        scene,
                        &foreground_batches,
                        charts.foreground_overlay.as_ref(),
                        composed_foreground,
                        readout::Readouts::new(
                            &group,
                            &factory,
                            if charts.readouts_unavailable {
                                0
                            } else {
                                charts.tree_budget - tree_bytes
                            },
                        ),
                    )
                })
                .flatten(),
        });
        charts.used_since_hide = true;
        charts.commit_surface_releases(dev, false)?;
        Ok(true)
    }
}

pub(super) fn diagnostics() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var_os("ARGUS_GPUI_DIAGNOSTICS").is_some())
}

#[cfg(test)]
mod tests {
    use super::{filtered_rows, row_phase};

    #[test]
    fn sample_only_charts_stop_software_promotion_until_motion_resumes() {
        let mut scene = gpui::Scene::default();
        let mut motion = super::ChartMotion::default();
        scene.clear();
        motion.observe(&scene, true);
        motion.observe(&scene, true);
        assert!(motion.recent());

        scene.clear();
        scene.sample_only_charts = true;
        motion.observe(&scene, true);
        motion.observe(&scene, true);
        assert!(!motion.recent());

        scene.clear();
        assert!(!scene.sample_only_charts);
        motion.observe(&scene, true);
        assert!(!motion.recent());
        motion.observe(&scene, true);
        assert!(motion.recent());
        scene.sample_only_charts = true;
        motion.observe(&scene, false);
        assert!(motion.recent());
    }

    #[test]
    fn grouped_foreground_only_blocks_backdrop_patches_in_its_coverage() {
        use super::backdrop_patch_clear;
        use windows::Win32::Foundation::RECT;
        let rect = |left, top, right, bottom| RECT {
            left,
            top,
            right,
            bottom,
        };
        let chart = [rect(50, 20, 140, 68)];
        let foreground = Some(rect(20, 10, 160, 80));
        assert!(backdrop_patch_clear(
            rect(20, 80, 155, 99),
            &chart,
            foreground
        ));
        assert!(!backdrop_patch_clear(
            rect(25, 79, 29, 81),
            &chart,
            foreground
        ));
        assert!(!backdrop_patch_clear(rect(50, 20, 60, 30), &chart, None));
        assert!(backdrop_patch_clear(rect(25, 79, 29, 81), &chart, None));
    }

    #[test]
    fn a_tooltip_can_precede_a_disjoint_later_chart() {
        use gpui::{Bounds, ContentMask, Quad, RetainedBar, ScaledPixels, Scene, point, size};
        let rect = |x, y, w, h| {
            Bounds::new(
                point(ScaledPixels(x), ScaledPixels(y)),
                size(ScaledPixels(w), ScaledPixels(h)),
            )
        };
        let mut scene = Scene::default();
        for (order, bounds) in [
            (2, rect(0., 0., 100., 100.)),
            (3, rect(30., 30., 40., 20.)),
            (4, rect(150., 0., 10., 30.)),
        ] {
            scene.quads.push(Quad {
                order,
                bounds,
                content_mask: ContentMask { bounds },
                ..Default::default()
            });
        }
        for index in [0, 2] {
            scene.retained_bars.insert(
                index,
                RetainedBar {
                    bounds: scene.quads[index].bounds,
                    ceiling: ScaledPixels(0.),
                    color: gpui::white(),
                },
            );
        }
        let (moving, foreground) = super::separate_foreground(&scene, scene.batches().collect());
        assert_eq!(foreground.len(), 1);
        assert!(super::foreground::plan(&scene, &moving, &foreground, 240, 100).is_some());
        scene.quads[1].bounds = rect(150., 0., 10., 10.);
        scene.quads[1].content_mask.bounds = scene.quads[1].bounds;
        assert!(super::foreground::plan(&scene, &moving, &foreground, 240, 100).is_none());
    }

    #[test]
    fn the_shared_shift_follows_the_motion_most_layers_share() {
        use super::common_motion;
        // Twenty grid charts and three wider ones scrolling at another speed;
        // positions near 2000 round their common motion differently.
        let grid = (0..20).map(|i| {
            let x0 = 100. + 97.3 * i as f32;
            let x = x0 - 3.217;
            (x - x0, 0.)
        });
        let wide = (0..3).map(|_| (-7.5, 0.));
        let moved = common_motion(grid.chain(wide), (0., 0.)).unwrap();
        assert!((moved.0 + 3.217).abs() < 1e-3 && moved.1 == 0.);
        // Of two equally common motions, the current one stays.
        let pairs = [(-1., 0.), (-2., 0.), (-2., 0.), (-1., 0.)];
        assert_eq!(common_motion(pairs.into_iter(), (-1., 0.)), Some((-1., 0.)));
        assert_eq!(common_motion(pairs.into_iter(), (-2., 0.)), Some((-2., 0.)));
        // A page scroll moves every chart by whole rows.
        let scrolled = [(-3., -24.), (-3., -24.), (-3., 0.)];
        assert_eq!(
            common_motion(scrolled.into_iter(), (0., 0.)),
            Some((-3., -24.))
        );
        assert_eq!(common_motion(std::iter::empty(), (0., 0.)), None);
    }

    #[test]
    fn a_half_pixel_crossing_needs_a_new_filtered_first_row() {
        let top = 40.5_f32;
        let next = f32::from_bits(top.to_bits() + 1);
        assert!((top - next).abs() < 1e-5);
        assert!((row_phase(top) - row_phase(next)).abs() > 0.99);
        assert_eq!(row_phase(-0.25), row_phase(2.75));
    }

    #[test]
    fn trimmed_filter_covers_all_ink_at_fractional_origins() {
        for top in [-3.75_f32, 0., 0.499, 20.5, 200.875] {
            let height = 100.;
            let first = (top - 0.5).ceil();
            let full = filtered_rows(top, height, 200, 0..200);
            let ink = 71..85;
            let cropped = filtered_rows(top, height, 200, ink.clone());
            assert!(cropped.len() <= 10);
            for row in full {
                let low = (first + row as f32 - top) * 2.;
                if low < ink.end as f32 && low + 2. > ink.start as f32 {
                    assert!(cropped.contains(&row));
                }
            }
            assert!(filtered_rows(top, height, 200, 0..0).is_empty());
        }
    }

    #[test]
    fn a_split_foreground_covers_each_pixel_once() {
        use windows::Win32::Foundation::RECT;
        let rect = |left, top, right, bottom| RECT {
            left,
            top,
            right,
            bottom,
        };
        let bounds = rect(2, 3, 30, 20);
        // Overlapping, partly outside, empty and disjoint chart clips.
        let clips = [
            rect(0, 0, 12, 10),
            rect(8, 6, 16, 14),
            RECT::default(),
            rect(20, 15, 40, 40),
        ];
        let (inside, outside) = super::split_by_clips(bounds, &clips, 64).expect("split");
        let covers = |r: &RECT, x, y| x >= r.left && x < r.right && y >= r.top && y < r.bottom;
        for y in 0..40 {
            for x in 0..40 {
                let count = |rects: &[RECT]| rects.iter().filter(|r| covers(r, x, y)).count();
                let in_clip = covers(&bounds, x, y) && clips.iter().any(|c| covers(c, x, y));
                assert_eq!(count(&inside), usize::from(in_clip), "inside at {x},{y}");
                assert_eq!(
                    count(&outside),
                    usize::from(covers(&bounds, x, y) && !in_clip),
                    "outside at {x},{y}"
                );
            }
        }
        assert!(super::split_by_clips(bounds, &clips, 3).is_none());
    }

    #[test]
    fn no_pass_draws_a_strip_of_exactly_four_vertices() {
        // `draw_filter_quad` explains what such a draw costs on an NVIDIA card.
        let lone_quad = format!(".Draw({}", 4);
        let sources = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        for entry in std::fs::read_dir(sources).expect("renderer sources") {
            let path = entry.expect("source file").path();
            if path.extension().is_some_and(|extension| extension == "rs") {
                let text = std::fs::read_to_string(&path).expect("source text");
                assert!(
                    !text.contains(&lone_quad),
                    "{} draws a quad of four vertices: use draw_filter_quad",
                    path.display()
                );
            }
        }
    }

    #[test]
    fn a_software_device_is_composed_on_a_display_adapter() {
        use windows::Win32::Graphics::Dxgi::IDXGIDevice;
        use windows::core::Interface;
        let devices = crate::DirectXDevices::create(true).expect("software devices");
        let dxgi: IDXGIDevice = devices.device.cast().expect("DXGI device");
        let own = unsafe { devices.adapter.GetDesc1() }.expect("adapter description");
        // A machine without a display adapter has no card to move layers on.
        let window = unsafe { windows::Win32::UI::WindowsAndMessaging::GetDesktopWindow() };
        if let Some(compositing) = super::compositing_adapter(&dxgi, window) {
            assert!(compositing.software_device);
            assert_ne!(
                (compositing.luid.LowPart, compositing.luid.HighPart),
                (own.AdapterLuid.LowPart, own.AdapterLuid.HighPart),
            );
        }
    }

    #[test]
    fn phase_blocks_match_lane_texels_and_clamp_window_edge_guards() {
        use super::{
            D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP, D3D11_BIND_RENDER_TARGET,
            D3D11_BIND_SHADER_RESOURCE, D3D11_CPU_ACCESS_READ, D3D11_MAP_READ,
            D3D11_MAPPED_SUBRESOURCE, D3D11_SUBRESOURCE_DATA, D3D11_TEXTURE2D_DESC,
            D3D11_USAGE_DEFAULT, D3D11_USAGE_IMMUTABLE, D3D11_USAGE_STAGING,
            DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_R8_UNORM, DXGI_SAMPLE_DESC, Filter,
            draw_filter_quad, update_buffer, viewport,
        };

        let devices = crate::DirectXDevices::create(true).expect("software devices");
        let dev = &devices.device;
        let ctx = &devices.device_context;
        let filter = Filter::new(dev).expect("chart filter shaders");

        let make_srv = |w: u32, h: u32, format, bytes: &[u8], bpp: u32| unsafe {
            let desc = D3D11_TEXTURE2D_DESC {
                Width: w,
                Height: h,
                MipLevels: 1,
                ArraySize: 1,
                Format: format,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                Usage: D3D11_USAGE_IMMUTABLE,
                BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
                ..Default::default()
            };
            let init = D3D11_SUBRESOURCE_DATA {
                pSysMem: bytes.as_ptr().cast(),
                SysMemPitch: w * bpp,
                SysMemSlicePitch: 0,
            };
            let (mut tex, mut srv) = (None, None);
            dev.CreateTexture2D(&desc, Some(&init), Some(&mut tex))
                .expect("input texture");
            dev.CreateShaderResourceView(tex.as_ref().unwrap(), None, Some(&mut srv))
                .expect("input srv");
            srv.unwrap()
        };

        // Six window columns with distinct non-black BGRA colors across two rows.
        let mut prefix_bytes = Vec::with_capacity(6 * 2 * 4);
        for y in 0..2u8 {
            for x in 0..6u8 {
                prefix_bytes.extend_from_slice(&[40 + x * 30, 80 + y * 50, 220 - x * 25, 255]);
            }
        }
        let prefix = make_srv(6, 2, DXGI_FORMAT_B8G8R8A8_UNORM, &prefix_bytes, 4);

        // 2x density R8 coverage tile (16x4), leaving the outer columns transparent
        // so window-edge guard columns expose the clamped backdrop directly.
        let mut sprite_bytes = vec![0u8; 16 * 4];
        for y in 0..4usize {
            for x in 2..14usize {
                sprite_bytes[y * 16 + x] = ((x * 19 + y * 37) % 256) as u8;
            }
        }
        let sprite = make_srv(16, 4, DXGI_FORMAT_R8_UNORM, &sprite_bytes, 1);

        let run = |width: u32, first_x: i32, backdrop_x: i32, stride: u32, samples: u32| unsafe {
            let desc = D3D11_TEXTURE2D_DESC {
                Width: width,
                Height: 2,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
                ..Default::default()
            };
            let (mut rt, mut rtv, mut staging) = (None, None, None);
            dev.CreateTexture2D(&desc, None, Some(&mut rt))
                .expect("render target");
            let rt = rt.unwrap();
            dev.CreateRenderTargetView(&rt, None, Some(&mut rtv))
                .expect("rtv");
            dev.CreateTexture2D(
                &D3D11_TEXTURE2D_DESC {
                    Usage: D3D11_USAGE_STAGING,
                    BindFlags: 0,
                    CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                    ..desc
                },
                None,
                Some(&mut staging),
            )
            .expect("staging");
            let staging = staging.unwrap();
            ctx.OMSetRenderTargets(Some(&[rtv]), None);
            ctx.OMSetBlendState(None, None, u32::MAX);
            ctx.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
            ctx.VSSetShader(&filter.vertex, None);
            ctx.PSSetShader(&filter.pixel, None);
            ctx.PSSetConstantBuffers(2, Some(&[Some(filter.params.clone())]));
            ctx.PSSetShaderResources(0, Some(&[Some(sprite.clone())]));
            ctx.PSSetShaderResources(2, Some(&[Some(prefix.clone())]));
            ctx.RSSetViewports(Some(&[viewport(0., 0., width, 2)]));
            update_buffer(
                ctx,
                &filter.params,
                &[
                    0,
                    0,
                    16,
                    4,
                    0,
                    0,
                    1.0_f32.to_bits() as i32,
                    2.0_f32.to_bits() as i32,
                    first_x,
                    backdrop_x,
                    0,
                    stride as i32,
                    0,
                    0,
                    0xffd96926u32 as i32,
                    samples as i32,
                ],
            )
            .expect("filter params");
            draw_filter_quad(ctx);
            ctx.OMSetRenderTargets(None, None);
            ctx.CopyResource(&staging, &rt);
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            ctx.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
                .expect("map staging");
            let pitch = mapped.RowPitch as usize;
            let mut rows = Vec::with_capacity(2);
            for y in 0..2usize {
                let row = std::slice::from_raw_parts(
                    mapped.pData.cast::<[u8; 4]>().byte_add(y * pitch),
                    width as usize,
                );
                rows.push(row.to_vec());
            }
            ctx.Unmap(&staging, 0);
            rows
        };

        let stride = 32u32;
        // Full-window strip (columns 0..6): interior texels match sparse lanes,
        // and outer guard columns clamp backdrop reads to columns 0 and 5.
        let full_lanes = run(6 * stride, -12, 0, stride, 0);
        let full_blocks = run((6 + 2) * stride, -12, 0, stride, 6 + 2);
        for y in 0..2usize {
            for k in 0..stride as usize {
                for c in 0..6usize {
                    assert_eq!(
                        full_blocks[y][k * 8 + 1 + c],
                        full_lanes[y][c * stride as usize + k],
                        "full strip mismatch at row {y}, phase {k}, column {c}"
                    );
                }
            }
            // At k = 0, column -1 has center_x < 0 (transparent curve), so its
            // output must equal column 0's backdrop rather than out-of-bounds black.
            let col0_bg = [40, 80 + y as u8 * 50, 220, 255];
            let col5_bg = [40 + 5 * 30, 80 + y as u8 * 50, 220 - 5 * 25, 255];
            assert_eq!(full_blocks[y][0], col0_bg);
            assert_eq!(full_blocks[y][(stride as usize - 1) * 8 + 7], col5_bg);
        }

        // Interior strip (columns 1..4): its left and right guard columns must
        // reproduce the exact neighboring window columns 0 and 4 at each phase.
        let sub_blocks = run((3 + 2) * stride, -12 + 8, 1, stride, 3 + 2);
        for y in 0..2usize {
            for k in 0..stride as usize {
                assert_eq!(
                    sub_blocks[y][k * 5],
                    full_lanes[y][k],
                    "left guard at row {y}, phase {k}"
                );
                for c in 0..3usize {
                    assert_eq!(
                        sub_blocks[y][k * 5 + 1 + c],
                        full_lanes[y][(c + 1) * stride as usize + k],
                        "sub strip at row {y}, phase {k}, column {c}"
                    );
                }
                assert_eq!(
                    sub_blocks[y][k * 5 + 4],
                    full_lanes[y][4 * stride as usize + k],
                    "right guard at row {y}, phase {k}"
                );
            }
        }
    }

    #[test]
    fn skeleton_reuses_and_resets_leaf_visual_opacity() {
        use super::{
            DCompositionCreateDevice, DCompositionCreateDevice3, DXGI_ALPHA_MODE_IGNORE,
            IDCompositionDevice, IDCompositionVisual3, IDXGIDevice, Look, Parent,
            RENDER_TARGET_FORMAT, Visuals,
        };
        use windows::Win32::Foundation::RECT;
        use windows::core::Interface;

        let devices = crate::DirectXDevices::create(true).expect("software devices");
        let dxgi: IDXGIDevice = devices.device.cast().expect("DXGI device");
        let clip = RECT {
            left: 10,
            top: 20,
            right: 50,
            bottom: 40,
        };
        // Legacy v1 visuals lack `IDCompositionVisual3`; chart composition
        // (including `--opaque-window`) therefore creates a v3 device.
        let v1: IDCompositionDevice =
            unsafe { DCompositionCreateDevice(&dxgi) }.expect("dcomp v1 device");
        let v1_visual = unsafe { v1.CreateVisual() }.expect("v1 visual");
        assert!(v1_visual.cast::<IDCompositionVisual3>().is_err());

        let dev: IDCompositionDevice =
            unsafe { DCompositionCreateDevice3(&dxgi) }.expect("dcomp v3 device");
        {
            let sheet = unsafe {
                dev.CreateSurface(16, 16, RENDER_TARGET_FORMAT, DXGI_ALPHA_MODE_IGNORE)
                    .expect("dcomp surface")
            };
            let mut tree1 = Visuals::new(&dev, None, None).expect("first tree");
            let lower = tree1
                .child(
                    Parent::Group,
                    clip,
                    Look {
                        content: &sheet,
                        linear: true,
                        offset: None,
                        opacity: Some(1.),
                        transform: None,
                    },
                )
                .expect("lower visual");
            let upper: IDCompositionVisual3 = tree1
                .child(
                    Parent::Group,
                    clip,
                    Look {
                        content: &sheet,
                        linear: true,
                        offset: None,
                        opacity: None,
                        transform: None,
                    },
                )
                .expect("upper visual")
                .cast()
                .expect("leaf visual supports IDCompositionVisual3");
            unsafe {
                lower.SetOffsetX2(4.).expect("lower offset x");
                lower.SetOffsetY2(20.).expect("lower offset y");
                upper.SetOffsetX2(-12.).expect("upper offset x");
                upper.SetOffsetY2(20.).expect("upper offset y");
                upper.SetOpacity2(0.375).expect("upper leaf opacity");
            }
            let spare = tree1.finish().expect("finish first tree");

            // Take over both visuals as ordinary opaque visuals; the former
            // upper leaf visual must reset its opacity back to 1.0.
            let mut tree2 = Visuals::new(&dev, Some(spare), None).expect("reused tree");
            for _ in 0..2 {
                tree2
                    .child(
                        Parent::Group,
                        clip,
                        Look {
                            content: &sheet,
                            linear: false,
                            offset: Some((0., 0.)),
                            opacity: Some(1.),
                            transform: None,
                        },
                    )
                    .expect("reused opaque visual");
            }
            assert_eq!(tree2.reused, 2);
            let _skeleton = tree2.finish().expect("finish reused tree");
            unsafe { dev.Commit().expect("commit dcomp batch") };
        }
    }
}

impl ChartComposition {
    pub(super) fn invalidate_frame_cache(&mut self) {
        self.backdrop_scan = None;
        self.skipped = None;
    }

    pub(super) fn enabled(&self) -> bool {
        !self.unavailable
    }

    pub(super) fn new(device: &IDXGIDevice, hwnd: HWND) -> Self {
        let compositing = compositing_adapter(device, hwnd);
        let software_device = compositing.as_ref().is_some_and(|c| c.software_device);
        // Bound the whole resident tree, including the window background. A
        // flat cap sized for a 1440p client rejects a normal 4K graph on a
        // 16 GiB adapter; small cards should not reserve a desktop-card budget.
        // The card composes a software device's surfaces as well, and its
        // memory sets their budget as it does for its own. Those surfaces are
        // in system memory: behind an integrated card, which reports little of
        // its own, they keep the budget of a card without any.
        let dedicated = compositing.as_ref().map_or(0, |c| c.dedicated_memory);
        let tree_budget = if dedicated == 0 {
            UNKNOWN_TREE_BYTES
        } else {
            (dedicated / 64).min(MAX_TREE_BYTES)
        };
        let tree_budget = if std::env::var_os("ARGUS_GPUI_TEST_MAX_CHART_BUDGET").is_some()
            && std::env::args_os().any(|arg| arg == "--test")
        {
            MAX_TREE_BYTES
        } else if software_device {
            tree_budget.max(UNKNOWN_TREE_BYTES)
        } else {
            tree_budget
        };
        Self {
            tree_budget,
            software_device,
            trace_adapter: if chart_decisions::enabled() {
                unsafe { device.GetAdapter() }
                    .and_then(|adapter| adapter.cast())
                    .ok()
            } else {
                None
            },
            unavailable: std::env::var_os("ARGUS_GPUI_DISABLE_CHART_LAYERS").is_some()
                || !compositing.as_ref().is_some_and(chart_layers_supported),
            ..Self::default()
        }
    }
    pub(super) fn display_changed(&mut self) {
        self.readouts_unavailable = false;
        self.dynamic_budget = None;
        self.dynamic_pool.clear();
        self.backdrop_scan = None;
        self.scan_pool = None;
        self.foreground = None;
        self.foreground_overlay = None;
        self.grouped_foreground = false;
        self.standard_sdr = None;
        self.skipped = None;
    }
    pub(super) fn active(&self) -> bool {
        self.tree.is_some() || self.output.is_some()
    }
    fn handoff_due(&self, uploaded: bool) -> bool {
        self.flat
            .as_ref()
            .is_some_and(|flat| flat.due(uploaded, self.software_device))
    }
    pub(super) fn moving_tree(&self) -> bool {
        self.tree.is_some()
    }
    /// A prefix write in a scrolling sibling leaves an in-flight GPU scan
    /// valid when all of its input columns retained the same pixels.
    pub(super) fn scan_unchanged(
        &self,
        generation: u64,
        repair: Option<scene_cache::Repair>,
        snapshots: Option<(&scene_cache::Snapshot, &scene_cache::Snapshot)>,
        width: u32,
        height: u32,
        fresh: &scene_cache::FreshTiles,
    ) -> bool {
        let Some(scan) = self
            .backdrop_scan
            .as_ref()
            .filter(|s| s.prefix_generation == generation)
        else {
            return false;
        };
        match repair {
            Some(scene_cache::Repair::Unchanged) => true,
            Some(scene_cache::Repair::Region(dirty)) => {
                scan.regions
                    .iter()
                    .all(|(_, bounds)| !frame_damage::overlaps(bounds, &dirty))
                    || snapshots.is_some_and(|(now, old)| {
                        let clips: Vec<_> = scan.regions.iter().map(|(_, r)| *r).collect();
                        now.matches_in(old, &clips, width, height, fresh)
                    })
            }
            None => false,
        }
    }

    pub(super) fn advance_scan(&mut self, previous: u64, next: u64) {
        if let Some(scan) = &mut self.backdrop_scan
            && scan.prefix_generation == previous
        {
            scan.prefix_generation = next;
        }
    }
    pub(super) fn is_software(&self) -> bool {
        self.software_device
    }
    pub(super) fn disable(&mut self) {
        self.dynamic_budget = None;
        self.dynamic_pool.clear();
        self.spare = None;
        self.backdrop_scan = None;
        self.scan_pool = None;
        self.foreground = None;
        self.foreground_overlay = None;
        self.grouped_foreground = false;
        self.unavailable = true;
        self.bars.clear();
        // The last committed tree still owns its displayed surfaces until
        // the flat frame takes over. Disabled charts will never use its pool.
        self.release_surface_pool("disabled");
    }
    pub(super) fn release_transient(&mut self) {
        self.spare = None;
        self.backdrop_scan = None;
        self.scan_pool = None;
        self.foreground = None;
        self.foreground_overlay = None;
        self.dynamic_pool = Vec::new();
    }
    pub(super) fn deactivate(&mut self) {
        // A swap-chain frame has taken over. Give back the previous page's
        // surface pool when the flat handoff outlasted a normal tree rebuild.
        if self.handoff_due(false) {
            self.release_surface_pool("flat-timeout");
        }
        self.dynamic_budget = None;
        self.dynamic_pool.clear();
        self.dynamic_pool.shrink_to(8);
        self.backdrop_scan = None;
        self.scan_pool = None;
        self.foreground = None;
        self.foreground_overlay = None;
        self.grouped_foreground = false;
        self.bars.clear();
        self.bars.shrink_to(16);
        self.output = None;
        self.flat = None;
        self.tree = None;
        self.spare = None;
        self.skipped = None;
    }
}
