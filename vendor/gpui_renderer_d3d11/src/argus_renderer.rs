//! Windows retained presentation, buffer reuse and scoped depth rendering.
use super::*;
use crate::compositor_clock::{compositor_running, frames_reach_compositor};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::UI::WindowsAndMessaging::{IsIconic, IsWindowVisible};

/// Whether the window's contents can reach the screen: shown, not minimized,
/// not cloaked by DWM, and with a compositor to show them. The platform's
/// `is_window_presentable`, which lives in the other crate, asks the same and
/// also whether anybody can see the desktop.
fn is_window_presentable(hwnd: HWND) -> bool {
    let mut cloaked = 0u32;
    let cloaked = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            (&raw mut cloaked).cast(),
            std::mem::size_of::<u32>() as u32,
        )
    }
    .is_ok_and(|()| cloaked != 0);
    let shown =
        unsafe { IsWindowVisible(hwnd).as_bool() && !IsIconic(hwnd).as_bool() && !cloaked };
    shown && frames_reach_compositor(hwnd, compositor_running())
}

/// The longest a frame that puts the swap chain on screen again waits for the
/// GPU to draw it (`wait_for_presented_frame`): a frame takes a millisecond or
/// two; a device that stops responding is left to the device-lost path.
const PRESENTED_FRAME_WAIT_MS: u32 = 50;

/// `ARGUS_GPUI_FULL_PRESENT` flips every frame without dirty rectangles, so
/// the compositor takes the whole buffer each time. A diagnostic: it tells
/// whether a stale region on screen comes from how a driver or DWM applies
/// partial presents. Frames are still drawn only where they changed.
fn full_present_requested() -> bool {
    static FULL: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *FULL.get_or_init(|| std::env::var_os("ARGUS_GPUI_FULL_PRESENT").is_some())
}

