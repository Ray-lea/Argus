//! When a monitor's reading counts as high (amber) or critical (red): its
//! limits as set or built in, and how long it must stay past one before its
//! colour changes.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use argus_core::monitors::{Metric, Thresholds};

/// How a reading's value shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Level {
    #[default]
    Normal,
    /// Amber.
    High,
    /// Red.
    Critical,
}

/// The built-in limit a percent or a temperature is high from.
pub const HIGH: f64 = 80.;
/// The built-in limit of a GPU's hottest spot and of its memory, °C: both
/// run well above the GPU's own temperature under an ordinary load.
pub const GPU_HOT: f64 = 95.;
/// The built-in limit of a disk that reports no warning temperature, °C.
pub const DISK_WARNING: f64 = 70.;
/// The built-in limit a battery on its own power is low (high) at, percent.
pub const LOW_BATTERY: f64 = 20.;
/// How far inside a limit a held level gives way: degrees or percentage
/// points, and a share of a rate's limit.
const MARGIN: f64 = 3.;
const RATE_MARGIN: f64 = 0.1;
/// A reading not seen for this long is forgotten (taken off a monitor).
const FORGET: Duration = Duration::from_secs(60);

/// A reading's limits as they apply: set, or built in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bounds {
    pub high: Option<f64>,
    pub critical: Option<f64>,
    /// Seconds a value stays past a limit before its level changes.
    pub hold: u8,
    /// The value is high going down (a battery's charge), not up.
    pub falling: bool,
    /// Percentage readings cannot move beyond 0 or 100 to clear a held level.
    pub percentage: bool,
    /// The limits are rates, whose margin is a share of the limit.
    pub rate: bool,
}

impl Bounds {
    /// `metric`'s limits from `thresholds`, `built_in` its high limit when
    /// none is set (a disk's own warning temperature, say); none for a
    /// metric without limits.
    pub fn of(metric: Metric, thresholds: &Thresholds, built_in: Option<f64>) -> Option<Self> {
        let limited = metric.limited_by()?;
        let limit = thresholds.limit(metric);
        Some(Self {
            high: limit.high.or(built_in),
            critical: limit.critical,
            hold: limit.hold,
            falling: limited == Metric::Battery,
            percentage: matches!(
                limited,
                Metric::Cpu
                    | Metric::Gpu
                    | Metric::Npu
                    | Metric::Memory
                    | Metric::GpuMemory
                    | Metric::DiskActive
                    | Metric::Battery
            ),
            rate: matches!(
                limited,
                Metric::Network
                    | Metric::Disk
                    | Metric::CpuClock
                    | Metric::CpuPower
                    | Metric::GpuClock
                    | Metric::GpuPower
                    | Metric::GpuFan
                    | Metric::BoardFan
            ),
        })
    }

    fn past(&self, value: f64, limit: Option<f64>) -> bool {
        limit.is_some_and(|limit| {
            if self.falling {
                value <= limit
            } else {
                value >= limit
            }
        })
    }

    /// Past `limit`, or no more than its margin back inside it.
    fn near(&self, value: f64, limit: Option<f64>) -> bool {
        limit.is_some_and(|limit| {
            let margin = if self.rate {
                limit * RATE_MARGIN
            } else {
                MARGIN
            };
            if self.falling {
                value <= limit + margin
            } else {
                value >= limit - margin
            }
        })
    }

    /// The level `value` reaches, at once.
    pub fn level(&self, value: f64) -> Level {
        if self.past(value, self.critical) {
            Level::Critical
        } else if self.past(value, self.high) {
            Level::High
        } else {
            Level::Normal
        }
    }

    /// The level `value` keeps while `shown` shows: one reached gives way
    /// only once the value is a margin inside its limit.
    fn kept(&self, value: f64, shown: Level) -> Level {
        let at_once = self.level(value);
        // At the safe end of the scale the full margin may be unreachable.
        // Still respect a limit explicitly set at that endpoint.
        let at_endpoint = if self.falling {
            value >= 100.
        } else {
            value <= 0.
        };
        if self.percentage && at_endpoint {
            return at_once;
        }
        let kept = match shown {
            Level::Critical if self.near(value, self.critical) => Level::Critical,
            Level::Critical | Level::High if self.near(value, self.high) => Level::High,
            _ => Level::Normal,
        };
        at_once.max(kept)
    }
}

/// What a reading showed, and since when its value has been past each limit.
#[derive(Clone, Copy, Debug)]
struct Held {
    shown: Level,
    high_since: Option<Instant>,
    critical_since: Option<Instant>,
    seen: Instant,
}

/// The levels readings show over time, by reading (`Reading::text`): with a
/// hold, a reading changes colour only once its value has stayed past a
/// limit that long, and changes back only once a margin inside it again.
/// Without one it shows the level its value reaches, as it always did.
#[derive(Debug, Default)]
pub struct Heat {
    held: HashMap<String, Held>,
}

