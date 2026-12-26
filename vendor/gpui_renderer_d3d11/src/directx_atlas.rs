use etagere::AtlasAllocator;
use parking_lot::Mutex;
use windows::Win32::Graphics::{
    Direct3D11::{
        D3D11_BIND_SHADER_RESOURCE, D3D11_BOX, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT,
        ID3D11Device, ID3D11DeviceContext, ID3D11ShaderResourceView, ID3D11Texture2D,
    },
    Dxgi::Common::{
        DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_R8_UNORM, DXGI_FORMAT_R8G8B8A8_UNORM,
        DXGI_SAMPLE_DESC,
    },
};

use gpui::{
    AtlasBackend, AtlasInvalidationFlag, AtlasKey, AtlasState, AtlasTextureId, AtlasTextureKind,
    AtlasTextureList, AtlasTile, Bounds, DevicePixels, PlatformAtlas, Point, Size,
};

const MAX_PACKED_TILES_PER_TEXTURE: u32 = 16_384;

pub(crate) struct DirectXAtlas {
    state: Mutex<AtlasState<DirectXAtlasTextures>>,
    glyphs_invalidated: AtlasInvalidationFlag,
}

#[path = "atlas_pages.rs"]
mod atlas_pages;

#[path = "atlas_upload.rs"]
mod atlas_upload;

const SHARED_PAGE_SIDE: i32 = 1024;
const MAX_SPARE_PAGES: usize = 16;
const MAX_SPARE_BYTES: u64 = 16 << 20;

// Both image formats share one index space; each page holds only one format.
fn image_kind(kind: AtlasTextureKind) -> bool {
    matches!(
        kind,
        AtlasTextureKind::Polychrome | AtlasTextureKind::Coverage
    )
}

struct DirectXAtlasTextures {
    // Vertical ink extents of polychrome tiles used to size compositor surfaces.
    chart_rows: Option<std::collections::BTreeMap<(u32, u32), std::ops::Range<u32>>>,
    gpu_timing: Option<crate::gpu_timing::GpuTimings<2>>,
    upload_calls: u64,
    upload_bytes: u64,
    popup: bool,
    device: ID3D11Device,
    device_context: ID3D11DeviceContext,
    monochrome_textures: AtlasTextureList<DirectXAtlasTexture>,
    polychrome_textures: AtlasTextureList<DirectXAtlasTexture>,
    subpixel_textures: AtlasTextureList<DirectXAtlasTexture>,
    // Empty pages are detached until an upload of the same format and
    // physical dimensions needs them. See atlas_pages for the expiry policy.
    spares: Vec<DirectXAtlasTexture>,
    staging: Option<atlas_upload::Staging>,
    recycle_pages: bool,
    // Tiles uploaded since the renderer last took them. A recycled page or a
    // freed slot gives the next image the id of the one it replaces.
    fresh: std::collections::HashSet<(AtlasTextureId, u32)>,
}

struct DirectXAtlasTexture {
    accounting: crate::memory_stats::Page,
    id: AtlasTextureId,
    is_image: bool,
    bytes_per_pixel: u32,
    allocator: AtlasAllocator,
    texture: ID3D11Texture2D,
    view: [Option<ID3D11ShaderResourceView>; 1],
    live_atlas_keys: u32,
    returned: Option<std::time::Instant>,
}

impl DirectXAtlas {
    pub(crate) fn new(
        device: &ID3D11Device,
        device_context: &ID3D11DeviceContext,
        chart_layers: bool,
    ) -> Self {
        let state = AtlasState::new(DirectXAtlasTextures {
            chart_rows: chart_layers.then(Default::default),
            gpu_timing: crate::gpu_timing::GpuTimings::from_environment(
                device,
                device_context,
                "atlas-upload",
            ),
            upload_calls: 0,
            upload_bytes: 0,
            popup: false,
            device: device.clone(),
            device_context: device_context.clone(),
            monochrome_textures: Default::default(),
            polychrome_textures: Default::default(),
            subpixel_textures: Default::default(),
            spares: Vec::new(),
            staging: None,
            recycle_pages: false,
            fresh: Default::default(),
        });
        let glyphs_invalidated = state.glyphs_invalidated_flag();
        DirectXAtlas {
            state: Mutex::new(state),
            glyphs_invalidated,
        }
    }

