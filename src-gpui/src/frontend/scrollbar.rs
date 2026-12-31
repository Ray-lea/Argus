//! Shared scrollbars: a 10 px transparent track and a 4 px rounded thumb.
//! Hover and dragging widen the thumb; scrolling uses the view's scroll handle.
use super::*;
use gpui_kit::Axis;

/// Scrollbar gutter thickness in logical pixels.
pub(in crate::frontend) const SIZE: f32 = 10.;
/// The shortest thumb: Blink gives an auto-sized custom thumb the platform
/// scrollbar's thickness, 17 px on Windows.
const MIN_THUMB: f32 = 17.;
/// Chromium's page step, as a share of the visible length (`kFractionToStepWhenPaging`).
const PAGE: f32 = 0.875;
/// A held track press repeats after this, then at the repeat interval (Blink's
/// autoscroll timer, which a held spin button uses too).
pub(in crate::frontend) const REPEAT_DELAY: Duration = Duration::from_millis(250);
pub(in crate::frontend) const REPEAT_INTERVAL: Duration = Duration::from_millis(50);

thread_local! {
    static TRACE: Cell<Option<(Instant, Duration)>> = const { Cell::new(None) };
}

/// Test runs: every scrollbar prints its offset and thumb on each frame for `ms`.
pub(in crate::frontend) fn trace(ms: u64) {
    TRACE.set(Some((Instant::now(), Duration::from_millis(ms))));
}

/// Milliseconds into a running trace.
pub(in crate::frontend) fn trace_ms() -> Option<f64> {
    let (start, length) = TRACE.get()?;
    let elapsed = start.elapsed();
    (elapsed < length).then_some(elapsed.as_secs_f64() * 1000.)
}

/// What the pointer is doing with a scrollbar, kept across frames.
#[derive(Default)]
struct BarState {
    hovered: bool,
    /// While the thumb is held: where in the thumb it was taken.
    grab: Option<Pixels>,
    /// Original offset of a direct touch drag, restored on cancellation.
    touch_start: Option<Point<Pixels>>,
    /// While the track is held: the pointer, and the repeating page steps.
    press: Option<(Point<Pixels>, Task<()>)>,
}

/// The bar's geometry this frame.
#[derive(Clone, Copy)]
struct Geometry {
    axis: Axis,
    track: Bounds<Pixels>,
    thumb: Bounds<Pixels>,
    visible: Pixels,
    max: Pixels,
    /// A horizontal bar in a right-to-left interface: its content scrolls
    /// from the right, and so does its thumb. Positions along it are
    /// measured from its right edge, as the mirror image of a left-to-right
    /// bar.
    reversed: bool,
}

impl Geometry {
    fn along(&self, point: Point<Pixels>) -> Pixels {
        match self.axis {
            Axis::Vertical => point.y,
            Axis::Horizontal if self.reversed => self.track.left() + self.track.right() - point.x,
            Axis::Horizontal => point.x,
        }
    }

    fn start(&self, bounds: Bounds<Pixels>) -> Pixels {
        match self.axis {
            Axis::Horizontal if self.reversed => self.along(point(bounds.right(), bounds.top())),
            _ => self.along(bounds.origin),
        }
    }

    fn length(&self, bounds: Bounds<Pixels>) -> Pixels {
        match self.axis {
            Axis::Vertical => bounds.size.height,
            Axis::Horizontal => bounds.size.width,
        }
    }

    /// The scroll offset (positive, along the axis) that puts the thumb's start at `start`.
    fn offset_for_thumb(&self, start: Pixels) -> Pixels {
        let travel = self.length(self.track) - self.length(self.thumb);
        if travel <= px(0.) {
            return px(0.);
        }
        ((start - self.start(self.track)) / travel * self.max).clamp(px(0.), self.max)
    }
}