impl Heat {
    /// The level `value` of the reading `key` shows at `now`.
    pub fn settle(
        &mut self,
        key: &str,
        value: Option<f64>,
        bounds: &Bounds,
        now: Instant,
    ) -> Level {
        let Some(value) = value.filter(|value| value.is_finite()) else {
            self.held.remove(key);
            return Level::Normal;
        };
        if bounds.hold == 0 {
            self.held.remove(key);
            return bounds.level(value);
        }
        let hold = Duration::from_secs(u64::from(bounds.hold));
        let held = self.held.entry(key.to_owned()).or_insert(Held {
            shown: Level::Normal,
            high_since: None,
            critical_since: None,
            seen: now,
        });
        held.seen = now;
        let reached = bounds.kept(value, held.shown);
        let since = |was: Option<Instant>, past: bool| past.then(|| was.unwrap_or(now));
        held.high_since = since(held.high_since, reached >= Level::High);
        held.critical_since = since(held.critical_since, reached == Level::Critical);
        let long = |since: Option<Instant>| {
            since.is_some_and(|since| now.saturating_duration_since(since) >= hold)
        };
        let risen = if long(held.critical_since) {
            Level::Critical
        } else if long(held.high_since) {
            Level::High
        } else {
            Level::Normal
        };
        held.shown = if reached < held.shown {
            reached
        } else {
            held.shown.max(risen).min(reached)
        };
        held.shown
    }