    /// The tiles uploaded since the last call: the pixels behind their ids
    /// may have changed although the primitives that show them did not.
    pub(crate) fn take_fresh_tiles(&self) -> std::collections::HashSet<(AtlasTextureId, u32)> {
        let mut lock = self.state.lock();
        if lock.backend.fresh.is_empty() {
            return Default::default();
        }
        std::mem::take(&mut lock.backend.fresh)
    }

    /// Returns the view backing `id`, or `None` once every tile in it has been
    /// removed. A scene can still reference such a texture when a cached view
    /// replays a paint from before the image was dropped, so callers must skip
    /// those sprites rather than assume the texture exists.
    pub(crate) fn get_texture_view(
        &self,
        id: AtlasTextureId,
    ) -> Option<[Option<ID3D11ShaderResourceView>; 1]> {
        let lock = self.state.lock();
        let texture = lock.backend.texture(id)?;
        Some(texture.view.clone())
    }

    pub(crate) fn chart_rows(&self, tile: &AtlasTile) -> std::ops::Range<u32> {
        self.state
            .lock()
            .backend
            .chart_rows
            .as_ref()
            .and_then(|rows| rows.get(&(tile.texture_id.index, tile.tile_id.0)).cloned())
            .unwrap_or(0..tile.bounds.size.height.0 as u32)
    }

    pub(crate) fn handle_device_lost(
        &self,
        device: &ID3D11Device,
        device_context: &ID3D11DeviceContext,
        chart_layers: bool,
    ) {
        let mut lock = self.state.lock();
        lock.clear(|textures| {
            textures.finish_page_updates(false);
            textures.chart_rows = chart_layers.then(Default::default);
            textures.gpu_timing = crate::gpu_timing::GpuTimings::from_environment(
                device,
                device_context,
                "atlas-upload",
            );
            textures.upload_calls = 0;
            textures.upload_bytes = 0;
            textures.fresh.clear();
            textures.device = device.clone();
            textures.device_context = device_context.clone();
            textures.monochrome_textures = AtlasTextureList::default();
            textures.polychrome_textures = AtlasTextureList::default();
            textures.subpixel_textures = AtlasTextureList::default();
        });
    }

    pub(crate) fn upload_stats(&self) -> (u64, u64) {
        let lock = self.state.lock();
        (lock.backend.upload_calls, lock.backend.upload_bytes)
    }

    /// Release expired pages before presentation. Hidden or resizing
    /// windows also stop collecting them until the next draw.
    pub(crate) fn finish_page_updates(&self, visible: bool) {
        self.state.lock().backend.finish_page_updates(visible);
    }
}

impl PlatformAtlas for DirectXAtlas {
    fn get_or_insert_with<'a>(
        &self,
        key: AtlasKey,
        build: &mut dyn FnMut() -> anyhow::Result<
            Option<(Size<DevicePixels>, std::borrow::Cow<'a, [u8]>)>,
        >,
    ) -> anyhow::Result<Option<AtlasTile>> {
        self.state.lock().get_or_insert_with(key, build)
    }

    fn remove(&self, key: &AtlasKey) {
        self.state.lock().remove(key);
    }

    fn remove_where(&self, predicate: &mut dyn FnMut(&AtlasKey) -> bool) {
        self.state.lock().remove_where(predicate);
    }

    fn texture_bytes(&self, texture_id: AtlasTextureId) -> usize {
        self.state.lock().texture_bytes(texture_id)
    }

    fn take_glyphs_invalidated(&self) -> bool {
        self.glyphs_invalidated.take()
    }
}

