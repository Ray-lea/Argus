//! The monitor on the stage, and the page of groups, while they are arranged
//! anew: what moves glides to its new place from where it was drawn, what is
//! let go from where the pointer had it. Only a new arrangement has anything
//! glide: a value that grows, or a setting that changes, moves at once.
use crate::frontend::flip::Flips;
use gpui_kit::gpui::{LiveTransform, LiveTransformValue, Pixels, Point, point, px};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::time::Instant;

/// What moves less than this stays where it is.
const STILL: f32 = 0.5;

#[derive(Default)]
pub(super) struct Glides {
    across: Flips,
    down: Flips,
    places: RefCell<HashMap<String, Point<f32>>>,
    /// The arrangement changed since the places were last learnt.
    armed: Cell<bool>,
    /// How far from its place each of what is wrapped (`wrap`) is drawn.
    drawn: RefCell<HashMap<String, LiveTransform>>,
}

impl Glides {
    /// What is laid out elsewhere next glides there.
    pub fn arm(&self) {
        self.armed.set(true);
    }

    pub fn armed(&self) -> bool {
        self.armed.get()
    }

    /// Learns where everything is laid out, `parts` in no particular order.
    pub fn settle<'a>(&self, parts: impl IntoIterator<Item = (&'a str, Point<f32>)>, now: Instant) {
        let armed = self.armed.take();
        let mut places = self.places.borrow_mut();
        let was = std::mem::take(&mut *places);
        for (key, at) in parts {
            if let Some(from) = was.get(key) {
                let by = at - *from;
                if by.x.abs() < STILL && by.y.abs() < STILL {
                    places.insert(key.to_owned(), *from);
                    continue;
                }
                if armed {
                    self.across.moved(key, by.x, now);
                    self.down.moved(key, by.y, now);
                } else {
                    self.across.quiet(key, at.x);
                    self.down.quiet(key, at.y);
                }
            }
            places.insert(key.to_owned(), at);
        }
    }

    /// `key` is drawn at `at` now: it glides from there to where it is next
    /// laid out.
    pub fn from(&self, key: &str, at: Point<f32>) {
        self.across.quiet(key, at.x);
        self.down.quiet(key, at.y);
        self.places.borrow_mut().insert(key.to_owned(), at);
    }

    /// How far from its place `key` is drawn now.
    pub fn offset(&self, key: &str, now: Instant) -> Point<f32> {
        point(self.across.offset(key, now), self.down.offset(key, now))
    }

    /// Whether anything still glides.
    pub fn active(&self, now: Instant) -> bool {
        // Both, for each to forget what has arrived.
        self.across.active(now) | self.down.active(now)
    }

    /// How far from its place `key` is drawn, for an element that says so
    /// itself (`shift::live`): known only once everything is laid out.
    pub fn transform(&self, key: &str) -> LiveTransform {
        let mut drawn = self.drawn.borrow_mut();
        drawn.entry(key.to_owned()).or_default().clone()
    }

    /// Has each of `parts` drawn where it is by now, inside of what it is
    /// in, if anything.
    pub fn draw<'a>(
        &self,
        parts: impl IntoIterator<Item = (&'a str, Option<&'a str>)>,
        now: Instant,
    ) {
        for (key, holder) in parts {
            let mut by = self.offset(key, now);
            if let Some(holder) = holder {
                by -= self.offset(holder, now);
            }
            self.transform(key).set(LiveTransformValue {
                offset: point(px(by.x), px(by.y)),
                ..Default::default()
            });
        }
    }

    pub fn clear(&self) {
        self.across.clear();
        self.down.clear();
        self.places.borrow_mut().clear();
        self.drawn.borrow_mut().clear();
        self.armed.set(false);
    }
}

pub(super) fn plain(at: Point<Pixels>) -> Point<f32> {
    at.map(f32::from)
}

#[cfg(test)]
mod tests {
    use super::Glides;
    use crate::frontend::flip::GLIDE;
    use gpui_kit::gpui::point;
    use std::time::Instant;

    #[test]
    fn only_a_new_arrangement_glides() {
        let glides = Glides::default();
        let now = Instant::now();
        glides.settle([("cpu", point(10., 0.))], now);
        // A value that got wider moves its neighbour at once.
        glides.settle([("cpu", point(16., 0.))], now);
        assert_eq!(glides.offset("cpu", now), point(0., 0.));
        glides.arm();
        glides.settle([("cpu", point(16., 40.))], now);
        assert_eq!(glides.offset("cpu", now), point(0., -40.));
        assert!(glides.active(now) && !glides.armed());
        // Laid out there again, it goes on.
        let half = now + GLIDE / 2;
        glides.settle([("cpu", point(16., 40.))], half);
        let left = glides.offset("cpu", half).y;
        assert!(left < 0. && left > -40.);
        assert_eq!(glides.offset("cpu", now + GLIDE), point(0., 0.));
        assert!(!glides.active(now + GLIDE));
    }

    #[test]
    fn what_is_let_go_glides_from_the_pointer() {
        let glides = Glides::default();
        let now = Instant::now();
        glides.settle([("cpu", point(0., 0.)), ("gpu", point(0., 30.))], now);
        glides.from("cpu", point(80., 50.));
        glides.arm();
        glides.settle([("cpu", point(0., 30.)), ("gpu", point(0., 0.))], now);
        assert_eq!(glides.offset("cpu", now), point(80., 20.));
        assert_eq!(glides.offset("gpu", now), point(0., 30.));
        // Inside of what glides as well, it moves by what is left.
        glides.draw([("cpu", Some("gpu"))], now);
        let drawn = glides.transform("cpu").get().offset;
        assert_eq!(drawn.map(f32::from), point(80., -10.));
    }

    #[test]
    fn what_is_new_is_there_at_once() {
        let glides = Glides::default();
        let now = Instant::now();
        glides.arm();
        glides.settle([("cpu", point(10., 0.))], now);
        assert!(!glides.active(now));
        // Taken off and back again, it does not come from its old place.
        glides.settle([], now);
        glides.arm();
        glides.settle([("cpu", point(90., 0.))], now);
        assert!(!glides.active(now));
    }
}
