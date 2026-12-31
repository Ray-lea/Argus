//! The desktop's monitor as its editor shows it on its stage: the same
//! drawing, which notes where its values and gaps are, leaves out what is
//! dragged and has what makes room for it glide.
use super::*;

/// What a group goes by, whose first reading's key is `first`.
pub(in crate::frontend) fn desk_group_key(first: &str) -> String {
    format!("group:{first}")
}

/// What a value goes by, whose name is kept under `name` (`desk_name_of`).
pub(in crate::frontend) fn desk_value_key(name: &str) -> String {
    format!("value:{name}")
}

/// How the monitor is drawn on the stage of its editor.
#[derive(Clone, Default)]
pub(in crate::frontend) struct Staging {
    /// Where the values are noted.
    pub values: Spots,
    /// What is dragged and drawn by the pointer: its place here is empty.
    pub lifted: Vec<String>,
    /// How far from its place each part is drawn while it glides there, a
    /// value inside of its group.
    pub away: HashMap<String, Point<f32>>,
    /// The gap pointed out, and where it is found to be.
    pub gap: Option<Gap>,
    pub places: Rc<RefCell<Vec<Bounds<Pixels>>>>,
}

impl Staging {
    /// `drawn`, which goes by `piece`, as far from its place as it is, or not
    /// at all.
    fn put(&self, drawn: Div, piece: &String) -> Div {
        let away = self.away.get(piece).copied().unwrap_or_default();
        drawn
            .relative()
            .when(away != Point::default(), |drawn| {
                drawn.left_at(px(away.x)).top(px(away.y))
            })
            .when(self.lifted.contains(piece), |drawn| drawn.opacity(0.))
    }
}

thread_local! {
    /// How the monitor being drawn stands on the editor's stage; none for its
    /// own window and other pictures of it.
    static STAGING: RefCell<Option<Staging>> = const { RefCell::new(None) };
}

/// Draws from here on for the editor's stage, or no longer.
pub(in crate::frontend) fn stage(staging: Option<Staging>) {
    STAGING.set(staging);
}

/// `drawn`, what shows the value that `key` (`desk_name_of`) is of.
pub(super) fn noted(drawn: Div, key: impl FnOnce() -> String) -> Div {
    STAGING.with_borrow(|staging| match staging {
        Some(staging) => {
            let key = key();
            let drawn = staging.put(drawn, &desk_value_key(&key));
            drawn.child(spot_probe(&staging.values, key))
        }
        None => drawn,
    })
}

/// `drawn`, the group whose first reading's key is `first`: `spots` learns
/// where it is.
pub(super) fn set_down(drawn: Div, spots: Option<&Spots>, first: String) -> Div {
    let drawn = STAGING.with_borrow(|staging| match staging {
        Some(staging) => staging.put(drawn, &desk_group_key(&first)),
        None => drawn,
    });
    drawn.children(spots.map(|spots| spot_probe(spots, first)))
}

/// `noted` for part `at` of `gauge`.
pub(super) fn noted_part(drawn: Div, gauge: &Gauge, at: usize) -> Div {
    noted(drawn, || {
        desk_name_of(&gauge.reading, if gauge.turned { 1 - at } else { at })
    })
}

/// What sets its children apart by one of the monitor's gaps.
pub(super) trait Spaced {
    /// Notes the places of `gap`, `width` wide, between these children while
    /// the editor points it out: beside each other, or over each other for
    /// the rows, whose lines' own height is a part of it.
    fn spaced(self, gap: Gap, width: f32) -> Self;
}

impl Spaced for Div {
    fn spaced(self, gap: Gap, width: f32) -> Self {
        let places = STAGING.with_borrow(|staging| {
            let staging = staging.as_ref()?;
            (staging.gap == Some(gap)).then(|| staging.places.clone())
        });
        let Some(places) = places else {
            return self;
        };
        self.on_children_prepainted(move |children, _, _| {
            let found = children.windows(2).filter_map(|pair| match gap {
                Gap::Rows => between_lines(&pair[0], &pair[1], width),
                _ => between(&pair[0], &pair[1]),
            });
            places.borrow_mut().extend(found);
        })
    }
}

/// The room between two that stand beside each other, whichever is first.
fn between(one: &Bounds<Pixels>, other: &Bounds<Pixels>) -> Option<Bounds<Pixels>> {
    let (left, right) = if one.left() <= other.left() {
        (one, other)
    } else {
        (other, one)
    };
    let beside = one.top() < other.bottom() && other.top() < one.bottom();
    let from = point(left.right(), one.top().min(other.top()));
    let to = point(right.left(), one.bottom().max(other.bottom()));
    (beside && to.x > from.x).then(|| Bounds::from_corners(from, to))
}

/// The room between two lines: what is left between them, or `width` where
/// they meet.
fn between_lines(
    over: &Bounds<Pixels>,
    under: &Bounds<Pixels>,
    width: f32,
) -> Option<Bounds<Pixels>> {
    let (from, to) = (over.bottom(), under.top());
    // A narrower gap than usual has them overlap a little.
    if to < over.center().y || width <= 0. {
        return None;
    }
    let middle = (from + to) / 2.;
    let half = px(width / 2.).max((to - from) / 2.);
    let left = over.left().min(under.left());
    let right = over.right().max(under.right());
    Some(Bounds::from_corners(
        point(left, middle - half),
        point(right, middle + half),
    ))
}

#[cfg(test)]
mod tests {
    use super::{between, between_lines};
    use gpui_kit::gpui::{Bounds, Pixels, point, px, size};

    fn at(left: f32, top: f32, width: f32, height: f32) -> Bounds<Pixels> {
        Bounds::new(point(px(left), px(top)), size(px(width), px(height)))
    }

    #[test]
    fn the_room_between_two_is_what_neither_takes() {
        let (one, other) = (at(0., 0., 40., 20.), at(52., 4., 30., 20.));
        let room = Some(at(40., 0., 12., 24.));
        assert_eq!(between(&one, &other), room);
        assert_eq!(between(&other, &one), room);
        // What lies over the other, or in another line, is not beside it.
        assert_eq!(between(&one, &at(0., 0., 40., 20.)), None);
        assert_eq!(between(&one, &at(52., 30., 30., 20.)), None);
    }

    #[test]
    fn lines_that_meet_have_their_gap_in_their_own_height() {
        let (over, under) = (at(0., 0., 40., 20.), at(0., 20., 60., 20.));
        assert_eq!(between_lines(&over, &under, 6.), Some(at(0., 17., 60., 6.)));
        let apart = at(0., 30., 60., 20.);
        assert_eq!(
            between_lines(&over, &apart, 6.),
            Some(at(0., 20., 60., 10.))
        );
        assert_eq!(between_lines(&over, &under, 0.), None);
        let closer = at(0., 18., 60., 20.);
        assert_eq!(
            between_lines(&over, &closer, 2.),
            Some(at(0., 18., 60., 2.))
        );
        // Something laid over the line before it.
        assert_eq!(between_lines(&over, &at(0., 0., 40., 20.), 6.), None);
    }
}
