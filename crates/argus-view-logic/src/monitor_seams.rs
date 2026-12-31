//! The gaps between the devices of a monitor as its editor takes hold of
//! them: where they are, and how wide a drag of one makes them all.
use std::ops::RangeInclusive;

/// Left, top, right and bottom.
pub type Rect = [f32; 4];

/// How far two devices may reach into each other and still have a gap, one
/// of no width, between them: layouts round.
const TOUCH: f32 = 1.;

/// A gap between two devices.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Seam {
    pub rect: Rect,
    /// It is between two side by side rather than one over the other.
    pub across: bool,
}

/// The gaps of at most `most` between the devices at `places`: those side by
/// side and, with `stacked`, those one over the other.
pub fn seams(places: &[Rect], stacked: bool, most: f32) -> Vec<Seam> {
    let mut found = Vec::new();
    for (at, a) in places.iter().enumerate() {
        for b in places.iter().skip(at + 1) {
            found.extend(between(a, b, true, most));
            if stacked {
                found.extend(between(a, b, false, most));
            }
        }
    }
    found
}

fn between(a: &Rect, b: &Rect, across: bool, most: f32) -> Option<Seam> {
    // Along the way from one to the other, and to its sides.
    let (along, beside) = if across { (0, 1) } else { (1, 0) };
    let (a, b) = if a[along] <= b[along] { (a, b) } else { (b, a) };
    let (from, to) = (a[along + 2], b[along]);
    if to < from - TOUCH || to > from + most {
        return None;
    }
    let start = a[beside].max(b[beside]);
    let end = a[beside + 2].min(b[beside + 2]);
    let least = (a[beside + 2] - a[beside]).min(b[beside + 2] - b[beside]);
    // Two that only share a corner have none.
    if end - start <= least / 2. {
        return None;
    }
    let (from, to) = (from.min(to), from.max(to));
    let rect = if across {
        [from, start, to, end]
    } else {
        [start, from, end, to]
    };
    Some(Seam { rect, across })
}

/// How far gap `index` of `count` moves along a row for each pixel all of
/// them widen, `scale` drawn for each: from where the row starts or, where
/// it `keeps_end`, the other way. At least as far as they widen, so that a
/// drag stops at every width.
pub fn pull(index: usize, count: usize, keeps_end: bool, scale: f32) -> f32 {
    let moved = if keeps_end {
        index as f32 + 0.5 - count as f32
    } else {
        index as f32 + 0.5
    };
    moved.abs().max(1.) * moved.signum() * scale
}

/// How wide the gaps get from `width` once the pointer has gone `by`, where
/// it goes `pull` for each pixel.
pub fn spread(width: u8, by: f32, pull: f32, range: RangeInclusive<u8>) -> u8 {
    let wanted = (f32::from(width) + by / pull).round();
    wanted.clamp(f32::from(*range.start()), f32::from(*range.end())) as u8
}

#[cfg(test)]
mod tests {
    use super::{Seam, pull, seams, spread};

    #[test]
    fn devices_in_rows_have_gaps_beside_and_under_them() {
        // Two rows of two and one as wide as both under them.
        let places = [
            [0., 0., 100., 50.],
            [108., 0., 208., 50.],
            [0., 58., 100., 108.],
            [108., 58., 208., 108.],
            [0., 116., 208., 166.],
        ];
        let found = seams(&places, true, 9.);
        let across = found.iter().filter(|seam| seam.across).collect::<Vec<_>>();
        assert_eq!(
            across,
            [
                &Seam {
                    rect: [100., 0., 108., 50.],
                    across: true
                },
                &Seam {
                    rect: [100., 58., 108., 108.],
                    across: true
                },
            ]
        );
        // Two between the rows, two over the last.
        assert_eq!(found.len() - across.len(), 4);
        assert!(found.contains(&Seam {
            rect: [108., 108., 208., 116.],
            across: false
        }));
        assert_eq!(seams(&places, false, 9.).len(), 2);
        // Farther apart than a gap, they have something else between them.
        assert!(seams(&places, true, 7.).is_empty());
    }

    #[test]
    fn devices_that_touch_have_a_gap_of_no_width() {
        let found = seams(&[[50.4, 0., 90., 20.], [0., 0., 50.8, 20.]], false, 2.);
        assert_eq!(found.len(), 1);
        assert!(found[0].rect[2] - found[0].rect[0] < 1.);
    }

    #[test]
    fn a_gap_dragged_keeps_to_the_pointer() {
        // The third of four gaps from the start: two and a half to its left.
        assert_eq!(pull(2, 4, false, 1.), 2.5);
        assert_eq!(spread(8, 25., pull(2, 4, false, 1.), 0..=48), 18);
        // By the tray it goes left as they widen.
        assert_eq!(pull(2, 4, true, 1.), -1.5);
        assert_eq!(spread(8, -15., pull(2, 4, true, 1.), 0..=48), 18);
        // The one next to what stays put stops at every width all the same.
        assert_eq!(pull(0, 4, false, 1.), 1.);
        assert_eq!(pull(3, 4, true, 2.), -2.);
        // Within what they can be.
        assert_eq!(spread(8, 500., 1., 0..=48), 48);
        assert_eq!(spread(8, -500., 1., 0..=48), 0);
    }
}
