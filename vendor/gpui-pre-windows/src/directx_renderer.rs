use std::{
    collections::VecDeque,
    ops::Range,
    slice,
    sync::{Arc, OnceLock},
};

use anyhow::{Context, Result};
use gpui_util::ResultExt;
use windows::{
    Win32::{
        Foundation::{HWND, RECT, S_OK},
        Graphics::{
            Direct3D::*,
            Direct3D11::*,
            DirectComposition::*,
            DirectWrite::*,
            Dxgi::{Common::*, *},
        },
    },
    core::{HSTRING, Interface},
};

use crate::device_fallback::{self, Stage};
use crate::directx_renderer::shader_resources::{RawShaderBytes, ShaderModule, ShaderTarget};
use crate::*;
use gpui::*;

#[cfg(test)]
#[path = "retained_tests.rs"]
mod retained_tests;

#[path = "chart_composition.rs"]
mod chart_composition;

#[path = "composition_overlay.rs"]
mod composition_overlay;
use composition_overlay::CompositionOverlay;

#[path = "scene_cache.rs"]
mod scene_cache;
#[path = "scroll_canvas.rs"]
mod scroll_canvas;
#[path = "scroll_copy.rs"]
mod scroll_copy;
#[cfg(debug_assertions)]
#[path = "shader_cache.rs"]
mod shader_cache;

#[path = "frame_damage.rs"]
mod frame_damage;
use frame_damage::{
    Damage, Frames, flip_buffer_count, large_window, merge_damage, overlaps, passes,
    present_regions,
};
#[path = "scene_split.rs"]
mod scene_split;
use scene_split::{
    ChartBoundary, batch_last_order, independent_sprite_regions, primitive_count, split_batches,
    subtract_rect, suffix_damage,
};
#[path = "retained_frame.rs"]
mod retained_frame;
use retained_frame::{Base, FrameReport, Last};
#[path = "batch_constants.rs"]
mod batch_constants;
use batch_constants::BatchConstants;
#[path = "composed_present.rs"]
mod composed_present;
use composed_present::{FlatBitmap, composed_present_requested};
#[path = "argus_renderer.rs"]
mod argus_renderer;
#[path = "resize_timing.rs"]
mod resize_timing;
#[path = "subpixel_backdrop.rs"]
mod subpixel_backdrop;
pub(crate) use argus_renderer::{PresentOutcome, is_device_lost_error};

const TAKEOVER_PASSES: usize = 4;

pub(crate) const DISABLE_DIRECT_COMPOSITION: &str = "GPUI_DISABLE_DIRECT_COMPOSITION";
const RENDER_TARGET_FORMAT: DXGI_FORMAT = DXGI_FORMAT_B8G8R8A8_UNORM;
const MAX_INSTANCE_BUFFER_SIZE: usize = 256 * 1024 * 1024;

pub(crate) struct FontInfo {
    pub gamma_ratios: [f32; 4],
    pub grayscale_enhanced_contrast: f32,
    pub subpixel_enhanced_contrast: f32,
    pub is_bgr: bool,
}

pub(crate) struct DirectXRenderer {
    hwnd: HWND,
    atlas: Arc<DirectXAtlas>,
    gpu_timing: Option<crate::gpu_timing::GpuTimings<5>>,
    work: FrameWork,
    last_atlas_stats: (u64, u64),
    devices: Option<DirectXRendererDevices>,
    resources: Option<DirectXResources>,
    globals: DirectXGlobalElements,
    pipelines: DirectXRenderPipelines,
    direct_composition: Option<DirectComposition>,
    /// Requested and presented dim clocks survive surface and device replacement.
    overlay_clock: Option<(OverlayFade, OverlayFade)>,
    font_info: &'static FontInfo,
    /// Atlas tiles uploaded since the last frame was rendered.
    fresh: scene_cache::FreshTiles,
    /// The primitives of the last local repaint and their batches, kept for
    /// their buffers.
    local: Scene,
    local_batches: Vec<PrimitiveBatch>,
    chart_motion: chart_composition::ChartMotion,
    subpixel_backdrop: subpixel_backdrop::SubpixelBackdrop,

    width: u32,
    height: u32,

    /// Whether we want to skip drwaing due to device lost events.
    ///
    /// In that case we want to discard the first frame that we draw as we got reset in the middle of a frame
    /// meaning we lost all the allocated gpu textures and scene resources.
    skip_draws: bool,
    disable_direct_composition: bool,
    /// The adapter request the devices were created for.
    request: gpui::WindowsGraphicsRequest,
    /// What showed the window before a requested change of device, still on
    /// screen until the new device has presented a frame or the window hides
    /// (`finish_device_change`).
    retired: Option<Retired>,
    /// Whether the composed swap chain still awaits DirectComposition binding
    /// on its first successful present (`finish_device_change`).
    swapchain_bind_pending: bool,
    /// Whether the compositor root must be restored to the swap visual after a
    /// deferred `PresentOutcome::Busy` frame.
    restore_root_pending: bool,
    /// Set when composition takeover fails on a healthy device and the window
    /// needs a recovery pass to switch onto an HWND swap chain.
    recovery_required: bool,
    /// The scroll containers of earlier scenes, by id, with the frame sequence last prepainted.
    scroll_seen: std::collections::HashMap<usize, (ScrollRegion, u64)>,
    scroll_seq: u64,
    scroll_blocks_charts: bool,
    scroll_blocks_until: Option<std::time::Instant>,
}

/// The objects of a replaced device that still works, released in this
/// order: the composition target and its tree, the swap chain, the device.
#[derive(Default)]
struct Retired(
    Option<DirectComposition>,
    Option<DirectXResources>,
    Option<DirectXRendererDevices>,
);

/// Direct3D objects
#[derive(Clone)]
pub(crate) struct DirectXRendererDevices {
    pub(crate) adapter: IDXGIAdapter1,
    outputless: bool,
    pub(crate) dxgi_factory: IDXGIFactory6,
    pub(crate) device: ID3D11Device,
    pub(crate) device_context: ID3D11DeviceContext,
    device_context1: Option<ID3D11DeviceContext1>,
    dxgi_device: Option<IDXGIDevice>,
    annotation: Option<ID3DUserDefinedAnnotation>,
}

struct DirectXResources {
    /// The static prefix of the scene last drawn with one, while
    /// `prefix_key` names it.
    prefix: Option<ID3D11Texture2D>,
    prefix_view: Option<ID3D11ShaderResourceView>,
    compose_prefix: bool,
    /// The window pixel the render target's first pixel stands for.
    target_origin: [i32; 2],
    prefix_key: Option<(u64, ChartBoundary, bool)>,
    /// Changes only when pixels are written to the prefix texture.
    prefix_generation: u64,
    /// Where the current chart output bitmap can differ from the cached prefix.
    /// Unknown until that bitmap and the prefix have been synchronized.
    backdrop_damage: Option<Damage>,
    /// The prefix ink of the last frame drawn over a cached prefix.
    prefix_snapshot: Option<scene_cache::Snapshot>,
    prefix_scissor: ID3D11RasterizerState,
    rasterizer: ID3D11RasterizerState,
    /// Where the last drawn suffix painted, and its ink.
    suffix_damage: Option<Vec<RECT>>,
    suffix_snapshot: Option<scene_cache::Snapshot>,
    /// Buffers of replaced snapshots, filled again by later frames.
    spare: Vec<scene_cache::Snapshot>,
    /// How the last frame was drawn, for the next one to compare with.
    last: Option<Last>,
    /// The last frame repainted its whole prefix for a change that was not
    /// local: the next such frame does not keep its prefix either.
    streak: bool,
    frames: Frames,
    present_dirty: Option<Vec<RECT>>,
    /// Latched false if the driver rejects `DXGI_PRESENT_DO_NOT_WAIT` with
    /// `DXGI_ERROR_INVALID_CALL` so subsequent frames skip the redundant retry.
    do_not_wait_supported: bool,
    // Direct3D rendering objects
    swap_chain: IDXGISwapChain1,
    render_target: Option<ID3D11Texture2D>,
    render_target_view: Option<ID3D11RenderTargetView>,

    depth_stencil_view: Option<ID3D11DepthStencilView>,
    /// The last frame, kept while a list scrolls (`scroll_copy`).
    scroll_copy: Option<scroll_copy::ScrollCopy>,
    scroll_copy_retry_at: Option<std::time::Instant>,
    scroll_scratch: scene_cache::ScrollScratch,

    // Cached viewport
    viewport: D3D11_VIEWPORT,
}