impl AtlasBackend for DirectXAtlasTextures {
    fn insert(
        &mut self,
        kind: AtlasTextureKind,
        is_image: bool,
        size: Size<DevicePixels>,
        bytes: &[u8],
    ) -> anyhow::Result<AtlasTile> {
        crate::frame_trace::record(10, bytes.len() as u64);
        if let Some(timing) = &mut self.gpu_timing {
            timing.begin();
        }
        let started = self.gpu_timing.as_ref().map(|_| std::time::Instant::now());
        let result = (|| {
            let tile = self
                .allocate(size, kind, is_image)
                .ok_or_else(|| anyhow::anyhow!("failed to allocate"))?;
            crate::frame_trace::record(25, tile.texture_id.index as u64);
            let uploaded = self.stage_large_tile(&tile, bytes).or_else(|| {
                self.texture(tile.texture_id)?
                    .upload(&self.device_context, tile.bounds, bytes)
            });
            let Some(uploaded) = uploaded else {
                // Do not publish a stale image when the replacement upload is incomplete.
                self.remove(tile);
                anyhow::bail!("atlas upload has fewer bytes than the tile requires");
            };
            crate::frame_trace::record(26, uploaded as u64);
            if image_kind(kind)
                && let Some(rows) = &mut self.chart_rows
            {
                let height = size.height.0 as u32;
                let ink = ink_rows(&bytes[..uploaded], size.width.0 as usize, height, kind);
                if ink != (0..height) {
                    rows.insert((tile.texture_id.index, tile.tile_id.0), ink);
                }
            }
            self.fresh.insert((tile.texture_id, tile.tile_id.0));
            self.upload_calls = self.upload_calls.wrapping_add(1);
            self.upload_bytes = self.upload_bytes.wrapping_add(uploaded as u64);
            crate::frame_trace::record(11, bytes.len() as u64);
            Ok(tile)
        })();
        if let Some(timing) = &mut self.gpu_timing {
            let cpu_us = started.map_or(0., |s| s.elapsed().as_secs_f64() * 1_000_000.);
            timing.finish(|| {
                format!(
                    "\"ok\":{},\"bytes\":{},\"width\":{},\"height\":{},\"uploadCpuUs\":{cpu_us}",
                    result.is_ok(),
                    bytes.len(),
                    size.width.0,
                    size.height.0
                )
            });
        }
        result
    }

    fn remove(&mut self, tile: AtlasTile) {
        let id = tile.texture_id;
        if image_kind(id.kind)
            && let Some(rows) = &mut self.chart_rows
        {
            rows.remove(&(id.index, tile.tile_id.0));
        }

        let textures = match id.kind {
            AtlasTextureKind::Monochrome => &mut self.monochrome_textures,
            AtlasTextureKind::Polychrome | AtlasTextureKind::Coverage => {
                &mut self.polychrome_textures
            }
            AtlasTextureKind::Subpixel => &mut self.subpixel_textures,
        };

        let Some(texture_slot) = textures.textures.get_mut(id.index as usize) else {
            return;
        };

        if let Some(mut texture) = texture_slot.take() {
            texture.allocator.deallocate(tile.tile_id.into());
            texture.decrement_ref_count();
            if texture.is_unreferenced() {
                // Shared pages too: the small curves of a sample all leave
                // theirs before the next sample's are painted.
                if self.recycle_pages
                    && image_kind(id.kind)
                    && self.spares.len() < MAX_SPARE_PAGES
                    && texture.bytes()
                        + self
                            .spares
                            .iter()
                            .map(DirectXAtlasTexture::bytes)
                            .sum::<u64>()
                        <= MAX_SPARE_BYTES
                {
                    texture.allocator.clear();
                    texture.returned = texture.wide_mask().then(std::time::Instant::now);
                    texture.accounting = crate::memory_stats::Page::new(None, texture.bytes());
                    self.spares.push(texture);
                } else {
                    textures.free_list.push(id.index as usize);
                }
            } else {
                *texture_slot = Some(texture);
            }
        }
    }