/// A scrollbar over the scroller that `handle` tracks.
pub(in crate::frontend) struct Scrollbar {
    id: ElementId,
    handle: ScrollHandle,
    axis: Axis,
    /// Margin inset at the track's start and end.
    margin: (Pixels, Pixels),
    /// The scroller's border, which the bar sits inside.
    border: Pixels,
    /// The view that paints the scrolled element, when another view paints the bar.
    view: Option<EntityId>,
    /// Tables can scroll a header or a wide list inside a stationary frame.
    /// Keep the track on the frame's edge across the scrolling axis.
    frame_edge: bool,
    /// The scroller's stretch past an end, left out of its bounds.
    stretch: Option<bounce::Stretch>,
    /// Another length and content than the scroller's (`shorter`).
    shorter: Option<Shorter>,
    dark: bool,
}

/// A horizontal scroller that ends `by` sooner than the one tracked, around
/// `content` as wide as this.
#[derive(Clone, Copy)]
struct Shorter {
    by: Pixels,
    content: Pixels,
}

/// A vertical scrollbar for the scroller tracked by `handle`.
pub(in crate::frontend) fn scrollbar(
    id: impl Into<ElementId>,
    handle: &ScrollHandle,
    dark: bool,
) -> Scrollbar {
    Scrollbar {
        id: id.into(),
        handle: handle.clone(),
        axis: Axis::Vertical,
        margin: (px(0.), px(0.)),
        border: px(0.),
        view: None,
        frame_edge: false,
        stretch: None,
        shorter: None,
        dark,
    }
}

impl Scrollbar {
    pub fn horizontal(mut self) -> Self {
        self.axis = Axis::Horizontal;
        self
    }

    /// Tells a bar from another of the same scroller, drawn along with it.
    pub fn named(mut self, id: &'static str) -> Self {
        self.id = id.into();
        self
    }

    /// Track margin at both ends of the scrollbar.
    pub fn track_margin(mut self, margin: f32) -> Self {
        self.margin = (px(margin), px(margin));
        self
    }

    /// The scroller's border width, which the gutter sits inside.
    pub fn border(mut self, width: f32) -> Self {
        self.border = px(width);
        self
    }

    /// Use the enclosing frame for placement, the scroller for length and travel.
    pub fn at_frame_edge(mut self) -> Self {
        self.frame_edge = true;
        self
    }

    /// The view to redraw when the bar scrolls, if not the one painting the bar.
    pub fn view(mut self, view: EntityId) -> Self {
        self.view = Some(view);
        self
    }

    /// A scroller that stretches past its ends (`bounce`): the stretch moves
    /// the scroller's bounds with its content, and the bar stays.
    pub fn stretch(mut self, stretch: bounce::Stretch) -> Self {
        self.stretch = Some(stretch);
        self
    }

    /// The bar the scroller would have if it ended `by` sooner, around
    /// `content` as wide as this: how it was before it grew, or will be.
    pub fn shorter(mut self, by: Pixels, content: Pixels) -> Self {
        self.shorter = Some(Shorter { by, content });
        self
    }

    /// Where the scroller is, without its stretch.
    fn viewport(&self) -> Bounds<Pixels> {
        let viewport = self.handle.bounds();
        match (&self.stretch, self.axis) {
            (Some(stretch), Axis::Vertical) => stretch.unstretched(viewport),
            _ => match self.shorter {
                Some(shorter) => {
                    shorter.viewport(viewport, gpui_kit::gpui::is_right_to_left_interface())
                }
                None => viewport,
            },
        }
    }

    /// How far the scroller scrolls.
    fn max_offset(&self) -> Point<Pixels> {
        let mut max = self.handle.max_offset();
        if let Some(shorter) = self.shorter {
            max.x = (shorter.content - self.viewport().size.width).max(px(0.));
        }
        max
    }

    fn track(
        &self,
        viewport: Bounds<Pixels>,
        frame: Bounds<Pixels>,
        right_to_left: bool,
    ) -> Bounds<Pixels> {
        let edge = if self.frame_edge { frame } else { viewport };
        let span = |length: Pixels| length - self.border * 2. - self.margin.0 - self.margin.1;
        match self.axis {
            Axis::Vertical => Bounds::new(
                point(
                    if right_to_left {
                        edge.left() + self.border
                    } else {
                        edge.right() - self.border - px(SIZE)
                    },
                    viewport.top() + self.border + self.margin.0,
                ),
                size(px(SIZE), span(viewport.size.height)),
            ),
            Axis::Horizontal => Bounds::new(
                point(
                    viewport.left() + self.border + self.margin.0,
                    edge.bottom() - self.border - px(SIZE),
                ),
                size(span(viewport.size.width), px(SIZE)),
            ),
        }
    }

