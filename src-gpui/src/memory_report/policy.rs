//! Only full reports set the reference for growth and the six-hour limit.
use super::{Event, MIB};
use std::{collections::VecDeque, time::Duration};

pub(super) const MINUTE: Duration = Duration::from_secs(60);
const HOUR: Duration = Duration::from_secs(3600);
const SHORT_LIMIT: usize = 60;

pub(super) struct Batch {
    pub due: Duration,
    events: Vec<Event>,
}

impl Batch {
    pub fn new(now: Duration, event: Event) -> Self {
        Self {
            due: now + Duration::from_secs(2),
            events: vec![event],
        }
    }

    pub fn push(&mut self, event: Event) {
        if !self.events.contains(&event) {
            self.events.push(event);
        }
    }

    pub fn reason(&self) -> String {
        let mut reason = String::new();
        for event in &self.events {
            if !reason.is_empty() {
                reason.push('+');
            }
            reason.push_str(event.label());
        }
        reason
    }
}

#[derive(Clone, Copy)]
pub(super) struct Reading {
    pub commit: Option<usize>,
    pub rust: Option<usize>,
}

impl Reading {
    fn stable_since(self, previous: Self) -> bool {
        let stable = |a: Option<usize>, b| a.zip(b).is_some_and(|(x, y)| x.abs_diff(y) < 4 * MIB);
        stable(self.commit, previous.commit) && stable(self.rust, previous.rust)
    }
}

#[derive(Debug, PartialEq)]
pub(super) enum Periodic {
    Full(&'static str),
    Heartbeat,
}

#[derive(Default)]
pub(super) struct Policy {
    full: Option<(Duration, Reading)>,
    next_hour: Duration,
    growth: Option<Duration>,
    short_times: VecDeque<Duration>,
    suppressed: u64,
}

impl Policy {
    pub fn periodic(&mut self, now: Duration, reading: Reading) -> Option<Periodic> {
        let reason = if let Some((last, previous)) = self.full {
            if now.saturating_sub(last) >= HOUR * 6 {
                "hourly"
            } else if now >= self.next_hour {
                if reading.stable_since(previous) {
                    self.next_hour = now + HOUR;
                    return Some(Periodic::Heartbeat);
                }
                "hourly"
            } else {
                let base = previous.commit?;
                if reading.commit?.saturating_sub(base) < (64 * MIB).max(base.div_ceil(4))
                    || self
                        .growth
                        .is_some_and(|t| now.saturating_sub(t) < MINUTE * 5)
                {
                    return None;
                }
                self.growth = Some(now);
                "growth"
            }
        } else if now >= MINUTE {
            "baseline"
        } else {
            return None;
        };
        self.full = Some((now, reading));
        self.next_hour = now + HOUR;
        Some(Periodic::Full(reason))
    }

    /// A rolling hour also bounds bursts across the clock-hour boundary.
    pub fn short(&mut self, now: Duration) -> Option<u64> {
        while self
            .short_times
            .front()
            .is_some_and(|&t| now.saturating_sub(t) >= HOUR)
        {
            self.short_times.pop_front();
        }
        if self.short_times.len() >= SHORT_LIMIT {
            self.suppressed = self.suppressed.saturating_add(1);
            return None;
        }
        self.short_times.push_back(now);
        Some(self.take_suppressed())
    }

    pub fn take_suppressed(&mut self) -> u64 {
        std::mem::take(&mut self.suppressed)
    }
}

#[cfg(test)]
mod tests {
    use super::{Batch, Duration, Event, HOUR, MIB, MINUTE, Periodic::*, Policy, Reading};

    fn reading(commit: usize, rust: usize) -> Reading {
        Reading {
            commit: Some(commit * MIB),
            rust: Some(rust * MIB),
        }
    }

    #[test]
    fn reasons_are_distinct_in_order_and_the_first_event_sets_the_deadline() {
        let mut batch = Batch::new(MINUTE, Event::Unlock);
        for event in [Event::ScreenOn, Event::Unlock, Event::Show, Event::Show] {
            batch.push(event);
        }
        assert_eq!(batch.due, Duration::from_secs(62));
        assert_eq!(batch.reason(), "unlock+screen_on+show");
    }

