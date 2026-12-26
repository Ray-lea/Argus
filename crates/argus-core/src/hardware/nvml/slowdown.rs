//! Clocks event reason counters, checked against the driver's own reason mask.
//!
//! Some GeForce drivers advance the software power cap count almost all the
//! time, while the current reason mask never reports a power cap and the board
//! draws far below its limit. Growth over an interval whose mask reports the
//! reason at either end is counted as is. Growth over intervals the mask never
//! covered is only counted once enough of them pass: a real slowdown that the
//! mask misses at every reading cannot take up half of that time.
use crate::hardware::GpuSlowdown;
use std::time::{Duration, Instant};

/// Clocks event reason counters, in nanoseconds (nvml.h): the software power
/// cap (`NVML_FI_DEV_PERF_POLICY_POWER`), software and hardware thermal
/// slowdown and the external power brake.
pub(super) const FIELDS: [u32; 4] = [74, 269, 270, 271];
/// The `nvmlClocksEventReason*` bits for each counter. `HwSlowdown` (8) is
/// reported for either hardware cause.
const REASONS: [u64; 4] = [0x4, 0x20, 0x40 | 0x8, 0x80 | 0x8];
/// Unreported time to collect before deciding whether its growth is believable.
const WINDOW: Duration = Duration::from_secs(30);

#[derive(Clone, Copy, Default)]
struct Counter {
    /// The last count and when it was read.
    last: Option<(u64, Instant)>,
    /// Whether the mask reported this reason at the last reading.
    reported: bool,
    /// Accepted nanoseconds since the first reading.
    total: u64,
    /// Unreported time and the growth over it, not yet decided.
    quiet: Duration,
    pending: u64,
}

impl Counter {
    fn update(&mut self, now: Instant, count: u64, reported: Option<bool>) {
        if let Some((last, at)) = self.last
            && let Some(grown) = count.checked_sub(last)
        {
            if reported.is_none_or(|r| r || self.reported) {
                // No mask to compare, or a reported slowdown at either end.
                self.total = self.total.saturating_add(grown);
            } else {
                self.quiet += now.saturating_duration_since(at);
                self.pending = self.pending.saturating_add(grown);
                if self.quiet >= WINDOW {
                    if u128::from(self.pending) * 2 <= self.quiet.as_nanos() {
                        self.total = self.total.saturating_add(self.pending);
                    }
                    (self.quiet, self.pending) = (Duration::ZERO, 0);
                }
            }
        }
        // A count that went back (a driver reload) continues from its new value.
        self.last = Some((count, now));
        self.reported = reported.unwrap_or(false);
    }
}

/// The slowdown counts of one adapter since they were first read.
#[derive(Default)]
pub(super) struct Counters([Counter; 4]);

