//! Draw a frame from what the render target and the cached static prefix
//! already hold: only what changed since the back buffer's frame is drawn
//! again, and the animated suffix over the prefix when it changed.
use super::*;

#[path = "prefix_upload.rs"]
mod prefix_upload;

/// How the last frame was drawn.
pub(super) enum Last {
    /// Whole, from a scene without an animated suffix.
    Whole {
        revision: u64,
        opaque: bool,
        ink: Option<scene_cache::Snapshot>,
    },
    /// Copied by `scroll_copy`; its snapshot lives in `resources.scroll_copy`.
    Scrolled {
        revision: u64,
        opaque: bool,
        frame: u64,
    },
    /// Over the cached prefix; its prefix and suffix are in the resources.
    Cached {
        opaque: bool,
        /// The snapshot and drawn frame include this region. The prefix
        /// texture is valid only outside it until the next repair.
        deferred: Option<RECT>,
    },
}

/// How a frame begins in the render target.
pub(super) enum Base<'a> {
    /// Cleared to the window background.
    Clear,
    /// As the last frame left it.
    Keep,
    /// With the cached prefix copied into these regions.
    Restore(&'a Damage),
}

/// What a frame did, for the GPU timing samples.
#[derive(Default)]
pub(super) struct FrameReport {
    pub(super) path: &'static str,
    pub(super) reused: bool,
    pub(super) repaired_pixels: u64,
    pub(super) suffix: bool,
    /// The primitives a local repaint drew, out of the scene's.
    pub(super) local: Option<(usize, usize)>,
    /// CPU time at the end of each step of the frame, with GPU timing.
    pub(super) started: Option<std::time::Instant>,
    pub(super) steps: Vec<(&'static str, f64)>,
}

impl FrameReport {
    pub(super) fn step(&mut self, name: &'static str) {
        if let Some(started) = self.started {
            self.steps
                .push((name, started.elapsed().as_secs_f64() * 1_000_000.));
        }
    }
}

impl D3D11Renderer {
    /// A scene without an animated suffix. Only what differs from the frame
    /// the back buffer holds is drawn, from the primitives that reach it.
    pub(super) fn render_whole(
        &mut self,
        scene: &Scene,
        batches: &[PrimitiveBatch],
        background_appearance: WindowBackgroundAppearance,
        partial: bool,
        cache: bool,
        report: &mut FrameReport,
    ) -> Result<()> {
        report.path = "whole";
        let opaque = matches!(background_appearance, WindowBackgroundAppearance::Opaque);
        let clear_color = if opaque { [1.0f32; 4] } else { [0.0f32; 4] };
        let (width, height) = (self.width, self.height);
        let revision = scene.paint_revision;
        let r = self.resources.as_mut().context("resources missing")?;
        r.compose_prefix = false;
        let last = r.last.take();
        let (change, ink) = match last {
            // A scene changes only with a paint, which gives it a new revision.
            Some(Last::Whole {
                revision: seen,
                opaque: was_opaque,
                ink,
            }) if was_opaque == opaque
                && revision != 0
                && seen == revision
                && self.fresh.is_empty() =>
            {
                (Damage::NONE, ink)
            }
            Some(Last::Scrolled {
                revision: seen,
                opaque: was_opaque,
                frame,
            }) if was_opaque == opaque
                && revision != 0
                && seen == revision
                && self.fresh.is_empty()
                && r.scroll_copy
                    .as_ref()
                    .and_then(|c| c.matching_ink(frame, opaque))
                    .is_some() =>
            {
                let mut whole = r.spare.pop().unwrap_or_default();
                if let Some(prev) = r
                    .scroll_copy
                    .as_ref()
                    .and_then(|c| c.matching_ink(frame, opaque))
                {
                    whole.clone_from(prev);
                }
                (Damage::NONE, Some(whole))
            }
            last => {
                let ink = if cache && revision != 0 {
                    r.snapshot(scene, batches)
                } else {
                    None
                };
                let (change, recycle_old) = match last {
                    Some(Last::Whole {
                        opaque: was_opaque,
                        ink: old,
                        ..
                    }) => {
                        let change = if was_opaque == opaque {
                            match (&ink, &old) {
                                (Some(now), Some(old)) => {
                                    match now.repair(old, width, height, &self.fresh) {
                                        Some(scene_cache::Repair::Unchanged) => Damage::NONE,
                                        Some(scene_cache::Repair::Region(rect)) => {
                                            Damage::Rects(vec![rect])
                                        }
                                        None => Damage::Full,
                                    }
                                }
                                _ => Damage::Full,
                            }
                        } else {
                            Damage::Full
                        };
                        (change, old)
                    }
                    Some(Last::Scrolled {
                        opaque: was_opaque,
                        frame,
                        ..
                    }) if was_opaque == opaque => {
                        let change = match (
                            &ink,
                            r.scroll_copy
                                .as_ref()
                                .and_then(|c| c.matching_ink(frame, opaque)),
                        ) {
                            (Some(now), Some(old)) => {
                                match now.repair(old, width, height, &self.fresh) {
                                    Some(scene_cache::Repair::Unchanged) => Damage::NONE,
                                    Some(scene_cache::Repair::Region(rect)) => {
                                        Damage::Rects(vec![rect])
                                    }
                                    None => Damage::Full,
                                }
                            }
                            _ => Damage::Full,
                        };
                        (change, None)
                    }
                    _ => (Damage::Full, None),
                };
                r.recycle(recycle_old);
                (change, ink)
            }
        };
        report.step("ink");
        let stale = r.frames.stale();
        // When `scroll_copy` already holds the immediately preceding complete
        // frame, restore stale back-buffer regions outside `change` directly
        // by GPU/memcpy instead of re-rasterizing those unchanged primitives.
        let copy_restore = if partial
            && cache
            && stale != Damage::NONE
            && r.scroll_copy
                .as_ref()
                .and_then(|c| c.matching_canvas(r.frames.drawn, opaque))
                .is_some()
            && let Damage::Rects(change_rects) = &change
        {
            let mut restore = match &stale {
                Damage::Full => vec![RECT {
                    left: 0,
                    top: 0,
                    right: width as i32,
                    bottom: height as i32,
                }],
                Damage::Rects(rects) => rects.clone(),
            };
            let mut within_limit = true;
            for cover in change_rects {
                let mut next = Vec::with_capacity(restore.len() + 4);
                for piece in restore {
                    next.extend(subtract_rect(piece, *cover));
                }
                restore = next;
                if restore.len() > 32 {
                    within_limit = false;
                    break;
                }
            }
            within_limit.then_some(restore)
        } else {
            None
        };
        // A frame over the cached prefix that follows compares with this one
        // in full. Leaving an animated page also releases the full-window
        // prefix texture and its snapshot so static pages do not retain them.
        if revision != 0 {
            r.prefix_view = None;
            r.prefix = None;
            r.prefix_key = None;
            let prefix_ink = r.prefix_snapshot.take();
            r.recycle(prefix_ink);
        }
        r.suffix_damage = None;
        r.suffix_snapshot = None;
        r.streak = false;
        if let Some(restore) = copy_restore {
            report.reused = true;
            self.pre_draw(&clear_color, Base::Keep)?;
            self.timing_mark(1);
            if !restore.is_empty() {
                let devices = self.devices.as_ref().context("devices missing")?;
                let r = self.resources.as_ref().context("resources missing")?;
                let target = r.render_target.as_ref().context("render target missing")?;
                let canvas = r
                    .scroll_copy
                    .as_ref()
                    .and_then(|c| c.matching_canvas(r.frames.drawn, opaque))
                    .context("scroll copy canvas missing")?;
                for piece in restore {
                    canvas.restore(
                        &devices.device_context,
                        target,
                        piece,
                        (0, 0),
                        &mut self.work,
                    );
                }
            }
            if let Damage::Rects(rects) = &change
                && !rects.is_empty()
            {
                report.repaired_pixels = change.pixels(width, height);
                report.local =
                    self.draw_region(scene, batches, &passes(rects), &clear_color, report)?;
            }
        } else {
            let mut needed = stale;
            needed.extend(&change);
            // Without the cache every frame is drawn whole, for comparisons.
            if !partial || !cache {
                needed = Damage::Full;
            }
            match &needed {
                Damage::Full => {
                    self.pre_draw(&clear_color, Base::Clear)?;
                    self.timing_mark(1);
                    self.upload_scene_buffers(scene)?;
                    self.prepare_batches(batches)?;
                    self.timing_mark(2);
                    if argus_renderer::use_full_depth(scene, width, height) {
                        self.begin_full_depth(scene.quads.len())?;
                        let drawn = self.draw_batches(scene, batches, 0..batches.len());
                        self.end_full_depth();
                        drawn?;
                    } else {
                        self.draw_batches(scene, batches, 0..batches.len())?;
                    }
                }
                Damage::Rects(rects) => {
                    report.reused = true;
                    self.pre_draw(&clear_color, Base::Keep)?;
                    self.timing_mark(1);
                    if !rects.is_empty() {
                        report.repaired_pixels = needed.pixels(width, height);
                        report.local =
                            self.draw_region(scene, batches, &passes(rects), &clear_color, report)?;
                    }
                }
            }
        }
        report.step("draw");
        self.timing_mark(3);
        let r = self.resources.as_mut().context("resources missing")?;
        r.last = Some(Last::Whole {
            revision,
            opaque,
            ink,
        });
        r.frames.drew(change);
        r.present_dirty = present_regions(partial && cache, &r.frames.unpresented);
        self.scene_cache_event(scene, report.reused, false, false, 0, batches.len());
        Ok(())
    }

