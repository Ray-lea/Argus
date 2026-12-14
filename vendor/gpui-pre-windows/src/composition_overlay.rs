use super::*;
use std::time::{Duration, Instant};
use windows::Win32::System::Performance::QueryPerformanceCounter;

pub(super) struct CompositionOverlay {
    size: (u32, u32),
    root: IDCompositionVisual,
    base: IDCompositionSurface,
    foreground: IDCompositionSurface,
    foreground_visual: IDCompositionVisual,
    dim: Option<Dim>,
    painted: [Option<scene_cache::Snapshot>; 2],
}

/// A single solid texel between the page and its foreground. DWM samples
/// the opacity even if the UI is laying out a new dialog or misses a paint.
struct Dim {
    visual: IDCompositionVisual,
    pixel: IDCompositionSurface,
    effect: IDCompositionEffectGroup,
    color: Option<Hsla>,
}

impl Dim {
    fn new(device: &IDCompositionDevice, layers: &CompositionOverlay) -> Result<Self> {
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
                layers.size.0 as f32,
                layers.size.1 as f32,
            ))?;
            layers
                .root
                .AddVisual(&visual, false, &layers.foreground_visual)?;
            Ok(Self {
                visual,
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
    fn new(device: &IDCompositionDevice, size: (u32, u32)) -> Result<Self> {
        unsafe {
            let surface = || {
                device.CreateSurface(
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
            Ok(Self {
                size,
                root,
                base,
                foreground,
                foreground_visual: front,
                dim: None,
                painted: [None, None],
            })
        }
    }
}

fn commit_overlay_handoff<T>(
    overlay: &mut Option<T>,
    releases: &mut chart_composition::SurfaceReleases,
    commit: impl FnOnce() -> windows::core::Result<()>,
) -> windows::core::Result<()> {
    commit()?;
    *overlay = None;
    releases.visuals = true;
    Ok(())
}

impl DirectXRenderer {
    pub(crate) fn composition_overlay_visible(&self) -> bool {
        self.direct_composition
            .as_ref()
            .and_then(|comp| comp.overlay.as_ref().and(self.overlay_clock))
            .is_some_and(|(_, fade)| fade.showing || fade.sample(Instant::now()).0 > 0.)
    }

    pub(crate) fn supports_composition_overlay(&self) -> bool {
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
        let comp = self
            .direct_composition
            .as_mut()
            .context("missing compositor")?;
        let attaching = comp
            .overlay
            .as_ref()
            .is_none_or(|layers| layers.size != size);
        let mut layers = if attaching {
            CompositionOverlay::new(&comp.comp_device, size)?
        } else {
            comp.overlay.take().unwrap()
        };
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
        let mut batches = split_batches(scene, Some(order));
        if scene.overlay_fade.is_some() {
            batches = scene_split::split_primitive_batches(
                scene,
                batches.into_iter(),
                order.checked_add(1),
            );
        }
        let cut = batches.partition_point(|batch| batch_last_order(scene, batch) < order);
        let front = if scene.overlay_fade.is_some() {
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
        let force = scene.force_full_redraw.replace(false);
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
        if dirty.contains(&true) {
            self.upload_scene_buffers(scene)?;
            self.prepare_batches(&batches)?;
            for (i, surface) in [&layers.base, &layers.foreground].into_iter().enumerate() {
                if dirty[i] {
                    self.pre_draw(&[0.; 4], Base::Clear)?;
                    self.draw_batches(scene, &batches, ranges[i].clone())?;
                    let devices = self.devices.as_ref().context("missing overlay device")?;
                    chart_composition::copy_scene(surface, devices, &target, None)?;
                }
            }
            // The scratch target now contains just one of the two layers.
            self.resources.as_mut().unwrap().forget();
        }
        self.fresh.clear();
        let comp = self.direct_composition.as_ref().unwrap();
        let mut clocks = self.overlay_clock;
        if let Some((fade, color)) = scene.overlay_fade {
            if layers.dim.is_none() {
                layers.dim = Some(Dim::new(&comp.comp_device, layers)?);
            }
            layers.dim.as_mut().unwrap().apply(
                &comp.comp_device,
                self.devices.as_ref().unwrap(),
                &mut clocks,
                fade,
                color,
            )?;
        } else if let Some(dim) = layers.dim.take() {
            unsafe { layers.root.RemoveVisual(&dim.visual)? };
            clocks = None;
        }
        unsafe {
            if attaching {
                comp.comp_target.SetRoot(&layers.root)?;
            }
            comp.comp_device.Commit()?;
        }
        self.overlay_clock = clocks;
        if attaching && chart_composition::diagnostics() {
            println!(
                "{{\"event\":\"gpu-composition-overlay\",\"active\":true,\"baseBatches\":{cut},\"batches\":{}}}",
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
        let outcome = self.present()?;
        if outcome != PresentOutcome::Committed {
            return Ok(outcome);
        }
        let comp = self
            .direct_composition
            .as_mut()
            .context("missing compositor")?;
        unsafe {
            comp.comp_target.SetRoot(comp.swap_visual.as_ref())?;
            commit_overlay_handoff(&mut comp.overlay, &mut comp.charts.releases, || {
                comp.comp_device.Commit()
            })?;
        }
        if chart_composition::diagnostics() {
            println!("{{\"event\":\"gpu-composition-overlay\",\"active\":false}}");
        }
        Ok(PresentOutcome::Committed)
    }
}

#[cfg(test)]
mod tests {
    use super::{chart_composition::SurfaceReleases, commit_overlay_handoff, presentation_fade};
    use gpui::OverlayFade;
    use std::rc::Rc;
    use std::time::{Duration, Instant};

    #[test]
    fn overlay_handoff_commits_the_root_before_releasing_and_submitting_surfaces() {
        let surface = Rc::new(());
        let reference = Rc::downgrade(&surface);
        let mut overlay = Some(surface);
        let mut releases = SurfaceReleases::default();
        let rejected = commit_overlay_handoff(&mut overlay, &mut releases, || {
            Err(windows::Win32::Foundation::E_FAIL.into())
        });
        assert!(rejected.is_err());
        assert!(overlay.is_some());
        releases.commit(|| panic!("root still attached")).unwrap();

        let mut held_at_commit = Vec::new();
        commit_overlay_handoff(&mut overlay, &mut releases, || {
            held_at_commit.push(reference.strong_count());
            Ok(())
        })
        .unwrap();
        let failed = releases.commit(|| {
            held_at_commit.push(reference.strong_count());
            Err(windows::Win32::Foundation::E_FAIL.into())
        });
        assert!(failed.is_err());
        assert!(overlay.is_none());
        releases
            .commit(|| {
                held_at_commit.push(reference.strong_count());
                Ok(())
            })
            .unwrap();
        releases.commit(|| panic!("already released")).unwrap();
        assert_eq!(held_at_commit, [1, 0, 0]);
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
