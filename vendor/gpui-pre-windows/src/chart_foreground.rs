//! Keep ink over moving charts in a foreground texture. A separate island of
//! stationary ink can be copied from the frame already drawn for this scene.
use super::*;

#[derive(Default, Debug)]
pub(super) struct Foreground {
    pub near: Option<RECT>,
    pub detached: Option<RECT>,
}

fn union(a: RECT, b: RECT) -> RECT {
    RECT {
        left: a.left.min(b.left),
        top: a.top.min(b.top),
        right: a.right.max(b.right),
        bottom: a.bottom.max(b.bottom),
    }
}

fn pixels(rect: RECT) -> u64 {
    (rect.right - rect.left) as u64 * (rect.bottom - rect.top) as u64
}

impl Foreground {
    /// Separating a distant rectangle can make a hardware visual tree fit
    /// where the flat path previously used less process-local video memory.
    /// If a whole overlay already exceeds the available budget, admit the
    /// tree only when the original inline strips would also have fit. The
    /// distant ink is outside their clips, so the same scan serves both.
    pub(super) fn inline_admission(
        &self,
        charts: RECT,
        has_group: bool,
        available: u64,
    ) -> Option<ChartArea> {
        let whole = Some(union(self.near?, self.detached?));
        (ChartArea::new(charts, whole, true, false, has_group).bytes() > available)
            .then(|| ChartArea::new(charts, whole, false, false, has_group))
    }

    pub(super) fn copy_background(
        &self,
        bitmap: &IDCompositionSurface,
        devices: &DirectXRendererDevices,
        prefix: &ID3D11Texture2D,
        completed: Option<&ID3D11Texture2D>,
    ) -> Result<()> {
        let Some(r) = self.detached else {
            return copy_scene(bitmap, devices, prefix, None);
        };
        let completed = completed.context("completed chart frame")?;
        let region = D3D11_BOX {
            left: r.left as u32,
            top: r.top as u32,
            front: 0,
            right: r.right as u32,
            bottom: r.bottom as u32,
            back: 1,
        };
        // A tree installs after the complete frame was rendered. Start with
        // its clean prefix, then copy static pixels outside the chart band
        // from the complete target in the same BeginDraw transaction.
        draw_surface(bitmap, devices, None, |target, at| unsafe {
            devices.device_context.CopySubresourceRegion(
                target,
                0,
                at.x as u32,
                at.y as u32,
                0,
                prefix,
                0,
                None,
            );
            devices.device_context.CopySubresourceRegion(
                target,
                0,
                (at.x + r.left) as u32,
                (at.y + r.top) as u32,
                0,
                completed,
                0,
                Some(&region),
            );
            Ok(())
        })
    }

    fn include(&mut self, ink: RECT, motion: RECT) {
        // Keep labels next to a narrow curve in the same chart band. Grouping
        // by two-dimensional overlap would put a label to its left in the
        // same distant rectangle as a notification below the table.
        let over_chart = if motion.right - motion.left >= motion.bottom - motion.top {
            ink.top < motion.bottom && motion.top < ink.bottom
        } else {
            ink.left < motion.right && motion.left < ink.right
        };
        let region = if over_chart {
            &mut self.near
        } else {
            &mut self.detached
        };
        *region = Some(region.map_or(ink, |r| union(r, ink)));
    }

    fn finish(mut self, motion: RECT) -> Self {
        let Some(far) = self.detached else {
            return self;
        };
        let overlaps_motion = frame_damage::overlaps(&far, &motion);
        let combined = self.near.map_or(far, |near| union(near, far));
        // Copying the rectangular island also copies any gaps in it. Never
        // bake moving pixels or ink to be blended by the foreground again.
        // Keep one surface when the empty gap saves less than the extra copy.
        if overlaps_motion
            || self.near.is_some_and(|near| {
                frame_damage::overlaps(&far, &near)
                    || pixels(combined) - pixels(near) <= pixels(far)
            })
        {
            self.near = Some(combined);
            self.detached = None;
        }
        self
    }
}

