use super::*;
use crate::asset_cache::{CachedLoad, hash};
use std::any::TypeId;

impl Image {
    /// Returns an already decoded image without scheduling work or subscribing a view.
    pub fn cached_render_image(self: &Arc<Self>, cx: &App) -> Option<Arc<RenderImage>> {
        type Decoder = AssetLogger<ImageDecoder>;
        let key = (TypeId::of::<Decoder>(), hash(self));
        cx.loading_assets
            .get(&key)?
            .downcast_ref::<CachedLoad<<Decoder as Asset>::Output>>()?
            .get()?
            .ok()
    }
}