/// A full-window depth pass pays for itself only if later opaque rectangles
/// can hide substantial work. The first background cannot cover earlier
/// quads. Bound the potential savings by the clipped area of the rest,
/// counting even overlapping rectangles in full. Keep the prepass for
/// paths when an opaque rectangle could cover their more expensive ink.
pub(super) fn use_full_depth(scene: &Scene, width: u32, height: u32) -> bool {
    let paths = !scene.paths.is_empty();
    let threshold = width as f32 * height as f32 * 0.5;
    let mut remaining = threshold;
    for (index, quad) in scene.quads.iter().enumerate().skip(usize::from(!paths)) {
        if !quad
            .background
            .as_solid()
            .is_some_and(|color| color.a >= 1.)
            || quad.corner_radii != Corners::default()
            || quad.border_widths != Edges::default()
        {
            continue;
        }
        let clip = quad.bounds.intersect(&quad.content_mask.bounds);
        if clip.is_empty() {
            continue;
        }
        let area = clip.size.width.0 * clip.size.height.0;
        // A large card can be the first paint in its part of a transparent
        // window, even after the toolbar. Check only rectangles big enough
        // to trigger a depth allocation on their own. Two larger than half
        // the window necessarily overlap.
        if !paths
            && area >= threshold
            && !scene.quads[..index].iter().any(|earlier| {
                !earlier
                    .bounds
                    .intersect(&earlier.content_mask.bounds)
                    .intersect(&clip)
                    .is_empty()
            })
        {
            continue;
        }
        remaining -= area;
        if paths || remaining <= 0. {
            return true;
        }
    }
    false
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PresentOutcome {
    Presented,
    Busy,
}

pub fn is_device_lost_error(error: &anyhow::Error) -> bool {
    error.chain().any(|cause| {
        cause.downcast_ref::<windows::core::Error>().is_some_and(|err| {
            matches!(
                err.code(),
                DXGI_ERROR_DEVICE_REMOVED
                    | DXGI_ERROR_DEVICE_RESET
                    | DXGI_ERROR_DEVICE_HUNG
                    | DXGI_ERROR_DRIVER_INTERNAL_ERROR
            )
        })
    })
}

impl D3D11Renderer {
    pub fn prepare_popup_atlas(&self) {
        self.atlas.prepare_popup();
    }

    pub(super) fn uses_software_device(&self) -> bool {
        self.request == gpui::WindowsGraphicsRequest::Software
            || self
                .direct_composition
                .as_ref()
                .is_some_and(|c| c.charts.is_software())
    }

    pub fn is_device_lost(&self) -> bool {
        self.recovery_required
            || self
                .devices
                .as_ref()
                .is_some_and(|devices| unsafe { devices.device.GetDeviceRemovedReason() }.is_err())
    }
    pub(super) fn pre_draw(&mut self, clear_color: &[f32; 4], base: Base<'_>) -> Result<()> {
        let resources = self.resources.as_ref().expect("resources missing");
        let device_context = &self
            .devices
            .as_ref()
            .expect("devices missing")
            .device_context;
        let FontRenderingParams {
            gamma_ratios,
            grayscale_enhanced_contrast,
            subpixel_enhanced_contrast,
            is_bgr,
        } = self.font_rendering_params;
        let params = GlobalParams {
            gamma_ratios,
            viewport_size: [resources.viewport.Width, resources.viewport.Height],
            grayscale_enhanced_contrast,
            subpixel_enhanced_contrast,
            is_bgr: is_bgr as u32,
            compose_prefix: resources.compose_prefix as u32,
            _register_padding: 0,
            depth_scale: 0.,
            target_origin: resources.target_origin,
            subpixel_backdrop: self.subpixel_backdrop.packed(),
            _padding: 0,
        };
        if self.globals.last_params != Some(params) {
            update_buffer(
                device_context,
                self.globals.global_params_buffer.as_ref().unwrap(),
                &[params],
            )?;
            self.globals.last_params = Some(params);
        }
        unsafe {
            if let Base::Restore(regions) = base {
                let target = resources
                    .render_target
                    .as_ref()
                    .context("render target missing")?;
                let prefix = resources.prefix.as_ref().context("scene prefix missing")?;
                if let Damage::Rects(rects) = regions {
                    for rect in rects {
                        let region = D3D11_BOX {
                            left: rect.left as u32,
                            top: rect.top as u32,
                            front: 0,
                            right: rect.right as u32,
                            bottom: rect.bottom as u32,
                            back: 1,
                        };
                        device_context.CopySubresourceRegion(
                            target,
                            0,
                            region.left,
                            region.top,
                            0,
                            prefix,
                            0,
                            Some(&region),
                        );
                        self.work.copies += 1;
                        self.work.copy_pixels += u64::from(region.right - region.left)
                            * u64::from(region.bottom - region.top);
                    }
                } else {
                    device_context.CopyResource(target, prefix);
                    self.work.copies += 1;
                    self.work.copy_pixels += u64::from(self.width) * u64::from(self.height);
                }
            } else if let Base::Clear = base {
                self.work.clears += 1;
                device_context.ClearRenderTargetView(
                    resources
                        .render_target_view
                        .as_ref()
                        .context("missing render target view")?,
                    clear_color,
                );
            }
            device_context
                .OMSetRenderTargets(Some(slice::from_ref(&resources.render_target_view)), None);
            device_context.RSSetViewports(Some(slice::from_ref(&resources.viewport)));
            device_context
                .VSSetConstantBuffers(0, Some(slice::from_ref(&self.globals.global_params_buffer)));
            device_context
                .VSSetConstantBuffers(1, Some(slice::from_ref(&self.globals.batch_params.legacy)));
            device_context
                .PSSetConstantBuffers(0, Some(slice::from_ref(&self.globals.global_params_buffer)));
            let prefix = if resources.compose_prefix {
                resources.prefix_view.clone()
            } else {
                None
            };
            device_context.PSSetShaderResources(2, Some(slice::from_ref(&prefix)));
        }
        Ok(())
    }

    /// The last drawn frame reached the screen other than through a flip.
    pub(super) fn note_presented(&mut self) {
        if let Some(r) = &mut self.resources {
            r.frames.presented();
        }
    }

    /// Waits until the GPU has drawn the frame just presented, for at most
    /// [`PRESENTED_FRAME_WAIT_MS`], and returns how long that took. DWM shows
    /// a flip once its frame is drawn but applies a commit at its next
    /// composition. A commit that puts the swap chain on screen again while
    /// the new frame is still being drawn would show the chain's previous
    /// frame for a refresh: after a chart tree, an overlay or another device
    /// showed the window, one from seconds before, with rows, values or a
    /// pane that have since changed. Frames through the compositor's bitmap
    /// (`ARGUS_GPUI_COMPOSED_PRESENT`) reach it with the commit itself.
    pub(super) fn wait_for_presented_frame(&self) -> Option<std::time::Duration> {
        use windows::Win32::System::Threading::{CreateEventW, ResetEvent, WaitForSingleObject};
        thread_local! {
            // Auto-reset, and reset again before each use: a wait that timed
            // out may be signalled later.
            static DRAWN: Option<windows::Win32::Foundation::HANDLE> =
                unsafe { CreateEventW(None, false, false, None) }.ok();
        }
        if self.composed_present() {
            return None;
        }
        let device = self.devices.as_ref()?.device.cast::<IDXGIDevice2>().ok()?;
        let event = DRAWN.with(|event| *event)?;
        let started = std::time::Instant::now();
        unsafe {
            ResetEvent(event).ok()?;
            // Flushes, then signals once everything submitted so far is drawn.
            device.EnqueueSetEvent(event).ok()?;
            WaitForSingleObject(event, PRESENTED_FRAME_WAIT_MS);
        }
        Some(started.elapsed())
    }

    #[inline]
    pub(super) fn present(&mut self, animation: bool) -> Result<PresentOutcome> {
        crate::frame_trace::record(3, 0);
        if self.composed_present() {
            match self.present_composed() {
                Ok(()) => {
                    crate::frame_trace::record(4, 1);
                    return Ok(PresentOutcome::Presented);
                }
                Err(error) if !composed_present_requested() && !is_device_lost_error(&error) => {
                    self.restore_flip_chain()?;
                }
                Err(error) => {
                    crate::frame_trace::record(4, 0);
                    return Err(error).context("Presenting through the compositor failed");
                }
            }
        }
        self.sample_before_flip();
        let present_parameters = |r: &DirectXResources| {
            r.present_dirty
                .as_ref()
                .filter(|_| !full_present_requested() && r.frames.reports_dirty_rects())
                .map(|rects| DXGI_PRESENT_PARAMETERS {
                    DirtyRectsCount: rects.len() as u32,
                    pDirtyRects: rects.as_ptr() as *mut RECT,
                    ..Default::default()
                })
                .unwrap_or_default()
        };
        let resources = self.resources.as_ref().expect("resources missing");
        let animation = animation
            && resources.do_not_wait_supported
            && self
                .direct_composition
                .as_ref()
                .is_some_and(|c| c.swap_visual.is_some());
        // DWM may coalesce queued flips at interval zero. Supply every pixel
        // of the latest frame and refresh its older buffers on subsequent flips.
        let catch_up = resources.frames.catch_up(animation);
        let parameters = if catch_up {
            DXGI_PRESENT_PARAMETERS::default()
        } else {
            present_parameters(resources)
        };
        let (flags, used_do_not_wait) = if resources.do_not_wait_supported {
            (DXGI_PRESENT_DO_NOT_WAIT, true)
        } else {
            (DXGI_PRESENT(0), false)
        };
        let presenting = crate::ui_activity::enter(crate::ui_activity::Stage::Present);
        if catch_up {
            crate::frame_trace::record(31, 0);
        }
        let mut result = unsafe {
            resources
                .swap_chain
                .Present1(u32::from(!catch_up), flags, &parameters)
        };
        crate::memory_stats::present(result);
        if catch_up && result == DXGI_ERROR_INVALID_CALL {
            result = unsafe { resources.swap_chain.Present1(1, flags, &parameters) };
            crate::memory_stats::present(result);
        }
        if result == DXGI_ERROR_INVALID_CALL && used_do_not_wait {
            if let Some(r) = self.resources.as_mut() {
                r.do_not_wait_supported = false;
            }
            let resources = self.resources.as_ref().expect("resources missing");
            let retry_parameters = present_parameters(resources);
            result = unsafe {
                resources
                    .swap_chain
                    .Present1(1, DXGI_PRESENT(0), &retry_parameters)
            };
            crate::memory_stats::present(result);
        }
        drop(presenting);
        self.check_flip_result(result);
        if result == DXGI_ERROR_WAS_STILL_DRAWING {
            if let Some(r) = &mut self.resources {
                r.frames.deferred(animation);
            }
            // DXGI did not flip or rotate the back buffer, so `r.frames`
            // remains valid: buffer 0 still holds the drawn frame and
            // `unpresented` keeps the dirty rects for the next vblank.
            crate::frame_trace::record(4, 0);
            log::trace!("Swap chain still busy; deferring present to next vblank");
            return Ok(PresentOutcome::Busy);
        }
        crate::frame_trace::record(4, u64::from(result.is_ok()));
        if let Some(r) = self.resources.as_mut() {
            // Any other status (an occluded window, say) leaves it open
            // whether the buffers turned.
            if result == S_OK {
                r.frames.flipped();
                r.frames.presented();
                if r.flip_check.needs_restore() {
                    r.frames.forget();
                }
                if catch_up {
                    r.frames.showing_again();
                }
            } else {
                r.frames.forget();
            }
        }
        result
            .ok()
            .context("Presenting swap chain failed")
            .map(|()| PresentOutcome::Presented)
    }

    pub fn handle_device_lost(&mut self, directx_devices: &DirectXDevices) -> Result<()> {
        let visible = is_window_presentable(self.hwnd);
        self.handle_device_lost_for_visibility(directx_devices, visible)
    }

    pub(super) fn handle_device_lost_for_visibility(
        &mut self,
        directx_devices: &DirectXDevices,
        visible_unminimized: bool,
    ) -> Result<()> {
        try_to_recover_from_device_lost(|| {
            self.handle_device_lost_impl(directx_devices, visible_unminimized)
                .context("D3D11Renderer handling device lost")
        })
    }

    pub(super) fn handle_device_lost_impl(
        &mut self,
        directx_devices: &DirectXDevices,
        visible_unminimized: bool,
    ) -> Result<()> {
        // Keep `draw()` guarded while tearing down old resources so a mid-recovery
        // failure can never leave `skip_draws == false` with `resources == None`.
        self.skip_draws = true;
        self.restore_root_pending = false;
        self.recovery_required = false;
        let mut disable_direct_composition = self.disable_direct_composition;
        let mut hwnd_swap_chain = disable_direct_composition || windows_opaque_window_requested();
        // A requested change of renderer leaves a working device behind. Its
        // last frame stays on screen until the new device has presented one;
        // the window would otherwise show nothing while the pipelines are
        // built and the whole scene is drawn again. A window takes one flip
        // chain of its own and its frame callback stops while it is hidden or
        // minimized, so only a composed, visible window keeps the old frame.
        let keep_showing = directx_devices.request != self.request
            && !hwnd_swap_chain
            && (self.direct_composition.is_some() || self.retired.is_some())
            && self
                .devices
                .as_ref()
                .is_some_and(|devices| unsafe { devices.device.GetDeviceRemovedReason() }.is_ok())
            && visible_unminimized;

        unsafe {
            #[cfg(debug_assertions)]
            if let Some(devices) = &self.devices {
                report_live_objects(&devices.device)
                    .context("Failed to report live objects after device lost")
                    .log_err();
            }

            let mut old = Retired(None, self.resources.take(), None);
            if !keep_showing {
                old.1 = None;
            } else if let Some(r) = &mut old.1 {
                // Only `swap_chain` needs to survive until the new device presents;
                // drop cached full-window textures and snapshots immediately to cut
                // peak memory during hardware <-> WARP switches.
                r.render_target = None;
                r.render_target_view = None;
                r.prefix_view = None;
                r.prefix = None;
                r.depth_stencil_view = None;
                r.spare = Vec::new();
                r.scroll_scratch = Default::default();
                r.forget();
            }
            if let Some(devices) = &self.devices {
                devices.device_context.OMSetRenderTargets(None, None);
                devices.device_context.ClearState();
                devices.device_context.Flush();
                #[cfg(debug_assertions)]
                if !keep_showing {
                    report_live_objects(&devices.device)
                        .context("Failed to report live objects after device lost")
                        .log_err();
                }
            }

            old.0 = self.direct_composition.take();
            if keep_showing && let Some(comp) = &mut old.0 {
                comp.flat = None;
                comp.charts.release_transient();
            }
            old.2 = self.devices.take();
            if !keep_showing {
                // With what an unfinished change still kept on screen.
                self.retired = None;
            } else if self.retired.is_none() {
                self.retired = Some(old);
            }
            self.swapchain_bind_pending = keep_showing;
            // Otherwise an earlier change still waits for its first frame:
            // what it replaced stays on screen, what it made is released.
        }

        let mut devices = DirectXRendererDevices::new(directx_devices, disable_direct_composition)
            .context("Recreating DirectX devices")?;
        let mut resources = match DirectXResources::new(
            &devices,
            self.width,
            self.height,
            self.hwnd,
            hwnd_swap_chain,
        ) {
            Ok(resources) => resources,
            Err(error)
                if !hwnd_swap_chain
                    && device_fallback::is_swap_chain_stage(&error)
                    && !is_device_lost_error(&error)
                    && unsafe { devices.device.GetDeviceRemovedReason() }.is_ok() =>
            {
                if device_fallback::log_renderer_failure(
                    "device recovery swap chain fallback",
                    &error,
                    directx_devices,
                ) {
                    log::warn!(
                        target: "argus::graphics",
                        "Falling back to HWND swap chain during device recovery"
                    );
                }
                disable_direct_composition = true;
                hwnd_swap_chain = true;
                self.retired = None;
                self.swapchain_bind_pending = false;
                devices = DirectXRendererDevices::new(directx_devices, true)
                    .context("Recreating DirectX devices")?;
                DirectXResources::new(&devices, self.width, self.height, self.hwnd, true)
                    .context("Creating DirectX resources")?
            }
            Err(error) => return Err(error).context("Creating DirectX resources"),
        };
        let globals = DirectXGlobalElements::new(&devices.device)
            .context("Creating DirectXGlobalElements")?;
        let pipelines = DirectXRenderPipelines::new(&devices.device)
            .context("Creating DirectXRenderPipelines")?;

        // While the old frame is shown, the window's target is still that of
        // the old device: this one is bound after its first present.
        let direct_composition = if self.swapchain_bind_pending {
            None
        } else {
            match DirectComposition::for_window(
                &devices,
                self.hwnd,
                (!hwnd_swap_chain).then_some(&resources.swap_chain),
            ) {
                Ok(comp) => comp,
                Err(error)
                    if !hwnd_swap_chain
                        && !is_device_lost_error(&error)
                        && unsafe { devices.device.GetDeviceRemovedReason() }.is_ok() =>
                {
                    let wrapped = device_fallback::at(Stage::Composition)(error);
                    if device_fallback::log_renderer_failure(
                        "device recovery composition fallback",
                        &wrapped,
                        directx_devices,
                    ) {
                        log::warn!(
                            target: "argus::graphics",
                            "Falling back to HWND swap chain during device recovery"
                        );
                    }
                    disable_direct_composition = true;
                    self.retired = None;
                    self.swapchain_bind_pending = false;
                    devices = DirectXRendererDevices::new(directx_devices, true)
                        .context("Recreating DirectX devices")?;
                    resources = DirectXResources::new(
                        &devices,
                        self.width,
                        self.height,
                        self.hwnd,
                        true,
                    )
                    .context("Creating DirectX resources")?;
                    None
                }
                Err(error) => return Err(error),
            }
        };
        let chart_layers = match &direct_composition {
            Some(composition) => composition.charts.enabled(),
            // As the composition bound later will find.
            None if self.swapchain_bind_pending => {
                devices.dxgi_device.as_ref().is_some_and(|dxgi| {
                    chart_composition::ChartComposition::new(dxgi, self.hwnd).enabled()
                })
            }
            None => false,
        };

        self.atlas
            .handle_device_lost(&devices.device, &devices.device_context, chart_layers);
        self.fresh.clear();
        self.gpu_timing = crate::gpu_timing::GpuTimings::from_environment(
            &devices.device,
            &devices.device_context,
            "render",
        );
        self.last_atlas_stats = (0, 0);

        unsafe {
            devices
                .device_context
                .OMSetRenderTargets(Some(slice::from_ref(&resources.render_target_view)), None);
        }
        self.devices = Some(devices);
        self.resources = Some(resources);
        self.globals = globals;
        self.pipelines = pipelines;
        self.subpixel_backdrop.release_device();
        self.direct_composition = direct_composition;
        self.disable_direct_composition = disable_direct_composition;
        self.request = directx_devices.request;
        self.skip_draws = true;
        Ok(())
    }

    /// Shows the window from the new device once its swap chain has been
    /// presented to, and releases what showed it until then. The old target
    /// goes right before the new one is made, since a window has one of a
    /// kind. A failure leaves the change unfinished for the next frame.
    pub(super) fn finish_device_change(&mut self) -> Result<()> {
        if !self.swapchain_bind_pending {
            return Ok(());
        }
        // Only the target goes between the two: releasing a swap chain and
        // its device takes long enough for the compositor to show the window
        // without either. Hiding beforehand may already have dropped `retired`.
        let Retired(old_composition, old_resources, old_devices) =
            self.retired.take().unwrap_or_default();
        let devices = self.devices.as_ref().context("devices missing")?;
        let resources = self.resources.as_ref().context("resources missing")?;
        let bound = DirectComposition::for_window_after(
            devices,
            self.hwnd,
            Some(&resources.swap_chain),
            old_resources.as_ref().map(|old| &old.swap_chain),
            move || drop(old_composition),
        )
        .or_else(|error| {
            // The old frame could not cover the takeover (its device may be
            // gone by now). The old target is released either way: bind the
            // new chain alone rather than leave the window without one.
            log::warn!("Taking the window over from the old device: {error:#}");
            DirectComposition::for_window(devices, self.hwnd, Some(&resources.swap_chain))
        })
        .context("Binding the window to the new device");
        drop(old_resources);
        drop(old_devices);
        match bound {
            Ok(comp) => {
                self.direct_composition = comp;
                self.swapchain_bind_pending = false;
                if let Some(r) = self.resources.as_mut() {
                    r.frames.showing_again();
                }
                Ok(())
            }
            Err(error) => {
                if !is_device_lost_error(&error)
                    && self.devices.as_ref().is_some_and(|d| {
                        unsafe { d.device.GetDeviceRemovedReason() }.is_ok()
                    })
                {
                    log::warn!(
                        target: "argus::graphics",
                        "DirectComposition takeover failed on healthy device; switching to HWND swap chain"
                    );
                    self.disable_direct_composition = true;
                    self.swapchain_bind_pending = false;
                    self.recovery_required = true;
                }
                Err(error)
            }
        }
    }

    pub fn draw(
        &mut self,
        scene: &Scene,
        background_appearance: WindowBackgroundAppearance,
    ) -> Result<PresentOutcome> {
        crate::frame_trace::record(6, u64::from(scene.animated_order.is_some()));
        let software = self.uses_software_device();
        let has_wide_charts = !software
            && (scene.animated_order.is_some()
                || scene.polychrome_sprites.iter().any(|s| {
                    s.pad == PolychromeSprite::IN_SCENE_AREA_FILTER
                        || s.bounds.size.width.0 > 1024.
                        || s.bounds.size.height.0 > 1024.
                }));
        self.atlas.finish_page_updates(has_wide_charts);
        if self.skip_draws {
            // skip drawing this frame, we just recovered from a device lost event
            // and so likely do not have the textures anymore that are required for drawing
            return Ok(PresentOutcome::Presented);
        }
        // Kept until a frame is rendered: chart frames that only move
        // compositor visuals compare with the last rendered frame as well.
        self.fresh.extend(self.atlas.take_fresh_tiles());
        self.chart_motion.observe(scene, software);
        if let Some(order) = scene.composition_overlay
            && scene
                .overlay_fade
                .is_none_or(|(fade, _)| !fade.duration.is_zero())
            && self.supports_composition_overlay()
        {
            match self.present_composition_overlay(scene, order) {
                Ok(()) => return Ok(PresentOutcome::Presented),
                Err(error) => {
                    log::warn!("Presenting composition overlay: {error:#}");
                    self.direct_composition
                        .as_mut()
                        .unwrap()
                        .overlay_unavailable = true;
                    if let Some(resources) = &mut self.resources {
                        resources.forget();
                    }
                    // The scene includes the ordinary fill at this frame's
                    // opacity, even if the failed overlay was already at rest.
                }
            }
        }
        // A fixed dim can already be visible on the flat window when a
        // replacement device first becomes available for layered drawing.
        self.overlay_clock = scene.overlay_fade.map(|(fade, _)| (fade, fade));
        if self
            .direct_composition
            .as_ref()
            .is_some_and(|comp| comp.overlay.is_some())
        {
            return self.finish_composition_overlay(scene, background_appearance);
        }
        let uploaded = !self.fresh.is_empty();
        let modified = self.check_returned_buffer();
        let force = scene.force_full_redraw.replace(false) || modified || self.fresh.len() > 4096;
        if force {
            self.fresh.clear();
            self.scroll_blocks_charts = false;
            self.scroll_blocks_until = None;
            if let Some(r) = &mut self.resources {
                r.forget();
            }
            if let Some(comp) = &mut self.direct_composition {
                comp.charts.invalidate_frame_cache();
            }
        }
        let tree_was_moving = self
            .direct_composition
            .as_ref()
            .is_some_and(|c| c.charts.moving_tree());
        let prefer_scroll_copy =
            tree_was_moving && (self.scroll_blocks_charts || self.scroll_moved(scene));
        let mut frame_stationary = None;
        let updated = if force || prefer_scroll_copy {
            Ok(false)
        } else {
            self.update_chart_tree_cached(scene, background_appearance, &mut frame_stationary)
        };
        match updated {
            Ok(true) => return Ok(PresentOutcome::Presented),
            Err(error) => {
                log::warn!("Updating chart visuals: {error:#}");
                self.direct_composition.as_mut().unwrap().charts.disable();
            }
            Ok(false) => {}
        }
        let was_composited = self
            .direct_composition
            .as_ref()
            .is_some_and(|c| c.charts.active());
        let mut backdrop_patch = (!force && !prefer_scroll_copy)
            .then(|| {
                self.plan_chart_backdrop_cached(scene, background_appearance, &mut frame_stationary)
            })
            .flatten();
        let partial = !tree_was_moving || backdrop_patch.is_some();
        // The compositor shows the charts of a patched frame: only the
        // patched rectangle of the render target reaches the screen.
        // Consume newly uploaded glyphs and icons once, including updates to
        // the cached back buffer that a later flat frame may need.
        if !self.fresh.is_empty()
            || !backdrop_patch
                .as_ref()
                .is_some_and(|patch| patch.foreground_only())
        {
            let only = backdrop_patch.as_ref().map(|patch| patch.frame_rect());
            let prefix = backdrop_patch
                .as_mut()
                .and_then(|patch| patch.take_prefix_repair());
            self.render_with_prefix(scene, background_appearance, partial, only, prefix)?;
        }
        let mut restore_root = was_composited || self.restore_root_pending;
        if let Some(patch) = backdrop_patch {
            match self.patch_chart_backdrop(scene, background_appearance, patch) {
                Ok(true) => {
                    self.restore_root_pending = false;
                    self.note_presented();
                    return Ok(PresentOutcome::Presented);
                }
                Ok(false) => {}
                Err(error) => {
                    log::warn!("Updating chart backdrop: {error:#}");
                    restore_root = true;
                    self.direct_composition.as_mut().unwrap().charts.disable();
                }
            }
            // The whole frame is shown after all.
            self.render(scene, background_appearance, partial, None)?;
        }
        // Compositor visuals pay off for charts that move between paints.
        // Promoting still charts, or promoting while a scroll container or
        // sliding page is actively changing revisions every frame, started a
        // backdrop scan and painted the foreground only to discard them on the
        // following frame.
        let moving = !self.scroll_blocks_charts && self.chart_motion.recent();
        if !moving && let Some(c) = &mut self.direct_composition {
            c.charts.admission(
                if self.scroll_blocks_charts {
                    "scrolling"
                } else {
                    "no-recent-motion"
                },
                0,
                0,
            );
        }
        let deferred = self.resources.as_ref().is_some_and(|r| {
            matches!(
                r.last,
                Some(Last::Cached {
                    deferred: Some(_),
                    ..
                })
            )
        });
        let installed = if moving && !deferred {
            self.install_chart_tree_cached(scene, background_appearance, &mut frame_stationary)
        } else {
            Ok(false)
        };
        match installed {
            Ok(true) => {
                self.restore_root_pending = false;
                self.note_presented();
                return Ok(PresentOutcome::Presented);
            }
            Err(error) => {
                log::warn!("Creating chart visuals: {error:#}");
                restore_root = true;
                self.direct_composition.as_mut().unwrap().charts.disable();
            }
            Ok(false) => {}
        }
        match self.present_chart_frame(scene, uploaded) {
            Ok(true) => {
                self.restore_root_pending = false;
                self.note_presented();
                return Ok(PresentOutcome::Presented);
            }
            Err(error) => {
                log::warn!("Presenting completed chart frame: {error:#}");
                restore_root = true;
                self.direct_composition.as_mut().unwrap().charts.disable();
            }
            Ok(false) => {}
        }
        if restore_root {
            self.restore_root_pending = true;
            // The flip chain may last have presented a different scene.
            if let Some(resources) = &mut self.resources {
                resources.present_dirty = None;
            }
        }
        let started = self.gpu_timing.as_ref().map(|_| std::time::Instant::now());
        let outcome = self.present(
            !software
                && !restore_root
                && !self.swapchain_bind_pending
                && scene.animated_order.is_some(),
        );
        if let (Some(timing), Some(started)) = (&mut self.gpu_timing, started) {
            timing.present(started.elapsed().as_secs_f64() * 1_000_000.);
        }
        let outcome = outcome?;
        if outcome == PresentOutcome::Busy {
            return Ok(PresentOutcome::Busy);
        }
        // The swap chain is about to be shown again, or from another device:
        // its previous frame may be old.
        let waited = (restore_root || self.swapchain_bind_pending)
            .then(|| self.wait_for_presented_frame())
            .flatten();
        if let Some(elapsed) = waited {
            crate::frame_trace::record(23, elapsed.as_micros() as u64);
        }
        // A changed device takes the window once it has presented a frame;
        // after a failed or deferred present the old frame stays until recovery.
        self.finish_device_change()?;
        if restore_root {
            if let Some(comp) = self.direct_composition.as_mut() {
                let bound = unsafe {
                    comp.comp_target
                        .SetRoot(comp.swap_visual.as_ref())
                        .and_then(|()| crate::ui_activity::commit(|| comp.comp_device.Commit()))
                };
                if let Err(error) = bound {
                    // The flip succeeded, so the last chart bitmap can no longer
                    // accept incremental updates. Keep it alive until a retry binds
                    // the swap chain, as for other compositor failures above.
                    comp.charts.disable();
                    return Err(error.into());
                }
                if let Some(r) = self.resources.as_mut() {
                    r.frames.showing_again();
                }
                comp.charts.deactivate();
                if chart_composition::diagnostics() {
                    println!(
                        "{{\"event\":\"gpu-chart-detached\",\"width\":{},\"height\":{},\"drawnWaitUs\":{}}}",
                        self.width,
                        self.height,
                        waited.map_or(-1, |waited| waited.as_micros() as i64)
                    );
                }
            }
            self.restore_root_pending = false;
        }
        if let Some(comp) = &mut self.direct_composition {
            comp.charts.release_unused_surfaces(scene);
            // Detaching dropped the chart output after its commit: without
            // another one its surfaces stay allocated while frames only flip.
            comp.charts
                .commit_surface_releases(&comp.comp_device, restore_root)?;
        }
        Ok(PresentOutcome::Presented)
    }

    /// Encode `scene` into the render target for `background_appearance`,
    /// without presenting. Shared by [`draw`](Self::draw) (which then
    /// presents) and [`render_to_image`](Self::render_to_image) (which reads
    /// the target back instead), so the two cannot drift. Afterwards the
    /// whole render target shows `scene`, although only what differs from the
    /// frame it held is drawn; `present_dirty` names what changed since a
    /// frame last reached the screen, `None` for everything or `!partial`.
    /// With `only`, the frame is shown just inside that rectangle: a chart
    /// suffix outside it is left for a later frame.
    pub(super) fn render(
        &mut self,
        scene: &Scene,
        background_appearance: WindowBackgroundAppearance,
        partial: bool,
        only: Option<RECT>,
    ) -> Result<()> {
        self.render_with_prefix(scene, background_appearance, partial, only, None)
    }

    pub(super) fn render_with_prefix(
        &mut self,
        scene: &Scene,
        background_appearance: WindowBackgroundAppearance,
        partial: bool,
        only: Option<RECT>,
        verified_prefix: Option<(scene_cache::Snapshot, RECT)>,
    ) -> Result<()> {
        static CACHE: OnceLock<bool> = OnceLock::new();
        let cache =
            *CACHE.get_or_init(|| std::env::var_os("ARGUS_GPUI_DISABLE_SCENE_CACHE").is_none());
        // Copy the immutable prefix as exact pixels. Every batch at or after
        // the first mutable draw order still renders with its original blend.
        // A complete interaction paint has not run a bounds-only update yet.
        // Its filtered chart images already identify the same suffix, so keep
        // the static cache available while views animate or the pointer moves.
        let animated_order =
            ChartBoundary::for_scene(scene).filter(|_| scene.surfaces.is_empty() && cache);
        let batches = split_batches(scene, animated_order.map(|boundary| boundary.order));
        let prefix_end = animated_order
            .and_then(|order| {
                batches
                    .iter()
                    .position(|batch| order.starts_suffix(scene, batch))
            })
            .filter(|end| *end > 0 && scene.paint_revision != 0);
        self.fresh.extend(self.atlas.take_fresh_tiles());
        self.work = FrameWork::default();
        let stats_before = self
            .gpu_timing
            .as_ref()
            .map(|_| self.pipelines.stats())
            .unwrap_or((0, 0));
        let atlas_stats = self
            .gpu_timing
            .as_ref()
            .map(|_| self.atlas.upload_stats())
            .unwrap_or((0, 0));
        let atlas_delta = (
            atlas_stats.0.saturating_sub(self.last_atlas_stats.0),
            atlas_stats.1.saturating_sub(self.last_atlas_stats.1),
        );
        self.last_atlas_stats = atlas_stats;
        if let Some(timing) = &mut self.gpu_timing {
            timing.begin();
        }
        let render_started = self.gpu_timing.as_ref().map(|_| std::time::Instant::now());
        let mut report = FrameReport {
            started: render_started,
            ..Default::default()
        };
        // A list that only scrolled is copied from the last frame.
        let scroll = self.note_scroll(scene);
        self.scroll_blocks_charts = scroll_copy::scroll_blocks_charts_at(
            scroll.moved,
            &mut self.scroll_blocks_until,
            std::time::Instant::now(),
        );
        let copied = if cache && partial && only.is_none() && scene.surfaces.is_empty() {
            self.render_scrolled(scene, &batches, background_appearance, &scroll, &mut report)
        } else {
            Ok(false)
        };
        let result = match copied {
            Ok(true) => Ok(()),
            Err(error) => Err(error),
            Ok(false) => match (prefix_end, animated_order) {
                (Some(end), Some(order)) => self.render_cached(
                    scene,
                    &batches,
                    end,
                    order,
                    background_appearance,
                    partial,
                    only,
                    scroll.moved,
                    verified_prefix,
                    &mut report,
                ),
                _ => self.render_whole(
                    scene,
                    &batches,
                    background_appearance,
                    partial,
                    cache,
                    &mut report,
                ),
            }
            .and_then(|()| {
                self.keep_scroll_copy(scene, &batches, background_appearance, &scroll, only)
            }),
        };
        // A scissored pass may have stopped halfway.
        self.restore_rasterizer();
        match &result {
            Ok(()) => self.fresh.clear(),
            Err(_) => {
                if let Some(r) = self.resources.as_mut() {
                    r.forget();
                }
            }
        }
        if let Some(timing) = &mut self.gpu_timing {
            let stats_after = self.pipelines.stats();
            let work = self.work;
            let composed = self.resources.as_ref().is_some_and(|r| r.compose_prefix);
            let dirty_pixels = self
                .resources
                .as_ref()
                .and_then(|r| r.present_dirty.as_ref())
                .map(|rects| {
                    rects
                        .iter()
                        .map(|r| (r.right - r.left) as u64 * (r.bottom - r.top) as u64)
                        .sum::<u64>()
                })
                .unwrap_or(u64::from(self.width) * u64::from(self.height));
            let cpu_us =
                render_started.map_or(0., |started| started.elapsed().as_secs_f64() * 1_000_000.);
            let mut local = report.local.map_or(String::new(), |(drawn, of)| {
                format!(",\"localPrimitives\":{drawn},\"scenePrimitives\":{of}")
            });
            if !report.steps.is_empty() {
                let steps = report
                    .steps
                    .iter()
                    .map(|(name, us)| format!("\"{name}\":{us:.1}"))
                    .collect::<Vec<_>>()
                    .join(",");
                local.push_str(&format!(",\"cpuStepsUs\":{{{steps}}}"));
            }
            timing.finish(|| format!("\"ok\":{},\"path\":\"{}\",\"reused\":{},\"repairedPixels\":{},\"suffix\":{},\"composed\":{composed},\"width\":{},\"height\":{},\"drawCalls\":{},\"instanceUploadBytes\":{},\"textureUploads\":{},\"textureUploadBytes\":{},\"copyCalls\":{},\"copyPixels\":{},\"clearCalls\":{},\"dirtyPixels\":{dirty_pixels},\"renderCpuUs\":{cpu_us}{local}", result.is_ok(), report.path, report.reused, report.repaired_pixels, report.suffix, self.width, self.height, stats_after.0.wrapping_sub(stats_before.0), stats_after.1.wrapping_sub(stats_before.1), atlas_delta.0, atlas_delta.1, work.copies, work.copy_pixels, work.clears));
        }
        result
    }

    /// Render `scene` to an offscreen CPU image **without presenting** so
    /// the window need never be shown or visible (the macOS headless path
    /// goes through MetalRenderer; this is the Windows analogue). Draws into
    /// the existing render target, copies it into a `D3D11_USAGE_STAGING`
    /// texture, maps it, and converts BGRA to RGBA.
    #[cfg(feature = "test-support")]
    pub fn render_to_image(
        &mut self,
        scene: &Scene,
        background_appearance: WindowBackgroundAppearance,
    ) -> Result<image::RgbaImage> {
        // A pending device-lost recovery (`skip_draws`) leaves the atlas holding
        // tile references from the previous device; drawing before the forced
        // re-render rebuilds them panics in `DirectXAtlasTextures::texture`.
        anyhow::ensure!(
            !self.skip_draws,
            "render_to_image unavailable while recovering from a lost device"
        );
        self.render(scene, background_appearance, false, None)?;
        self.read_render_target()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn read_render_target(&self) -> Result<image::RgbaImage> {
        let devices = self.devices.as_ref().context("devices missing")?;
        let device = &devices.device;
        let context = &devices.device_context;
        let resources = self.resources.as_ref().context("resources missing")?;
        let render_target = resources
            .render_target
            .as_ref()
            .context("render target missing")?;

        // A CPU-readable copy of the render target.
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        unsafe { render_target.GetDesc(&mut desc) };
        let width = desc.Width;
        let height = desc.Height;
        let staging_desc = D3D11_TEXTURE2D_DESC {
            Usage: D3D11_USAGE_STAGING,
            BindFlags: 0,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
            MiscFlags: 0,
            MipLevels: 1,
            ArraySize: 1,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            ..desc
        };
        let mut staging: Option<ID3D11Texture2D> = None;
        unsafe { device.CreateTexture2D(&staging_desc, None, Some(&mut staging))? };
        let staging = staging.context("creating staging texture")?;
        unsafe { context.CopyResource(&staging, render_target) };

        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        unsafe { context.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))? };
        let row_bytes = (width as usize) * 4;
        let mut pixels = vec![0u8; row_bytes * height as usize];
        // SAFETY: `Map` succeeded, so `pData` points at `RowPitch * height`
        // readable bytes for as long as the mapping is held, and `RowPitch >=
        // row_bytes` (it only ever adds trailing padding). `pixels` is sized
        // `row_bytes * height`, so every copy stays in bounds on both sides,
        // and the regions cannot overlap (`pixels` is a fresh allocation).
        unsafe {
            let src = mapped.pData as *const u8;
            for row in 0..height as usize {
                let s = src.add(row * mapped.RowPitch as usize);
                let d = pixels.as_mut_ptr().add(row * row_bytes);
                std::ptr::copy_nonoverlapping(s, d, row_bytes);
            }
            context.Unmap(&staging, 0);
        }
        // The render target is BGRA; image::RgbaImage expects RGBA.
        for px in pixels.chunks_exact_mut(4) {
            px.swap(0, 2);
        }
        image::RgbaImage::from_raw(width, height, pixels)
            .context("Failed to build RgbaImage from staging readback")
    }

    pub fn chart_display_changed(&mut self) {
        if let Some(comp) = &mut self.direct_composition {
            comp.charts.display_changed();
        }
    }

    pub(super) fn draw_shadows_fast(
        &mut self,
        start: usize,
        len: usize,
        rebind: bool,
    ) -> Result<()> {
        if len == 0 {
            return Ok(());
        }
        let devices = self.devices.as_ref().context("devices missing")?;
        self.pipelines.shadow_pipeline.draw_cached_range(
            &devices.device_context,
            &self.globals.batch_params,
            start as u32,
            len as u32,
            rebind,
        )
    }

    pub(super) fn draw_quads_fast(&mut self, start: usize, len: usize, rebind: bool) -> Result<()> {
        if len == 0 {
            return Ok(());
        }
        let devices = self.devices.as_ref().context("devices missing")?;
        self.pipelines.quad_pipeline.draw_cached_range(
            &devices.device_context,
            &self.globals.batch_params,
            start as u32,
            len as u32,
            rebind,
        )
    }

    pub(super) fn draw_underlines_fast(
        &mut self,
        start: usize,
        len: usize,
        rebind: bool,
    ) -> Result<()> {
        if len == 0 {
            return Ok(());
        }
        let devices = self.devices.as_ref().context("devices missing")?;
        self.pipelines.underline_pipeline.draw_cached_range(
            &devices.device_context,
            &self.globals.batch_params,
            start as u32,
            len as u32,
            rebind,
        )
    }

    pub(super) fn draw_monochrome_sprites_fast(
        &mut self,
        texture_view: Option<[Option<ID3D11ShaderResourceView>; 1]>,
        start: usize,
        len: usize,
        rebind: bool,
    ) -> Result<()> {
        if len == 0 {
            return Ok(());
        }
        let devices = self.devices.as_ref().context("devices missing")?;
        let Some(texture_view) = texture_view else {
            return Ok(());
        };
        self.pipelines.mono_sprites.draw_cached_texture(
            &devices.device_context,
            &texture_view,
            &self.globals.batch_params,
            start as u32,
            len as u32,
            None,
            rebind,
        )
    }

    pub(super) fn draw_subpixel_sprites_fast(
        &mut self,
        texture_view: Option<[Option<ID3D11ShaderResourceView>; 1]>,
        start: usize,
        len: usize,
        rebind: bool,
    ) -> Result<()> {
        if len == 0 {
            return Ok(());
        }
        let devices = self.devices.as_ref().context("devices missing")?;
        let Some(texture_view) = texture_view else {
            return Ok(());
        };
        self.pipelines.subpixel_sprites.draw_cached_texture(
            &devices.device_context,
            &texture_view,
            &self.globals.batch_params,
            start as u32,
            len as u32,
            None,
            rebind,
        )
    }

    pub(super) fn draw_polychrome_sprites_fast(
        &mut self,
        texture_view: Option<[Option<ID3D11ShaderResourceView>; 1]>,
        start: usize,
        len: usize,
        coverage: bool,
        rebind: bool,
    ) -> Result<()> {
        if len == 0 {
            return Ok(());
        }
        let devices = self.devices.as_ref().context("devices missing")?;
        let Some(texture_view) = texture_view else {
            return Ok(());
        };
        let blend = if self.resources.as_ref().is_some_and(|r| r.compose_prefix) {
            Some(&self.globals.replacement_blend)
        } else {
            coverage.then_some(&self.globals.coverage_blend)
        };
        self.pipelines.poly_sprites.draw_cached_texture(
            &devices.device_context,
            &texture_view,
            &self.globals.batch_params,
            start as u32,
            len as u32,
            blend,
            rebind,
        )
    }

    pub(super) fn begin_full_depth(&mut self, quad_count: usize) -> Result<()> {
        if quad_count == 0 {
            return Ok(());
        }
        let devices = self.devices.as_ref().context("devices missing")?;
        let resources = self.resources.as_mut().context("resources missing")?;
        if resources.depth_stencil_view.is_none() {
            let (_, view) =
                create_depth_stencil_texture_and_view(&devices.device, self.width, self.height)?;
            resources.depth_stencil_view = view;
        }
        let depth = resources
            .depth_stencil_view
            .as_ref()
            .context("missing depth stencil view")?;
        let mut params = self
            .globals
            .last_params
            .context("global parameters missing")?;
        params.depth_scale = quad_depth_scale(quad_count);
        update_buffer(
            &devices.device_context,
            self.globals.global_params_buffer.as_ref().unwrap(),
            &[params],
        )?;
        self.globals.last_params = Some(params);
        unsafe {
            devices
                .device_context
                .ClearDepthStencilView(depth, D3D11_CLEAR_DEPTH.0, 0., 0);
            devices
                .device_context
                .OMSetRenderTargets(Some(slice::from_ref(&resources.render_target_view)), depth);
            devices
                .device_context
                .VSSetConstantBuffers(1, Some(slice::from_ref(&self.globals.batch_params.legacy)));
        }
        self.work.clears += 1;
        self.draw_opaque_quads(quad_count)
    }

    /// Ends the depth pass of a full frame: the buffer's contents are not
    /// needed again, and leaving it bound would keep it alive after
    /// `release_hidden_chart_layers` drops the view.
    pub(super) fn end_full_depth(&mut self) {
        // Discarding needs `ID3D11DeviceContext1`; unbinding does not.
        self.discard_depth_buffer();
        if let (Some(devices), Some(resources)) = (&self.devices, &self.resources)
            && resources.depth_stencil_view.is_some()
        {
            unsafe {
                devices
                    .device_context
                    .OMSetRenderTargets(Some(slice::from_ref(&resources.render_target_view)), None);
            }
        }
    }
}

