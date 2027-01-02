//! The gaps of the desktop monitor: how wide each is in its style and
//! layout at each density, and the ones set by hand over that.
use std::ops::RangeInclusive;

use argus_core::monitors::{
    Density, DeskColumns, DeskGrouping, DeskLayout, DeskStyle, DesktopMonitor, Gap,
};

/// How wide `gap` is as `look` shows it, at each density in the order of
/// [`Density::ALL`]; none where it has no such gap.
fn widths(look: &DesktopMonitor, gap: Gap) -> Option<[u8; 3]> {
    let strip = look.layout == DeskLayout::Strip;
    let style = look.shown_style();
    Some(match (style, gap) {
        (DeskStyle::Tiles, Gap::Edge | Gap::Groups) => [5, 8, 12],
        (DeskStyle::Tiles, Gap::Inside) if strip => [6, 8, 12],
        (DeskStyle::Tiles, Gap::Inside) => [7, 10, 14],
        (DeskStyle::Tiles, Gap::Within) if strip => [5, 8, 12],
        (DeskStyle::Tiles, Gap::Within) => [8, 12, 16],
        (DeskStyle::Tiles, Gap::Rows) if !strip => [2, 4, 7],

        (DeskStyle::Matrix, Gap::Edge) if strip => [4, 6, 10],
        (DeskStyle::Matrix, Gap::Edge) => [6, 9, 13],
        (DeskStyle::Matrix, Gap::Groups) if strip => [4, 6, 12],
        // Between the two halves of the lines.
        (DeskStyle::Matrix, Gap::Groups) => [10, 14, 20],
        (DeskStyle::Matrix, Gap::Within) => [4, 6, 10],
        (DeskStyle::Matrix, Gap::Rows) if !strip => [2, 4, 7],
        (DeskStyle::Matrix, _) => return None,

        (DeskStyle::Plain, Gap::Edge) => [3, 4, 7],
        (DeskStyle::Plain, Gap::Groups) => [14, 18, 24],
        (DeskStyle::Plain, Gap::Within) => [6, 8, 11],
        (DeskStyle::Plain, _) => return None,

        // The other styles make one strip.
        (_, Gap::Edge | Gap::Within) if strip => [5, 8, 12],
        (_, Gap::Groups) if strip => [4, 8, 14],
        (_, _) if strip => return None,

        (DeskStyle::Gauges, Gap::Edge | Gap::Groups | Gap::Within) => [4, 6, 10],
        (DeskStyle::Gauges, Gap::Inside) => [7, 10, 14],
        (DeskStyle::Gauges, _) => return None,

        (DeskStyle::List, Gap::Within) => [4, 6, 10],
        (DeskStyle::List | DeskStyle::Curves, Gap::Rows) => [2, 4, 7],
        (_, gap) => match (look.grouping, gap) {
            (DeskGrouping::Cards, Gap::Edge | Gap::Groups) => [4, 6, 10],
            (DeskGrouping::Cards, Gap::Inside) => [7, 10, 14],
            (DeskGrouping::Stripes, Gap::Edge) => [7, 10, 14],
            (DeskGrouping::Stripes, Gap::Groups) => [8, 12, 18],
            (DeskGrouping::Rules, Gap::Edge) => [9, 12, 16],
            (DeskGrouping::Rules, Gap::Groups) => [10, 16, 24],
            (DeskGrouping::Plain, Gap::Edge) => [9, 12, 16],
            (DeskGrouping::Plain, Gap::Groups) => [8, 12, 18],
            _ => return None,
        },
    })
}

/// What `gap` can be set to here: the monitor's small windows hold less room
/// around devices and between them than a taskbar.
pub fn desk_gap_range(gap: Gap) -> RangeInclusive<u8> {
    match gap {
        Gap::Edge | Gap::Groups => 0..=24,
        _ => gap.range(),
    }
}

/// How wide `gap` is as `look` is set, logical pixels, for the slider that
/// sets it; none where it shows no such gap.
pub fn desk_gap(look: &DesktopMonitor, gap: Gap) -> Option<u8> {
    // The matrix sets devices apart only in two halves, or in a strip.
    let whole = look.style == DeskStyle::Matrix
        && look.layout == DeskLayout::Panel
        && look.columns != DeskColumns::Double;
    if whole && gap == Gap::Groups {
        return None;
    }
    set_width(look, gap)
}

/// How wide `gap` is at the density of `look` while none is set by hand;
/// none where it shows no such gap.
pub fn desk_usual_gap(look: &DesktopMonitor, gap: Gap) -> Option<u8> {
    let [compact, standard, loose] = widths(look, gap)?;
    Some(match look.density {
        Density::Compact => compact,
        Density::Standard => standard,
        Density::Loose => loose,
    })
}

/// How wide `gap` is in the style of `look` in any of its forms.
fn set_width(look: &DesktopMonitor, gap: Gap) -> Option<u8> {
    let usual = desk_usual_gap(look, gap)?;
    let most = *desk_gap_range(gap).end();
    Some(look.gaps.get(gap).map_or(usual, |width| width.min(most)))
}

/// The gaps a desktop monitor is drawn with, logical pixels; 0 for one it
/// does not have.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spaces {
    pub edge: f32,
    pub groups: f32,
    pub inside: f32,
    pub rows: f32,
    pub within: f32,
    /// How much wider the gaps between the readings of a device are than
    /// usual, for those of them that are narrower or wider than `within`.
    part: f32,
}

