//! Multi-threaded chart band rasterizer (`draw_raster`).
#[cfg(test)]
use super::geometry::extent;
use super::geometry::{
    DASH_PERIOD, Extent, Input, Measured, Shape, band_path, clipped_run, curve, dashes, run_phases,
    tick_times,
};
use super::sprites::Texture;
#[cfg(not(target_os = "windows"))]
use super::sprites::straight_bgra;
use super::*;
use std::sync::atomic::{AtomicBool, Ordering};

/// A raster this large is drawn on several threads, one for at least this
/// many pixels: a chart shown for the first time waits for its curve, and a
/// large one (a big window, a high display density) took over 100 ms on one
/// thread. Smaller ones stay on one thread, where starting others costs more
/// than it saves.
const THREAD_PIXELS: usize = 1 << 17;
/// At most this many threads per raster, leaving cores to the rest of the app.
const MAX_THREADS: usize = 8;
/// Bands per thread, taken in turn down the texture: an area fills the lower
/// rows far more than the upper ones, and one band per thread left the lowest
/// to do most of the work.
const BANDS_PER_THREAD: usize = 2;
// Keep tiny-skia's clip boundaries identical in both formats. Changing those
// boundaries changes the subdivision and antialiasing of sloped curves.
const COVERAGE_SCRATCH_BYTES: usize = 12 << 20;

pub(super) fn band_layout(
    width: u32,
    height: u32,
    threads: usize,
    coverage: bool,
) -> (usize, usize) {
    let bands = if threads > 1 {
        threads * BANDS_PER_THREAD
    } else {
        1
    };
    let rows = (height as usize).div_ceil(bands);
    let painters = if coverage {
        let bytes_per_band = width as usize * rows * 5;
        (COVERAGE_SCRATCH_BYTES / bytes_per_band).clamp(1, threads)
    } else {
        threads
    };
    (rows, painters)
}

pub(super) fn thread_count(width: u32, height: u32) -> usize {
    static CORES: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    let cores = *CORES.get_or_init(|| {
        std::thread::available_parallelism().map_or(1, |n| n.get().clamp(1, MAX_THREADS))
    });
    (width as usize * height as usize / THREAD_PIXELS).clamp(1, cores)
}

#[cfg(test)]
pub(super) fn rasterize(plot: &Input) -> Option<Texture> {
    let layout = extent(plot)?;
    draw_raster(
        plot,
        layout,
        thread_count(layout.width, layout.rows),
        &AtomicBool::new(false),
    )
}

#[cfg(test)]
pub(super) fn rasterize_in(plot: &Input, threads: usize) -> Option<Texture> {
    draw_raster(plot, extent(plot)?, threads, &AtomicBool::new(false))
}