impl DirectXRenderPipelines {
    pub(super) fn stats(&self) -> (u64, u64) {
        let values = [
            self.shadow_pipeline.stats(),
            self.quad_pipeline.stats(),
            self.path_tile_pipeline.stats(),
            self.underline_pipeline.stats(),
            self.mono_sprites.stats(),
            self.subpixel_sprites.stats(),
            self.poly_sprites.stats(),
        ];
        values
            .into_iter()
            .fold((0, 0), |a, b| (a.0 + b.0, a.1 + b.1))
    }
    pub(super) fn shrink_idle(&mut self, device: &ID3D11Device) -> Result<()> {
        self.uploaded_revision = None;
        self.shadow_pipeline.shrink_idle(device)?;
        self.quad_pipeline.shrink_idle(device)?;
        self.path_tile_pipeline.shrink_idle(device)?;
        self.path_curves.shrink_idle(device, 256)?;
        self.path_paints.shrink_idle(device, 64)?;
        self.underline_pipeline.shrink_idle(device)?;
        self.mono_sprites.shrink_idle(device)?;
        self.subpixel_sprites.shrink_idle(device)?;
        self.poly_sprites.shrink_idle(device)?;
        Ok(())
    }
}

impl<T> StructuredBuffer<T> {
    fn shrink_idle(&mut self, device: &ID3D11Device, initial: usize) -> Result<()> {
        if self.capacity > initial.saturating_mul(4) {
            *self = Self::new(device, self.label, initial)?;
        }
        Ok(())
    }
}