    fn geometry(&self, frame: Bounds<Pixels>) -> Option<Geometry> {
        let viewport = self.viewport();
        let max = self.max_offset();
        let offset = self.handle.offset();
        let border = self.border;
        let (length, max, offset) = match self.axis {
            Axis::Vertical => (viewport.size.height, max.y, -offset.y),
            Axis::Horizontal => (viewport.size.width, max.x, -offset.x),
        };
        // Chromium shows no bar for an overflow under half a pixel either.
        if max < px(0.5) || length <= px(0.) {
            return None;
        }
        let visible = length - border * 2.;
        // A right-to-left interface keeps its vertical bars on the left, where
        // the mirrored layout leaves their room.
        let right_to_left = gpui_kit::gpui::is_right_to_left_interface();
        let track = self.track(viewport, frame, right_to_left);
        let track_length = f32::from(match self.axis {
            Axis::Vertical => track.size.height,
            Axis::Horizontal => track.size.width,
        })
        .floor();
        if track_length <= 0. {
            return None;
        }
        // Blink: the thumb's share of the track is the visible share of the
        // content, rounded; its position is truncated, but never 0 once scrolled.
        let total = f32::from(visible + max);
        let thumb_length = (f32::from(visible) / total * track_length)
            .round()
            .max(MIN_THUMB)
            .min(track_length);
        let position = (f32::from(offset.clamp(px(0.), max)) * (track_length - thumb_length)
            / f32::from(max))
        .max(0.);
        let position = if position > 0. && position < 1. {
            1.
        } else {
            position.trunc()
        };
        let thumb = match self.axis {
            Axis::Vertical => Bounds::new(
                point(track.left(), track.top() + px(position)),
                size(px(SIZE), px(thumb_length)),
            ),
            Axis::Horizontal => Bounds::new(
                point(
                    if right_to_left {
                        track.right() - px(position) - px(thumb_length)
                    } else {
                        track.left() + px(position)
                    },
                    track.top(),
                ),
                size(px(thumb_length), px(SIZE)),
            ),
        };
        Some(Geometry {
            axis: self.axis,
            track,
            thumb,
            visible,
            max,
            reversed: right_to_left && matches!(self.axis, Axis::Horizontal),
        })
    }
}

pub(in crate::frontend) struct ScrollbarPrepaint {
    geometry: Geometry,
    hitbox: Hitbox,
    state: Rc<RefCell<BarState>>,
}

impl Shorter {
    /// The bounds of the scroller itself, from the longer one's.
    fn viewport(&self, longer: Bounds<Pixels>, right_to_left: bool) -> Bounds<Pixels> {
        let mut viewport = longer;
        viewport.size.width = (longer.size.width - self.by).max(px(0.));
        if right_to_left {
            viewport.origin.x = longer.right() - viewport.size.width;
        }
        viewport
    }
}

