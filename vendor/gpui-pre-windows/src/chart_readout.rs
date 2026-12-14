//! Keep the area-filtered phases of small chart readouts on the compositor.
//! The marker can change position every refresh without a D3D draw transaction.
use super::*;

const PHASES: i32 = 8;
const MAX_DOTS: usize = 4;

pub(super) fn has_marker(scene: &Scene, batches: &[PrimitiveBatch]) -> bool {
    batches.iter().any(|batch| match batch {
        PrimitiveBatch::PolychromeSprites { range, .. } => scene.polychrome_sprites[range.clone()]
            .iter()
            .any(|s| s.pad == PolychromeSprite::STATIC_AREA_FILTER),
        _ => false,
    })
}

#[derive(Clone, Copy)]
pub(super) struct Dot {
    sprite: PolychromeSprite,
    pub(super) rect: RECT,
    phase: i32,
}

impl Dot {
    fn new(mut s: PolychromeSprite, overlay: RECT) -> Option<Self> {
        let bounds = s.bounds;
        if s.pad != PolychromeSprite::STATIC_AREA_FILTER
            || bounds.size.width.0 > 64.
            || bounds.size.height.0 > 64.
            || bounds.size.width.0 < 1.
            || bounds.size.height.0 < 1.
            || bounds.intersect(&s.content_mask.bounds) != bounds
        {
            return None;
        }
        let half = bounds.size.height.0 * 0.5;
        let center = (bounds.top().0 + half) * PHASES as f32;
        let step = center.round() as i32;
        if (center - step as f32).abs() > 0.005 {
            return None;
        }
        let left = bounds.left().0.floor() as i32;
        let top = step.div_euclid(PHASES) - half.ceil() as i32;
        let w = bounds.size.width.0.ceil() as i32 + 1;
        let h = bounds.size.height.0.ceil() as i32 + 2;
        let rect = RECT {
            left,
            top,
            right: left + w,
            bottom: top + h,
        };
        if left < overlay.left
            || top < overlay.top
            || rect.right > overlay.right
            || rect.bottom > overlay.bottom
        {
            return None;
        }
        s.order = 0;
        s.bounds.origin = gpui::point(
            ScaledPixels(bounds.left().0 - left as f32),
            ScaledPixels(half.ceil() - half),
        );
        s.content_mask.bounds = Bounds::new(
            Default::default(),
            gpui::size(ScaledPixels(w as f32), ScaledPixels(h as f32)),
        );
        Some(Self {
            sprite: s,
            rect,
            phase: step.rem_euclid(PHASES),
        })
    }

    fn storage(&self) -> (u64, u64) {
        let w = (self.rect.right - self.rect.left) as u64;
        let h = (self.rect.bottom - self.rect.top) as u64 * PHASES as u64;
        (
            w * h * 4,
            w.next_multiple_of(16) * h.next_multiple_of(16) * 4,
        )
    }
}

/// Lift only dots that can be placed above every later foreground draw.
/// A marker covered by a tooltip, or clipped at a plot edge, stays in the bitmap.
pub(super) fn split(
    scene: &Scene,
    batches: &[PrimitiveBatch],
    overlay: RECT,
    readouts: &Readouts,
    fresh: &scene_cache::FreshTiles,
) -> Option<(Vec<PrimitiveBatch>, Vec<Dot>)> {
    let mut rest = Vec::new();
    let mut dots = Vec::new();
    if readouts.spare == 0 {
        return None;
    }
    for b in batches {
        let PrimitiveBatch::PolychromeSprites { texture_id, range } = b else {
            rest.push(match b {
                PrimitiveBatch::Quads(r) => PrimitiveBatch::Quads(r.clone()),
                PrimitiveBatch::Underlines(r) => PrimitiveBatch::Underlines(r.clone()),
                PrimitiveBatch::MonochromeSprites { texture_id, range } => {
                    PrimitiveBatch::MonochromeSprites {
                        texture_id: *texture_id,
                        range: range.clone(),
                    }
                }
                PrimitiveBatch::SubpixelSprites { texture_id, range } => {
                    PrimitiveBatch::SubpixelSprites {
                        texture_id: *texture_id,
                        range: range.clone(),
                    }
                }
                _ => return None,
            });
            continue;
        };
        let mut start = range.start;
        for i in range.clone() {
            let sprite = scene.polychrome_sprites[i];
            let Some(dot) = Dot::new(sprite, overlay) else {
                continue;
            };
            if dots.len() == MAX_DOTS
                || fresh.contains(&(sprite.tile.texture_id, sprite.tile.tile_id.0))
            {
                return None;
            }
            if start < i {
                rest.push(PrimitiveBatch::PolychromeSprites {
                    texture_id: *texture_id,
                    range: start..i,
                });
            }
            dots.push((dot, rest.len()));
            start = i + 1;
        }
        if start < range.end {
            rest.push(PrimitiveBatch::PolychromeSprites {
                texture_id: *texture_id,
                range: start..range.end,
            });
        }
    }
    if dots.is_empty() {
        return None;
    }
    let mut local = Scene::default();
    for &(dot, after) in &dots {
        if !scene_cache::local_scene(&mut local, scene, &rest[after..], &[dot.rect])
            || local.batches().next().is_some()
        {
            return None;
        }
    }
    let dots = dots.into_iter().map(|(dot, _)| dot).collect::<Vec<_>>();
    readouts.fits(&dots).then_some((rest, dots))
}