impl Spaces {
    pub fn of(look: &DesktopMonitor) -> Self {
        let width = |gap| set_width(look, gap).map_or(0., f32::from);
        let within = width(Gap::Within);
        let usual = widths(look, Gap::Within).map_or(1., |widths| f32::from(widths[1]));
        Self {
            edge: width(Gap::Edge),
            groups: width(Gap::Groups),
            inside: width(Gap::Inside),
            rows: width(Gap::Rows),
            within,
            part: within / usual,
        }
    }

    /// A gap between readings of a device that is `usual` wide as they are
    /// usually set, in step with the others.
    pub fn apart(&self, usual: f32) -> f32 {
        (usual * self.part).round()
    }

    /// How much further apart rows of text are than their own height has
    /// them.
    pub fn more(&self) -> f32 {
        self.rows - ROWS
    }
}

impl Spaces {
    /// The room on either side of what a group of the list or the curves
    /// holds, from the panel's edge.
    pub fn beside(&self, grouping: DeskGrouping) -> f32 {
        self.edge
            + match grouping {
                DeskGrouping::Cards => self.inside,
                // The stripe and the gap after it.
                DeskGrouping::Stripes => 6.,
                DeskGrouping::Rules | DeskGrouping::Plain => 4.,
            }
    }
}

/// How wide the panel of `look` is in the list, the curves and the gauges:
/// what they show keeps the room it has at the usual gaps.
pub fn panel_width(look: &DesktopMonitor) -> f32 {
    let spaces = Spaces::of(look);
    let style = look.shown_style();
    let more = match style {
        // Two tiles a row.
        DeskStyle::Gauges => 2. * spaces.edge + spaces.groups + 4. * spaces.inside - 58.,
        DeskStyle::List | DeskStyle::Curves => 2. * spaces.beside(look.grouping) - 32.,
        DeskStyle::Tiles | DeskStyle::Matrix | DeskStyle::Plain => 0.,
    };
    crate::monitor_projection::panel_width(style) + more
}

/// The gap between two rows as their usual height leaves it.
const ROWS: f32 = 4.;

#[cfg(test)]
mod tests {
    use super::{Spaces, desk_gap, widths};
    use argus_core::monitors::{
        Density, DeskColumns, DeskGrouping, DeskLayout, DeskStyle, DesktopMonitor, Gap,
    };

    fn looks() -> Vec<DesktopMonitor> {
        let mut looks = Vec::new();
        for style in [
            DeskStyle::List,
            DeskStyle::Curves,
            DeskStyle::Gauges,
            DeskStyle::Tiles,
            DeskStyle::Matrix,
            DeskStyle::Plain,
        ] {
            for layout in [DeskLayout::Panel, DeskLayout::Strip] {
                for grouping in [
                    DeskGrouping::Cards,
                    DeskGrouping::Stripes,
                    DeskGrouping::Rules,
                    DeskGrouping::Plain,
                ] {
                    looks.push(DesktopMonitor {
                        style,
                        layout,
                        grouping,
                        columns: DeskColumns::Double,
                        ..DesktopMonitor::default()
                    });
                }
            }
        }
        looks
    }

    #[test]
    fn a_panel_is_wider_by_what_is_around_its_readings() {
        for look in looks() {
            if look.layout == DeskLayout::Strip {
                continue;
            }
            let usual = crate::monitor_projection::panel_width(look.shown_style());
            assert_eq!(super::panel_width(&look), usual, "{:?}", look.grouping);
            let own = matches!(look.style, DeskStyle::Tiles | DeskStyle::Matrix);
            for (density, wider) in [(Density::Compact, false), (Density::Loose, true)] {
                let set = DesktopMonitor {
                    density,
                    ..look.clone()
                };
                let width = super::panel_width(&set);
                assert!(own || (width > usual) == wider && width != usual);
            }
        }
    }

    #[test]
    fn every_look_has_a_gap_around_it_and_between_devices() {
        for look in looks() {
            let name = format!("{:?} {:?} {:?}", look.style, look.layout, look.grouping);
            for gap in [Gap::Edge, Gap::Groups] {
                assert!(desk_gap(&look, gap).is_some(), "{name} {gap:?}");
            }
            for gap in Gap::ALL {
                let Some([compact, standard, loose]) = widths(&look, gap) else {
                    assert_eq!(desk_gap(&look, gap), None);
                    continue;
                };
                assert!(compact < standard && standard < loose, "{name} {gap:?}");
                let range = super::desk_gap_range(gap);
                assert!(range.contains(&compact) && range.contains(&loose));
                let mut set = look.clone();
                set.density = Density::Loose;
                assert_eq!(desk_gap(&set, gap), Some(loose));
                // Set by hand, it stays through every density.
                set.gaps.set(gap, Some(standard));
                assert_eq!(desk_gap(&set, gap), Some(standard));
            }
        }
    }

    #[test]
    fn gaps_within_a_device_widen_in_step() {
        let mut look = DesktopMonitor {
            style: DeskStyle::Tiles,
            ..DesktopMonitor::default()
        };
        let spaces = Spaces::of(&look);
        assert_eq!((spaces.within, spaces.apart(7.)), (12., 7.));
        assert_eq!(spaces.more(), 0.);
        look.gaps.set(Gap::Within, Some(24));
        assert_eq!(Spaces::of(&look).apart(7.), 14.);
        look.gaps.set(Gap::Within, Some(0));
        assert_eq!(Spaces::of(&look).apart(7.), 0.);
    }
}
