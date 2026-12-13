//! Chart raster geometry: cache keys, overscanned clipping, monotone cubics, and dash phase tracking.
use super::sprites::{MAX_BUILD_BYTES, MAX_DIMENSION};
use super::*;
use std::hash::{Hash, Hasher};

/// Where each sample sits in the dash pattern, by sample time, per series:
/// unwrapped, in logical pixels along the pattern (see `run_phases`). Kept
/// between rasterizations, so that the dashes stay where they were drawn.
pub(in crate::frontend) type DashPhases = Arc<std::sync::Mutex<Vec<HashMap<u64, f64>>>>;

/// Dash and gap lengths of a secondary series, logical pixels.
const DASH: f64 = 4.;
const DASH_GAP: f64 = 3.;
pub(super) const DASH_PERIOD: f64 = DASH + DASH_GAP;
/// How far a segment's dashes may stretch or shrink to keep the phases its
/// samples were drawn at, when the segment changed length: it bends anew
/// when a neighbouring sample arrives or drops off, and every segment does
/// when the scale changes. Beyond this the segment takes its own length.
#[cfg(test)]
pub(super) const DASH_STRETCH: f64 = 0.25;
#[cfg(not(test))]
const DASH_STRETCH: f64 = 0.25;

// Include the clock's display lag and a few neighbouring samples. Geometry
// beyond this margin cannot enter the plot before the next revision.
const OVERSCAN: f64 = 0.125;
pub(super) const LARGE_PLOT_PIXELS: f32 = 1024. * 1024.;

pub(super) struct Input {
    pub(super) series: Arc<Vec<Series>>,
    pub(super) geometry_start: f64,
    pub(super) span: f64,
    pub(super) min: f64,
    pub(super) max: f64,
    pub(super) fill: bool,
    pub(super) curve_fade: Option<(f32, f32)>,
    pub(super) size: Size<Pixels>,
    pub(super) density: f32,
    pub(super) stroke: f32,
    pub(super) smooth: bool,
    pub(super) phases: DashPhases,
    pub(super) content: u64,
    pub(super) ticks: Option<(Arc<Vec<f64>>, Hsla)>,
    pub(super) hatch: Option<Arc<super::Hatch>>,
    pub(super) corner: f32,
    /// Whether time runs right to left, as the interface is read.
    pub(super) mirrored: bool,
}

impl Input {
    pub(super) fn new(plot: &TimePlot, size: Size<Pixels>, density: f32) -> Self {
        Self {
            series: plot.series.clone(),
            geometry_start: plot.geometry_start,
            span: plot.raster_span.unwrap_or(plot.end - plot.start).max(1.),
            min: plot.min,
            max: plot.max,
            fill: plot.fill,
            curve_fade: plot.curve_fade,
            size,
            density,
            stroke: f32::from(theme::dimension("chartStrokeWidth")),
            smooth: plot.smooth,
            phases: plot.dash_phases.clone(),
            content: plot.content(),
            ticks: plot.ticks.clone(),
            hatch: plot.hatch.clone().filter(|hatch| !hatch.is_empty()),
            corner: plot.corner,
            mirrored: gpui_kit::gpui::is_right_to_left_interface(),
        }
    }

    /// Where a time is drawn across the raster: in a mirrored interface the
    /// newest sample is at the left edge and time runs right to left.
    pub(super) fn x(&self, at: f64) -> f64 {
        let width = f64::from(f32::from(self.size.width));
        let x = (at - self.geometry_start) / self.span * width;
        if self.mirrored { width - x } else { x }
    }

    /// Coverage can represent overlapping strokes and fills only when they
    /// share one straight colour. Opacity remains part of each drawing operation.
    fn coverage_color(&self) -> Option<[u8; 3]> {
        if !cfg!(target_os = "windows") {
            return None;
        }
        let rgb = |color: Hsla| {
            let Rgba { r, g, b, .. } = color.into();
            [r, g, b]
        };
        let mut colors = self
            .series
            .iter()
            .map(|s| rgb(s.color))
            .chain(self.ticks.iter().map(|(_, c)| rgb(*c)))
            .chain(self.hatch.iter().map(|hatch| rgb(hatch.color)));
        // A label's image keeps colours of its own.
        if self
            .hatch
            .as_ref()
            .is_some_and(|hatch| !hatch.labels.is_empty())
        {
            return None;
        }
        let color = colors.next()?;
        colors
            .all(|other| other == color)
            .then(|| color.map(|channel| (channel * 255.).round() as u8))
    }
}

