//! Rasterize a curve revision once; continuous frames only translate its texture.
use super::*;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

#[cfg(test)]
use super::geometry::{DASH_PERIOD, DASH_STRETCH, Extent, clipped_run, run_phases};
pub(super) use super::geometry::{DashPhases, geometry_key};
use super::geometry::{Input, density, extent, key, reduced_density};
pub(super) use super::sprites::paint_dot;
use super::sprites::{
    ChartImage, IN_FLIGHT, MAX_IN_FLIGHT_BYTES, Reservation, Texture, release_sparks,
};
#[cfg(test)]
use super::sprites::{MAX_BUILD_BYTES, MAX_DIMENSION, RasterBudget, straight_bgra};
pub(in crate::frontend) use super::sprites::{Surface, sparkline_image};
use super::worker::{draw_raster, thread_count};
#[cfg(test)]
use super::worker::{rasterize, rasterize_in};

static BUILDS: AtomicU64 = AtomicU64::new(0);
static BUILD_MICROS: AtomicU64 = AtomicU64::new(0);
/// A chart shown for the first time (entering a page, another device or view)
/// waits in paint for its curve, so that the curve is part of the first frame
/// of the page around it. The first texture is needed before that
/// frame. Every chart's raster starts in prepaint and they draw in parallel,
/// a large one on several threads (`thread_count`), so one short wait covers
/// them all. This only bounds a raster that does not land.
const FIRST_PAINT_WAIT: Duration = Duration::from_millis(250);

pub(super) fn metrics() -> (u64, u64, usize) {
    (
        BUILDS.load(Ordering::Relaxed),
        BUILD_MICROS.load(Ordering::Relaxed),
        super::sprites::peak_in_flight(),
    )
}

#[derive(Default)]
struct Cache {
    reduced: bool,
    key: Option<u64>,
    /// The completed revision has no drawable segment in the raster window.
    empty: bool,
    requested: Option<u64>,
    /// The series the latest request shows; a texture of other series is never kept.
    requested_content: Option<u64>,
    pending: Option<Pending>,
    texture: Option<Texture>,
    /// The view that draws the plot, when a landed texture draws it alone
    /// (`TimePlot::redraw_alone`).
    alone: Option<EntityId>,
}

/// The raster in flight.
#[derive(Clone)]
struct Pending {
    revision: u64,
    size: Size<Pixels>,
    /// The series it draws.
    content: u64,
    started: Instant,
    slot: Arc<Slot>,
}

/// A background raster's result, which a first paint may wait for.
struct Slot {
    result: std::sync::Mutex<Option<Option<Texture>>>,
    ready: std::sync::Condvar,
    cancelled: AtomicBool,
    // Dropped after the result, including for a superseded worker.
    _reservation: Reservation<'static>,
}

impl Cache {
    fn cancel_pending(&mut self) {
        if let Some(pending) = self.pending.take() {
            pending.slot.cancelled.store(true, Ordering::Relaxed);
        }
    }

    /// Takes a finished raster in, unless the request moved on to other series.
    /// A texture of the same series is kept even when newer data or a new size
    /// was requested meanwhile: it is placed by its own time window and scaled
    /// to the plot until the redraw that follows.
    fn settle(&mut self, slot: &Arc<Slot>, window: &mut Window) {
        let Some(pending) = &self.pending else {
            return;
        };
        if !Arc::ptr_eq(&pending.slot, slot) {
            return;
        }
        let Some(texture) = slot.result.lock().unwrap_or_else(|e| e.into_inner()).take() else {
            return;
        };
        let revision = pending.revision;
        self.pending = None;
        let current = self.requested == Some(revision);
        let same = texture
            .as_ref()
            .is_some_and(|texture| Some(texture.content) == self.requested_content);
        if current || same {
            if let Some(previous) = self.texture.take() {
                previous.image.release(window, None);
            }
            self.texture = texture;
            self.key = Some(revision);
            self.empty = false;
        }
    }

    /// Whether a texture of these series is at hand.
    fn shows(&self, content: u64) -> bool {
        self.texture
            .as_ref()
            .is_some_and(|texture| texture.content == content)
    }

    fn use_displayed_sample(&self, plot: &mut TimePlot) {
        let Some(texture) = &self.texture else { return };
        if self.key == self.requested
            || Some(texture.content) != self.requested_content
            || !plot
                .live_clock
                .as_ref()
                .is_some_and(|clock| clock.borrow().mode == motion::Mode::Off)
        {
            return;
        }
        // Off mode steps to each sample. Keep the endpoint and its readout
        // together until the worker supplies the next complete curve.
        // A separately positioned clock (e.g. pause) keeps its chosen time.
        if plot.start == plot.geometry_start {
            let span = plot.end - plot.start;
            plot.end = texture.geometry_start + texture.span;
            plot.start = plot.end - span;
        }
        plot.series = texture.series.clone();
    }
}

type RegisteredCache = (WeakEntity<Cache>, std::rc::Weak<RefCell<Surface>>);

thread_local! {
    /// Every chart's texture cache and the surface it paints, for `release_all`.
    static CACHES: RefCell<Vec<RegisteredCache>> =
        const { RefCell::new(Vec::new()) };
}

pub(super) fn retained_rasters(cx: &App) -> argus_core::diagnostics::memory::Estimate {
    let mut size =
        argus_core::diagnostics::memory::Estimate::new(0, super::sprites::reserved_bytes());
    CACHES.with_borrow(|entries| {
        for (cache, _) in entries {
            if let Some(cache) = cache.upgrade()
                && let Some(texture) = &cache.read(cx).texture
            {
                size.count += 1;
                size.bytes += texture.image.bytes();
            }
        }
    });
    size
}

