//! A `div` without interactivity: a style, children and nothing else.
//!
//! A `Div` keeps its interaction state in the element arena and visits it
//! for hitboxes, element state, focus, hover and the inspector. Nothing here
//! listens. Table rows build dozens of such boxes on every frame that touches
//! them (the name cell's padding, icon box, name, image name and marks).
//! `Plain` lays out, prepaints and paints as a `div` of the same style does
//! (`Div`'s three phases without the interactivity), so the boxes, clips and
//! fills are the same to the device pixel. It takes no listeners, no id and
//! no opacity (the window's opacity is GPUI's own to set): a box that needs
//! any of them is a `div`.
use gpui_kit::gpui::{Refineable as _, snap_box_insets};
use gpui_kit::*;

/// What a box reports with its bounds as it prepaints (`Prepainted`).
type Report = Box<dyn FnOnce(Bounds<Pixels>, &mut Window, &mut App)>;

pub(super) struct Plain {
    style: StyleRefinement,
    children: Vec<AnyElement>,
    /// Called with the box's bounds as it prepaints, inside its clip, as a
    /// child that reports where it was laid out would be.
    prepainted: Option<Report>,
}

pub(super) fn plain() -> Plain {
    Plain {
        style: StyleRefinement::default(),
        children: Vec::new(),
        prepainted: None,
    }
}

/// A plain box that reports where it was laid out as it prepaints, inside
/// its clip, as a child that reports its place would.
pub(super) trait Prepainted: Sized {
    fn on_prepainted(self, f: impl FnOnce(Bounds<Pixels>, &mut Window, &mut App) + 'static)
    -> Self;
}

impl Prepainted for Plain {
    fn on_prepainted(
        mut self,
        f: impl FnOnce(Bounds<Pixels>, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.prepainted = Some(Box::new(f));
        self
    }
}

/// Narrow style builder for non-interactive [`Plain`] and [`PlainText`] elements,
/// avoiding GPUI's full `Styled` macro expansion and inspector reflection.
pub(super) trait PlainStyled: Sized {
    fn plain_style(&mut self) -> &mut StyleRefinement;

    fn text_style(&mut self) -> &mut TextStyleRefinement {
        self.plain_style().text_style()
    }

    fn flex(mut self) -> Self {
        self.plain_style().display = Some(Display::Flex);
        self
    }

    fn flex_1(mut self) -> Self {
        self.plain_style().flex_grow = Some(1.);
        self.plain_style().flex_shrink = Some(1.);
        self.plain_style().flex_basis = Some(relative(0.).into());
        self
    }

    fn flex_shrink(mut self, shrink: f32) -> Self {
        self.plain_style().flex_shrink = Some(shrink);
        self
    }

    fn flex_shrink_0(self) -> Self {
        self.flex_shrink(0.)
    }

    fn items_center(mut self) -> Self {
        self.plain_style().align_items = Some(AlignItems::Center);
        self
    }

    fn justify_center(mut self) -> Self {
        self.plain_style().justify_content = Some(JustifyContent::Center);
        self
    }

    fn justify_end(mut self) -> Self {
        self.plain_style().justify_content = Some(JustifyContent::FlexEnd);
        self
    }

    fn relative(mut self) -> Self {
        self.plain_style().position = Some(Position::Relative);
        self
    }

    fn size(mut self, size: impl Into<Length> + Clone) -> Self {
        let s = size.into();
        let style = self.plain_style();
        style.size.width = Some(s);
        style.size.height = Some(s);
        self
    }

    fn size_4(self) -> Self {
        self.size(rems(1.))
    }

    fn size_full(self) -> Self {
        self.size(relative(1.))
    }

    fn w(mut self, width: impl Into<Length>) -> Self {
        self.plain_style().size.width = Some(width.into());
        self
    }

    fn h(mut self, height: impl Into<Length>) -> Self {
        self.plain_style().size.height = Some(height.into());
        self
    }

    fn min_w(mut self, width: impl Into<Length>) -> Self {
        self.plain_style().min_size.width = Some(width.into());
        self
    }

    fn min_w_0(self) -> Self {
        self.min_w(px(0.))
    }

    fn px(mut self, padding: impl Into<DefiniteLength>) -> Self {
        let padding = padding.into();
        self.plain_style().padding.left = Some(padding);
        self.plain_style().padding.right = Some(padding);
        self
    }

    fn pl(mut self, padding: impl Into<DefiniteLength>) -> Self {
        self.plain_style().padding.left = Some(padding.into());
        self
    }

    fn pr(mut self, padding: impl Into<DefiniteLength>) -> Self {
        self.plain_style().padding.right = Some(padding.into());
        self
    }

    fn pb(mut self, padding: impl Into<DefiniteLength>) -> Self {
        self.plain_style().padding.bottom = Some(padding.into());
        self
    }

