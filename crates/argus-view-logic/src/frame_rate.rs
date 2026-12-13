//! Policy for ordinary paints of the main window. Sampling remains independent.
use std::time::Duration;

pub const PRESETS: [u16; 7] = [60, 30, 24, 15, 10, 5, 1];
pub const MAX_FPS: u16 = 240;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Choice {
    #[default]
    Display,
    Preset(u16),
    Custom(u16),
}

impl Choice {
    pub fn validated(self) -> Self {
        match self {
            Self::Preset(fps) if PRESETS.contains(&fps) => self,
            Self::Custom(1..=MAX_FPS) => self,
            _ => Self::Display,
        }
    }

    pub fn fps(self) -> u16 {
        match self.validated() {
            Self::Display => 0,
            Self::Preset(fps) | Self::Custom(fps) => fps,
        }
    }
}

pub fn parse_custom(input: &str) -> Option<u16> {
    input
        .trim()
        .parse()
        .ok()
        .filter(|v| (1..=MAX_FPS).contains(v))
}

/// Two consecutive slow samples to enter, three responsive ones to leave.
/// High utilization alone can be normal on a fully occupied machine.
#[derive(Debug, Default)]
pub struct Pressure {
    reduced: bool,
    streak: u8,
}

impl Pressure {
    pub fn reduced(&self) -> bool {
        self.reduced
    }

    pub fn limit(&self, requested: u16) -> u16 {
        match (self.reduced, requested) {
            (true, _) => 1,
            (false, 0..=MAX_FPS) => requested,
            _ => 0,
        }
    }

    /// Measures delivery from queueing the snapshot preparation to its UI
    /// callback, excluding the configured time between samples.
    pub fn observe(&mut self, load: f32, latency: Duration) -> bool {
        let ms = latency.as_millis();
        let transition = if self.reduced {
            ms < 100
        } else {
            ms >= 500 || (load >= 95.0 && ms >= 150)
        };
        if !transition {
            self.streak = 0;
            return false;
        }
        self.streak += 1;
        if self.streak < if self.reduced { 3 } else { 2 } {
            return false;
        }
        self.streak = 0;
        self.reduced = !self.reduced;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_integer_custom_rates_in_range() {
        assert_eq!(parse_custom(" 1 "), Some(1));
        assert_eq!(parse_custom("240"), Some(240));
        for input in ["", "0", "241", "24.5", "-2", "65536"] {
            assert_eq!(parse_custom(input), None);
        }
    }

    #[test]
    fn saved_choices_round_trip_and_invalid_values_follow_display() {
        for choice in [Choice::Display, Choice::Preset(24), Choice::Custom(37)] {
            let saved = serde_json::to_value(choice).unwrap();
            assert_eq!(
                serde_json::from_value::<Choice>(saved).unwrap().validated(),
                choice
            );
        }
        assert_eq!(Choice::Preset(42).fps(), 0);
        assert_eq!(Choice::Custom(0).fps(), 0);
        assert_eq!(Choice::Custom(241).fps(), 0);
    }

    #[test]
    fn load_alone_and_one_slow_frame_do_not_trigger_fallback() {
        let mut pressure = Pressure::default();
        for ms in [5, 10, 510, 20, 160, 149] {
            assert!(!pressure.observe(100., Duration::from_millis(ms)));
        }
        assert_eq!(pressure.limit(0), 0);
        assert_eq!(pressure.limit(241), 0);
        assert_eq!(pressure.limit(24), 24);
    }

    #[test]
    fn pressure_restores_the_latest_preference_only_after_recovery() {
        let mut pressure = Pressure::default();
        let slow = Duration::from_millis(150);
        assert!(!pressure.observe(95., slow));
        assert!(pressure.observe(95., slow));
        assert_eq!(pressure.limit(0), 1);
        assert_eq!(pressure.limit(24), 1);
        for ms in [90, 10, 100, 70, 50] {
            assert!(!pressure.observe(80., Duration::from_millis(ms)));
        }
        assert!(pressure.observe(80., Duration::from_millis(30)));
        assert_eq!(pressure.limit(37), 37);
    }

    #[test]
    fn severe_stalls_do_not_require_high_utilization() {
        let mut pressure = Pressure::default();
        assert!(!pressure.observe(0., Duration::from_secs(1)));
        assert!(pressure.observe(0., Duration::from_secs(1)));
        assert!(pressure.reduced());
    }
}