/// CPU pixel ownership at an explicit test inspection. One image can be held
/// both by its cache and by the surface still on screen during a handoff.
pub(in crate::frontend) fn memory_snapshot(cx: &App) -> Value {
    let mut displayed = HashMap::new();
    let mut ready = HashMap::new();
    let mut pending_count = 0;
    CACHES.with_borrow(|entries| {
        for (cache, surface) in entries {
            if let Some(cache) = cache.upgrade() {
                let cache = cache.read(cx);
                if let Some(texture) = &cache.texture {
                    displayed.insert(texture.image.id(), texture.image.bytes());
                }
                if let Some(pending) = &cache.pending {
                    pending_count += 1;
                    let result = pending
                        .slot
                        .result
                        .lock()
                        .unwrap_or_else(|e| e.into_inner());
                    if let Some(Some(texture)) = result.as_ref() {
                        ready.insert(texture.image.id(), texture.image.bytes());
                    }
                }
            }
            if let Some(surface) = surface.upgrade()
                && let Some(image) = &surface.borrow().image
            {
                displayed.insert(image.image.id(), image.image.bytes());
            }
        }
    });
    ready.retain(|id, _| !displayed.contains_key(id));
    serde_json::json!({
        "displayedImages": displayed.len(),
        "displayedBytes": displayed.values().sum::<usize>(),
        "pendingTasks": pending_count,
        "readyImages": ready.len(),
        "readyBytes": ready.values().sum::<usize>(),
        "reservedBytes": super::sprites::reserved_bytes(),
    })
}

/// Drops every chart texture and its atlas tile, for a window hidden long
/// enough to give its memory back. The next frame shown rasters them again.
pub(in crate::frontend) fn release_all(window: &mut Window, cx: &mut App) {
    let caches = CACHES.with_borrow_mut(|caches| {
        caches.retain(|(cache, _)| cache.upgrade().is_some());
        caches.clone()
    });
    for (cache, surface) in caches {
        let Some(cache) = cache.upgrade() else {
            continue;
        };
        let owner = cache.entity_id();
        cache.update(cx, |cache, _| {
            cache.cancel_pending();
            cache.key = None;
            cache.empty = false;
            if let Some(texture) = cache.texture.take() {
                texture.image.release(window, None);
            }
        });
        if let Some(surface) = surface.upgrade()
            && surface.borrow().owner == Some(owner)
        {
            *surface.borrow_mut() = Surface::default();
        }
    }
    release_sparks(window);
    window.invalidate_render_cache();
}

fn cache(plot: &TimePlot, window: &mut Window, cx: &mut App) -> Entity<Cache> {
    window.use_keyed_state("argus-curve-texture", cx, |window, cx| {
        let handle = window.window_handle();
        let surface = Rc::downgrade(&plot.image_surface);
        let owner = cx.entity().entity_id();
        CACHES.with_borrow_mut(|caches| {
            caches.retain(|(cache, _)| cache.upgrade().is_some());
            caches.push((cx.entity().downgrade(), surface.clone()));
        });
        cx.on_release(move |cache: &mut Cache, cx| {
            cache.cancel_pending();
            if let Some(surface) = surface.upgrade()
                && surface.borrow().owner == Some(owner)
            {
                *surface.borrow_mut() = Surface::default();
            }
            if let Some(texture) = cache.texture.take() {
                cx.defer(move |cx| {
                    let _ =
                        handle.update(cx, |_, window, cx| texture.image.release(window, Some(cx)));
                });
            }
        })
        .detach();
        Cache::default()
    })
}

/// Requests the texture for the plot as laid out now: a raster of a new revision
/// starts in the background, unless one of these series is already in flight
/// (one of other series, such as the previous device's, is superseded and its
/// result dropped). Called from prepaint, so every chart on screen starts
/// before the first one paints.
pub(super) fn prepare(
    plot: &mut TimePlot,
    bounds: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    let cache = cache(plot, window, cx);
    let headroom = crate::memory_pressure::available_memory();
    let reduced = crate::memory_pressure::reduced(headroom, cache.read(cx).reduced);
    let density = if reduced {
        reduced_density(bounds.size, window.scale_factor())
    } else {
        let preferred = if plot.dense_grid {
            density(window).min(window.scale_factor())
        } else {
            density(window)
        };
        super::geometry::plot_density(
            bounds.size,
            window.scale_factor(),
            preferred,
            plot.large_chart_layer,
        )
    };
    let revision = key(plot, bounds.size, density);
    let alone = plot.redraw_alone.then(|| window.current_view());
    cache.update(cx, |cache, cx| {
        cache.alone = alone;
        let lost = cache.texture.as_ref().is_some_and(|t| t.image.lost(window));
        if reduced != cache.reduced || lost {
            cache.cancel_pending();
            cache.key = None;
            if let Some(texture) = cache.texture.take() {
                texture.image.release(window, None);
            }
            *plot.image_surface.borrow_mut() = Surface::default();
        }
        cache.reduced = reduced;
        let content = plot.content();
        cache.requested = Some(revision);
        cache.requested_content = Some(content);
        if cache
            .pending
            .as_ref()
            .is_some_and(|pending| pending.content != content || pending.size != bounds.size)
        {
            cache.cancel_pending();
        }
        // Let a same-size sample finish even as new readings arrive. Only
        // a different view or size invalidates the worker and its reservation.
        if cache.key == Some(revision) || cache.pending.is_some() {
            return;
        }
        let input = Input::new(plot, bounds.size, density);
        let Some(layout) = extent(&input) else {
            // Missing readings leave the plot empty until the next data or layout
            // revision. It has no moving primitive and needs no raster worker.
            static DIAGNOSTICS: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
            if !cache.empty
                && *DIAGNOSTICS.get_or_init(|| std::env::var_os("ARGUS_GPUI_DIAGNOSTICS").is_some())
            {
                println!(
                    "{}",
                    serde_json::json!({"event":"chart-empty","chart":plot.id.as_ref()})
                );
            }
            cache.cancel_pending();
            if let Some(previous) = cache.texture.take() {
                previous.image.release(window, None);
            }
            cache.key = Some(revision);
            cache.empty = true;
            return;
        };
        let limit = if reduced {
            4 << 20
        } else {
            MAX_IN_FLIGHT_BYTES
        };
        let reserve = if reduced { 8 << 20 } else { 32 << 20 };
        let Some(reservation) = Reservation::try_new(
            &IN_FLIGHT,
            layout.working_bytes,
            limit.min(headroom.saturating_sub(reserve)),
        ) else {
            // No work was queued. Retry the current revision when workers release space.
            window.request_animation_frame();
            return;
        };
        let slot = Arc::new(Slot {
            _reservation: reservation,
            result: Default::default(),
            ready: Default::default(),
            cancelled: AtomicBool::new(false),
        });
        cache.pending = Some(Pending {
            revision,
            size: bounds.size,
            content,
            started: Instant::now(),
            slot: slot.clone(),
        });
        let landing = slot.clone();
        let task = cx.background_executor().spawn(async move {
            let start = Instant::now();
            let texture = draw_raster(
                &input,
                layout,
                thread_count(layout.width, layout.rows),
                &landing.cancelled,
            );
            BUILDS.fetch_add(1, Ordering::Relaxed);
            BUILD_MICROS.fetch_add(start.elapsed().as_micros() as u64, Ordering::Relaxed);
            *landing.result.lock().unwrap_or_else(|e| e.into_inner()) = Some(texture);
            landing.ready.notify_all();
        });
        cx.spawn_in(window, async move |cache, cx| {
            task.await;
            if slot.cancelled.load(Ordering::Relaxed) {
                return;
            }
            let _ = cache.update_in(cx, |cache, window, cx| {
                cache.settle(&slot, window);
                match cache.alone {
                    Some(view) => window.request_isolated_view_redraw(view),
                    None => cx.notify(),
                }
            });
        })
        .detach();
    });
    cache.read(cx).use_displayed_sample(plot);
}

