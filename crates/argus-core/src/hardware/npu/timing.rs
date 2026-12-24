//! Utilization of a scheduler node from its cumulative running time.
use std::time::{Duration, Instant};

/// D3DKMT counts running time in units of 100 ns.
const TICKS_PER_SECOND: f64 = 1e7;
const MAX_INTERVAL: Duration = Duration::from_secs(35);

/// A node's last running time. The count climbs as a signed 64-bit value, and
/// some drivers report it below zero: only the difference between two samples
/// matters, never the sign. A failed query breaks the pair.
#[derive(Default)]
pub(super) struct Counter(Option<(i64, Instant)>);

impl Counter {
    pub(super) fn sample(&mut self, running: Option<i64>, now: Instant) -> Option<f32> {
        let Some(running) = running else {
            self.0 = None;
            return None;
        };
        let (previous, at) = self.0.replace((running, now))?;
        let elapsed = now.checked_duration_since(at)?;
        if elapsed.is_zero() || elapsed > MAX_INTERVAL {
            return None;
        }
        // A negative difference is a counter that started over.
        let delta = u64::try_from(running.wrapping_sub(previous)).ok()?;
        Some((100.0 * delta as f64 / TICKS_PER_SECOND / elapsed.as_secs_f64()).min(100.0) as f32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a new counter makes of `samples`, each taken at a second.
    fn rates<const N: usize>(samples: [(u64, Option<i64>); N]) -> [Option<f32>; N] {
        let start = Instant::now();
        let mut counter = Counter::default();
        samples.map(|(second, ticks)| counter.sample(ticks, start + Duration::from_secs(second)))
    }

    #[test]
    fn large_totals_keep_small_deltas_and_distinguish_idle() {
        let start = Instant::now();
        let mut counter = Counter::default();
        let base = i64::MAX - 10_000_000;
        let mut sample = |ms, ticks| counter.sample(Some(ticks), start + Duration::from_millis(ms));
        assert_eq!(sample(0, base), None);
        assert_eq!(sample(250, base), Some(0.0));
        assert_eq!(sample(500, base + 1_250_000), Some(50.0));
        assert_eq!(sample(750, base + 8_750_000), Some(100.0));
    }

    #[test]
    fn a_count_below_zero_reads_as_any_other_and_climbs_through_zero() {
        assert_eq!(
            rates([
                (0, Some(-9_000_000)),
                (1, Some(-9_000_000)),
                (2, Some(-6_500_000)),
                (3, Some(0)),
                (4, Some(1_000_000)),
            ]),
            [None, Some(0.0), Some(25.0), Some(65.0), Some(10.0)]
        );
        // Zero need not be sampled.
        assert_eq!(
            rates([(0, Some(-1_000_000)), (1, Some(4_000_000))]),
            [None, Some(50.0)]
        );
    }

    #[test]
    fn a_count_that_goes_back_rebases_the_next_sample() {
        assert_eq!(
            rates([
                (0, Some(5_000)),
                (1, Some(1_000)),
                (2, Some(2_501_000)),
                (3, Some(-9_000_000)),
                (4, Some(-9_500_000)),
                (5, Some(-8_500_000)),
            ]),
            [None, None, Some(25.0), None, None, Some(10.0)]
        );
    }

    #[test]
    fn a_failed_query_or_an_invalid_interval_rebases_the_next_sample() {
        assert_eq!(
            rates([
                (0, Some(-9_000_000)),
                (1, None),
                (2, Some(-8_000_000)),
                (3, Some(-5_500_000)),
                (3, Some(-5_000_000)),
                (39, Some(-3_000_000)),
                (40, Some(4_500_000)),
            ]),
            [None, None, None, Some(25.0), None, None, Some(75.0)]
        );
    }
}
