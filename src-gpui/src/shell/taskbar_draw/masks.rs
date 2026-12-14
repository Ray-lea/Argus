//! Reuse DirectWrite coverage for unchanged readings, names and units.
use super::*;
use windows::Win32::Foundation::RECT;

// One frame only. A large label or a long list still draws in full.
const MAX_RUNS: usize = 32;
const MAX_BYTES_PER_RUN: usize = 4096;

#[derive(Default)]
pub(super) struct RunMasks(Vec<(Option<Run>, Mask)>);

impl RunMasks {
    pub(super) fn paint<'a>(
        &mut self,
        painter: &Painter,
        runs: impl Iterator<Item = &'a Run>,
        scratch: &mut PaintScratch,
        width: i32,
        colors: &Colors,
    ) {
        let mut count = 0;
        for (i, run) in runs.enumerate() {
            // Keep the absolute origin in the key. Subpixel coverage can
            // depend on where DirectWrite placed a fallback face.
            let slot = i.min(MAX_RUNS);
            if slot == self.0.len() {
                self.0.push(Default::default());
            }
            count = slot + 1;
            let (key, mask) = &mut self.0[slot];
            if key.as_ref() != Some(run) {
                mask.bounds.clear();
                mask.ink.clear();
                *key = None;
                let Some(layout) = painter.text(&run.text, run.size as f32, run.value) else {
                    continue;
                };
                let origin = [run.x as f32, run.baseline as f32];
                if painter.rasterize(&layout, mask, &mut scratch.samples, origin)
                    && mask.ink.capacity() <= MAX_BYTES_PER_RUN
                    && run.text.len() <= 128
                {
                    *key = Some(run.clone());
                }
            }
            mask.paint(
                painter,
                &mut scratch.pixels,
                width,
                colors.paint(run.paint),
                colors.shade(run.shade),
            );
            if key.is_none() {
                *mask = Mask::default();
            }
        }
        self.0.truncate(count.min(MAX_RUNS));
    }
}

/// One layout may deliver several overlapping glyph runs. Keep their
/// individual bounds and paint them in order with the current contrast.
#[derive(Default)]
pub(super) struct Mask {
    bounds: Vec<RECT>,
    ink: Vec<u8>,
}

impl Mask {
    pub(super) fn record(
        &mut self,
        rect: RECT,
        samples: &[u8],
        stride: usize,
        [wr, wg, wb]: [u16; 3],
    ) {
        self.bounds.push(rect);
        if stride == 3 {
            self.ink
                .extend(samples.as_chunks::<3>().0.iter().map(|&[r, g, b]| {
                    ((wr * u16::from(r) + wg * u16::from(g) + wb * u16::from(b) + 128) >> 8) as u8
                }));
        } else {
            self.ink.extend_from_slice(samples);
        }
    }

    pub(super) fn paint(
        &self,
        painter: &Painter,
        pixels: &mut [[f32; 4]],
        width: i32,
        color: Rgb,
        alpha: f32,
    ) {
        let height = pixels.len() as i32 / width;
        let brightness = color_brightness(color);
        let contrast = light_on_dark_contrast(painter.contrast, brightness);
        let mut offset = 0;
        for bounds in &self.bounds {
            let columns = bounds.right - bounds.left;
            for y in bounds.top.max(0)..bounds.bottom.min(height) {
                let row = offset + ((y - bounds.top) * columns) as usize;
                for x in bounds.left.max(0)..bounds.right.min(width) {
                    let coverage = self.ink[row + (x - bounds.left) as usize];
                    if coverage == 0 {
                        continue;
                    }
                    let corrected = apply_alpha_correction(
                        enhance_contrast(f32::from(coverage) / 255., contrast),
                        brightness,
                        painter.gamma,
                    );
                    let pixel = &mut pixels[(y * width + x) as usize];
                    blend(pixel, color, corrected.clamp(0., 1.) * alpha);
                }
            }
            offset += (columns * (bounds.bottom - bounds.top)) as usize;
        }
    }
}