    /// A scene with a suffix from `animated_order` on that can change without
    /// a paint (chart curves). Its prefix stays in a texture and is
    /// repaired where it changed. The suffix is drawn over it when it changed
    /// or when its background has to be restored.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_cached(
        &mut self,
        scene: &Scene,
        batches: &[PrimitiveBatch],
        prefix_end: usize,
        animated_order: ChartBoundary,
        background_appearance: WindowBackgroundAppearance,
        partial: bool,
        only: Option<RECT>,
        scroll_moving: bool,
        verified_prefix: Option<(scene_cache::Snapshot, RECT)>,
        report: &mut FrameReport,
    ) -> Result<()> {
        report.path = "cached";
        let opaque = matches!(background_appearance, WindowBackgroundAppearance::Opaque);
        let clear_color = if opaque { [1.0f32; 4] } else { [0.0f32; 4] };
        let (width, height) = (self.width, self.height);
        let prefix_key = (scene.paint_revision, animated_order, opaque);
        static COMPOSE: OnceLock<bool> = OnceLock::new();
        let compose_enabled = *COMPOSE
            .get_or_init(|| std::env::var_os("ARGUS_GPUI_DISABLE_PREFIX_COMPOSITION").is_none());
        let r = self.resources.as_mut().context("resources missing")?;
        r.compose_prefix = false;
        // The last frame compares with this one when it was also drawn over
        // the cached prefix, on the same background.
        let continued = matches!(r.last, Some(Last::Cached { opaque: was, .. }) if was == opaque);
        let deferred = match r.last {
            Some(Last::Cached { deferred, .. }) if continued && r.prefix_key.is_none() => deferred,
            _ => None,
        };
        let same_prefix = r.prefix_key == Some(prefix_key);
        // The overlay planner already compared the prefix with this exact
        // texture. A scrolling pane can reuse both its snapshot and damage.
        let (snapshot, locality) = if let Some((now, rect)) = verified_prefix {
            (Some(now), Some(scene_cache::Repair::Region(rect)))
        } else if scroll_moving && only.is_none() && r.prefix_key.is_none() && r.streak {
            (None, None)
        } else {
            let snapshot = (!same_prefix)
                .then(|| r.snapshot(scene, &batches[..prefix_end]))
                .flatten();
            let locality = snapshot
                .as_ref()
                .zip(r.prefix_snapshot.as_ref())
                .and_then(|(now, old)| now.repair(old, width, height, &self.fresh));
            (snapshot, locality)
        };
        // A separate foreground surface only needs the up-to-date prefix.
        // The swap chain is scratch for this pass. Its stale buffers and the
        // moving curves will be restored if a complete frame is shown later.
        if only.is_some_and(|r| r.left >= r.right || r.top >= r.bottom)
            && r.prefix_key.is_some_and(|key| key.2 == opaque)
            && let Some(scene_cache::Repair::Region(rect)) = locality
        {
            self.pre_draw(&clear_color, Base::Keep)?;
            report.local =
                self.draw_region(scene, &batches[..prefix_end], &[rect], &clear_color, report)?;
            self.save_scene_prefix(prefix_key, Some(rect))?;
            let r = self.resources.as_mut().context("chart prefix resources")?;
            let old = std::mem::replace(&mut r.prefix_snapshot, snapshot);
            r.recycle(old);
            r.scroll_copy = None;
            r.forget_frames();
            r.present_dirty = None;
            report.path = "chart-prefix";
            report.reused = true;
            report.repaired_pixels =
                (rect.right - rect.left) as u64 * (rect.bottom - rect.top) as u64;
            return Ok(());
        }
        // A deferred region has never been published as a complete prefix.
        // Repair it even if the scene has stopped moving or reverted.
        let changing = matches!(locality, Some(scene_cache::Repair::Region(rect))
            if (rect.right - rect.left) as u64 * (rect.bottom - rect.top) as u64 >= 256 * 1024);
        let locality = prefix_upload::include_deferred(locality, deferred);
        let previous_generation = r.prefix_generation;
        let retain_scan = r.prefix_key.is_some_and(|key| key.2 == opaque)
            && self.direct_composition.as_ref().is_some_and(|c| {
                c.charts.scan_unchanged(
                    previous_generation,
                    locality,
                    snapshot.as_ref().zip(r.prefix_snapshot.as_ref()),
                    width,
                    height,
                    &self.fresh,
                )
            });
        // Repairing most of the window copies more, back and forth, than
        // drawing all of it again.
        let large = matches!(locality, Some(scene_cache::Repair::Region(rect))
            if (rect.right - rect.left) as u64 * (rect.bottom - rect.top) as u64 * 2
                > u64::from(width) * u64::from(height));
        let repair = locality.filter(|_| {
            !large
                && r.prefix.is_some()
                && (deferred.is_some() || r.prefix_key.is_some_and(|key| key.2 == opaque))
        });
        let repair_rect = match repair {
            Some(scene_cache::Repair::Region(rect)) => Some(rect),
            _ => None,
        };
        let reuse_prefix = same_prefix || matches!(repair, Some(scene_cache::Repair::Unchanged));
        let reuse_background = same_prefix || repair.is_some();
        // A full redraw can be cheaper than a wide scissor. Its bounding box
        // would also force subsequent flip buffers to restore the whole window.
        // Only refine it when both snapshots describe the same cached surface.
        let sparse = if continued
            && partial
            && !reuse_background
            && !scroll_moving
            && r.prefix.is_some()
            && r.prefix_key.is_some_and(|key| key.2 == opaque)
        {
            snapshot
                .as_ref()
                .zip(r.prefix_snapshot.as_ref())
                .and_then(|(now, old)| now.sparse_changes(old, width, height, &self.fresh))
        } else {
            None
        };
        report.step("prefix");
        // What this frame changes from the last one drawn.
        let mut change = if !continued {
            Damage::Full
        } else if same_prefix {
            Damage::NONE
        } else if let Some(rects) = &sparse {
            Damage::Rects(rects.clone())
        } else {
            match locality {
                Some(scene_cache::Repair::Unchanged) => Damage::NONE,
                Some(scene_cache::Repair::Region(rect)) => Damage::Rects(vec![rect]),
                None => Damage::Full,
            }
        };
        let suffix = &batches[prefix_end..];
        let suffix_damage = suffix_damage(scene, suffix, width, height);
        let suffix_ink = r.snapshot(scene, suffix);
        let suffix_changed = !continued
            || match (&suffix_ink, &r.suffix_snapshot) {
                (Some(now), Some(old)) => !now.matches(old, &self.fresh),
                _ => true,
            };
        report.step("suffix");
        // Outside the part of the frame that is shown, the suffix waits for a
        // frame that shows it; until then its pixels are not known.
        let suffix_needed = match (only, &suffix_damage) {
            (Some(shown), Some(rects)) => rects.iter().any(|rect| overlaps(rect, &shown)),
            _ => true,
        };
        if suffix_changed && suffix_needed {
            match (&suffix_damage, &r.suffix_damage) {
                (Some(now), Some(old)) => {
                    for rect in now.iter().chain(old) {
                        change.add(*rect);
                    }
                }
                _ => change = Damage::Full,
            }
        }
        // What the back buffer must have drawn anew: this frame's change and
        // what it missed of the frames since it was last drawn.
        let mut restore = r.frames.stale();
        let stale_full = matches!(restore, Damage::Full);
        restore.extend(&change);
        if !partial || !reuse_background {
            restore = Damage::Full;
        } else if (!suffix_needed || !suffix_changed)
            && let Damage::Rects(rects) = &mut restore
            && let Some(bounds) = frame_damage::merged_pass(rects)
        {
            // Test the actual scissor before skipping the suffix. Separate
            // header and table repairs can merge across a stationary chart.
            rects.clear();
            rects.push(bounds);
        }
        let draw_suffix = suffix_needed
            && (suffix_changed
                || match &suffix_damage {
                    Some(rects) => restore.reaches(rects),
                    None => true,
                });
        // The suffix is drawn whole, over its restored background.
        let mut needed = restore.clone();
        if draw_suffix {
            match &suffix_damage {
                Some(rects) => {
                    for rect in rects {
                        needed.add(*rect);
                    }
                }
                None => needed = Damage::Full,
            }
        }
        let composed = if draw_suffix
            && reuse_background
            && !matches!(needed, Damage::Full)
            && compose_enabled
            && suffix.iter().all(|batch| match batch {
                PrimitiveBatch::PolychromeSprites { texture_id, .. } => {
                    self.atlas.get_texture_view(*texture_id).is_some()
                }
                PrimitiveBatch::Quads(_) => true,
                _ => false,
            }) {
            independent_sprite_regions(scene, suffix, width, height)
        } else {
            None
        };
        // Composed images restore their own background; only the rest of the
        // suffix and the changed regions are copied from the prefix.
        let mut base = match &composed {
            Some(plan) => {
                let mut regions = Damage::Rects(plan.restore.clone());
                regions.extend(&restore);
                regions
            }
            None => needed,
        };
        if crate::frame_trace::enabled() {
            let flags = [
                matches!(base, Damage::Full),
                stale_full,
                matches!(change, Damage::Full),
                !partial,
                !reuse_background,
                !continued,
                locality.is_none(),
                large,
                suffix_damage.is_none(),
                repair_rect.is_some(),
                draw_suffix,
                same_prefix,
                sparse.is_some(),
            ];
            crate::frame_trace::record(
                22,
                flags
                    .iter()
                    .enumerate()
                    .fold(0, |v, (i, b)| v | (u64::from(*b) << i)),
            );
            crate::frame_trace::record(24, base.pixels(width, height));
        }
        // Over a run of complete paints for changes that are not local, or
        // while a scroll container actively moves, the next frame repaints the
        // scrolled content again: skip saving a full-window prefix copy until
        // scrolling settles. A patched chart tree stays and paints over the
        // prefix: keep it then.
        let keep_complete =
            only.is_some() || (!scroll_moving && ((locality.is_some() && !large) || !r.streak));
        // Without the suffix, a frame draws what the buffer needs from the
        // prefix's own primitives, uploading only those that reach it, and
        // copies just the repaired rectangle into the cache.
        let complete = draw_suffix || !reuse_background;
        // The redraw can absorb narrow restore strips. Only the original
        // repair changed in the saved prefix and needs copying back.
        let repaint = if complete && reuse_background {
            repair_rect.map(|rect| base.omit_repair(rect, composed.is_none(), width, height))
        } else {
            repair_rect
        };
        let redraw = match &restore {
            Damage::Rects(rects) if !complete => Some(rects.as_slice()),
            _ => None,
        };
        report.reused = reuse_background;
        // A zoom repaints the plot at the next tick. Avoid writing the same
        // large rectangle back after every draw. Readers needing a complete
        // prefix (a composed suffix or an active tree) still get it now.
        let defer = changing
            && complete
            && draw_suffix
            && repair_rect.is_some()
            && composed.is_none()
            && partial
            && only.is_none()
            && !scroll_moving
            && self
                .direct_composition
                .as_ref()
                .is_some_and(|c| !c.charts.active() && !c.charts.is_software());
        report.suffix = draw_suffix;
        report.repaired_pixels = match &redraw {
            Some(_) => restore.pixels(width, height),
            None => repaint.map_or(0, |r| (r.right - r.left) as u64 * (r.bottom - r.top) as u64),
        };
        report.step("plan");
        self.pre_draw(
            &clear_color,
            match (&redraw, reuse_background) {
                (Some(_), _) => Base::Keep,
                (None, true) => Base::Restore(&base),
                (None, false) => Base::Clear,
            },
        )?;
        self.timing_mark(1);
        report.step("base");
        // Compact only after computing damage against the original snapshots.
        // Both passes use a single upload with the suffix rebased to match.
        let scratch = repaint
            .filter(|_| complete && draw_suffix && primitive_count(scene) >= 256)
            .and_then(|rect| self.compact_prefix(scene, batches, prefix_end, rect));
        let (upload, draws, split) = if let Some((local, list, end)) = &scratch {
            report.local = Some((primitive_count(local), primitive_count(scene)));
            self.pipelines.uploaded_revision = None;
            (local, list.as_slice(), *end)
        } else {
            (scene, batches, prefix_end)
        };
        if complete {
            self.upload_scene_buffers(upload)?;
            if scratch.is_some() {
                self.pipelines.uploaded_revision = None;
            }
            self.prepare_batches(draws)?;
            self.timing_mark(2);
            report.step("upload");
        }
        if let Some(rects) = redraw {
            if !rects.is_empty() {
                report.local =
                    self.draw_region(scene, &batches[..prefix_end], rects, &clear_color, report)?;
            }
            // The prefix alone is drawn there: the cache takes the repair.
            if let Some(rect) = repair_rect {
                self.save_scene_prefix(prefix_key, Some(rect))?;
            }
        } else if let Some(rect) = repair_rect {
            if complete {
                let rect = repaint.unwrap_or(rect);
                let covered =
                    scratch.is_some() && prefix_upload::solid_cover(upload, &draws[..split], rect);
                self.set_repair_scissor(rect, (!covered).then_some(&clear_color))?;
                self.draw_batches(upload, draws, 0..split)?;
                self.restore_rasterizer();
            } else {
                report.local =
                    self.draw_region(scene, &batches[..prefix_end], &[rect], &clear_color, report)?;
            }
            if !defer {
                self.save_scene_prefix(prefix_key, Some(rect))?;
            }
        } else if !reuse_background {
            self.draw_batches(scene, batches, 0..prefix_end)?;
            if keep_complete {
                if let Some(rects) = sparse {
                    for rect in rects {
                        self.save_scene_prefix(prefix_key, Some(rect))?;
                    }
                } else {
                    self.save_scene_prefix(prefix_key, None)?;
                }
            }
        }
        self.timing_mark(3);
        report.step("prefixDrawn");
        if draw_suffix {
            if composed.is_some() {
                self.compose_suffix()?;
            }
            self.draw_batches(upload, draws, split..draws.len())?;
            report.step("suffixDrawn");
        }
        if let Some((local, list, _)) = scratch {
            self.local = local;
            self.local_batches = list;
        }
        let r = self.resources.as_mut().context("resources missing")?;
        let intact = !suffix_changed
            && !suffix_damage
                .as_ref()
                .is_some_and(|rects| restore.reaches(rects));
        if suffix_needed || intact {
            r.suffix_damage = suffix_damage;
            let old = std::mem::replace(&mut r.suffix_snapshot, suffix_ink);
            r.recycle(old);
        } else {
            // The buffer may hold the old suffix, the restored background and
            // nothing of the new one: the next frame that shows it redraws all.
            let old = r.suffix_snapshot.take();
            r.recycle(old);
            r.recycle(suffix_ink);
            r.suffix_damage = match (r.suffix_damage.take(), suffix_damage) {
                (Some(mut old), Some(now)) => {
                    for rect in now {
                        merge_damage(&mut old, rect);
                    }
                    Some(old)
                }
                _ => None,
            };
        }
        if !same_prefix {
            let old = std::mem::replace(&mut r.prefix_snapshot, snapshot);
            r.recycle(old);
        }
        if retain_scan
            && r.prefix_generation != previous_generation
            && let Some(comp) = &mut self.direct_composition
        {
            comp.charts
                .advance_scan(previous_generation, r.prefix_generation);
        }
        if defer {
            r.prefix_key = None;
            r.backdrop_damage = None;
        } else if repair.is_some() {
            r.prefix_key = Some(prefix_key);
        } else if !reuse_background && !keep_complete {
            r.prefix_key = None;
        }
        r.streak = !reuse_background && (locality.is_none() || large);
        r.last = Some(Last::Cached {
            opaque,
            deferred: repair_rect.filter(|_| defer),
        });
        r.frames.drew(change);
        r.present_dirty = present_regions(partial, &r.frames.unpresented);
        report.step("record");
        self.scene_cache_event(
            scene,
            reuse_prefix,
            composed.is_some(),
            draw_suffix,
            prefix_end,
            batches.len(),
        );
        Ok(())
    }

