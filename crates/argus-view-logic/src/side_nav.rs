//! Side navigation widths in logical pixels, including the icon-only rail.

pub const RAIL: f32 = 48.;
pub const MIN: f32 = 80.;
pub const DEFAULT: f32 = 184.;
pub const MAX: f32 = 320.;

/// Hysteresis decides where to settle on release. It never moves the
/// divider while the pointer is still down.
const MIDPOINT: f32 = (RAIL + MIN) / 2.;
const HYSTERESIS: f32 = 4.;

/// Reveal the same label in both directions, easing at the endpoints.
pub fn label_progress(width: f32) -> f32 {
    let t = ((width - RAIL) / (MIN - RAIL)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

pub struct SideNav {
    width: f32,
    expanded: bool,
    /// The toggle restores the last width accepted with labels showing,
    /// even if a drag passed through several widths before collapsing.
    last_expanded: f32,
}

impl SideNav {
    pub fn new(expanded: bool, saved_width: f32) -> Self {
        let last_expanded = if saved_width.is_finite() {
            saved_width.round().clamp(MIN, MAX)
        } else {
            DEFAULT
        };
        Self {
            width: if expanded { last_expanded } else { RAIL },
            expanded,
            last_expanded,
        }
    }

    pub fn width(&self) -> f32 {
        self.width
    }

    pub fn expanded(&self) -> bool {
        self.expanded
    }

    pub fn set_expanded(&mut self, expanded: bool) {
        self.expanded = expanded;
        self.width = if expanded { self.last_expanded } else { RAIL };
    }

    /// The pointer tracks the edge, including when starting at the rail.
    pub fn drag_to(&mut self, width: f32) {
        let threshold = if self.expanded() {
            MIDPOINT - HYSTERESIS
        } else {
            MIDPOINT + HYSTERESIS
        };
        self.expanded = width >= threshold;
        self.width = width.clamp(RAIL, MAX);
    }

    pub fn finish_drag(&mut self) {
        if self.expanded() {
            self.last_expanded = self.width.round().max(MIN);
        }
        self.set_expanded(self.expanded);
    }

    /// Arrow keys stop at the smallest labelled width before crossing to the rail.
    pub fn step(&mut self, wider: bool) {
        const STEP: f32 = 16.;
        if !wider && self.width <= MIN {
            self.set_expanded(false);
        } else {
            *self = Self::new(true, self.width + if wider { STEP } else { -STEP });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{DEFAULT, MAX, MIN, RAIL, SideNav, label_progress};

    #[test]
    fn drag_can_reverse_and_the_toggle_remembers_the_last_release() {
        let mut nav = SideNav::new(false, DEFAULT);
        nav.drag_to(64.);
        assert!(!nav.expanded());
        assert_eq!(nav.width(), 64.);
        nav.drag_to(68.);
        assert!(nav.expanded());
        assert_eq!(nav.width(), 68.);
        nav.drag_to(64.);
        assert!(nav.expanded());
        assert_eq!(nav.width(), 64.);
        nav.drag_to(59.);
        assert!(!nav.expanded());
        nav.drag_to(105.6);
        nav.finish_drag();
        nav.drag_to(82.);
        nav.drag_to(48.);
        nav.finish_drag();
        assert!(!nav.expanded());
        nav.set_expanded(true);
        assert_eq!(nav.width(), 106.);
    }

    #[test]
    fn follow_each_pointer_position_and_snap_only_on_release() {
        for (start, end, rest) in [
            (true, 59., RAIL),
            (true, 61., MIN),
            (false, 66., RAIL),
            (false, 68., MIN),
        ] {
            let mut nav = SideNav::new(start, DEFAULT);
            let origin = if start { MIN } else { RAIL };
            for i in 0..=64 {
                let x = origin + (end - origin) * (i as f32 / 64.);
                nav.drag_to(x);
                assert_eq!(nav.width(), x);
            }
            nav.finish_drag();
            assert_eq!(nav.width(), rest);
        }
    }

    #[test]
    fn labels_fade_continuously_across_the_gap() {
        assert_eq!(label_progress(RAIL), 0.);
        assert_eq!(label_progress(MIN), 1.);
        assert_eq!(label_progress(DEFAULT), 1.);
        for x in RAIL as i32..MIN as i32 {
            let change = label_progress(x as f32 + 1.) - label_progress(x as f32);
            assert!(change > 0. && change < 0.05);
        }
    }

    #[test]
    fn keyboard_steps_stop_at_both_ends_and_cross_the_gap() {
        let mut nav = SideNav::new(true, 84.);
        nav.step(false);
        assert_eq!(nav.width(), MIN);
        nav.step(false);
        nav.step(false);
        assert_eq!(nav.width(), RAIL);
        nav.step(true);
        assert_eq!(nav.width(), MIN);
        nav.drag_to(MAX + 100.);
        nav.step(true);
        assert_eq!(nav.width(), MAX);
    }

    #[test]
    fn restore_keeps_older_widths_and_bounds_invalid_ones() {
        for (saved, expected) in [(150., 150.), (0., MIN), (500., MAX), (f32::NAN, DEFAULT)] {
            assert_eq!(SideNav::new(true, saved).width(), expected);
        }
    }
}
