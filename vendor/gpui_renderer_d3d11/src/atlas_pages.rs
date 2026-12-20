//! Page sizes for short-lived plots and persistent glyphs and icons.
use super::*;

const COMPACT_SIDE: i32 = 512;

impl DirectXAtlas {
    pub(crate) fn prepare_popup(&self) {
        self.state.lock().backend.popup = true;
    }
}

impl DirectXAtlasTexture {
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
