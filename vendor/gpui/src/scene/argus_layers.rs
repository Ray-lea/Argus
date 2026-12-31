use super::*;

#[derive(Clone, Copy)]
pub(crate) enum Overlay {
    Separate,
    Dim(OverlayFade, Hsla),
}

/// The identity of a complete paint: a counter shared by every scene.
pub(super) fn next_revision() -> u64 {
    static REVISION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    REVISION.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

impl Scene {
    pub(crate) fn push_reserved_layer(&mut self, bounds: Bounds<ScaledPixels>) {
        self.push_layer();
        let layer = self.layers.back_mut().unwrap();
        layer.bounds = self
            .transform_stack
            .last()
            .map_or(bounds, |transform| transform.bounds(bounds));
        layer.reserved = true;
        *self.paint_operations.last_mut().unwrap() = PaintOperation::ReservedLayer(bounds);
    }

    pub(crate) fn mark_composition_overlay(&mut self, overlay: Overlay) {
        if let Some(&index) = self.layer_stack.last() {
            self.layers[index].overlay = Some(overlay);
            self.paint_operations
                .push(PaintOperation::CompositionOverlay(overlay));
        }
    }

    pub(super) fn layer_order(&mut self, layer: &Layer) -> DrawOrder {
        if layer.reserved {
            // Fence this region before and after the moving ink, even where it is empty today.
            let order = self.primitive_bounds.insert_reserved(layer.bounds);
            // Only one split per frame. A dialog's dim always takes priority.
            match layer.overlay {
                Some(Overlay::Dim(fade, color)) if self.overlay_fade.is_none() => {
                    self.composition_overlay = Some(order);
                    self.composition_overlay_top = ScaledPixels(0.);
                    self.overlay_fade = Some((fade, color));
                }
                Some(Overlay::Separate) if self.composition_overlay.is_none() => {
                    self.composition_overlay = Some(order);
                    self.composition_overlay_top = layer.bounds.top();
                }
                _ => {}
            }
            order
        } else {
            self.primitive_bounds
                .insert(layer.bounds, layer.max_kind, layer.max_shared_kind)
        }
    }

    pub(super) fn placed_at(&mut self, index: usize) -> Option<Primitive> {
        self.placed_operations
            .remove(&index)
            .or_else(|| match &self.paint_operations[index] {
                PaintOperation::Primitive(p) => Some(p.clone()),
                _ => None,
            })
    }

    pub(super) fn set_retained_order(p: &mut Primitive, order: DrawOrder) {
        if let Primitive::PolychromeSprite(s) = p {
            s.order = order;
        }
    }

    pub(super) fn finish_placed(&mut self, index: usize, primitive: Primitive, order: DrawOrder) {
        if let PaintOperation::Primitive(p) = &mut self.paint_operations[index] {
            Self::set_retained_order(p, order);
        }
        if let Primitive::Quad(q) = &primitive
            && let Ok(i) = self
                .hover_quads
                .binary_search_by_key(&index, |h| h.operation)
        {
            self.hover_quads[i].placed = Some(Quad { order, ..*q });
        }
        self.push_primitive(primitive, order);
    }

    pub(super) fn set_animated_order(&mut self) {
        for order in self
            .polychrome_sprites
            .iter()
            .filter(|s| s.has_retained_bounds())
            .map(|s| s.order)
        {
            self.animated_order = Some(self.animated_order.map_or(order, |old| old.min(order)));
        }
    }
}
