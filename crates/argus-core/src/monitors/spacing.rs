//! The room a monitor leaves between what it shows: how dense it is
//! altogether, the gaps set by hand over that, which side its readings keep
//! to, and what stands between two devices.
//!
//! How wide a gap is at a density is each style's own
//! (`argus_view_logic::taskbar_layout`, the interface's desktop monitor);
//! saved is only what was set by hand.
use std::collections::BTreeMap;
use std::ops::RangeInclusive;

use serde::{Deserialize, Serialize};

/// How dense a monitor is. Stored as its name; one this version does not
/// know reads as the default.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
pub enum Density {
    Compact,
    #[default]
    Standard,
    Loose,
}

impl Density {
    pub const ALL: [Self; 3] = [Self::Compact, Self::Standard, Self::Loose];

    pub fn name(self) -> &'static str {
        match self {
            Self::Compact => "compact",
            Self::Standard => "standard",
            Self::Loose => "loose",
        }
    }
}

impl From<String> for Density {
    fn from(name: String) -> Self {
        Self::ALL
            .into_iter()
            .find(|density| density.name() == name)
            .unwrap_or_default()
    }
}

impl From<Density> for String {
    fn from(density: Density) -> Self {
        density.name().into()
    }
}

/// A gap in a monitor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Gap {
    /// Around everything: at the taskbar monitor's two ends, inside the
    /// desktop monitor's edges.
    Edge,
    /// Between two devices.
    Groups,
    /// Between a tile's edge and what is on it.
    Inside,
    /// Between the readings of one device.
    Within,
    /// Between a name, or a rate's arrow, and its value.
    Name,
    /// Between a figure and its unit.
    Unit,
    /// Between two rows of text.
    Rows,
}

impl Gap {
    pub const ALL: [Self; 7] = [
        Self::Edge,
        Self::Groups,
        Self::Inside,
        Self::Within,
        Self::Name,
        Self::Unit,
        Self::Rows,
    ];

    /// The name it is saved under.
    pub fn name(self) -> &'static str {
        match self {
            Self::Edge => "edge",
            Self::Groups => "groups",
            Self::Inside => "inside",
            Self::Within => "within",
            Self::Name => "name",
            Self::Unit => "unit",
            Self::Rows => "rows",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|gap| gap.name() == name)
    }

    /// What it can be set to, pixels at 100 % scale.
    pub fn range(self) -> RangeInclusive<u8> {
        match self {
            Self::Edge => 0..=40,
            Self::Groups => 0..=48,
            Self::Inside => 4..=24,
            Self::Within => 0..=32,
            Self::Name => 0..=20,
            Self::Unit | Self::Rows => 0..=8,
        }
    }
}

/// The gaps of a monitor set by hand, pixels at 100 % scale, over those of
/// its density. Saved by their names; a name or a number that does not read
/// (a newer version, a hand edit) goes, keeping the others.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(
    from = "BTreeMap<String, serde_json::Value>",
    into = "BTreeMap<String, u8>"
)]
pub struct Gaps([Option<u8>; Gap::ALL.len()]);

impl Gaps {
    /// The width `gap` was set to; none where its density says.
    pub fn get(self, gap: Gap) -> Option<u8> {
        self.0[gap as usize]
    }

    /// Sets `gap` to `width`, as near as it goes, or back to its density's.
    pub fn set(&mut self, gap: Gap, width: Option<u8>) {
        let range = gap.range();
        self.0[gap as usize] = width.map(|width| width.clamp(*range.start(), *range.end()));
    }

    pub fn is_empty(self) -> bool {
        self.0.iter().all(Option::is_none)
    }
}

impl From<BTreeMap<String, serde_json::Value>> for Gaps {
    fn from(saved: BTreeMap<String, serde_json::Value>) -> Self {
        let mut gaps = Self::default();
        for (name, width) in saved {
            if let (Some(gap), Some(width)) = (Gap::parse(&name), width.as_u64()) {
                gaps.set(gap, Some(u8::try_from(width).unwrap_or(u8::MAX)));
            }
        }
        gaps
    }
}

