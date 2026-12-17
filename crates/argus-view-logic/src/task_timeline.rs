//! Pure time-scale geometry for the task activity lanes.
//!
//! The UI owns pixels and interaction state. This module clamps ranges and
//! maps observed timestamps into normalized track coordinates so zoom and
//! interval placement can be tested without a window.

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TimeWindow {
    pub start_ms: i64,
    pub end_ms: i64,
}

impl TimeWindow {
    pub const MIN_SPAN_MS: i64 = 1_000;
    pub const MAX_SPAN_MS: i64 = 30 * 24 * 60 * 60 * 1000;

    pub fn new(start_ms: i64, end_ms: i64) -> Self {
        let end_ms = end_ms.max(start_ms.saturating_add(Self::MIN_SPAN_MS));
        Self { start_ms, end_ms }
    }

    pub fn span_ms(&self) -> i64 {
        self.end_ms.saturating_sub(self.start_ms).max(1)
    }

    /// Returns the visible interval after applying a zoom factor around a
    /// focal timestamp. `factor` below one zooms in.
    pub fn zoomed(&self, factor: f64, focus_ms: i64) -> Self {
        let factor = factor.clamp(0.05, 20.0);
        let focus = focus_ms.clamp(self.start_ms, self.end_ms);
        let left = (focus.saturating_sub(self.start_ms)) as f64 / self.span_ms() as f64;
        let span = (self.span_ms() as f64 * factor).round() as i64;
        let span = span.clamp(Self::MIN_SPAN_MS, Self::MAX_SPAN_MS);
        let start = focus.saturating_sub((span as f64 * left) as i64);
        Self::new(start, start.saturating_add(span))
    }

    pub fn panned(&self, delta_ms: i64) -> Self {
        Self::new(
            self.start_ms.saturating_add(delta_ms),
            self.end_ms.saturating_add(delta_ms),
        )
    }

    /// Clamps this window inside `bounds` while keeping at least
    /// `MIN_SPAN_MS` when the bounds allow it.
    pub fn clamped_within(&self, bounds: &Self) -> Self {
        let min_span = Self::MIN_SPAN_MS.min(bounds.span_ms());
        let span = self.span_ms().min(bounds.span_ms()).max(min_span);
        let max_start = bounds.end_ms.saturating_sub(span);
        let start = self
            .start_ms
            .clamp(bounds.start_ms, max_start.max(bounds.start_ms));
        // Construct directly: `TimeWindow::new` enforces the interactive
        // minimum, which must not enlarge a smaller recorded bounds.
        Self {
            start_ms: start,
            end_ms: start.saturating_add(span),
        }
    }

    /// Position of `at_ms` as a 0..1 fraction of this window.
    pub fn fraction_at(&self, at_ms: i64) -> f32 {
        ((at_ms.saturating_sub(self.start_ms)) as f64 / self.span_ms() as f64).clamp(0., 1.) as f32
    }

    /// Timestamp at a 0..1 fraction of this window.
    pub fn at_fraction(&self, fraction: f32) -> i64 {
        let fraction = fraction.clamp(0., 1.) as f64;
        self.start_ms
            .saturating_add((self.span_ms() as f64 * fraction).round() as i64)
    }

    /// Left and width as fractions of the shared track. Values outside the
    /// visible range are clipped; zero-width observations retain a tiny
    /// visual marker only at the UI layer.
    pub fn interval(&self, start_ms: i64, end_ms: i64) -> Option<(f32, f32)> {
        let end_ms = end_ms.max(start_ms);
        if end_ms < self.start_ms || start_ms > self.end_ms {
            return None;
        }
        let span = self.span_ms() as f64;
        let left = (start_ms.max(self.start_ms).saturating_sub(self.start_ms)) as f64 / span;
        let right = (end_ms.min(self.end_ms).saturating_sub(self.start_ms)) as f64 / span;
        let left = left.clamp(0.0, 1.0) as f32;
        let right = right.clamp(0.0, 1.0) as f32;
        Some((left, (right - left).max(0.0)))
    }