struct Sheet {
    bytes: u64,
    sprite: PolychromeSprite,
    root: IDCompositionVisual,
    image: IDCompositionVisual,
    position: Option<(i32, i32, i32)>,
}

pub(super) struct Readouts {
    parent: IDCompositionVisual,
    factory: ChartSurfaces,
    sheets: Vec<Sheet>,
    spare: u64,
}

impl Readouts {
    fn replaces(&self, dots: &[Dot]) -> bool {
        self.sheets.len() != dots.len()
            || self
                .sheets
                .iter()
                .zip(dots)
                .any(|(s, d)| s.sprite != d.sprite)
    }

    fn fits(&self, dots: &[Dot]) -> bool {
        if !self.replaces(dots) {
            return true;
        }
        // The compositor holds the old visuals through the next commit.
        // Each new surface has a single temporary texture while it is drawn.
        let old = self.sheets.iter().map(|s| s.bytes).sum::<u64>();
        let mut surfaces = 0;
        let mut scratch = 0;
        for dot in dots {
            let (surface, temporary) = dot.storage();
            surfaces += surface;
            scratch = scratch.max(temporary);
        }
        old + surfaces + scratch <= self.spare
    }

    pub(super) fn new(parent: &IDCompositionVisual, factory: &ChartSurfaces, spare: u64) -> Self {
        Self {
            parent: parent.clone(),
            factory: factory.clone(),
            sheets: Vec::new(),
            spare,
        }
    }
    fn sheet(&self, renderer: &mut DirectXRenderer, dot: Dot) -> Result<Sheet> {
        let dev = renderer
            .direct_composition
            .as_ref()
            .context("readout compositor")?
            .comp_device
            .clone();
        let devices = renderer.devices.clone().context("readout device")?;
        let w = dot.rect.right - dot.rect.left;
        let h = dot.rect.bottom - dot.rect.top;
        let mask = RECT {
            left: 0,
            top: 0,
            right: w,
            bottom: h,
        };
        let sheet_bounds = RECT {
            bottom: h * PHASES,
            ..mask
        };
        let mut scene = Scene::default();
        for phase in 0..PHASES {
            let mut s = dot.sprite;
            s.content_mask.bounds.origin.y = ScaledPixels((phase * h) as f32);
            s.bounds.origin.y += ScaledPixels((phase * h) as f32 + phase as f32 / PHASES as f32);
            scene.polychrome_sprites.push(s);
        }
        let batches = scene.batches().collect::<Vec<_>>();
        let scratch = renderer.paint_foreground(&scene, &batches, sheet_bounds, None, None)?;
        let bitmap = self.factory.surface(
            w as u32,
            (h * PHASES) as u32,
            RENDER_TARGET_FORMAT,
            DXGI_ALPHA_MODE_PREMULTIPLIED,
        )?;
        copy_scene(&bitmap, &devices, &scratch.texture, Some(sheet_bounds))?;
        let root = unsafe { dev.CreateVisual()? };
        let image = child(&dev, &root, mask, &bitmap)?;
        unsafe { self.parent.AddVisual(&root, false, None)? };
        Ok(Sheet {
            bytes: dot.storage().0,
            sprite: dot.sprite,
            root,
            image,
            position: None,
        })
    }

