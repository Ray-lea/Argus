//! Argus patch: where the text of one complete frame is drawn and whether it
//! fits there, recorded on request (the test control `inspectText`). Tests
//! find text that spills out of its box, is cut off by a box that does not
//! scroll, or is shortened with an ellipsis, without looking at a capture.
//!
//! Text elements report themselves as they prepaint ([`Window::audit_text`]),
//! where the content mask they are painted in is known. Boxes that scroll
//! tell the audit so ([`Window::with_scroll_mask`]): text cut off where a
//! scroll container ends, along the axis it scrolls, is text scrolled out of
//! view rather than text that does not fit.
use super::*;
use crate::{Edges, Overflow};
use std::cell::RefCell;

/// A text a recorded frame drew, in logical pixels from the top left of the
/// window's content.
#[derive(Clone, Debug)]
pub struct AuditedText {
    /// The text the element was given.
    pub text: SharedString,
    /// The text it shows instead, when truncation shortened it.
    pub shown: Option<SharedString>,
    /// The box layout gave the element.
    pub bounds: Bounds<Pixels>,
    /// Where its lines are painted.
    pub ink: Bounds<Pixels>,
    /// What the application says the text is, where it prepaints
    /// ([`Window::set_audit_role`]).
    pub role: Option<&'static str>,
    /// The content mask it is painted in.
    pub mask: Bounds<Pixels>,
    /// The sides where `mask` cuts `ink` off by more than a device pixel,
    /// leaving out the sides of a scroll container across the axis it
    /// scrolls along.
    pub cut: Edges<bool>,
}

/// A window's text audit: off but for the frames asked for.
#[derive(Default)]
pub(crate) struct TextAudit(RefCell<AuditState>);

#[derive(Default)]
struct AuditState {
    /// The next frame records its text.
    armed: bool,
    /// This frame records its text.
    recording: bool,
    /// How many boxes with `visibility: hidden` hold the element prepainting.
    hidden: usize,
    /// The masks of the scroll containers around the element prepainting,
    /// with the axes they scroll along (`x` across, `y` down), innermost last.
    scrolls: Vec<(Bounds<Pixels>, Point<bool>)>,
    /// The innermost role around the element prepainting.
    role: Option<&'static str>,
    texts: Vec<AuditedText>,
    /// The text of the last recorded frame, until taken.
    finished: Option<Vec<AuditedText>>,
}

impl Window {
    /// Argus patch: records the text of the next frame, which renders every
    /// view (as [`Self::refresh`] does), so that none is replayed unrecorded.
    /// [`Self::take_text_audit`] gives it once the frame is drawn.
    pub fn request_text_audit(&mut self) {
        {
            let mut state = self.text_audit.0.borrow_mut();
            state.armed = true;
            state.finished = None;
        }
        self.refresh();
    }

    /// Argus patch: the text the frame [`Self::request_text_audit`] asked for
    /// drew, once that frame is drawn.
    pub fn take_text_audit(&mut self) -> Option<Vec<AuditedText>> {
        self.text_audit.0.borrow_mut().finished.take()
    }

    /// Argus patch: draws a frame with `draw`, recording its text if it was
    /// asked for.
    pub(super) fn with_text_audit(&mut self, draw: impl FnOnce(&mut Self)) {
        let recording = {
            let mut state = self.text_audit.0.borrow_mut();
            let recording = std::mem::take(&mut state.armed);
            state.recording = recording;
            recording
        };
        draw(self);
        if recording {
            let mut state = self.text_audit.0.borrow_mut();
            state.recording = false;
            state.hidden = 0;
            state.scrolls.clear();
            state.role = None;
            let texts = std::mem::take(&mut state.texts);
            state.finished = Some(texts);
        }
    }

    /// Argus patch: whether this frame records the text it draws, for an
    /// element that has work to do before calling [`Self::audit_text`].
    pub fn audits_text(&self) -> bool {
        self.text_audit.0.borrow().recording
    }

