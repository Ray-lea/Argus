//! Argus patch: subpixel glyphs on a window with a backdrop behind it.
//!
//! A subpixel glyph is blended by colour channel and a translucent window has
//! one alpha for a pixel: its edges let through a different share of the
//! backdrop in each channel, which the compositor cannot show. Where the
//! colour of the backdrop is known beforehand
//! (`PlatformWindow::set_subpixel_backdrop`), the glyphs of a batch are drawn
//! as on an opaque window of that colour:
//!
//! 1. the pixels under them take the share of the backdrop their alpha lets
//!    through, `backdrop * (1 - alpha)`, and so the colours the compositor
//!    would show;
//! 2. the glyphs are blended by channel, as on an opaque window, and give
//!    each pixel an alpha too: the largest of the three coverages;
//! 3. the pixels give back what their alpha, now higher, still lets through.
//!
//! The compositor then shows what an opaque window with that background
//! would, where the backdrop has the colour expected. Elsewhere a pixel
//! differs by the backdrop's difference times `coverage - largest coverage`,
//! on the edges of a stroke only (argus_subpixel_backdrop.hlsl).
//!
//! Steps 1 and 3 must reach a pixel once, however many glyphs overlap there,
//! so they are drawn over the cells of a grid the glyphs touch and not over
//! the glyphs. They cancel on a pixel no glyph changed, to the last bit: the
//! share added is a whole number of levels of an integer colour, never half a
//! level between two (255 is odd), and the same number is taken back.
use super::*;

/// The side of a grid cell, in device pixels.
const CELL: f32 = 16.;
/// Cells are counted from the first one a batch touches; a batch reaching
/// farther than this many is clamped, as nothing is drawn so far away.
const MAX_CELLS: i32 = 2048;

/// The colour expected behind the window and what draws glyphs against it.
#[derive(Default)]
pub(super) struct SubpixelBackdrop {
    /// `0xff` above the colour's red, green and blue bytes, as the shaders
    /// read it; zero when there is no colour to expect.
    color: u32,
    /// Made for a device when a glyph is first drawn with it.
    pass: Option<(ID3D11Device, Pass)>,
    cells: Cells,
}

struct Pass {
    /// Fills a cell with the backdrop's colour.
    fragment: ID3D11PixelShader,
    /// `target + backdrop * (1 - target alpha)`, the alpha left as it is.
    lend: ID3D11BlendState,
    /// `target - backdrop * (1 - target alpha)`, the alpha left as it is.
    take_back: ID3D11BlendState,
    /// The blend of subpixel sprites, with the alpha of ordinary source-over.
    glyphs: ID3D11BlendState,
    /// The cells of a batch, as sprites: the glyphs' vertex shader places them.
    instances: StructuredBuffer<SubpixelSprite>,
}

impl SubpixelBackdrop {
    /// What `GlobalParams::subpixel_backdrop` holds.
    pub(super) fn packed(&self) -> u32 {
        self.color
    }

    pub(super) fn expected(&self) -> bool {
        self.color != 0
    }

    /// Drops what was made for the device being replaced.
    pub(super) fn release_device(&mut self) {
        self.pass = None;
    }
}

fn pack(color: Option<Rgba>) -> u32 {
    let byte = |channel: f32| (channel.clamp(0., 1.) * 255.).round() as u32;
    color.map_or(0, |c| {
        0xff00_0000 | byte(c.r) << 16 | byte(c.g) << 8 | byte(c.b)
    })
}

fn blend_state(
    device: &ID3D11Device,
    set: impl FnOnce(&mut D3D11_RENDER_TARGET_BLEND_DESC),
) -> Result<ID3D11BlendState> {
    let mut desc = D3D11_BLEND_DESC::default();
    let target = &mut desc.RenderTarget[0];
    target.BlendEnable = true.into();
    target.BlendOp = D3D11_BLEND_OP_ADD;
    target.BlendOpAlpha = D3D11_BLEND_OP_ADD;
    target.SrcBlendAlpha = D3D11_BLEND_ZERO;
    target.DestBlendAlpha = D3D11_BLEND_ONE;
    set(target);
    let mut state = None;
    unsafe { device.CreateBlendState(&desc, Some(&mut state))? };
    state.context("subpixel backdrop blend state")
}