impl Counters {
    /// `mask` is the current clocks event reason mask, when the driver gave one;
    /// `counts` holds the [`FIELDS`] in order.
    pub(super) fn update(
        &mut self,
        now: Instant,
        mask: Option<u64>,
        counts: [Option<u64>; 4],
    ) -> Option<GpuSlowdown> {
        if counts.iter().all(Option::is_none) {
            return None;
        }
        let mut seconds = [None; 4];
        for (((counter, count), reason), seconds) in
            self.0.iter_mut().zip(counts).zip(REASONS).zip(&mut seconds)
        {
            let Some(count) = count else { continue };
            counter.update(now, count, mask.map(|m| m & reason != 0));
            *seconds = Some((counter.total as f64 / 1e9) as f32);
        }
        let [power_cap, software_thermal, hardware_thermal, power_brake] = seconds;
        Some(GpuSlowdown {
            power_cap,
            software_thermal,
            hardware_thermal,
            power_brake,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: u64 = 1_000_000_000;
    const POWER: u64 = 0x4;
    const IDLE: u64 = 0x1;

    /// Reads one counter once a second, returning the power cap seconds.
    fn run(counters: &mut Counters, start: Instant, from: u64, steps: &[(u64, u64)]) -> f32 {
        let mut shown = None;
        for (i, &(mask, count)) in steps.iter().enumerate() {
            let now = start + Duration::from_secs(from + i as u64);
            shown = counters.update(now, Some(mask), [Some(count), None, None, None]);
        }
        shown.unwrap().power_cap.unwrap()
    }

    #[test]
    fn counts_start_at_the_first_reading_and_survive_a_reset() {
        let mut counters = Counters::default();
        let now = Instant::now();
        let at = |s| now + Duration::from_secs(s);
        assert!(counters.update(now, None, [None; 4]).is_none());
        let first = counters
            .update(now, None, [Some(12 * SECOND), Some(SECOND), None, Some(0)])
            .unwrap();
        assert_eq!(first.power_cap, Some(0.));
        assert_eq!(first.hardware_thermal, None);
        let later = counters
            .update(
                at(3),
                None,
                [Some(15 * SECOND), Some(SECOND), Some(2 * SECOND), Some(0)],
            )
            .unwrap();
        assert_eq!(later.power_cap, Some(3.));
        assert_eq!(later.software_thermal, Some(0.));
        // A count first seen later starts there.
        assert_eq!(later.hardware_thermal, Some(0.));
        // Counts reset by a driver reload keep what was counted before.
        let reset = counters
            .update(
                at(4),
                None,
                [Some(SECOND), Some(SECOND), Some(4 * SECOND), Some(0)],
            )
            .unwrap();
        assert_eq!(reset.power_cap, Some(3.));
        assert_eq!(reset.hardware_thermal, Some(2.));
        let again = counters
            .update(
                at(6),
                None,
                [Some(3 * SECOND), Some(SECOND), Some(4 * SECOND), Some(0)],
            )
            .unwrap();
        assert_eq!(again.power_cap, Some(5.));
    }

    #[test]
    fn a_count_that_advances_while_the_mask_reports_no_slowdown_is_ignored() {
        // The driver counts power capping at wall clock speed while only
        // reporting an idle GPU.
        let mut counters = Counters::default();
        let steps: Vec<_> = (0..120)
            .map(|i| (IDLE, 1000 * SECOND + i * SECOND))
            .collect();
        assert_eq!(run(&mut counters, Instant::now(), 0, &steps), 0.);
    }

    #[test]
    fn reported_slowdowns_count_at_once() {
        let mut counters = Counters::default();
        let steps = [
            (IDLE, 0),
            (POWER, SECOND),
            (POWER, 2 * SECOND),
            // Ends between readings: the next interval still counts.
            (IDLE, 2 * SECOND + SECOND / 2),
            (IDLE, 2 * SECOND + SECOND / 2),
        ];
        assert_eq!(run(&mut counters, Instant::now(), 0, &steps), 2.5);
        // Hardware slowdown reports the hardware counters through either bit.
        let mut counters = Counters::default();
        let now = Instant::now();
        counters.update(now, Some(0), [None, None, Some(0), Some(0)]);
        let d = counters
            .update(
                now + Duration::from_secs(1),
                Some(0x8),
                [None, None, Some(SECOND), Some(SECOND)],
            )
            .unwrap();
        assert_eq!((d.hardware_thermal, d.power_brake), (Some(1.), Some(1.)));
    }

    #[test]
    fn brief_slowdowns_between_readings_count_after_a_window() {
        // A quarter second of capping every few seconds, never at a reading.
        let mut counters = Counters::default();
        let start = Instant::now();
        let steps: Vec<_> = (0..=30).map(|i| (IDLE, (i / 4) * SECOND / 4)).collect();
        assert_eq!(run(&mut counters, start, 0, &steps[..30]), 0.);
        // The thirtieth unreported second settles the window.
        assert_eq!(run(&mut counters, start, 30, &steps[30..]), 1.75);
    }

    #[test]
    fn a_long_gap_without_a_reported_slowdown_is_judged_on_its_own() {
        let mut counters = Counters::default();
        let now = Instant::now();
        counters.update(now, Some(IDLE), [Some(0), None, None, None]);
        // Idle gating: one reading after five minutes, four of them counted.
        let d = counters
            .update(
                now + Duration::from_secs(300),
                Some(IDLE),
                [Some(240 * SECOND), None, None, None],
            )
            .unwrap();
        assert_eq!(d.power_cap, Some(0.));
        let d = counters
            .update(
                now + Duration::from_secs(600),
                Some(IDLE),
                [Some(250 * SECOND), None, None, None],
            )
            .unwrap();
        assert_eq!(d.power_cap, Some(10.));
    }
}
