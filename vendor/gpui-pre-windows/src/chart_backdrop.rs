//! Find strips of horizontally identical backdrop pixels before caching a moving chart.
use super::*;
use std::collections::{BTreeMap, BTreeSet};
use std::task::Poll;
#[path = "chart_backdrop_rows.rs"]
mod rows;

const MAX_STRIPS: usize = 48;
const MAX_SHEET_WIDTH: u32 = 16384;
type ColumnRuns = BTreeMap<usize, (Columns, Option<Columns>)>;

pub(super) struct Columns {
    pub rect: RECT,
    pub runs: Vec<RECT>,
    exceptions: Vec<RECT>,
    bands: Vec<Vec<RECT>>,
}

#[derive(Default)]
pub(super) struct Plan {
    pub strips: Vec<Strip>,
    pub corrections: Vec<Strip>,
}

impl Plan {
    pub fn clips(&self) -> usize {
        self.strips.len() + usize::from(!self.corrections.is_empty())
    }

    pub fn bytes(&self, height: u64) -> u64 {
        let packed: u64 = self.strips.iter().map(|s| u64::from(s.width)).sum();
        let mut bytes = packed * height * 4;
        if let Some(first) = self.strips.first()
            && let Some(last) = self.strips.last()
            && first.clip.top != last.clip.top
        {
            let stored_height = (last.clip.bottom - first.clip.top) as u64;
            bytes = self
                .strips
                .iter()
                .map(|s| u64::from(s.width) * (s.clip.bottom - s.clip.top) as u64 * 4)
                .sum::<u64>()
                + packed * height.saturating_sub(stored_height) * 4;
        }
        if let Some(base) = self.strips.first() {
            // Reserve padded updates, including tiles straddled by a column.
            for s in &self.corrections {
                let start = (s.clip.left - base.clip.left) as u64 * u64::from(s.stride);
                let end = (start + u64::from(s.width)).next_multiple_of(128);
                bytes += (end - start / 128 * 128) * height.next_multiple_of(64) * 4;
            }
        }
        bytes
    }
}

#[derive(Default)]
pub(super) struct ImagePlans {
    pub images: BTreeMap<usize, Plan>,
    pub bytes: u64,
    pub untrimmed: u64,
    pub clips: usize,
    pub sparse_images: usize,
}

impl ImagePlans {
    pub fn pack(
        regions: &ColumnRuns,
        scene: &Scene,
        dynamic: &BTreeSet<usize>,
        prefix_only: bool,
        sparse_supported: bool,
        available_bytes: u64,
    ) -> Option<Self> {
        let mut result = Self::default();
        let columns = || {
            regions
                .iter()
                .filter(|(i, _)| !dynamic.contains(*i))
                .map(|(&i, (with_ink, prefix))| {
                    (
                        i,
                        if prefix_only {
                            prefix.as_ref().unwrap_or(with_ink)
                        } else {
                            with_ink
                        },
                    )
                })
        };
        let heights = |i: usize, columns: &Columns| {
            let b = scene.polychrome_sprites[i].bounds;
            (
                (columns.rect.bottom - columns.rect.top) as u64,
                ((b.bottom().0 - 0.5).ceil() - (b.top().0 - 0.5).ceil()) as u64,
            )
        };
        // With two source texels per screen pixel the box filter is piecewise
        // linear between half-pixel phases. A native-density chart has its
        // knots at texel centres, one per pixel. Bound the sheets of large plots
        // and grids together; the thin stroke and dense-column paths stay finer.
        let large = columns()
            .map(|(_, c)| {
                u64::from((c.rect.right - c.rect.left) as u32)
                    * u64::from((c.rect.bottom - c.rect.top) as u32)
            })
            .sum::<u64>()
            >= 1024 * 1024;
        for (i, columns) in columns() {
            let sprite = &scene.polychrome_sprites[i];
            let b = sprite.bounds;
            let (h, full_h) = heights(i, columns);
            let native = (b.size.width.0 - sprite.tile.bounds.size.width.0 as f32).abs() < 0.01;
            let clip = sprite.content_mask.bounds.size;
            let samples = if native && (large || clip.width.0 * clip.height.0 >= 256. * 256.) {
                1
            } else if large {
                2
            } else {
                4
            };
            // Thin strokes get eight horizontal phases when the sheets fit.
            let strips = if h <= 16 {
                pack(&columns.runs, b, 8).or_else(|| pack(&columns.runs, b, 4))
            } else {
                pack(&columns.runs, b, samples)
            };
            let mut plan = strips.map(|strips| Plan {
                strips,
                corrections: Vec::new(),
            });
            // Vertical grid rules separate many stretches of exactly the same
            // backdrop. Share their scrolling sheet instead of repeating the
            // travel margin on both ends of each stretch.
            if large
                && h > 16
                && columns.runs.len() >= 5
                && let Some(shared) = columns.shared(b, samples)
                && plan.as_ref().is_none_or(|p| shared.bytes(h) < p.bytes(h))
            {
                plan = Some(shared);
            }
            let plan = plan?;
            result.bytes += plan.bytes(h);
            result.untrimmed += plan.bytes(full_h);
            result.clips += plan.clips();
            result.images.insert(i, plan);
        }
        if result.clips > 128 && sparse_supported {
            for (i, columns) in columns() {
                let plan = result.images.get_mut(&i)?;
                if plan.clips() < 5 {
                    continue;
                }
                let samples = plan
                    .strips
                    .iter()
                    .find(|s| s.stride == 0)
                    .map_or(4, |s| s.samples);
                let Some(sparse) = columns.sparse(scene.polychrome_sprites[i].bounds, samples)
                else {
                    continue;
                };
                let (h, full_h) = heights(i, columns);
                let next = result.bytes - plan.bytes(h) + sparse.bytes(h);
                if next > result.bytes && (large || next > available_bytes) {
                    continue;
                }
                result.bytes = next;
                result.untrimmed = result.untrimmed - plan.bytes(full_h) + sparse.bytes(full_h);
                result.clips = result.clips - plan.clips() + sparse.clips();
                *plan = sparse;
                result.sparse_images += 1;
            }
        }
        Some(result)
    }
}

