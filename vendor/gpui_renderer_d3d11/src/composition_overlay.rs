use super::*;
use std::time::{Duration, Instant};
use windows::Win32::System::Performance::QueryPerformanceCounter;

pub(super) struct CompositionOverlay {
    size: (u32, u32),
    root: IDCompositionVisual,
    base: IDCompositionSurface,
    foreground: IDCompositionSurface,
    dim: Option<Dim>,
    painted: [Option<scene_cache::Snapshot>; 2],
    split_top: i32,
    /// A complete post-transition frame has flipped under the pane. Keep
    /// the layers attached until the next presentation opportunity.
    primed: bool,
}

/// A single solid texel between the page and its foreground. DWM samples
/// the opacity even if the UI is laying out a new dialog or misses a paint.
struct Dim {
    pixel: IDCompositionSurface,
    effect: IDCompositionEffectGroup,
    color: Option<Hsla>,
}

impl Dim {
    /// Adds the texel to `root`, below the `foreground` visual.
    fn new(
        device: &IDCompositionDevice,
        size: (u32, u32),
        root: &IDCompositionVisual,
        foreground: &IDCompositionVisual,
    ) -> Result<Self> {
        unsafe {
            let pixel =
                device.CreateSurface(1, 1, RENDER_TARGET_FORMAT, DXGI_ALPHA_MODE_PREMULTIPLIED)?;
            let visual = device.CreateVisual()?;
            let effect = device.CreateEffectGroup()?;
            visual.SetContent(&pixel)?;
            visual.SetEffect(&effect)?;
            visual.SetBitmapInterpolationMode(
                DCOMPOSITION_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR,
            )?;
            visual.SetBorderMode(DCOMPOSITION_BORDER_MODE_HARD)?;
            visual.SetTransform2(&windows_numerics::Matrix3x2::scale(
                size.0 as f32,
                size.1 as f32,
            ))?;
            root.AddVisual(&visual, false, foreground)?;
            Ok(Self {
                pixel,
                effect,
                color: None,
            })
        }
    }

    fn apply(
        &mut self,
        device: &IDCompositionDevice,
        devices: &DirectXRendererDevices,
        clocks: &mut Option<(OverlayFade, OverlayFade)>,
        fade: OverlayFade,
        color: Hsla,
    ) -> Result<()> {
        if self.color == Some(color) && clocks.is_some_and(|(requested, _)| requested == fade) {
            return Ok(());
        }
        if self.color != Some(color) {
            let rgb = color.to_rgb();
            let byte = |v: f32| (v * 255.).round() as u8;
            let bgra = [byte(rgb.b), byte(rgb.g), byte(rgb.r), 255];
            chart_composition::draw_surface(&self.pixel, devices, None, |texture, at| {
                let area = D3D11_BOX {
                    left: at.x as u32,
                    top: at.y as u32,
                    front: 0,
                    right: at.x as u32 + 1,
                    bottom: at.y as u32 + 1,
                    back: 1,
                };
                unsafe {
                    devices.device_context.UpdateSubresource(
                        texture,
                        0,
                        Some(&area),
                        bgra.as_ptr().cast(),
                        4,
                        4,
                    )
                };
                Ok(())
            })?;
        }
        unsafe {
            let stats = device.GetFrameStatistics().ok();
            let mut counter = 0;
            QueryPerformanceCounter(&mut counter)?;
            let now = Instant::now();
            let first = stats
                .filter(|s| s.timeFrequency > 0 && s.nextEstimatedFrameTime > counter)
                .map_or(now, |s| {
                    now + Duration::from_secs_f64(
                        (s.nextEstimatedFrameTime - counter) as f64 / s.timeFrequency as f64,
                    )
                });
            let clock = presentation_fade(fade, *clocks, first);
            let (level, moving) = clock.sample(first);
            let to = f32::from(fade.showing) * color.a;
            if moving {
                let remaining = (clock.start + clock.duration)
                    .duration_since(first)
                    .as_secs_f64();
                let from = level * color.a;
                let animation = device.CreateAnimation()?;
                // The compositor starts a relative animation at offset zero on
                // its first visible frame. A future absolute begin can expose
                // the effect's default opacity for a frame during attachment.
                animation.AddCubic(0., from, (to - from) / remaining as f32, 0., 0.)?;
                animation.End(remaining, to)?;
                self.effect.SetOpacity(&animation)?;
            } else {
                self.effect.SetOpacity2(to)?;
            }
            *clocks = Some((fade, clock));
        }
        self.color = Some(color);
        Ok(())
    }
}