struct DirectXRenderPipelines {
    uploaded_revision: Option<u64>,
    shadow_pipeline: PipelineState<Shadow>,
    quad_pipeline: PipelineState<Quad>,
    opaque_quad_pipeline: OpaqueQuadPipeline,
    path_tile_pipeline: PipelineState<PathTile>,
    path_curves: StructuredBuffer<PathCurve>,
    path_paints: StructuredBuffer<PathPaint>,
    underline_pipeline: PipelineState<Underline>,
    mono_sprites: PipelineState<MonochromeSprite>,
    subpixel_sprites: PipelineState<SubpixelSprite>,
    poly_sprites: PipelineState<PolychromeSprite>,
}

#[derive(Clone, Copy, Default)]
struct FrameWork {
    copies: u64,
    copy_pixels: u64,
    clears: u64,
}

struct DirectXGlobalElements {
    replacement_blend: ID3D11BlendState,
    /// Straight-alpha source-over for R8 coverage images (`over_coverage` in argus_sprites.hlsl).
    coverage_blend: ID3D11BlendState,
    last_params: Option<GlobalParams>,
    global_params_buffer: Option<ID3D11Buffer>,
    batch_params: BatchConstants,
    sampler: Option<ID3D11SamplerState>,
}

struct Annotation<'a>(&'a ID3DUserDefinedAnnotation);

impl<'a> Annotation<'a> {
    fn new(annotation: &'a ID3DUserDefinedAnnotation, label: HSTRING) -> Self {
        unsafe { annotation.BeginEvent(&label) };
        Self(annotation)
    }
}

impl Drop for Annotation<'_> {
    fn drop(&mut self) {
        unsafe { self.0.EndEvent() };
    }
}

struct DirectComposition {
    comp_device: IDCompositionDevice,
    comp_target: IDCompositionTarget,
    swap_visual: Option<IDCompositionVisual>,
    /// With `ARGUS_GPUI_COMPOSED_PRESENT`: the bitmap `swap_visual` shows in
    /// place of the flip chain.
    flat: Option<FlatBitmap>,
    overlay: Option<CompositionOverlay>,
    overlay_unavailable: bool,
    charts: chart_composition::ChartComposition,
}

impl DirectXRendererDevices {
    pub(crate) fn new(
        directx_devices: &DirectXDevices,
        disable_direct_composition: bool,
    ) -> Result<Self> {
        let DirectXDevices {
            adapter,
            dxgi_factory,
            device,
            device_context,
            ..
        } = directx_devices;
        let dxgi_device = if disable_direct_composition {
            None
        } else {
            Some(device.cast().context("Creating DXGI device")?)
        };
        let annotation = device_context.cast().ok();
        let device_context1 = device_context.cast().ok();

        Ok(Self {
            adapter: adapter.clone(),
            outputless: resize_timing::outputless(adapter),
            dxgi_factory: dxgi_factory.clone(),
            device: device.clone(),
            device_context: device_context.clone(),
            device_context1,
            dxgi_device,
            annotation,
        })
    }
}

impl DirectXRenderer {
    pub(crate) fn new(
        hwnd: HWND,
        directx_devices: &DirectXDevices,
        disable_direct_composition: bool,
    ) -> Result<Self> {
        if disable_direct_composition {
            log::info!("Direct Composition is disabled.");
        }
        device_fallback::injected_failure(directx_devices)?;

        let mut disable_direct_composition = disable_direct_composition;
        let mut devices = DirectXRendererDevices::new(directx_devices, disable_direct_composition)
            .map_err(device_fallback::at(Stage::Devices))?;

        let mut hwnd_swap_chain = disable_direct_composition || windows_opaque_window_requested();
        let mut resources = match DirectXResources::new(&devices, 1, 1, hwnd, hwnd_swap_chain) {
            Ok(resources) => resources,
            Err(error)
                if !hwnd_swap_chain
                    && device_fallback::is_swap_chain_stage(&error)
                    && !is_device_lost_error(&error)
                    && unsafe { devices.device.GetDeviceRemovedReason() }.is_ok() =>
            {
                device_fallback::log_renderer_failure(
                    "swap chain composition fallback",
                    &error,
                    directx_devices,
                );
                log::warn!(
                    target: "argus::graphics",
                    "Falling back to HWND swap chain without DirectComposition"
                );
                disable_direct_composition = true;
                hwnd_swap_chain = true;
                devices = DirectXRendererDevices::new(directx_devices, true)
                    .map_err(device_fallback::at(Stage::Devices))?;
                DirectXResources::new(&devices, 1, 1, hwnd, true)
                    .context("Creating DirectX resources")?
            }
            Err(error) => return Err(error).context("Creating DirectX resources"),
        };
        let globals = DirectXGlobalElements::new(&devices.device)
            .map_err(device_fallback::at(Stage::Globals))?;
        let pipelines = DirectXRenderPipelines::new(&devices.device)
            .map_err(device_fallback::at(Stage::Pipelines))?;

        let direct_composition = match DirectComposition::for_window(
            &devices,
            hwnd,
            (!hwnd_swap_chain).then_some(&resources.swap_chain),
        ) {
            Ok(composition) => composition,
            Err(error)
                if !hwnd_swap_chain
                    && !is_device_lost_error(&error)
                    && unsafe { devices.device.GetDeviceRemovedReason() }.is_ok() =>
            {
                let wrapped = device_fallback::at(Stage::Composition)(error);
                device_fallback::log_renderer_failure(
                    "direct composition fallback",
                    &wrapped,
                    directx_devices,
                );
                log::warn!(
                    target: "argus::graphics",
                    "Falling back to HWND swap chain without DirectComposition"
                );
                disable_direct_composition = true;
                devices = DirectXRendererDevices::new(directx_devices, true)
                    .map_err(device_fallback::at(Stage::Devices))?;
                resources = DirectXResources::new(&devices, 1, 1, hwnd, true)
                    .context("Creating DirectX resources")?;
                None
            }
            Err(error) => return Err(device_fallback::at(Stage::Composition)(error)),
        };

        let atlas = Arc::new(DirectXAtlas::new(
            &devices.device,
            &devices.device_context,
            direct_composition
                .as_ref()
                .is_some_and(|c| c.charts.enabled()),
        ));
        Ok(DirectXRenderer {
            hwnd,
            atlas,
            gpu_timing: crate::gpu_timing::GpuTimings::from_environment(
                &devices.device,
                &devices.device_context,
                "render",
            ),
            work: FrameWork::default(),
            last_atlas_stats: (0, 0),
            devices: Some(devices),
            resources: Some(resources),
            globals,
            pipelines,
            direct_composition,
            overlay_clock: None,
            font_info: Self::get_font_info(),
            fresh: Default::default(),
            local: Scene::default(),
            local_batches: Vec::new(),
            chart_motion: Default::default(),
            subpixel_backdrop: Default::default(),
            width: 1,
            height: 1,
            skip_draws: false,
            disable_direct_composition,
            request: directx_devices.request,
            retired: None,
            swapchain_bind_pending: false,
            restore_root_pending: false,
            recovery_required: false,
            scroll_seen: Default::default(),
            scroll_seq: 0,
            scroll_blocks_charts: false,
            scroll_blocks_until: None,
        })
    }

    pub(crate) fn sprite_atlas(&self) -> Arc<dyn PlatformAtlas> {
        self.atlas.clone()
    }

    pub(crate) fn flush_spare_atlas_pages(&self) {
        self.atlas.finish_page_updates(false);
    }

    fn discard_depth_buffer(&self) -> Option<()> {
        let context1 = self.devices.as_ref()?.device_context1.as_ref()?;
        let depth_stencil_view = self.resources.as_ref()?.depth_stencil_view.as_ref()?;
        unsafe { context1.DiscardView(depth_stencil_view) };
        Some(())
    }

    fn set_viewport_depth_range(&self, minimum_depth: f32, maximum_depth: f32) -> Result<()> {
        let devices = self.devices.as_ref().context("devices missing")?;
        let resources = self.resources.as_ref().context("resources missing")?;
        // Equal endpoints collapse every shader depth to the same value.
        let viewport = D3D11_VIEWPORT {
            MinDepth: minimum_depth,
            MaxDepth: maximum_depth,
            ..resources.viewport
        };
        unsafe {
            devices
                .device_context
                .RSSetViewports(Some(slice::from_ref(&viewport)))
        };
        Ok(())
    }

