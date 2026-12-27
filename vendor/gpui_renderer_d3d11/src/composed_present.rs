//! Argus patch: when a presentation filter modifies retained pixels or
//! `ARGUS_GPUI_COMPOSED_PRESENT` is set, frames reach the screen
//! through a DirectComposition bitmap instead of a flip of the swap chain.
use super::*;

pub(super) struct FlatBitmap {
    surface: IDCompositionSurface,
    size: (u32, u32),
    /// A bitmap's first update covers all of it.
    drawn: bool,
}

/// Whether frames reach the screen through a DirectComposition bitmap rather
/// than by flipping the swap chain (`ARGUS_GPUI_COMPOSED_PRESENT`). The
/// compositor always draws a bitmap itself; a flip chain it may hand to a
/// hardware overlay plane, whose blending with what lies behind a translucent
/// window is the display driver's.
pub(super) fn composed_present_requested() -> bool {
    static REQUESTED: OnceLock<bool> = OnceLock::new();
    *REQUESTED.get_or_init(|| std::env::var_os("ARGUS_GPUI_COMPOSED_PRESENT").is_some())
}

impl D3D11Renderer {
    pub(super) fn composed_present(&self) -> bool {
        (composed_present_requested()
            || self
                .resources
                .as_ref()
                .is_some_and(|r| matches!(r.flip_check, FlipCheck::Modified)))
            && self
                .direct_composition
                .as_ref()
                .is_some_and(|c| c.swap_visual.is_some())
    }

    // If the bitmap cannot be used, keep presenting full, clean buffers.
    pub(super) fn restore_flip_chain(&mut self) -> Result<()> {
        let comp = self
            .direct_composition
            .as_mut()
            .context("composition missing")?;
        let visual = comp.swap_visual.as_ref().context("flat visual missing")?;
        let r = self.resources.as_mut().context("resources missing")?;
        unsafe {
            visual.SetContent(&r.swap_chain)?;
            crate::ui_activity::commit(|| comp.comp_device.Commit())?;
        }
        comp.flat = None;
        r.flip_check = FlipCheck::Restore;
        r.present_dirty = None;
        log::warn!(target: "argus::graphics", "Composed presentation unavailable; restoring each flip buffer");
        Ok(())
    }

    /// Copies the frame into the bitmap of the flat visual and commits it, in
    /// place of a flip. The render target is then never presented, as while a
    /// chart tree is shown, and keeps the last frame for partial paints.
    pub(super) fn present_composed(&mut self) -> Result<()> {
        let devices = self.devices.as_ref().context("devices missing")?;
        let resources = self.resources.as_ref().context("resources missing")?;
        let source = resources
            .render_target
            .as_ref()
            .context("render target missing")?;
        let comp = self
            .direct_composition
            .as_mut()
            .context("composition missing")?;
        let visual = comp.swap_visual.as_ref().context("flat visual missing")?;
        let size = (self.width, self.height);
        if comp.flat.as_ref().is_none_or(|flat| flat.size != size) {
            let surface = unsafe {
                comp.comp_device.CreateSurface(
                    size.0,
                    size.1,
                    RENDER_TARGET_FORMAT,
                    DXGI_ALPHA_MODE_PREMULTIPLIED,
                )?
            };
            unsafe { visual.SetContent(&surface)? };
            if chart_composition::diagnostics() {
                println!(
                    "{{\"event\":\"gpu-composed-present\",\"width\":{},\"height\":{}}}",
                    size.0, size.1
                );
            }
            comp.flat = Some(FlatBitmap {
                surface,
                size,
                drawn: false,
            });
        }
        let flat = comp.flat.as_mut().context("flat bitmap missing")?;
        match resources.present_dirty.as_deref().filter(|_| flat.drawn) {
            Some(rects) => {
                for rect in rects {
                    chart_composition::copy_scene(&flat.surface, devices, source, Some(*rect))?;
                }
            }
            None => chart_composition::copy_scene(&flat.surface, devices, source, None)?,
        }
        flat.drawn = true;
        crate::ui_activity::commit(|| unsafe { comp.comp_device.Commit() })?;
        self.note_presented();
        Ok(())
    }
}
