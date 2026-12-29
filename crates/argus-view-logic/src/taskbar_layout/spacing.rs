//! The gaps of the taskbar monitor: how wide each is in a style at each
//! density, the ones set by hand over that, and what stands between two
//! devices.
use super::{Look, Style};
use argus_core::monitors::{Align, Density, Gap, Separator};

/// A gap's width at each density, in the order of [`Density::ALL`]: logical
/// pixels, scaled as the style's text is.
type Widths = [f32; 3];

/// How wide `gap` is in `style`, on a horizontal or a vertical taskbar; none
/// where the style has no such gap, or for a unit, leaves its text's own
/// space. Readings of one device are as far apart as others until the
/// monitor is loose.
fn widths(style: Style, gap: Gap, vertical: bool) -> Option<Widths> {
    let text = matches!(style, Style::Labels | Style::Graphs);
    Some(match (gap, vertical) {
        (Gap::Edge, false) if text => [1., 2., 6.],
        (Gap::Edge, false) => [3., 5., 8.],
        (Gap::Groups, false) if text || style == Style::Figures => [1., 3., 10.],
        (Gap::Within, false) if text || style == Style::Figures => [1., 3., 6.],
        (Gap::Groups, false) => [1., 2., 6.],
        (Gap::Within, false) => [1., 2., 4.],
        (Gap::Name, false) => match style {
            Style::Labels | Style::Graphs => [1., 2., 4.],
            Style::Curves => [3., 5., 8.],
            Style::Capsules => [2.5, 4., 6.],
            Style::Figures => [2., 4., 6.],
        },
        (Gap::Unit, false) if text => [0., 1., 2.],
        (Gap::Rows, false) if text || style == Style::Figures => [ROWS, ROWS, 6.],
        (Gap::Edge, true) if matches!(style, Style::Labels | Style::Figures) => [2., 6., 10.],
        (Gap::Edge, true) => [2., 4., 7.],
        (Gap::Groups, true) => match style {
            Style::Labels => [1., 3., 8.],
            Style::Figures => [2., 4., 10.],
            _ => [1., 2., 6.],
        },
        (Gap::Within, true) => match style {
            Style::Labels => [1., 3., 5.],
            Style::Figures => [2., 4., 6.],
            _ => [1., 2., 4.],
        },
        _ => return None,
    })
}

/// About as wide as the space a value has before its unit.
const SPACE: u8 = 3;

/// The gap between two rows of text as their own height leaves it.
pub(super) const ROWS: f32 = 5.;

/// How wide `gap` is as the monitor is set, logical pixels: what its slider
/// shows. None where the style has no such gap.
pub fn gap_width(look: Look, gap: Gap, vertical: bool) -> Option<u8> {
    let usual = widths(look.style, gap, vertical);
    // Two rows of labels have a gap between them; one has none, and neither
    // has a column of capsules or tiles.
    if gap == Gap::Rows && look.style == Style::Labels && look.rows < 2 {
        return None;
    }
    let usual = match (gap, usual) {
        (Gap::Unit, None) => SPACE,
        (_, usual) => look.dense(usual?).round() as u8,
    };
    Some(look.gaps.get(gap).unwrap_or(usual))
}

/// Whether the readings of `style` have a side to keep to, on a horizontal
/// or a vertical taskbar: tiles and capsules are as wide as what is on them.
pub fn aligns(style: Style, vertical: bool) -> bool {
    match style {
        Style::Labels | Style::Figures => true,
        // Down a vertical taskbar it shows tiles.
        Style::Graphs => !vertical,
        Style::Curves | Style::Capsules => false,
    }
}

impl Look {
    /// The width at this density.
    pub(super) fn dense(self, widths: Widths) -> f32 {
        let at = match self.density {
            Density::Compact => 0,
            Density::Standard => 1,
            Density::Loose => 2,
        };
        widths[at]
    }

    /// The width of `gap` where a style has it `widths` wide in one place.
    pub(super) fn gap_or(self, gap: Gap, widths: Widths) -> f32 {
        self.gaps.get(gap).map_or(self.dense(widths), f32::from)
    }

    /// The width of `gap` in this style.
    pub(super) fn gap(self, gap: Gap, vertical: bool) -> f32 {
        self.gap_or(gap, widths(self.style, gap, vertical).unwrap_or_default())
    }

