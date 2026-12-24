//! Cull the scissored prefix while keeping the animated suffix intact.
use super::*;

pub(super) fn include_deferred(
    change: Option<scene_cache::Repair>,
    deferred: Option<RECT>,
) -> Option<scene_cache::Repair> {
    use scene_cache::Repair;
    let Some(old) = deferred else { return change };
    Some(Repair::Region(match change? {
        Repair::Unchanged => old,
        Repair::Region(r) => RECT {
            left: old.left.min(r.left),
            top: old.top.min(r.top),
            right: old.right.max(r.right),
            bottom: old.bottom.max(r.bottom),
        },
    }))
}

/// The scissor can skip its clear when every pixel is strictly inside the
/// first solid fill. Exclude the mask edge, rounded corners and border.
pub(super) fn solid_cover(scene: &Scene, list: &[PrimitiveBatch], rect: RECT) -> bool {
    let Some(PrimitiveBatch::Quads(range)) = list.first() else {
        return false;
    };
    let q = &scene.quads[range.start];
    let r = q.corner_radii;
    let w = q.border_widths;
    let edge = r
        .top_left
        .0
        .max(r.top_right.0)
        .max(r.bottom_left.0)
        .max(r.bottom_right.0)
        .max(w.left.0)
        .max(w.right.0)
        .max(w.top.0)
        .max(w.bottom.0)
        + 1.;
    let b = q.bounds.intersect(&q.content_mask.bounds);
    q.background.as_solid().is_some_and(|c| c.a == 1.)
        && b.left().0 + edge <= rect.left as f32
        && b.top().0 + edge <= rect.top as f32
        && b.right().0 - edge >= rect.right as f32
        && b.bottom().0 - edge >= rect.bottom as f32
}

impl D3D11Renderer {
    pub(super) fn compact_prefix(
        &mut self,
        scene: &Scene,
        batches: &[PrimitiveBatch],
        split: usize,
        rect: RECT,
    ) -> Option<(Scene, Vec<PrimitiveBatch>, usize)> {
        let local = &mut self.local;
        if !scene_cache::local_scene(local, scene, &batches[..split], &[rect]) {
            return None;
        }
        let list = &mut self.local_batches;
        list.clear();
        list.extend(local.batches());
        let prefix = list.len();
        // The suffix can extend far beyond the scissor. Keep its original
        // batch boundaries, with indices rebased after the compacted prefix.
        for batch in &batches[split..] {
            macro_rules! append {
                ($items:ident, $range:expr) => {{
                    let start = local.$items.len();
                    local
                        .$items
                        .extend_from_slice(&scene.$items[$range.clone()]);
                    start..local.$items.len()
                }};
            }
            list.push(match batch {
                PrimitiveBatch::Shadows(r) => PrimitiveBatch::Shadows(append!(shadows, r)),
                PrimitiveBatch::Quads(r) => PrimitiveBatch::Quads(append!(quads, r)),
                PrimitiveBatch::Underlines(r) => PrimitiveBatch::Underlines(append!(underlines, r)),
                PrimitiveBatch::MonochromeSprites { range, texture_id } => {
                    PrimitiveBatch::MonochromeSprites {
                        range: append!(monochrome_sprites, range),
                        texture_id: *texture_id,
                    }
                }
                PrimitiveBatch::SubpixelSprites { range, texture_id } => {
                    PrimitiveBatch::SubpixelSprites {
                        range: append!(subpixel_sprites, range),
                        texture_id: *texture_id,
                    }
                }
                PrimitiveBatch::PolychromeSprites { range, texture_id } => {
                    PrimitiveBatch::PolychromeSprites {
                        range: append!(polychrome_sprites, range),
                        texture_id: *texture_id,
                    }
                }
                _ => return None,
            });
        }
        if primitive_count(local) >= primitive_count(scene) {
            return None;
        }
        Some((std::mem::take(local), std::mem::take(list), prefix))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[::core::prelude::v1::test]
    fn clear_requires_a_fully_covered_interior() {
        let mut scene = Scene::default();
        let bounds = Bounds::new(
            point(ScaledPixels(0.), ScaledPixels(0.)),
            size(ScaledPixels(64.), ScaledPixels(48.)),
        );
        scene.quads.push(Quad {
            bounds,
            content_mask: ContentMask { bounds },
            background: gpui::rgb(0x224466).into(),
            ..Default::default()
        });
        let first = [PrimitiveBatch::Quads(0..1)];
        let rect = RECT {
            left: 5,
            right: 59,
            top: 5,
            bottom: 43,
        };
        assert!(solid_cover(&scene, &first, rect));
        assert!(!solid_cover(&scene, &[], rect));
        scene.quads[0].corner_radii.top_left = ScaledPixels(5.);
        assert!(!solid_cover(&scene, &first, rect));
        scene.quads[0].corner_radii = Default::default();
        scene.quads[0].border_widths.bottom = ScaledPixels(6.);
        assert!(!solid_cover(&scene, &first, rect));
        scene.quads[0].border_widths = Default::default();
        scene.quads[0].content_mask.bounds.size.width = ScaledPixels(40.);
        assert!(!solid_cover(&scene, &first, rect));
        scene.quads[0].content_mask.bounds = bounds;
        scene.quads[0].background = gpui::rgba(0x224466fe).into();
        assert!(!solid_cover(&scene, &first, rect));
    }
}