    /// Forgets the readings not settled for a while: those taken off the
    /// monitors.
    pub fn sweep(&mut self, now: Instant) {
        self.held
            .retain(|_, held| now.saturating_duration_since(held.seen) < FORGET);
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use argus_core::monitors::{Limit, Metric, Thresholds};

    use super::{Bounds, HIGH, Heat, LOW_BATTERY, Level};

    fn thresholds(metric: Metric, limit: Limit) -> Thresholds {
        Thresholds([(metric.name(), limit)].into())
    }

    #[test]
    fn built_in_limits_turn_amber_at_once_as_before() {
        let none = Thresholds::default();
        let cpu = Bounds::of(Metric::Cpu, &none, Some(HIGH)).unwrap();
        assert_eq!(cpu.level(79.), Level::Normal);
        assert_eq!(cpu.level(80.), Level::High);
        assert_eq!(cpu.level(100.), Level::High);
        let battery = Bounds::of(Metric::Battery, &none, Some(LOW_BATTERY)).unwrap();
        assert_eq!(battery.level(21.), Level::Normal);
        assert_eq!(battery.level(20.), Level::High);
        // A rate has no built-in limit.
        let network = Bounds::of(Metric::Network, &none, None).unwrap();
        assert_eq!(network.level(1e12), Level::Normal);
        assert!(Bounds::of(Metric::Uptime, &none, Some(HIGH)).is_none());

        let mut heat = Heat::default();
        let now = Instant::now();
        assert_eq!(heat.settle("cpu", Some(80.), &cpu, now), Level::High);
        assert_eq!(heat.settle("cpu", Some(79.), &cpu, now), Level::Normal);
        assert_eq!(heat.settle("cpu", None, &cpu, now), Level::Normal);
    }

    #[test]
    fn set_limits_add_a_critical_level_and_follow_the_set_high() {
        let set = thresholds(
            Metric::CpuTemperature,
            Limit {
                high: Some(85.),
                critical: Some(95.),
                hold: 0,
                ..Default::default()
            },
        );
        let bounds = Bounds::of(Metric::CpuTemperature, &set, Some(HIGH)).unwrap();
        assert_eq!(bounds.level(84.), Level::Normal);
        assert_eq!(bounds.level(85.), Level::High);
        assert_eq!(bounds.level(95.), Level::Critical);
        let low = thresholds(
            Metric::Battery,
            Limit {
                critical: Some(10.),
                ..Default::default()
            },
        );
        let battery = Bounds::of(Metric::Battery, &low, Some(LOW_BATTERY)).unwrap();
        assert_eq!(battery.level(15.), Level::High);
        assert_eq!(battery.level(10.), Level::Critical);
    }

    #[test]
    fn a_held_level_shows_only_after_the_hold_and_gives_way_inside_a_margin() {
        let set = thresholds(
            Metric::Cpu,
            Limit {
                critical: Some(95.),
                hold: 3,
                ..Default::default()
            },
        );
        let bounds = Bounds::of(Metric::Cpu, &set, Some(HIGH)).unwrap();
        let start = Instant::now();
        let at = |seconds: u64| start + Duration::from_secs(seconds);
        let mut heat = Heat::default();
        assert_eq!(heat.settle("cpu", Some(85.), &bounds, at(0)), Level::Normal);
        assert_eq!(heat.settle("cpu", Some(86.), &bounds, at(2)), Level::Normal);
        assert_eq!(heat.settle("cpu", Some(87.), &bounds, at(3)), Level::High);
        // Critical counts from when it was reached.
        assert_eq!(heat.settle("cpu", Some(96.), &bounds, at(4)), Level::High);
        assert_eq!(
            heat.settle("cpu", Some(97.), &bounds, at(7)),
            Level::Critical
        );
        // Back a little inside the critical limit: still critical.
        assert_eq!(
            heat.settle("cpu", Some(93.), &bounds, at(8)),
            Level::Critical
        );
        // Further in: high at once, and normal only past the margin below 80.
        assert_eq!(heat.settle("cpu", Some(90.), &bounds, at(9)), Level::High);
        assert_eq!(heat.settle("cpu", Some(78.), &bounds, at(10)), Level::High);
        assert_eq!(
            heat.settle("cpu", Some(76.), &bounds, at(11)),
            Level::Normal
        );
        // A dip below the limit before the hold starts it over.
        assert_eq!(
            heat.settle("cpu", Some(85.), &bounds, at(12)),
            Level::Normal
        );
        assert_eq!(
            heat.settle("cpu", Some(70.), &bounds, at(13)),
            Level::Normal
        );
        assert_eq!(
            heat.settle("cpu", Some(85.), &bounds, at(14)),
            Level::Normal
        );
        assert_eq!(
            heat.settle("cpu", Some(85.), &bounds, at(16)),
            Level::Normal
        );
        assert_eq!(heat.settle("cpu", Some(85.), &bounds, at(17)), Level::High);
    }

    #[test]
    fn held_percentages_can_clear_at_the_end_of_the_scale() {
        let start = Instant::now();
        for (metric, limit, near, end) in [
            (Metric::Cpu, 3., 1., 0.),
            (Metric::Cpu, 0.5, 0.1, 0.),
            (Metric::Gpu, 1., 0.5, 0.),
            (Metric::Npu, 3., 1., 0.),
            (Metric::MemoryUsed, 2., 1., 0.),
            (Metric::GpuMemory, 2., 1., 0.),
            (Metric::DiskActive, 3., 1., 0.),
            (Metric::Battery, 97., 99., 100.),
        ] {
            let mut heat = Heat::default();
            let set = thresholds(
                metric.limited_by().unwrap(),
                Limit {
                    high: Some(limit),
                    hold: 3,
                    ..Default::default()
                },
            );
            let bounds = Bounds::of(metric, &set, None).unwrap();
            let mut sample = |seconds, value| {
                heat.settle(
                    &metric.name(),
                    Some(value),
                    &bounds,
                    start + Duration::from_secs(seconds),
                )
            };
            assert_eq!(sample(0, limit), Level::Normal);
            assert_eq!(sample(3, limit), Level::High);
            assert_eq!(sample(4, near), Level::High);
            assert_eq!(sample(5, end), Level::Normal);
            assert_eq!(sample(6, limit), Level::Normal);
        }
    }

    #[test]
    fn only_the_safe_percentage_endpoint_shortens_the_margin() {
        let held = |metric, limit, value| {
            let bounds = Bounds::of(metric, &Thresholds::default(), Some(limit)).unwrap();
            bounds.kept(value, Level::High)
        };
        assert_eq!(held(Metric::Cpu, 80., 77.), Level::High);
        assert_eq!(held(Metric::Cpu, 0., 0.), Level::High);
        assert_eq!(held(Metric::Battery, 100., 100.), Level::High);
        assert_eq!(held(Metric::CpuTemperature, 3., 0.), Level::High);

        let mut cpu = Bounds::of(Metric::Cpu, &Thresholds::default(), Some(0.)).unwrap();
        cpu.critical = Some(3.);
        assert_eq!(cpu.kept(0., Level::Critical), Level::High);
    }

    #[test]
    fn a_rate_gives_way_a_tenth_inside_its_limit_and_old_readings_are_forgotten() {
        let set = thresholds(
            Metric::Network,
            Limit {
                high: Some(5e6),
                hold: 3,
                ..Default::default()
            },
        );
        let bounds = Bounds::of(Metric::Network, &set, None).unwrap();
        let start = Instant::now();
        let at = |seconds: u64| start + Duration::from_secs(seconds);
        let mut heat = Heat::default();
        heat.settle("network", Some(6e6), &bounds, at(0));
        assert_eq!(
            heat.settle("network", Some(6e6), &bounds, at(3)),
            Level::High
        );
        assert_eq!(
            heat.settle("network", Some(4.6e6), &bounds, at(4)),
            Level::High
        );
        assert_eq!(
            heat.settle("network", Some(4.4e6), &bounds, at(5)),
            Level::Normal
        );
        heat.sweep(at(5));
        assert_eq!(heat.held.len(), 1);
        heat.sweep(at(70));
        assert!(heat.held.is_empty());
    }
}