    /// Clears each of `rects` and draws into it, under a scissor, what
    /// `batches` of `scene` draw there. When they can all be culled, only the
    /// primitives that reach the rects are uploaded and drawn: their count
    /// and the scene's are returned.
    pub(super) fn draw_region(
        &mut self,
        scene: &Scene,
        batches: &[PrimitiveBatch],
        rects: &[RECT],
        clear_color: &[f32; 4],
        report: &mut FrameReport,
    ) -> Result<Option<(usize, usize)>> {
        let mut local = std::mem::take(&mut self.local);
        let mut local_batches = std::mem::take(&mut self.local_batches);
        let culled = scene_cache::local_scene(&mut local, scene, batches, rects);
        local_batches.clear();
        if culled {
            local_batches.extend(local.batches());
        }
        report.step("cull");
        let result = (|| {
            let (draw_scene, draw_batches) = if culled {
                // The next complete upload must not take these for the scene's.
                self.pipelines.uploaded_revision = None;
                self.upload_scene_buffers(&local)?;
                self.pipelines.uploaded_revision = None;
                (&local, local_batches.as_slice())
            } else {
                self.upload_scene_buffers(scene)?;
                (scene, batches)
            };
            self.prepare_batches(draw_batches)?;
            self.timing_mark(2);
            report.step("localUpload");
            let masks = scene_cache::batch_rect_masks(draw_scene, draw_batches, rects);
            // Pre-resolve sprite SRVs once across all scissor passes instead of
            // locking the atlas mutex up to 8 times per sprite batch.
            let views = (rects.len() > 1).then(|| {
                draw_batches
                    .iter()
                    .map(|batch| match batch {
                        PrimitiveBatch::MonochromeSprites { texture_id, .. }
                        | PrimitiveBatch::SubpixelSprites { texture_id, .. }
                        | PrimitiveBatch::PolychromeSprites { texture_id, .. } => {
                            self.atlas.get_texture_view(*texture_id)
                        }
                        _ => None,
                    })
                    .collect::<Vec<_>>()
            });
            for (pass, rect) in rects.iter().enumerate() {
                self.set_repair_scissor(*rect, Some(clear_color))?;
                let bit = (pass < 8).then_some(1u8 << pass).unwrap_or(0);
                self.draw_batches_filtered(
                    draw_scene,
                    draw_batches,
                    0..draw_batches.len(),
                    masks.as_deref().map(|m| (m, bit)),
                    views.as_deref(),
                )?;
            }
            self.restore_rasterizer();
            Ok(culled.then(|| (primitive_count(&local), primitive_count(scene))))
        })();
        self.local = local;
        self.local_batches = local_batches;
        result
    }