fn reference_x(rect: RECT) -> i32 {
    rect.left + (rect.right - rect.left) / 11
}

#[derive(Clone, Copy)]
pub(super) struct Strip {
    pub clip: RECT,
    pub first: i32,
    pub width: u32,
    pub top: i32,
    pub column: i32,
    /// Horizontal phases per device pixel in the filtered bitmap.
    pub samples: u32,
    /// Eighth-pixel phases stored for a dense strip; zero for a uniform span.
    pub stride: u32,
}

impl Strip {
    pub fn new(clip: RECT, bounds: Bounds<ScaledPixels>, samples: u32) -> Option<Self> {
        // Leave room for about two samples of a 60-sample chart. Larger moves
        // use the normal scene until the next cache is ready.
        let guard = samples as i32 * (bounds.size.width.0 / 32.).ceil().clamp(8., 128.) as i32 + 2;
        Self::with_margins(clip, bounds, samples, guard, guard)
    }

    fn with_margins(
        clip: RECT,
        bounds: Bounds<ScaledPixels>,
        samples: u32,
        before: i32,
        after: i32,
    ) -> Option<Self> {
        let left = bounds.left().0;
        let first =
            (((clip.left as f32 - left) * samples as f32).floor() as i32).checked_sub(before)?;
        let end =
            (((clip.right as f32 - left) * samples as f32).ceil() as i32).checked_add(after)?;
        let width = u32::try_from(end.checked_sub(first)?).ok()?;
        (width > 0 && width <= MAX_SHEET_WIDTH).then_some(Self {
            clip,
            first,
            width,
            top: (bounds.top().0 - 0.5).ceil() as i32,
            column: clip.left,
            samples,
            stride: 0,
        })
    }

    pub fn phase(self, left: f32) -> f32 {
        (self.clip.left as f32 + 0.5 - left) * 8. - self.first as f32
    }

    pub fn block_pitch(self) -> u32 {
        (self.clip.right - self.clip.left) as u32 + 2
    }

    pub fn block_phase(self, phase: f32) -> (u32, f32) {
        let max_k0 = self.stride.saturating_sub(2);
        let k0 = phase.floor().clamp(0., max_k0 as f32) as u32;
        (k0, (phase - k0 as f32).clamp(0., 1.))
    }

    pub fn block_offset_x(self, sheet_x: u32, phase: u32) -> f32 {
        (self.clip.left - (sheet_x + phase * self.block_pitch() + 1) as i32) as f32
    }

    pub fn fits(self, bounds: Bounds<ScaledPixels>) -> bool {
        let left = bounds.left().0;
        self.top == (bounds.top().0 - 0.5).ceil() as i32
            && if self.stride > 0 {
                (1.0..=self.stride as f32 - 2.).contains(&self.phase(left))
            } else {
                (self.clip.left as f32 - left) * self.samples as f32 >= (self.first + 2) as f32
                    && (self.clip.right as f32 - left) * self.samples as f32
                        <= self.first as f32 + self.width as f32 - 2.
            }
    }
}

fn push_lanes(
    rect: RECT,
    bounds: Bounds<ScaledPixels>,
    guard_columns: u32,
    result: &mut Vec<Strip>,
) -> Option<()> {
    // Keep a sample interval ahead and a smaller margin for corrections.
    // The power-of-two stride keeps the sparse-column offset exact at high DPI.
    let travel = 8 * (bounds.size.width.0 / 48.).ceil().clamp(2., 128.) as u32;
    let stride = (travel + 16).next_power_of_two();
    let max_columns = (MAX_SHEET_WIDTH / stride)
        .checked_sub(guard_columns)
        .filter(|&n| n > 0)?;
    let guard = (stride / 4).min(stride - travel - 2) as i32;
    let anchor = bounds.left().0.round();
    let mut left = rect.left;
    while left < rect.right {
        let right = rect.right.min(left + max_columns as i32);
        let source = ((left as f32 + 0.5 - anchor) * 8.) as i32;
        result.push(Strip {
            clip: RECT {
                left,
                right,
                ..rect
            },
            first: source.checked_sub(guard)?,
            width: ((right - left) as u32 + guard_columns) * stride,
            top: (bounds.top().0 - 0.5).ceil() as i32,
            column: left,
            samples: 8,
            stride,
        });
        left = right;
    }
    Some(())
}