    #[test]
    fn lock_unlock_lock_within_five_minutes_keeps_both_locks() {
        let mut p = Policy::default();
        let mut reasons = Vec::new();
        for (minute, event) in [(0, Event::Lock), (2, Event::Unlock), (4, Event::Lock)] {
            let batch = Batch::new(MINUTE * minute, event);
            assert_eq!(p.short(batch.due), Some(0));
            reasons.push(batch.reason());
        }
        assert_eq!(reasons, ["lock", "unlock", "lock"]);
    }

    #[test]
    fn rolling_hour_reports_suppression_once_on_the_next_short_or_full_record() {
        let mut p = Policy::default();
        for i in 1..=60 {
            assert_eq!(p.short(Duration::from_secs(i * 3)), Some(0));
        }
        assert_eq!(p.short(MINUTE * 10), None);
        assert_eq!(p.short(HOUR), None);
        assert_eq!(p.short(HOUR + Duration::from_secs(3)), Some(2));
        assert_eq!(p.take_suppressed(), 0);
        assert_eq!(p.short(HOUR + Duration::from_secs(4)), None);
        assert_eq!(p.take_suppressed(), 1);
        assert_eq!(p.short(HOUR + Duration::from_secs(6)), Some(0));
    }

    #[test]
    fn short_records_preserve_baseline_hour_and_growth_reference() {
        let mut p = Policy::default();
        let base = reading(90, 30);
        assert_eq!(p.short(Duration::from_secs(3)), Some(0));
        assert_eq!(p.periodic(Duration::from_secs(59), base), None);
        assert_eq!(p.periodic(MINUTE, base), Some(Full("baseline")));
        assert_eq!(p.short(HOUR), Some(0));
        assert_eq!(p.periodic(HOUR + MINUTE, reading(93, 27)), Some(Heartbeat));
        assert_eq!(p.short(HOUR + MINUTE * 2), Some(0));
        assert_eq!(p.periodic(HOUR + MINUTE * 2, reading(153, 30)), None);
        let growth = HOUR + MINUTE * 3;
        assert_eq!(p.periodic(growth, reading(154, 30)), Some(Full("growth")));
        assert_eq!(p.periodic(growth + MINUTE * 4, reading(400, 30)), None);
        assert_eq!(
            p.periodic(growth + MINUTE * 5, reading(400, 30)),
            Some(Full("growth"))
        );
        assert_eq!(p.periodic(growth + MINUTE * 10, reading(499, 30)), None);
        assert_eq!(
            p.periodic(growth + MINUTE * 11, reading(500, 30)),
            Some(Full("growth"))
        );
    }

    #[test]
    fn hourly_compares_both_absolute_changes_to_the_last_full_reading() {
        for changed in [
            reading(96, 50),
            reading(104, 50),
            reading(100, 46),
            reading(100, 54),
        ] {
            let mut p = Policy::default();
            p.periodic(MINUTE, reading(100, 50));
            assert_eq!(p.periodic(MINUTE + HOUR, reading(103, 53)), Some(Heartbeat));
            assert_eq!(p.periodic(MINUTE * 62, changed), None);
            assert_eq!(p.periodic(MINUTE + HOUR * 2, changed), Some(Full("hourly")));
        }
    }

    #[test]
    fn five_quiet_heartbeats_then_a_full_report_even_after_a_late_check() {
        let mut p = Policy::default();
        let base = reading(200, 100);
        p.periodic(MINUTE, base);
        for hour in 1..=5 {
            assert_eq!(p.periodic(MINUTE * 2 + HOUR * hour, base), Some(Heartbeat));
        }
        assert_eq!(p.periodic(MINUTE + HOUR * 6, base), Some(Full("hourly")));
        assert_eq!(p.periodic(MINUTE + HOUR * 7, base), Some(Heartbeat));
    }
}
