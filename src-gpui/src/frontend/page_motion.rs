//! Forward page navigation. The route changes immediately; the outgoing
//! picture is paint only, and input and accessibility belong to the route.
use super::*;
use argus_view_logic::motion::page::{ENTER, EXIT, Transition};
use gpui_kit::gpui::PagePaintCapture;

/// The stationary page clip, also used by the separately painted overlays.
#[derive(Clone, Copy, Default)]
pub(super) struct Viewport {
    bounds: Bounds<Pixels>,
    background: Hsla,
    moving: bool,
}

pub(super) struct PageMotion {
    incoming: Transition,
    stage: Stage,
    size: Size<Pixels>,
    dpi: f32,
    ui_scale: u32,
    right_to_left: bool,
}

enum Stage {
    Leaving {
        image: Rc<PagePaintCapture>,
        source: Page,
        transition: Transition,
        started: Rc<Cell<Option<Instant>>>,
    },
    Entering(Rc<Cell<Option<Instant>>>),
}

impl Desktop {
    pub(super) fn page_is_presented(&self, window: &Window) -> bool {
        window.page_is_presented(self.nav.page_epoch)
    }

    pub(super) fn page_window_shown(&self) -> bool {
        self.host
            .get_window("main")
            .is_some_and(|w| w.is_visible().unwrap_or(false) && !w.is_minimized().unwrap_or(false))
    }

    pub(super) fn start_page_motion(&mut self, next: Page, window: &mut Window, cx: &App) {
        if cx.reduce_motion() || !self.page_window_shown() {
            self.finish_page_motion();
            return;
        }
        let top = self.navigation_at_top(window);
        let right_to_left = gpui_kit::gpui::is_right_to_left_interface();
        let direction = |from: Page| {
            if !top {
                Transition::Entrance
            } else if (next.index() > from.index()) != right_to_left {
                Transition::FromRight
            } else {
                Transition::FromLeft
            }
        };
        if let Some(motion) = &mut self.nav.page_motion
            && let Stage::Leaving {
                image,
                source,
                started,
                transition,
            } = &mut motion.stage
            && window.page_capture_is_valid(image)
        {
            // An intermediate route was never shown. An exit already on
            // screen keeps its direction, including the matching entrance.
            if next == *source {
                self.finish_page_motion();
            } else if started.get().is_none() {
                *transition = direction(*source);
                motion.incoming = *transition;
            }
            return;
        }
        self.finish_page_motion();
        let Some(image) = window.capture_page_paint() else {
            return;
        };
        let incoming = direction(self.nav.page);
        self.nav.page_motion = Some(PageMotion {
            incoming,
            stage: Stage::Leaving {
                image: Rc::new(image),
                source: self.nav.page,
                transition: incoming,
                started: Rc::default(),
            },
            size: window.viewport_size(),
            dpi: window.scale_factor(),
            ui_scale: self.nav.ui_scale,
            right_to_left,
        });
        self.nav.page_viewport.set(Viewport::default());
        // Install new pointer and accessibility registrations on the first
        // frame after the navigation instead of replaying the old page's.
        window.refresh();
    }

    pub(super) fn finish_page_motion(&mut self) {
        self.nav.page_motion = None;
        self.charts.page_shift.set(Point::default());
    }

    pub(super) fn cancel_page_motion(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.discard_page_captures();
        if self.nav.page_motion.is_some() {
            self.finish_page_motion();
            if self.nav.page == Page::Network {
                self.install_kept_connections(cx);
            }
            window.refresh();
        }
    }

    pub(super) fn page_leaving(&self) -> bool {
        self.nav
            .page_motion
            .as_ref()
            .is_some_and(|motion| matches!(motion.stage, Stage::Leaving { .. }))
    }

    pub(in crate::frontend) fn page_entering(&self, cx: &App) -> bool {
        !self.page_motion_remaining(cx).is_zero()
    }

    pub(super) fn page_motion_remaining(&self, cx: &App) -> Duration {
        if cx.reduce_motion() {
            return Duration::ZERO;
        }
        match self.nav.page_motion.as_ref().map(|motion| &motion.stage) {
            Some(Stage::Leaving { started, .. }) => {
                EXIT.saturating_sub(started.get().map_or(Duration::ZERO, |at| at.elapsed())) + ENTER
            }
            Some(Stage::Entering(started)) => {
                ENTER.saturating_sub(started.get().map_or(Duration::ZERO, |at| at.elapsed()))
            }
            None => Duration::ZERO,
        }
    }