fn append_lanes(rect: RECT, bounds: Bounds<ScaledPixels>, result: &mut Vec<Strip>) -> Option<()> {
    // Pad each 1:1 phase block by one neighbor column on either side so scaled
    // DWM composition never interpolates across adjacent phase blocks.
    push_lanes(rect, bounds, 2, result)
}

/// Dense glyph edges share a clip. Each eighth-pixel curve phase stores a
/// contiguous 1:1 block of screen columns over their actual background.
pub(super) fn pack(
    runs: &[RECT],
    bounds: Bounds<ScaledPixels>,
    samples: u32,
) -> Option<Vec<Strip>> {
    let mut result = Vec::new();
    let mut remaining = runs;
    while let Some(first) = remaining.first() {
        let narrow = remaining
            .iter()
            .take_while(|r| r.right - r.left < 8)
            .count();
        if narrow < 2 {
            result.push(Strip::new(*first, bounds, samples)?);
            remaining = &remaining[1..];
        } else {
            append_lanes(
                RECT {
                    right: remaining[narrow - 1].right,
                    ..*first
                },
                bounds,
                &mut result,
            )?;
            remaining = &remaining[narrow..];
        }
        if result.len() > MAX_STRIPS {
            return None;
        }
    }
    Some(result)
}

impl Columns {
    /// Draw the reference column's sheet across the chart, then cover each
    /// differing run with its own opaque strip. The scan verified that every
    /// column of a run has identical pixels, including foreground ink.
    fn shared(&self, bounds: Bounds<ScaledPixels>, samples: u32) -> Option<Plan> {
        let mut base = Strip::new(self.rect, bounds, samples)?;
        base.column = reference_x(self.rect);
        let mut strips = vec![base];
        // A live chart advances to the right in source coordinates. Keep a
        // sample interval ahead of each narrow rule, as the phase lanes do,
        // and a couple of screen pixels behind for fractional positioning.
        // fits() sends larger jumps in either direction through a full paint.
        let before = 2 * samples as i32 + 2;
        let after = (bounds.size.width.0 / 48.).ceil().clamp(2., 128.) as i32 * samples as i32 + 2;
        for exception in &self.exceptions {
            let first = self.runs.partition_point(|r| r.right <= exception.left);
            let end = self.runs.partition_point(|r| r.left < exception.right);
            if strips.len() + end - first > MAX_STRIPS {
                return None;
            }
            for &run in &self.runs[first..end] {
                strips.push(Strip::with_margins(run, bounds, samples, before, after)?);
            }
        }
        Some(Plan {
            strips,
            corrections: Vec::new(),
        })
    }

    /// One moving opaque chart covers the common background. A virtual
    /// surface stores only the fixed columns whose actual pixels differ.
    pub fn sparse(&self, bounds: Bounds<ScaledPixels>, samples: u32) -> Option<Plan> {
        let columns: i32 = self.exceptions.iter().map(|r| r.right - r.left).sum();
        if columns == 0 || columns * 4 > self.rect.right - self.rect.left {
            return None;
        }
        let mut base = Strip::new(self.rect, bounds, samples)?;
        base.column = reference_x(self.rect);
        let mut corrections = Vec::new();
        for &rect in &self.exceptions {
            push_lanes(rect, bounds, 0, &mut corrections)?;
        }
        Some(Plan {
            strips: vec![base],
            corrections,
        })
    }
}

/// Pack adjacent strips at their original sampling density. A plain
/// transparent sprite uses one sheet with no backdrop strips.
pub(super) fn sheets(strips: &[Strip]) -> Vec<&[Strip]> {
    let mut sheets = Vec::new();
    let mut first = 0;
    let mut width = 0;
    for (i, strip) in strips.iter().enumerate() {
        if width + strip.width > MAX_SHEET_WIDTH
            || strip.clip.top != strips[first].clip.top
            || strip.clip.bottom != strips[first].clip.bottom
        {
            sheets.push(&strips[first..i]);
            first = i;
            width = 0;
        }
        width += strip.width;
    }
    sheets.push(&strips[first..]);
    sheets
}

pub(super) struct ScanPool {
    width: u32,
    height: u32,
    texture: ID3D11Texture2D,
    rtv: Option<ID3D11RenderTargetView>,
    readback: ID3D11Texture2D,
}

pub(super) struct Scan {
    pub key: FrameKey,
    pub prefix_generation: u64,
    pub regions: Vec<(usize, RECT)>,
    pub with_foreground: bool,
    band_height: u32,
    readback: ID3D11Texture2D,
}

