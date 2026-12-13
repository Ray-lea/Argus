//! How a page shows what it has: the choices there are, in the order their
//! control offers them, and the name each goes by in preferences, text keys
//! and test controls.

/// Declares a choice among named alternatives; `#[default]` marks the one a
/// profile that never chose starts with. The names are part of what is
/// saved, so they never change.
macro_rules! named_choice {
    (
        $(#[$meta:meta])*
        pub enum $name:ident {
            $($(#[$variant_meta:meta])* $variant:ident = $text:literal),+ $(,)?
        }
    ) => {
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
        pub enum $name {
            $($(#[$variant_meta])* $variant),+
        }

        impl $name {
            /// Every choice, in the order its control offers them.
            pub const ALL: &'static [$name] = &[$($name::$variant),+];

            /// The name saved preferences, text keys and test controls know
            /// the choice by.
            pub const fn as_str(self) -> &'static str {
                match self {
                    $($name::$variant => $text),+
                }
            }

            /// The choice of that name, if there is one.
            pub fn named(name: &str) -> Option<$name> {
                $name::ALL.iter().copied().find(|choice| choice.as_str() == name)
            }

            /// The saved choice: the default for a name that is none of them
            /// (never chosen, or saved by another version).
            pub fn saved(name: &str) -> $name {
                $name::named(name).unwrap_or_default()
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(self.as_str())
            }
        }

        impl serde::Serialize for $name {
            fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serializer.serialize_str(self.as_str())
            }
        }
    };
}

named_choice! {
    /// How the process list shows: programs with their processes under them,
    /// processes under the ones that started them, or every process on its own.
    pub enum ProcessView {
        #[default]
        Apps = "apps",
        Tree = "tree",
        List = "list",
    }
}

named_choice! {
    /// How the connection list shows: gathered under their programs, or every
    /// connection on its own.
    pub enum ConnectionView {
        Apps = "apps",
        #[default]
        List = "list",
    }
}

named_choice! {
    /// What the CPU graphs draw: the processor as a whole, or each logical
    /// processor.
    pub enum CpuMode {
        #[default]
        Overall = "overall",
        Logical = "logical",
    }
}

named_choice! {
    /// Which page of a device the performance page shows.
    pub enum DevicePage {
        #[default]
        Overview = "overview",
        Details = "details",
    }
}

named_choice! {
    /// How far back the event page reads the event logs.
    pub enum EventSpan {
        #[default]
        Day = "day",
        Week = "week",
        Month = "month",
        All = "all",
    }
}

impl EventSpan {
    /// The earliest time, in Unix milliseconds, the page reads records from
    /// at `now`; none for every record.
    pub const fn since(self, now: i64) -> Option<i64> {
        const DAY: i64 = 24 * 60 * 60 * 1000;
        match self {
            EventSpan::Day => Some(now - DAY),
            EventSpan::Week => Some(now - 7 * DAY),
            EventSpan::Month => Some(now - 30 * DAY),
            EventSpan::All => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{ConnectionView, CpuMode, DevicePage, EventSpan, ProcessView};

    #[test]
    fn an_event_span_reaches_back_from_now() {
        const DAY: i64 = 24 * 60 * 60 * 1000;
        let now = 100 * DAY;
        assert_eq!(EventSpan::Day.since(now), Some(99 * DAY));
        assert_eq!(EventSpan::Week.since(now), Some(93 * DAY));
        assert_eq!(EventSpan::Month.since(now), Some(70 * DAY));
        assert_eq!(EventSpan::All.since(now), None);
        for span in EventSpan::ALL {
            assert_eq!(EventSpan::named(span.as_str()), Some(*span));
        }
        assert_eq!(EventSpan::saved(""), EventSpan::Day);
        assert_eq!(EventSpan::saved("year"), EventSpan::Day);
        assert_eq!(EventSpan::saved("week"), EventSpan::Week);
    }

    #[test]
    fn every_choice_is_found_by_its_name() {
        for view in ProcessView::ALL {
            assert_eq!(ProcessView::named(view.as_str()), Some(*view));
            assert_eq!(view.to_string(), view.as_str());
            assert_eq!(
                serde_json::to_value(view).unwrap(),
                serde_json::Value::from(view.as_str())
            );
        }
        for view in ConnectionView::ALL {
            assert_eq!(ConnectionView::named(view.as_str()), Some(*view));
        }
        for mode in CpuMode::ALL {
            assert_eq!(CpuMode::named(mode.as_str()), Some(*mode));
        }
        for page in DevicePage::ALL {
            assert_eq!(DevicePage::named(page.as_str()), Some(*page));
        }
        // A name of one choice is not a name of another.
        assert_eq!(ConnectionView::named("tree"), None);
        assert_eq!(CpuMode::named("details"), None);
        assert_eq!(DevicePage::named(""), None);
    }

    #[test]
    fn a_name_that_is_no_choice_reads_as_the_default() {
        assert_eq!(ProcessView::saved("grid"), ProcessView::Apps);
        assert_eq!(ProcessView::saved("tree"), ProcessView::Tree);
        assert_eq!(ConnectionView::saved(""), ConnectionView::List);
        assert_eq!(CpuMode::saved("numa"), CpuMode::Overall);
        assert_eq!(DevicePage::saved("details"), DevicePage::Details);
    }
}