pub(super) fn paint(plot: &TimePlot, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
    let cache = cache(plot, window, cx);
    cache.update(cx, |cache, cx| {
        // Nothing of these series yet (a first display, another device): wait
        // for the raster rather than show the chart without its curve.
        if !plot.prewarming
            && !cache.shows(plot.content())
            && let Some(Pending {
                started,
                slot,
                content,
                ..
            }) = cache.pending.clone()
            && content == plot.content()
        {
            let deadline = started + FIRST_PAINT_WAIT;
            let waited = Instant::now();
            let mut result = slot.result.lock().unwrap_or_else(|e| e.into_inner());
            while result.is_none() {
                let left = deadline.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    break;
                }
                result = slot
                    .ready
                    .wait_timeout(result, left)
                    .unwrap_or_else(|e| e.into_inner())
                    .0;
            }
            let landed = result.is_some();
            drop(result);
            if gpui_kit::gpui::profiler::phase_trace_enabled() {
                println!(
                    "{}",
                    serde_json::json!({"event":"chart-wait","us":waited.elapsed().as_micros(),
                    "landed":landed,"atQpc":gpui_kit::gpui::profiler::trace_clock_100ns()})
                );
            }
            cache.settle(&slot, window);
        }
        let Some(texture) = cache
            .texture
            .as_mut()
            .filter(|texture| texture.content == plot.content())
        else {
            // Nothing of these series yet; never show another device's curve.
            *plot.image_surface.borrow_mut() = Surface {
                owner: (cache.empty && cache.key == cache.requested)
                    .then_some(cx.entity().entity_id()),
                image: None,
            };
            return;
        };
        // The history card redraws its own curves. Keep the uploaded tile
        // through the fade, but no second copy of the BGRA or coverage bytes.
        #[cfg(target_os = "windows")]
        if plot.redraw_alone && plot.live_clock.is_none() {
            texture.image.upload(window);
            if plot.prewarming {
                return;
            }
        }
        let mut surface = super::sprites::ImageSurface {
            handle: None,
            image: texture.image.clone(),
            offset: texture.offset,
            size: texture.size,
            plot_size: texture.plot_size,
            geometry_start: texture.geometry_start,
            span: texture.span,
            min: texture.min,
            max: texture.max,
            top: texture.top,
        };
        let image_bounds = surface.bounds_at(plot, bounds, plot.end);
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            let painted = match &texture.image {
                #[cfg(target_os = "windows")]
                ChartImage::Uploaded(image) => {
                    window.paint_uploaded_chart(image_bounds, *image, texture.has_fill)
                }
                #[cfg(target_os = "windows")]
                ChartImage::Pixels(image) if texture.has_fill => {
                    window.paint_image_subpixel_in_scene(image_bounds, image.clone(), 0)
                }
                #[cfg(target_os = "windows")]
                ChartImage::Pixels(image) => {
                    window.paint_image_subpixel_premultiplied(image_bounds, image.clone(), 0)
                }
                #[cfg(not(target_os = "windows"))]
                ChartImage::Pixels(image) => {
                    window.paint_image_subpixel(image_bounds, image.clone(), 0)
                }
            };
            match painted {
                Ok(handle) => {
                    surface.handle = handle;
                }
                Err(error) => {
                    argus_core::diagnostics::warn(
                        "chart texture paint",
                        argus_core::diagnostics::error_chain(error.as_ref()),
                    );
                }
            }
        });
        *plot.image_surface.borrow_mut() = Surface {
            owner: Some(cx.entity().entity_id()),
            image: Some(surface),
        };
    });
}