pub(super) fn geometry_key(runs: &[Vec<(f64, f64)>]) -> u64 {
    let mut key = std::collections::hash_map::DefaultHasher::new();
    for run in runs {
        run.len().hash(&mut key);
        for (x, y) in run {
            x.to_bits().hash(&mut key);
            y.to_bits().hash(&mut key);
        }
    }
    key.finish()
}

pub(super) fn key(plot: &TimePlot, size: Size<Pixels>, density: f32) -> u64 {
    let mut key = std::collections::hash_map::DefaultHasher::new();
    for value in [
        plot.geometry_start,
        plot.raster_span.unwrap_or(plot.end - plot.start),
        plot.min,
        plot.max,
    ] {
        value.to_bits().hash(&mut key);
    }
    for value in [
        f32::from(size.width),
        f32::from(size.height),
        density,
        f32::from(theme::dimension("chartStrokeWidth")),
    ] {
        value.to_bits().hash(&mut key);
    }
    plot.fill.hash(&mut key);
    plot.curve_fade
        .map(|(start, end)| (start.to_bits(), end.to_bits()))
        .hash(&mut key);
    plot.smooth.hash(&mut key);
    plot.corner.to_bits().hash(&mut key);
    plot.content().hash(&mut key);
    gpui_kit::gpui::is_right_to_left_interface().hash(&mut key);
    if let Some((ticks, color)) = &plot.ticks {
        for tick in ticks.iter() {
            tick.to_bits().hash(&mut key);
        }
        for value in [color.h, color.s, color.l, color.a] {
            value.to_bits().hash(&mut key);
        }
    }
    if let Some(hatch) = plot.hatch.as_deref().filter(|hatch| !hatch.is_empty()) {
        hatch.hash(&mut key);
    }
    for series in plot.series.iter() {
        series.geometry_key.hash(&mut key);
        series.dashed.hash(&mut key);
        series.fill.to_bits().hash(&mut key);
        for value in [
            series.color.h,
            series.color.s,
            series.color.l,
            series.color.a,
        ] {
            value.to_bits().hash(&mut key);
        }
    }
    key.finish()
}

pub(super) fn density(window: &Window) -> f32 {
    window.scale_factor()
        * theme::design()["layout"]["chartRasterScale"]
            .as_f64()
            .expect("chart raster scale") as f32
}

/// Tiny-skia antialiases the stroke at either density. Keep supersampling for
/// small charts and avoid a fourfold pixel buffer for a large device viewport.
pub(super) fn plot_density(
    size: Size<Pixels>,
    device_scale: f32,
    preferred: f32,
    large_layer: bool,
) -> f32 {
    let device_pixels = f32::from(size.width) * f32::from(size.height) * device_scale.powi(2);
    if cfg!(target_os = "windows")
        && (device_pixels >= LARGE_PLOT_PIXELS || (large_layer && device_pixels >= 256. * 256.))
    {
        preferred.min(device_scale)
    } else {
        preferred
    }
}

pub(super) fn reduced_density(size: Size<Pixels>, scale: f32) -> f32 {
    let base = scale.min(1.);
    let area = f32::from(size.width) * f32::from(size.height) * base * base;
    base * ((512. * 1024.) / area.max(1.)).sqrt().min(1.)
}

/// One piece of a curve between two samples, as a cubic Bezier (start,
/// control, control, end) in texture coordinates.
#[derive(Clone, Copy)]
pub(super) struct Cubic(pub(super) [(f64, f64); 4]);

impl Cubic {
    fn clamp_y(mut self, (min, max): (f64, f64)) -> Self {
        for p in &mut self.0 {
            p.1 = p.1.clamp(min, max);
        }
        self
    }

