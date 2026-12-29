//! Where something dragged over a monitor's picture goes, by where the
//! picture has its groups and their values: into a group beside one of its
//! values, between two groups as one of its own, or, let go far from the
//! picture, off the monitor.

use crate::monitor_groups::Place;

/// How far from the picture it is let go to be taken off.
const AWAY: f32 = 28.;
/// Between two groups, at least this much counts as neither.
const BETWEEN: f32 = 14.;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl Rect {
    pub fn new(left: f32, top: f32, right: f32, bottom: f32) -> Self {
        Self {
            left,
            top,
            right,
            bottom,
        }
    }

    fn center(&self) -> (f32, f32) {
        ((self.left + self.right) / 2., (self.top + self.bottom) / 2.)
    }

    /// How far a point is outside it, across and down; 0 within.
    fn beyond(&self, (x, y): (f32, f32)) -> (f32, f32) {
        (
            (self.left - x).max(x - self.right).max(0.),
            (self.top - y).max(y - self.bottom).max(0.),
        )
    }

    fn distance(&self, at: (f32, f32)) -> f32 {
        let (x, y) = self.beyond(at);
        x.hypot(y)
    }

    /// The least that holds it and `other`.
    pub fn with(&self, other: &Self) -> Self {
        Self {
            left: self.left.min(other.left),
            top: self.top.min(other.top),
            right: self.right.max(other.right),
            bottom: self.bottom.max(other.bottom),
        }
    }

    /// `self` and `other` stand over one another rather than side by side.
    fn stacked(&self, other: &Self) -> bool {
        let shared = self.right.min(other.right) - self.left.max(other.left);
        let over = self.bottom.min(other.bottom) - self.top.max(other.top);
        shared > 0. && over < (self.bottom - self.top).min(other.bottom - other.top) / 2.
    }
}

/// The picture dragged over.
pub struct Scene<'a> {
    /// All of it.
    pub whole: Rect,
    /// Its groups in turn.
    pub groups: &'a [Rect],
    /// The values of each group in turn.
    pub values: &'a [Vec<Rect>],
    /// What comes first is on the right.
    pub mirrored: bool,
}

/// Where it goes, and the line that says so.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Target<T> {
    pub place: T,
    pub line: Rect,
}

fn nearest(rects: &[Rect], at: (f32, f32)) -> Option<usize> {
    (0..rects.len()).min_by(|a, b| rects[*a].distance(at).total_cmp(&rects[*b].distance(at)))
}

/// A line of no width along one side of `rect`.
fn side(rect: &Rect, down: bool, end: bool) -> Rect {
    match (down, end) {
        (true, false) => Rect::new(rect.left, rect.top, rect.right, rect.top),
        (true, true) => Rect::new(rect.left, rect.bottom, rect.right, rect.bottom),
        (false, false) => Rect::new(rect.left, rect.top, rect.left, rect.bottom),
        (false, true) => Rect::new(rect.right, rect.top, rect.right, rect.bottom),
    }
}