    fn draw_opaque_quads(&self, quad_count: usize) -> Result<()> {
        let devices = self.devices.as_ref().context("devices missing")?;
        self.pipelines.opaque_quad_pipeline.draw(
            &devices.device_context,
            &self.pipelines.quad_pipeline,
            self.globals
                .batch_params
                .legacy
                .as_ref()
                .context("batch params buffer missing")?,
            quad_count as u32,
        )
    }

    pub(crate) fn resize(&mut self, new_size: Size<DevicePixels>) -> Result<()> {
        let width = new_size.width.0.max(1) as u32;
        let height = new_size.height.0.max(1) as u32;
        if self.width == width && self.height == height {
            return Ok(());
        }
        let timing = resize_timing::Resize::begin(width, height);
        self.atlas.finish_page_updates(false);
        if let Some(comp) = &mut self.direct_composition {
            comp.charts.resize_surfaces(width, height);
        }
        self.width = width;
        self.height = height;
        self.scroll_blocks_charts = false;
        self.scroll_blocks_until = None;

        // Clear the render target before resizing
        let devices = self.devices.as_ref().context("devices missing")?;
        unsafe { devices.device_context.OMSetRenderTargets(None, None) };
        let resources = self.resources.as_mut().context("resources missing")?;
        resources.render_target.take();
        resources.render_target_view.take();
        let buffers = timing.buffers();

        // Resizing the swap chain requires a call to the underlying DXGI adapter, which can return the device removed error.
        // The app might have moved to a monitor that's attached to a different graphics device.
        // When a graphics device is removed or reset, the desktop resolution often changes, resulting in a window size change.
        // But here we just return the error, because we are handling device lost scenarios elsewhere.
        unsafe {
            resources
                .swap_chain
                .ResizeBuffers(
                    flip_buffer_count(width, height) as u32,
                    width,
                    height,
                    RENDER_TARGET_FORMAT,
                    DXGI_SWAP_CHAIN_FLAG(0),
                )
                .context("Failed to resize swap chain")?;
        }

        let views = timing.views();
        resources.recreate_resources(devices, width, height)?;
        timing.finish(buffers, views, devices.outputless);
        if chart_composition::diagnostics()
            && let Ok(desc) = unsafe { resources.swap_chain.GetDesc1() }
        {
            println!(
                "{{\"event\":\"gpu-flip-buffers\",\"width\":{width},\"height\":{height},\"count\":{}}}",
                desc.BufferCount
            );
        }

        unsafe {
            devices
                .device_context
                .OMSetRenderTargets(Some(slice::from_ref(&resources.render_target_view)), None);
        }

        Ok(())
    }

    fn upload_scene_buffers(&mut self, scene: &Scene) -> Result<()> {
        let devices = self.devices.as_ref().context("devices missing")?;

        // Only quad and color-sprite bounds can change during retained animation.
        // New scenes and recreated GPU buffers always upload the complete data.
        let reuse_static = scene.paint_revision != 0
            && self.pipelines.uploaded_revision == Some(scene.paint_revision);
        if !reuse_static && !scene.shadows.is_empty() {
            self.pipelines.shadow_pipeline.update_buffer(
                &devices.device,
                &devices.device_context,
                &scene.shadows,
            )?;
        }

        let moving_quads = scene
            .animated_order
            .is_some_and(|order| scene.quads.last().is_some_and(|quad| quad.order >= order));
        if !scene.quads.is_empty() && (!reuse_static || moving_quads) {
            self.pipelines.quad_pipeline.update_buffer(
                &devices.device,
                &devices.device_context,
                &scene.quads,
            )?;
        }

        if !scene.paths.is_empty() {
            let mut paints = Vec::with_capacity(scene.paths.len());
            let mut curves = Vec::new();
            let mut tiles = Vec::new();
            for path in &scene.paths {
                path.append_to(&mut paints, &mut curves, &mut tiles);
            }

            self.pipelines.path_tile_pipeline.update_buffer(
                &devices.device,
                &devices.device_context,
                &tiles,
            )?;
            self.pipelines
                .path_curves
                .write(&devices.device, &devices.device_context, &curves)?;
            self.pipelines
                .path_paints
                .write(&devices.device, &devices.device_context, &paints)?;
            let uploaded = &self.pipelines.path_tile_pipeline.upload_bytes;
            let bytes =
                std::mem::size_of_val(curves.as_slice()) + std::mem::size_of_val(paints.as_slice());
            uploaded.set(uploaded.get().wrapping_add(bytes as u64));
            let buffers = [
                self.pipelines.path_curves.view.clone(),
                self.pipelines.path_paints.view.clone(),
            ];
            unsafe {
                devices
                    .device_context
                    .VSSetShaderResources(4, Some(&buffers));
                devices
                    .device_context
                    .PSSetShaderResources(4, Some(&buffers));
            }
        }

        if !reuse_static && !scene.underlines.is_empty() {
            self.pipelines.underline_pipeline.update_buffer(
                &devices.device,
                &devices.device_context,
                &scene.underlines,
            )?;
        }

        if !reuse_static && !scene.monochrome_sprites.is_empty() {
            self.pipelines.mono_sprites.update_buffer(
                &devices.device,
                &devices.device_context,
                &scene.monochrome_sprites,
            )?;
        }

        if !reuse_static && !scene.subpixel_sprites.is_empty() {
            self.pipelines.subpixel_sprites.update_buffer(
                &devices.device,
                &devices.device_context,
                &scene.subpixel_sprites,
            )?;
        }

        if !scene.polychrome_sprites.is_empty() {
            self.pipelines.poly_sprites.update_buffer(
                &devices.device,
                &devices.device_context,
                &scene.polychrome_sprites,
            )?;
        }

        self.pipelines.uploaded_revision = Some(scene.paint_revision);
        Ok(())
    }

    fn draw_paths(&mut self, tile_range: Range<usize>) -> Result<()> {
        if tile_range.is_empty() {
            return Ok(());
        }
        let devices = self.devices.as_ref().context("devices missing")?;
        unsafe {
            devices
                .device_context
                .VSSetConstantBuffers(1, Some(slice::from_ref(&self.globals.batch_params.legacy)))
        };
        self.pipelines.path_tile_pipeline.draw_range(
            &devices.device_context,
            self.globals
                .batch_params
                .legacy
                .as_ref()
                .context("batch params buffer missing")?,
            tile_range.start as u32,
            tile_range.len() as u32,
        )
    }

    fn draw_surfaces(&mut self, surfaces: &[PaintSurface]) -> Result<()> {
        if surfaces.is_empty() {
            return Ok(());
        }
        Ok(())
    }

    pub(crate) fn gpu_specs(&self) -> Result<GpuSpecs> {
        let devices = self.devices.as_ref().context("devices missing")?;
        let desc = unsafe { devices.adapter.GetDesc1() }?;
        let is_software_emulated = (desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32) != 0;
        let device_name = String::from_utf16_lossy(&desc.Description)
            .trim_matches(char::from(0))
            .to_string();
        let driver_name = match desc.VendorId {
            0x10DE => "NVIDIA Corporation".to_string(),
            0x1002 => "AMD Corporation".to_string(),
            0x8086 => "Intel Corporation".to_string(),
            id => format!("Unknown Vendor (ID: {:#X})", id),
        };
        let driver_version = unsafe { devices.adapter.CheckInterfaceSupport(&IDXGIDevice::IID) }
            .map(|version| {
                format!(
                    "{}.{}.{}.{}",
                    version >> 48,
                    (version >> 32) & 0xFFFF,
                    (version >> 16) & 0xFFFF,
                    version & 0xFFFF
                )
            })
            .context("Failed to get gpu driver info")
            .log_err()
            .unwrap_or("Unknown Driver".to_string());
        Ok(GpuSpecs {
            is_software_emulated,
            device_name,
            driver_name,
            driver_info: driver_version,
        })
    }

    pub(crate) fn adapter_target(&self) -> Option<gpui::WindowsAdapterTarget> {
        let devices = self.devices.as_ref()?;
        crate::directx_devices::adapter_target(&devices.adapter)
    }

    pub(crate) fn get_font_info() -> &'static FontInfo {
        static CACHED_FONT_INFO: OnceLock<FontInfo> = OnceLock::new();
        CACHED_FONT_INFO.get_or_init(|| unsafe {
            let factory: IDWriteFactory5 = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).unwrap();
            let render_params: IDWriteRenderingParams1 =
                factory.CreateRenderingParams().unwrap().cast().unwrap();
            FontInfo {
                gamma_ratios: gpui::get_gamma_correction_ratios(render_params.GetGamma()),
                grayscale_enhanced_contrast: render_params.GetGrayscaleEnhancedContrast(),
                subpixel_enhanced_contrast: render_params.GetEnhancedContrast(),
                is_bgr: render_params.GetPixelGeometry() == DWRITE_PIXEL_GEOMETRY_BGR,
            }
        })
    }

    pub(crate) fn mark_drawable(&mut self) {
        if self.devices.is_some() && self.resources.is_some() {
            self.skip_draws = false;
        }
    }
}

