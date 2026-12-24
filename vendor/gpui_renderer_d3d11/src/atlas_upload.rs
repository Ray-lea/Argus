//! Reuse a CPU-writable surface for large BGRA strips, avoiding a fresh
//! driver upload buffer on each UpdateSubresource during an animated zoom.
use super::*;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CPU_ACCESS_WRITE, D3D11_MAP_FLAG_DO_NOT_WAIT, D3D11_MAP_WRITE, D3D11_MAPPED_SUBRESOURCE,
    D3D11_USAGE_STAGING,
};

const MIN_BYTES: usize = 1 << 20;
const MAX_BYTES: u64 = 16 << 20;

pub(super) struct Staging {
    texture: ID3D11Texture2D,
    width: u32,
    height: u32,
}

fn large_image(page: &DirectXAtlasTexture) -> bool {
    page.is_image
        && page.id.kind == AtlasTextureKind::Polychrome
        && page.is_dedicated_image()
        && (MIN_BYTES as u64..=MAX_BYTES).contains(&page.bytes())
}

impl DirectXAtlasTextures {
    pub(super) fn retire_staging(&mut self, visible: bool) {
        if self.staging.is_some()
            && (!visible
                || !self
                    .polychrome_textures
                    .textures
                    .iter()
                    .flatten()
                    .any(large_image))
        {
            self.staging = None;
        }
    }

    /// Fall back to the ordinary upload whenever the GPU is still reading
    /// the staging texture. Never stall presentation waiting for a copy.
    pub(super) fn stage_large_tile(&mut self, tile: &AtlasTile, bytes: &[u8]) -> Option<usize> {
        if tile.texture_id.kind != AtlasTextureKind::Polychrome || bytes.len() < MIN_BYTES {
            return None;
        }
        let page = self.texture(tile.texture_id)?;
        if !large_image(page) {
            return None;
        }
        // A lone chart can use the regular path without an extra surface.
        // Start staging when two large strips overlap, as during a cross-fade.
        if self.staging.is_none()
            && !self
                .polychrome_textures
                .textures
                .iter()
                .flatten()
                .any(|other| other.id != tile.texture_id && large_image(other))
        {
            return None;
        }
        let size = page.allocator.size();
        let width = size.width as u32;
        let height = size.height as u32;
        let w = tile.bounds.size.width.0 as u32;
        let h = tile.bounds.size.height.0 as u32;
        let pitch = w as usize * 4;
        let len = pitch * h as usize;
        if len < MIN_BYTES || bytes.len() < len || w > width || h > height {
            return None;
        }
        let dest = page.texture.clone();
        if self
            .staging
            .as_ref()
            .is_none_or(|s| s.width < w || s.height < h)
        {
            let mut resource = None;
            let desc = D3D11_TEXTURE2D_DESC {
                Width: width,
                Height: height,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                Usage: D3D11_USAGE_STAGING,
                CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
                ..Default::default()
            };
            unsafe {
                self.device
                    .CreateTexture2D(&desc, None, Some(&mut resource))
            }
            .ok()?;
            self.staging = Some(Staging {
                texture: resource?,
                width,
                height,
            });
        }
        let from = &self.staging.as_ref()?.texture;
        let ctx = &self.device_context;
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        // SAFETY: The mapped texture is a single BGRA subresource large
        // enough for all h rows. Only the validated tile rectangle is copied.
        unsafe {
            ctx.Map(
                from,
                0,
                D3D11_MAP_WRITE,
                D3D11_MAP_FLAG_DO_NOT_WAIT.0 as u32,
                Some(&mut mapped),
            )
            .ok()?;
            let row_pitch = mapped.RowPitch as usize;
            if mapped.pData.is_null() || row_pitch < pitch {
                ctx.Unmap(from, 0);
                return None;
            }
            for (y, row) in bytes[..len].chunks_exact(pitch).enumerate() {
                std::ptr::copy_nonoverlapping(
                    row.as_ptr(),
                    mapped.pData.cast::<u8>().add(y * row_pitch),
                    pitch,
                );
            }
            ctx.Unmap(from, 0);
            let area = D3D11_BOX {
                left: 0,
                top: 0,
                front: 0,
                right: w,
                bottom: h,
                back: 1,
            };
            ctx.CopySubresourceRegion(
                &dest,
                0,
                tile.bounds.left().0 as u32,
                tile.bounds.top().0 as u32,
                0,
                from,
                0,
                Some(&area),
            );
        }
        Some(len)
    }
}