    /// The pieces of the curve through `points`: the monotone cubic, whose
    /// control points sit at thirds of each segment so that x runs linearly
    /// with the parameter, or straight lines.
    fn through(points: &[(f64, f64)], smooth: bool) -> Vec<Self> {
        if points.len() < 2 {
            return Vec::new();
        }
        let tangent = if smooth {
            super::curve_tangents(points)
        } else {
            vec![0.; points.len()]
        };
        points
            .windows(2)
            .enumerate()
            .map(|(i, pair)| {
                let ((x, y), (next_x, next_y)) = (pair[0], pair[1]);
                let third = (next_x - x) / 3.;
                let (c1, c2) = if smooth {
                    (y + tangent[i] * third, next_y - tangent[i + 1] * third)
                } else {
                    (y + (next_y - y) / 3., next_y - (next_y - y) / 3.)
                };
                Self([
                    (x, y),
                    (x + third, c1),
                    (next_x - third, c2),
                    (next_x, next_y),
                ])
            })
            .collect()
    }

    fn at(&self, t: f64) -> (f64, f64) {
        let [p0, p1, p2, p3] = self.0;
        let u = 1. - t;
        let (a, b, c, d) = (u * u * u, 3. * u * u * t, 3. * u * t * t, t * t * t);
        (
            a * p0.0 + b * p1.0 + c * p2.0 + d * p3.0,
            a * p0.1 + b * p1.1 + c * p2.1 + d * p3.1,
        )
    }

    /// Both halves at `t` (de Casteljau).
    fn split(&self, t: f64) -> (Self, Self) {
        let lerp = |a: (f64, f64), b: (f64, f64)| (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t);
        let [p0, p1, p2, p3] = self.0;
        let (a, b, c) = (lerp(p0, p1), lerp(p1, p2), lerp(p2, p3));
        let (d, e) = (lerp(a, b), lerp(b, c));
        let f = lerp(d, e);
        (Self([p0, a, d, f]), Self([f, e, c, p3]))
    }

    /// The part from `t0` to `t1`: the same curve, as a cubic of its own.
    fn part(&self, t0: f64, t1: f64) -> Self {
        let head = if t1 < 1. { self.split(t1).0 } else { *self };
        if t0 <= 0. || t1 <= 0. {
            head
        } else {
            head.split((t0 / t1).min(1.)).1
        }
    }
}

/// A cubic and its arc length at evenly spaced parameters about a texel
/// apart, to cut dashes by length. The dashes are cut here rather than by
/// tiny-skia, whose own length estimate differs by a fraction of a pixel:
/// phases measured here then repeat exactly when the curve is drawn again.
pub(super) struct Measured {
    cubic: Cubic,
    lengths: Vec<f64>,
}

impl Measured {
    pub(super) fn new(cubic: Cubic, density: f64) -> Self {
        let [p0, p1, p2, p3] = cubic.0;
        let distance = |a: (f64, f64), b: (f64, f64)| (b.0 - a.0).hypot(b.1 - a.1);
        let hull = distance(p0, p1) + distance(p1, p2) + distance(p2, p3);
        let pieces = ((hull * density).ceil() as usize).clamp(4, 4096);
        let mut lengths = Vec::with_capacity(pieces + 1);
        lengths.push(0.);
        let mut previous = p0;
        let mut length = 0.;
        for step in 1..=pieces {
            let point = cubic.at(step as f64 / pieces as f64);
            length += distance(previous, point);
            lengths.push(length);
            previous = point;
        }
        Self { cubic, lengths }
    }

    pub(super) fn length(&self) -> f64 {
        self.lengths.last().copied().unwrap_or(0.)
    }

    /// The parameter `along` the curve from its start.
    fn t_at(&self, along: f64) -> f64 {
        let pieces = self.lengths.len() - 1;
        let index = self
            .lengths
            .partition_point(|&l| l < along)
            .clamp(1, pieces);
        let (a, b) = (self.lengths[index - 1], self.lengths[index]);
        let f = if b > a {
            ((along - a) / (b - a)).clamp(0., 1.)
        } else {
            0.
        };
        (index as f64 - 1. + f) / pieces as f64
    }
}