/// Draws the plot on `threads` threads, each drawing some horizontal bands of
/// one buffer. A band draws every shape moved up by its first row and clipped
/// to its rows, as tiny-skia tiles a pixmap too large for it.
pub(super) fn draw_raster(
    plot: &Input,
    layout: Extent,
    threads: usize,
    cancelled: &AtomicBool,
) -> Option<Texture> {
    if cancelled.load(Ordering::Relaxed) {
        return None;
    }
    let started = Instant::now();
    let Extent {
        left,
        density,
        width: pixel_width,
        rows: pixel_height,
        first_row,
        ..
    } = layout;
    let size = plot.size;
    let height = f32::from(size.height);
    let span = plot.span;
    let stroke = plot.stroke;
    let transform = tiny_skia::Transform::from_scale(density, density);
    let resolution = tiny_skia::PathStroker::compute_resolution_scale(&transform);
    let top = stroke / 2.;
    let fill = plot.fill && plot.series.iter().any(|series| series.fill > 0.);
    let mut shapes = Vec::new();
    if let Some((_, color)) = &plot.ticks {
        let color: Rgba = (*color).into();
        let color = tiny_skia::Color::from_rgba(color.r, color.g, color.b, color.a)?;
        for &tick in tick_times(plot, layout.time) {
            // A pixel wide from the tick's time, as a rule the page lays out
            // there; under every series.
            let x = plot.x(tick) as f32 - left;
            if let Some(rect) = tiny_skia::Rect::from_xywh(x, 0., 1., height) {
                shapes.push(Shape::Fill {
                    path: tiny_skia::PathBuilder::from_rect(rect),
                    color,
                    faded: false,
                });
            }
        }
    }
    // Over the clock lines and under every series, as the page lays them out.
    if plot.hatch.is_some() {
        shapes.push(Shape::Hatch);
    }
    let texels = super::hatch::Texels {
        start: plot.geometry_start,
        span,
        width: f32::from(size.width),
        height,
        left,
        density,
        mirrored: plot.mirrored,
    };
    let drawn_phases = plot.phases.lock().unwrap_or_else(|e| e.into_inner());
    if cancelled.load(Ordering::Relaxed) {
        return None;
    }
    let empty_phases = HashMap::new();
    let mut updated_phases = Vec::new();
    for (index, series) in plot.series.iter().enumerate() {
        let color: Rgba = series.color.into();
        let solid = tiny_skia::Color::from_rgba(color.r, color.g, color.b, color.a)?;
        if let Some(band) = &series.band {
            let even = tiny_skia::Color::from_rgba(
                color.r,
                color.g,
                color.b,
                color.a * series.fill.clamp(0., 1.),
            )?;
            for (upper, lower) in series.geometry.iter().zip(band.iter()) {
                let (upper, _) = clipped_run(plot, layout, upper);
                let (lower, _) = clipped_run(plot, layout, lower);
                if let Some(path) = band_path(&upper, &lower, plot.smooth) {
                    shapes.push(Shape::Fill {
                        path,
                        color: even,
                        faded: false,
                    });
                }
            }
            continue;
        }
        let mut next_phases = HashMap::new();
        for run in series.geometry.iter() {
            let (cubics, times) = clipped_run(plot, layout, run);
            if cubics.is_empty() {
                continue;
            }
            if fill
                && series.fill > 0.
                && let Some(path) = curve(&cubics, Some(height), plot.smooth, plot.corner)
            {
                shapes.push(Shape::Fill {
                    path,
                    color: tiny_skia::Color::from_rgba(
                        color.r,
                        color.g,
                        color.b,
                        color.a * series.fill.clamp(0., 1.),
                    )?,
                    faded: true,
                });
            }
            let line = if series.dashed {
                // Dashes run along the curve, so they keep their length on
                // steep spikes, and keep the phases their samples were drawn
                // at (`run_phases`), so they stay put as the curve scrolls.
                let segments = cubics
                    .into_iter()
                    .map(|cubic| Measured::new(cubic, f64::from(density)))
                    .collect::<Vec<_>>();
                let lengths = segments.iter().map(Measured::length).collect::<Vec<_>>();
                let phases = run_phases(
                    &times,
                    &lengths,
                    drawn_phases.get(index).unwrap_or(&empty_phases),
                );
                next_phases.extend(
                    times
                        .iter()
                        .map(|at| at.to_bits())
                        .zip(phases.iter().copied()),
                );
                dashes(&segments, &phases)
            } else {
                curve(&cubics, None, plot.smooth, plot.corner)
            };
            if let Some(path) = line {
                let line = tiny_skia::Stroke {
                    width: stroke,
                    line_join: tiny_skia::LineJoin::Round,
                    ..Default::default()
                };
                // What `stroke_path` would do in every band: outline the line
                // once, then fill the outline. A hairline at this density
                // takes tiny-skia's own path.
                if stroke * density > 1. {
                    if let Some(outline) = path.stroke(&line, resolution) {
                        shapes.push(Shape::Fill {
                            path: outline,
                            color: solid,
                            faded: false,
                        });
                    }
                } else {
                    shapes.push(Shape::Stroke {
                        path,
                        color: solid,
                        stroke: line,
                    });
                }
            }
        }
        if series.dashed {
            // Unwrapped phases grow as the curve scrolls; whole periods
            // leave the pattern as it is.
            let base = next_phases.values().copied().fold(f64::INFINITY, f64::min);
            let base = if base.is_finite() {
                (base / DASH_PERIOD).floor() * DASH_PERIOD
            } else {
                0.
            };
            updated_phases.push((
                index,
                next_phases
                    .into_iter()
                    .map(|(at, phase)| (at, phase - base))
                    .collect(),
            ));
        }
    }
    drop(drawn_phases);
    if cancelled.load(Ordering::Relaxed) {
        return None;
    }
    let threads = threads.max(1);
    let coverage = layout.coverage_color.is_some();
    let row = pixel_width as usize * if coverage { 1 } else { 4 };
    let (rows, painters) = band_layout(pixel_width, pixel_height, threads, coverage);
    let mut pixels = Vec::new();
    pixels.try_reserve_exact(layout.pixel_bytes).ok()?;
    pixels.resize(layout.pixel_bytes, 0);
    // Fade the curve's premultiplied ink under a vitals readout. A translucent
    // image over the whole card also quantizes its otherwise uniform background.
    let curve_fade = plot.curve_fade.and_then(|(start, end)| {
        // Texture x runs the same way as time, so a mirrored raster fades at
        // the other end, under the readout the layout moved there.
        let x = |fraction: f32| {
            let fraction = if plot.mirrored {
                1. - fraction
            } else {
                fraction
            };
            (f32::from(size.width) * fraction - left) * density
        };
        let shader = tiny_skia::LinearGradient::new(
            tiny_skia::Point::from_xy(x(start), 0.),
            tiny_skia::Point::from_xy(x(end), 0.),
            vec![
                tiny_skia::GradientStop::new(0., tiny_skia::Color::TRANSPARENT),
                tiny_skia::GradientStop::new(1., tiny_skia::Color::WHITE),
            ],
            tiny_skia::SpreadMode::Pad,
            tiny_skia::Transform::identity(),
        )?;
        let paint = tiny_skia::Paint {
            shader,
            blend_mode: tiny_skia::BlendMode::DestinationIn,
            anti_alias: false,
            ..Default::default()
        };
        let (from, span) = if plot.mirrored {
            let from = x(end).clamp(0., pixel_width as f32);
            (from, pixel_width as f32 - from)
        } else {
            (0., x(end).clamp(0., pixel_width as f32))
        };
        Some(((from, span), paint))
    });
    let paint = |first: usize, pixels: &mut [u8], fade: &mut Option<tiny_skia::Mask>| {
        let first = first + first_row as usize;
        let count = (pixels.len() / (pixel_width as usize * 4)) as u32;
        if let Some(mut pixmap) = tiny_skia::PixmapMut::from_bytes(pixels, pixel_width, count) {
            let transform = transform.post_translate(0., -(first as f32));
            // Areas fade from their opacity at the chart's top to nothing at its
            // bottom: a solid fill through this row mask, which costs a fraction
            // of a gradient shader's per-pixel work.
            if fill {
                if fade.as_ref().is_none_or(|mask| mask.height() != count) {
                    *fade = None;
                    *fade = tiny_skia::Mask::new(pixel_width, count);
                }
                if let Some(mask) = fade.as_mut() {
                    for (index, line) in mask
                        .data_mut()
                        .chunks_exact_mut(pixel_width as usize)
                        .enumerate()
                    {
                        let y = ((first + index) as f32 + 0.5) / density;
                        let level = ((height - y) / (height - top)).clamp(0., 1.);
                        // Down to nothing at the bottom, as the interface's gradient.
                        // The renderer averages premultiplied texels (see
                        // `paint_image_subpixel`), so the noisy straight colour of
                        // the faintest rows stays invisible.
                        line.fill((level * 255. + 0.5) as u8);
                    }
                }
            }
            for shape in &shapes {
                match shape {
                    Shape::Fill { path, color, faded } => {
                        let mask = if *faded { fade.as_ref() } else { None };
                        if *faded && mask.is_none() {
                            continue;
                        }
                        pixmap.fill_path(
                            path,
                            &tiny_skia::Paint {
                                shader: tiny_skia::Shader::SolidColor(*color),
                                anti_alias: true,
                                ..Default::default()
                            },
                            tiny_skia::FillRule::Winding,
                            transform,
                            mask,
                        );
                    }
                    Shape::Stroke {
                        path,
                        color,
                        stroke,
                    } => pixmap.stroke_path(
                        path,
                        &tiny_skia::Paint {
                            shader: tiny_skia::Shader::SolidColor(*color),
                            anti_alias: true,
                            ..Default::default()
                        },
                        stroke,
                        transform,
                        None,
                    ),
                    Shape::Hatch => {
                        if let Some(hatch) = &plot.hatch {
                            super::hatch::paint(
                                hatch,
                                &texels,
                                pixmap.data_mut(),
                                pixel_width,
                                first,
                            );
                        }
                    }
                }
            }
            if let Some(((from, span), paint)) = &curve_fade
                && let Some(rect) = tiny_skia::Rect::from_xywh(*from, 0., *span, count as f32)
            {
                pixmap.fill_rect(rect, paint, tiny_skia::Transform::identity(), None);
            }
        }
    };
    let draw = |bands: Vec<(usize, &mut [u8])>| {
        let mut scratch = Vec::new();
        let mut fade = None;
        for (first, output) in bands {
            if cancelled.load(Ordering::Relaxed) {
                return;
            }
            if coverage {
                // Paint into the same reusable band for every assignment to
                // this worker. Only the output alpha survives between jobs.
                scratch.clear();
                scratch.resize(output.len() * 4, 0);
                paint(first, &mut scratch, &mut fade);
                for (alpha, pixel) in output.iter_mut().zip(scratch.as_chunks::<4>().0) {
                    *alpha = pixel[3];
                }
            } else {
                paint(first, output, &mut fade);
                #[cfg(target_os = "windows")]
                for pixel in output.as_chunks_mut::<4>().0 {
                    pixel.swap(0, 2);
                }
                #[cfg(not(target_os = "windows"))]
                straight_bgra(output);
            }
        }
    };
    let mut work = (0..painters).map(|_| Vec::new()).collect::<Vec<_>>();
    for (index, band) in pixels.chunks_mut(rows * row).enumerate() {
        work[index % painters].push((index * rows, band));
    }
    run_scoped_bands(work, &draw);
    if cancelled.load(Ordering::Relaxed) {
        return None;
    }
    let image = match layout.coverage_color {
        #[cfg(target_os = "windows")]
        Some(color) => RenderImage::from_coverage(
            image::GrayImage::from_raw(pixel_width, pixel_height, pixels)?,
            color,
        ),
        _ => RenderImage::new(vec![image::Frame::new(image::RgbaImage::from_raw(
            pixel_width,
            pixel_height,
            pixels,
        )?)]),
    };
    if !updated_phases.is_empty()
        && !publish_phases(&plot.phases, plot.series.len(), updated_phases, cancelled)
    {
        return None;
    }
    if gpui_kit::gpui::profiler::phase_trace_enabled() {
        println!(
            "{}",
            serde_json::json!({"event":"chart-raster","width":pixel_width,"height":pixel_height,
            "firstRow":first_row,"rgbaBytes":u64::from(pixel_width)*u64::from(pixel_height)*4,
            "pixelBytes":layout.pixel_bytes,"workingBytes":layout.working_bytes,"density":density,
            "threads":painters,"bandRows":rows,"us":started.elapsed().as_micros(),"atQpc":gpui_kit::gpui::profiler::trace_clock_100ns()})
        );
    }
    Some(Texture {
        image: Arc::new(image),
        series: plot.series.clone(),
        #[cfg(target_os = "windows")]
        has_fill: fill,
        offset: point(px(left), px(first_row as f32 / density)),
        size: gpui_kit::gpui::size(
            px(pixel_width as f32 / density),
            px(pixel_height as f32 / density),
        ),
        plot_size: size,
        geometry_start: plot.geometry_start,
        span,
        min: plot.min,
        max: plot.max,
        top,
        mirrored: plot.mirrored,
        content: plot.content,
    })
}