impl Element for Scrollbar {
    type RequestLayoutState = ();
    type PrepaintState = Option<ScrollbarPrepaint>;

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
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
        // No room taken, so the scrolled content's size is the content's own.
        let mut style = Style {
            position: Position::Absolute,
            ..Default::default()
        };
        style.inset.top = px(0.).into();
        style.inset.left = px(0.).into();
        if self.frame_edge {
            style.inset.right = px(0.).into();
            style.inset.bottom = px(0.).into();
        } else {
            style.size.width = px(0.).into();
            style.size.height = px(0.).into();
        }
        (window.request_layout(style, None, cx), ())
    }

    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        window: &mut Window,
        _: &mut App,
    ) -> Self::PrepaintState {
        let state = window.with_element_state(id?, |state: Option<Rc<RefCell<BarState>>>, _| {
            let state = state.unwrap_or_default();
            (state.clone(), state)
        });
        let geometry = self.geometry(bounds);
        if let Some(ms) = trace_ms() {
            println!(
                "{}",
                json!({"event":"scroll","id":self.id.to_string(),"ms":ms,
                "offset":f32::from(-self.handle.offset().y),"max":f32::from(self.handle.max_offset().y),
                "view":f32::from(self.handle.bounds().size.height),
                "maxX":f32::from(self.handle.max_offset().x),"viewW":f32::from(self.handle.bounds().size.width),
                "offsetX":f32::from(-self.handle.offset().x),
                "thumb":geometry.map(|g| [f32::from(g.thumb.left()), f32::from(g.thumb.top()), f32::from(g.thumb.size.width), f32::from(g.thumb.size.height)])})
            );
        }
        // A bar drawn by another view than its scroller's follows a glide on
        // its own: an isolated glide (`ScrollHandle::isolate_glides`) draws
        // only the cached view around the scroller, and the view drawing the
        // bar would replay. While the glide runs, the bar asks for that view's
        // next frame. The glide steps in the scroller's prepaint, before this
        // one (the bar comes after the list), so each frame shows its step.
        if self
            .view
            .is_some_and(|scroller| scroller != window.current_view())
            && self.handle.gliding()
        {
            window.request_isolated_animation_frame();
        }
        let Some(geometry) = geometry else {
            // Nothing to scroll: a held thumb or track lets go.
            *state.borrow_mut() = BarState::default();
            return None;
        };
        // Over the bar the content gets no hover or clicks, but the wheel still scrolls it.
        let hitbox = window.insert_hitbox(geometry.track, HitboxBehavior::BlockMouseExceptScroll);
        Some(ScrollbarPrepaint {
            geometry,
            hitbox,
            state,
        })
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        _: &mut App,
    ) {
        let Some(ScrollbarPrepaint {
            geometry,
            hitbox,
            state,
        }) = prepaint.take()
        else {
            return;
        };
        let active = {
            let state = state.borrow();
            state.hovered || state.grab.is_some()
        };
        // Inset 3 px from the gutter (2 px when active) and round the thumb
        // as a pill capped at half the narrower side (up to 10 px radius).
        let inset = px(if active { 2. } else { 3. });
        let thumb = geometry.thumb;
        let outer = (thumb.size.width.min(thumb.size.height) / 2.).min(px(10.));
        let fill = Bounds::new(
            thumb.origin + point(inset, inset),
            size(
                thumb.size.width - inset * 2.,
                thumb.size.height - inset * 2.,
            ),
        );
        let color = thumb_color(self.dark, active);
        if fill.size.width > px(0.) && fill.size.height > px(0.) {
            window
                .paint_quad(gpui_kit::fill(fill, color).corner_radii((outer - inset).max(px(0.))));
        }
        window.set_cursor_style(CursorStyle::Arrow, &hitbox);

        let painter = window.current_view();
        let scroller = self.view.unwrap_or(painter);
        let notify = move |cx: &mut App| {
            cx.notify(painter);
            if scroller != painter {
                cx.notify(scroller);
            }
        };
        let handle = self.handle.clone();
        let axis = geometry.axis;
        let set_along = move |handle: &ScrollHandle, value: Pixels| {
            let mut offset = handle.offset();
            match axis {
                Axis::Vertical => offset.y = -value,
                Axis::Horizontal => offset.x = -value,
            }
            handle.set_offset(offset);
        };

        window.on_mouse_event({
            let state = state.clone();
            let hitbox = hitbox.clone();
            let handle = handle.clone();
            move |event: &TouchDragEvent, phase, window, cx| {
                if phase != DispatchPhase::Bubble {
                    return;
                }
                let mut bar = state.borrow_mut();
                match event.phase {
                    TouchPhase::Started => {
                        if !hitbox.is_hovered(window)
                            || !geometry.thumb.contains(&event.start_position)
                        {
                            return;
                        }
                        bar.touch_start = Some(handle.offset());
                        bar.grab = Some(
                            geometry.along(event.start_position) - geometry.start(geometry.thumb),
                        );
                        bar.press = None;
                        window.prevent_default();
                    }
                    TouchPhase::Moved | TouchPhase::Ended if bar.touch_start.is_some() => {
                        let start = geometry.along(event.position) - bar.grab.unwrap_or_default();
                        set_along(&handle, geometry.offset_for_thumb(start));
                        if event.phase == TouchPhase::Ended {
                            bar.touch_start = None;
                            bar.grab = None;
                        }
                    }
                    TouchPhase::Cancelled if bar.touch_start.is_some() => {
                        handle.set_offset(bar.touch_start.take().unwrap());
                        bar.grab = None;
                    }
                    _ => return,
                }
                bar.hovered = false;
                notify(cx);
                cx.stop_propagation();
            }
        });

        window.on_mouse_event({
            let state = state.clone();
            let hitbox = hitbox.clone();
            let handle = handle.clone();
            move |event: &MouseMoveEvent, phase, window, cx| {
                if phase != DispatchPhase::Bubble {
                    return;
                }
                let mut state = state.borrow_mut();
                if state.touch_start.is_some() {
                    return;
                }
                if let Some(grab) = state.grab {
                    if event.pressed_button == Some(MouseButton::Left) {
                        let start = geometry.along(event.position) - grab;
                        set_along(&handle, geometry.offset_for_thumb(start));
                        notify(cx);
                        return;
                    }
                    state.grab = None;
                    notify(cx);
                }
                if let Some((pointer, _)) = state.press.as_mut() {
                    *pointer = event.position;
                }
                let hovered = hitbox.is_hovered(window) && geometry.thumb.contains(&event.position);
                if hovered != state.hovered {
                    state.hovered = hovered;
                    notify(cx);
                }
            }
        });

        window.on_mouse_event({
            let state = state.clone();
            let hitbox = hitbox.clone();
            let handle = handle.clone();
            move |event: &MouseDownEvent, phase, window, cx| {
                if phase != DispatchPhase::Bubble || !hitbox.is_hovered(window) {
                    return;
                }
                cx.stop_propagation();
                if event.button != MouseButton::Left {
                    return;
                }
                let mut bar = state.borrow_mut();
                if geometry.thumb.contains(&event.position) {
                    bar.grab =
                        Some(geometry.along(event.position) - geometry.start(geometry.thumb));
                    bar.hovered = true;
                    notify(cx);
                    return;
                }
                // A track press pages toward the pointer, then repeats while held
                // until the thumb reaches it.
                page_toward(&handle, geometry, event.position);
                notify(cx);
                let repeat = {
                    let state = state.clone();
                    let handle = handle.clone();
                    window.spawn(cx, async move |cx| {
                        cx.background_executor().timer(REPEAT_DELAY).await;
                        loop {
                            let pointer = state.borrow().press.as_ref().map(|(p, _)| *p);
                            let Some(pointer) = pointer else {
                                break;
                            };
                            let moved = cx
                                .update(|_, cx| {
                                    let moved = page_toward(&handle, geometry, pointer);
                                    if moved {
                                        notify(cx);
                                    }
                                    moved
                                })
                                .unwrap_or(false);
                            if !moved {
                                break;
                            }
                            cx.background_executor().timer(REPEAT_INTERVAL).await;
                        }
                    })
                };
                bar.press = Some((event.position, repeat));
            }
        });

        window.on_mouse_event({
            let state = state.clone();
            move |event: &MouseUpEvent, phase, window, cx| {
                if phase != DispatchPhase::Bubble || event.button != MouseButton::Left {
                    return;
                }
                let mut state = state.borrow_mut();
                if state.grab.is_none() && state.press.is_none() {
                    return;
                }
                state.grab = None;
                state.press = None;
                state.hovered =
                    hitbox.is_hovered(window) && geometry.thumb.contains(&event.position);
                notify(cx);
            }
        });
    }
}