// One output row per band, packed consecutively for each chart. Bound the
// extra readback rows when several tall plots are visible.
fn scan_band_height(regions: &[(usize, RECT)], width: u32) -> u32 {
    let row_budget = ((1 << 20) / width).min(MAX_SHEET_WIDTH);
    let bands_per_chart = (row_budget / regions.len() as u32).max(1);
    regions
        .iter()
        .map(|(_, r)| ((r.bottom - r.top) as u32).div_ceil(bands_per_chart))
        .max()
        .unwrap_or(0)
        .max(16)
}

fn scan_bands(r: RECT, band_height: u32) -> u32 {
    ((r.bottom - r.top) as u32).div_ceil(band_height)
}

/// Fold the flags from every band of one chart, skipping mapped row padding.
fn column_flags<'a>(
    data: &'a [u8],
    pitch: usize,
    width: usize,
    scratch: &'a mut Vec<u8>,
) -> &'a [u8] {
    if data.len() == width {
        return data;
    }
    scratch.clear();
    scratch.extend_from_slice(&data[..width]);
    for band in data.chunks(pitch).skip(1) {
        for (flag, &part) in scratch.iter_mut().zip(band) {
            *flag |= part;
        }
    }
    scratch
}

impl Scan {
    #[allow(clippy::too_many_arguments)]
    pub fn start(
        key: FrameKey,
        prefix_generation: u64,
        regions: Vec<(usize, RECT)>,
        devices: &DirectXRendererDevices,
        filter: &Filter,
        prefix: &ID3D11ShaderResourceView,
        foreground: Option<&ID3D11ShaderResourceView>,
        foreground_origin: POINT,
        pool: &mut Option<ScanPool>,
    ) -> Result<Self> {
        let width = regions
            .iter()
            .map(|(_, r)| (r.right - r.left) as u32)
            .max()
            .context("empty chart scan")?;
        let band_height = scan_band_height(&regions, width);
        let height = regions
            .iter()
            .map(|(_, r)| scan_bands(*r, band_height))
            .sum();
        let ctx = &devices.device_context;
        unsafe {
            let reuse = pool.as_ref().is_some_and(|p| {
                p.width >= width
                    && p.height >= height
                    && p.width <= width.saturating_mul(2).max(256)
                    && p.height <= height.saturating_mul(2).max(16)
            });
            if !reuse {
                let alloc_w = width.next_multiple_of(64);
                let alloc_h = height.max(8);
                let desc = D3D11_TEXTURE2D_DESC {
                    Width: alloc_w,
                    Height: alloc_h,
                    MipLevels: 1,
                    ArraySize: 1,
                    Format: DXGI_FORMAT_R8_UNORM,
                    SampleDesc: DXGI_SAMPLE_DESC {
                        Count: 1,
                        Quality: 0,
                    },
                    Usage: D3D11_USAGE_DEFAULT,
                    BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
                    ..Default::default()
                };
                let mut texture = None;
                devices
                    .device
                    .CreateTexture2D(&desc, None, Some(&mut texture))?;
                let texture = texture.context("chart column flags")?;
                let mut rtv = None;
                devices
                    .device
                    .CreateRenderTargetView(&texture, None, Some(&mut rtv))?;
                let mut readback = None;
                devices.device.CreateTexture2D(
                    &D3D11_TEXTURE2D_DESC {
                        Usage: D3D11_USAGE_STAGING,
                        BindFlags: 0,
                        CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                        ..desc
                    },
                    None,
                    Some(&mut readback),
                )?;
                let readback = readback.context("chart column readback")?;
                *pool = Some(ScanPool {
                    width: alloc_w,
                    height: alloc_h,
                    texture,
                    rtv,
                    readback,
                });
            }
            let pooled = pool.as_ref().context("chart scan pool")?;
            let texture = &pooled.texture;
            let readback = pooled.readback.clone();
            ctx.OMSetRenderTargets(Some(std::slice::from_ref(&pooled.rtv)), None);
            ctx.OMSetBlendState(None, None, u32::MAX);
            ctx.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
            ctx.VSSetShader(&filter.vertex, None);
            ctx.PSSetShader(&filter.columns, None);
            ctx.PSSetShaderResources(2, Some(&[Some(prefix.clone())]));
            ctx.PSSetShaderResources(3, Some(&[foreground.cloned()]));
            ctx.PSSetConstantBuffers(2, Some(&[Some(filter.params.clone())]));
            let draw: Result<()> = (|| {
                let mut first_row = 0;
                for (_, r) in &regions {
                    let bands = scan_bands(*r, band_height);
                    let mut params = [0i32; 16];
                    params[..4].copy_from_slice(&[
                        r.left,
                        r.top,
                        r.right - r.left,
                        r.bottom - r.top,
                    ]);
                    params[4] = band_height as i32;
                    params[5] = first_row as i32;
                    params[8] = reference_x(*r);
                    params[11] = if foreground.is_some() { i32::MIN } else { 0 };
                    params[12] = foreground_origin.x;
                    params[13] = foreground_origin.y;
                    update_buffer(ctx, &filter.params, &params)?;
                    ctx.RSSetViewports(Some(&[viewport(
                        0.,
                        first_row as f32,
                        (r.right - r.left) as u32,
                        bands,
                    )]));
                    draw_filter_quad(ctx);
                    first_row += bands;
                }
                Ok(())
            })();
            ctx.PSSetShaderResources(2, Some(&[None]));
            ctx.PSSetShaderResources(3, Some(&[None]));
            ctx.OMSetRenderTargets(None, None);
            draw?;
            let copy_box = D3D11_BOX {
                left: 0,
                top: 0,
                front: 0,
                right: width,
                bottom: height,
                back: 1,
            };
            ctx.CopySubresourceRegion(&readback, 0, 0, 0, 0, texture, 0, Some(&copy_box));
            Ok(Self {
                key,
                prefix_generation,
                regions,
                with_foreground: foreground.is_some(),
                band_height,
                readback,
            })
        }
    }