impl DirectXResources {
    pub fn new(
        devices: &DirectXRendererDevices,
        width: u32,
        height: u32,
        hwnd: HWND,
        hwnd_swap_chain: bool,
    ) -> Result<Self> {
        let swap_chain = if hwnd_swap_chain {
            create_swap_chain(&devices.dxgi_factory, &devices.device, hwnd, width, height)
        } else {
            create_swap_chain_for_composition(
                &devices.dxgi_factory,
                &devices.device,
                width,
                height,
            )
        }
        .map_err(device_fallback::at(Stage::SwapChain))?;

        let (render_target, render_target_view, viewport) =
            create_resources(devices, &swap_chain, width, height)
                .map_err(device_fallback::at(Stage::RenderTarget))?;
        if chart_composition::diagnostics()
            && let Ok(desc) = unsafe { swap_chain.GetDesc1() }
        {
            println!(
                "{{\"event\":\"gpu-window-surface\",\"hwndSwapChain\":{hwnd_swap_chain},\"format\":{},\"alphaMode\":{}}}",
                desc.Format.0, desc.AlphaMode.0
            );
        }
        let rasterizer = create_rasterizer_state(&devices.device, false)
            .map_err(device_fallback::at(Stage::Rasterizer))?;
        let prefix_scissor = create_rasterizer_state(&devices.device, true)
            .map_err(device_fallback::at(Stage::Rasterizer))?;
        unsafe {
            devices.device_context.RSSetState(&rasterizer);
        }

        Ok(Self {
            swap_chain,
            prefix: None,
            prefix_view: None,
            compose_prefix: false,
            target_origin: [0; 2],
            prefix_key: None,
            prefix_generation: 0,
            backdrop_damage: None,
            prefix_snapshot: None,
            prefix_scissor,
            rasterizer,
            suffix_damage: None,
            suffix_snapshot: None,
            spare: Vec::new(),
            last: None,
            streak: false,
            frames: Frames::new(flip_buffer_count(width, height)),
            present_dirty: None,
            do_not_wait_supported: true,
            render_target: Some(render_target),
            render_target_view,
            depth_stencil_view: None,
            scroll_copy: None,
            scroll_copy_retry_at: None,
            scroll_scratch: Default::default(),
            viewport,
        })
    }

    #[inline]
    fn recreate_resources(
        &mut self,
        devices: &DirectXRendererDevices,
        width: u32,
        height: u32,
    ) -> Result<()> {
        self.prefix = None;
        self.prefix_view = None;
        self.compose_prefix = false;
        self.forget();
        self.frames = Frames::new(flip_buffer_count(width, height));
        self.present_dirty = None;
        let (render_target, render_target_view, viewport) =
            create_resources(devices, &self.swap_chain, width, height)?;
        self.render_target = Some(render_target);
        self.render_target_view = render_target_view;
        self.depth_stencil_view = None;
        self.scroll_scratch = Default::default();
        self.viewport = viewport;
        Ok(())
    }

    /// Nothing drawn before can be trusted: neither the render target's
    /// buffers nor the cached prefix.
    fn forget(&mut self) {
        self.backdrop_damage = None;
        self.prefix_key = None;
        self.prefix_snapshot = None;
        self.scroll_copy = None;
        self.scroll_copy_retry_at = None;
        self.forget_frames();
    }

    /// The ink of `batches`, in the buffers of a replaced snapshot.
    fn snapshot(
        &mut self,
        scene: &Scene,
        batches: &[PrimitiveBatch],
    ) -> Option<scene_cache::Snapshot> {
        let mut snapshot = self.spare.pop().unwrap_or_default();
        if snapshot.fill(scene, batches) {
            Some(snapshot)
        } else {
            self.spare.push(snapshot);
            None
        }
    }

    fn recycle(&mut self, snapshot: Option<scene_cache::Snapshot>) {
        if let Some(snapshot) = snapshot
            && self.spare.len() < 3
        {
            self.spare.push(snapshot);
        }
    }

    /// What the buffers hold and how the last frame was drawn are unknown;
    /// the cached prefix stays valid.
    fn forget_frames(&mut self) {
        self.suffix_damage = None;
        self.suffix_snapshot = None;
        self.last = None;
        self.streak = false;
        self.frames.forget();
    }
}

impl DirectXRenderPipelines {
    pub fn new(device: &ID3D11Device) -> Result<Self> {
        let shadow_pipeline = PipelineState::new(
            device,
            "shadow_pipeline",
            ShaderModule::Shadow,
            4,
            create_blend_state(device)?,
        )?;
        let quad_pipeline = PipelineState::new(
            device,
            "quad_pipeline",
            ShaderModule::Quad,
            64,
            create_blend_state(device)?,
        )?;
        let path_tile_pipeline = PipelineState::new(
            device,
            "path_tile_pipeline",
            ShaderModule::PathTile,
            64,
            create_blend_state(device)?,
        )?;
        let path_curves = StructuredBuffer::new(device, "path_curves", 256)?;
        let path_paints = StructuredBuffer::new(device, "path_paints", 64)?;
        let underline_pipeline = PipelineState::new(
            device,
            "underline_pipeline",
            ShaderModule::Underline,
            4,
            create_blend_state(device)?,
        )?;
        let mono_sprites = PipelineState::new(
            device,
            "monochrome_sprite_pipeline",
            ShaderModule::MonochromeSprite,
            512,
            create_blend_state(device)?,
        )?;
        let subpixel_sprites = PipelineState::new(
            device,
            "subpixel_sprite_pipeline",
            ShaderModule::SubpixelSprite,
            512,
            create_blend_state_for_subpixel_rendering(device)?,
        )?;
        let poly_sprites = PipelineState::new(
            device,
            "polychrome_sprite_pipeline",
            ShaderModule::PolychromeSprite,
            16,
            create_over_blend_state(device, D3D11_BLEND_ONE)?,
        )?;
        let opaque_quad_pipeline = OpaqueQuadPipeline::new(device)?;

        Ok(Self {
            uploaded_revision: None,
            shadow_pipeline,
            quad_pipeline,
            opaque_quad_pipeline,
            path_tile_pipeline,
            path_curves,
            path_paints,
            underline_pipeline,
            mono_sprites,
            subpixel_sprites,
            poly_sprites,
        })
    }
}

impl DirectComposition {
    fn for_window(
        devices: &DirectXRendererDevices,
        hwnd: HWND,
        swap_chain: Option<&IDXGISwapChain1>,
    ) -> Result<Option<Self>> {
        Self::for_window_after(devices, hwnd, swap_chain, None, || {})
    }