    /// Confine draws to the repair. Omit the clear only when the first
    /// primitive overwrites the entire scissor with opaque pixels.
    pub(super) fn set_repair_scissor(
        &mut self,
        rect: RECT,
        clear_color: Option<&[f32; 4]>,
    ) -> Result<()> {
        let r = self.resources.as_ref().context("resources missing")?;
        let ctx = &self
            .devices
            .as_ref()
            .context("devices missing")?
            .device_context;
        unsafe {
            if let Some(clear_color) = clear_color {
                ctx.cast::<ID3D11DeviceContext1>()?.ClearView(
                    r.render_target_view
                        .as_ref()
                        .context("render target view missing")?,
                    clear_color,
                    Some(&[rect]),
                );
                self.work.clears += 1;
            }
            ctx.RSSetState(&r.prefix_scissor);
            ctx.RSSetScissorRects(Some(&[rect]));
        }
        Ok(())
    }

    pub(super) fn restore_rasterizer(&self) {
        if let (Some(devices), Some(r)) = (&self.devices, &self.resources) {
            unsafe { devices.device_context.RSSetState(&r.rasterizer) };
        }
    }

    /// Lets the suffix's images compose the cached prefix behind themselves.
    fn compose_suffix(&mut self) -> Result<()> {
        let r = self.resources.as_mut().context("resources missing")?;
        r.compose_prefix = true;
        let ctx = &self
            .devices
            .as_ref()
            .context("devices missing")?
            .device_context;
        if let Some(mut params) = self.globals.last_params {
            params.compose_prefix = 1;
            if self.globals.last_params != Some(params) {
                update_buffer(
                    ctx,
                    self.globals
                        .global_params_buffer
                        .as_ref()
                        .context("global params missing")?,
                    &[params],
                )?;
                self.globals.last_params = Some(params);
            }
        }
        unsafe { ctx.PSSetShaderResources(2, Some(slice::from_ref(&r.prefix_view))) };
        Ok(())
    }

