//! Argus patch: a single-channel image with a fixed RGB tint.
use super::{ImageId, RenderImage, RenderImageParams};
use crate::AtlasKey;

#[cfg(target_os = "windows")]
pub(super) struct CoverageImage {
    pub(super) mask: image::GrayImage,
    rgb: [u8; 3],
}

impl RenderImage {
    /// A one-frame R8 coverage mask and its straight sRGB colour. Each texel
    /// already includes all stroke and fill opacities.
    #[cfg(target_os = "windows")]
    pub fn from_coverage(mask: image::GrayImage, rgb: [u8; 3]) -> Self {
        let mut image = Self::new(smallvec::SmallVec::new());
        image.coverage = Some(Box::new(CoverageImage { mask, rgb }));
        image
    }

    /// Packed opaque sRGB for a coverage frame, zero for ordinary BGRA frames.
    pub fn coverage_tint(&self) -> u32 {
        #[cfg(target_os = "windows")]
        if let Some(image) = &self.coverage {
            let [r, g, b] = image.rgb;
            return u32::from_be_bytes([255, r, g, b]);
        }
        0
    }

    pub(crate) fn atlas_key(&self, frame_index: usize) -> AtlasKey {
        self.id.atlas_key(frame_index, self.coverage_tint() != 0)
    }
}

impl ImageId {
    pub(crate) fn atlas_key(self, frame_index: usize, _coverage: bool) -> AtlasKey {
        let params = RenderImageParams {
            image_id: self,
            frame_index,
        };
        #[cfg(target_os = "windows")]
        if _coverage {
            return AtlasKey::Coverage(params);
        }
        AtlasKey::Image(params)
    }
}