    pub(super) fn leaving_page(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let top = self.navigation_at_top(window);
        let motion = self.nav.page_motion.as_mut()?;
        let valid = !cx.reduce_motion()
            && motion.size == window.viewport_size()
            && motion.dpi == window.scale_factor()
            && motion.ui_scale == self.nav.ui_scale
            && motion.right_to_left == gpui_kit::gpui::is_right_to_left_interface()
            && (motion.incoming != Transition::Entrance) == top
            && match &motion.stage {
                Stage::Leaving { image, .. } => window.page_capture_is_valid(image),
                Stage::Entering(started) => started.get().is_none_or(|at| at.elapsed() < ENTER),
            };
        if !valid {
            self.finish_page_motion();
            if self.nav.page == Page::Network {
                self.install_kept_connections(cx);
            }
            return None;
        }
        let Stage::Leaving {
            image,
            transition,
            started,
            ..
        } = &mut motion.stage
        else {
            if self.page_motion_remaining(cx).is_zero() {
                self.finish_page_motion();
                if self.nav.page == Page::Network {
                    self.install_kept_connections(cx);
                }
            }
            return None;
        };
        let elapsed = started.get().map_or(Duration::ZERO, |at| at.elapsed());
        if elapsed >= EXIT {
            motion.stage = Stage::Entering(Rc::default());
            return None;
        }
        let pose = transition.leaving(elapsed);
        let offset = point(px(pose.x), px(pose.y));
        let image = image.clone();
        let started = started.clone();
        window.request_animation_frame();
        Some(
            div()
                .size_full()
                .child(
                    canvas(
                        |_, _, _| (),
                        move |bounds, _, window, _| {
                            if started.get().is_none() && !window.is_layout_only() {
                                started.set(Some(Instant::now()));
                            }
                            window.with_content_mask(Some(ContentMask { bounds }), |window| {
                                window.paint_page_capture(&image, offset, pose.opacity);
                            });
                        },
                    )
                    .size_full(),
                )
                .into_any_element(),
        )
    }

    pub(super) fn arriving_page(&self, content: AnyElement, window: &Window) -> PageLayer {
        let entering = self.nav.page_motion.as_ref().and_then(|motion| {
            if let Stage::Entering(started) = &motion.stage {
                Some((motion.incoming, started.clone()))
            } else {
                None
            }
        });
        let mut offset = Point::default();
        let mut content = div()
            .relative()
            .size_full()
            .min_h_0()
            .min_w_0()
            .flex()
            .flex_col()
            .child(content);
        if let Some((transition, started)) = &entering {
            let pose = transition.entering(started.get().map_or(Duration::ZERO, |at| at.elapsed()));
            offset = window.pixel_snap_point(point(px(pose.x), px(pose.y)));
            // The cached view's hitboxes are at rest throughout a visual
            // transform. A pointer must not land on the wrong row.
            if *transition != Transition::Entrance || offset != Point::default() {
                content = content.child(div().absolute().inset_0().occlude());
            }
            window.request_animation_frame();
        }
        self.charts.page_shift.set(offset);
        // Scroll containers report their addresses as moving regions; the
        // page uses a fixed id outside that range.
        const PAGE_MOTION: usize = 1;
        let placed = match &entering {
            Some(_) => super::shift::shifted(content, offset, 1.)
                .reports_motion(PAGE_MOTION)
                .into_any_element(),
            None => content.into_any_element(),
        };
        PageLayer::new(
            placed,
            self.nav.page_viewport.clone(),
            Layer::Body {
                background: self.nav.palette.background,
                epoch: self.nav.page_epoch,
                starting_at: entering.map(|(_, started)| started),
            },
        )
    }
}

pub(super) enum Layer {
    Body {
        background: Hsla,
        epoch: u64,
        starting_at: Option<Rc<Cell<Option<Instant>>>>,
    },
    Overlay,
}

/// Mark the page's disjoint paint ranges for on-demand capture, and keep
/// their moving pixels inside the same stationary page frame.
pub(super) struct PageLayer {
    child: AnyElement,
    viewport: Rc<Cell<Viewport>>,
    layer: Layer,
}

impl PageLayer {
    pub(super) fn new(child: impl IntoElement, viewport: Rc<Cell<Viewport>>, layer: Layer) -> Self {
        Self {
            child: child.into_any_element(),
            viewport,
            layer,
        }
    }
}

impl Element for PageLayer {
    type RequestLayoutState = ();
    type PrepaintState = Viewport;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.child.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Viewport {
        if let Layer::Body {
            background,
            starting_at,
            ..
        } = &self.layer
        {
            self.viewport.set(Viewport {
                bounds: bounds.intersect(&window.content_mask().bounds),
                background: *background,
                moving: starting_at.is_some(),
            });
        }
        let viewport = self.viewport.get();
        if viewport.bounds.size.width > px(0.) && viewport.bounds.size.height > px(0.) {
            self.child.prepaint(window, cx);
        }
        viewport
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        viewport: &mut Viewport,
        window: &mut Window,
        cx: &mut App,
    ) {
        let bounds = viewport.bounds;
        if bounds.size.width > px(0.) && bounds.size.height > px(0.) {
            if let Layer::Body { epoch, .. } = self.layer {
                window.mark_page_epoch(epoch);
            }
            window.with_page_paint(bounds, viewport.background, |window| {
                if viewport.moving {
                    window.with_visual_clip(bounds, |window| self.child.paint(window, cx));
                } else {
                    self.child.paint(window, cx);
                }
            });
        }
        // The first pass may only measure the page. The fast part of the
        // entrance starts with the first frame the window can present.
        if let Layer::Body {
            starting_at: Some(started),
            ..
        } = &self.layer
            && started.get().is_none()
            && !window.is_layout_only()
        {
            started.set(Some(Instant::now()));
        }
    }
}
