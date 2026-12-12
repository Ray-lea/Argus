use super::*;

/// Keeps the texture of a captured page alive while it can be painted.
#[doc(hidden)]
pub trait PlatformPagePaintTexture {
    /// The atlas tile, or `None` if it was invalidated by a device change.
    fn tile(&self) -> Option<AtlasTile>;

    /// Release the tile even if a hidden window still holds its last scene.
    fn discard(&self);
}

/// The stationary page viewport and the corresponding texture.
#[doc(hidden)]
pub type PlatformPagePaint = (
    Bounds<crate::ScaledPixels>,
    std::rc::Rc<dyn PlatformPagePaintTexture>,
);

impl<Backend> AtlasState<Backend> {
    /// Inserts a tile filled by the backend, which may already hold its pixels
    /// on the GPU. Keeps the same ownership as an ordinary atlas entry.
    #[doc(hidden)]
    pub fn get_or_insert_tile(
        &mut self,
        key: AtlasKey,
        insert: impl FnOnce(&mut Backend, AtlasTextureKind) -> Result<Option<AtlasTile>>,
    ) -> Result<Option<AtlasTile>> {
        match self.tiles_by_key.entry(key) {
            Entry::Occupied(entry) => Ok(Some(*entry.get())),
            Entry::Vacant(entry) => {
                let tile = insert(&mut self.backend, entry.key().texture_kind())?;
                if let Some(tile) = tile {
                    entry.insert(tile);
                }
                Ok(tile)
            }
        }
    }
}