    /// As `for_window`, taking a window over from another device.
    /// `before_target` runs once the composition device exists, right before
    /// the window's target is made, and releases the target it replaces.
    /// `previous` is the swap chain that showed the window so far: its frame
    /// covers the window while the compositor first reads `swap_chain`.
    fn for_window_after(
        devices: &DirectXRendererDevices,
        hwnd: HWND,
        swap_chain: Option<&IDXGISwapChain1>,
        previous: Option<&IDXGISwapChain1>,
        before_target: impl FnOnce(),
    ) -> Result<Option<Self>> {
        let Some(dxgi) = &devices.dxgi_device else {
            return Ok(None);
        };
        let mut charts = chart_composition::ChartComposition::new(dxgi, hwnd);
        if swap_chain.is_none() && !charts.enabled() {
            return Ok(None);
        }
        let create = || -> Result<Self> {
            let comp_device = if charts.enabled() {
                unsafe { DCompositionCreateDevice3(dxgi) }.or_else(|error| {
                    if swap_chain.is_none() {
                        return Err(error.into());
                    }
                    charts.disable();
                    get_comp_device(dxgi)
                })?
            } else {
                get_comp_device(dxgi)?
            };
            before_target();
            unsafe {
                let comp_target = comp_device.CreateTargetForHwnd(hwnd, false)?;
                let swap_visual = if let Some(chain) = swap_chain {
                    let visual = comp_device.CreateVisual()?;
                    visual.SetContent(chain)?;
                    if let Some(previous) = previous {
                        // The compositor shows nothing of a swap chain for
                        // the first passes after it enters a tree; that of
                        // the software rasterizer stayed empty for two of
                        // them. The old frame covers the window meanwhile,
                        // with one pixel of the new chain over it (a corner
                        // of the window, the same in both frames) for the
                        // compositor to read the chain.
                        let cover = comp_device.CreateVisual()?;
                        let old = comp_device.CreateVisual()?;
                        old.SetContent(previous)?;
                        let first = comp_device.CreateVisual()?;
                        first.SetContent(chain)?;
                        let pixel = comp_device.CreateRectangleClip()?;
                        pixel.SetLeft2(0.)?;
                        pixel.SetTop2(0.)?;
                        pixel.SetRight2(1.)?;
                        pixel.SetBottom2(1.)?;
                        first.SetClip(&pixel)?;
                        cover.AddVisual(&old, false, None)?;
                        cover.AddVisual(&first, true, &old)?;
                        comp_target.SetRoot(&cover)?;
                        crate::ui_activity::commit(|| comp_device.Commit())?;
                        for _ in 0..TAKEOVER_PASSES {
                            if windows::Win32::Graphics::Dwm::DwmFlush().is_err() {
                                break;
                            }
                        }
                    }
                    comp_target.SetRoot(&visual)?;
                    crate::ui_activity::commit(|| comp_device.Commit())?;
                    Some(visual)
                } else {
                    // A native swap chain already presents into the HWND.
                    // Attach a visual only while a complete chart tree covers it.
                    None
                };
                Ok(Self {
                    comp_device,
                    comp_target,
                    swap_visual,
                    flat: None,
                    overlay: None,
                    overlay_unavailable: false,
                    charts,
                })
            }
        };
        match create() {
            Ok(comp) => Ok(Some(comp)),
            Err(error) if swap_chain.is_none() => {
                log::warn!("Opaque window chart layers unavailable: {error:#}");
                Ok(None)
            }
            Err(error) => Err(error),
        }
    }
}