    fn texture_bytes(&self, texture_id: AtlasTextureId) -> usize {
        self.texture(texture_id)
            .map_or(0, |texture| texture.bytes() as usize)
    }
}

// Called only after a validated image upload. Usually only the transparent
// margins and the edges of the first/last inked row need to be inspected.
fn ink_rows(
    bytes: &[u8],
    width: usize,
    height: u32,
    kind: AtlasTextureKind,
) -> std::ops::Range<u32> {
    if width == 0 || height == 0 {
        return 0..0;
    }
    let coverage = kind == AtlasTextureKind::Coverage;
    let mut rows = bytes.chunks_exact(if coverage { width } else { width * 4 });
    let has_ink = |row: &[u8]| {
        if coverage {
            row.iter().any(|&a| a != 0)
        } else {
            row.as_chunks::<4>().0.iter().any(|p| p[3] != 0)
        }
    };
    let Some(first) = rows.position(has_ink) else {
        return 0..0;
    };
    let trailing = rows.rev().take_while(|row| !has_ink(row)).count();
    first as u32..height - trailing as u32
}

impl DirectXAtlasTextures {
    fn finish_page_updates(&mut self, visible: bool) {
        self.recycle_pages = visible;
        self.retire_staging(visible);
        self.retire_pages(visible);
    }

    fn allocate(
        &mut self,
        size: Size<DevicePixels>,
        texture_kind: AtlasTextureKind,
        is_image: bool,
    ) -> Option<AtlasTile> {
        // D3D11 texture dimensions. Reject invalid tiles before consulting or
        // creating atlas pages.
        if !(1..=16384).contains(&size.width.0) || !(1..=16384).contains(&size.height.0) {
            return None;
        }
        let oversized_image = image_kind(texture_kind)
            && (size.width.0 > SHARED_PAGE_SIDE || size.height.0 > SHARED_PAGE_SIDE);
        if !oversized_image {
            let compact = self.compact_image(size, texture_kind);
            let textures = match texture_kind {
                AtlasTextureKind::Monochrome => &mut self.monochrome_textures,
                AtlasTextureKind::Polychrome | AtlasTextureKind::Coverage => {
                    &mut self.polychrome_textures
                }
                AtlasTextureKind::Subpixel => &mut self.subpixel_textures,
            };

            // Keep dedicated wide chart pages exclusive to oversized strips so
            // small long-lived icons, dots, or sparklines never pin multi-MiB
            // chart pages across chart revisions or page switches.
            if let Some(tile) = textures
                .iter_mut()
                .rev()
                .filter(|texture| {
                    texture.accepts(texture_kind, compact) && texture.is_image == is_image
                })
                .find_map(|texture| texture.allocate(size))
            {
                return Some(tile);
            }
        }

        self.allocate_page(size, texture_kind, is_image)
    }