    fn ml(mut self, margin: impl Into<Length>) -> Self {
        self.plain_style().margin.left = Some(margin.into());
        self
    }

    fn flex_none(mut self) -> Self {
        let style = self.plain_style();
        style.flex_grow = Some(0.);
        style.flex_shrink = Some(0.);
        style.flex_basis = Some(Length::Auto);
        self
    }

    fn items_baseline(mut self) -> Self {
        self.plain_style().align_items = Some(AlignItems::Baseline);
        self
    }

    fn justify_between(mut self) -> Self {
        self.plain_style().justify_content = Some(JustifyContent::SpaceBetween);
        self
    }

    fn text_center(mut self) -> Self {
        self.text_style().text_align = Some(TextAlign::Center);
        self
    }

    /// Out of the flow, its top left corner at `left` and `top` in its
    /// parent's padding box.
    fn absolute_at(mut self, left: impl Into<Length>, top: impl Into<Length>) -> Self {
        let style = self.plain_style();
        style.position = Some(Position::Absolute);
        style.inset.left = Some(left.into());
        style.inset.top = Some(top.into());
        self
    }

    /// Out of the flow, along the top of its parent's padding box.
    fn absolute_top(mut self) -> Self {
        let style = self.plain_style();
        style.position = Some(Position::Absolute);
        style.inset.top = Some(px(0.).into());
        style.inset.left = Some(px(0.).into());
        style.inset.right = Some(px(0.).into());
        self
    }

    fn ml_1(self) -> Self {
        self.ml(rems(0.25))
    }

    fn gap(mut self, gap: impl Into<DefiniteLength>) -> Self {
        let gap = gap.into();
        let style = self.plain_style();
        style.gap.width = Some(gap);
        style.gap.height = Some(gap);
        self
    }

    fn gap_1(self) -> Self {
        self.gap(rems(0.25))
    }

    fn gap_2(self) -> Self {
        self.gap(rems(0.5))
    }

    fn rounded(mut self, radius: impl Into<AbsoluteLength>) -> Self {
        let r = radius.into();
        let style = self.plain_style();
        style.corner_radii.top_left = Some(r);
        style.corner_radii.top_right = Some(r);
        style.corner_radii.bottom_left = Some(r);
        style.corner_radii.bottom_right = Some(r);
        self
    }

    fn rounded_full(self) -> Self {
        self.rounded(px(9999.))
    }

    fn border_1(mut self) -> Self {
        let w = AbsoluteLength::from(px(1.));
        let style = self.plain_style();
        style.border_widths.top = Some(w);
        style.border_widths.right = Some(w);
        style.border_widths.bottom = Some(w);
        style.border_widths.left = Some(w);
        self
    }

    fn border_color(mut self, color: impl Into<Hsla>) -> Self {
        self.plain_style().border_color = Some(color.into());
        self
    }

    fn bg(mut self, fill: impl Into<Fill>) -> Self {
        self.plain_style().background = Some(fill.into());
        self
    }

    fn text_color(mut self, color: impl Into<Hsla>) -> Self {
        self.text_style().color = Some(color.into());
        self
    }

    fn text_size(mut self, size: impl Into<AbsoluteLength>) -> Self {
        self.text_style().font_size = Some(size.into());
        self
    }

    fn line_height(mut self, height: impl Into<DefiniteLength>) -> Self {
        self.text_style().line_height = Some(height.into());
        self
    }

    fn font_weight(mut self, weight: FontWeight) -> Self {
        self.text_style().font_weight = Some(weight);
        self
    }

    fn overflow_hidden(mut self) -> Self {
        let style = self.plain_style();
        style.overflow.x = Some(Overflow::Hidden);
        style.overflow.y = Some(Overflow::Hidden);
        self
    }

    fn whitespace_nowrap(mut self) -> Self {
        self.text_style().white_space = Some(WhiteSpace::Nowrap);
        self
    }