impl DirectXGlobalElements {
    pub fn new(device: &ID3D11Device) -> Result<Self> {
        let mut replacement_blend = None;
        let mut replace = D3D11_BLEND_DESC::default();
        replace.RenderTarget[0].SrcBlend = D3D11_BLEND_ONE;
        replace.RenderTarget[0].DestBlend = D3D11_BLEND_ZERO;
        replace.RenderTarget[0].BlendOp = D3D11_BLEND_OP_ADD;
        replace.RenderTarget[0].SrcBlendAlpha = D3D11_BLEND_ONE;
        replace.RenderTarget[0].DestBlendAlpha = D3D11_BLEND_ZERO;
        replace.RenderTarget[0].BlendOpAlpha = D3D11_BLEND_OP_ADD;
        replace.RenderTarget[0].RenderTargetWriteMask = D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8;
        unsafe {
            device.CreateBlendState(&replace, Some(&mut replacement_blend))?;
        }
        let global_params_buffer = create_constant_buffer::<GlobalParams>(device)?;
        let batch_params = BatchConstants::new(device)?;

        let sampler = unsafe {
            let desc = D3D11_SAMPLER_DESC {
                Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR,
                AddressU: D3D11_TEXTURE_ADDRESS_WRAP,
                AddressV: D3D11_TEXTURE_ADDRESS_WRAP,
                AddressW: D3D11_TEXTURE_ADDRESS_WRAP,
                MipLODBias: 0.0,
                MaxAnisotropy: 1,
                ComparisonFunc: D3D11_COMPARISON_ALWAYS,
                BorderColor: [0.0; 4],
                MinLOD: 0.0,
                MaxLOD: D3D11_FLOAT32_MAX,
            };
            let mut output = None;
            device.CreateSamplerState(&desc, Some(&mut output))?;
            output
        };

        Ok(Self {
            last_params: None,
            replacement_blend: replacement_blend.context("replacement blend state")?,
            coverage_blend: create_blend_state(device)?,
            global_params_buffer,
            batch_params,
            sampler,
        })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[repr(C)]
struct GlobalParams {
    gamma_ratios: [f32; 4],
    viewport_size: [f32; 2],
    grayscale_enhanced_contrast: f32,
    subpixel_enhanced_contrast: f32,
    is_bgr: u32,
    depth_scale: f32,
    compose_prefix: u32,
    linear_area_filter: u32,
    /// Added to target rows where a coverage image's ink dithers by window
    /// row (the shaders read only `y`; the pair fits the last 16 bytes).
    target_origin: [i32; 2],
    /// `SubpixelBackdrop::packed`.
    subpixel_backdrop: u32,
    _padding: u32,
}

#[derive(Clone, Copy, Debug, Default)]
#[repr(C, align(16))]
struct BatchParams {
    start_index: u32,
    _padding: [u32; 3],
}

const _: () = assert!(std::mem::size_of::<BatchParams>() == 16);

struct StructuredBuffer<T> {
    label: &'static str,
    buffer: ID3D11Buffer,
    capacity: usize,
    view: Option<ID3D11ShaderResourceView>,
    _marker: std::marker::PhantomData<T>,
}

impl<T> StructuredBuffer<T> {
    fn new(device: &ID3D11Device, label: &'static str, capacity: usize) -> Result<Self> {
        let buffer = create_buffer(device, std::mem::size_of::<T>(), capacity)?;
        let view = create_buffer_view(device, &buffer)?;
        Ok(StructuredBuffer {
            label,
            buffer,
            capacity,
            view,
            _marker: std::marker::PhantomData,
        })
    }

    fn write(
        &mut self,
        device: &ID3D11Device,
        device_context: &ID3D11DeviceContext,
        data: &[T],
    ) -> Result<()> {
        self.ensure_capacity(device, data.len())?;
        update_buffer(device_context, &self.buffer, data)
    }

    fn ensure_capacity(&mut self, device: &ID3D11Device, len: usize) -> Result<()> {
        if self.capacity < len {
            let element_size = std::mem::size_of::<T>().max(1);
            let required_size = len.checked_mul(element_size);
            anyhow::ensure!(
                required_size.is_some_and(|size| size <= MAX_INSTANCE_BUFFER_SIZE),
                "{} buffer needs {len} elements of {element_size} bytes, above the maximum of {MAX_INSTANCE_BUFFER_SIZE} bytes",
                self.label
            );
            let new_capacity = len
                .next_power_of_two()
                .min(MAX_INSTANCE_BUFFER_SIZE / element_size);
            log::debug!(
                "Updating {} buffer size from {} to {}",
                self.label,
                self.capacity,
                new_capacity
            );
            let buffer = create_buffer(device, std::mem::size_of::<T>(), new_capacity)?;
            let view = create_buffer_view(device, &buffer)?;
            self.buffer = buffer;
            self.view = view;
            self.capacity = new_capacity;
        }
        Ok(())
    }
}

struct PipelineState<T> {
    initial_size: usize,
    draw_calls: std::cell::Cell<u64>,
    upload_bytes: std::cell::Cell<u64>,
    vertex: ID3D11VertexShader,
    fragment: ID3D11PixelShader,
    instances: StructuredBuffer<T>,
    blend_state: ID3D11BlendState,
    depth_stencil_state: ID3D11DepthStencilState,
}

impl<T> PipelineState<T> {
    fn new(
        device: &ID3D11Device,
        label: &'static str,
        shader_module: ShaderModule,
        buffer_size: usize,
        blend_state: ID3D11BlendState,
    ) -> Result<Self> {
        let vertex = {
            let raw_shader = RawShaderBytes::new(shader_module, ShaderTarget::Vertex)?;
            create_vertex_shader(device, raw_shader.as_bytes())
                .map_err(device_fallback::at(Stage::Pipeline(label)))?
        };
        let fragment = {
            let raw_shader = RawShaderBytes::new(shader_module, ShaderTarget::Fragment)?;
            create_fragment_shader(device, raw_shader.as_bytes())
                .map_err(device_fallback::at(Stage::Pipeline(label)))?
        };

        Ok(PipelineState {
            initial_size: buffer_size,
            draw_calls: Default::default(),
            upload_bytes: Default::default(),
            vertex,
            fragment,
            instances: StructuredBuffer::new(device, label, buffer_size)?,
            blend_state,
            depth_stencil_state: create_depth_stencil_state(device, D3D11_DEPTH_WRITE_MASK_ZERO)?,
        })
    }

    fn update_buffer(
        &mut self,
        device: &ID3D11Device,
        device_context: &ID3D11DeviceContext,
        data: &[T],
    ) -> Result<()> {
        self.instances.write(device, device_context, data)?;
        self.upload_bytes.set(
            self.upload_bytes
                .get()
                .wrapping_add(std::mem::size_of_val(data) as u64),
        );
        Ok(())
    }

    fn draw_range(
        &self,
        device_context: &ID3D11DeviceContext,
        batch_params_buffer: &ID3D11Buffer,
        first_instance: u32,
        instance_count: u32,
    ) -> Result<()> {
        self.ensure_range(first_instance, instance_count)?;
        update_batch_start(device_context, batch_params_buffer, first_instance)?;
        set_pipeline_state(
            device_context,
            slice::from_ref(&self.instances.view),
            D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP,
            &self.vertex,
            &self.fragment,
            &self.blend_state,
            &self.depth_stencil_state,
        );
        unsafe {
            device_context.DrawInstanced(4, instance_count, 0, 0);
            self.draw_calls.set(self.draw_calls.get().wrapping_add(1));
        }
        Ok(())
    }

    fn ensure_range(&self, first_instance: u32, instance_count: u32) -> Result<()> {
        anyhow::ensure!(
            first_instance as usize + instance_count as usize <= self.instances.capacity,
            "DirectX instance range exceeds the {} buffer",
            self.instances.label
        );
        Ok(())
    }
}

/// Draws opaque rectangles ahead of everything else, writing depth so that
/// later passes skip the pixels they cover.
struct OpaqueQuadPipeline {
    vertex: ID3D11VertexShader,
    fragment: ID3D11PixelShader,
    blend_state: ID3D11BlendState,
    depth_stencil_state: ID3D11DepthStencilState,
}

impl OpaqueQuadPipeline {
    fn new(device: &ID3D11Device) -> Result<Self> {
        let vertex = {
            let raw_shader = RawShaderBytes::new(ShaderModule::OpaqueQuad, ShaderTarget::Vertex)?;
            create_vertex_shader(device, raw_shader.as_bytes())?
        };
        let fragment = {
            let raw_shader = RawShaderBytes::new(ShaderModule::OpaqueQuad, ShaderTarget::Fragment)?;
            create_fragment_shader(device, raw_shader.as_bytes())?
        };
        Ok(OpaqueQuadPipeline {
            vertex,
            fragment,
            blend_state: create_opaque_blend_state(device)?,
            depth_stencil_state: create_depth_stencil_state(device, D3D11_DEPTH_WRITE_MASK_ALL)?,
        })
    }

    /// Draws every quad, last first. The vertex shader drops all but opaque
    /// rectangles.
    fn draw(
        &self,
        device_context: &ID3D11DeviceContext,
        quad_pipeline: &PipelineState<Quad>,
        batch_params_buffer: &ID3D11Buffer,
        quad_count: u32,
    ) -> Result<()> {
        if quad_count == 0 {
            return Ok(());
        }
        quad_pipeline.ensure_range(0, quad_count)?;
        // Drawing front to back lets the depth test skip pixels that a later
        // quad already covers.
        update_batch_start(device_context, batch_params_buffer, quad_count - 1)?;
        set_pipeline_state(
            device_context,
            slice::from_ref(&quad_pipeline.instances.view),
            D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP,
            &self.vertex,
            &self.fragment,
            &self.blend_state,
            &self.depth_stencil_state,
        );
        unsafe { device_context.DrawInstanced(4, quad_count, 0, 0) };
        quad_pipeline
            .draw_calls
            .set(quad_pipeline.draw_calls.get().wrapping_add(1));
        Ok(())
    }
}

impl Drop for DirectXRenderer {
    fn drop(&mut self) {
        #[cfg(debug_assertions)]
        if let Some(devices) = &self.devices {
            report_live_objects(&devices.device).ok();
        }
    }
}

#[inline]
fn get_comp_device(dxgi_device: &IDXGIDevice) -> Result<IDCompositionDevice> {
    Ok(unsafe { DCompositionCreateDevice(dxgi_device)? })
}

fn create_swap_chain_for_composition(
    dxgi_factory: &IDXGIFactory6,
    device: &ID3D11Device,
    width: u32,
    height: u32,
) -> Result<IDXGISwapChain1> {
    let desc = DXGI_SWAP_CHAIN_DESC1 {
        Width: width,
        Height: height,
        Format: RENDER_TARGET_FORMAT,
        Stereo: false.into(),
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
        BufferCount: flip_buffer_count(width, height) as u32,
        // Composition SwapChains only support the DXGI_SCALING_STRETCH Scaling.
        Scaling: DXGI_SCALING_STRETCH,
        SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
        AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
        Flags: 0,
    };
    Ok(unsafe { dxgi_factory.CreateSwapChainForComposition(device, &desc, None)? })
}

fn create_swap_chain(
    dxgi_factory: &IDXGIFactory6,
    device: &ID3D11Device,
    hwnd: HWND,
    width: u32,
    height: u32,
) -> Result<IDXGISwapChain1> {
    use windows::Win32::Graphics::Dxgi::DXGI_MWA_NO_ALT_ENTER;

    let desc = DXGI_SWAP_CHAIN_DESC1 {
        Width: width,
        Height: height,
        Format: RENDER_TARGET_FORMAT,
        Stereo: false.into(),
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
        BufferCount: flip_buffer_count(width, height) as u32,
        Scaling: DXGI_SCALING_NONE,
        SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
        AlphaMode: DXGI_ALPHA_MODE_IGNORE,
        Flags: 0,
    };
    let swap_chain =
        unsafe { dxgi_factory.CreateSwapChainForHwnd(device, hwnd, &desc, None, None) }?;
    unsafe { dxgi_factory.MakeWindowAssociation(hwnd, DXGI_MWA_NO_ALT_ENTER) }?;
    Ok(swap_chain)
}

#[inline]
fn create_resources(
    devices: &DirectXRendererDevices,
    swap_chain: &IDXGISwapChain1,
    width: u32,
    height: u32,
) -> Result<(
    ID3D11Texture2D,
    Option<ID3D11RenderTargetView>,
    D3D11_VIEWPORT,
)> {
    let (render_target, render_target_view) =
        create_render_target_and_its_view(swap_chain, &devices.device)?;
    let viewport = D3D11_VIEWPORT {
        TopLeftX: 0.0,
        TopLeftY: 0.0,
        Width: width as f32,
        Height: height as f32,
        MinDepth: 0.0,
        MaxDepth: 1.0,
    };
    Ok((render_target, render_target_view, viewport))
}

#[inline]
fn create_render_target_and_its_view(
    swap_chain: &IDXGISwapChain1,
    device: &ID3D11Device,
) -> Result<(ID3D11Texture2D, Option<ID3D11RenderTargetView>)> {
    let render_target: ID3D11Texture2D = unsafe { swap_chain.GetBuffer(0) }?;
    let mut render_target_view = None;
    unsafe { device.CreateRenderTargetView(&render_target, None, Some(&mut render_target_view))? };
    Ok((render_target, render_target_view))
}

#[inline]
fn create_depth_stencil_texture_and_view(
    device: &ID3D11Device,
    width: u32,
    height: u32,
) -> Result<(ID3D11Texture2D, Option<ID3D11DepthStencilView>)> {
    let texture = unsafe {
        let mut output = None;
        let desc = D3D11_TEXTURE2D_DESC {
            Width: width,
            Height: height,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_D32_FLOAT,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_DEPTH_STENCIL.0 as u32,
            CPUAccessFlags: 0,
            MiscFlags: 0,
        };
        device.CreateTexture2D(&desc, None, Some(&mut output))?;
        output.unwrap()
    };
    let mut view = None;
    unsafe { device.CreateDepthStencilView(&texture, None, Some(&mut view))? };
    Ok((texture, view))
}

#[inline]
fn create_rasterizer_state(device: &ID3D11Device, scissor: bool) -> Result<ID3D11RasterizerState> {
    let desc = D3D11_RASTERIZER_DESC {
        FillMode: D3D11_FILL_SOLID,
        CullMode: D3D11_CULL_NONE,
        FrontCounterClockwise: false.into(),
        DepthBias: 0,
        DepthBiasClamp: 0.0,
        SlopeScaledDepthBias: 0.0,
        DepthClipEnable: true.into(),
        ScissorEnable: scissor.into(),
        MultisampleEnable: true.into(),
        AntialiasedLineEnable: false.into(),
    };
    let rasterizer_state = unsafe {
        let mut state = None;
        device.CreateRasterizerState(&desc, Some(&mut state))?;
        state.unwrap()
    };
    Ok(rasterizer_state)
}

// https://learn.microsoft.com/en-us/windows/win32/api/d3d11/ns-d3d11-d3d11_blend_desc
#[inline]
fn create_blend_state(device: &ID3D11Device) -> Result<ID3D11BlendState> {
    create_over_blend_state(device, D3D11_BLEND_SRC_ALPHA)
}

fn create_over_blend_state(device: &ID3D11Device, source: D3D11_BLEND) -> Result<ID3D11BlendState> {
    let mut desc = D3D11_BLEND_DESC::default();
    desc.RenderTarget[0].BlendEnable = true.into();
    desc.RenderTarget[0].BlendOp = D3D11_BLEND_OP_ADD;
    desc.RenderTarget[0].BlendOpAlpha = D3D11_BLEND_OP_ADD;
    desc.RenderTarget[0].SrcBlend = source;
    desc.RenderTarget[0].SrcBlendAlpha = D3D11_BLEND_ONE;
    desc.RenderTarget[0].DestBlend = D3D11_BLEND_INV_SRC_ALPHA;
    desc.RenderTarget[0].DestBlendAlpha = D3D11_BLEND_INV_SRC_ALPHA;
    desc.RenderTarget[0].RenderTargetWriteMask = D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8;
    unsafe {
        let mut state = None;
        device.CreateBlendState(&desc, Some(&mut state))?;
        Ok(state.unwrap())
    }
}

#[inline]
fn create_opaque_blend_state(device: &ID3D11Device) -> Result<ID3D11BlendState> {
    let mut desc = D3D11_BLEND_DESC::default();
    desc.RenderTarget[0].BlendEnable = false.into();
    desc.RenderTarget[0].BlendOp = D3D11_BLEND_OP_ADD;
    desc.RenderTarget[0].BlendOpAlpha = D3D11_BLEND_OP_ADD;
    desc.RenderTarget[0].SrcBlend = D3D11_BLEND_ONE;
    desc.RenderTarget[0].SrcBlendAlpha = D3D11_BLEND_ONE;
    desc.RenderTarget[0].DestBlend = D3D11_BLEND_ZERO;
    desc.RenderTarget[0].DestBlendAlpha = D3D11_BLEND_ZERO;
    desc.RenderTarget[0].RenderTargetWriteMask = D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8;
    unsafe {
        let mut state = None;
        device.CreateBlendState(&desc, Some(&mut state))?;
        Ok(state.unwrap())
    }
}

#[inline]
fn create_depth_stencil_state(
    device: &ID3D11Device,
    write_mask: D3D11_DEPTH_WRITE_MASK,
) -> Result<ID3D11DepthStencilState> {
    let stencil_op = D3D11_DEPTH_STENCILOP_DESC {
        StencilFailOp: D3D11_STENCIL_OP_KEEP,
        StencilDepthFailOp: D3D11_STENCIL_OP_KEEP,
        StencilPassOp: D3D11_STENCIL_OP_KEEP,
        StencilFunc: D3D11_COMPARISON_ALWAYS,
    };
    let desc = D3D11_DEPTH_STENCIL_DESC {
        DepthEnable: true.into(),
        DepthWriteMask: write_mask,
        DepthFunc: D3D11_COMPARISON_GREATER,
        StencilEnable: false.into(),
        StencilReadMask: D3D11_DEFAULT_STENCIL_READ_MASK as u8,
        StencilWriteMask: D3D11_DEFAULT_STENCIL_WRITE_MASK as u8,
        FrontFace: stencil_op,
        BackFace: stencil_op,
    };
    unsafe {
        let mut state = None;
        device.CreateDepthStencilState(&desc, Some(&mut state))?;
        Ok(state.unwrap())
    }
}

#[inline]
fn create_blend_state_for_subpixel_rendering(device: &ID3D11Device) -> Result<ID3D11BlendState> {
    let mut desc = D3D11_BLEND_DESC::default();
    desc.RenderTarget[0].BlendEnable = true.into();
    desc.RenderTarget[0].BlendOp = D3D11_BLEND_OP_ADD;
    desc.RenderTarget[0].BlendOpAlpha = D3D11_BLEND_OP_ADD;
    desc.RenderTarget[0].SrcBlend = D3D11_BLEND_SRC1_COLOR;
    desc.RenderTarget[0].DestBlend = D3D11_BLEND_INV_SRC1_COLOR;
    // It does not make sense to draw transparent subpixel-rendered text, since it cannot be meaningfully alpha-blended onto anything else.
    desc.RenderTarget[0].SrcBlendAlpha = D3D11_BLEND_ONE;
    desc.RenderTarget[0].DestBlendAlpha = D3D11_BLEND_ZERO;
    desc.RenderTarget[0].RenderTargetWriteMask =
        D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8 & !D3D11_COLOR_WRITE_ENABLE_ALPHA.0 as u8;

    unsafe {
        let mut state = None;
        device.CreateBlendState(&desc, Some(&mut state))?;
        Ok(state.unwrap())
    }
}

#[inline]
fn create_vertex_shader(device: &ID3D11Device, bytes: &[u8]) -> Result<ID3D11VertexShader> {
    unsafe {
        let mut shader = None;
        device.CreateVertexShader(bytes, None, Some(&mut shader))?;
        Ok(shader.unwrap())
    }
}

#[inline]
fn create_fragment_shader(device: &ID3D11Device, bytes: &[u8]) -> Result<ID3D11PixelShader> {
    unsafe {
        let mut shader = None;
        device.CreatePixelShader(bytes, None, Some(&mut shader))?;
        Ok(shader.unwrap())
    }
}

#[inline]
fn create_constant_buffer<T>(device: &ID3D11Device) -> Result<Option<ID3D11Buffer>> {
    const { assert!(std::mem::size_of::<T>() != 0 && std::mem::size_of::<T>().is_multiple_of(16)) };
    let desc = D3D11_BUFFER_DESC {
        ByteWidth: std::mem::size_of::<T>() as u32,
        Usage: D3D11_USAGE_DYNAMIC,
        BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
        CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
        MiscFlags: 0,
        StructureByteStride: 0,
    };
    let mut buffer = None;
    unsafe { device.CreateBuffer(&desc, None, Some(&mut buffer)) }?;
    Ok(buffer)
}

#[inline]
fn create_buffer(
    device: &ID3D11Device,
    element_size: usize,
    buffer_size: usize,
) -> Result<ID3D11Buffer> {
    let byte_width = element_size
        .checked_mul(buffer_size)
        .and_then(|size| u32::try_from(size).ok())
        .context("structured buffer size overflows u32")?;
    let desc = D3D11_BUFFER_DESC {
        ByteWidth: byte_width,
        Usage: D3D11_USAGE_DYNAMIC,
        BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
        CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
        MiscFlags: D3D11_RESOURCE_MISC_BUFFER_STRUCTURED.0 as u32,
        StructureByteStride: u32::try_from(element_size)
            .context("structured buffer stride overflows u32")?,
    };
    let mut buffer = None;
    unsafe { device.CreateBuffer(&desc, None, Some(&mut buffer)) }?;
    Ok(buffer.unwrap())
}

#[inline]
fn create_buffer_view(
    device: &ID3D11Device,
    buffer: &ID3D11Buffer,
) -> Result<Option<ID3D11ShaderResourceView>> {
    let mut view = None;
    unsafe { device.CreateShaderResourceView(buffer, None, Some(&mut view)) }?;
    Ok(view)
}

#[inline]
fn update_buffer<T>(
    device_context: &ID3D11DeviceContext,
    buffer: &ID3D11Buffer,
    data: &[T],
) -> Result<()> {
    unsafe {
        let mut dest = std::mem::zeroed();
        device_context.Map(buffer, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut dest))?;
        std::ptr::copy_nonoverlapping(data.as_ptr(), dest.pData as _, data.len());
        device_context.Unmap(buffer, 0);
    }
    Ok(())
}

#[inline]
fn update_batch_start(
    device_context: &ID3D11DeviceContext,
    buffer: &ID3D11Buffer,
    first_instance: u32,
) -> Result<()> {
    update_buffer(
        device_context,
        buffer,
        &[BatchParams {
            start_index: first_instance,
            _padding: [0; 3],
        }],
    )
}

#[inline]
fn set_pipeline_state(
    device_context: &ID3D11DeviceContext,
    buffer_view: &[Option<ID3D11ShaderResourceView>],
    topology: D3D_PRIMITIVE_TOPOLOGY,
    vertex_shader: &ID3D11VertexShader,
    fragment_shader: &ID3D11PixelShader,
    blend_state: &ID3D11BlendState,
    depth_stencil_state: &ID3D11DepthStencilState,
) {
    unsafe {
        device_context.VSSetShaderResources(1, Some(buffer_view));
        device_context.PSSetShaderResources(1, Some(buffer_view));
        device_context.IASetPrimitiveTopology(topology);
        device_context.VSSetShader(vertex_shader, None);
        device_context.PSSetShader(fragment_shader, None);
        device_context.OMSetBlendState(blend_state, None, 0xFFFFFFFF);
        device_context.OMSetDepthStencilState(depth_stencil_state, 0);
    }
}

#[cfg(debug_assertions)]
fn report_live_objects(device: &ID3D11Device) -> Result<()> {
    let debug_device: ID3D11Debug = device.cast()?;
    unsafe {
        debug_device.ReportLiveDeviceObjects(D3D11_RLDO_DETAIL)?;
    }
    Ok(())
}

pub(crate) mod shader_resources {
    use anyhow::Result;