/// Pages toward `pointer` from where the offset is heading, unless the thumb
/// will already be under it. Returns whether it moved.
fn page_toward(handle: &ScrollHandle, geometry: Geometry, pointer: Point<Pixels>) -> bool {
    let target = handle.wheel_target();
    let target_along = match geometry.axis {
        Axis::Vertical => -target.y,
        Axis::Horizontal => -target.x,
    };
    // Where the thumb will be once the running page step lands.
    let travel = geometry.length(geometry.track) - geometry.length(geometry.thumb);
    let start = geometry.start(geometry.track)
        + if geometry.max > px(0.) {
            travel * (target_along / geometry.max).clamp(0., 1.)
        } else {
            px(0.)
        };
    let end = start + geometry.length(geometry.thumb);
    let at = geometry.along(pointer);
    let step = geometry.visible * PAGE;
    let next = if at < start {
        target_along - step
    } else if at >= end {
        target_along + step
    } else {
        return false;
    };
    let to = match geometry.axis {
        Axis::Vertical => point(target.x, -next),
        Axis::Horizontal => point(-next, target.y),
    };
    handle.glide_to(to)
}

fn thumb_color(dark: bool, active: bool) -> Hsla {
    thread_local! {
        static COLORS: RefCell<HashMap<(bool, bool), Hsla>> = RefCell::new(HashMap::new());
    }
    COLORS.with_borrow_mut(|colors| {
        *colors.entry((dark, active)).or_insert_with(|| {
            theme::token(
                if active {
                    "scroll-thumb-hover"
                } else {
                    "scroll-thumb"
                },
                dark,
            )
        })
    })
}

