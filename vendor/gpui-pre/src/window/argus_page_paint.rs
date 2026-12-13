use super::*;

/// A frozen image of the page's own paint layers, usable in the window and
/// at the scale and viewport size at which it was captured.
#[derive(Clone)]
pub struct PagePaintCapture {
    window_id: WindowId,
    viewport_size: Size<Pixels>,
    scale: f32,
    clip: Bounds<ScaledPixels>,
    texture: Rc<dyn crate::PlatformPagePaintTexture>,
}

impl PagePaintCapture {
    /// Constructs a capture for tests that need to replay one without a
    /// platform backend.
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn new_for_test(
        window_id: WindowId,
        viewport_size: Size<Pixels>,
        scale: f32,
        clip: Bounds<ScaledPixels>,
        texture: Rc<dyn crate::PlatformPagePaintTexture>,
    ) -> Self {
        Self {
            window_id,
            viewport_size,
            scale,
            clip,
            texture,
        }
    }

    fn tile_for(&self, window: &Window) -> Option<crate::AtlasTile> {
        if self.window_id != window.handle.window_id()
            || self.viewport_size != window.viewport_size
            || self.scale != window.scale_factor()
        {
            return None;
        }
        self.texture.tile()
    }
}

impl Window {
    /// Identifies the live page body in the scene being painted.
    pub fn mark_page_epoch(&mut self, epoch: u64) {
        self.invalidator.debug_assert_paint();
        self.next_frame.scene.mark_page_epoch(epoch);
    }

    /// Checks the last platform presentation, even if input has drawn a newer scene.
    pub fn page_is_presented(&self, epoch: u64) -> bool {
        self.platform_window.page_is_presented(epoch)
    }

    /// Redraws the current view once the specified page body is submitted.
    pub fn redraw_view_after_page_present(&mut self, epoch: u64) {
        self.redraw_after_page_present = Some((epoch, self.current_view()));
    }

    pub(super) fn redraw_presented_page_view(&mut self) {
        if let Some((epoch, view)) = self.redraw_after_page_present
            && self.rendered_frame.scene.page_epoch == Some(epoch)
            && self.page_is_presented(epoch)
        {
            self.redraw_after_page_present = None;
            self.request_view_redraw(view);
        }
    }

    /// Marks the operations of a page layer without changing how it paints.
    /// Use the same stationary viewport and surface color for every layer.
    /// An opaque surface color provides the backdrop for subpixel text.
    pub fn with_page_paint<R>(
        &mut self,
        viewport: Bounds<Pixels>,
        background: Hsla,
        paint: impl FnOnce(&mut Self) -> R,
    ) -> R {
        self.invalidator.debug_assert_paint();
        let clip = viewport.intersect(&Bounds::new(Point::default(), self.viewport_size));
        let bounds = crate::scene::PagePaintBounds {
            clip: self.snap_bounds(clip),
            background,
            window_size: self.viewport_size,
            scale: self.scale_factor(),
        };
        self.next_frame.scene.start_page_paint(bounds);
        let result = paint(self);
        self.next_frame.scene.end_page_paint();
        result
    }

    /// Freezes the page's visual paint without preserving its interaction or
    /// layout registrations. Submits a finished frame drawn during input
    /// dispatch if it is still pending. Returns `None` without a usable
    /// presented frame or when the platform cannot provide the image.
    pub fn capture_page_paint(&mut self) -> Option<PagePaintCapture> {
        if !self.invalidator.not_drawing() || self.rendered_frame.layout_only {
            return None;
        }
        let bounds = self.rendered_frame.scene.page_paint_bounds()?;
        if bounds.window_size != self.viewport_size || bounds.scale != self.scale_factor() {
            return None;
        }
        // Key dispatch can redraw the outgoing page to update its focus tree
        // before this action. Submit that paint while the old page still owns it.
        if self.needs_present.get() {
            self.present();
        }
        let (clip, texture) = self
            .platform_window
            .capture_page_paint(&self.rendered_frame.scene)?;
        Some(PagePaintCapture {
            window_id: self.handle.window_id(),
            viewport_size: self.viewport_size,
            scale: self.scale_factor(),
            clip,
            texture,
        })
    }

    /// Whether the capture still belongs to this window's viewport and device.
    pub fn page_capture_is_valid(&self, capture: &PagePaintCapture) -> bool {
        capture.tile_for(self).is_some()
    }

    /// Releases captured pages in the last frame when the host hides or
    /// minimizes the window. The remaining scene and its cache indices stay
    /// available until the window draws again.
    pub fn discard_page_captures(&mut self) {
        self.rendered_frame.scene.discard_page_captures();
    }

    /// Paints a captured page, clipped to its previous viewport. Opacity is
    /// applied to the already composited page rather than its individual ink.
    pub fn paint_page_capture(
        &mut self,
        capture: &PagePaintCapture,
        offset: Point<Pixels>,
        opacity: f32,
    ) {
        self.invalidator.debug_assert_paint();
        let opacity = opacity.clamp(0., 1.) * self.element_opacity();
        if opacity <= 0. {
            return;
        }
        let Some(tile) = capture.tile_for(self) else {
            return;
        };
        let bounds = capture.clip + self.pixel_snap_point(offset).scale(capture.scale);
        let clip = capture.clip.intersect(&self.snapped_content_mask().bounds);
        if bounds.intersect(&clip).is_empty() {
            return;
        }
        self.next_frame.scene.insert_page_capture(
            PolychromeSprite {
                order: 0,
                pad: PolychromeSprite::STATIC_PREMULTIPLIED_AREA_FILTER,
                grayscale: false.into(),
                bounds,
                content_mask: ContentMask { bounds: clip },
                corner_radii: Corners::default(),
                tile,
                opacity,
                #[cfg(target_os = "windows")]
                coverage_tint: 0,
            },
            capture.texture.clone(),
        );
    }
}