    #[cfg(debug_assertions)]
    use windows::{
        Win32::Graphics::Direct3D::{
            Fxc::{D3DCOMPILE_DEBUG, D3DCOMPILE_SKIP_OPTIMIZATION, D3DCompileFromFile},
            ID3DBlob,
        },
        core::{HSTRING, PCSTR},
    };

    #[derive(Copy, Clone, Debug, Eq, PartialEq)]
    pub(crate) enum ShaderModule {
        Quad,
        OpaqueQuad,
        Shadow,
        Underline,
        PathTile,
        MonochromeSprite,
        SubpixelSprite,
        PolychromeSprite,
        ChartFilter,
        ChartBackdrop,
        SubpixelBackdrop,
    }

    #[derive(Copy, Clone, Debug, Eq, PartialEq)]
    pub(crate) enum ShaderTarget {
        Vertex,
        Fragment,
    }

    pub(crate) struct RawShaderBytes<'t> {
        inner: &'t [u8],

        #[cfg(debug_assertions)]
        _blob: ID3DBlob,
    }

    impl<'t> RawShaderBytes<'t> {
        pub(crate) fn new(module: ShaderModule, target: ShaderTarget) -> Result<Self> {
            #[cfg(not(debug_assertions))]
            {
                Ok(Self::from_bytes(module, target))
            }
            #[cfg(debug_assertions)]
            {
                let blob = super::shader_cache::blob(module, target)?;
                let inner = unsafe {
                    std::slice::from_raw_parts(
                        blob.GetBufferPointer() as *const u8,
                        blob.GetBufferSize(),
                    )
                };
                Ok(Self { inner, _blob: blob })
            }
        }