/// Has `area`, scrolled along `axis` by `handle`, scroll to the control inside
/// it that Tab or an arrow key has just given the keyboard, as the library's
/// own scroll areas do.
pub(in crate::frontend) fn follows_focus<E: InteractiveElement>(
    area: E,
    handle: &ScrollHandle,
    axis: Axis,
) -> E {
    let handle = Rc::new(FromLeft(handle.clone()));
    gpui_kit::base::Scrollbar::bind_scroll_parent(area, handle, axis.into())
}

/// A scroll handle whose offset the library reads and sets from the left edge.
/// That of a mirrored area counts from its right edge, where a right-to-left
/// interface starts (`ScrollHandle::is_mirrored`).
struct FromLeft(ScrollHandle);

impl FromLeft {
    /// The one offset from the other, either way.
    fn turned(&self, offset: Point<Pixels>) -> Point<Pixels> {
        if self.0.is_mirrored() {
            point(-offset.x - self.0.max_offset().x, offset.y)
        } else {
            offset
        }
    }
}

impl gpui_kit::base::ScrollbarHandle for FromLeft {
    fn viewport_bounds(&self) -> Bounds<Pixels> {
        self.0.bounds()
    }
    fn offset(&self) -> Point<Pixels> {
        self.turned(self.0.offset())
    }
    fn set_offset(&self, offset: Point<Pixels>) {
        self.0.set_offset(self.turned(offset));
    }
    fn content_size(&self) -> Size<Pixels> {
        (self.0.max_offset() + self.0.bounds().size.into()).into()
    }
}

/// A scroll handle that lives as long as the program, for a scroller with a
/// fixed name whose builder has no window state to keep one in.
pub(in crate::frontend) fn keyed_handle(name: &str) -> ScrollHandle {
    thread_local! {
        static HANDLES: RefCell<HashMap<String, ScrollHandle>> = RefCell::new(HashMap::new());
    }
    HANDLES.with_borrow_mut(|handles| handles.entry(name.to_owned()).or_default().clone())
}

/// A scroll handle for a scroller that starts at the top again whenever
/// `generation` changes (another dialog, another step).
pub(in crate::frontend) fn fresh_handle(name: &'static str, generation: u64) -> ScrollHandle {
    thread_local! {
        static FRESH: RefCell<HashMap<&'static str, (u64, ScrollHandle)>> = RefCell::new(HashMap::new());
    }
    FRESH.with_borrow_mut(|handles| {
        let entry = handles
            .entry(name)
            .or_insert_with(|| (generation, ScrollHandle::new()));
        if entry.0 != generation {
            *entry = (generation, ScrollHandle::new());
        }
        entry.1.clone()
    })
}