    /// Argus patch: records a text an element draws, as it prepaints: the
    /// text it was given, what it shows instead when truncation shortened it,
    /// the box layout gave it, where its lines are painted and how tall a
    /// line is. GPUI's text elements report themselves; an element that lays
    /// out and draws text itself should too, where it reports the text to
    /// assistive technology (`report_a11y_text`). Does nothing unless this
    /// frame records its text (`request_text_audit`), nor for text in a box
    /// that is not painted or is fully transparent, nor for text masked out
    /// but for a sliver of a line's leading, where no glyph reaches.
    pub fn audit_text(
        &self,
        text: &str,
        shown: Option<&str>,
        bounds: Bounds<Pixels>,
        ink: Bounds<Pixels>,
        line_height: Pixels,
    ) {
        let mut state = self.text_audit.0.borrow_mut();
        if !state.recording
            || state.hidden > 0
            || self.element_opacity <= 0.
            || text.trim().is_empty()
        {
            return;
        }
        let mask = self.content_mask().bounds;
        let visible = ink.intersect(&mask);
        if visible.size.width <= Pixels::ZERO || visible.size.height < line_height * 0.15 {
            return;
        }
        let slack = px(1. / self.scale_factor);
        let scrolled = |horizontal: bool, edge: fn(&Bounds<Pixels>) -> Pixels| {
            state.scrolls.iter().any(|(bounds, axes)| {
                let scrolls = if horizontal { axes.x } else { axes.y };
                scrolls && (edge(bounds) - edge(&mask)).abs() <= slack
            })
        };
        let cut = Edges {
            left: ink.left() + slack < mask.left() && !scrolled(true, Bounds::left),
            right: ink.right() > mask.right() + slack && !scrolled(true, Bounds::right),
            top: ink.top() + slack < mask.top() && !scrolled(false, Bounds::top),
            bottom: ink.bottom() > mask.bottom() + slack && !scrolled(false, Bounds::bottom),
        };
        let role = state.role;
        state.texts.push(AuditedText {
            text: SharedString::from(text.to_owned()),
            shown: shown.map(|shown| SharedString::from(shown.to_owned())),
            bounds,
            ink,
            role,
            mask,
            cut,
        });
    }

    /// Argus patch: the text prepainted from now on is what the application
    /// calls `role` (such as a table's cells, which take the width the user
    /// gives their column), for whoever reads the text audit to judge it by.
    /// Gives the role it replaces, for the caller to set again when the
    /// element that set it has prepainted.
    pub fn set_audit_role(&mut self, role: Option<&'static str>) -> Option<&'static str> {
        std::mem::replace(&mut self.text_audit.0.borrow_mut().role, role)
    }

    /// Argus patch: [`Self::with_content_mask`] for the mask of a box that
    /// hides or scrolls what overflows it (`Style::overflow_mask`), telling
    /// the text audit which of its axes scroll.
    pub fn with_overflow_mask<R>(
        &mut self,
        mask: Option<ContentMask<Pixels>>,
        overflow: Point<Overflow>,
        f: impl FnOnce(&mut Self) -> R,
    ) -> R {
        let scroll = point(overflow.x == Overflow::Scroll, overflow.y == Overflow::Scroll);
        self.with_scroll_mask(mask, scroll, f)
    }

    /// Argus patch: [`Self::with_content_mask`] for the mask of a scroll
    /// container, which scrolls across where `scroll.x` is set and down
    /// where `scroll.y` is: the text audit takes text it cuts off along
    /// those axes for text scrolled out of view.
    pub fn with_scroll_mask<R>(
        &mut self,
        mask: Option<ContentMask<Pixels>>,
        scroll: Point<bool>,
        f: impl FnOnce(&mut Self) -> R,
    ) -> R {
        let marked = match &mask {
            Some(mask) if scroll.x || scroll.y => {
                let mut state = self.text_audit.0.borrow_mut();
                if state.recording {
                    state.scrolls.push((mask.bounds, scroll));
                }
                state.recording
            }
            _ => false,
        };
        let result = self.with_content_mask(mask, f);
        if marked {
            self.text_audit.0.borrow_mut().scrolls.pop();
        }
        result
    }

    /// Argus patch: prepaints with `f` what a box holds, which `hidden` says
    /// is not painted (`visibility: hidden`): its text is then neither read
    /// to assistive technology ([`Self::with_a11y_text_hidden`]) nor audited.
    pub fn with_hidden_text<R>(&mut self, hidden: bool, f: impl FnOnce(&mut Self) -> R) -> R {
        if !hidden {
            return f(self);
        }
        let marked = {
            let mut state = self.text_audit.0.borrow_mut();
            if state.recording {
                state.hidden += 1;
            }
            state.recording
        };
        let result = self.with_a11y_text_hidden(true, f);
        if marked {
            self.text_audit.0.borrow_mut().hidden -= 1;
        }
        result
    }
}
