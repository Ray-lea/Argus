use serde_json::Value;

use crate::columns::ProcessColumn;

/// The preference that groups the process list by Task Manager's categories
/// (`TypeGrouping`).
pub const TYPE_GROUPING: &str = "groupByType";

/// When the process list shows its three categories: apps, background
/// processes and Windows processes, as Task Manager files them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TypeGrouping {
    /// While the list is sorted by name; the choice until one is saved.
    #[default]
    Auto,
    /// Whatever the column sorted by.
    On,
    /// Never, even in the name order.
    Off,
}

impl TypeGrouping {
    pub const ALL: [Self; 3] = [Self::Auto, Self::On, Self::Off];

    pub fn parse(value: &Value) -> Self {
        match value.as_str() {
            Some("on") => Self::On,
            Some("off") => Self::Off,
            _ => Self::Auto,
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::On => "on",
            Self::Off => "off",
        }
    }

    /// Whether the list shows the three categories under `sort`.
    pub fn groups(self, sort: ProcessColumn) -> bool {
        match self {
            Self::Auto => sort == ProcessColumn::Name,
            Self::On => true,
            Self::Off => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_saved_choice_round_trips_and_unknown_values_stay_automatic() {
        assert_eq!(TypeGrouping::parse(&Value::Null), TypeGrouping::Auto);
        assert_eq!(TypeGrouping::parse(&json!(true)), TypeGrouping::Auto);
        assert_eq!(TypeGrouping::parse(&json!("sometimes")), TypeGrouping::Auto);
        for mode in TypeGrouping::ALL {
            assert_eq!(TypeGrouping::parse(&json!(mode.key())), mode);
        }
    }

    #[test]
    fn automatic_groups_by_name_only_while_always_and_off_ignore_the_sort() {
        assert!(TypeGrouping::Auto.groups(ProcessColumn::Name));
        assert!(!TypeGrouping::Auto.groups(ProcessColumn::Cpu));
        assert!(!TypeGrouping::Auto.groups(ProcessColumn::Mem));
        for sort in [ProcessColumn::Name, ProcessColumn::Cpu, ProcessColumn::Pid] {
            assert!(TypeGrouping::On.groups(sort));
            assert!(!TypeGrouping::Off.groups(sort));
        }
    }
}