#[cfg(test)]
mod tests {
    use super::{Input, Texture, key, rasterize, rasterize_in, straight_bgra};
    #[test]
    fn straight_alpha_matches_tiny_skia() {
        for alpha in 0..=255u8 {
            for value in 0..=alpha {
                let premultiplied =
                    tiny_skia::PremultipliedColorU8::from_rgba(value, 0, value / 2, alpha).unwrap();
                let expected = premultiplied.demultiply();
                let pixel = [
                    premultiplied.red(),
                    premultiplied.green(),
                    premultiplied.blue(),
                    alpha,
                ];
                let mut converted = pixel;
                straight_bgra(&mut converted);
                assert_eq!(
                    converted,
                    [
                        expected.blue(),
                        expected.green(),
                        expected.red(),
                        expected.alpha()
                    ],
                    "value {value} alpha {alpha}"
                );
            }
        }
    }
    use crate::frontend::charts::{MetricFormat, Series, TimePlot};
    use gpui_kit::gpui::{px, rgb, size};
    use std::{
        borrow::Cow,
        cell::Cell,
        rc::Rc,
        sync::{Arc, atomic::AtomicBool},
    };
    fn bgra(image: &super::ChartImage) -> Cow<'_, [u8]> {
        let image = image.pixels();
        let bytes = image.as_bytes(0).unwrap();
        let tint = image.coverage_tint();
        if tint == 0 {
            return Cow::Borrowed(bytes);
        }
        let [_, r, g, b] = tint.to_be_bytes();
        Cow::Owned(
            bytes
                .iter()
                .flat_map(|&a| {
                    let channel = |v| ((u16::from(v) * u16::from(a) + 127) / 255) as u8;
                    [channel(b), channel(g), channel(r), a]
                })
                .collect(),
        )
    }
    fn plot(points: Vec<(f64, Option<f64>)>) -> TimePlot {
        TimePlot {
            id: "raster-test".into(),
            series: vec![Series::new(
                String::new(),
                points,
                rgb(0x28b8e0).into(),
                MetricFormat::Percent,
            )]
            .into(),
            start: 0.,
            end: 100.,
            max: 100.,
            min: 0.,
            interactive: false,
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
            live_clock: None,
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
    #[cfg(target_os = "windows")]
    #[test]
    fn uploaded_history_pixels_can_be_dropped_and_atlas_loss_is_detected() {
        use gpui_test::{
            AppContext, Context, IntoElement, Render, RenderImage, Styled, TestAppContext, Window,
            canvas,
        };
        struct Probe(Rc<Cell<bool>>);
        impl Render for Probe {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                let ran = self.0.clone();
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, _| {
                        for pixels in [
                            RenderImage::from_coverage(
                                image::GrayImage::new(32, 16),
                                [24, 96, 128],
                            ),
                            RenderImage::new(vec![image::Frame::new(image::RgbaImage::new(
                                32, 16,
                            ))]),
                        ] {
                            let source = Arc::new(pixels);
                            let weak = Arc::downgrade(&source);
                            let id = source.id;
                            let mut frame = super::ChartImage::Pixels(source);
                            assert!(frame.bytes() > 0);
                            frame.upload(window);
                            assert_eq!(frame.bytes(), 0);
                            assert!(weak.upgrade().is_none());
                            assert_eq!(frame.id(), id);
                            assert!(!frame.lost(window));
                            let super::ChartImage::Uploaded(tile) = frame else {
                                unreachable!()
                            };
                            window.paint_uploaded_chart(bounds, tile, true).unwrap();
                            tile.release(window);
                            assert!(frame.lost(window));
                        }
                        ran.set(true);
                    },
                )
                .size_full()
            }
        }
        let mut cx = TestAppContext::single();
        let ran = Rc::new(Cell::new(false));
        let window = cx.add_window(|_, _| Probe(ran.clone()));
        cx.update_window(window.into(), |_, window, cx| window.draw(cx).clear(cx))
            .unwrap();
        assert!(ran.get());
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn coverage_images_retain_the_overlapping_fill_and_stroke_alpha() {
        let mut p = plot(vec![(0., Some(20.)), (50., Some(85.)), (100., Some(42.))]);
        p.fill = true;
        let lines = Arc::make_mut(&mut p.series);
        let mut kernel = lines[0].clone();
        kernel.color = kernel.color.opacity(0.55);
        kernel.dashed = true;
        kernel.fill = 0.18;
        lines.push(kernel);
        let draw = |p: &TimePlot| {
            // A large sloped curve crosses many band boundaries. Both formats
            // must keep the same clips even when fewer R8 painters run at once.
            let input = Input::new(p, size(px(1680.), px(520.)), 3.);
            let layout = super::extent(&input).unwrap();
            let mask = super::super::worker::band_layout(layout.width, layout.rows, 8, true);
            let bgra = super::super::worker::band_layout(layout.width, layout.rows, 8, false);
            assert_eq!(mask.0, bgra.0);
            assert!(mask.1 < bgra.1);
            rasterize_in(&input, 8).unwrap().image
        };
        let mask = draw(&p);
        assert_eq!(mask.pixels().coverage_tint(), 0xff28b8e0);
        // A differently coloured clock layer with no visible ticks selects
        // the multicolour representation while drawing the identical shapes.
        p.ticks = Some((Arc::new(Vec::new()), rgb(0x445566).into()));
        let color = draw(&p);
        assert_eq!(color.pixels().coverage_tint(), 0);
        let alpha = mask.pixels().as_bytes(0).unwrap();
        let pixels = color.pixels().as_bytes(0).unwrap();
        assert_eq!(alpha.len() * 4, pixels.len());
        assert!(alpha.iter().any(|a| (1..230).contains(a)));
        assert!(
            alpha
                .iter()
                .zip(pixels.as_chunks::<4>().0)
                .all(|(&a, p)| a == p[3])
        );
    }

    #[test]
    fn continuous_scroll_reuses_texture_while_data_and_dpi_invalidate_it() {
        let mut p = plot(vec![(0., Some(30.)), (100., Some(60.))]);
        let size = size(px(100.), px(40.));
        let before = key(&p, size, 2.);
        p.start += 0.125;
        p.end += 0.125;
        assert_eq!(before, key(&p, size, 2.));
        assert_ne!(before, key(&p, size, 3.));
        p.series = vec![Series::new(
            String::new(),
            vec![(0., Some(30.)), (100., Some(65.))],
            rgb(0x28b8e0).into(),
            MetricFormat::Percent,
        )]
        .into();
        assert_ne!(before, key(&p, size, 2.));
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn large_plot_uses_device_pixels_and_short_runs_only_allocate_their_ink() {
        use super::super::geometry::plot_density;
        let p = plot(vec![(80., Some(75.)), (85., Some(40.))]);
        let scale = 1.5;
        let large = size(px(1600.), px(600.));
        assert_eq!(plot_density(large, scale, 3., false), scale);
        let tile = size(px(600.), px(200.));
        assert_eq!(plot_density(tile, scale, 3., false), 3.);
        assert_eq!(plot_density(tile, scale, 3., true), scale);
        assert_eq!(plot_density(size(px(110.), px(57.)), scale, 3., true), 3.);
        let input = Input::new(&p, large, scale);
        let layout = super::extent(&input).unwrap();
        // The five percent of recorded time stays in its original position,
        // with enough texels for the stroke on both ends.
        assert!(layout.left > 1270. && layout.left < 1280.);
        assert!((121..135).contains(&layout.width));
        let texture = rasterize(&input).unwrap();
        assert_eq!(texture.plot_size, large);
        assert!(
            texture
                .image
                .pixels()
                .as_bytes(0)
                .unwrap()
                .iter()
                .any(|&b| b != 0)
        );
    }
    #[test]
    fn large_charts_fit_the_reduced_working_budget() {
        let mut plot = plot(vec![(0., Some(0.)), (100., Some(100.))]);
        plot.fill = true;
        for (width, height, scale) in [(1240., 800., 1.), (3840., 2160., 2.), (7680., 4320., 3.)] {
            let size = size(px(width), px(height));
            let density = super::reduced_density(size, scale);
            let input = Input::new(&plot, size, density);
            let layout = super::extent(&input).unwrap();
            assert!(layout.working_bytes <= 4 << 20);
            let image = rasterize(&input).unwrap();
            assert!(image.image.pixels().size(0).width.0 > 0);
        }
    }
    #[test]
    fn off_mode_advances_the_endpoint_and_readout_with_the_finished_raster() {
        use crate::frontend::motion::{Clock, Mode};
        let first = plot(vec![(0., Some(30.)), (100., Some(60.))]);
        let mut next = plot(vec![(100., Some(60.)), (200., Some(80.))]);
        next.start = 100.;
        next.geometry_start = 100.;
        next.end = 200.;
        let clock = Rc::new(std::cell::RefCell::new(Clock::new(Mode::Off)));
        next.live_clock = Some(clock.clone());
        let input = |plot: &TimePlot| Input::new(plot, size(px(100.), px(40.)), 2.);
        let mut cache = super::Cache {
            texture: rasterize(&input(&first)),
            key: Some(1),
            requested: Some(2),
            requested_content: Some(next.content()),
            ..Default::default()
        };
        let shown = |cache: &super::Cache, plot: &TimePlot| {
            let mut frame = plot.clone();
            cache.use_displayed_sample(&mut frame);
            (
                frame.start,
                frame.end,
                frame.series[0].points.last().unwrap().1,
            )
        };
        assert_eq!(shown(&cache, &next), (0., 100., Some(60.)));
        let mut paused = next.clone();
        paused.start = -10.;
        paused.end = 90.;
        assert_eq!(shown(&cache, &paused), (-10., 90., Some(60.)));
        clock.borrow_mut().mode = Mode::Fluid;
        assert_eq!(shown(&cache, &next), (100., 200., Some(80.)));
        clock.borrow_mut().mode = Mode::Off;
        cache.texture = rasterize(&input(&next));
        cache.key = cache.requested;
        assert_eq!(shown(&cache, &next), (100., 200., Some(80.)));
    }
    #[test]
    fn distant_samples_clip_before_bitmap_allocation_and_dash_expansion() {
        let jump = 731_339_910.;
        let mut p = plot(vec![(0., Some(10.)), (jump, Some(80.))]);
        Arc::make_mut(&mut p.series)[0].dashed = true;
        p.geometry_start = jump - 59_000.;
        p.start = p.geometry_start;
        p.end = jump;
        let input = Input::new(&p, size(px(112.), px(57.)), 2.);
        let layout = super::extent(&input).unwrap();
        assert!(layout.width <= 264 && layout.rows <= 114);
        let (pieces, times) = super::clipped_run(&input, layout, &input.series[0].geometry[0]);
        assert_eq!(times, [layout.time.0, jump]);
        assert_eq!(pieces.len(), 1);
        let value = 10. + 70. * (layout.time.0 / jump);
        let expected = 57. - value / 100. * (57. - f64::from(input.stroke / 2.));
        assert!((pieces[0].0[0].1 - expected).abs() < 1e-6);
        let image = rasterize(&input).unwrap().image;
        assert!(bgra(&image).as_chunks::<4>().0.iter().any(|p| p[3] > 0));
        // Crop a segment crossing both edges; disjoint data never gets a bitmap.
        p.start = jump / 2.;
        p.geometry_start = p.start;
        p.end = p.start + 59_000.;
        let input = Input::new(&p, size(px(112.), px(57.)), 2.);
        let layout = super::extent(&input).unwrap();
        let (_, times) = super::clipped_run(&input, layout, &input.series[0].geometry[0]);
        assert_eq!(times, [layout.time.0, layout.time.1]);
        p.geometry_start = jump * 3.;
        assert!(super::extent(&Input::new(&p, size(px(112.), px(57.)), 2.)).is_none());
    }

    #[test]
    fn bitmap_dimensions_and_simultaneous_builds_have_separate_limits() {
        use super::{MAX_BUILD_BYTES, MAX_DIMENSION, Reservation};
        use std::sync::atomic::Ordering;
        let mut p = plot(vec![(0., Some(100.)), (100., Some(0.))]);
        p.fill = true;
        let input = Input::new(&p, size(px(12_000.), px(8000.)), 4.);
        let bounds = super::extent(&input).unwrap();
        assert!(bounds.density < input.density && bounds.width <= MAX_DIMENSION);
        assert!(bounds.working_bytes <= MAX_BUILD_BYTES);
        assert!(super::extent(&Input::new(&p, size(px(f32::INFINITY), px(50.)), 2.)).is_none());
        let used = super::RasterBudget::default();
        let reservation = Reservation::try_new(&used, 70, 100).unwrap();
        std::thread::scope(|s| {
            s.spawn(|| {
                assert!(Reservation::try_new(&used, 31, 100).is_none());
                let _fits = Reservation::try_new(&used, 30, 100).unwrap();
                assert_eq!(used.used.load(Ordering::Relaxed), 100);
            })
            .join()
            .unwrap()
        });
        drop(reservation);
        assert!(Reservation::try_new(&used, 100, 100).is_some());
        assert_eq!(used.used.load(Ordering::Relaxed), 0);
        assert_eq!(used.peak.load(Ordering::Relaxed), 100);
    }
    #[test]
    fn dash_phases_stay_with_their_samples() {
        use super::{DASH_PERIOD, run_phases};
        use std::collections::HashMap;
        let lengths = [15., 22., 18., 30., 16.];
        let times = [0., 1., 2., 3., 4., 5.];
        // Nothing drawn yet: the pattern runs on along the curve.
        let first = run_phases(&times, &lengths, &HashMap::new());
        assert_eq!(first, vec![0., 15., 37., 55., 85., 101.]);
        let drawn = times
            .iter()
            .map(|t: &f64| t.to_bits())
            .zip(first.iter().copied())
            .collect::<HashMap<_, _>>();
        // The oldest sample dropped off, bending the new first segment anew,
        // and a new one arrived: every sample drawn before keeps its phase,
        // the new one continues from the last.
        let later = run_phases(
            &[1., 2., 3., 4., 5., 6.],
            &[22.6, 18., 30., 16., 20.],
            &drawn,
        );
        assert_eq!(later, vec![15., 37., 55., 85., 101., 121.]);
        // Every segment changed (a new scale): each meets its samples' phases
        // modulo the period, stretching its dashes a little.
        let rescaled = run_phases(&times, &[15., 40., 21., 27., 17.], &drawn);
        for (now, before) in rescaled.iter().zip(&first) {
            assert_eq!((now - before).rem_euclid(DASH_PERIOD), 0.);
        }
        // A segment that would have to stretch too far takes its own length;
        // the next one meets its sample's phase again.
        let short = run_phases(&times, &[15., 6., 18., 30., 16.], &drawn);
        assert_eq!(short[2], 21.);
        assert_eq!((short[3] - first[3]).rem_euclid(DASH_PERIOD), 0.);
        assert!(((short[3] - short[2]) / 18. - 1.).abs() <= super::DASH_STRETCH);
    }
    #[test]
    fn a_new_sample_redraws_the_dashes_on_screen_texel_for_texel() {
        // A dashed curve through bumpy samples a second apart, drawn, then
        // drawn again a sample later (the oldest dropped, one more arrived):
        // where both cover the same times, away from the two segments that
        // bend anew at the ends, the texels match.
        let value = |i: usize| Some(30. + ((i * 7919) % 41) as f64);
        let points = |from: usize| {
            (from..from + 12)
                .map(|i| (i as f64 * 1000., value(i)))
                .collect::<Vec<_>>()
        };
        let draw = |p: &TimePlot| rasterize(&Input::new(p, size(px(337.), px(60.)), 2.)).unwrap();
        let mut p = plot(points(0));
        Arc::make_mut(&mut p.series)[0].dashed = true;
        p.end = 11_000.;
        let a = draw(&p);
        let phases = p.dash_phases.clone();
        let mut q = plot(points(1));
        Arc::make_mut(&mut q.series)[0].dashed = true;
        q.dash_phases = phases;
        q.start = 1000.;
        q.end = 12_000.;
        q.geometry_start = 1000.;
        let b = draw(&q);
        // Texture column of time t: ((t - start) / span * width - left) * 2.
        let column = |t: &Texture, at: f64| {
            ((at - t.geometry_start) / t.span * 337. - f64::from(f32::from(t.offset.x))) * 2.
        };
        let shift = column(&a, 0.) - column(&b, 0.);
        assert!(
            (shift - shift.round()).abs() < 1e-3,
            "sub-texel shift {shift}"
        );
        let shift = shift.round() as usize;
        let (from, to) = (column(&a, 3000.) as usize, column(&a, 9000.) as usize);
        let (wa, wb) = (
            a.image.pixels().size(0).width.0 as usize,
            b.image.pixels().size(0).width.0 as usize,
        );
        let (pa, pb) = (bgra(&a.image), bgra(&b.image));
        let row = |tex: &Texture, y: usize| {
            y.checked_sub((f32::from(tex.offset.y) * 2.).round() as usize)
                .filter(|&r| r < tex.image.pixels().size(0).height.0 as usize)
        };
        // Compared premultiplied, as the renderer averages texels. The same
        // shapes moved by whole texels can still round a coordinate to the
        // next float, moving an edge across one of a texel's 16 coverage
        // samples; a dash moved along the curve, or the curve antialiased at
        // another sub-texel position, changes far more texels by far more
        // (restarting the dashes changes more texels than are inked here, by
        // up to 255).
        let premultiplied = |c: &[u8]| {
            if cfg!(target_os = "windows") {
                return c
                    .iter()
                    .map(|channel| u32::from(*channel))
                    .collect::<Vec<_>>();
            }
            let alpha = u32::from(c[3]);
            [0, 1, 2]
                .map(|k| (u32::from(c[k]) * alpha + 127) / 255)
                .into_iter()
                .chain([alpha])
                .collect::<Vec<_>>()
        };
        let (mut differ, mut worst, mut inked) = (0, 0, 0);
        for y in 0..120 {
            for x in from..to {
                let pixel_a = row(&a, y).map_or(&[0; 4][..], |r| &pa[(r * wa + x) * 4..][..4]);
                let pixel_b =
                    row(&b, y).map_or(&[0; 4][..], |r| &pb[(r * wb + x - shift) * 4..][..4]);
                let (p, q) = (premultiplied(pixel_a), premultiplied(pixel_b));
                inked += usize::from(p[3] > 0);
                let d = p.iter().zip(&q).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
                if d > 0 {
                    differ += 1;
                    worst = worst.max(d);
                }
            }
        }
        eprintln!("{differ} of {inked} inked texels differ, by at most {worst}");
        assert!(inked > 500, "only {inked} texels inked");
        assert!(worst <= 32, "a texel differs by {worst}");
        assert!(
            differ * 50 < inked,
            "{differ} of {inked} inked texels differ"
        );
    }
    #[test]
    fn leading_fade_uses_plot_coordinates_on_an_overscanned_curve() {
        let mut p = plot(vec![(-20., Some(50.)), (110., Some(50.))]);
        p.fill = true;
        p.curve_fade = Some((0.3, 0.7));
        let texture = rasterize(&Input::new(&p, size(px(100.), px(40.)), 2.)).unwrap();
        assert!(texture.offset.x < px(-10.));
        let width = texture.image.pixels().size(0).width.0 as usize;
        let bytes = bgra(&texture.image);
        let column = |x: f32| {
            let x = ((x - f32::from(texture.offset.x)) * 2.) as usize;
            bytes.chunks_exact(width * 4).map(move |row| row[x * 4 + 3])
        };
        assert!(column(25.).all(|a| a == 0));
        assert!(column(80.).max().unwrap() > 240);
        for (middle, full) in column(50.).zip(column(80.)) {
            assert!(middle.abs_diff(full / 2) <= 3);
        }
    }

    #[test]
    fn raster_keeps_unknown_spans_transparent() {
        let p = plot(vec![
            (0., Some(50.)),
            (20., Some(50.)),
            (40., None),
            (60., Some(50.)),
            (80., Some(50.)),
        ]);
        let texture = rasterize(&Input::new(&p, size(px(100.), px(40.)), 2.)).unwrap();
        let width = texture.image.pixels().size(0).width.0 as usize;
        let bytes = bgra(&texture.image);
        let alpha = |x: f32| {
            let x = ((x - f32::from(texture.offset.x)) * 2.) as usize;
            (39..44)
                .map(|y| {
                    bytes[((y - (f32::from(texture.offset.y) * 2.).round() as usize) * width + x)
                        * 4
                        + 3]
                })
                .max()
                .unwrap()
        };
        assert!(alpha(10.) > 128);
        assert_eq!(alpha(40.), 0);
        assert!(alpha(70.) > 128);
    }

    #[test]
    fn clock_lines_run_the_full_height_through_the_overscan() {
        // A low line keeps only its own rows; clock lines take every row and
        // the texture reaches the one in the overscan, not the one beyond.
        let mut p = plot(vec![(0., Some(9.)), (100., Some(9.))]);
        let plain = super::extent(&Input::new(&p, size(px(100.), px(40.)), 2.)).unwrap();
        assert!(plain.first_row > 60);
        p.ticks = Some((Arc::new(vec![25., 75., 110., 200.]), rgb(0x808080).into()));
        let input = Input::new(&p, size(px(100.), px(40.)), 2.);
        let layout = super::extent(&input).unwrap();
        assert_eq!((layout.first_row, layout.rows), (0, 80));
        let texture = rasterize(&input).unwrap();
        let width = texture.image.pixels().size(0).width.0 as usize;
        let bytes = bgra(&texture.image);
        let alpha = |x: f32, y: usize| {
            let x = ((x - f32::from(texture.offset.x)) * 2.) as usize;
            (x < width).then(|| bytes[(y * width + x) * 4 + 3])
        };
        assert!(alpha(25.5, 4).unwrap() > 200);
        assert!(alpha(110.5, 4).unwrap() > 200);
        assert_eq!(alpha(50.5, 4), Some(0));
        assert!(f32::from(texture.offset.x + texture.size.width) < 112.6);
        // Other clock lines are another texture.
        let before = key(&p, size(px(100.), px(40.)), 2.);
        p.ticks = Some((Arc::new(vec![30.]), rgb(0x808080).into()));
        assert_ne!(before, key(&p, size(px(100.), px(40.)), 2.));
    }

    #[test]
    fn trimmed_rows_preserve_the_stroke_and_fill_at_their_original_height() {
        for filled in [false, true] {
            let mut p = plot(vec![(0., Some(8.)), (50., Some(10.)), (100., Some(9.))]);
            p.fill = filled;
            Arc::make_mut(&mut p.series)[0].fill = if filled { 0.3 } else { 0. };
            let input = Input::new(&p, size(px(224.), px(114.)), 2.);
            let clipped = super::extent(&input).unwrap();
            assert!(clipped.first_row > 150 && clipped.rows < 40);
            let full = super::Extent {
                first_row: 0,
                rows: 228,
                pixel_bytes: clipped.width as usize
                    * 228
                    * if clipped.coverage_color.is_some() {
                        1
                    } else {
                        4
                    },
                ..clipped
            };
            let a = super::draw_raster(&input, clipped, 1, &AtomicBool::new(false)).unwrap();
            let b = super::draw_raster(&input, full, 1, &AtomicBool::new(false)).unwrap();
            let stride = clipped.width as usize * 4;
            let first = clipped.first_row as usize * stride;
            let bytes = bgra(&a.image);
            let reference = bgra(&b.image);
            assert!(reference[..first].iter().all(|&b| b == 0));
            assert!(reference[first + bytes.len()..].iter().all(|&b| b == 0));
            assert!(
                bytes
                    .iter()
                    .zip(&reference[first..])
                    .all(|(a, b)| a.abs_diff(*b) <= 1)
            );
        }
    }
    #[test]
    fn threads_draw_what_one_thread_draws() {
        // A busy chart, 4400 by 1120 device pixels: a filled line over a
        // dashed one through 60 noisy samples.
        let noise = |i: usize, k: u64| {
            let mut x = (i as u64 + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15 ^ k);
            x ^= x >> 29;
            Some((x % 1000) as f64 / 10.)
        };
        let points = |k| (0..60).map(|i| (i as f64, noise(i, k))).collect::<Vec<_>>();
        let mut p = plot(points(1));
        p.end = 59.;
        p.fill = true;
        let series = Arc::make_mut(&mut p.series);
        series[0].fill = 0.3;
        series.push(
            Series::new(
                String::new(),
                points(2),
                rgb(0x28b8e0).into(),
                MetricFormat::Percent,
            )
            .dashed(true)
            .fill(0.),
        );
        let draw = |threads| {
            let started = std::time::Instant::now();
            let texture = rasterize_in(&Input::new(&p, size(px(1100.), px(280.)), 4.), threads);
            (texture.unwrap(), started.elapsed())
        };
        let (one, one_time) = draw(1);
        let (eight, eight_time) = draw(8);
        let (a, b) = (bgra(&one.image), bgra(&eight.image));
        assert_eq!(a.len(), b.len());
        // Compared premultiplied, as the renderer averages texels. A curve cut
        // at the edge of a band is subdivided anew there, which can move an
        // edge across one of the 4 by 4 coverage samples of a texel.
        let premultiplied = |c: &[u8; 4]| {
            if cfg!(target_os = "windows") {
                return c.map(u32::from);
            }
            let alpha = u32::from(c[3]);
            [
                (u32::from(c[0]) * alpha + 127) / 255,
                (u32::from(c[1]) * alpha + 127) / 255,
                (u32::from(c[2]) * alpha + 127) / 255,
                alpha,
            ]
        };
        let mut differ = 0;
        let mut worst = 0;
        for (p, q) in a.as_chunks::<4>().0.iter().zip(b.as_chunks::<4>().0) {
            let (p, q) = (premultiplied(p), premultiplied(q));
            let d = p.iter().zip(&q).map(|(x, y)| x.abs_diff(*y)).max().unwrap();
            if d > 0 {
                differ += 1;
                worst = worst.max(d);
            }
        }
        eprintln!(
            "{differ} of {} texels differ, by at most {worst}; one thread {one_time:?}, eight {eight_time:?}",
            a.len() / 4
        );
        assert!(differ * 1000 < a.len() / 4, "{differ} texels differ");
        assert!(worst <= 64, "a texel differs by {worst}");
    }

    /// Curves of any readings, a damaged day's included, at any size.
    #[test]
    fn fuzz_chart_rasters() {
        argus_fuzz::Fuzz::values("host-chart-rasters")
            .cases(200)
            .run(|input| {
                let mut s = argus_fuzz::Source::new(input);
                let extreme = s.u8().is_multiple_of(3);
                let value = |s: &mut argus_fuzz::Source| {
                    if extreme {
                        s.f64()
                    } else {
                        f64::from(s.near(120.)) - 10.
                    }
                };
                let mut at = -30.;
                let points = s.list(120, |s| {
                    at += if s.u8() == 0 {
                        0.
                    } else {
                        f64::from(s.near(6.))
                    };
                    (at, s.option(value).filter(|v| v.is_finite()))
                });
                let mut p = plot(points);
                p.fill = s.bool();
                p.smooth = s.bool();
                p.corner = s.near(4.);
                p.max = if extreme { s.f64() } else { 100. };
                p.min = if extreme { s.f64() } else { 0. };
                if s.bool() {
                    Arc::make_mut(&mut p.series)[0].dashed = true;
                }
                if s.bool() {
                    p.ticks = Some((
                        Arc::new((0..8).map(|i| f64::from(i) * 15.).collect()),
                        rgb(0x808080).into(),
                    ));
                }
                if s.bool() {
                    p.curve_fade = Some((s.near(1.), s.near(1.)));
                }
                let (width, height) = (s.near(900.), s.near(300.));
                let density = *s.pick(&[1., 1.25, 1.5, 2., 3.]);
                std::hint::black_box(
                    rasterize(&Input::new(&p, size(px(width), px(height)), density)).is_some(),
                );
            });
    }
}
