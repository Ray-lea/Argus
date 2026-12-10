//! A horizontal scale rule can change hundreds of columns in just one scan band.
//! Store the dense scroll phases only across those rows.
use super::*;

pub(super) fn scan(columns: &mut Columns, data: &[u8], pitch: usize, band_height: u32, shift: u8) {
    let rect = columns.rect;
    let width = (rect.right - rect.left) as usize;
    let bands = scan_bands(rect, band_height) as usize;
    if columns.runs.len() < 8 || bands < 2 || width < 256 {
        return;
    }
    let changes: Vec<usize> = data
        .chunks(pitch)
        .map(|row| {
            row[1..width]
                .iter()
                .filter(|v| (**v >> shift) & 1 != 0)
                .count()
        })
        .collect();
    let low = *changes.iter().min().unwrap();
    let high = *changes.iter().max().unwrap();
    if high - low < 8 {
        return;
    }
    let dense = |n: &usize| *n > low + (high - low) / 2;
    let first = changes.iter().position(dense).unwrap();
    let end = changes.iter().rposition(dense).unwrap() + 1;
    if first == 0 && end == bands {
        return;
    }
    if diagnostics() {
        println!(
            "{{\"event\":\"gpu-chart-scan-rows\",\"rect\":[{},{},{},{}],\"firstDenseRow\":{},\"endDenseRow\":{},\"minChanges\":{low},\"maxChanges\":{high},\"prefixOnly\":{}}}",
            rect.left,
            rect.top,
            rect.right,
            rect.bottom,
            rect.top + (first as u32 * band_height) as i32,
            rect.bottom
                .min(rect.top + (end as u32 * band_height) as i32),
            shift != 0
        );
    }
    let mut scratch = Vec::new();
    for range in [0..first, first..end, end..bands] {
        if range.is_empty() {
            continue;
        }
        let flags = column_flags(
            &data[range.start * pitch..(range.end - 1) * pitch + width],
            pitch,
            width,
            &mut scratch,
        );
        let bare;
        let flags = if shift == 0 {
            flags
        } else {
            bare = flags.iter().map(|f| f >> shift).collect::<Vec<_>>();
            &bare
        };
        let slice = RECT {
            top: rect.top + (range.start as u32 * band_height) as i32,
            bottom: rect
                .bottom
                .min(rect.top + (range.end as u32 * band_height) as i32),
            ..rect
        };
        let Some(runs) = strips(slice, flags) else {
            columns.bands.clear();
            return;
        };
        columns.bands.push(runs);
    }
}

