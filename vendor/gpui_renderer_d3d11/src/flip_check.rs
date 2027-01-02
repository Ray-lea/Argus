//! Check once whether a flip-sequential buffer comes back with its original
//! pixels. A presentation filter can otherwise soften the same retained text
//! on every trip around the swap chain (#842).
use super::*;

// The top left includes the window icon and title. Both copies share one
// staging texture. Never send the pixels to a log or wait for the GPU.
const WIDTH: u32 = 160;
const HEIGHT: u32 = 64;

pub(super) enum FlipCheck {
    New,
    Sampling {
        pair: ID3D11Texture2D,
        remaining: usize,
    },
    Done,
    /// Use a compositor surface if one is available.
    Modified,
    /// Surface creation or update failed. Do not retry it on every frame.
    Restore,
}

impl FlipCheck {
    pub(super) fn needs_restore(&self) -> bool {
        matches!(self, Self::Modified | Self::Restore)
    }

    pub(super) fn resized(&mut self) {
        if matches!(self, Self::Sampling { .. }) {
            *self = Self::New;
        }
    }

    fn copy(
        context: &ID3D11DeviceContext,
        target: &ID3D11Texture2D,
        pair: &ID3D11Texture2D,
        y: u32,
    ) {
        let region = D3D11_BOX {
            right: WIDTH,
            bottom: HEIGHT,
            back: 1,
            ..Default::default()
        };
        unsafe { context.CopySubresourceRegion(pair, 0, 0, y, 0, target, 0, Some(&region)) };
    }

    pub(super) fn start(
        &mut self,
        devices: &DirectXRendererDevices,
        target: &ID3D11Texture2D,
        count: usize,
    ) {
        let desc = D3D11_TEXTURE2D_DESC {
            Width: WIDTH,
            Height: HEIGHT * 2,
            MipLevels: 1,
            ArraySize: 1,
            Format: RENDER_TARGET_FORMAT,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_STAGING,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
            ..Default::default()
        };
        let mut pair = None;
        if unsafe { devices.device.CreateTexture2D(&desc, None, Some(&mut pair)) }.is_err() {
            *self = Self::Done;
            return;
        }
        let Some(pair) = pair else {
            *self = Self::Done;
            return;
        };
        Self::copy(&devices.device_context, target, &pair, 0);
        *self = Self::Sampling {
            pair,
            remaining: count,
        };
    }

    pub(super) fn presented(
        &mut self,
        context: &ID3D11DeviceContext,
        target: &ID3D11Texture2D,
        result: windows::core::HRESULT,
        count: usize,
    ) {
        let Self::Sampling { pair, remaining } = self else {
            return;
        };
        if *remaining == 0 {
            return;
        }
        if result != S_OK {
            // A busy first submission can be repainted before retry. After
            // it succeeds, a busy result for another buffer does not rotate it.
            if result != DXGI_ERROR_WAS_STILL_DRAWING || *remaining == count {
                *self = Self::New;
            }
            return;
        }
        *remaining -= 1;
        if *remaining == 0 {
            Self::copy(context, target, pair, HEIGHT);
        }
    }

    pub(super) fn poll(&mut self, context: &ID3D11DeviceContext) -> bool {
        let Self::Sampling { pair, remaining: 0 } = &*self else {
            return false;
        };
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        unsafe {
            match context.Map(
                pair,
                0,
                D3D11_MAP_READ,
                D3D11_MAP_FLAG_DO_NOT_WAIT.0 as u32,
                Some(&mut mapped),
            ) {
                Ok(()) => {}
                Err(e) if e.code() == DXGI_ERROR_WAS_STILL_DRAWING => return false,
                Err(_) => {
                    *self = Self::Done;
                    return false;
                }
            }
            // Map returned both copies. Exclude row padding and the alpha
            // channel, which is ignored on HWND chains.
            let row = |y: u32| {
                let ptr = mapped
                    .pData
                    .cast::<u8>()
                    .add(y as usize * mapped.RowPitch as usize);
                slice::from_raw_parts(ptr, WIDTH as usize * 4).chunks_exact(4)
            };
            let changed =
                (0..HEIGHT).any(|y| row(y).zip(row(y + HEIGHT)).any(|(a, b)| a[..3] != b[..3]));
            context.Unmap(pair, 0);
            *self = if changed { Self::Modified } else { Self::Done };
            if chart_composition::diagnostics() {
                println!("{{\"event\":\"gpu-flip-check\",\"changed\":{changed}}}");
            }
            changed
        }
    }
}

impl D3D11Renderer {
    pub(super) fn check_returned_buffer(&mut self) -> bool {
        let (Some(r), Some(devices)) = (&mut self.resources, &self.devices) else {
            return false;
        };
        if r.flip_check.poll(&devices.device_context) {
            log::warn!(target: "argus::graphics", "Back buffer changed during presentation; composed={}", self.composed_present());
            return true;
        }
        false
    }

    pub(super) fn sample_before_flip(&mut self) {
        let (Some(r), Some(devices)) = (&mut self.resources, &self.devices) else {
            return;
        };
        if matches!(r.flip_check, FlipCheck::Done)
            && self
                .driver_filter
                .check_again(std::time::Instant::now(), &devices.adapter)
        {
            // The buffer is complete; a filter may work on what is reported.
            r.flip_check = FlipCheck::New;
            r.present_dirty = None;
        }
        if !matches!(r.flip_check, FlipCheck::New)
            || self.width < WIDTH
            || self.height < HEIGHT
            || r.present_dirty.is_some()
        {
            return;
        }
        let software = self.uses_software_device();
        let r = self.resources.as_mut().unwrap();
        if software {
            r.flip_check = FlipCheck::Done;
        } else if let Some(target) = &r.render_target {
            r.flip_check
                .start(devices, target, flip_buffer_count(self.width, self.height));
        }
    }

    pub(super) fn check_flip_result(&mut self, result: windows::core::HRESULT) {
        if let Some(r) = &mut self.resources
            && matches!(r.flip_check, FlipCheck::Sampling { .. })
            && let (Some(devices), Some(target)) = (&self.devices, &r.render_target)
        {
            r.flip_check.presented(
                &devices.device_context,
                target,
                result,
                flip_buffer_count(self.width, self.height),
            );
        }
    }
}