    /// Picks round tick intervals that produce roughly six labels.
    pub fn tick_step_ms(&self) -> i64 {
        const STEPS: &[i64] = &[
            1_000,
            2_000,
            5_000,
            10_000,
            15_000,
            30_000,
            60_000,
            2 * 60_000,
            5 * 60_000,
            10 * 60_000,
            15 * 60_000,
            30 * 60_000,
            3_600_000,
            2 * 3_600_000,
            6 * 3_600_000,
            12 * 3_600_000,
            24 * 3_600_000,
            2 * 24 * 3_600_000,
            7 * 24 * 3_600_000,
        ];
        let target = self.span_ms() / 6;
        STEPS
            .iter()
            .copied()
            .find(|step| *step >= target)
            .unwrap_or(7 * 24 * 3_600_000)
    }

    pub fn ticks(&self) -> Vec<(i64, f32)> {
        let step = self.tick_step_ms();
        let first = self.start_ms.div_euclid(step).saturating_mul(step);
        let mut ticks = Vec::new();
        let mut at = first;
        while at <= self.end_ms && ticks.len() < 40 {
            if at >= self.start_ms {
                if let Some((left, _)) = self.interval(at, at) {
                    ticks.push((at, left));
                }
            }
            at = at.saturating_add(step);
        }
        ticks
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn intervals_use_a_common_scale_and_clip_outside_the_window() {
        let window = TimeWindow::new(10_000, 20_000);
        assert_eq!(window.interval(12_500, 15_000), Some((0.25, 0.25)));
        assert_eq!(window.interval(8_000, 12_000), Some((0.0, 0.2)));
        assert_eq!(window.interval(22_000, 23_000), None);
    }

    #[test]
    fn zoom_preserves_the_focus_and_clamps_extremes() {
        let window = TimeWindow::new(0, 10_000);
        let zoomed = window.zoomed(0.5, 5_000);
        assert_eq!(zoomed.span_ms(), 5_000);
        assert!((zoomed.start_ms - 2_500).abs() <= 1);
        let tiny = window.zoomed(0.0001, 0);
        assert_eq!(tiny.span_ms(), TimeWindow::MIN_SPAN_MS);
    }

    #[test]
    fn ticks_are_evenly_spaced_and_inside_the_window() {
        let window = TimeWindow::new(60_000, 120_000);
        let ticks = window.ticks();
        assert!(ticks.len() >= 5);
        assert!(ticks.iter().all(|(at, left)| *at >= window.start_ms
            && *at <= window.end_ms
            && (0.0..=1.0).contains(left)));
        let gaps: Vec<_> = ticks.windows(2).map(|pair| pair[1].0 - pair[0].0).collect();
        assert!(gaps.windows(2).all(|pair| pair[0] == pair[1]));
    }

    #[test]
    fn range_fractions_round_trip_and_clamp() {
        let window = TimeWindow::new(1_000, 11_000);
        assert_eq!(window.fraction_at(6_000), 0.5);
        assert_eq!(window.at_fraction(0.5), 6_000);
        assert_eq!(window.fraction_at(-5_000), 0.);
        assert_eq!(window.fraction_at(99_000), 1.);
        assert_eq!(window.at_fraction(-1.), 1_000);
        assert_eq!(window.at_fraction(2.), 11_000);
    }

    #[test]
    fn clamping_keeps_the_span_and_stays_inside_bounds() {
        let bounds = TimeWindow::new(0, 100_000);
        let inside = TimeWindow::new(20_000, 40_000).clamped_within(&bounds);
        assert_eq!(inside, TimeWindow::new(20_000, 40_000));
        let left = TimeWindow::new(-50_000, -20_000).clamped_within(&bounds);
        assert_eq!(left, TimeWindow::new(0, 30_000));
        let right = TimeWindow::new(90_000, 120_000).clamped_within(&bounds);
        assert_eq!(right, TimeWindow::new(70_000, 100_000));
        let wide = TimeWindow::new(-10_000, 200_000).clamped_within(&bounds);
        assert_eq!(wide, bounds);
    }
}