        pub(crate) fn as_bytes(&'t self) -> &'t [u8] {
            self.inner
        }

        #[cfg(not(debug_assertions))]
        fn from_bytes(module: ShaderModule, target: ShaderTarget) -> Self {
            let bytes = match module {
                ShaderModule::Quad => match target {
                    ShaderTarget::Vertex => QUAD_VERTEX_BYTES,
                    ShaderTarget::Fragment => QUAD_FRAGMENT_BYTES,
                },
                ShaderModule::OpaqueQuad => match target {
                    ShaderTarget::Vertex => OPAQUE_QUAD_VERTEX_BYTES,
                    ShaderTarget::Fragment => OPAQUE_QUAD_FRAGMENT_BYTES,
                },
                ShaderModule::Shadow => match target {
                    ShaderTarget::Vertex => SHADOW_VERTEX_BYTES,
                    ShaderTarget::Fragment => SHADOW_FRAGMENT_BYTES,
                },
                ShaderModule::Underline => match target {
                    ShaderTarget::Vertex => UNDERLINE_VERTEX_BYTES,
                    ShaderTarget::Fragment => UNDERLINE_FRAGMENT_BYTES,
                },
                ShaderModule::PathTile => match target {
                    ShaderTarget::Vertex => PATH_TILE_VERTEX_BYTES,
                    ShaderTarget::Fragment => PATH_TILE_FRAGMENT_BYTES,
                },
                ShaderModule::MonochromeSprite => match target {
                    ShaderTarget::Vertex => MONOCHROME_SPRITE_VERTEX_BYTES,
                    ShaderTarget::Fragment => MONOCHROME_SPRITE_FRAGMENT_BYTES,
                },
                ShaderModule::SubpixelSprite => match target {
                    ShaderTarget::Vertex => SUBPIXEL_SPRITE_VERTEX_BYTES,
                    ShaderTarget::Fragment => SUBPIXEL_SPRITE_FRAGMENT_BYTES,
                },
                ShaderModule::ChartFilter => match target {
                    ShaderTarget::Vertex => CHART_FILTER_VERTEX_BYTES,
                    ShaderTarget::Fragment => CHART_FILTER_FRAGMENT_BYTES,
                },
                ShaderModule::ChartBackdrop => match target {
                    ShaderTarget::Vertex => CHART_BACKDROP_VERTEX_BYTES,
                    ShaderTarget::Fragment => CHART_BACKDROP_FRAGMENT_BYTES,
                },
                ShaderModule::SubpixelBackdrop => match target {
                    ShaderTarget::Vertex => SUBPIXEL_BACKDROP_VERTEX_BYTES,
                    ShaderTarget::Fragment => SUBPIXEL_BACKDROP_FRAGMENT_BYTES,
                },
                ShaderModule::PolychromeSprite => match target {
                    ShaderTarget::Vertex => POLYCHROME_SPRITE_VERTEX_BYTES,
                    ShaderTarget::Fragment => POLYCHROME_SPRITE_FRAGMENT_BYTES,
                },
            };
            Self { inner: bytes }
        }
    }

    #[cfg(debug_assertions)]
    pub(super) fn build_shader_blob(entry: ShaderModule, target: ShaderTarget) -> Result<ID3DBlob> {
        unsafe {
            use windows::Win32::Graphics::{
                Direct3D::ID3DInclude, Hlsl::D3D_COMPILE_STANDARD_FILE_INCLUDE,
            };

            let entry = format!(
                "{}_{}\0",
                entry.as_str(),
                match target {
                    ShaderTarget::Vertex => "vertex",
                    ShaderTarget::Fragment => "fragment",
                }
            );
            let target = match target {
                ShaderTarget::Vertex => "vs_4_1\0",
                ShaderTarget::Fragment => "ps_4_1\0",
            };

            let mut compile_blob = None;
            let mut error_blob = None;
            let shader_path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("src/shaders.hlsl")
                .canonicalize()?;

            let entry_point = PCSTR::from_raw(entry.as_ptr());
            let target_cstr = PCSTR::from_raw(target.as_ptr());

            // really dirty trick because winapi bindings are unhappy otherwise
            let include_handler = &std::mem::transmute::<usize, ID3DInclude>(
                D3D_COMPILE_STANDARD_FILE_INCLUDE as usize,
            );

            let ret = D3DCompileFromFile(
                &HSTRING::from(shader_path.to_str().unwrap()),
                None,
                include_handler,
                entry_point,
                target_cstr,
                D3DCOMPILE_DEBUG | D3DCOMPILE_SKIP_OPTIMIZATION,
                0,
                &mut compile_blob,
                Some(&mut error_blob),
            );
            if ret.is_err() {
                let Some(error_blob) = error_blob else {
                    return Err(anyhow::anyhow!("{ret:?}"));
                };

                let error_string =
                    std::ffi::CStr::from_ptr(error_blob.GetBufferPointer() as *const i8)
                        .to_string_lossy();
                log::error!("Shader compile error: {}", error_string);
                return Err(anyhow::anyhow!("Compile error: {}", error_string));
            }
            Ok(compile_blob.unwrap())
        }
    }

    #[cfg(not(debug_assertions))]
    include!(concat!(env!("OUT_DIR"), "/shaders_bytes.rs"));

    #[cfg(debug_assertions)]
    impl ShaderModule {
        pub fn as_str(self) -> &'static str {
            match self {
                ShaderModule::Quad => "quad",
                ShaderModule::OpaqueQuad => "opaque_quad",
                ShaderModule::Shadow => "shadow",
                ShaderModule::Underline => "underline",
                ShaderModule::PathTile => "path_tile",
                ShaderModule::MonochromeSprite => "monochrome_sprite",
                ShaderModule::SubpixelSprite => "subpixel_sprite",
                ShaderModule::PolychromeSprite => "polychrome_sprite",
                ShaderModule::ChartFilter => "chart_filter",
                ShaderModule::ChartBackdrop => "chart_backdrop",
                ShaderModule::SubpixelBackdrop => "subpixel_backdrop",
            }
        }
    }
}