/// A first visible frame starts at the old visual's opacity. In particular,
/// measuring an expensive panel must not consume the beginning of its dim.
fn presentation_fade(
    request: OverlayFade,
    old: Option<(OverlayFade, OverlayFade)>,
    first: Instant,
) -> OverlayFade {
    let level = match old {
        Some((previous, clock)) if previous == request => return clock,
        Some((_, clock)) => clock.sample(first).0,
        None => 0.,
    };
    OverlayFade::from_level(first, request.duration, request.showing, level)
}

impl CompositionOverlay {
    fn new(
        device: &IDCompositionDevice,
        dxgi: &IDXGIDevice,
        size: (u32, u32),
        dimmed: bool,
    ) -> Result<Self> {
        unsafe {
            // Drop the full-window backing store with the transition. The
            // window device's own surface pool can live until the HWND closes.
            let factory = chart_composition::ChartSurfaces::new(device, dxgi);
            let surface = || {
                factory.surface(
                    size.0,
                    size.1,
                    RENDER_TARGET_FORMAT,
                    DXGI_ALPHA_MODE_PREMULTIPLIED,
                )
            };
            let base = surface()?;
            let foreground = surface()?;
            let root = device.CreateVisual()?;
            let front = device.CreateVisual()?;
            root.SetContent(&base)?;
            front.SetContent(&foreground)?;
            root.AddVisual(&front, true, None)?;
            let dim = dimmed
                .then(|| Dim::new(device, size, &root, &front))
                .transpose()?;
            Ok(Self {
                size,
                root,
                base,
                foreground,
                dim,
                painted: [None, None],
                split_top: 0,
                primed: false,
            })
        }
    }
}

fn commit_overlay_handoff<T>(
    overlay: &mut Option<T>,
    mut commit: impl FnMut() -> windows::core::Result<()>,
) -> windows::core::Result<()> {
    commit()?;
    *overlay = None;
    // Flat frames may only flip the swap chain. Submit the releases now that
    // the handoff succeeded and the old visuals no longer own the surfaces.
    commit()
}

impl D3D11Renderer {
    pub fn composition_overlay_visible(&self) -> bool {
        self.direct_composition
            .as_ref()
            .and_then(|comp| comp.overlay.as_ref().and(self.overlay_clock))
            .is_some_and(|(_, fade)| fade.showing || fade.sample(Instant::now()).0 > 0.)
    }

    pub fn supports_composition_overlay(&self) -> bool {
        !self.swapchain_bind_pending
            && self.retired.is_none()
            && !self.skip_draws
            && self
                .direct_composition
                .as_ref()
                .is_some_and(|comp| comp.swap_visual.is_some() && !comp.overlay_unavailable)
    }

    pub(super) fn present_composition_overlay(
        &mut self,
        scene: &Scene,
        order: DrawOrder,
    ) -> Result<()> {
        let size = (self.width, self.height);
        let dimmed = scene.overlay_fade.is_some();
        let comp = self
            .direct_composition
            .as_mut()
            .context("missing compositor")?;
        let attaching = comp
            .overlay
            .as_ref()
            .is_none_or(|layers| layers.size != size || layers.dim.is_some() != dimmed);
        let mut layers = if attaching {
            let dxgi = self
                .devices
                .as_ref()
                .and_then(|d| d.dxgi_device.as_ref())
                .context("missing overlay DXGI device")?;
            CompositionOverlay::new(&comp.comp_device, dxgi, size, dimmed)?
        } else {
            comp.overlay.take().unwrap()
        };
        // A quick reversal can start another fade before the root changed.
        layers.primed = false;
        let result = self.update_overlay_layers(scene, order, &mut layers, attaching);
        let comp = self.direct_composition.as_mut().unwrap();
        // If updating an attached tree failed, keep it until a complete flat
        // frame can take over. A failed replacement never displaces the old tree.
        if result.is_ok() || !attaching {
            comp.overlay = Some(layers);
        }
        result?;
        if attaching {
            self.restore_root_pending = false;
            comp.charts.deactivate();
            comp.charts
                .commit_surface_releases(&comp.comp_device, false)?;
        }
        Ok(())
    }

