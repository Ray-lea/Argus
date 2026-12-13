use super::*;

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct PagePaintBounds {
    pub clip: Bounds<ScaledPixels>,
    pub background: Hsla,
    pub window_size: Size<Pixels>,
    pub scale: f32,
}

impl Scene {
    pub(crate) fn mark_page_epoch(&mut self, epoch: u64) {
        self.page_epoch = Some(epoch);
        self.paint_operations.push(PaintOperation::PageEpoch(epoch));
    }

    pub(crate) fn start_page_paint(&mut self, bounds: PagePaintBounds) {
        self.paint_operations
            .push(PaintOperation::StartPagePaint(bounds));
    }

    pub(crate) fn end_page_paint(&mut self) {
        self.paint_operations.push(PaintOperation::EndPagePaint);
    }

    /// Whether the scene shows a composited image of the departing page.
    #[doc(hidden)]
    pub fn has_page_captures(&self) -> bool {
        self.has_page_captures
    }

    pub(crate) fn page_paint_bounds(&self) -> Option<PagePaintBounds> {
        self.paint_operations
            .iter()
            .find_map(|operation| match operation {
                PaintOperation::StartPagePaint(bounds) => Some(*bounds),
                _ => None,
            })
    }

    pub(crate) fn insert_page_capture(
        &mut self,
        sprite: PolychromeSprite,
        texture: Rc<dyn crate::PlatformPagePaintTexture>,
    ) {
        self.has_page_captures = true;
        let index = self.len();
        self.insert_primitive(sprite);
        // Preserve the resource with its operation so cached scenes can draw
        // it after the element has gone, and skip it after a device reset.
        self.paint_operations.truncate(index);
        self.paint_operations
            .push(PaintOperation::PagePaintSprite(sprite, texture));
    }

    pub(crate) fn discard_page_captures(&mut self) {
        if !std::mem::take(&mut self.has_page_captures) {
            return;
        }
        for operation in &self.paint_operations {
            if let PaintOperation::PagePaintSprite(_, texture) = operation {
                texture.discard();
            }
        }
        for sprite in &mut self.polychrome_sprites {
            if sprite.pad == PolychromeSprite::STATIC_PREMULTIPLIED_AREA_FILTER {
                // Keep indices intact and mask the sprite before its tile can
                // be sampled again, including if the atlas reuses its slot.
                sprite.content_mask.bounds.size = Size::default();
            }
        }
        self.mark_repainted();
    }

    /// Extracts a still image of the marked page from a finished scene, in
    /// paint order and at the positions used by that scene. The marker must
    /// describe the same stationary viewport for all of the page's layers.
    #[doc(hidden)]
    pub fn page_paint(&self) -> Option<(Bounds<ScaledPixels>, Self)> {
        let bounds = self.page_paint_bounds()?;
        let clip = bounds.clip;
        if clip.is_empty() {
            return None;
        }

        let mut page = Self::default();
        let mut marked = false;
        page.push_transform(VisualTransform {
            clip: Some(clip),
            ..VisualTransform::moved(Point::default(), 1.)
        });
        // LCD glyphs only write RGB. A solid window's real surface must
        // already be under them before the page can fade as a single image.
        if bounds.background.a == 1. {
            page.insert_primitive(Quad {
                bounds: clip,
                content_mask: ContentMask { bounds: clip },
                background: bounds.background.into(),
                ..Quad::default()
            });
        }
        for (index, operation) in self.paint_operations.iter().enumerate() {
            match operation {
                PaintOperation::StartPagePaint(layer) => {
                    if *layer != bounds || marked {
                        return None;
                    }
                    marked = true;
                }
                PaintOperation::EndPagePaint => marked = false,
                // Enclosing layers and transforms can start before the marker.
                PaintOperation::StartLayer => page.push_layer(),
                PaintOperation::ReservedLayer(bounds) => page.push_reserved_layer(*bounds),
                PaintOperation::EndLayer => page.pop_layer(),
                PaintOperation::PushTransform(transform)
                | PaintOperation::PushLiveTransform {
                    sampled: transform, ..
                } => {
                    page.push_transform(*transform);
                }
                PaintOperation::PopTransform => page.pop_transform(),
                PaintOperation::Primitive(primitive) if marked => {
                    if !self.copy_page_primitive(&mut page, index, primitive, clip) {
                        return None;
                    }
                }
                PaintOperation::Rule(axis, quad) if marked => page.insert_rule(*axis, *quad),
                PaintOperation::FadingQuad(..) | PaintOperation::PagePaintSprite(..) if marked => {
                    return None;
                }
                _ => {}
            }
        }
        page.pop_transform();
        page.finish();
        page.batches().next()?;
        Some((clip, page))
    }

    /// Copy at the displayed pose, including animations that moved the scene
    /// without a paint. A platform view or surface needs its own snapshot.
    fn copy_page_primitive(
        &self,
        page: &mut Self,
        index: usize,
        primitive: &Primitive,
        clip: Bounds<ScaledPixels>,
    ) -> bool {
        if matches!(primitive, Primitive::Surface(_) | Primitive::NativeView(_)) {
            return false;
        }
        if let Primitive::MonochromeSprite(sprite) = primitive
            && let Some(animation) = self.animations.get(sprite.animation.0 as usize)
        {
            if let Some(mut placed) = self.monochrome_sprites.get(animation.sprite_index).copied() {
                placed.animation = SpriteAnimationId::default();
                placed.content_mask.bounds = placed.content_mask.bounds.intersect(&clip);
                page.place_primitive(Primitive::MonochromeSprite(placed), true);
            }
        } else if let Primitive::Quad(source) = primitive
            && let Some(&(bar, transform)) = self.bar_operations.get(&index)
        {
            let (mut placed, _) = bar.placed(*source, transform);
            placed.content_mask.bounds = placed.content_mask.bounds.intersect(&clip);
            page.place_primitive(Primitive::Quad(placed), true);
        } else {
            page.insert_primitive(primitive.clone());
        }
        true
    }
}
