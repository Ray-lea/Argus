//! The window bitmap shared by complete frames and moving chart trees.
use super::*;

#[derive(Clone)]
pub(super) struct WindowBitmap {
    pub(super) surface: IDCompositionSurface,
    size: (u32, u32),
}

impl WindowBitmap {
    pub(super) fn new(
        factory: &ChartSurfaces,
        width: u32,
        height: u32,
        alpha: DXGI_ALPHA_MODE,
    ) -> Result<Self> {
        Ok(Self {
            surface: factory.surface(width, height, RENDER_TARGET_FORMAT, alpha)?,
            size: (width, height),
        })
    }

    pub(super) fn tracks_damage(&self) -> bool {
        large_window(self.size.0, self.size.1)
    }

    /// Skip untouched pixels when the backing is known. A large repair is
    /// cheaper as a single update. The first update always initializes it all.
    pub(super) fn partial<'a>(&self, damage: Option<&'a Damage>) -> Option<&'a [RECT]> {
        let damage @ Damage::Rects(rects) = damage? else {
            return None;
        };
        let (w, h) = self.size;
        (damage.pixels(w, h) * 2 < u64::from(w) * u64::from(h)).then_some(rects)
    }

    pub(super) fn trace_copy(&self, stage: &str, rects: Option<&[RECT]>) {
        if diagnostics() && self.tracks_damage() {
            let pixels = rects.map_or(u64::from(self.size.0) * u64::from(self.size.1), |rs| {
                rs.iter()
                    .map(|r| (r.right - r.left) as u64 * (r.bottom - r.top) as u64)
                    .sum()
            });
            println!(
                "{{\"event\":\"gpu-chart-window-copy\",\"stage\":\"{stage}\",\"full\":{},\"pixels\":{pixels}}}",
                rects.is_none()
            );
        }
    }

    /// A detached foreground rectangle takes its final pixels from the
    /// completed target in the same update as the surrounding prefix.
    pub(super) fn copy(
        &self,
        devices: &DirectXRendererDevices,
        source: &ID3D11Texture2D,
        rect: Option<RECT>,
        island: Option<(RECT, &ID3D11Texture2D)>,
    ) -> Result<()> {
        let Some((far, complete)) = island else {
            return copy_scene(&self.surface, devices, source, rect);
        };
        let region = rect.unwrap_or(RECT {
            left: 0,
            top: 0,
            right: self.size.0 as i32,
            bottom: self.size.1 as i32,
        });
        let ink = RECT {
            left: region.left.max(far.left),
            top: region.top.max(far.top),
            right: region.right.min(far.right),
            bottom: region.bottom.min(far.bottom),
        };
        if ink.left >= ink.right || ink.top >= ink.bottom {
            return copy_scene(&self.surface, devices, source, rect);
        }
        draw_surface(&self.surface, devices, rect, |target, at| {
            let copy = |texture: &ID3D11Texture2D, part: RECT| unsafe {
                let b = D3D11_BOX {
                    left: part.left as u32,
                    top: part.top as u32,
                    right: part.right as u32,
                    bottom: part.bottom as u32,
                    front: 0,
                    back: 1,
                };
                devices.device_context.CopySubresourceRegion(
                    target,
                    0,
                    (at.x + part.left - region.left) as u32,
                    (at.y + part.top - region.top) as u32,
                    0,
                    texture,
                    0,
                    Some(&b),
                );
            };
            copy(source, region);
            copy(complete, ink);
            Ok(())
        })
    }
}