    fn truncate(mut self) -> Self {
        self.text_style().text_overflow =
            Some(TextOverflow::Truncate(SharedString::new_static("…")));
        self.overflow_hidden().whitespace_nowrap()
    }
}

impl PlainStyled for Plain {
    fn plain_style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl ParentElement for Plain {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl Element for Plain {
    type RequestLayoutState = Style;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.refine(&self.style);
        debug_assert!(style.opacity.is_none(), "a plain box takes no opacity");
        let layout_id = window.with_text_style(style.text_style().cloned(), |window| {
            if self.children.len() <= 8 {
                let mut inline = [None; 8];
                for (slot, child) in inline.iter_mut().zip(self.children.iter_mut()) {
                    *slot = Some(child.request_layout(window, cx));
                }
                window.request_layout(
                    style.clone(),
                    inline[..self.children.len()].iter().filter_map(|&id| id),
                    cx,
                )
            } else {
                let children = self
                    .children
                    .iter_mut()
                    .map(|child| child.request_layout(window, cx))
                    .collect::<Vec<_>>();
                window.request_layout(style.clone(), children, cx)
            }
        });
        (layout_id, style)
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        style: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) {
        window.with_text_style(style.text_style().cloned(), |window| {
            let mask = style.overflow_mask(bounds, window.rem_size());
            window.with_overflow_mask(mask, style.overflow, |window| {
                if let Some(prepainted) = self.prepainted.take() {
                    let padding_box = snap_box_insets(
                        bounds,
                        style.border_widths.to_pixels(window.rem_size()),
                        window.scale_factor(),
                    );
                    prepainted(padding_box, window, cx);
                }
                if style.display == Display::None {
                    return;
                }
                // As `div` does: text that is not painted is neither reported
                // to assistive technology nor audited.
                window.with_hidden_text(style.visibility == Visibility::Hidden, |window| {
                    for child in &mut self.children {
                        child.prepaint(window, cx);
                    }
                })
            })
        })
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        style: &mut Self::RequestLayoutState,
        _: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        if style.visibility == Visibility::Hidden {
            return;
        }
        style.paint(bounds, window, cx, |window, cx| {
            window.with_text_style(style.text_style().cloned(), |window| {
                window.with_content_mask(style.overflow_mask(bounds, window.rem_size()), |window| {
                    if style.display == Display::None {
                        return;
                    }
                    for child in &mut self.children {
                        child.paint(window, cx);
                    }
                })
            })
        });
    }
}

/// A plain box holding one line of text and nothing else, as one node: what
/// a `div` (or a [`Plain`]) without padding or border lays out, clips and
/// paints around a string child. The text is laid out in the box's content,
/// which a box without padding or border shares with it, and the box takes
/// the text's size where its style gives it none. The text measures, wraps
/// and truncates as GPUI's `TextLayout` does.
pub(super) struct PlainText {
    style: StyleRefinement,
    text: SharedString,
    prepainted: Option<Report>,
}

pub(super) fn plain_text(text: impl Into<SharedString>) -> PlainText {
    PlainText {
        style: StyleRefinement::default(),
        text: text.into(),
        prepainted: None,
    }
}

impl Prepainted for PlainText {
    fn on_prepainted(
        mut self,
        f: impl FnOnce(Bounds<Pixels>, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.prepainted = Some(Box::new(f));
        self
    }
}

impl PlainStyled for PlainText {
    fn plain_style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

pub(super) struct PlainTextLayout {
    style: Style,
    text_layout: TextLayout,
}

impl Element for PlainText {
    type RequestLayoutState = PlainTextLayout;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.refine(&self.style);
        debug_assert!(style.opacity.is_none(), "a plain box takes no opacity");
        debug_assert!(
            style.padding == Edges::default() && style.border_widths == Edges::default(),
            "plain text shares its box with the text: no padding or border"
        );
        let text_layout = TextLayout::default();
        let layout_id = window.with_text_style(style.text_style().cloned(), |window| {
            text_layout.layout_with_style(style.clone(), self.text.clone(), None, window, cx)
        });
        (layout_id, PlainTextLayout { style, text_layout })
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let style = &layout.style;
        if style.display != Display::None {
            layout.text_layout.prepaint_measured(bounds, window);
        }
        // A text element reports its text to assistive technology and to a
        // text audit as it prepaints (`Window::report_a11y_text`,
        // `TextLayout::audit`), unless it is not painted.
        if style.visibility != Visibility::Hidden && style.display != Display::None {
            window.report_a11y_text(&self.text, bounds);
            layout.text_layout.audit(&self.text, window);
        }
        if let Some(prepainted) = self.prepainted.take() {
            window.with_text_style(style.text_style().cloned(), |window| {
                window.with_content_mask(style.overflow_mask(bounds, window.rem_size()), |window| {
                    prepainted(bounds, window, cx);
                })
            });
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout: &mut Self::RequestLayoutState,
        _: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let style = &layout.style;
        if style.visibility == Visibility::Hidden {
            return;
        }
        style.paint(bounds, window, cx, |window, cx| {
            let text_align = style.text_style().and_then(|t| t.text_align);
            let override_align = text_align.map(|text_align| TextStyleRefinement {
                text_align: Some(text_align),
                ..Default::default()
            });
            window.with_text_style(override_align, |window| {
                window.with_content_mask(style.overflow_mask(bounds, window.rem_size()), |window| {
                    if style.display != Display::None {
                        let _ = layout.text_layout.paint_foreground(window, cx);
                    }
                })
            })
        });
    }
}