    pub fn poll(
        &self,
        ctx: &ID3D11DeviceContext,
        retain_bands: bool,
    ) -> Result<Poll<Option<ColumnRuns>>> {
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        unsafe {
            match ctx.Map(
                &self.readback,
                0,
                D3D11_MAP_READ,
                D3D11_MAP_FLAG_DO_NOT_WAIT.0 as u32,
                Some(&mut mapped),
            ) {
                Ok(()) => {}
                Err(e) if e.code() == DXGI_ERROR_WAS_STILL_DRAWING => return Ok(Poll::Pending),
                Err(e) => return Err(e.into()),
            }
            let pitch = mapped.RowPitch as usize;
            let mut first_row = 0;
            let mut scratch = Vec::new();
            let result = self
                .regions
                .iter()
                .map(|&(index, r)| {
                    let bands = scan_bands(r, self.band_height) as usize;
                    let width = (r.right - r.left) as usize;
                    let data = std::slice::from_raw_parts(
                        mapped.pData.cast::<u8>().add(first_row * pitch),
                        (bands - 1) * pitch + width,
                    );
                    first_row += bands;
                    let flags = column_flags(data, pitch, width, &mut scratch);
                    let (mut inline, mut bare) = placements(r, flags, self.with_foreground)?;
                    if retain_bands {
                        // Each bare-prefix change also sets the inline change bit in
                        // the shader. If their full column runs match, inline bands
                        // are conservative for a later prefix-only scan reuse.
                        rows::scan(&mut inline, data, pitch, self.band_height, 0);
                        if let Some(prefix) = &mut bare {
                            rows::scan(prefix, data, pitch, self.band_height, 3);
                        }
                    }
                    Some((index, (inline, bare)))
                })
                .collect();
            ctx.Unmap(&self.readback, 0);
            Ok(Poll::Ready(result))
        }
    }
}

fn placements(
    rect: RECT,
    flags: &[u8],
    with_foreground: bool,
) -> Option<(Columns, Option<Columns>)> {
    let inline = classify(rect, flags)?;
    let prefix = if with_foreground && flags.iter().any(|f| (f & 5) != ((f >> 3) & 5)) {
        let bare: Vec<_> = flags.iter().map(|f| f >> 3).collect();
        Some(classify(rect, &bare)?)
    } else {
        None
    };
    Some((inline, prefix))
}

fn classify(rect: RECT, flags: &[u8]) -> Option<Columns> {
    let runs = strips(rect, flags)?;
    let mut exceptions: Vec<RECT> = Vec::new();
    for &r in &runs {
        if flags[(r.left - rect.left) as usize] & 4 != 0 {
            if let Some(last) = exceptions.last_mut()
                && last.right == r.left
            {
                last.right = r.right;
            } else {
                exceptions.push(r);
            }
        }
    }
    Some(Columns {
        rect,
        runs,
        exceptions,
        bands: Vec::new(),
    })
}

fn strips(rect: RECT, flags: &[u8]) -> Option<Vec<RECT>> {
    let mut start = rect.left;
    let mut result = Vec::new();
    for (i, &flag) in flags.iter().enumerate() {
        if flag & 2 != 0 {
            if diagnostics() {
                println!(
                    "{{\"event\":\"gpu-chart-backdrop-limit\",\"reason\":\"translucent-prefix\",\"columns\":{},\"height\":{}}}",
                    flags.iter().filter(|&&f| f & 2 != 0).count(),
                    rect.bottom - rect.top
                );
            }
            return None;
        }
        if i != 0 && flag & 1 != 0 {
            let x = rect.left + i as i32;
            result.push(RECT {
                left: start,
                right: x,
                ..rect
            });
            start = x;
        }
    }
    result.push(RECT {
        left: start,
        ..rect
    });
    Some(result)
}

#[cfg(test)]
mod tests {
    use super::{
        MAX_SHEET_WIDTH, MAX_STRIPS, Strip, append_lanes, classify, pack, reference_x, sheets,
        strips,
    };
    use gpui::{Bounds, ScaledPixels, point, size};
    use windows::Win32::Foundation::RECT;