/// Where each sample of a run sits in the dash pattern, so that the dashes
/// stay on the curve like a printed pattern as it scrolls and is drawn again
/// for each sample. A sample drawn before keeps its phase whenever the
/// segment from the previous sample can take it by stretching its dashes at
/// most `DASH_STRETCH` (the phase counts modulo the period): a segment that
/// did not change keeps its dashes exactly, one bent anew by a neighbouring
/// sample changes only within itself, and nothing beyond it moves. Other
/// samples (new ones, or past a segment that changed too much) continue the
/// pattern along the curve.
pub(super) fn run_phases(times: &[f64], lengths: &[f64], known: &HashMap<u64, f64>) -> Vec<f64> {
    let n = times.len();
    let drawn = |i: usize| known.get(&times[i].to_bits()).copied();
    let mut phases = vec![0.; n];
    let Some(first) = (0..n).find(|&i| drawn(i).is_some()) else {
        for i in 1..n {
            phases[i] = phases[i - 1] + lengths[i - 1];
        }
        return phases;
    };
    phases[first] = drawn(first).unwrap_or(0.);
    for i in (0..first).rev() {
        phases[i] = phases[i + 1] - lengths[i];
    }
    for i in first..n - 1 {
        let natural = phases[i] + lengths[i];
        phases[i + 1] = drawn(i + 1)
            .map(|phase| phase + ((natural - phase) / DASH_PERIOD).round() * DASH_PERIOD)
            .filter(|phase| {
                let stretch = (phase - phases[i]) / lengths[i];
                lengths[i] > 0. && (stretch - 1.).abs() <= DASH_STRETCH
            })
            .unwrap_or(natural);
    }
    phases
}

/// The dashes of a run, cut from its cubics: segment `i` runs through the
/// pattern from `phases[i]` to `phases[i + 1]`, spread evenly along it. A dash
/// that runs on past a sample continues the same contour, so the stroke
/// joins there as the solid line does.
pub(super) fn dashes(segments: &[Measured], phases: &[f64]) -> Option<tiny_skia::Path> {
    let mut path = tiny_skia::PathBuilder::new();
    let mut open = false;
    for (i, segment) in segments.iter().enumerate() {
        let (from, to) = (phases[i], phases[i + 1]);
        let length = segment.length();
        if !(to > from && length > 0.) {
            open = false;
            continue;
        }
        let scale = length / (to - from);
        let mut reached = false;
        let mut first = true;
        let mut k = (from / DASH_PERIOD).floor();
        while k * DASH_PERIOD < to {
            let (a, b) = (
                (k * DASH_PERIOD).max(from),
                (k * DASH_PERIOD + DASH).min(to),
            );
            k += 1.;
            if b - a <= 1e-9 {
                continue;
            }
            let piece = segment.cubic.part(
                segment.t_at((a - from) * scale),
                segment.t_at((b - from) * scale),
            );
            let [start, c1, c2, end] = piece.0.map(|(x, y)| (x as f32, y as f32));
            if !(first && open && a <= from) {
                path.move_to(start.0, start.1);
            }
            path.cubic_to(c1.0, c1.1, c2.0, c2.1, end.0, end.1);
            first = false;
            reached = b >= to;
        }
        open = reached;
    }
    path.finish()
}

