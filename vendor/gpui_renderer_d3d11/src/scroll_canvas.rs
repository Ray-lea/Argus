//! Keep the last list or sliding page without writing moved pixels back.
use super::*;

pub(super) struct Canvas {
    pub(super) texture: ID3D11Texture2D,
    ring: Ring,
}

/// One clip stores rows or columns in circular order. Everywhere else
/// the texture and window coordinates agree.
#[derive(Default)]
struct Ring {
    clip: RECT,
    columns: bool,
    offset: i32,
}

impl Ring {
    /// A moved pixel stays in the same texture row or column.
    /// Other motions can still read and write through the old mapping.
    fn advance(&mut self, clip: RECT, by: (i32, i32)) -> bool {
        let (columns, delta, span) = match by {
            (0, dy) => (false, dy, clip.bottom - clip.top),
            (dx, 0) => (true, dx, clip.right - clip.left),
            _ => return false,
        };
        if self.offset != 0 && (self.clip != clip || self.columns != columns) {
            return false;
        }
        self.clip = clip;
        self.columns = columns;
        self.offset = (self.offset - delta).rem_euclid(span);
        true
    }

    /// Swap axes for a horizontal page slide. The same operation maps
    /// the pieces back to window and texture coordinates.
    fn orient(&self, rect: RECT) -> RECT {
        if self.columns {
            RECT {
                left: rect.top,
                top: rect.left,
                right: rect.bottom,
                bottom: rect.right,
            }
        } else {
            rect
        }
    }

    /// Maps a logical rectangle to pairs of window and texture rectangles.
    /// A span in the clip can cross the end of the buffer at most once.
    fn pieces(&self, rect: RECT, mut visit: impl FnMut(RECT, RECT)) {
        if self.offset == 0 {
            visit(rect, rect);
            return;
        }
        let clip = self.clip;
        let inside = RECT {
            left: rect.left.max(clip.left),
            top: rect.top.max(clip.top),
            right: rect.right.min(clip.right),
            bottom: rect.bottom.min(clip.bottom),
        };
        if inside.left >= inside.right || inside.top >= inside.bottom {
            visit(rect, rect);
            return;
        }
        if inside != rect {
            for piece in subtract_rect(rect, clip) {
                visit(piece, piece);
            }
        }
        let clip = self.orient(clip);
        let mut inside = self.orient(inside);
        let height = clip.bottom - clip.top;
        while inside.top < inside.bottom {
            let top = clip.top + (inside.top - clip.top + self.offset) % height;
            let rows = (inside.bottom - inside.top).min(clip.bottom - top);
            let logical = RECT {
                bottom: inside.top + rows,
                ..inside
            };
            let physical = RECT {
                top,
                bottom: top + rows,
                ..inside
            };
            visit(self.orient(logical), self.orient(physical));
            inside.top += rows;
        }
    }
}

impl Canvas {
    pub(super) fn new(texture: ID3D11Texture2D) -> Self {
        Self {
            texture,
            ring: Ring::default(),
        }
    }

    pub(super) fn restore(
        &self,
        ctx: &ID3D11DeviceContext,
        target: &ID3D11Texture2D,
        source: RECT,
        by: (i32, i32),
        work: &mut FrameWork,
    ) {
        self.ring.pieces(source, |window, stored| {
            let at = (window.left + by.0, window.top + by.1);
            copy_rect(ctx, target, at, &self.texture, stored, work);
        });
    }

    /// The scroll plan always draws the newly exposed strip. After a
    /// rotation only that strip and the other repainted areas need saving.
    pub(super) fn advance(&mut self, clip: RECT, by: (i32, i32)) -> bool {
        self.ring.advance(clip, by)
    }

    pub(super) fn save(
        &mut self,
        ctx: &ID3D11DeviceContext,
        target: &ID3D11Texture2D,
        rects: &[RECT],
        work: &mut FrameWork,
    ) {
        // All reads are complete. If a repair overwrites the entire old
        // ring, store it unrotated so the next move can switch axes or clips.
        if self.ring.offset != 0
            && rects
                .iter()
                .any(|r| scroll_copy::contains(r, &self.ring.clip))
        {
            self.ring = Ring::default();
        }
        for &rect in rects {
            self.ring.pieces(rect, |window, stored| {
                let at = (stored.left, stored.top);
                copy_rect(ctx, &self.texture, at, target, window, work);
            });
        }
    }
}