    #[test]
    fn scan_combines_bands_without_reading_padding_or_losing_translucent_pixels() {
        let r = RECT {
            left: 20,
            top: 7,
            right: 23,
            bottom: 40,
        };
        let band_height = super::scan_band_height(&[(0, r)], 3);
        assert_eq!(super::scan_bands(r, band_height), 3);
        // Three columns at a pitch of four, with a partial band at the bottom.
        let data = [0, 9, 0, 255, 0, 36, 1, 255, 2, 0, 4];
        let mut scratch = Vec::new();
        let flags = super::column_flags(&data, 4, 3, &mut scratch);
        assert_eq!(flags, [2, 45, 5]);
        assert!(super::placements(r, flags, true).is_none());
        assert_eq!(
            super::column_flags(&data[..3], 4, 3, &mut scratch),
            [0, 9, 0]
        );
    }

    #[test]
    fn overview_foreground_uses_the_smaller_plan_inside_a_large_budget() {
        use super::super::{ChartArea, prefer_overlay};
        let chart = RECT {
            left: 0,
            top: 80,
            right: 750,
            bottom: 200,
        };
        let bounds = Bounds::new(
            point(ScaledPixels(0.), ScaledPixels(80.)),
            size(ScaledPixels(800.), ScaledPixels(120.)),
        );
        let mut flags = vec![0; 750];
        // The foreground text adds narrow lanes. The vertical grid in the
        // prefix at x=400 must remain part of both alternatives.
        flags[35..135].fill(5);
        flags[400] = 45;
        flags[401] = 9;
        let (inline, prefix) = super::placements(chart, &flags, true).unwrap();
        let prefix = prefix.unwrap();
        assert_eq!(prefix.runs.len(), 3);
        let bytes = |columns: &super::Columns| {
            super::Plan {
                strips: pack(&columns.runs, bounds, 4).unwrap(),
                corrections: vec![],
            }
            .bytes(120)
                * 5
        };
        let area = RECT {
            right: 3750,
            ..chart
        };
        let foreground = Some(RECT {
            top: 48,
            bottom: 208,
            ..area
        });
        let baseline = 3840 * 2160 * 4;
        let inline_cost = baseline
            + ChartArea::new(area, foreground, false, false, true).bytes()
            + bytes(&inline);
        let overlay_cost =
            baseline + ChartArea::new(area, foreground, true, false, true).bytes() + bytes(&prefix);
        let budget = 256 << 20;
        assert!(inline_cost < budget);
        assert!(prefer_overlay(
            Some(inline_cost),
            overlay_cost,
            budget,
            false
        ));
        assert!(!prefer_overlay(
            Some(overlay_cost),
            inline_cost,
            budget,
            true
        ));
        assert!(!prefer_overlay(Some(100 << 20), 99 << 20, budget, false));
        assert!(prefer_overlay(Some(130 << 20), 126 << 20, 128 << 20, false));
        assert!(!prefer_overlay(None, budget + 1, budget, false));
        assert!(
            super::placements(chart, &vec![9; 750], true)
                .unwrap()
                .1
                .is_none()
        );
        assert!(super::placements(chart, &vec![2; 750], true).is_none());
    }
    #[test]
    fn a_cached_strip_accepts_small_scrolls_and_keeps_its_screen_rows() {
        let mut bounds = Bounds::new(
            point(ScaledPixels(19.875), ScaledPixels(12.25)),
            size(ScaledPixels(800.), ScaledPixels(250.)),
        );
        let strip = Strip::new(
            RECT {
                left: 80,
                right: 82,
                top: 140,
                bottom: 260,
            },
            bounds,
            4,
        )
        .unwrap();
        assert!(strip.fits(bounds));
        bounds.origin.x.0 -= 15.;
        assert!(strip.fits(bounds));
        bounds.origin.y.0 += 1.;
        assert!(!strip.fits(bounds));
        bounds.origin.y.0 -= 1.;
        bounds.origin.x.0 -= 50.;
        assert!(!strip.fits(bounds));
    }

    #[test]
    fn strips_cover_the_same_columns_and_reject_translucent_backdrops() {
        let rect = RECT {
            left: 10,
            right: 16,
            top: 3,
            bottom: 12,
        };
        let result = strips(rect, &[0, 0, 1, 1, 0, 0]).unwrap();
        assert_eq!(
            result.iter().map(|r| (r.left, r.right)).collect::<Vec<_>>(),
            [(10, 12), (12, 13), (13, 16)]
        );
        assert!(strips(rect, &[0, 0, 2, 0, 0, 0]).is_none());
    }

