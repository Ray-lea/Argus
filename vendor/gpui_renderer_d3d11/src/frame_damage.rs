//! What each frame changed and what the swap chain's buffers hold of it.
use super::*;

// Keep distant charts separate, but combine aligned strips to avoid a GPU copy
// for every core chart. Merge overlaps before restoring and blending the suffix.
pub(super) fn merge_damage(regions: &mut Vec<RECT>, mut rect: RECT) {
    let mut index = 0;
    while index < regions.len() {
        let other = regions[index];
        if (rect.left <= other.right
            && other.left <= rect.right
            && rect.top <= other.bottom
            && other.top <= rect.bottom)
            || (rect.top == other.top && rect.bottom == other.bottom)
            || (rect.left == other.left && rect.right == other.right)
        {
            regions.swap_remove(index);
            rect.left = rect.left.min(other.left);
            rect.top = rect.top.min(other.top);
            rect.right = rect.right.max(other.right);
            rect.bottom = rect.bottom.max(other.bottom);
            index = 0;
        } else {
            index += 1;
        }
    }
    regions.push(rect);
}

pub(super) fn overlaps(a: &RECT, b: &RECT) -> bool {
    a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom
}

/// Regions of the render target, or all of it.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Damage {
    Full,
    Rects(Vec<RECT>),
}

impl Damage {
    pub(super) const NONE: Self = Self::Rects(Vec::new());

    pub(super) fn add(&mut self, rect: RECT) {
        if let Self::Rects(rects) = self
            && rect.left < rect.right
            && rect.top < rect.bottom
        {
            merge_damage(rects, rect);
        }
    }

    pub(super) fn extend(&mut self, other: &Self) {
        match other {
            Self::Full => *self = Self::Full,
            Self::Rects(rects) => {
                for rect in rects {
                    self.add(*rect);
                }
            }
        }
    }

    pub(super) fn reaches(&self, rects: &[RECT]) -> bool {
        match self {
            Self::Full => !rects.is_empty(),
            Self::Rects(own) => own.iter().any(|a| rects.iter().any(|b| overlaps(a, b))),
        }
    }

    /// Clip only the prefix-to-buffer copies. The repair itself will be
    /// cleared and drawn from scratch. Keep presentation damage unchanged.
    pub(super) fn omit_repair(
        &mut self,
        repair: RECT,
        expand: bool,
        width: u32,
        height: u32,
    ) -> RECT {
        let Self::Rects(rects) = self else {
            // A stale swap-chain buffer needs every pixel restored, but a
            // complete scissored draw supplies the repair itself. Keep the
            // surrounding strips separate even when they touch.
            let viewport = RECT {
                left: 0,
                top: 0,
                right: width as i32,
                bottom: height as i32,
            };
            if overlaps(&viewport, &repair) {
                *self = Self::Rects(subtract_rect(viewport, repair).collect());
            }
            return repair;
        };
        // The repair normally covers a single merged region. Avoid both
        // allocation for the exact match and splitting unrelated rectangles.
        if let Some(i) = rects.iter().position(|r| *r == repair) {
            rects.swap_remove(i);
            return repair;
        }
        let Some(i) = rects.iter().position(|r| {
            r.left <= repair.left
                && r.top <= repair.top
                && r.right >= repair.right
                && r.bottom >= repair.bottom
        }) else {
            return repair;
        };
        let outer = rects.swap_remove(i);
        // On a full prefix draw, extending the scissor over a few thin
        // strips saves up to four copies. Never expand into composed sprites.
        let area = |r: RECT| (r.right - r.left) as u64 * (r.bottom - r.top) as u64;
        if expand && area(outer) - area(repair) <= (area(repair) / 8).min(128 * 1024) {
            return outer;
        }
        // Merging the strips would reintroduce the pixels just removed.
        rects.extend(subtract_rect(outer, repair));
        repair
    }

    pub(super) fn pixels(&self, width: u32, height: u32) -> u64 {
        match self {
            Self::Full => u64::from(width) * u64::from(height),
            Self::Rects(rects) => rects
                .iter()
                .map(|r| (r.right - r.left) as u64 * (r.bottom - r.top) as u64)
                .sum(),
        }
    }
}

/// Large BGRA buffers cost at least 16 MiB each. Use the flip model's two
/// buffers there; keep the third scheduling slot for smaller windows.
pub(super) fn large_window(width: u32, height: u32) -> bool {
    u64::from(width) * u64::from(height) >= 4 * 1024 * 1024
}

