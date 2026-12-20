//! Argus patch: the shaped lines of text that stopped showing, kept for when
//! it shows again.
//!
//! The line layout cache holds what the last frame laid out, so a view that
//! comes back after a frame without it shapes all of its text again. A page
//! of settings full of descriptions spent most of its first frame (tens of
//! milliseconds) shaping in DirectWrite each time it was opened. When the
//! application knows text is going away for a while, as on a page change, it
//! calls [`WindowTextSystem::park_dropped_layouts`]: the next two frames park
//! the shaped lines they leave unused here instead of dropping them, and a lookup
//! that misses both frames takes its line back from here before shaping.
//! Wrapped lines are not parked: wrapping a shaped line again is cheap, and
//! one is kept for every width the text was measured at. (A right-to-left
//! paragraph over several lines is the exception: `argus_rtl_wrap` shapes
//! its lines one by one again.)
//!
//! Frames finish without parking unless asked, so text that changes on its
//! own (a value updated every second) does not pile up here. Parked lines are
//! bounded by their glyphs, the oldest parking going first; a change of fonts
//! drops them with the frames, and
//! [`WindowTextSystem::release_parked_layouts`] drops them at once.
//!
//! A text element that takes its measurement over from the last frame looks
//! nothing up, so its lines would not count as used in the frame that does:
//! see [`LineKey`].

use super::{AsCacheKeyRef, CacheKey, LineLayout, LineLayoutCache, ShapedGlyphs, WrappedLineLayout};
use crate::{WindowTextSystem, WrappedLine};
use gpui_util::collections::FxHashMap;
use std::sync::Arc;

impl ShapedGlyphs {
    /// The glyphs the buffer has room for, for the application's estimate of
    /// the memory kept and parked lines hold.
    pub fn capacity(&self) -> usize {
        self.glyphs.capacity()
    }
}

/// The key a wrapped line is cached under, kept with the line
/// (`WrappedLineLayout::argus_key`) so that a text element taking its
/// measurement over from the last frame can count its lines as used in this
/// one ([`WindowTextSystem::keep_wrapped_lines`]) without shaping arguments to
/// look them up by. Otherwise a cached view replaying that frame left them out
/// of its layout range, and once the measurement went the next render shaped
/// all of its text again: a page of settings did, tens of milliseconds every
/// few seconds.
#[derive(Clone, Debug)]
pub(crate) struct LineKey(pub(super) Arc<CacheKey>);

/// The glyphs parked at most (some 24 bytes each): about six times the
/// text of the Settings page.
const GLYPH_BUDGET: usize = 48 * 1024;

/// The frames that park after a request. In the first the text that went
/// away is still held by the measurements of the frame before (its element
/// states are dropped after the text system finishes the frame), so it is
/// left unused only in the second.
const PARKING_FRAMES: u8 = 2;

#[derive(Default)]
pub(super) struct Parked {
    /// The frames still to park what they leave unused.
    armed: u8,
    /// Counts parkings: the oldest goes first when over the budget.
    parking: u64,
    glyphs: usize,
    lines: FxHashMap<Arc<CacheKey>, Entry>,
}

struct Entry {
    layout: Arc<LineLayout>,
    parking: u64,
    glyphs: usize,
}

fn glyphs(layout: &LineLayout) -> usize {
    layout
        .runs
        .iter()
        .map(|run| run.glyphs.len())
        .sum::<usize>()
        .max(1)
}

impl Parked {
    /// Whether the frame finishing now parks what it leaves unused.
    pub(super) fn take_armed(&mut self) -> bool {
        let armed = self.armed > 0;
        self.armed = self.armed.saturating_sub(1);
        armed
    }

    /// Takes the lines of `unused` that nothing else holds: those the frame
    /// would drop. Run after the unused wrapped lines are dropped, which
    /// frees the lines they held.
    pub(super) fn park(&mut self, unused: &mut FxHashMap<Arc<CacheKey>, Arc<LineLayout>>) {
        self.parking += 1;
        let parking = self.parking;
        let (parked, total) = (&mut self.lines, &mut self.glyphs);
        unused.retain(|key, layout| {
            if Arc::strong_count(layout) > 1 {
                return true;
            }
            let glyphs = glyphs(layout);
            *total += glyphs;
            let entry = Entry {
                layout: layout.clone(),
                parking,
                glyphs,
            };
            if let Some(replaced) = parked.insert(key.clone(), entry) {
                *total -= replaced.glyphs;
            }
            false
        });
        self.trim();
    }

    pub(super) fn take_line(
        &mut self,
        key: &dyn AsCacheKeyRef,
    ) -> Option<(Arc<CacheKey>, Arc<LineLayout>)> {
        let (key, entry) = self.lines.remove_entry(key)?;
        self.glyphs -= entry.glyphs;
        Some((key, entry.layout))
    }

    /// Drops the oldest parkings until the rest fit the budget.
    fn trim(&mut self) {
        while self.glyphs > GLYPH_BUDGET {
            let Some(oldest) = self.lines.values().map(|entry| entry.parking).min() else {
                self.glyphs = 0;
                return;
            };
            let total = &mut self.glyphs;
            self.lines.retain(|_, entry| {
                let keep = entry.parking != oldest;
                if !keep {
                    *total -= entry.glyphs;
                }
                keep
            });
        }
    }
}

impl LineLayoutCache {
    fn arm_parking(&self) {
        self.state.borrow_mut().parked.armed = PARKING_FRAMES;
    }

    fn release_parked(&self) {
        self.state.borrow_mut().parked = Parked::default();
    }

    /// Counts `layouts` as used in this frame, as a lookup that finds them
    /// would.
    fn keep_wrapped_lines<'a>(&self, layouts: impl Iterator<Item = &'a Arc<WrappedLineLayout>>) {
        self.clear_if_font_generation_changed();
        let mut state = self.state.borrow_mut();
        let super::LineLayoutCacheState {
            previous_frame,
            current_frame,
            ..
        } = &mut *state;
        for layout in layouts {
            let Some(LineKey(key)) = &layout.argus_key else {
                continue;
            };
            if current_frame.wrapped_lines.contains_key(key) {
                continue;
            }
            previous_frame.wrapped_lines.remove(key);
            current_frame
                .wrapped_lines
                .insert(key.clone(), layout.clone());
            current_frame.used_wrapped_lines.push(key.clone());
        }
    }
}

impl WindowTextSystem {
    /// Keeps the shaped lines the next two frames leave unused, for text that
    /// comes back later (a page shown again), instead of dropping them; up
    /// to a budget, the oldest going first.
    pub fn park_dropped_layouts(&self) {
        self.line_layout_cache.arm_parking();
    }

    /// Drops the lines parked by [`Self::park_dropped_layouts`].
    pub fn release_parked_layouts(&self) {
        self.line_layout_cache.release_parked();
    }

    /// Counts the lines of a measurement taken over from the last frame as
    /// used in this one (see [`LineKey`]).
    pub(crate) fn keep_wrapped_lines(&self, lines: &[WrappedLine]) {
        self.line_layout_cache
            .keep_wrapped_lines(lines.iter().map(|line| &line.layout));
    }
}