    #[test]
    fn narrow_glyph_columns_pack_together_and_split_at_the_texture_limit() {
        let rect = RECT {
            left: 0,
            right: 120,
            top: 5,
            bottom: 25,
        };
        let bounds = Bounds::new(
            point(ScaledPixels(0.), ScaledPixels(5.)),
            size(ScaledPixels(300.), ScaledPixels(20.)),
        );
        let runs = strips(rect, &[1; 120]).unwrap();
        let columns = pack(&runs, bounds, 4).unwrap();
        assert_eq!(columns.len(), 1);
        assert_eq!(columns[0].clip, rect);
        assert!(columns[0].stride > 1);
        assert!(columns[0].fits(bounds));
        assert!(columns[0].stride.is_power_of_two());
        assert_eq!(columns[0].phase(-0.125) - columns[0].phase(0.), 1.);
        let many: Vec<_> = (0..=MAX_STRIPS as i32)
            .map(|i| RECT {
                left: i * 8,
                right: (i + 1) * 8,
                ..rect
            })
            .collect();
        assert!(pack(&many, bounds, 4).is_none());
        assert_eq!(sheets(&columns).len(), 1);
        let large = [
            Strip {
                width: MAX_SHEET_WIDTH - 1,
                ..columns[0]
            },
            Strip {
                width: 1,
                ..columns[0]
            },
            columns[0],
        ];
        let packed = sheets(&large);
        assert_eq!(packed.iter().map(|s| s.len()).collect::<Vec<_>>(), [2, 1]);
    }

    #[test]
    fn phase_lanes_keep_the_same_anchor_across_a_wide_backdrop() {
        let rect = RECT {
            left: 3000,
            right: 3600,
            top: 25,
            bottom: 55,
        };
        let bounds = Bounds::new(
            point(ScaledPixels(2990.375), ScaledPixels(25.)),
            size(ScaledPixels(1400.), ScaledPixels(80.)),
        );
        let runs = strips(rect, &[1; 600]).unwrap();
        let tiles = pack(&runs, bounds, 4).unwrap();
        assert!(tiles.len() > 1);
        let anchor = bounds.left().0.round();
        let mut next = rect.left;
        for tile in tiles {
            assert_eq!(tile.clip.left, next);
            assert_eq!(
                tile.width,
                ((tile.clip.right - next) as u32 + 2) * tile.stride
            );
            assert!(tile.width <= MAX_SHEET_WIDTH && tile.fits(bounds));
            assert_eq!(tile.phase(anchor).fract(), 0.);
            let mut moved = bounds;
            moved.origin.x.0 -= bounds.size.width.0 / 60.;
            assert!(tile.fits(moved));
            next = tile.clip.right;
        }
        assert_eq!(next, rect.right);
    }

