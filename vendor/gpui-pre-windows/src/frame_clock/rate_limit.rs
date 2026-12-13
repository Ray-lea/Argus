//! Per-window pacing of ordinary invalidations. No timer runs without demand.
use super::FrameDemand;
use parking_lot::Mutex;
use std::{
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

#[derive(Default)]
pub(super) struct FrameLimit {
    // The default path never locks or reads the system clock.
    enabled: AtomicBool,
    cadence: Mutex<Cadence>,
}

#[derive(Default)]
struct Cadence {
    period: Duration,
    next: Option<Instant>,
}

impl Cadence {
    fn delay(&self, now: Instant) -> Duration {
        self.next
            .map_or(Duration::ZERO, |next| next.saturating_duration_since(now))
    }

    fn sent(&mut self, now: Instant) {
        // Carry fractional refreshes (e.g. 24 on 60 Hz), but never build
        // up a debt of frames while the window is idle or the machine stalls.
        let base = self.next.filter(|at| {
            now.saturating_duration_since(*at) < self.period.min(Duration::from_millis(40))
        });
        self.next = Some(base.unwrap_or(now) + self.period);
    }
}

impl FrameLimit {
    pub(super) fn allow(&self, demand: &FrameDemand) -> bool {
        if !self.enabled.load(Ordering::Acquire) {
            return demand.consume_demand();
        }
        let mut cadence = self.cadence.lock();
        let now = Instant::now();
        if !cadence.delay(now).is_zero() {
            // Count a balanced chart's skipped vblanks inside the wait,
            // retaining its final request until the window is eligible.
            let _ = demand
                .vblanks
                .try_update(Ordering::AcqRel, Ordering::Acquire, |n| {
                    (n > 1).then(|| n - 1)
                });
            return false;
        }
        if !demand.consume_demand() {
            return false;
        }
        cadence.sent(now);
        true
    }
}

impl FrameDemand {
    pub(crate) fn set_limit(&self, fps: u16) {
        let mut cadence = self.limit.cadence.lock();
        cadence.period = if fps == 0 {
            Duration::ZERO
        } else {
            Duration::from_secs_f64(1.0 / f64::from(fps))
        };
        cadence.next = None;
        self.limit.enabled.store(fps != 0, Ordering::Release);
        drop(cadence);
        self.clock.wake();
    }

    /// A discrete input can bring the next paint forward. Continuous
    /// movement and wheel events still coalesce at the selected rate.
    pub(crate) fn input_frame(&self) {
        if self.limit.enabled.load(Ordering::Acquire) {
            self.limit.cadence.lock().next = None;
            // Even an existing pending request may be in a timed wait.
            self.vblanks.store(1, Ordering::Release);
            self.clock.wake();
        }
    }

    pub(crate) fn clock_delay(&self) -> Option<Duration> {
        if !self.is_pending() {
            return None;
        }
        if !self.limit.enabled.load(Ordering::Acquire) || self.vblanks.load(Ordering::Acquire) > 1 {
            return Some(Duration::ZERO);
        }
        // Leave time for the compositor wait and timer granularity.
        let delay = self.limit.cadence.lock().delay(Instant::now());
        Some(delay.saturating_sub(Duration::from_millis(25)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fractional_rates_keep_phase_without_catching_up_after_idle() {
        let start = Instant::now();
        for (hz, fps) in [(60, 24), (144, 24), (165, 37), (60, 1), (60, 240)] {
            let mut cadence = Cadence {
                period: Duration::from_secs_f64(1. / fps as f64),
                next: None,
            };
            let mut frames = 0;
            for tick in 0..hz * 10 {
                let now = start + Duration::from_secs_f64(tick as f64 / hz as f64);
                if cadence.delay(now).is_zero() {
                    cadence.sent(now);
                    frames += 1;
                }
            }
            assert_eq!(frames, fps.min(hz) * 10);
            let after_idle = start + Duration::from_secs(25);
            cadence.sent(after_idle);
            assert_eq!(cadence.delay(after_idle), cadence.period);
        }
    }

    #[test]
    fn balanced_chart_counts_refreshes_during_the_limit() {
        let demand = FrameDemand::new(Default::default());
        demand.set_limit(1);
        demand.request();
        assert!(demand.take_at_vblank());
        demand.request_after_vblanks(3);
        assert_eq!(demand.clock_delay(), Some(Duration::ZERO));
        assert!(!demand.take_at_vblank());
        assert!(!demand.take_at_vblank());
        assert!(demand.clock_delay().unwrap() > Duration::ZERO);
        demand.limit.cadence.lock().next = Some(Instant::now());
        assert!(demand.take_at_vblank());
    }

    #[test]
    fn deferred_demand_survives_and_input_or_disabling_releases_it() {
        let demand = FrameDemand::new(Default::default());
        demand.set_limit(1);
        assert_eq!(demand.clock_delay(), None);
        demand.request();
        assert!(demand.take_at_vblank());
        demand.request();
        assert!(!demand.take_at_vblank());
        assert!(demand.clock_delay().unwrap() > Duration::ZERO);
        demand.input_frame();
        assert!(demand.take_at_vblank());
        demand.request();
        demand.set_limit(0);
        assert!(demand.take_at_vblank());
        assert!(!demand.is_pending());
    }
}
