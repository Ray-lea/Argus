//! Only announce a background interval actually used on this trip away.
use super::{ACTIVITY, Duration, Instant, WindowState};

pub(super) struct Period {
    since: Instant,
    expected: WindowState,
    interval: Option<Duration>,
    mixed: bool,
}

impl Period {
    fn new(expected: WindowState) -> Self {
        Self {
            since: Instant::now(),
            expected,
            interval: None,
            mixed: false,
        }
    }

    pub(super) fn sample(
        &mut self,
        started: Instant,
        state: WindowState,
        paused: bool,
        interval: Duration,
    ) {
        if started < self.since {
            return;
        }
        // A visible monitor or flyout keeps the sampler in Shown.
        self.mixed |=
            paused || state != self.expected || self.interval.is_some_and(|d| d != interval);
        self.interval = Some(interval);
    }

    fn uniform_ms(self) -> Option<u64> {
        self.interval
            .filter(|_| !self.mixed)
            .map(|d| d.as_millis() as u64)
    }
}

pub fn begin_away(state: WindowState) {
    ACTIVITY.lock().unwrap().away = Some(Period::new(state));
}

pub fn end_away() -> Option<u64> {
    ACTIVITY.lock().unwrap().away.take()?.uniform_ms()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_consistent_background_samples_count() {
        let d = Duration::from_secs(5);
        for state in [WindowState::Hidden, WindowState::Minimized] {
            let mut period = Period::new(state);
            period.sample(period.since - d, state, false, d);
            assert_eq!(period.uniform_ms(), None);
            let mut period = Period::new(state);
            for _ in 0..2 {
                period.sample(period.since, state, false, d);
            }
            assert_eq!(period.uniform_ms(), Some(5000));
            for (other, paused, interval) in [
                (WindowState::Shown, false, d),
                (state, true, d),
                (state, false, d * 2),
            ] {
                let mut period = Period::new(state);
                period.sample(period.since, state, false, d);
                period.sample(period.since, other, paused, interval);
                period.sample(period.since, state, false, d);
                assert_eq!(period.uniform_ms(), None);
            }
        }
    }
}