    pub(super) fn place(&mut self, renderer: &mut DirectXRenderer, dots: &[Dot]) -> Result<()> {
        // Keep the visual stacking order when overlapping series change.
        if self.replaces(dots) {
            for sheet in self.sheets.drain(..) {
                unsafe { self.parent.RemoveVisual(&sheet.root)? };
            }
            for &dot in dots {
                let sheet = self.sheet(renderer, dot)?;
                self.sheets.push(sheet);
            }
        }
        for (sheet, dot) in self.sheets.iter_mut().zip(dots) {
            let pos = (dot.rect.left, dot.rect.top, dot.phase);
            let old = sheet.position;
            unsafe {
                if old.map(|p| p.0) != Some(pos.0) {
                    sheet.root.SetOffsetX2(pos.0 as f32)?;
                }
                if old.map(|p| p.1) != Some(pos.1) {
                    sheet.root.SetOffsetY2(pos.1 as f32)?;
                }
                if old.map(|p| p.2) != Some(pos.2) {
                    sheet
                        .image
                        .SetOffsetY2((-pos.2 * (dot.rect.bottom - dot.rect.top)) as f32)?;
                }
            }
            sheet.position = Some(pos);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sprite(y: f32) -> PolychromeSprite {
        let bounds = Bounds::new(
            gpui::point(ScaledPixels(30.5), ScaledPixels(y)),
            gpui::size(ScaledPixels(11.), ScaledPixels(11.)),
        );
        PolychromeSprite {
            order: 0,
            pad: PolychromeSprite::STATIC_AREA_FILTER,
            grayscale: false.into(),
            coverage_tint: 0,
            opacity: 1.,
            bounds,
            content_mask: ContentMask { bounds },
            corner_radii: Default::default(),
            tile: AtlasTile {
                texture_id: gpui::AtlasTextureId {
                    index: 0,
                    kind: gpui::AtlasTextureKind::Polychrome,
                },
                tile_id: gpui::TileId(0),
                padding: 0,
                bounds: Default::default(),
            },
        }
    }

    #[::core::prelude::v1::test]
    fn a_sample_jump_does_not_promote_the_previous_chart_tile_on_warp() {
        let mut motion = ChartMotion::default();
        let mut scene = Scene::default();
        let mut image = sprite(20.);
        image.pad = PolychromeSprite::IN_SCENE_AREA_FILTER;
        let mut moved = |x, sample_only| {
            scene.clear();
            scene.sample_only_charts = sample_only;
            image.bounds.origin.x = ScaledPixels(x);
            scene.polychrome_sprites.push(image);
            motion.observe(&scene, true);
            motion.recent()
        };
        assert!(!moved(30., false));
        assert!(moved(29., false));
        assert!(!moved(28., true));
        assert!(!moved(27., true));
        // The first moving frame starts a fresh observation, even on the same tile.
        assert!(!moved(26., false));
        assert!(moved(25., false));
    }

    #[::core::prelude::v1::test]
    fn sheet_phases_reproduce_the_marker_on_both_sides_of_a_pixel_boundary() {
        let overlay = RECT {
            left: 0,
            top: 0,
            right: 120,
            bottom: 120,
        };
        for step in 0..PHASES * 2 {
            let marker = sprite(30.5 + step as f32 / PHASES as f32);
            let d = Dot::new(marker, overlay).unwrap();
            assert_eq!(
                d.rect.left as f32 + d.sprite.bounds.left().0,
                marker.bounds.left().0
            );
            assert_eq!(
                d.rect.top as f32 + d.sprite.bounds.top().0 + d.phase as f32 / PHASES as f32,
                marker.bounds.top().0
            );
            assert_eq!(d.storage(), (4_992, 7_168));
        }
        assert!(Dot::new(sprite(30.53), overlay).is_none());
        // The ink fits but the transparent guard row would extend the group.
        assert!(
            Dot::new(
                sprite(30.5),
                RECT {
                    bottom: 42,
                    ..overlay
                }
            )
            .is_none()
        );
    }
}