/// The table frame reserves `SIZE` below the rows, even when filtering has
/// removed the list. The header's handle still describes the scrollable columns.
pub(in crate::frontend) fn table_columns(
    columns: &ScrollHandle,
    dark: bool,
    view: EntityId,
) -> Scrollbar {
    scrollbar("table-columns-scrollbar", columns, dark)
        .horizontal()
        .at_frame_edge()
        .view(view)
}

/// Wheel notches over a scroller whose own wheel handling jumps (the tables'
/// virtual lists) glide instead, as everywhere else. Paint it before the
/// scroller: it takes the notch in the capture phase. `view` paints the scroller.
/// Omit the vertical handle when the rows are absent or handle their own wheel.
pub(in crate::frontend) fn wheel_glide<'a>(
    vertical: impl Into<Option<&'a ScrollHandle>>,
    horizontal: &ScrollHandle,
    view: EntityId,
) -> impl IntoElement {
    let vertical = vertical.into().cloned();
    let horizontal = horizontal.clone();
    canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |_, hitbox, window, _| {
            window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
                if phase != DispatchPhase::Capture
                    || event.touch_phase != TouchPhase::Moved
                    || !hitbox.should_handle_scroll(window)
                {
                    return;
                }
                // A wheel set to scroll one screen at a time sends pages.
                let ScrollDelta::Lines(lines) = event.delta else {
                    return;
                };
                let pages = event.page_delta();
                let amount = pages.unwrap_or(lines);
                let (axis, amount) = wheel_axis(amount, event.modifiers.shift);
                // The frame's hitbox includes the header, empty body and bottom
                // rail. A list that was filtered away retains its old bounds.
                let handle = if axis == Axis::Horizontal {
                    &horizontal
                } else if let Some(rows) = &vertical
                    && rows.bounds().contains(&event.position)
                {
                    rows
                } else {
                    return;
                };
                if amount.x == 0. && amount.y == 0. {
                    return;
                }
                let moved = if pages.is_some() {
                    handle.scroll_by_pages(amount, window.scale_factor())
                } else {
                    handle.scroll_by_lines(amount)
                };
                if moved {
                    cx.notify(view);
                    cx.stop_propagation();
                } else if handle.wheel_target() != handle.offset() {
                    // A notch past the edge while the glide is still on its way
                    // there belongs to the glide. Left to the table, its own
                    // wheel handling would jump by its line step and end the
                    // glide, short of the edge when that was farther away.
                    cx.stop_propagation();
                }
            });
        },
    )
    .absolute()
    .inset_0()
}

/// The axis a notch of `amount` (lines or pages) scrolls along, and the amount on it.
fn wheel_axis(amount: Point<f32>, shift: bool) -> (Axis, Point<f32>) {
    // Windows already maps Shift+wheel to x. Synthetic and other platform events
    // can retain y, so only map it when x is empty.
    if shift && amount.x == 0. {
        (Axis::Horizontal, point(amount.y, 0.))
    } else if amount.x.abs() > amount.y.abs() {
        (Axis::Horizontal, point(amount.x, 0.))
    } else {
        (Axis::Vertical, point(0., amount.y))
    }
}