const IDLE_WORKER_TTL: Duration = Duration::from_secs(5);

fn publish_phases(
    history: &super::geometry::DashPhases,
    series: usize,
    updates: Vec<(usize, HashMap<u64, f64>)>,
    cancelled: &AtomicBool,
) -> bool {
    // A resize can start another worker for the same series. Its dash
    // history must survive a superseded worker finishing out of order.
    let mut phases = history.lock().unwrap_or_else(|e| e.into_inner());
    if cancelled.load(Ordering::Relaxed) {
        return false;
    }
    phases.resize_with(series, HashMap::new);
    for (index, samples) in updates {
        phases[index] = samples;
    }
    true
}

#[cfg(test)]
mod phase_tests {
    use super::{AtomicBool, HashMap, publish_phases};
    #[test]
    fn superseded_raster_cannot_overwrite_newer_dash_phases() {
        let history = Default::default();
        let revision = |at| vec![(0, HashMap::from([(at, 3.)]))];
        assert!(publish_phases(
            &history,
            1,
            revision(10),
            &AtomicBool::new(false)
        ));
        assert!(!publish_phases(
            &history,
            1,
            revision(9),
            &AtomicBool::new(true)
        ));
        assert_eq!(history.lock().unwrap()[0], HashMap::from([(10, 3.)]));
    }
}