/// Keep the original monotone tangents at the clip edges. In each cubic x
/// is linear in its parameter, so the time window cuts the exact curve.
pub(super) fn clipped_run(
    plot: &Input,
    layout: Extent,
    run: &[(f64, f64)],
) -> (Vec<Cubic>, Vec<f64>) {
    let visible = visible_samples(run, layout.time);
    let mut times = Vec::new();
    let mut pieces = Vec::new();
    if visible.len() < 2 {
        return (pieces, times);
    }
    let start = visible.start.saturating_sub(1);
    let neighbours = &run[start..(visible.end + 1).min(run.len())];
    let plot_height = f32::from(plot.size.height);
    let height = f64::from(plot_height);
    let scale = (plot.max - plot.min).max(f64::EPSILON);
    let x = |at| plot.x(at) - f64::from(layout.left);
    let points = neighbours
        .iter()
        .map(|&(at, v)| {
            (
                x(at),
                height - (v - plot.min) / scale * f64::from(plot_height - plot.stroke / 2.),
            )
        })
        .collect::<Vec<_>>();
    let inset = f64::from(plot.stroke + 2. / layout.density);
    let vertical = (-inset, height + inset);
    for (index, cubic) in Cubic::through(&points, plot.smooth)
        .into_iter()
        .enumerate()
        .skip(visible.start - start)
        .take(visible.len() - 1)
    {
        let (a, b) = (neighbours[index].0, neighbours[index + 1].0);
        let (from, to) = (a.max(layout.time.0), b.min(layout.time.1));
        if to < from || (from == to && b != a) {
            continue;
        }
        let mut cubic = cubic;
        if from != a || to != b {
            cubic = cubic.part((from - a) / (b - a), (to - a) / (b - a));
            // Direct time projection also retains precision at a distant predecessor.
            let (left, right) = (x(from), x(to));
            for (i, point) in cubic.0.iter_mut().enumerate() {
                point.0 = left + (right - left) * (i as f64 / 3.);
            }
        }
        if !cubic.0.iter().all(|(x, y)| x.is_finite() && y.is_finite()) {
            return (Vec::new(), Vec::new());
        }
        if times.is_empty() {
            times.push(from);
        }
        // Retain the visible portion of an off-scale peak and its fill. A dash
        // must never enumerate the invisible length above or below the plot.
        let (y0, y1) = (cubic.0[0].1, cubic.0[3].1);
        let edges = if y0 <= y1 {
            [vertical.0, vertical.1]
        } else {
            [vertical.1, vertical.0]
        };
        let mut begin = 0.;
        for edge in edges {
            if y0.min(y1) < edge && edge < y0.max(y1) {
                let (mut lo, mut hi) = (begin, 1.);
                for _ in 0..48 {
                    let mid = (lo + hi) * 0.5;
                    if (cubic.at(mid).1 < edge) == (y0 < y1) {
                        lo = mid;
                    } else {
                        hi = mid;
                    }
                }
                let cut = (lo + hi) * 0.5;
                pieces.push(cubic.part(begin, cut).clamp_y(vertical));
                times.push(from + (to - from) * cut);
                begin = cut;
            }
        }
        pieces.push(cubic.part(begin, 1.).clamp_y(vertical));
        times.push(to);
    }
    (pieces, times)
}

pub(super) fn curve(
    cubics: &[Cubic],
    baseline: Option<f32>,
    smooth: bool,
    corner: f32,
) -> Option<tiny_skia::Path> {
    let mut path = tiny_skia::PathBuilder::new();
    let (x, y) = cubics.first()?.0[0];
    if let Some(base) = baseline {
        path.move_to(x as f32, base);
        path.line_to(x as f32, y as f32);
    } else {
        path.move_to(x as f32, y as f32);
    }
    if smooth {
        for cubic in cubics {
            let [_, c1, c2, end] = cubic.0.map(|(x, y)| (x as f32, y as f32));
            path.cubic_to(c1.0, c1.1, c2.0, c2.1, end.0, end.1);
        }
    } else {
        // Straight segments, each bend rounded by `corner` at most and by no
        // more than half of either side: steps a few pixels wide keep their
        // flats.
        let ends = cubics
            .iter()
            .map(|cubic| (cubic.0[3].0 as f32, cubic.0[3].1 as f32))
            .collect::<Vec<_>>();
        let mut previous = (x as f32, y as f32);
        for (index, &point) in ends.iter().enumerate() {
            let next = ends.get(index + 1).filter(|_| corner > 0.);
            let rounded = next.and_then(|&next| {
                let (ax, ay) = (point.0 - previous.0, point.1 - previous.1);
                let (bx, by) = (next.0 - point.0, next.1 - point.1);
                let (a, b) = (ax.hypot(ay), bx.hypot(by));
                let radius = corner.min(a / 2.).min(b / 2.);
                (radius > 0.01 && (ax * by - ay * bx).abs() > 1e-4 * a * b).then(|| {
                    (
                        (point.0 - ax / a * radius, point.1 - ay / a * radius),
                        (point.0 + bx / b * radius, point.1 + by / b * radius),
                    )
                })
            });
            match rounded {
                Some((into, out)) => {
                    path.line_to(into.0, into.1);
                    path.quad_to(point.0, point.1, out.0, out.1);
                }
                None => path.line_to(point.0, point.1),
            }
            previous = point;
        }
    }
    if let Some(base) = baseline {
        path.line_to(cubics.last()?.0[3].0 as f32, base);
        path.close();
    }
    path.finish()
}