impl<T> PipelineState<T> {
    fn stats(&self) -> (u64, u64) {
        (self.draw_calls.get(), self.upload_bytes.get())
    }
    fn shrink_idle(&mut self, device: &ID3D11Device) -> Result<()> {
        self.instances.shrink_idle(device, self.initial_size)
    }
    fn draw_cached_range(
        &self,
        device_context: &ID3D11DeviceContext,
        batch_params: &BatchConstants,
        first_instance: u32,
        instance_count: u32,
        rebind: bool,
    ) -> Result<()> {
        self.ensure_range(first_instance, instance_count)?;
        batch_params.bind(device_context, first_instance)?;
        if rebind {
            unsafe {
                device_context.VSSetShaderResources(1, Some(slice::from_ref(&self.instances.view)));
                device_context.PSSetShaderResources(1, Some(slice::from_ref(&self.instances.view)));
                device_context.OMSetDepthStencilState(&self.depth_stencil_state, 0);
                device_context.VSSetShader(&self.vertex, None);
                device_context.PSSetShader(&self.fragment, None);
                device_context.OMSetBlendState(&self.blend_state, None, 0xFFFFFFFF);
            }
        }
        unsafe {
            self.draw_calls.set(self.draw_calls.get().wrapping_add(1));
            device_context.DrawInstanced(4, instance_count, 0, 0);
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_cached_texture(
        &self,
        device_context: &ID3D11DeviceContext,
        texture: &[Option<ID3D11ShaderResourceView>],
        batch_params: &BatchConstants,
        first_instance: u32,
        instance_count: u32,
        blend: Option<&ID3D11BlendState>,
        rebind: bool,
    ) -> Result<()> {
        self.ensure_range(first_instance, instance_count)?;
        batch_params.bind(device_context, first_instance)?;
        if rebind {
            unsafe {
                device_context.VSSetShaderResources(1, Some(slice::from_ref(&self.instances.view)));
                device_context.PSSetShaderResources(1, Some(slice::from_ref(&self.instances.view)));
                device_context.OMSetDepthStencilState(&self.depth_stencil_state, 0);
                device_context.VSSetShader(&self.vertex, None);
                device_context.PSSetShader(&self.fragment, None);
                device_context.OMSetBlendState(
                    blend.unwrap_or(&self.blend_state),
                    None,
                    0xFFFFFFFF,
                );
            }
        }
        unsafe {
            device_context.VSSetShaderResources(0, Some(texture));
            device_context.PSSetShaderResources(0, Some(texture));
            self.draw_calls.set(self.draw_calls.get().wrapping_add(1));
            device_context.DrawInstanced(4, instance_count, 0, 0);
        }
        Ok(())
    }
}
