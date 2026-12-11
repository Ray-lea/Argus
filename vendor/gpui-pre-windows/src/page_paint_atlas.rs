use super::*;
use gpui::PlatformPagePaintTexture;
use std::{
    rc::Rc,
    sync::{
        Arc, Weak,
        atomic::{AtomicU64, Ordering},
    },
};

struct PagePaintTile {
    atlas: Weak<DirectXAtlas>,
    key: AtlasKey,
    tile: AtlasTile,
}

impl PlatformPagePaintTexture for PagePaintTile {
    fn tile(&self) -> Option<AtlasTile> {
        let atlas = self.atlas.upgrade()?;
        let valid = atlas.0.lock().contains(&self.key);
        valid.then_some(self.tile)
    }

    fn discard(&self) {
        if let Some(atlas) = self.atlas.upgrade() {
            let mut atlas = atlas.0.lock();
            // A page snapshot is transient. If its atlas page is now empty,
            // release it rather than keeping it as a spare for chart uploads.
            let recycle = std::mem::replace(&mut atlas.backend.recycle_pages, false);
            atlas.remove(&self.key);
            atlas.backend.recycle_pages = recycle;
        }
    }
}

impl Drop for PagePaintTile {
    fn drop(&mut self) {
        self.discard();
    }
}

impl DirectXAtlas {
    /// Copies a premultiplied render target into a native atlas tile without
    /// reading it back or keeping a CPU copy of the image.
    pub(crate) fn copy_page_paint(
        self: &Arc<Self>,
        source: &ID3D11Texture2D,
        region: D3D11_BOX,
    ) -> anyhow::Result<Rc<dyn PlatformPagePaintTexture>> {
        static NEXT_PAGE: AtomicU64 = AtomicU64::new(1);
        let key = AtlasKey::PagePaint(NEXT_PAGE.fetch_add(1, Ordering::Relaxed));
        let size = Size {
            width: DevicePixels((region.right - region.left) as i32),
            height: DevicePixels((region.bottom - region.top) as i32),
        };
        let tile = self
            .0
            .lock()
            .get_or_insert_tile(key.clone(), |backend, kind| {
                let Some(tile) = backend.allocate(size, kind) else {
                    return Ok(None);
                };
                let Some(texture) = backend.texture(tile.texture_id) else {
                    backend.remove(tile);
                    anyhow::bail!("allocated page tile has no texture");
                };
                unsafe {
                    backend.device_context.CopySubresourceRegion(
                        &texture.texture,
                        0,
                        tile.bounds.origin.x.0 as u32,
                        tile.bounds.origin.y.0 as u32,
                        0,
                        source,
                        0,
                        Some(&region),
                    );
                }
                backend.fresh.insert((tile.texture_id, tile.tile_id.0));
                Ok(Some(tile))
            })?
            .ok_or_else(|| anyhow::anyhow!("page atlas allocation failed"))?;
        Ok(Rc::new(PagePaintTile {
            atlas: Arc::downgrade(self),
            key,
            tile,
        }))
    }
}