/// The area between two edges of one band: the upper one left to right, the
/// lower one back.
pub(super) fn band_path(upper: &[Cubic], lower: &[Cubic], smooth: bool) -> Option<tiny_skia::Path> {
    let mut path = tiny_skia::PathBuilder::new();
    let (x, y) = upper.first()?.0[0];
    path.move_to(x as f32, y as f32);
    for cubic in upper {
        let [_, c1, c2, end] = cubic.0.map(|(x, y)| (x as f32, y as f32));
        if smooth {
            path.cubic_to(c1.0, c1.1, c2.0, c2.1, end.0, end.1);
        } else {
            path.line_to(end.0, end.1);
        }
    }
    let (x, y) = lower.last()?.0[3];
    path.line_to(x as f32, y as f32);
    for cubic in lower.iter().rev() {
        let [start, c1, c2, _] = cubic.0.map(|(x, y)| (x as f32, y as f32));
        if smooth {
            path.cubic_to(c2.0, c2.1, c1.0, c1.1, start.0, start.1);
        } else {
            path.line_to(start.0, start.1);
        }
    }
    path.close();
    path.finish()
}

/// What a raster draws, built once and drawn into every band in order.
pub(super) enum Shape {
    /// A filled path; an area fades through the row mask.
    Fill {
        path: tiny_skia::Path,
        color: tiny_skia::Color,
        faded: bool,
    },
    /// A line too thin to outline once (a hairline at this density).
    Stroke {
        path: tiny_skia::Path,
        color: tiny_skia::Color,
        stroke: tiny_skia::Stroke,
    },
    /// The hatched stretches (`Input::hatch`), in their place in the order.
    Hatch,
}

#[derive(Clone, Copy)]
pub(super) struct Extent {
    pub(super) time: (f64, f64),
    pub(super) left: f32,
    pub(super) density: f32,
    pub(super) width: u32,
    pub(super) first_row: u32,
    pub(super) rows: u32,
    pub(super) coverage_color: Option<[u8; 3]>,
    pub(super) pixel_bytes: usize,
    pub(super) working_bytes: usize,
}

/// The clock lines (sorted) inside the raster's time window.
pub(super) fn tick_times(plot: &Input, (start, end): (f64, f64)) -> &[f64] {
    let Some((ticks, _)) = &plot.ticks else {
        return &[];
    };
    let first = ticks.partition_point(|t| *t < start);
    let last = ticks.partition_point(|t| *t <= end).max(first);
    &ticks[first..last]
}

/// Samples touching the interval, including both ends of a crossing segment.
fn visible_samples(run: &[(f64, f64)], (start, end): (f64, f64)) -> std::ops::Range<usize> {
    let first = run.partition_point(|p| p.0 < start).saturating_sub(1);
    let last = (run.partition_point(|p| p.0 <= end) + 1).min(run.len());
    first..last
}