fn copy_rect(
    ctx: &ID3D11DeviceContext,
    to: &ID3D11Texture2D,
    at: (i32, i32),
    from: &ID3D11Texture2D,
    rect: RECT,
    work: &mut FrameWork,
) {
    let region = D3D11_BOX {
        left: rect.left as u32,
        top: rect.top as u32,
        front: 0,
        right: rect.right as u32,
        bottom: rect.bottom as u32,
        back: 1,
    };
    unsafe {
        ctx.CopySubresourceRegion(to, 0, at.0 as u32, at.1 as u32, 0, from, 0, Some(&region));
    }
    work.copies += 1;
    work.copy_pixels +=
        u64::from(region.right - region.left) * u64::from(region.bottom - region.top);
}

#[cfg(test)]
mod tests {
    use super::{RECT, Ring};

    fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT {
            left,
            top,
            right,
            bottom,
        }
    }

    fn spans(limit: i32) -> impl Iterator<Item = (i32, i32)> {
        (0..limit).flat_map(move |a| (a + 1..=limit).map(move |b| (a, b)))
    }

    fn check_repairs(movement: fn(i32) -> (i32, i32)) {
        let mut ring = Ring::default();
        let clip = rect(1, 2, 7, 9);
        let mut shift = 0;
        for delta in [0, 1, 4, -1, 2, 1, -5, -4, 1] {
            assert!(ring.advance(clip, movement(delta)));
            shift += delta;
            let (dx, dy) = movement(shift);
            for (top, bottom) in spans(10) {
                for (left, right) in spans(8) {
                    let mut seen = [[false; 8]; 10];
                    ring.pieces(rect(left, top, right, bottom), |window, stored| {
                        assert_eq!(window.right - window.left, stored.right - stored.left);
                        assert_eq!(window.bottom - window.top, stored.bottom - stored.top);
                        for y in window.top..window.bottom {
                            for x in window.left..window.right {
                                assert!((left..right).contains(&x) && (top..bottom).contains(&y));
                                assert!(!std::mem::replace(
                                    &mut seen[y as usize][x as usize],
                                    true
                                ));
                                let expected = if (1..7).contains(&x) && (2..9).contains(&y) {
                                    (
                                        1 + (x - 1 - dx).rem_euclid(6),
                                        2 + (y - 2 - dy).rem_euclid(7),
                                    )
                                } else {
                                    (x, y)
                                };
                                assert_eq!(
                                    (stored.left + x - window.left, stored.top + y - window.top),
                                    expected
                                );
                            }
                        }
                    });
                    assert_eq!(
                        seen.into_iter().flatten().filter(|p| *p).count() as i32,
                        (bottom - top) * (right - left)
                    );
                }
            }
        }
    }

    #[test]
    fn wrapped_repairs_cover_every_pixel_once_even_across_clip_edges() {
        check_repairs(|dy| (0, dy));
    }

    #[test]
    fn horizontal_slides_keep_the_same_texels_through_reversals_and_repairs() {
        check_repairs(|dx| (dx, 0));
    }

    #[test]
    fn incompatible_motion_keeps_the_mapping_until_the_list_unwinds() {
        let mut rows = Ring::default();
        let a = rect(0, 0, 40, 60);
        let b = rect(10, 0, 40, 80);
        assert!(rows.advance(a, (0, 17)));
        assert!(!rows.advance(b, (0, -1)));
        assert!(!rows.advance(a, (8, -2)));
        assert!(!rows.advance(a, (8, 0)));
        assert!(!rows.columns);
        assert_eq!((rows.clip, rows.offset), (a, 43));
        assert!(rows.advance(a, (0, -17)));
        assert!(rows.advance(b, (7, 0)));
        assert!(!rows.advance(b, (0, -4)));
        assert!(!rows.advance(a, (4, 0)));
        assert!(rows.columns);
        assert_eq!((rows.clip, rows.offset), (b, 23));
        assert!(rows.advance(b, (-7, 0)));
        assert!(rows.advance(b, (0, -4)));
        assert_eq!((rows.clip, rows.offset), (b, 4));
    }
}