pub(super) fn plan(
    scene: &Scene,
    moving: &[PrimitiveBatch],
    foreground: &[PrimitiveBatch],
    width: u32,
    height: u32,
) -> Option<Foreground> {
    if foreground.is_empty() {
        return Some(Foreground::default());
    }
    let mut regions = Vec::new();
    for batch in moving {
        match batch {
            PrimitiveBatch::Quads(range) => regions.extend(
                scene.quads[range.clone()]
                    .iter()
                    .map(|q| (q.order, q.content_mask.bounds)),
            ),
            PrimitiveBatch::PolychromeSprites { range, .. } => regions.extend(
                scene.polychrome_sprites[range.clone()]
                    .iter()
                    .map(|s| (s.order, s.content_mask.bounds)),
            ),
            _ => return None,
        }
    }
    let motion = regions
        .iter()
        .map(|(_, b)| clip(*b, width, height))
        .filter(|r| r.left < r.right && r.top < r.bottom)
        .reduce(union)?;
    let mut plan = Foreground::default();
    let mut include = |order, bounds: Bounds<ScaledPixels>, mask: ContentMask<ScaledPixels>| {
        let bounds = bounds.intersect(&mask.bounds);
        if regions
            .iter()
            .any(|(other, region)| order <= *other && !bounds.intersect(region).is_empty())
        {
            return None;
        }
        let r = clip(bounds, width, height);
        if r.left < r.right && r.top < r.bottom {
            plan.include(r, motion);
        }
        Some(())
    };
    for batch in foreground {
        match batch {
            PrimitiveBatch::Quads(range) => {
                for q in &scene.quads[range.clone()] {
                    q.background.as_solid()?;
                    include(q.order, q.bounds, q.content_mask)?;
                }
            }
            PrimitiveBatch::Underlines(range) => {
                for u in &scene.underlines[range.clone()] {
                    include(u.order, u.bounds, u.content_mask)?;
                }
            }
            PrimitiveBatch::MonochromeSprites { range, .. } => {
                for s in &scene.monochrome_sprites[range.clone()] {
                    include(
                        s.order,
                        scene_cache::glyph_bounds(s.bounds, s.transformation),
                        s.content_mask,
                    )?;
                }
            }
            PrimitiveBatch::PolychromeSprites { range, .. } => {
                for s in &scene.polychrome_sprites[range.clone()] {
                    include(s.order, s.bounds, s.content_mask)?;
                }
            }
            // Subpixel glyphs need an opaque destination. Keep other primitive
            // types and non-solid fills on the regular presentation path.
            _ => return None,
        }
    }
    (plan.near.is_some() || plan.detached.is_some()).then(|| plan.finish(motion))
}

#[cfg(test)]
mod tests {
    use super::{Foreground, RECT};

    fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT {
            left,
            top,
            right,
            bottom,
        }
    }

    #[test]
    fn tray_notice_is_separate_from_overview_but_a_crossing_box_stays() {
        let charts = rect(224, 130, 3821, 307);
        let face = rect(19, 130, 3577, 319);
        let toast = rect(3240, 1966, 3810, 2100);
        let mut grouped = Foreground::default();
        grouped.include(rect(43, 154, 52, 163), charts);
        grouped.include(face, charts);
        grouped.include(toast, charts);
        let grouped = grouped.finish(charts);
        assert_eq!(grouped.near, Some(face));
        assert_eq!(grouped.detached, Some(toast));
        // Budget available after the 4K backdrop. Only the tighter adapter
        // has to qualify the inline strips before promoting the window.
        let backdrop = 3840 * 2160 * 4;
        assert!(
            grouped
                .inline_admission(charts, true, (250 << 20) - backdrop)
                .is_none()
        );
        let inline = grouped
            .inline_admission(charts, true, (125 << 20) - backdrop)
            .unwrap();
        assert!(inline.foreground_bytes > 28 << 20);
        // Two disconnected groups on either side of the charts can enclose
        // moving ink in their union. A rectangular copy would leave a ghost.
        let spans_charts = rect(300, 10, 400, 1000);
        let fallback = Foreground {
            near: Some(face),
            detached: Some(spans_charts),
        }
        .finish(charts);
        assert_eq!(fallback.detached, None);
        assert_eq!(fallback.near, Some(rect(19, 10, 3577, 1000)));
    }
}