pub(super) fn flip_buffer_count(width: u32, height: u32) -> usize {
    if large_window(width, height) { 2 } else { 3 }
}

/// What the swap chain's buffers hold. A flip-model chain hands back the
/// buffer it presented one complete rotation ago, and DWM may compose any
/// part of a presented buffer again later, not only its dirty rectangles: a
/// buffer is brought up to date in full before it is presented again.
pub(super) struct Frames {
    /// The number of the last frame drawn into the render target.
    pub(super) drawn: u64,
    /// The frame each buffer last received, in the order the swap chain
    /// returns them, the current back buffer first; `None` while unknown.
    buffers: Box<[Option<u64>]>,
    /// What each recent frame changed from the one before it, oldest first.
    changes: VecDeque<(u64, Damage)>,
    /// What changed since a frame last reached the screen.
    pub(super) unpresented: Damage,
    /// Flips still to report the whole window (`showing_again`).
    whole_flips: u8,
    /// Consecutive animated flips declined without rotating buffer zero.
    busy_flips: u8,
}

/// How many flips report the whole window after the swap chain shows the
/// window again. DWM composes the screen into buffers of its own and redraws
/// in each only what was reported changed; after a chart tree, an overlay or
/// another chain showed the window, those that have not been redrawn whole
/// still hold that earlier picture there. Reporting only dirty rectangles
/// flashed, for a refresh, rows from before an expansion or a pane's values
/// from before a scroll, on screen though in no window capture.
const WHOLE_FLIPS_AFTER_SHOWING_AGAIN: u8 = 4;

impl Frames {
    pub(super) fn new(count: usize) -> Self {
        Self {
            drawn: 0,
            buffers: vec![None; count].into_boxed_slice(),
            changes: VecDeque::new(),
            unpresented: Damage::Full,
            whole_flips: 0,
            busy_flips: 0,
        }
    }

    /// The swap chain shows the window again after something else did:
    /// the next flips report the whole window.
    pub(super) fn showing_again(&mut self) {
        self.whole_flips = WHOLE_FLIPS_AFTER_SHOWING_AGAIN;
    }

    /// Whether the next flip may report only what changed.
    pub(super) fn reports_dirty_rects(&self) -> bool {
        self.whole_flips == 0
    }

    /// What the back buffer lacks of the last drawn frame.
    pub(super) fn stale(&self) -> Damage {
        let Some(held) = self.buffers[0] else {
            return Damage::Full;
        };
        if held == self.drawn {
            return Damage::NONE;
        }
        if self
            .changes
            .front()
            .is_none_or(|(frame, _)| *frame > held + 1)
        {
            return Damage::Full;
        }
        let mut stale = Damage::NONE;
        for (_, change) in self.changes.iter().filter(|(frame, _)| *frame > held) {
            stale.extend(change);
        }
        stale
    }

    pub(super) fn drew(&mut self, change: Damage) {
        self.drawn += 1;
        self.unpresented.extend(&change);
        self.changes.push_back((self.drawn, change));
        while self.changes.len() > 2 * self.buffers.len() {
            self.changes.pop_front();
        }
        self.buffers[0] = Some(self.drawn);
    }

    /// The last drawn frame reached the screen.
    pub(super) fn presented(&mut self) {
        self.busy_flips = 0;
        self.unpresented = Damage::NONE;
    }

    pub(super) fn deferred(&mut self, animation: bool) {
        self.busy_flips = if animation {
            self.busy_flips.saturating_add(1)
        } else {
            0
        };
    }

    /// A single missed slot is common on a busy desktop. Only let a newer
    /// animation supersede queued frames after missing two in succession.
    pub(super) fn catch_up(&self, animation: bool) -> bool {
        animation && self.busy_flips >= 2
    }

    /// The swap chain presented its back buffer and returns the next one.
    pub(super) fn flipped(&mut self) {
        self.buffers.rotate_left(1);
        self.whole_flips = self.whole_flips.saturating_sub(1);
    }

    pub(super) fn forget(&mut self) {
        self.busy_flips = 0;
        self.buffers.fill(None);
        self.changes.clear();
        self.unpresented = Damage::Full;
    }
}