impl From<Gaps> for BTreeMap<String, u8> {
    fn from(gaps: Gaps) -> Self {
        Gap::ALL
            .into_iter()
            .filter_map(|gap| Some((gap.name().to_owned(), gaps.get(gap)?)))
            .collect()
    }
}

/// Which side a monitor's readings keep to in the room they have. Stored
/// as its name; one this version does not know reads as the default.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
pub enum Align {
    /// As the style has it.
    #[default]
    Auto,
    Left,
    Center,
    Right,
}

impl Align {
    pub const ALL: [Self; 4] = [Self::Auto, Self::Left, Self::Center, Self::Right];

    pub fn name(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Left => "left",
            Self::Center => "center",
            Self::Right => "right",
        }
    }
}

impl From<String> for Align {
    fn from(name: String) -> Self {
        Self::ALL
            .into_iter()
            .find(|align| align.name() == name)
            .unwrap_or_default()
    }
}

impl From<Align> for String {
    fn from(align: Align) -> Self {
        align.name().into()
    }
}

/// What stands between two devices on the taskbar. Stored as its name; one
/// this version does not know reads as the default.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
pub enum Separator {
    #[default]
    None,
    /// A thin line across the taskbar.
    Line,
    Dot,
}

impl Separator {
    pub const ALL: [Self; 3] = [Self::None, Self::Line, Self::Dot];

    pub fn name(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Line => "line",
            Self::Dot => "dot",
        }
    }
}

impl From<String> for Separator {
    fn from(name: String) -> Self {
        Self::ALL
            .into_iter()
            .find(|separator| separator.name() == name)
            .unwrap_or_default()
    }
}

impl From<Separator> for String {
    fn from(separator: Separator) -> Self {
        separator.name().into()
    }
}

#[cfg(test)]
mod tests {
    use super::{Align, Density, Gap, Gaps, Separator};

    #[test]
    fn gaps_are_saved_by_name_and_read_one_by_one() {
        let read: Gaps = serde_json::from_value(serde_json::json!({
            "groups": 200, "inside": 0, "unit": 3, "edge": "wide", "name": -4, "newer": 5,
        }))
        .unwrap();
        // As near as each goes; what does not read leaves its density's.
        assert_eq!(read.get(Gap::Groups), Some(48));
        assert_eq!(read.get(Gap::Inside), Some(4));
        assert_eq!(read.get(Gap::Unit), Some(3));
        for gap in [Gap::Edge, Gap::Name, Gap::Within, Gap::Rows] {
            assert_eq!(read.get(gap), None, "{gap:?}");
        }
        let saved = serde_json::to_value(read).unwrap();
        assert_eq!(
            saved,
            serde_json::json!({ "groups": 48, "inside": 4, "unit": 3 })
        );
        assert_eq!(serde_json::from_value::<Gaps>(saved).unwrap(), read);

        let mut gaps = read;
        for gap in Gap::ALL {
            assert_eq!(Gap::parse(gap.name()), Some(gap));
            gaps.set(gap, None);
        }
        assert!(gaps.is_empty() && !read.is_empty());
    }

    #[test]
    fn a_choice_a_newer_version_saved_reads_as_the_default() {
        let read = |name: &str| serde_json::Value::from(name);
        for density in Density::ALL {
            let saved = serde_json::to_value(density).unwrap();
            assert_eq!(serde_json::from_value::<Density>(saved).unwrap(), density);
        }
        assert_eq!(
            serde_json::from_value::<Density>(read("airy")).unwrap(),
            Density::Standard
        );
        assert_eq!(
            serde_json::from_value::<Align>(read("justify")).unwrap(),
            Align::Auto
        );
        assert_eq!(
            serde_json::from_value::<Separator>(read("slash")).unwrap(),
            Separator::None
        );
    }
}