impl Scene<'_> {
    /// Whether what is let go at `at` is taken off the monitor.
    pub fn away(&self, at: (f32, f32)) -> bool {
        self.whole.distance(at) > AWAY
    }

    /// Whether `at` is past the middle of `rect`, along the way that `down`
    /// says, and which side of it that is.
    fn past(&self, rect: &Rect, at: (f32, f32), down: bool) -> (bool, bool) {
        let (x, y) = rect.center();
        if down {
            return (at.1 > y, at.1 > y);
        }
        let right = at.0 > x;
        (right != self.mirrored, right)
    }

    /// Whether the groups follow one another down rather than across, beside
    /// the one at `index`.
    fn down(rects: &[Rect], index: usize) -> bool {
        let rect = &rects[index];
        let next = rects.get(index + 1);
        let before = index.checked_sub(1).map(|before| &rects[before]);
        let beside = |other: &Rect| !rect.stacked(other);
        match (before, next) {
            (None, None) => false,
            (before, next) => !before.into_iter().chain(next).any(beside),
        }
    }

    /// The gap between groups that `at` is in: before which group, and its
    /// line.
    fn between(&self, at: (f32, f32)) -> Option<(usize, Rect)> {
        let index = nearest(self.groups, at)?;
        let rect = &self.groups[index];
        let (across, off) = rect.beyond(at);
        if off > 0. && off >= across {
            // Between two rows, or over or under them all.
            let next = self.groups.iter().position(|group| group.top > at.1);
            let before = next.unwrap_or(self.groups.len());
            let above = self.groups.iter().filter(|group| group.bottom <= at.1);
            let above = above.map(|group| group.bottom).reduce(f32::max);
            let below = next.map(|next| self.groups[next].top);
            let y = match (above, below) {
                (Some(above), Some(below)) => (above + below) / 2.,
                (Some(above), None) => above + BETWEEN / 4.,
                (None, below) => below.unwrap_or(rect.top) - BETWEEN / 4.,
            };
            let line = Rect::new(self.whole.left, y, self.whole.right, y);
            return Some((before, line));
        }
        let down = Self::down(self.groups, index);
        let (after, end) = self.past(rect, at, down);
        let other = if after {
            self.groups.get(index + 1)
        } else {
            index.checked_sub(1).map(|before| &self.groups[before])
        }
        .filter(|other| rect.stacked(other) == down);
        let edge = side(rect, down, end);
        let place = |line: &Rect| if down { line.top } else { line.left };
        let (own, middle) = match other {
            Some(other) => {
                let own = place(&edge);
                let far = place(&side(other, down, !end));
                (own, (own + far) / 2.)
            }
            None => {
                let own = place(&edge);
                let by = if end { BETWEEN / 4. } else { -BETWEEN / 4. };
                (own, own + by)
            }
        };
        let pointer = if down { at.1 } else { at.0 };
        // In the gap itself, or as near its middle as makes one narrow wide
        // enough to hit.
        let outside = if end { pointer >= own } else { pointer <= own };
        ((pointer - middle).abs() <= BETWEEN / 2. || outside).then(|| {
            let line = if down {
                Rect::new(rect.left, middle, rect.right, middle)
            } else {
                Rect::new(middle, rect.top, middle, rect.bottom)
            };
            (index + usize::from(after), line)
        })
    }

    /// Where a reading let go at `at` goes; none away from the picture.
    pub fn reading(&self, at: (f32, f32)) -> Option<Target<Place>> {
        if self.away(at) {
            return None;
        }
        if let Some((before, line)) = self.between(at) {
            return Some(Target {
                place: Place::Alone { before },
                line,
            });
        }
        let group = nearest(self.groups, at)?;
        let values = &self.values[group];
        let Some(index) = nearest(values, at) else {
            return Some(Target {
                place: Place::Into { group, at: 0 },
                line: side(&self.groups[group], false, self.mirrored),
            });
        };
        let down = Self::down(values, index) && values.len() > 1;
        let (after, end) = self.past(&values[index], at, down);
        Some(Target {
            place: Place::Into {
                group,
                at: index + usize::from(after),
            },
            line: side(&values[index], down, end),
        })
    }

    /// Before which group one let go at `at` goes; none away from the
    /// picture.
    pub fn group(&self, at: (f32, f32)) -> Option<Target<usize>> {
        if self.away(at) {
            return None;
        }
        if let Some((before, line)) = self.between(at) {
            return Some(Target {
                place: before,
                line,
            });
        }
        let index = nearest(self.groups, at)?;
        let down = Self::down(self.groups, index);
        let (after, end) = self.past(&self.groups[index], at, down);
        Some(Target {
            place: index + usize::from(after),
            line: side(&self.groups[index], down, end),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{Rect, Scene};
    use crate::monitor_groups::Place;

    /// Three groups across, 20 apart: two values over one another, two side
    /// by side, one alone.
    fn bar() -> (Vec<Rect>, Vec<Vec<Rect>>) {
        let values = vec![
            vec![Rect::new(0., 0., 60., 20.), Rect::new(0., 20., 60., 40.)],
            vec![
                Rect::new(80., 0., 120., 40.),
                Rect::new(130., 0., 170., 40.),
            ],
            vec![Rect::new(190., 0., 250., 40.)],
        ];
        let groups = vec![
            Rect::new(0., 0., 60., 40.),
            Rect::new(80., 0., 170., 40.),
            Rect::new(190., 0., 250., 40.),
        ];
        (groups, values)
    }

    #[test]
    fn a_reading_goes_beside_a_value_between_groups_or_off() {
        let (groups, values) = bar();
        let scene = Scene {
            whole: Rect::new(0., 0., 250., 40.),
            groups: &groups,
            values: &values,
            mirrored: false,
        };
        let into = |group, at| Some(Place::Into { group, at });
        let alone = |before| Some(Place::Alone { before });
        for (at, place) in [
            // Over one another: by how far down it is.
            ((30., 4.), into(0, 0)),
            ((30., 16.), into(0, 1)),
            ((30., 36.), into(0, 2)),
            // Side by side: by how far across.
            ((90., 30.), into(1, 0)),
            ((118., 30.), into(1, 1)),
            ((160., 5.), into(1, 2)),
            ((200., 5.), into(2, 0)),
            ((230., 5.), into(2, 1)),
            // The gaps, and past either end.
            ((70., 20.), alone(1)),
            ((175., 20.), alone(2)),
            ((-8., 20.), alone(0)),
            ((262., 20.), alone(3)),
            ((262., 120.), None),
            ((-60., 20.), None),
        ] {
            assert_eq!(
                scene.reading(at).map(|target| target.place),
                place,
                "{at:?}"
            );
        }
        let line = scene.reading((70., 20.)).unwrap().line;
        assert_eq!(line, Rect::new(70., 0., 70., 40.));
        let line = scene.reading((30., 36.)).unwrap().line;
        assert_eq!(line, Rect::new(0., 40., 60., 40.));
        // A group goes past the middle of another.
        assert_eq!(scene.group((100., 20.)).unwrap().place, 1);
        assert_eq!(scene.group((150., 20.)).unwrap().place, 2);
        assert_eq!(scene.group((240., 20.)).unwrap().place, 3);
        assert_eq!(scene.group((240., 200.)), None);
    }

    #[test]
    fn what_comes_first_is_on_the_right_where_mirrored() {
        let (groups, values) = bar();
        let turn =
            |rect: &Rect| Rect::new(250. - rect.right, rect.top, 250. - rect.left, rect.bottom);
        let groups = groups.iter().map(turn).collect::<Vec<_>>();
        let values = values
            .iter()
            .map(|values| values.iter().map(turn).collect())
            .collect::<Vec<Vec<_>>>();
        let scene = Scene {
            whole: Rect::new(0., 0., 250., 40.),
            groups: &groups,
            values: &values,
            mirrored: true,
        };
        let place = |x: f32, y: f32| scene.reading((250. - x, y)).unwrap().place;
        assert_eq!(place(118., 30.), Place::Into { group: 1, at: 1 });
        assert_eq!(place(70., 20.), Place::Alone { before: 1 });
        assert_eq!(place(262., 20.), Place::Alone { before: 3 });
    }

    #[test]
    fn tiles_in_rows_take_one_between_them() {
        // Two rows of two tiles, 8 apart.
        let tile = |column: f32, row: f32| {
            let (left, top) = (column * 158., row * 90.);
            Rect::new(left, top, left + 150., top + 82.)
        };
        let groups = [tile(0., 0.), tile(1., 0.), tile(0., 1.), tile(1., 1.)];
        let values = groups.iter().map(|tile| vec![*tile]).collect::<Vec<_>>();
        let scene = Scene {
            whole: Rect::new(-8., -8., 316., 180.),
            groups: &groups,
            values: &values,
            mirrored: false,
        };
        let place = |x: f32, y: f32| scene.reading((x, y)).unwrap().place;
        assert_eq!(place(154., 40.), Place::Alone { before: 1 });
        assert_eq!(place(60., 86.), Place::Alone { before: 2 });
        assert_eq!(place(240., 86.), Place::Alone { before: 2 });
        assert_eq!(place(60., 180.), Place::Alone { before: 4 });
        assert_eq!(place(60., -6.), Place::Alone { before: 0 });
        assert_eq!(place(30., 40.), Place::Into { group: 0, at: 0 });
        assert_eq!(scene.group((200., 130.)).unwrap().place, 3);
        // One column: over and under one another.
        let groups = [Rect::new(0., 0., 200., 60.), Rect::new(0., 68., 200., 128.)];
        let values = groups.iter().map(|group| vec![*group]).collect::<Vec<_>>();
        let scene = Scene {
            whole: Rect::new(0., 0., 200., 128.),
            groups: &groups,
            values: &values,
            mirrored: false,
        };
        assert_eq!(
            scene.reading((100., 64.)).unwrap().place,
            Place::Alone { before: 1 }
        );
        assert_eq!(scene.group((100., 110.)).unwrap().place, 2);
        assert_eq!(scene.group((100., 80.)).unwrap().place, 1);
    }
}