pub(super) fn extent(plot: &Input) -> Option<Extent> {
    let width = f32::from(plot.size.width);
    let height = f32::from(plot.size.height);
    let span = plot.span;
    let time = (
        plot.geometry_start - span * OVERSCAN,
        plot.geometry_start + span * (1. + OVERSCAN),
    );
    if ![width, height, plot.density]
        .into_iter()
        .all(|n| n.is_finite() && n > 0.)
        || width.max(height) > 4. * MAX_DIMENSION as f32
        || !plot.stroke.is_finite()
        || plot.stroke < 0.
        || !time.0.is_finite()
        || !time.1.is_finite()
        || time.1 <= time.0
        || !span.is_finite()
        || span <= 0.
        || !(plot.max - plot.min).is_finite()
    {
        return None;
    }
    let x = |at: f64| plot.x(at.clamp(time.0, time.1)) as f32;
    let scale = (plot.max - plot.min).max(f64::EPSILON);
    let y = |value: f64| {
        (height as f64 - (value - plot.min) / scale * (height - plot.stroke / 2.) as f64) as f32
    };
    // Keep small atlas allocations stable as a newly opened plot fills.
    // For a large raster, omit wide stretches with no recorded samples.
    let (mut first, mut last) = if width * height * plot.density.powi(2) >= LARGE_PLOT_PIXELS {
        (f32::INFINITY, f32::NEG_INFINITY)
    } else {
        (0., width)
    };
    let (mut top, mut bottom) = (f32::INFINITY, f32::NEG_INFINITY);
    for series in plot.series.iter() {
        // A band's lower edge takes rows too.
        let runs = series
            .geometry
            .iter()
            .chain(series.band.iter().flat_map(|band| band.iter()));
        for run in runs {
            let points = &run[visible_samples(run, time)];
            if points.len() < 2 {
                continue;
            }
            // Time runs left to right, or right to left in a mirrored raster,
            // so either end of the run may hold the box's first x.
            let (start_x, end_x) = (x(points[0].0), x(points.last()?.0));
            first = first.min(start_x.min(end_x));
            last = last.max(start_x.max(end_x));
            // A monotone cubic stays between its endpoint values. Filled runs
            // also cover the rows down to the plot baseline.
            for &(_, v) in points {
                top = top.min(y(v));
                bottom = bottom.max(y(v));
            }
            if plot.fill && series.fill > 0. {
                bottom = bottom.max(height);
            }
        }
    }
    // Clock lines run the plot's full height, and keep the texture on
    // through the overscan they fall in, so that one moving in from an edge
    // is there before it shows.
    for &tick in tick_times(plot, time) {
        first = first.min(x(tick));
        last = last.max(x(tick) + 1.);
        top = 0.;
        bottom = height;
    }
    // So do hatched stretches, through the overscan too.
    if let Some((left, right)) = plot
        .hatch
        .as_deref()
        .and_then(|hatch| super::hatch::reach(hatch, time, x))
    {
        first = first.min(left);
        last = last.max(right);
        top = 0.;
        bottom = height;
    }
    if top > bottom {
        return None;
    }
    let mut density = plot.density;
    let coverage_color = plot.coverage_color();
    for _ in 0..16 {
        // Keep a timestamp on the same texel phase across revisions. The
        // vertical crop starts on a whole texel and leaves filter support.
        let d = f64::from(density);
        let phase = {
            let phase = (plot.geometry_start / span * f64::from(width) * d).rem_euclid(1.);
            if plot.mirrored {
                (1. - phase).rem_euclid(1.)
            } else {
                phase
            }
        };
        let left = (((f64::from(first - plot.stroke) * d + phase).floor() - phase) / d) as f32;
        let w = ((last + plot.stroke - left) * density).ceil() as u32;
        let full_rows = (height * density).ceil() as u32;
        let first_row = (((top - plot.stroke) * density).floor() - 2.).max(0.) as u32;
        let end = (((bottom + plot.stroke) * density).ceil() + 2.) as u32;
        let rows = end.min(full_rows).saturating_sub(first_row);
        if rows == 0 || w == 0 {
            return None;
        }
        if w <= MAX_DIMENSION && rows <= MAX_DIMENSION {
            let area = (w as usize).checked_mul(rows as usize)?;
            let (pixel_bytes, working_bytes) = if coverage_color.is_some() {
                let workers = super::worker::thread_count(w, rows);
                let (band_rows, painters) = super::worker::band_layout(w, rows, workers, true);
                let scratch_rows = (band_rows * painters).min(rows as usize);
                // One R8 output; only the simultaneously executing bands have
                // temporary tiny-skia RGBA targets and optional gradient masks.
                (
                    area,
                    area.checked_add((w as usize).checked_mul(scratch_rows)?.checked_mul(5)?)?,
                )
            } else {
                (area.checked_mul(4)?, area.checked_mul(5)?)
            };
            if working_bytes <= MAX_BUILD_BYTES {
                return Some(Extent {
                    time,
                    left,
                    density,
                    width: w,
                    first_row,
                    rows,
                    coverage_color,
                    pixel_bytes,
                    working_bytes,
                });
            }
        }
        // Unusually large viewports still draw the full graph at lower density.
        density *= 0.5;
    }
    None
}