    fn update_overlay_layers(
        &mut self,
        scene: &Scene,
        order: DrawOrder,
        layers: &mut CompositionOverlay,
        attaching: bool,
    ) -> Result<()> {
        // Only a dim replaces a draw order. A plain split keeps every batch.
        let mut batches = split_batches(scene, Some(order));
        if layers.dim.is_some() {
            batches = scene_split::split_primitive_batches(
                scene,
                batches.into_iter(),
                order.checked_add(1),
            );
        }
        let cut = batches.partition_point(|batch| batch_last_order(scene, batch) < order);
        let front = if layers.dim.is_some() {
            batches.partition_point(|batch| batch_last_order(scene, batch) <= order)
        } else {
            cut
        };
        let resources = self
            .resources
            .as_mut()
            .context("missing overlay resources")?;
        resources.compose_prefix = false;
        let target = resources
            .render_target
            .clone()
            .context("missing overlay target")?;
        let ranges = [0..cut, front..batches.len()];
        let top = (scene.composition_overlay_top.0.floor() as i32).clamp(0, self.height as i32);
        let force = scene.force_full_redraw.replace(false) || layers.split_top != top;
        let mut dirty = [false; 2];
        for (i, range) in ranges.iter().enumerate() {
            let next = resources.snapshot(scene, &batches[range.clone()]);
            dirty[i] = force
                || !next
                    .as_ref()
                    .zip(layers.painted[i].as_ref())
                    .is_some_and(|(new, old)| new.matches(old, &self.fresh));
            resources.recycle(std::mem::replace(&mut layers.painted[i], next));
        }
        // The moving curves share a batch across the vitals band and pane.
        // Above the pane, blend them onto the card itself. A translucent
        // gradient on its own DWM surface can brighten during the fade.
        dirty[0] |= top > 0 && dirty[1];
        if dirty.contains(&true) {
            self.upload_scene_buffers(scene)?;
            self.prepare_batches(&batches)?;
            for (i, surface) in [&layers.base, &layers.foreground].into_iter().enumerate() {
                if dirty[i] {
                    self.pre_draw(&[0.; 4], Base::Clear)?;
                    if i == 0 || top == 0 {
                        self.draw_batches(scene, &batches, ranges[i].clone())?;
                    }
                    if top > 0 {
                        let mut clip = RECT {
                            left: 0,
                            top: 0,
                            right: self.width as i32,
                            bottom: self.height as i32,
                        };
                        if i == 0 {
                            clip.bottom = top;
                        } else {
                            clip.top = top;
                        }
                        self.set_repair_scissor(clip, None)?;
                        let drawn = self.draw_batches(scene, &batches, ranges[1].clone());
                        self.restore_rasterizer();
                        drawn?;
                    }
                    let devices = self.devices.as_ref().context("missing overlay device")?;
                    chart_composition::copy_scene(surface, devices, &target, None)?;
                }
            }
            // The scratch target now contains just one of the two layers.
            self.resources.as_mut().unwrap().forget();
            layers.split_top = top;
        }
        self.fresh.clear();
        let comp = self.direct_composition.as_ref().unwrap();
        let mut clocks = self.overlay_clock;
        if let (Some(dim), Some((fade, color))) = (&mut layers.dim, scene.overlay_fade) {
            dim.apply(
                &comp.comp_device,
                self.devices.as_ref().unwrap(),
                &mut clocks,
                fade,
                color,
            )?;
        } else {
            clocks = None;
        }
        unsafe {
            if attaching {
                comp.comp_target.SetRoot(&layers.root)?;
            }
            crate::ui_activity::commit(|| comp.comp_device.Commit())?;
        }
        self.overlay_clock = clocks;
        if attaching && chart_composition::diagnostics() {
            println!(
                "{{\"event\":\"gpu-composition-overlay\",\"active\":true,\"baseBatches\":{cut},\"batches\":{},\"splitTop\":{top}}}",
                batches.len()
            );
        }
        Ok(())
    }