    pub(super) fn prepare_batches(&mut self, batches: &[PrimitiveBatch]) -> Result<()> {
        let devices = self.devices.as_ref().context("devices missing")?;
        self.globals
            .batch_params
            .prepare(&devices.device, &devices.device_context, batches)
    }

    fn timing_mark(&mut self, index: usize) {
        if let Some(timing) = &mut self.gpu_timing {
            timing.mark(index);
        }
    }

    /// Draws `batches[range]` of `scene` from the instances uploaded for it,
    /// after [`prepare_batches`](Self::prepare_batches) of all `batches`.
    pub(super) fn draw_batches(
        &mut self,
        scene: &Scene,
        batches: &[PrimitiveBatch],
        range: Range<usize>,
    ) -> Result<()> {
        self.draw_batches_filtered(scene, batches, range, None, None)
    }

    fn draw_batches_filtered(
        &mut self,
        scene: &Scene,
        batches: &[PrimitiveBatch],
        range: Range<usize>,
        mask_filter: Option<(&[u8], u8)>,
        cached_views: Option<&[Option<[Option<ID3D11ShaderResourceView>; 1]>]>,
    ) -> Result<()> {
        if range.is_empty() {
            return Ok(());
        }
        let annotation = self
            .devices
            .as_ref()
            .and_then(|devices| devices.annotation.clone())
            .filter(|annotation| unsafe { annotation.GetStatus().as_bool() });
        if let Some(devices) = &self.devices {
            unsafe {
                devices
                    .device_context
                    .IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
                devices
                    .device_context
                    .PSSetSamplers(0, Some(slice::from_ref(&self.globals.sampler)));
            }
        }
        let mut bound_pipeline: Option<u8> = None;
        let depth_scale = self.globals.last_params.map_or(0., |p| p.depth_scale);
        let mut quad_cursor = 0;
        let mut path_cursor = 0;
        let mut tile_cursor = 0;
        for index in range {
            if let Some((masks, bit)) = mask_filter
                && bit != 0
                && (masks[index] & bit) == 0
            {
                continue;
            }
            let batch = &batches[index];
            self.globals.batch_params.active = index;
            let _annotation = annotation
                .as_ref()
                .map(|annotation| Annotation::new(annotation, HSTRING::from(batch.label())));
            let view_at = |id: AtlasTextureId| match cached_views {
                Some(views) => views[index].clone(),
                None => self.atlas.get_texture_view(id),
            };
            if depth_scale > 0. {
                match batch {
                    PrimitiveBatch::Quads(quads) => {
                        self.set_viewport_depth_range(0., 1.)?;
                        quad_cursor = quads.end as u32;
                    }
                    _ => {
                        let depth = quad_depth(quad_cursor, depth_scale);
                        self.set_viewport_depth_range(depth, depth)?;
                    }
                }
            }
            match batch {
                PrimitiveBatch::NativeViews(_) => Ok(()),
                PrimitiveBatch::Shadows(range) => {
                    let rebind = bound_pipeline != Some(0);
                    let res = self.draw_shadows_fast(range.start, range.len(), rebind);
                    if range.len() > 0 {
                        bound_pipeline = Some(0);
                    }
                    res
                }
                PrimitiveBatch::Quads(range) => {
                    let rebind = bound_pipeline != Some(1);
                    let res = self.draw_quads_fast(range.start, range.len(), rebind);
                    if range.len() > 0 {
                        bound_pipeline = Some(1);
                    }
                    res
                }
                PrimitiveBatch::Paths(range) => {
                    let tiles = |paths: &[PaintedPath]| paths.iter().map(PaintedPath::tile_count).sum::<usize>();
                    tile_cursor += tiles(&scene.paths[path_cursor..range.start]);
                    let start = tile_cursor;
                    tile_cursor += tiles(&scene.paths[range.clone()]);
                    path_cursor = range.end;
                    bound_pipeline = None;
                    self.draw_paths(start..tile_cursor)
                }
                PrimitiveBatch::Underlines(range) => {
                    let rebind = bound_pipeline != Some(2);
                    let res = self.draw_underlines_fast(range.start, range.len(), rebind);
                    if range.len() > 0 {
                        bound_pipeline = Some(2);
                    }
                    res
                }
                PrimitiveBatch::MonochromeSprites { texture_id, range } => {
                    let view = view_at(*texture_id);
                    let rebind = bound_pipeline != Some(3);
                    let drew = range.len() > 0 && view.is_some();
                    let res =
                        self.draw_monochrome_sprites_fast(view, range.start, range.len(), rebind);
                    if drew {
                        bound_pipeline = Some(3);
                    }
                    res
                }
                PrimitiveBatch::SubpixelSprites { texture_id, range } => {
                    let view = view_at(*texture_id);
                    let rebind = bound_pipeline != Some(4);
                    let drew = range.len() > 0 && view.is_some();
                    let backdrop = self.subpixel_backdrop.expected();
                    let res = if backdrop {
                        self.draw_subpixel_sprites_on_backdrop(
                            view,
                            &scene.subpixel_sprites[range.clone()],
                            range.start,
                        )
                    } else {
                        self.draw_subpixel_sprites_fast(view, range.start, range.len(), rebind)
                    };
                    if drew {
                        // Drawn against a backdrop, they leave a state of their own.
                        bound_pipeline = (!backdrop).then_some(4);
                    }
                    res
                }
                PrimitiveBatch::PolychromeSprites { texture_id, range } => {
                    let view = view_at(*texture_id);
                    let compose = self
                        .resources
                        .as_ref()
                        .is_some_and(|r| r.compose_prefix);
                    // Coverage batches blend straight alpha: see `coverage_blend`.
                    let coverage = texture_id.kind == AtlasTextureKind::Coverage;
                    let pid = if compose {
                        6
                    } else if coverage {
                        7
                    } else {
                        5
                    };
                    let rebind = bound_pipeline != Some(pid);
                    let drew = range.len() > 0 && view.is_some();
                    let res = self.draw_polychrome_sprites_fast(
                        view,
                        range.start,
                        range.len(),
                        coverage,
                        rebind,
                    );
                    if drew {
                        bound_pipeline = Some(pid);
                    }
                    res
                }
                PrimitiveBatch::Surfaces(range) => {
                    self.draw_surfaces(&scene.surfaces[range.clone()])
                }
            }
            .with_context(|| {
                format!(
                    "scene too large:\
                    {} paths, {} shadows, {} quads, {} underlines, {} mono, {} subpixel, {} poly, {} surfaces",
                    scene.paths.len(),
                    scene.shadows.len(),
                    scene.quads.len(),
                    scene.underlines.len(),
                    scene.monochrome_sprites.len(),
                    scene.subpixel_sprites.len(),
                    scene.polychrome_sprites.len(),
                    scene.surfaces.len(),
                )
            })?;
        }
        Ok(())
    }

