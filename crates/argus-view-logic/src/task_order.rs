//! Ordering for task session and process rows.
//!
//! The page decides whether to preserve category/program grouping or sort
//! globally. These keys also order processes inside their selected task,
//! keeping unknown totals after measured ones instead of treating missing
//! data as zero.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TaskOrderMetric {
    #[default]
    Category,
    Name,
    Cpu,
    Memory,
    Gpu,
    Disk,
    Network,
    Duration,
}

impl TaskOrderMetric {
    pub const ALL: [Self; 8] = [
        Self::Category,
        Self::Name,
        Self::Cpu,
        Self::Memory,
        Self::Gpu,
        Self::Disk,
        Self::Network,
        Self::Duration,
    ];

    pub const fn key(self) -> &'static str {
        match self {
            Self::Category => "category",
            Self::Name => "name",
            Self::Cpu => "cpu",
            Self::Memory => "memory",
            Self::Gpu => "gpu",
            Self::Disk => "disk",
            Self::Network => "network",
            Self::Duration => "duration",
        }
    }

    pub fn from_key(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|metric| metric.key() == value)
    }

    pub fn parse(value: Option<&serde_json::Value>) -> Self {
        value
            .and_then(|value| value.as_str())
            .and_then(Self::from_key)
            .unwrap_or_default()
    }
}

/// A comparable total. `None` means the source did not measure that field.
pub fn optional_total(value: Option<f64>) -> (u8, f64) {
    value
        .filter(|value| value.is_finite())
        .map_or((1, 0.0), |value| (0, value))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn order_keys_round_trip_and_unknowns_parse_to_category() {
        for metric in TaskOrderMetric::ALL {
            assert_eq!(TaskOrderMetric::from_key(metric.key()), Some(metric));
        }
        assert_eq!(
            TaskOrderMetric::parse(Some(&serde_json::json!("cpu"))),
            TaskOrderMetric::Cpu
        );
        assert_eq!(
            TaskOrderMetric::parse(Some(&serde_json::json!("unknown"))),
            TaskOrderMetric::Category
        );
        assert_eq!(TaskOrderMetric::parse(None), TaskOrderMetric::Category);
    }

    #[test]
    fn unknown_totals_sort_after_known_zeroes() {
        assert!(optional_total(Some(0.0)) < optional_total(None));
        assert!(optional_total(Some(1.0)) < optional_total(Some(2.0)));
    }
}