    fn allocate_page(
        &mut self,
        min_size: Size<DevicePixels>,
        kind: AtlasTextureKind,
        is_image: bool,
    ) -> Option<AtlasTile> {
        let size = self.page_size(min_size, kind);
        if image_kind(kind)
            && let Some(i) = self.spares.iter().position(|page| {
                page.id.kind == kind && page.allocator.size() == device_size_to_etagere(size)
            })
        {
            let mut page = self.spares.swap_remove(i);
            page.returned = None;
            let index = page.id.index as usize;
            // A spare is empty, so it can change between images and glyphs.
            page.is_image = is_image;
            if let Some(tile) = page.allocate(min_size) {
                page.trace_page("reuse");
                page.accounting = crate::memory_stats::Page::new(Some(kind), page.bytes());
                self.polychrome_textures.textures[index] = Some(page);
                return Some(tile);
            }
            self.polychrome_textures.free_list.push(index);
        }
        let pixel_format;
        let bind_flag;
        let bytes_per_pixel;
        match kind {
            AtlasTextureKind::Monochrome | AtlasTextureKind::Coverage => {
                pixel_format = DXGI_FORMAT_R8_UNORM;
                bind_flag = D3D11_BIND_SHADER_RESOURCE;
                bytes_per_pixel = 1;
            }
            AtlasTextureKind::Polychrome => {
                pixel_format = DXGI_FORMAT_B8G8R8A8_UNORM;
                bind_flag = D3D11_BIND_SHADER_RESOURCE;
                bytes_per_pixel = 4;
            }
            AtlasTextureKind::Subpixel => {
                pixel_format = DXGI_FORMAT_R8G8B8A8_UNORM;
                bind_flag = D3D11_BIND_SHADER_RESOURCE;
                bytes_per_pixel = 4;
            }
        }
        let texture_desc = D3D11_TEXTURE2D_DESC {
            Width: size.width.0 as u32,
            Height: size.height.0 as u32,
            MipLevels: 1,
            ArraySize: 1,
            Format: pixel_format,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: bind_flag.0 as u32,
            CPUAccessFlags: 0,
            MiscFlags: 0,
        };
        let mut texture: Option<ID3D11Texture2D> = None;
        crate::frame_trace::record(
            27,
            (texture_desc.Width as u64) << 32 | texture_desc.Height as u64,
        );
        unsafe {
            // This only returns None if the device is lost, which we will recreate later.
            // So it's ok to return None here.
            self.device
                .CreateTexture2D(&texture_desc, None, Some(&mut texture))
                .ok()?;
        }
        let texture = texture.unwrap();
        crate::frame_trace::record(28, 0);

        let texture_list = match kind {
            AtlasTextureKind::Monochrome => &mut self.monochrome_textures,
            AtlasTextureKind::Polychrome | AtlasTextureKind::Coverage => {
                &mut self.polychrome_textures
            }
            AtlasTextureKind::Subpixel => &mut self.subpixel_textures,
        };
        let index = texture_list.free_list.last().copied();
        let view = unsafe {
            let mut view = None;
            self.device
                .CreateShaderResourceView(&texture, None, Some(&mut view))
                .ok()?;
            [view]
        };
        let mut atlas_texture = DirectXAtlasTexture {
            accounting: crate::memory_stats::Page::new(
                Some(kind),
                u64::from(texture_desc.Width)
                    * u64::from(texture_desc.Height)
                    * u64::from(bytes_per_pixel),
            ),
            id: AtlasTextureId {
                index: index.unwrap_or(texture_list.textures.len()) as u32,
                kind,
            },
            is_image,
            bytes_per_pixel,
            allocator: AtlasAllocator::new(device_size_to_etagere(size)),
            texture,
            view,
            live_atlas_keys: 0,
            returned: None,
        };
        // Publish an atlas page only once it contains its first tile.
        atlas_texture.trace_page("create");
        let tile = atlas_texture.allocate(min_size)?;
        if let Some(ix) = texture_list.free_list.pop() {
            texture_list.textures[ix] = Some(atlas_texture);
        } else {
            texture_list.textures.push(Some(atlas_texture));
        }
        Some(tile)
    }

    fn texture(&self, id: AtlasTextureId) -> Option<&DirectXAtlasTexture> {
        let textures = match id.kind {
            AtlasTextureKind::Monochrome => &self.monochrome_textures,
            AtlasTextureKind::Polychrome | AtlasTextureKind::Coverage => &self.polychrome_textures,
            AtlasTextureKind::Subpixel => &self.subpixel_textures,
        };
        textures
            .textures
            .get(id.index as usize)?
            .as_ref()
            .filter(|texture| texture.id == id)
    }
}