    pub(super) fn scene_cache_event(
        &self,
        scene: &Scene,
        reused: bool,
        composed: bool,
        suffix: bool,
        prefix_batches: usize,
        batches: usize,
    ) {
        static DIAGNOSTICS: OnceLock<bool> = OnceLock::new();
        if !*DIAGNOSTICS.get_or_init(|| std::env::var_os("ARGUS_GPUI_DIAGNOSTICS").is_some()) {
            return;
        }
        static FRAMES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        static COMPOSED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        let frame = FRAMES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let changed = COMPOSED.swap(composed, std::sync::atomic::Ordering::Relaxed) != composed;
        if frame < 3 || frame.is_multiple_of(400) || changed {
            let area = self
                .resources
                .as_ref()
                .and_then(|r| r.present_dirty.as_ref())
                .map(|rects| {
                    rects
                        .iter()
                        .map(|r| (r.right - r.left) * (r.bottom - r.top))
                        .sum::<i32>()
                })
                .unwrap_or(0);
            println!(
                "{{\"event\":\"gpu-scene-cache\",\"frame\":{frame},\"revision\":{},\"animated\":{},\"reused\":{reused},\"composed\":{composed},\"suffixDrawn\":{suffix},\"prefixBatches\":{prefix_batches},\"batches\":{batches},\"dirtyArea\":{area}}}",
                scene.paint_revision,
                scene.animated_order.is_some(),
            );
        }
    }