impl ImagePlans {
    /// Only replace an admitted layout. Keep both the per-image and tree-wide clip limits.
    pub(in super::super) fn compact_rows(
        &mut self,
        regions: &ColumnRuns,
        scene: &Scene,
        prefix_only: bool,
    ) {
        for (i, plan) in &mut self.images {
            let Some((inline, bare)) = regions.get(i) else {
                continue;
            };
            let cols = if prefix_only {
                bare.as_ref().unwrap_or(inline)
            } else {
                inline
            };
            if cols.bands.is_empty() || !plan.corrections.is_empty() {
                continue;
            }
            let h = (cols.rect.bottom - cols.rect.top) as u64;
            let old = plan.bytes(h);
            if old < 1 << 20 {
                continue;
            }
            let b = scene.polychrome_sprites[*i].bounds;
            let samples = plan
                .strips
                .iter()
                .find(|s| s.stride == 0)
                .map_or(4, |s| s.samples);
            let mut strips = Vec::new();
            let ok = cols.bands.iter().all(|rows| {
                let Some(part) = pack(rows, b, samples) else {
                    return false;
                };
                if strips.len() + part.len() > MAX_STRIPS {
                    return false;
                }
                strips.extend(part);
                true
            });
            if !ok {
                continue;
            }
            let next = Plan {
                strips,
                corrections: Vec::new(),
            };
            let kept = next.bytes(h);
            let clips = self.clips - plan.clips() + next.clips();
            if old.saturating_sub(kept) < (old / 4).max(1 << 20) || clips > self.clips.max(128) {
                continue;
            }
            let full_h = ((b.bottom().0 - 0.5).ceil() - (b.top().0 - 0.5).ceil()) as u64;
            self.bytes -= old - kept;
            self.untrimmed = self.untrimmed - plan.bytes(full_h) + next.bytes(full_h);
            self.clips = clips;
            *plan = next;
            if diagnostics() {
                println!(
                    "{{\"event\":\"gpu-chart-row-bands\",\"width\":{},\"height\":{h},\"bandCount\":{},\"oldBytes\":{old},\"bytes\":{kept}}}",
                    cols.rect.right - cols.rect.left,
                    cols.bands.len()
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[::core::prelude::v1::test]
    fn identical_whole_column_runs_still_cover_prefix_changes_on_each_row() {
        let width = 512;
        let r = RECT {
            left: 0,
            top: 0,
            right: width as i32,
            bottom: 48,
        };
        let mut data = vec![0; 3 * width];
        // Foreground changes the first band. Bare prefix changes the same columns
        // in the second band, which the shader also marks in the inline bits.
        data[1..100].fill(5);
        data[width + 1..width + 100].fill(45);
        let mut scratch = Vec::new();
        let (mut inline, bare) =
            placements(r, column_flags(&data, width, width, &mut scratch), true).unwrap();
        assert!(bare.is_none());
        scan(&mut inline, &data, width, 16, 0);
        assert_eq!(inline.bands.len(), 2);
        let prefix_band = &inline.bands[0];
        assert_eq!((prefix_band[0].top, prefix_band[0].bottom), (0, 32));
        for x in 1..100 {
            assert!(prefix_band.iter().any(|r| r.left == x));
        }
    }

    #[::core::prelude::v1::test]
    fn a_scale_rule_keeps_its_own_column_boundaries_and_only_its_rows() {
        let w = 512usize;
        let pitch = w + 32;
        let rect = RECT {
            left: 40,
            top: 20,
            right: 552,
            bottom: 175,
        };
        let bands = scan_bands(rect, 16) as usize;
        let mut input = vec![0; pitch * bands];
        let band = 2usize;
        input[band * pitch + 1..band * pitch + w].fill(45);
        // Never fold bytes from mapped row padding into the display columns.
        for row in input.chunks_exact_mut(pitch) {
            row[w..].fill(255);
        }
        let mut scratch = Vec::new();
        let flags = column_flags(&input[..(bands - 1) * pitch + w], pitch, w, &mut scratch);
        let (mut cols, _) = placements(rect, flags, true).unwrap();
        scan(&mut cols, &input[..(bands - 1) * pitch + w], pitch, 16, 0);
        assert_eq!(cols.bands.len(), 3);
        assert_eq!((cols.bands[0][0].top, cols.bands[0][0].bottom), (20, 52));
        assert_eq!((cols.bands[1][0].top, cols.bands[1][0].bottom), (52, 68));
        assert_eq!((cols.bands[2][0].top, cols.bands[2][0].bottom), (68, 175));
        assert_eq!(
            (
                cols.bands[0].len(),
                cols.bands[1].len(),
                cols.bands[2].len()
            ),
            (1, w, 1)
        );
        let b = Bounds::new(
            point(ScaledPixels(40.), ScaledPixels(20.)),
            gpui::size(ScaledPixels(512.), ScaledPixels(155.)),
        );
        let old = Plan {
            strips: pack(&cols.runs, b, 4).unwrap(),
            corrections: vec![],
        };
        let split = Plan {
            strips: cols
                .bands
                .iter()
                .flat_map(|r| pack(r, b, 4).unwrap())
                .collect(),
            corrections: vec![],
        };
        let actual = sheets(&split.strips)
            .iter()
            .map(|s| {
                assert!(
                    s.iter()
                        .all(|v| v.clip.top == s[0].clip.top && v.clip.bottom == s[0].clip.bottom)
                );
                s.iter().map(|v| u64::from(v.width)).sum::<u64>()
                    * (s[0].clip.bottom - s[0].clip.top) as u64
                    * 4
            })
            .sum::<u64>();
        assert_eq!(split.bytes(155), actual);
        assert!(actual * 4 < old.bytes(155));
    }
}