/// The regions `Present1` reports, `None` for the whole window. All of them
/// must be up to date in the buffer; an unchanged frame reports one pixel, as
/// no rectangles would mean all of them.
pub(super) fn present_regions(partial: bool, unpresented: &Damage) -> Option<Vec<RECT>> {
    match unpresented {
        _ if !partial => None,
        Damage::Full => None,
        Damage::Rects(rects) if rects.is_empty() => Some(vec![RECT {
            left: 0,
            top: 0,
            right: 1,
            bottom: 1,
        }]),
        Damage::Rects(rects) => Some(rects.clone()),
    }
}

/// More than four scissored passes merge into their bounds.
pub(super) fn merged_pass(rects: &[RECT]) -> Option<RECT> {
    if rects.len() <= 4 {
        return None;
    }
    Some(rects.iter().skip(1).fold(rects[0], |a, r| RECT {
        left: a.left.min(r.left),
        top: a.top.min(r.top),
        right: a.right.max(r.right),
        bottom: a.bottom.max(r.bottom),
    }))
}

pub(super) fn passes(rects: &[RECT]) -> Vec<RECT> {
    merged_pass(rects).map_or_else(|| rects.to_vec(), |rect| vec![rect])
}

#[cfg(test)]
mod tests {
    use super::{Damage, RECT};

    #[test]
    fn busy_animation_keeps_damage_and_resets_after_delivery() {
        let mut frames = super::Frames::new(3);
        frames.presented();
        frames.drew(Damage::Rects(vec![RECT {
            left: 1,
            top: 2,
            right: 5,
            bottom: 6,
        }]));
        frames.deferred(true);
        assert!(!frames.catch_up(true));
        frames.deferred(true);
        assert!(frames.catch_up(true));
        assert!(!frames.catch_up(false));
        assert_eq!(frames.unpresented.pixels(8, 8), 16);
        assert_eq!(frames.stale().pixels(8, 8), 0);
        frames.flipped();
        frames.presented();
        assert!(!frames.catch_up(true));
        frames.deferred(true);
        frames.deferred(false);
        frames.deferred(true);
        assert!(!frames.catch_up(true));
        frames.deferred(true);
        frames.forget();
        assert!(!frames.catch_up(true));
    }

    #[test]
    fn restore_excludes_just_the_repaint_and_preserves_unrelated_damage() {
        let rect = |left, top, right, bottom| RECT {
            left,
            top,
            right,
            bottom,
        };
        let outer = rect(1, 2, 101, 102);
        let separate = rect(125, 12, 135, 22);
        for repair in [outer, rect(1, 2, 100, 97), rect(3, 5, 95, 98)] {
            let mut copies = Damage::Rects(vec![outer, separate]);
            assert_eq!(copies.omit_repair(repair, false, 150, 120), repair);
            assert!(!copies.reaches(&[repair]));
            assert!(copies.reaches(&[separate]));
            let cleared = Damage::Rects(vec![repair]);
            assert_eq!(copies.pixels(150, 120) + cleared.pixels(150, 120), 10100);
        }
        let mut copies = Damage::Rects(vec![outer, separate]);
        assert_eq!(
            copies.omit_repair(rect(3, 4, 99, 100), true, 150, 120),
            outer
        );
        assert_eq!(copies, Damage::Rects(vec![separate]));
        let mut copies = Damage::Rects(vec![outer, separate]);
        let small = rect(20, 22, 80, 82);
        assert_eq!(copies.omit_repair(small, true, 150, 120), small);
        assert_eq!(copies.pixels(150, 120), 6500);
    }

    #[test]
    fn full_restore_and_scissor_cover_every_pixel_exactly_once() {
        for (left, top, right, bottom) in [
            (2, 1, 9, 7),
            (0, 0, 11, 8),
            (0, 1, 11, 6),
            (9, 6, 11, 8),
            (-1, -2, 5, 6),
            (4, 3, 14, 12),
            (12, 3, 14, 9),
        ] {
            let repair = RECT {
                left,
                top,
                right,
                bottom,
            };
            let mut copies = Damage::Full;
            assert_eq!(copies.omit_repair(repair, true, 11, 8), repair);
            for y in 0..8 {
                for x in 0..11 {
                    let inside =
                        |r: &RECT| x >= r.left && x < r.right && y >= r.top && y < r.bottom;
                    let copied = match &copies {
                        Damage::Full => 1,
                        Damage::Rects(rects) => rects.iter().filter(|r| inside(r)).count(),
                    };
                    assert_eq!(copied + usize::from(inside(&repair)), 1);
                }
            }
        }
    }
}