    /// The gap between two rows of text where it is not the text's own line
    /// height that says it.
    pub(super) fn rows_gap(self) -> Option<f32> {
        match (self.gaps.get(Gap::Rows), self.density) {
            (Some(width), _) => Some(f32::from(width)),
            (None, Density::Loose) => widths(self.style, Gap::Rows, false).map(|w| self.dense(w)),
            _ => None,
        }
    }

    /// How a unit is set `size` pixels high after its figure.
    pub(super) fn unit(self, size: i32, px: impl Fn(f32) -> i32) -> UnitSet {
        UnitSet {
            size,
            apart: self.gaps.get(Gap::Unit).map(|width| px(f32::from(width))),
        }
    }

    /// The name a value set `unit`'s way keeps its room under in `style`: a
    /// room measured with another gap in it is not this one's.
    pub(super) fn key(self, style: &str, unit: UnitSet) -> String {
        match unit.apart {
            Some(apart) => format!("{style}-{apart}"),
            None => style.to_owned(),
        }
    }
}

/// How a value's unit is set after its figure.
#[derive(Clone, Copy, Debug)]
pub(super) struct UnitSet {
    pub size: i32,
    /// How far from the figure, pixels; none for the space the value is
    /// written with.
    pub apart: Option<i32>,
}

impl UnitSet {
    /// `rest`, what a value has after its `figure`, as it is written, and
    /// the gap before it.
    pub fn after<'a>(self, figure: &str, rest: &'a str) -> (&'a str, i32) {
        match self.apart {
            // Alone it is no unit but why there is no value.
            Some(apart) if !figure.is_empty() && !rest.is_empty() => (rest.trim_start(), apart),
            _ => (rest, 0),
        }
    }
}

/// What stands between two devices.
#[derive(Clone, Debug, PartialEq)]
pub struct Divider {
    /// Left, top, right and bottom, in pixels of the image.
    pub rect: [i32; 4],
    /// A dot rather than a line.
    pub dot: bool,
}

/// The gap between two readings along the taskbar, and what stands in it.
#[derive(Clone, Copy)]
pub(super) struct Between {
    groups: i32,
    within: i32,
    separator: Separator,
    /// How thick what stands between two devices is, and how long across
    /// the taskbar.
    thick: i32,
    long: i32,
}

impl Between {
    pub fn new(look: Look, vertical: bool, px: impl Fn(f32) -> i32) -> Self {
        let groups = px(look.gap(Gap::Groups, vertical));
        let (thick, long) = match look.separator {
            Separator::None => (0, 0),
            Separator::Line => (px(1.).max(1), px(18.)),
            Separator::Dot => (px(3.).max(2), px(3.).max(2)),
        };
        Self {
            // What stands between needs some room on either side.
            groups: if thick > 0 {
                groups.max(px(6.)) + thick
            } else {
                groups
            },
            within: px(look.gap(Gap::Within, vertical)),
            separator: look.separator,
            thick,
            long,
        }
    }

    /// The gap before a reading of the same device as the one before it, or
    /// of another.
    pub fn gap(self, same: bool) -> i32 {
        if same { self.within } else { self.groups }
    }

    /// The gap between two devices.
    pub fn groups(self) -> i32 {
        self.groups
    }

    /// The narrower of the two.
    pub fn least(self) -> i32 {
        self.groups.min(self.within)
    }

    /// Where what stands between two devices lies along the taskbar in the
    /// gap that starts at `from`, and across it with its middle at `middle`:
    /// its start and end each way.
    pub fn mark(self, from: i32, middle: i32) -> Option<([i32; 2], [i32; 2], bool)> {
        (self.separator != Separator::None).then(|| {
            let along = from + (self.groups - self.thick) / 2;
            let across = middle - self.long / 2;
            (
                [along, along + self.thick],
                [across, across + self.long],
                self.separator == Separator::Dot,
            )
        })
    }
}

/// Where content `width` wide starts in a room from `left` to `right`.
pub(super) fn aligned(align: Align, [left, right]: [i32; 2], width: i32) -> i32 {
    match align {
        Align::Left => left,
        Align::Auto | Align::Center => left + (right - left - width) / 2,
        Align::Right => right - width,
    }
}