struct BandPool {
    state: std::sync::Mutex<BandPoolState>,
    wake: std::sync::Condvar,
}

#[derive(Default)]
struct BandPoolState {
    queue: std::collections::VecDeque<Box<dyn FnOnce() + Send + 'static>>,
    idle: usize,
    live: usize,
}

impl BandPool {
    fn global() -> &'static Self {
        static POOL: std::sync::OnceLock<BandPool> = std::sync::OnceLock::new();
        POOL.get_or_init(|| Self {
            state: std::sync::Mutex::new(BandPoolState::default()),
            wake: std::sync::Condvar::new(),
        })
    }

    fn submit(&'static self, job: Box<dyn FnOnce() + Send + 'static>) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state.queue.push_back(job);
        if state.idle > 0 {
            self.wake.notify_one();
            return;
        }
        if state.live < MAX_THREADS.saturating_sub(1) {
            state.live += 1;
            drop(state);
            if std::thread::Builder::new()
                .name("argus-chart-band".into())
                .spawn(move || self.worker_loop())
                .is_err()
            {
                let mut fallback = Vec::new();
                {
                    let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
                    state.live = state.live.saturating_sub(1);
                    if state.live == 0 {
                        fallback.extend(state.queue.drain(..));
                    } else {
                        self.wake.notify_one();
                    }
                }
                for job in fallback {
                    job();
                }
            }
        } else {
            self.wake.notify_one();
        }
    }

    fn worker_loop(&self) {
        loop {
            let job = {
                let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
                loop {
                    if let Some(job) = state.queue.pop_front() {
                        break Some(job);
                    }
                    state.idle += 1;
                    let (mut next, timeout) = self
                        .wake
                        .wait_timeout(state, IDLE_WORKER_TTL)
                        .unwrap_or_else(|e| e.into_inner());
                    next.idle = next.idle.saturating_sub(1);
                    state = next;
                    if timeout.timed_out() && state.queue.is_empty() {
                        state.live = state.live.saturating_sub(1);
                        return;
                    }
                }
            };
            if let Some(job) = job {
                job();
            }
        }
    }
}