    #[test]
    fn phase_block_strips_reserve_guard_columns_and_yield_integer_in_sheet_offsets() {
        let bounds = Bounds::new(
            point(ScaledPixels(120.375), ScaledPixels(15.)),
            size(ScaledPixels(391.), ScaledPixels(48.)),
        );
        let mut single = Vec::new();
        append_lanes(
            RECT {
                left: 140,
                right: 141,
                top: 15,
                bottom: 63,
            },
            bounds,
            &mut single,
        )
        .unwrap();
        let stride = single[0].stride;
        let max_columns = (MAX_SHEET_WIDTH / stride - 2) as i32;
        assert_eq!(single[0].width, 3 * stride);

        let mut exact = Vec::new();
        append_lanes(
            RECT {
                left: 140,
                right: 140 + max_columns,
                top: 15,
                bottom: 63,
            },
            bounds,
            &mut exact,
        )
        .unwrap();
        assert_eq!(exact.len(), 1);
        assert_eq!(exact[0].width, (max_columns as u32 + 2) * stride);
        assert!(exact[0].width <= MAX_SHEET_WIDTH);

        let mut split = Vec::new();
        append_lanes(
            RECT {
                left: 140,
                right: 140 + max_columns + 1,
                top: 15,
                bottom: 63,
            },
            bounds,
            &mut split,
        )
        .unwrap();
        assert_eq!(split.len(), 2);
        assert_eq!(
            split
                .iter()
                .map(|s| (s.clip.right - s.clip.left, s.width))
                .collect::<Vec<_>>(),
            [
                (max_columns, (max_columns as u32 + 2) * stride),
                (1, 3 * stride),
            ]
        );

        // Two strips packed in one sheet: test offset calculation at both ends
        // and the middle of `k` for both `sheet_x = 0` and a nonzero `sheet_x`.
        let mut two = Vec::new();
        append_lanes(
            RECT {
                left: 140,
                right: 160,
                top: 15,
                bottom: 63,
            },
            bounds,
            &mut two,
        )
        .unwrap();
        append_lanes(
            RECT {
                left: 200,
                right: 215,
                top: 15,
                bottom: 63,
            },
            bounds,
            &mut two,
        )
        .unwrap();
        let packed = sheets(&two);
        assert_eq!(packed.len(), 1);
        let sheet_width: u32 = packed[0].iter().map(|s| s.width).sum();
        let mut sheet_x = 0;
        for &strip in packed[0] {
            let columns = (strip.clip.right - strip.clip.left) as u32;
            let pitch = strip.block_pitch();
            assert_eq!(pitch, columns + 2);

            assert_eq!(strip.block_phase(1.), (1, 0.));
            assert_eq!(strip.block_phase(16.), (16, 0.));
            assert_eq!(strip.block_phase(16.5), (16, 0.5));
            assert_eq!(
                strip.block_phase((strip.stride - 2) as f32 - 0.125),
                (strip.stride - 3, 0.875)
            );
            let ulp_below = f32::from_bits(((strip.stride - 2) as f32).to_bits() - 1);
            let (ulp_k0, ulp_f) = strip.block_phase(ulp_below);
            assert_eq!(ulp_k0, strip.stride - 3);
            assert!((0. ..1.).contains(&ulp_f) && ulp_f > 0.999);
            assert_eq!(
                strip.block_phase((strip.stride - 2) as f32),
                (strip.stride - 2, 0.)
            );
            assert_eq!(strip.block_phase(-0.5), (0, 0.));
            assert_eq!(
                strip.block_phase(strip.stride as f32),
                (strip.stride - 2, 1.)
            );

            for phase in [
                0.,
                1.,
                16.5,
                (strip.stride / 2) as f32 + 0.5,
                ulp_below,
                (strip.stride - 2) as f32,
            ] {
                let (k0, blend) = strip.block_phase(phase);
                assert!(k0 <= strip.stride - 2);
                assert!((0. ..1.).contains(&blend));
                for k in [k0, k0 + 1] {
                    let offset = strip.block_offset_x(sheet_x, k);
                    assert_eq!(offset.fract(), 0.);
                    let first_center = strip.clip.left as f32 + 0.5 - offset;
                    let last_center = strip.clip.right as f32 - 0.5 - offset;
                    assert_eq!(first_center, (sheet_x + k * pitch + 1) as f32 + 0.5);
                    assert_eq!(last_center, (sheet_x + k * pitch + columns) as f32 + 0.5);
                    // Including the 1-column bilinear guard on either side, both
                    // interpolated blocks stay inside this strip's span in the sheet.
                    let block_left = strip.clip.left as f32 - 1. - offset;
                    let block_right = strip.clip.right as f32 + 1. - offset;
                    assert!(block_left >= sheet_x as f32);
                    assert!(block_right <= (sheet_x + strip.width) as f32);
                    assert!(block_right <= sheet_width as f32);
                }
            }
            let (k_anchor, f_anchor) = strip.block_phase(strip.phase(bounds.left().0));
            assert!((1..=strip.stride - 2).contains(&k_anchor));
            assert!((0. ..1.).contains(&f_anchor));
            sheet_x += strip.width;
        }
    }

    #[test]
    fn sparse_columns_preserve_every_grid_edge_and_share_one_phase() {
        let rect = RECT {
            left: 19,
            right: 129,
            top: 3,
            bottom: 20,
        };
        let bounds = Bounds::new(
            point(ScaledPixels(17.375), ScaledPixels(2.)),
            size(ScaledPixels(112.), ScaledPixels(40.)),
        );
        // Two neighboring grid columns have different colors, followed by a
        // return to the reference and an isolated line near the far edge.
        let mut flags = [0; 110];
        for (x, f) in [(3, 5), (4, 5), (5, 1), (95, 5), (96, 1)] {
            flags[x] = f;
        }
        let profile = classify(rect, &flags).unwrap();
        let shared = profile.shared(bounds, 2).unwrap();
        assert_eq!(shared.strips[0].clip, rect);
        assert_eq!(shared.strips[0].column, reference_x(rect));
        assert_eq!(
            shared.strips[1..]
                .iter()
                .map(|s| (s.clip.left, s.clip.right, s.column))
                .collect::<Vec<_>>(),
            [(22, 23, 22), (23, 24, 23), (114, 115, 114)]
        );
        let mut moved = bounds;
        moved.origin.x.0 -= bounds.size.width.0 / 60.;
        assert!(shared.strips.iter().all(|strip| strip.fits(moved)));
        moved.origin.x.0 = bounds.origin.x.0 + 8.;
        assert!(!shared.strips[1].fits(moved));
        let plan = profile.sparse(bounds, 4).unwrap();
        assert_eq!(plan.clips(), 2);
        assert!(plan.bytes(20) <= plan.bytes(80));
        let base = plan.strips[0];
        let lanes = plan.corrections;
        assert_eq!(base.clip, rect);
        assert_eq!(base.column, reference_x(rect));
        assert_eq!(
            lanes
                .iter()
                .map(|s| (s.clip.left, s.clip.right))
                .collect::<Vec<_>>(),
            [(22, 24), (114, 115)]
        );
        assert_eq!(
            lanes[0].phase(bounds.left().0.round()),
            lanes[1].phase(bounds.left().0.round())
        );
        assert!(
            lanes
                .iter()
                .all(|s| s.fits(bounds) && s.column == s.clip.left)
        );
        flags[1] = 6;
        assert!(classify(rect, &flags).is_none());
    }
}