    fn save_scene_prefix(
        &mut self,
        key: (u64, ChartBoundary, bool),
        dirty: Option<RECT>,
    ) -> Result<()> {
        let devices = self.devices.as_ref().context("devices missing")?;
        let resources = self.resources.as_mut().context("resources missing")?;
        let target = resources
            .render_target
            .as_ref()
            .context("render target missing")?;
        unsafe {
            if resources.prefix.is_none() {
                let mut desc = D3D11_TEXTURE2D_DESC::default();
                target.GetDesc(&mut desc);
                desc.BindFlags = D3D11_BIND_SHADER_RESOURCE.0 as u32;
                desc.MiscFlags = 0;
                devices
                    .device
                    .CreateTexture2D(&desc, None, Some(&mut resources.prefix))?;
                devices.device.CreateShaderResourceView(
                    resources.prefix.as_ref().context("prefix texture")?,
                    None,
                    Some(&mut resources.prefix_view),
                )?;
            }
            // CopyResource accepts a bound render target, so the copy does not
            // require changing output-merger bindings between batches.
            let prefix = resources.prefix.as_ref().context("scene prefix missing")?;
            if let Some(rect) = dirty {
                let region = D3D11_BOX {
                    left: rect.left as u32,
                    top: rect.top as u32,
                    front: 0,
                    right: rect.right as u32,
                    bottom: rect.bottom as u32,
                    back: 1,
                };
                devices.device_context.CopySubresourceRegion(
                    prefix,
                    0,
                    region.left,
                    region.top,
                    0,
                    target,
                    0,
                    Some(&region),
                );
                self.work.copy_pixels +=
                    u64::from(region.right - region.left) * u64::from(region.bottom - region.top);
            } else {
                devices.device_context.CopyResource(prefix, target);
                self.work.copy_pixels += u64::from(self.width) * u64::from(self.height);
            }
            self.work.copies += 1;
        }
        resources.prefix_key = Some(key);
        if let Some(rect) = dirty {
            if let Some(damage) = &mut resources.backdrop_damage {
                damage.add(rect);
            }
        } else {
            resources.backdrop_damage = None;
        }
        resources.prefix_generation = resources.prefix_generation.wrapping_add(1);
        Ok(())
    }
}
