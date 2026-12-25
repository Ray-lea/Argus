//! Page sizes for short-lived plots and persistent glyphs and icons.
use super::*;

const COMPACT_SIDE: i32 = 512;
const STRIP_REUSE: std::time::Duration = std::time::Duration::from_millis(560);
const STRIP_BUDGET: u64 = 6 << 20;
const MASK_BUDGET: u64 = 5 << 20;

impl DirectXAtlas {
    pub(crate) fn prepare_popup(&self) {
        self.state.lock().backend.popup = true;
    }
}

impl DirectXAtlasTexture {
    pub(super) fn wide_mask(&self) -> bool {
        let size = self.allocator.size();
        self.id.kind == AtlasTextureKind::Coverage
            && size.width > SHARED_PAGE_SIDE
            && self.bytes() <= MASK_BUDGET
    }

    pub(super) fn accepts(&self, kind: AtlasTextureKind, compact: bool) -> bool {
        if self.id.kind != kind || self.is_dedicated_image() {
            return false;
        }
        if kind == AtlasTextureKind::Polychrome {
            let page = self.allocator.size();
            return compact == (page.width == COMPACT_SIDE && page.height == COMPACT_SIDE);
        }
        true
    }
}

impl DirectXAtlasTextures {
    // During a zoom, short masks alternate between a handful of widths.
    // Keep their original texture dimensions and texel origin so that
    // hardware filtering rounds exactly as it does on a fresh page.
    pub(super) fn retire_pages(&mut self, visible: bool) {
        if self.spares.is_empty() {
            return;
        }
        let mut strips = 0;
        let mut masks = 0;
        if visible && self.spares.iter().any(|p| p.returned.is_some()) {
            for page in self
                .polychrome_textures
                .textures
                .iter()
                .flatten()
                .filter(|p| p.wide_mask())
            {
                if page.allocator.size().height <= 128 {
                    strips = STRIP_BUDGET;
                } else {
                    masks = MASK_BUDGET;
                }
                if strips != 0 && masks != 0 {
                    break;
                }
            }
        }
        self.spares.retain(|page| {
            let remaining = if page.allocator.size().height <= 128 {
                &mut strips
            } else {
                &mut masks
            };
            if page.bytes() <= *remaining
                && page.returned.is_some_and(|t| t.elapsed() < STRIP_REUSE)
            {
                *remaining -= page.bytes();
                true
            } else {
                self.polychrome_textures
                    .free_list
                    .push(page.id.index as usize);
                false
            }
        });
    }

    // Keep persistent icons from stranding a chart-sized page. Popups
    // also use compact pages for the few previews beside their labels.
    pub(super) fn compact_image(&self, size: Size<DevicePixels>, kind: AtlasTextureKind) -> bool {
        let limit = if self.popup { COMPACT_SIDE } else { 128 };
        kind == AtlasTextureKind::Polychrome && size.width.0 <= limit && size.height.0 <= limit
    }

    pub(super) fn page_size(
        &self,
        tile: Size<DevicePixels>,
        kind: AtlasTextureKind,
    ) -> Size<DevicePixels> {
        if image_kind(kind) && (tile.width.0 > SHARED_PAGE_SIDE || tile.height.0 > SHARED_PAGE_SIDE)
        {
            // Wide strips get their own page, aligned to allocator shelves.
            return tile.map(|v| DevicePixels((v.0 + 63) / 64 * 64));
        }
        // A table can fill a quarter-page of glyphs on the first frame,
        // splitting batches. Only popups start with a small text page.
        let compact = match kind {
            AtlasTextureKind::Polychrome => self.compact_image(tile, kind),
            AtlasTextureKind::Monochrome => {
                self.popup
                    && self
                        .monochrome_textures
                        .textures
                        .iter()
                        .all(Option::is_none)
            }
            AtlasTextureKind::Subpixel => {
                self.popup && self.subpixel_textures.textures.iter().all(Option::is_none)
            }
            AtlasTextureKind::Coverage => false,
        };
        let side = if compact && tile.width.0 <= COMPACT_SIDE && tile.height.0 <= COMPACT_SIDE {
            COMPACT_SIDE
        } else {
            SHARED_PAGE_SIDE
        };
        tile.map(|v| DevicePixels(v.0.max(side)))
    }
}