    pub(super) fn finish_composition_overlay(
        &mut self,
        scene: &Scene,
        background: WindowBackgroundAppearance,
    ) -> Result<PresentOutcome> {
        self.render(scene, background, false, None)?;
        if self.present(false)? == PresentOutcome::Busy {
            return Ok(PresentOutcome::Busy);
        }
        // GPU completion alone doesn't mean DWM has latched this flip.
        // After a pane fade it can still show the selected row and pane
        // from the previous flip for one refresh. Prime the hidden chain
        // with a complete frame and request the next vblank. Even if the
        // second flip is late, its predecessor now has the same selection.
        let composed = self.composed_present();
        if let Some(layers) = self
            .direct_composition
            .as_mut()
            .and_then(|c| c.overlay.as_mut())
            && layers.dim.is_none()
            && !composed
            && !layers.primed
        {
            layers.primed = true;
            return Ok(PresentOutcome::Busy);
        }
        self.wait_for_presented_frame();
        let comp = self
            .direct_composition
            .as_mut()
            .context("missing compositor")?;
        unsafe {
            comp.comp_target.SetRoot(comp.swap_visual.as_ref())?;
            commit_overlay_handoff(&mut comp.overlay, || {
                crate::ui_activity::commit(|| comp.comp_device.Commit())
            })?;
        }
        if let Some(r) = self.resources.as_mut() {
            r.frames.showing_again();
        }
        if chart_composition::diagnostics() {
            println!("{{\"event\":\"gpu-composition-overlay\",\"active\":false}}");
        }
        Ok(PresentOutcome::Presented)
    }
}

#[cfg(test)]
mod tests {
    use super::{commit_overlay_handoff, presentation_fade};
    use gpui::OverlayFade;
    use std::rc::Rc;
    use std::time::{Duration, Instant};

    #[test]
    fn overlay_handoff_commits_the_root_before_releasing_and_submitting_surfaces() {
        let surface = Rc::new(());
        let reference = Rc::downgrade(&surface);
        let mut overlay = Some(surface);
        let rejected = commit_overlay_handoff(&mut overlay, || {
            Err(windows::Win32::Foundation::E_FAIL.into())
        });
        assert!(rejected.is_err());
        assert!(overlay.is_some());

        let mut held_at_commit = Vec::new();
        commit_overlay_handoff(&mut overlay, || {
            held_at_commit.push(reference.strong_count());
            Ok(())
        })
        .unwrap();
        assert_eq!(held_at_commit, [1, 0]);
    }

    #[test]
    fn delayed_paints_and_reversals_use_the_visible_dim() {
        let opened = Instant::now();
        let duration = Duration::from_millis(160);
        let request = OverlayFade::from_level(opened, duration, true, 0.);
        // First layout can take longer than an entire requested fade.
        let first = opened + Duration::from_millis(200);
        let entering = presentation_fade(request, None, first);
        assert_eq!(entering.sample(first), (0., true));
        let reverse = first + Duration::from_millis(80);
        let exit = OverlayFade::from_level(reverse, duration, false, request.sample(reverse).0);
        let leaving = presentation_fade(exit, Some((request, entering)), reverse);
        assert_eq!(leaving.sample(reverse), (0.5, true));
        let repaint = reverse + Duration::from_millis(40);
        assert_eq!(
            presentation_fade(exit, Some((exit, leaving)), repaint),
            leaving
        );
        let reopened = OverlayFade::from_level(repaint, duration, true, exit.sample(repaint).0);
        let resuming = presentation_fade(reopened, Some((exit, leaving)), repaint);
        assert_eq!(resuming.sample(repaint), (0.25, true));
        assert_eq!(
            resuming.sample(repaint + Duration::from_millis(120)),
            (1., false)
        );
        assert_eq!(
            presentation_fade(exit, None, first).sample(first),
            (0., false)
        );
    }

    #[test]
    fn enabling_animation_preserves_an_existing_fixed_dim() {
        let now = Instant::now();
        let fixed = OverlayFade::from_level(now, Duration::ZERO, true, 1.);
        let duration = Duration::from_millis(167);
        let entering = OverlayFade::from_level(now, duration, true, 0.);
        let old = Some((fixed, fixed));
        assert_eq!(
            presentation_fade(entering, old, now).sample(now),
            (1., false)
        );
        let exit = OverlayFade::from_level(now, duration, false, 1.);
        assert_eq!(presentation_fade(exit, old, now).sample(now), (1., true));
    }
}