impl Pass {
    fn new(device: &ID3D11Device) -> Result<Self> {
        let fragment = RawShaderBytes::new(ShaderModule::SubpixelBackdrop, ShaderTarget::Fragment)?;
        let colour_only =
            D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8 & !D3D11_COLOR_WRITE_ENABLE_ALPHA.0 as u8;
        Ok(Self {
            fragment: create_fragment_shader(device, fragment.as_bytes())?,
            lend: blend_state(device, |target| {
                target.SrcBlend = D3D11_BLEND_INV_DEST_ALPHA;
                target.DestBlend = D3D11_BLEND_ONE;
                target.RenderTargetWriteMask = colour_only;
            })?,
            take_back: blend_state(device, |target| {
                target.BlendOp = D3D11_BLEND_OP_REV_SUBTRACT;
                target.SrcBlend = D3D11_BLEND_INV_DEST_ALPHA;
                target.DestBlend = D3D11_BLEND_ONE;
                target.RenderTargetWriteMask = colour_only;
            })?,
            glyphs: blend_state(device, |target| {
                target.SrcBlend = D3D11_BLEND_SRC1_COLOR;
                target.DestBlend = D3D11_BLEND_INV_SRC1_COLOR;
                target.SrcBlendAlpha = D3D11_BLEND_ONE;
                target.DestBlendAlpha = D3D11_BLEND_INV_SRC_ALPHA;
                target.RenderTargetWriteMask = D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8;
            })?,
            instances: StructuredBuffer::new(device, "subpixel_backdrop_cells", 64)?,
        })
    }
}

/// The grid cells the sprites of a batch touch, joined into rectangles.
#[derive(Default)]
struct Cells {
    /// A bit for a cell, a row of the grid after another.
    marks: Vec<u64>,
    /// The runs of marked cells of the row above, each with its rectangle.
    above: Vec<(i32, i32, usize)>,
    row: Vec<(i32, i32, usize)>,
    sprites: Vec<SubpixelSprite>,
}

impl Cells {
    /// Covers `sprites` with rectangles of whole cells, none over another.
    fn cover(&mut self, sprites: &[SubpixelSprite]) -> &[SubpixelSprite] {
        self.sprites.clear();
        // A sprite draws the pixels whose centres its bounds and mask hold;
        // a pixel more on each side costs nothing where no glyph is.
        let reach = |s: &SubpixelSprite| {
            let ink = scene_cache::glyph_bounds(s.bounds, s.transformation)
                .intersect(&s.content_mask.bounds);
            (!ink.is_empty()).then(|| {
                let cell = |edge: f32| (edge / CELL).clamp(-1., 1e6) as i32;
                (
                    cell((ink.left().0 - 1.).floor()),
                    cell((ink.top().0 - 1.).floor()),
                    cell((ink.right().0 + 1.).ceil()) + 1,
                    cell((ink.bottom().0 + 1.).ceil()) + 1,
                )
            })
        };
        let (mut left, mut top, mut right, mut bottom) = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
        for (x0, y0, x1, y1) in sprites.iter().filter_map(reach) {
            left = left.min(x0);
            top = top.min(y0);
            right = right.max(x1);
            bottom = bottom.max(y1);
        }
        if left >= right || top >= bottom {
            return &self.sprites;
        }
        let columns = (right - left).min(MAX_CELLS);
        let rows = (bottom - top).min(MAX_CELLS);
        let words = (columns as usize).div_ceil(64);
        self.marks.clear();
        self.marks.resize(words * rows as usize, 0);
        for (x0, y0, x1, y1) in sprites.iter().filter_map(reach) {
            let (x0, x1) = ((x0 - left).min(columns), (x1 - left).min(columns));
            for y in (y0 - top).min(rows)..(y1 - top).min(rows) {
                let row = &mut self.marks[y as usize * words..][..words];
                for x in x0..x1 {
                    row[x as usize / 64] |= 1 << (x % 64);
                }
            }
        }
        let template = sprites[0];
        self.above.clear();
        for y in 0..rows {
            let marks = &self.marks[y as usize * words..][..words];
            let marked = |x: i32| x < columns && marks[x as usize / 64] >> (x % 64) & 1 == 1;
            self.row.clear();
            let mut x = 0;
            while x < columns {
                if !marked(x) {
                    x += 1;
                    continue;
                }
                let start = x;
                while marked(x) {
                    x += 1;
                }
                // A run under the same run grows that one's rectangle.
                let index = match self.above.iter().find(|run| (run.0, run.1) == (start, x)) {
                    Some(&(_, _, index)) => {
                        self.sprites[index].bounds.size.height.0 += CELL;
                        index
                    }
                    None => {
                        let bounds = Bounds {
                            origin: point(
                                ScaledPixels((left + start) as f32 * CELL),
                                ScaledPixels((top + y) as f32 * CELL),
                            ),
                            size: size(ScaledPixels((x - start) as f32 * CELL), ScaledPixels(CELL)),
                        };
                        self.sprites.push(SubpixelSprite {
                            bounds,
                            transformation: TransformationMatrix::unit(),
                            ..template
                        });
                        self.sprites.len() - 1
                    }
                };
                self.row.push((start, x, index));
            }
            std::mem::swap(&mut self.above, &mut self.row);
        }
        // Clipped by their own bounds only.
        for sprite in &mut self.sprites {
            sprite.content_mask.bounds = sprite.bounds;
        }
        &self.sprites
    }
}

impl DirectXRenderer {
    /// Sets the colour expected behind the window, `None` for none. Frames
    /// kept for partial paints were drawn against the last one.
    pub(crate) fn set_subpixel_backdrop(&mut self, color: Option<Rgba>) {
        let color = pack(color);
        if self.subpixel_backdrop.color == color {
            return;
        }
        self.subpixel_backdrop.color = color;
        if let Some(resources) = &mut self.resources {
            resources.forget();
        }
        if let Some(composition) = &mut self.direct_composition {
            composition.charts.invalidate_frame_cache();
        }
    }

