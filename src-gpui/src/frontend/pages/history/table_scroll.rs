//! Horizontal layout and row-column scrolling for the history process table.
use super::*;

/// Height of each virtualized row in the history process table.
pub(super) const ROW: f32 = 28.;
/// Minimum width reserved for the frozen name column.
pub(super) const NAME_MIN_WIDTH: f32 = 200.;
/// Minimum width the name column can yield to on ultra-narrow viewports so the
/// scrollable columns lane still keeps usable space.
const NAME_FLOOR_WIDTH: f32 = 80.;
/// Horizontal padding on each side of the table header and rows.
pub(super) const ROW_PAD_X: f32 = 6.;

/// Horizontal layout of the history process table: either every column fits
/// (the name stretches into the spare room), or the name column stays frozen on
/// the left and the remaining columns scroll horizontally.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct TableHorizontalLayout {
    pub(super) overflows: bool,
    pub(super) name_width: Option<f32>,
}

impl TableHorizontalLayout {
    pub(super) fn solve(table_width: f32, columns_width: f32) -> Self {
        if table_width <= 0. || columns_width <= 0. {
            return Self {
                overflows: false,
                name_width: None,
            };
        }
        let inner = (table_width - ROW_PAD_X * 2. - scrollbar::SIZE).max(0.);
        if inner >= NAME_MIN_WIDTH + columns_width {
            return Self {
                overflows: false,
                name_width: None,
            };
        }
        let name_width = NAME_MIN_WIDTH
            .min((inner * 0.5).floor().max(NAME_FLOOR_WIDTH))
            .min(inner);
        Self {
            overflows: true,
            name_width: Some(name_width),
        }
    }
}

/// Container for the name column in both the header and virtualized rows.
/// Clips overflow so icons and badges never paint over the scrollable columns
/// when the frozen name column shrinks on very narrow viewports.
pub(super) fn name_column_div(name_width: Option<f32>) -> Div {
    div()
        .overflow_hidden()
        .when_some(name_width, |d, w| d.w(px(w)).min_w_0().flex_shrink_0())
        .when(name_width.is_none(), |d| {
            d.flex_1().min_w(px(NAME_MIN_WIDTH))
        })
}

/// The scrollable right-hand columns of a history table row, clipped to the
/// lane's viewport and offset by the table's horizontal scroll handle so every
/// row stays aligned with the header on the same frame.
pub(super) struct ScrolledColumns {
    pub(super) content: AnyElement,
    pub(super) hscroll: ScrollHandle,
    pub(super) columns_width: Pixels,
}

impl Element for ScrolledColumns {
    type RequestLayoutState = ();
    type PrepaintState = Bounds<Pixels>;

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
        let mut style = Style {
            flex_grow: 1.,
            flex_shrink: 1.,
            ..Default::default()
        };
        style.min_size.width = px(0.).into();
        style.size.height = px(ROW).into();
        (window.request_layout(style, None, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let max_scroll = self
            .hscroll
            .max_offset()
            .x
            .max(self.columns_width - bounds.size.width)
            .max(px(0.));
        let offset_x = self.hscroll.offset().x.clamp(-max_scroll, px(0.));
        let mirrored = gpui_kit::gpui::is_right_to_left_interface();
        let origin = if mirrored {
            point(
                bounds.right() - self.columns_width - offset_x,
                bounds.origin.y,
            )
        } else {
            bounds.origin + point(offset_x, px(0.))
        };
        self.content.layout_as_root(
            size(
                AvailableSpace::Definite(self.columns_width),
                AvailableSpace::Definite(bounds.size.height),
            ),
            window,
            cx,
        );
        let mask = Some(ContentMask { bounds });
        window.with_scroll_mask(mask, point(true, false), |window| {
            self.content.prepaint_at(origin, window, cx);
        });
        bounds
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        bounds: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let mask = Some(ContentMask { bounds: *bounds });
        window.with_content_mask(mask, |window| {
            self.content.paint(window, cx);
        });
    }
}
