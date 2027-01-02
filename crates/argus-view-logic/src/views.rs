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
        /// The machine's load as area, one block per program.
        Treemap = "treemap",
    }
}

impl ProcessView {
    /// Whether rows can be picked together (`selection::Picks`). The
    /// distribution view picks one block at a time: it draws no block for a
    /// program that uses nothing, gathers the lightest in "Other", and its
    /// rows hold the processes a search unfolds, so a pick along its rows
    /// would take processes the map does not show.
    pub const fn picks_together(self) -> bool {
        !matches!(self, ProcessView::Treemap)
    }
}

named_choice! {
    /// What a distribution view measures, and whether it shows both.
    pub enum TreemapMode {
        #[default]
        Cpu = "cpu",
        Memory = "memory",
        /// Both measures, one beside the other.
        SideBySide = "sideBySide",
        /// Both measures, one above the other.
        Stacked = "stacked",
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
    /// What the CPU graphs draw: the processor as a whole, each logical
    /// processor, or the processors by NUMA node.
    pub enum CpuMode {
        #[default]
        Overall = "overall",
        Logical = "logical",
        /// Each NUMA node's processors as a block of its own.
        Numa = "numa",
        /// Each NUMA node's logical processors as a grid in its block.
        NumaLogical = "numaLogical",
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

#[cfg(test)]
mod tests {
    use super::{ConnectionView, CpuMode, DevicePage, ProcessView};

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
    fn only_the_distribution_view_picks_one_row_at_a_time() {
        for view in ProcessView::ALL {
            assert_eq!(
                view.picks_together(),
                *view != ProcessView::Treemap,
                "{view}"
            );
        }
    }

    #[test]
    fn a_name_that_is_no_choice_reads_as_the_default() {
        assert_eq!(ProcessView::saved("grid"), ProcessView::Apps);
        assert_eq!(ProcessView::saved("tree"), ProcessView::Tree);
        assert_eq!(ConnectionView::saved(""), ConnectionView::List);
        assert_eq!(CpuMode::saved("cluster"), CpuMode::Overall);
        assert_eq!(CpuMode::saved("numa"), CpuMode::Numa);
        assert_eq!(CpuMode::saved("numaLogical"), CpuMode::NumaLogical);
        assert_eq!(DevicePage::saved("details"), DevicePage::Details);
    }
}