impl DirectXAtlasTexture {
    fn is_dedicated_image(&self) -> bool {
        if !image_kind(self.id.kind) {
            return false;
        }
        let size = self.allocator.size();
        size.width.max(size.height) > SHARED_PAGE_SIDE
    }
    fn bytes(&self) -> u64 {
        let size = self.allocator.size();
        size.width as u64 * size.height as u64 * u64::from(self.bytes_per_pixel)
    }
    fn trace_page(&self, action: &str) {
        static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        if *ENABLED.get_or_init(|| std::env::var_os("ARGUS_GPUI_DIAGNOSTICS").is_some()) {
            use std::io::Write;
            let size = self.allocator.size();
            let event = if action == "reuse" {
                "gpu-atlas-reuse"
            } else {
                "gpu-atlas-page"
            };
            let _ = writeln!(
                std::io::stdout().lock(),
                "{{\"event\":\"{event}\",\"action\":\"{action}\",\"kind\":\"{:?}\",\"index\":{},\"width\":{},\"height\":{},\"bytes\":{}}}",
                self.id.kind,
                self.id.index,
                size.width,
                size.height,
                self.bytes()
            );
        }
    }
    fn allocate(&mut self, size: Size<DevicePixels>) -> Option<AtlasTile> {
        if !self.is_dedicated_image() && self.live_atlas_keys >= MAX_PACKED_TILES_PER_TEXTURE {
            return None;
        }
        let allocation = self.allocator.allocate(device_size_to_etagere(size))?;
        let tile = AtlasTile {
            texture_id: self.id,
            tile_id: allocation.id.into(),
            bounds: Bounds {
                origin: etagere_point_to_device(allocation.rectangle.min),
                size,
            },
            padding: 0,
        };
        self.live_atlas_keys += 1;
        Some(tile)
    }

    fn upload(
        &self,
        device_context: &ID3D11DeviceContext,
        bounds: Bounds<DevicePixels>,
        bytes: &[u8],
    ) -> Option<usize> {
        // `UpdateSubresource` reads `row_pitch * height` bytes from `bytes` based on the
        // `D3D11_BOX` below. If the caller hands us a slice shorter than that, the driver would
        // over-read past the end of the source buffer (potentially by multiple megabytes), so bail
        // out instead. This is a first-insert path rather than a per-frame one, so the check is
        // effectively free.
        let row_bytes = bounds.size.width.to_bytes(self.bytes_per_pixel as u8) as usize;
        let expected = row_bytes * bounds.size.height.0.max(0) as usize;
        if bytes.len() < expected {
            log::error!(
                "DirectXAtlasTexture::upload: source slice is {} bytes but the {}x{} region \
                 requires {} bytes; skipping upload to avoid a driver over-read",
                bytes.len(),
                bounds.size.width.0,
                bounds.size.height.0,
                expected,
            );
            return None;
        }
        unsafe {
            device_context.UpdateSubresource(
                &self.texture,
                0,
                Some(&D3D11_BOX {
                    left: bounds.left().0 as u32,
                    top: bounds.top().0 as u32,
                    front: 0,
                    right: bounds.right().0 as u32,
                    bottom: bounds.bottom().0 as u32,
                    back: 1,
                }),
                bytes.as_ptr() as _,
                bounds.size.width.to_bytes(self.bytes_per_pixel as u8),
                0,
            );
        }
        Some(expected)
    }

    fn decrement_ref_count(&mut self) {
        self.live_atlas_keys -= 1;
    }

    fn is_unreferenced(&mut self) -> bool {
        self.live_atlas_keys == 0
    }
}

impl Drop for DirectXAtlasTexture {
    fn drop(&mut self) {
        self.trace_page("release");
    }
}

fn device_size_to_etagere(size: Size<DevicePixels>) -> etagere::Size {
    etagere::Size::new(size.width.into(), size.height.into())
}