    /// Draws the subpixel sprites of a batch, which begins at `start` of the
    /// instances, against the colour expected behind the window:
    /// `draw_subpixel_sprites_fast` where there is one. Leaves a fragment
    /// shader, a blend and instances of its own bound.
    pub(super) fn draw_subpixel_sprites_on_backdrop(
        &mut self,
        texture_view: Option<[Option<ID3D11ShaderResourceView>; 1]>,
        sprites: &[SubpixelSprite],
        start: usize,
    ) -> Result<()> {
        let Some(texture_view) = texture_view else {
            return Ok(());
        };
        if sprites.is_empty() {
            return Ok(());
        }
        let devices = self.devices.as_ref().context("devices missing")?;
        let context = &devices.device_context;
        let backdrop = &mut self.subpixel_backdrop;
        if backdrop
            .pass
            .as_ref()
            .is_none_or(|(device, _)| *device != devices.device)
        {
            backdrop.pass = Some((devices.device.clone(), Pass::new(&devices.device)?));
        }
        let (_, pass) = backdrop.pass.as_mut().context("pass missing")?;
        let cells = backdrop.cells.cover(sprites);
        if !cells.is_empty() {
            pass.instances.write(&devices.device, context, cells)?;
        }
        let pipeline = &self.pipelines.subpixel_sprites;
        let batch_params = &self.globals.batch_params;
        let fill = |blend: &ID3D11BlendState| -> Result<()> {
            if cells.is_empty() {
                return Ok(());
            }
            batch_params.bind_within(context, 0)?;
            unsafe {
                context.VSSetShaderResources(0, Some(&texture_view));
                context.VSSetShaderResources(1, Some(slice::from_ref(&pass.instances.view)));
                context.OMSetDepthStencilState(&pipeline.depth_stencil_state, 0);
                context.VSSetShader(&pipeline.vertex, None);
                context.PSSetShader(&pass.fragment, None);
                context.OMSetBlendState(blend, None, 0xFFFFFFFF);
                context.DrawInstanced(4, cells.len() as u32, 0, 0);
            }
            Ok(())
        };
        fill(&pass.lend)?;
        pipeline.draw_cached_texture(
            context,
            &texture_view,
            batch_params,
            start as u32,
            sprites.len() as u32,
            Some(&pass.glyphs),
            true,
        )?;
        fill(&pass.take_back)?;
        pipeline
            .draw_calls
            .set(pipeline.draw_calls.get().wrapping_add(2));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sprite(left: f32, top: f32, width: f32, height: f32) -> SubpixelSprite {
        let bounds = Bounds {
            origin: point(ScaledPixels(left), ScaledPixels(top)),
            size: size(ScaledPixels(width), ScaledPixels(height)),
        };
        SubpixelSprite {
            order: 1,
            pad: 0,
            tile: AtlasTile {
                texture_id: AtlasTextureId {
                    index: 0,
                    kind: AtlasTextureKind::Subpixel,
                },
                tile_id: TileId(1),
                padding: 0,
                bounds: Bounds::default(),
            },
            bounds,
            content_mask: ContentMask { bounds },
            color: Hsla::default(),
            transformation: TransformationMatrix::unit(),
        }
    }

    // `super::*` brings in `gpui::test`.
    #[core::prelude::v1::test]
    fn cells_cover_every_sprite_and_never_overlap() {
        let sprites = [
            sprite(3., 5., 9., 14.),
            // Overlaps the first and crosses a cell boundary.
            sprite(10., 6., 9., 14.),
            sprite(200., 40., 7., 30.),
            // Wholly outside its mask: nothing to cover.
            SubpixelSprite {
                content_mask: ContentMask {
                    bounds: Bounds::default(),
                },
                ..sprite(500., 500., 8., 8.)
            },
        ];
        let mut cells = Cells::default();
        let cover = cells.cover(&sprites).to_vec();
        for s in &sprites[..3] {
            let held: f32 = cover
                .iter()
                .map(|c| {
                    let shared = c.bounds.intersect(&s.bounds);
                    shared.size.width.0.max(0.) * shared.size.height.0.max(0.)
                })
                .sum();
            assert_eq!(held, s.bounds.size.width.0 * s.bounds.size.height.0);
        }
        for (i, a) in cover.iter().enumerate() {
            assert_eq!(a.content_mask.bounds, a.bounds);
            for b in &cover[i + 1..] {
                assert!(a.bounds.intersect(&b.bounds).is_empty(), "{a:?} {b:?}");
            }
        }
        assert!(cover.iter().all(|c| c.bounds.right().0 < 300.));
        // The rows of cells under the third sprite are one rectangle.
        assert_eq!(cover.iter().filter(|c| c.bounds.left().0 >= 192.).count(), 1);
    }
}
