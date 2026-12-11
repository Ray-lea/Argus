use super::*;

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

    pub(crate) fn mark_composition_overlay(&mut self, fade: Option<(OverlayFade, Hsla)>) {
        if let Some(&index) = self.layer_stack.last() {
            self.layers[index].overlay = Some(fade);
            self.paint_operations
                .push(PaintOperation::CompositionOverlay(fade));
        }
    }

    pub(super) fn layer_order(&mut self, layer: &Layer) -> DrawOrder {
        if layer.reserved {
            // Fence this region before and after the moving ink, even where it is empty today.
            let order = self.primitive_bounds.insert_reserved(layer.bounds);
            if let Some(fade) = layer.overlay
                && self.composition_overlay.is_none()
            {
                self.composition_overlay = Some(order);
                self.overlay_fade = fade;
            }
            order
        } else {
            self.primitive_bounds
                .insert(layer.bounds, layer.max_kind, layer.max_shared_kind)
        }
    }

    pub(crate) fn record_bar(&mut self, operation: usize, bar: RetainedBar) {
        let transform = self
            .transform_stack
            .last()
            .copied()
            .filter(|t| *t != VisualTransform::moved(Point::default(), 1.));
        self.bar_operations.insert(operation, (bar, transform));
        if let Some(transform) = self.transform_stack.last()
            && let PaintOperation::Primitive(primitive) = &self.paint_operations[operation]
            && let Some(placed) = self.placed_operations.get_mut(&operation)
        {
            *placed = transform.apply(primitive);
        }
    }

    pub(super) fn placed_at(&mut self, index: usize) -> Option<Primitive> {
        self.placed_operations
            .remove(&index)
            .or_else(|| match &self.paint_operations[index] {
                PaintOperation::Primitive(p) => Some(p.clone()),
                PaintOperation::PagePaintSprite(sprite, _) => Some((*sprite).into()),
                _ => None,
            })
    }

    pub(super) fn set_retained_order(p: &mut Primitive, order: DrawOrder) {
        match p {
            Primitive::Quad(q) => q.order = order,
            Primitive::PolychromeSprite(s) => s.order = order,
            _ => {}
        }
    }

    pub(super) fn finish_placed(
        &mut self,
        index: usize,
        mut primitive: Primitive,
        order: DrawOrder,
    ) {
        if let PaintOperation::Primitive(p) = &mut self.paint_operations[index] {
            Self::set_retained_order(p, order);
        }
        if let Primitive::Quad(q) = &mut primitive {
            if let Ok(i) = self
                .hover_quads
                .binary_search_by_key(&index, |h| h.operation)
            {
                self.hover_quads[i].placed = Some(Quad { order, ..*q });
            }
            if let Some(&(bar, transform)) = self.bar_operations.get(&index)
                && let PaintOperation::Primitive(Primitive::Quad(source)) =
                    self.paint_operations[index]
            {
                let (placed, bar) = bar.placed(source, transform);
                *q = placed;
                self.retained_bars.insert(self.quads.len(), bar);
            }
        }
        self.push_primitive(primitive, order);
    }

    pub(super) fn rank_retained_bars(&mut self) {
        let mut retained = std::mem::take(&mut self.retained_bars)
            .into_iter()
            .peekable();
        if retained.peek().is_some() {
            // Stable sorting preserves each quad's ordinal within its order.
            // This linear pass also keeps identical static and animated quads distinct.
            let mut counts = std::collections::BTreeMap::new();
            let mut ranked = Vec::with_capacity(retained.len());
            for (index, quad) in self.quads.iter().enumerate() {
                let ordinal = counts.entry(quad.order).or_insert(0usize);
                if retained.peek().is_some_and(|(i, _)| *i == index) {
                    ranked.push((quad.order, *ordinal, retained.next().unwrap().1));
                }
                *ordinal += 1;
            }
            let mut offset = 0;
            for count in counts.values_mut() {
                let length = *count;
                *count = offset;
                offset += length;
            }
            for (order, ordinal, bar) in ranked {
                self.retained_bars.insert(counts[&order] + ordinal, bar);
            }
        }
    }
    pub(super) fn set_animated_order(&mut self) {
        for order in self
            .polychrome_sprites
            .iter()
            .filter(|s| s.has_retained_bounds())
            .map(|s| s.order)
            .chain(self.retained_bars.keys().map(|i| self.quads[*i].order))
        {
            self.animated_order = Some(self.animated_order.map_or(order, |old| old.min(order)));
        }
    }
}