fn etagere_point_to_device(value: etagere::Point) -> Point<DevicePixels> {
    Point {
        x: DevicePixels::from(value.x),
        y: DevicePixels::from(value.y),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{ImageId, RenderImageParams};
    use std::borrow::Cow;
    use windows::Win32::{
        Foundation::HMODULE,
        Graphics::{
            Direct3D::D3D_DRIVER_TYPE_WARP,
            Direct3D11::{D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION, D3D11CreateDevice},
        },
    };

    fn create_atlas() -> Option<DirectXAtlas> {
        let mut device: Option<ID3D11Device> = None;
        let mut device_context: Option<ID3D11DeviceContext> = None;
        unsafe {
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_WARP,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut device_context),
            )
        }
        .ok()?;
        Some(DirectXAtlas::new(&device?, &device_context?, false))
    }

    fn make_image_key(image_id: usize) -> AtlasKey {
        AtlasKey::Image(RenderImageParams {
            image_id: ImageId(image_id),
            frame_index: 0,
        })
    }

    fn insert_tile(atlas: &DirectXAtlas, key: AtlasKey, size: Size<DevicePixels>) -> AtlasTile {
        atlas
            .get_or_insert_with(key, &mut || {
                let byte_count = (size.width.0 as usize) * (size.height.0 as usize) * 4;
                Ok(Some((size, Cow::Owned(vec![0u8; byte_count]))))
            })
            .expect("allocation should succeed")
            .expect("callback returns Some")
    }

    #[test]
    fn test_remove_deallocates_tile_space_for_reuse() {
        let Some(atlas) = create_atlas() else {
            return;
        };

        // Keep both tiles in the shared chart page size class.
        let small = Size {
            width: DevicePixels(192),
            height: DevicePixels(64),
        };
        let big = Size {
            width: DevicePixels(700),
            height: DevicePixels(700),
        };

        let keeper_key = make_image_key(1);
        let big_key_a = make_image_key(2);
        let big_key_b = make_image_key(3);

        let keeper_tile = insert_tile(&atlas, keeper_key, small);
        let tile_a = insert_tile(&atlas, big_key_a.clone(), big);
        assert_eq!(keeper_tile.texture_id, tile_a.texture_id);

        atlas.remove(&big_key_a);

        let tile_b = insert_tile(&atlas, big_key_b, big);
        assert_eq!(tile_b.texture_id, keeper_tile.texture_id);
    }

    #[test]
    fn test_oversized_tiles_use_dedicated_exact_size_textures() {
        let Some(atlas) = create_atlas() else {
            return;
        };

        let wide = Size {
            width: DevicePixels(1400),
            height: DevicePixels(300),
        };
        let small = Size {
            width: DevicePixels(32),
            height: DevicePixels(32),
        };

        let wide_key = make_image_key(1);
        let small_key = make_image_key(2);

        let wide_tile = insert_tile(&atlas, wide_key.clone(), wide);
        let small_tile = insert_tile(&atlas, small_key, small);

        assert_ne!(wide_tile.texture_id, small_tile.texture_id);
        atlas.remove(&wide_key);
        assert!(atlas.get_texture_view(wide_tile.texture_id).is_none());
        assert!(atlas.get_texture_view(small_tile.texture_id).is_some());
    }

    #[test]
    fn test_tiny_tile_churn_does_not_overlap_live_tile() {
        let Some(atlas) = create_atlas() else {
            return;
        };

        let total = 65_535usize;
        let tiny = Size {
            width: DevicePixels(1),
            height: DevicePixels(1),
        };
        let mut tiles = Vec::with_capacity(total);
        for index in 0..total {
            tiles.push(insert_tile(&atlas, make_image_key(index + 1), tiny));
        }

        let keeper_tile = *tiles.last().expect("keeper tile should exist");
        for index in 0..(total - 1) {
            atlas.remove(&make_image_key(index + 1));
        }

        let replacement = insert_tile(&atlas, make_image_key(total + 1), tiny);
        if replacement.texture_id == keeper_tile.texture_id {
            assert_ne!(replacement.bounds.origin, keeper_tile.bounds.origin);
        }
    }

    // Argus patch: its tests, in a file of their own (src/directx_atlas_tests.rs).
    #[path = "../../directx_atlas_tests.rs"]
    mod argus_tests;
}