/// Gives the component library's own scrollbars (dialog bodies, popup lists)
/// the same look: always shown while the content overflows, the 4 px thumb in a
/// 10 px track that widens to 6 px at once under the pointer. Call after each
/// theme change, which rebuilds the library theme.
pub(in crate::frontend) fn style_library(dark: bool, cx: &mut App) {
    use gpui_kit::base::{ScrollbarMode, ScrollbarMotion, ScrollbarStyles, ScrollbarTheme};
    let normal = thumb_color(dark, false);
    let active = thumb_color(dark, true);
    let none = gpui_kit::transparent_black();
    gpui_kit::base::Theme::global_mut(cx).scrollbar = ScrollbarTheme::new()
        .with_mode(ScrollbarMode::Always)
        .with_motion(
            ScrollbarMotion::default()
                .with_enter(Duration::ZERO)
                .with_exit(Duration::ZERO)
                .with_expand(Duration::ZERO),
        )
        .with_styles(
            ScrollbarStyles::default()
                .track(|t| t.bg(none).border_color(none).width(px(SIZE)))
                .track_hover(|t| t.bg(none).border_color(none).width(px(SIZE)))
                .track_active(|t| t.bg(none).border_color(none).width(px(SIZE)))
                .thumb(|t| {
                    t.bg(normal)
                        .width(px(4.))
                        .inset(px(3.))
                        .radius(px(2.))
                        .min_length(px(MIN_THUMB))
                })
                .thumb_hover(|t| {
                    t.bg(active)
                        .width(px(6.))
                        .inset(px(2.))
                        .radius(px(3.))
                        .min_length(px(MIN_THUMB))
                })
                .thumb_active(|t| {
                    t.bg(active)
                        .width(px(6.))
                        .inset(px(2.))
                        .radius(px(3.))
                        .min_length(px(MIN_THUMB))
                }),
        );
}

#[cfg(test)]
mod wheel_tests {
    use super::{
        Axis, Bounds, ScrollHandle, point, px, scrollbar, size, table_columns, wheel_axis,
    };

    #[test]
    fn an_empty_table_keeps_the_header_rail_at_the_resized_frame_bottom() {
        let bar = table_columns(&ScrollHandle::new(), false, 1u64.into());
        let header = Bounds::new(point(px(210.), px(80.)), size(px(420.), px(38.)));
        for height in [320., 540., 210.] {
            let frame = Bounds::new(point(px(10.), px(80.)), size(px(620.), px(height)));
            let track = bar.track(header, frame, false);
            assert_eq!(track.bottom(), frame.bottom());
            assert_eq!(track.top(), frame.bottom() - px(10.));
            assert_eq!(track.left(), header.left());
            assert_eq!(track.right(), header.right());
        }
    }

    #[test]
    fn a_wide_list_scrolls_past_a_fixed_vertical_track_above_the_rail() {
        let bar = scrollbar("rows", &ScrollHandle::new(), false).at_frame_edge();
        let frame = Bounds::new(point(px(20.), px(40.)), size(px(600.), px(320.)));
        for x in [20., -100., -290.] {
            let list = Bounds::new(point(px(x), px(70.)), size(px(900.), px(280.)));
            let track = bar.track(list, frame, false);
            assert_eq!(track.top(), list.top());
            assert_eq!(track.bottom(), frame.bottom() - px(10.));
            assert_eq!(track.right(), frame.right());
            assert_eq!(bar.track(list, frame, true).left(), frame.left());
        }
    }

    #[test]
    fn ordinary_tracks_stay_inside_their_scroller() {
        let bar = scrollbar("content", &ScrollHandle::new(), false)
            .border(1.)
            .track_margin(3.);
        let viewport = Bounds::new(point(px(40.), px(50.)), size(px(200.), px(100.)));
        assert_eq!(
            bar.track(viewport, Bounds::default(), false),
            Bounds::new(point(px(229.), px(54.)), size(px(10.), px(92.)))
        );
        assert_eq!(
            bar.horizontal().track(viewport, Bounds::default(), true),
            Bounds::new(point(px(44.), px(139.)), size(px(192.), px(10.)))
        );
    }

    #[test]
    fn horizontal_wheels_and_shift_wheels_keep_their_direction() {
        assert_eq!(
            wheel_axis(point(0., -3.), true),
            (Axis::Horizontal, point(-3., 0.))
        );
        assert_eq!(
            wheel_axis(point(3., 0.), true),
            (Axis::Horizontal, point(3., 0.))
        );
        assert_eq!(
            wheel_axis(point(-3., 0.), false),
            (Axis::Horizontal, point(-3., 0.))
        );
        assert_eq!(
            wheel_axis(point(0., -3.), false),
            (Axis::Vertical, point(0., -3.))
        );
    }
}