/// Executes disjoint horizontal pixel bands across warm worker threads without
/// spawning and tearing down OS threads (`DLL_THREAD_ATTACH`) on every sample.
fn run_scoped_bands<'scope, F>(work: Vec<Vec<(usize, &'scope mut [u8])>>, draw: &'scope F)
where
    F: Fn(Vec<(usize, &'scope mut [u8])>) + Sync,
{
    struct Completion {
        remaining: std::sync::Mutex<usize>,
        done: std::sync::Condvar,
    }
    struct JobFinish(Arc<Completion>);
    impl Drop for JobFinish {
        fn drop(&mut self) {
            let mut rem = self.0.remaining.lock().unwrap_or_else(|e| e.into_inner());
            *rem -= 1;
            if *rem == 0 {
                self.0.done.notify_all();
            }
        }
    }
    struct ScopeGuard(Arc<Completion>);
    impl Drop for ScopeGuard {
        fn drop(&mut self) {
            let mut rem = self.0.remaining.lock().unwrap_or_else(|e| e.into_inner());
            while *rem > 0 {
                rem = self.0.done.wait(rem).unwrap_or_else(|e| e.into_inner());
            }
        }
    }

    let mut iter = work.into_iter();
    let here = iter.next().expect("at least one chart painter");
    let remote: Vec<_> = iter.collect();
    if remote.is_empty() {
        draw(here);
        return;
    }
    let completion = Arc::new(Completion {
        remaining: std::sync::Mutex::new(remote.len()),
        done: std::sync::Condvar::new(),
    });
    let _guard = ScopeGuard(completion.clone());
    let pool = BandPool::global();
    for bands in remote {
        let finish = JobFinish(completion.clone());
        let task: Box<dyn FnOnce() + Send + 'scope> = Box::new(move || {
            let _finish = finish;
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                draw(bands);
            }));
        });
        // SAFETY: `_guard` blocks `run_scoped_bands` from returning (even on
        // panic) until every submitted `task` has finished and dropped.
        let erased: Box<dyn FnOnce() + Send + 'static> = unsafe { std::mem::transmute(task) };
        pool.submit(erased);
    }
    draw(here);
}
