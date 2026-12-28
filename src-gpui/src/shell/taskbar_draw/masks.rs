//! Reuse DirectWrite coverage for unchanged readings, names and units.
use super::*;
use windows::Win32::Foundation::RECT;

// One frame only. A large label or a long list still draws in full.
const MAX_RUNS: usize = 32;
const MAX_BYTES_PER_RUN: usize = 4096;

#[derive(Default)]
pub(super) struct RunMasks {
    entries: Vec<(Option<Run>, Mask)>,
    styles: Vec<(Rgb, f32)>,
}

impl RunMasks {
    pub(super) fn paint<'a>(
        &mut self,
        painter: &Painter,
        runs: impl Iterator<Item = &'a Run>,
        scratch: &mut PaintScratch,
        width: i32,
        colors: &Colors,
        shadow_scale: Option<f32>,
    ) {
        let Some(scale) = shadow_scale else {
            scratch.shadow.clear();
            if self.styles.capacity() > 0 {
                self.styles = Vec::new();
            }
            let mut count = 0;
            for (i, run) in runs.enumerate() {
                // Keep the absolute origin in the key. Subpixel coverage can
                // depend on where DirectWrite placed a fallback face.
                let slot = i.min(MAX_RUNS);
                if slot == self.entries.len() {
                    self.entries.push(Default::default());
                }
                count = slot + 1;
                let (key, mask) = &mut self.entries[slot];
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
            self.entries.truncate(count.min(MAX_RUNS));
            return;
        };

        // Two-pass path when text shadow is enabled: accumulate every run's
        // coverage first so shadows sit strictly behind every glyph run.
        scratch.shadow.begin();
        let len = scratch.pixels.len();
        self.styles.clear();
        for (slot, run) in runs.enumerate() {
            if slot == self.entries.len() {
                self.entries.push(Default::default());
            }
            let (key, mask) = &mut self.entries[slot];
            let color = colors.paint(run.paint);
            let alpha = colors.shade(run.shade);
            self.styles.push((color, alpha));
            if key.as_ref() != Some(run) {
                mask.bounds.clear();
                mask.ink.clear();
                *key = None;
                let Some(layout) = painter.text(&run.text, run.size as f32, run.value) else {
                    continue;
                };
                let origin = [run.x as f32, run.baseline as f32];
                if painter.rasterize(&layout, mask, &mut scratch.samples, origin)
                    && slot < MAX_RUNS
                    && mask.ink.capacity() <= MAX_BYTES_PER_RUN
                    && run.text.len() <= 128
                {
                    *key = Some(run.clone());
                }
            }
            let (plane, rows) = scratch.shadow.plane_for(color, len);
            mask.accumulate_shadow(painter, plane, rows, width, color, alpha);
        }

        scratch.shadow.composite(&mut scratch.pixels, width, scale);

        for (slot, &(color, alpha)) in self.styles.iter().enumerate() {
            let (key, mask) = &mut self.entries[slot];
            mask.paint(painter, &mut scratch.pixels, width, color, alpha);
            if key.is_none() {
                *mask = Mask::default();
            }
        }
        self.entries.truncate(self.styles.len().min(MAX_RUNS));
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
    pub(super) fn record(&mut self, rect: RECT, samples: &[u8]) {
        self.bounds.push(rect);
        self.ink.extend_from_slice(samples);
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

    pub(super) fn accumulate_shadow(
        &self,
        painter: &Painter,
        plane: &mut [f32],
        rows: &mut (usize, usize),
        width: i32,
        color: Rgb,
        alpha: f32,
    ) {
        let height = plane.len() as i32 / width;
        let brightness = color_brightness(color);
        let contrast = light_on_dark_contrast(painter.contrast, brightness);
        // Lift quieter label/unit shades (0.60 -> ~0.84, 0.78 -> ~0.92) so
        // rate suffixes stay crisp on bright taskbars while keeping 0 -> 0.
        let shadow_alpha = if alpha <= 0. { 0. } else { alpha.powf(0.35) };
        let mut offset = 0;
        for bounds in &self.bounds {
            let columns = bounds.right - bounds.left;
            let y_start = bounds.top.max(0);
            let y_end = bounds.bottom.min(height);
            let x_start = bounds.left.max(0);
            let x_end = bounds.right.min(width);
            if y_start < y_end && x_start < x_end {
                rows.0 = rows.0.min(y_start as usize);
                rows.1 = rows.1.max(y_end as usize);
                for y in y_start..y_end {
                    let row = offset + ((y - bounds.top) * columns) as usize;
                    let dst_row = (y * width) as usize;
                    for x in x_start..x_end {
                        let coverage = self.ink[row + (x - bounds.left) as usize];
                        if coverage == 0 {
                            continue;
                        }
                        let corrected = apply_alpha_correction(
                            enhance_contrast(f32::from(coverage) / 255., contrast),
                            brightness,
                            painter.gamma,
                        );
                        let a = corrected.clamp(0., 1.) * shadow_alpha;
                        let cell = &mut plane[dst_row + x as usize];
                        if a > *cell {
                            *cell = a;
                        }
                    }
                }
            }
            offset += (columns * (bounds.bottom - bounds.top)) as usize;
        }
    }
}
