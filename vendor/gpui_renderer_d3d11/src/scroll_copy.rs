//! Copy what a list scrolled from the last frame instead of drawing it again.
//!
//! A wheel glide moves a list by whole device pixels each frame
//! (`ScrollRegion`). The pixels it shows were already drawn one frame
//! earlier, one move away: a frame copies them from a copy of the last frame
//! and draws only the rows that came into view and whatever else changed.
//! `Snapshot::scrolled` matches every primitive with the last frame's to find
//! that; the result equals a complete paint of the scene.
use super::*;
use scroll_canvas::Canvas;
use windows::Win32::Foundation::E_OUTOFMEMORY;
use windows::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer};

/// How long after a list last scrolled the last frame is still kept.
pub(super) const KEEP_AFTER_SCROLL: std::time::Duration = std::time::Duration::from_secs(1);
/// How long after a list last moved compositor chart promotion stays deferred,
/// bridging sibling chart ticks that replay the scroller's cached view and
/// brief turnaround pauses during wheel direction reversals.
pub(super) const BLOCK_CHARTS_AFTER_SCROLL: std::time::Duration =
    std::time::Duration::from_millis(180);
/// More separate rectangles than this are joined: each is a scissored pass.
const MAX_PASSES: usize = 8;
/// More separate rectangles than this, once the overlapping ones are
/// joined, draw the frame the usual way: joining them down to `MAX_PASSES`
/// costs the cube of their count, and so many scattered changes leave
/// little worth copying.
const JOIN_LIMIT: usize = 64;

/// The last frame drawn while lists scroll.
pub(super) struct ScrollCopy {
    canvas: Canvas,
    /// `Frames::drawn` of the frame `canvas` holds.
    frame: u64,
    /// The primitives of that frame, all its batches.
    ink: scene_cache::Snapshot,
    /// Whether it was drawn on an opaque window background.
    opaque: bool,
    /// When a list last scrolled.
    active: std::time::Instant,
}

impl ScrollCopy {
    pub(super) fn matching_ink(&self, frame: u64, opaque: bool) -> Option<&scene_cache::Snapshot> {
        (self.frame == frame && self.opaque == opaque).then_some(&self.ink)
    }

    pub(super) fn matching_canvas(&self, frame: u64, opaque: bool) -> Option<&Canvas> {
        (self.frame == frame && self.opaque == opaque).then_some(&self.canvas)
    }
}

/// What the scroll containers of a scene did since they were last seen.
#[derive(Default)]
pub(super) struct ScrollNote {
    /// The largest container that moved by whole device pixels with at least a
    /// quarter of its clip reusable, inside whole pixels of its clip, and the move.
    candidate: Option<(RECT, (i32, i32))>,
    /// Whether any container scrolled.
    pub(super) moved: bool,
    /// Whether every whole-pixel move jumped past the reusable clip fraction.
    overshot: bool,
}

pub(super) fn scroll_blocks_charts_at(
    moved: bool,
    until: &mut Option<std::time::Instant>,
    now: std::time::Instant,
) -> bool {
    if moved {
        *until = Some(now + BLOCK_CHARTS_AFTER_SCROLL);
        true
    } else if until.is_some_and(|deadline| now < deadline) {
        true
    } else {
        *until = None;
        false
    }
}

fn scroll_offset_changed(region: &ScrollRegion, old: Option<&ScrollRegion>) -> bool {
    old.map(|region| region.offset).unwrap_or_default() != region.offset
}

fn canvas_allocated(result: windows::core::Result<()>) -> windows::core::Result<bool> {
    match result {
        Ok(()) => Ok(true),
        Err(error) if error.code() == E_OUTOFMEMORY => Ok(false),
        Err(error) => Err(error),
    }
}

fn area(rect: &RECT) -> u64 {
    (rect.right - rect.left).max(0) as u64 * (rect.bottom - rect.top).max(0) as u64
}

fn union(a: &RECT, b: &RECT) -> RECT {
    RECT {
        left: a.left.min(b.left),
        top: a.top.min(b.top),
        right: a.right.max(b.right),
        bottom: a.bottom.max(b.bottom),
    }
}

pub(super) fn contains(outer: &RECT, inner: &RECT) -> bool {
    outer.left <= inner.left
        && outer.top <= inner.top
        && outer.right >= inner.right
        && outer.bottom >= inner.bottom
}

/// Adds `rect` to `rects`, joined with each one whose bounds together cover
/// little more than the two: cells of a row, a rectangle and one inside it.
/// Rows of a list span the same columns, and a strip down its edge touches
/// them all: joining those (`merge_damage` would) draws the whole list.
///
/// No two listed rectangles join, so one inside a listed rectangle adds
/// nothing, and one holding others replaces them without looking again at
/// those before: a glyph inside its row's rectangle costs one pass, not one
/// per rectangle listed.
fn add_joined(rects: &mut Vec<RECT>, mut rect: RECT) {
    let mut index = 0;
    while index < rects.len() {
        let other = rects[index];
        if contains(&other, &rect) {
            return;
        }
        if contains(&rect, &other) {
            rects.swap_remove(index);
            continue;
        }
        let joined = union(&rect, &other);
        if area(&joined) * 8 <= (area(&rect) + area(&other)) * 9 {
            rects.swap_remove(index);
            rect = joined;
            index = 0;
        } else {
            index += 1;
        }
    }
    rects.push(rect);
}

/// Joins `rects` until at most `limit` remain, each time the two whose
/// bounds add the least area.
fn join(rects: &mut Vec<RECT>, limit: usize) {
    while rects.len() > limit {
        let mut best = (0, 1, u64::MAX);
        for i in 0..rects.len() {
            for j in i + 1..rects.len() {
                let cost = area(&union(&rects[i], &rects[j]))
                    .saturating_sub(area(&rects[i]) + area(&rects[j]));
                if cost < best.2 {
                    best = (i, j, cost);
                }
            }
        }
        let joined = union(&rects[best.0], &rects[best.1]);
        rects.swap_remove(best.1);
        rects.swap_remove(best.0);
        add_joined(rects, joined);
    }
}

/// The passes that draw `damage`: its rectangles joined to at most
/// `MAX_PASSES`. `None` when more than `JOIN_LIMIT` stay apart, found before
/// paying for the rest.
fn damage_passes(damage: impl IntoIterator<Item = RECT>) -> Option<Vec<RECT>> {
    let mut passes = Vec::new();
    for rect in damage {
        add_joined(&mut passes, rect);
        if passes.len() > JOIN_LIMIT {
            return None;
        }
    }
    // Raster area costs more than passes: eight beat three and sixteen
    // on the software rasterizer.
    join(&mut passes, MAX_PASSES);
    Some(passes)
}

impl D3D11Renderer {
    /// Let row copies run before an active chart tree claims the scrolling
    /// viewport as a backdrop patch. Only a rendered frame advances the offsets.
    pub(super) fn scroll_moved(&self, scene: &Scene) -> bool {
        scene.scroll_regions.iter().any(|region| {
            let previous = self.scroll_seen.get(&region.id).map(|(old, _)| old);
            scroll_offset_changed(region, previous)
        })
    }

    /// Compares the scroll containers of `scene` with those last seen.
    pub(super) fn note_scroll(&mut self, scene: &Scene) -> ScrollNote {
        self.scroll_seq = self.scroll_seq.wrapping_add(1);
        let seq = self.scroll_seq;
        let mut note = ScrollNote::default();
        let mut best = 0;
        for region in &scene.scroll_regions {
            let previous = self.scroll_seen.insert(region.id, (*region, seq));
            if !scroll_offset_changed(region, previous.as_ref().map(|(old, _)| old)) {
                continue;
            }
            note.moved = true;
            let Some((old, _)) = previous else {
                continue;
            };
            let dx = region.offset.x.0 - old.offset.x.0;
            let dy = region.offset.y.0 - old.offset.y.0;
            let by = (dx.round() as i32, dy.round() as i32);
            if old.clip != region.clip
                || (dx - by.0 as f32).abs() > 1e-3
                || (dy - by.1 as f32).abs() > 1e-3
            {
                continue;
            }
            // The pixels whose centers the clip holds, wholly.
            let c = region.clip;
            let clip = RECT {
                left: (c.left().0.ceil() as i32).max(0),
                top: (c.top().0.ceil() as i32).max(0),
                right: (c.right().0.floor() as i32).min(self.width as i32),
                bottom: (c.bottom().0.floor() as i32).min(self.height as i32),
            };
            let copied_probe = RECT {
                left: clip.left.max(clip.left + by.0),
                top: clip.top.max(clip.top + by.1),
                right: clip.right.min(clip.right + by.0),
                bottom: clip.bottom.min(clip.bottom + by.1),
            };
            // Rapid scrolling that leaves less than a quarter of `clip` reusable
            // already exceeds the 3/4 redraw threshold on the newly exposed strip
            // alone; flag it before snapshotting or copying full-window textures.
            if copied_probe.left < copied_probe.right
                && copied_probe.top < copied_probe.bottom
                && area(&copied_probe) * 4 >= area(&clip)
            {
                if area(&clip) > best {
                    best = area(&clip);
                    note.candidate = Some((clip, by));
                    note.overshot = false;
                }
            } else if note.candidate.is_none() && area(&clip) > 0 {
                note.overshot = true;
            }
        }
        if self.scroll_seen.len() > 256 {
            // Replayed cached views omit non-moving scroll containers from
            // `scene.scroll_regions`; retain recently seen ids across replays.
            self.scroll_seen
                .retain(|_, (_, last_seq)| seq.wrapping_sub(*last_seq) <= 512);
        }
        note
    }

    /// Draws `scene` from the kept copy of the last frame when a list only
    /// scrolled: false, having drawn nothing, when that is not possible or
    /// would not draw much less than the usual way.
    pub(super) fn render_scrolled(
        &mut self,
        scene: &Scene,
        batches: &[PrimitiveBatch],
        background_appearance: WindowBackgroundAppearance,
        note: &ScrollNote,
        report: &mut FrameReport,
    ) -> Result<bool> {
        static ENABLED: OnceLock<bool> = OnceLock::new();
        if !*ENABLED.get_or_init(|| std::env::var_os("ARGUS_GPUI_DISABLE_SCROLL_COPY").is_none()) {
            return Ok(false);
        }
        let Some((clip, by)) = note.candidate else {
            return Ok(false);
        };
        let (width, height) = (self.width, self.height);
        let opaque = matches!(background_appearance, WindowBackgroundAppearance::Opaque);
        let r = self.resources.as_mut().context("resources missing")?;
        if r.scroll_copy
            .as_ref()
            .is_none_or(|c| c.frame != r.frames.drawn || c.opaque != opaque)
        {
            return Ok(false);
        }
        let Some(now) = r.snapshot(scene, batches) else {
            return Ok(false);
        };
        let (Some(copy), scratch) = (&r.scroll_copy, &mut r.scroll_scratch) else {
            r.recycle(Some(now));
            return Ok(false);
        };
        let Some(plan) =
            now.scrolled_with_scratch(&copy.ink, clip, by, width, height, &self.fresh, scratch)
        else {
            r.recycle(Some(now));
            return Ok(false);
        };
        report.step("scrollMatch");
        let Some(damage) = damage_passes(plan.damage) else {
            r.recycle(Some(now));
            return Ok(false);
        };
        let drawn: u64 = damage.iter().map(area).sum();
        // The usual way draws the whole clip at least.
        if drawn * 4 > area(&clip) * 3 {
            r.recycle(Some(now));
            return Ok(false);
        }
        let clear_color = if opaque { [1.0f32; 4] } else { [0.0f32; 4] };
        r.compose_prefix = false;
        let stale = r.frames.stale();
        let copied = plan.copied;
        self.pre_draw(&clear_color, Base::Keep)?;
        {
            let devices = self.devices.as_ref().context("devices missing")?;
            let r = self.resources.as_ref().context("resources missing")?;
            let target = r.render_target.as_ref().context("render target missing")?;
            let canvas = &r.scroll_copy.as_ref().context("scroll copy")?.canvas;
            let ctx = &devices.device_context;
            // Inside the clip every pixel is copied or drawn again, including
            // the strip the scroll uncovered. Restore only outside it.
            let stale: &[RECT] = match &stale {
                Damage::Full => &[RECT {
                    left: 0,
                    top: 0,
                    right: width as i32,
                    bottom: height as i32,
                }],
                Damage::Rects(rects) => rects,
            };
            for &rect in stale {
                for piece in subtract_rect(rect, clip) {
                    canvas.restore(ctx, target, piece, (0, 0), &mut self.work);
                }
            }
            canvas.restore(
                ctx,
                target,
                RECT {
                    left: copied.left - by.0,
                    top: copied.top - by.1,
                    right: copied.right - by.0,
                    bottom: copied.bottom - by.1,
                },
                by,
                &mut self.work,
            );
        }
        report.step("scrollCopy");
        if !damage.is_empty() {
            report.local = self.draw_region(scene, batches, &damage, &clear_color, report)?;
        }
        // What changed from the last frame, now also in the kept copy.
        let mut change = Damage::NONE;
        change.add(copied);
        for rect in &damage {
            change.add(*rect);
        }
        let before_save = self.work.copy_pixels;
        {
            let devices = self.devices.as_ref().context("devices missing")?;
            let r = self.resources.as_mut().context("resources missing")?;
            let target = r.render_target.as_ref().context("render target missing")?;
            let canvas = &mut r.scroll_copy.as_mut().context("scroll copy")?.canvas;
            if let Damage::Rects(rects) = &change {
                let save = if canvas.advance(clip, by) {
                    &damage
                } else {
                    rects
                };
                canvas.save(&devices.device_context, target, save, &mut self.work);
            }
        }
        if chart_composition::diagnostics() {
            println!(
                "{{\"event\":\"gpu-scroll-copy\",\"moved\":{},\"by\":[{},{}],\"copiedPixels\":{},\"drawnPixels\":{drawn},\"passes\":{},\"changePixels\":{},\"savedPixels\":{}}}",
                plan.moved,
                by.0,
                by.1,
                area(&copied),
                damage.len(),
                change.pixels(width, height),
                self.work.copy_pixels - before_save,
            );
        }
        report.path = "scrolled";
        report.reused = true;
        report.repaired_pixels = drawn;
        let revision = scene.paint_revision;
        let r = self.resources.as_mut().context("resources missing")?;
        let suffix = r.suffix_snapshot.take();
        r.recycle(suffix);
        r.suffix_damage = None;
        r.streak = false;
        r.frames.drew(change);
        r.present_dirty = present_regions(true, &r.frames.unpresented);
        let drawn_frame = r.frames.drawn;
        let old = r.last.replace(Last::Scrolled {
            revision,
            opaque,
            frame: drawn_frame,
        });
        if let Some(Last::Whole { ink, .. }) = old {
            r.recycle(ink);
        }
        let old = r.scroll_copy.as_mut().map(|copy| {
            copy.frame = drawn_frame;
            copy.active = std::time::Instant::now();
            std::mem::replace(&mut copy.ink, now)
        });
        r.recycle(old);
        self.scene_cache_event(scene, true, false, false, 0, batches.len());
        Ok(true)
    }

    /// After a frame drawn the usual way: keeps a copy of it while lists
    /// scroll, for the next frame to copy moved pixels from.
    pub(super) fn keep_scroll_copy(
        &mut self,
        scene: &Scene,
        batches: &[PrimitiveBatch],
        background_appearance: WindowBackgroundAppearance,
        note: &ScrollNote,
        only: Option<RECT>,
    ) -> Result<()> {
        let software = self.uses_software_device();
        let devices = self.devices.as_ref().context("devices missing")?;
        let r = self.resources.as_mut().context("resources missing")?;
        let opaque = matches!(background_appearance, WindowBackgroundAppearance::Opaque);
        let now = std::time::Instant::now();
        if r.scroll_copy_retry_at.is_some_and(|at| now < at) {
            return Ok(());
        }
        r.scroll_copy_retry_at = None;
        let previous = r.scroll_copy.take();
        if note.moved && note.overshot && only.is_none() {
            if let Some(mut copy) = previous {
                let old_ink = std::mem::take(&mut copy.ink);
                r.recycle(Some(old_ink));
                copy.frame = 0;
                copy.active = now;
                r.scroll_copy = Some(copy);
            }
            return Ok(());
        }
        // Keep an active copy through `KEEP_AFTER_SCROLL` even when a sibling
        // view redraws while the scroll container's cached view replays
        // (`scene.scroll_regions` is empty on replayed frames).
        let active = if note.moved {
            Some(now)
        } else {
            previous
                .as_ref()
                .map(|c| c.active)
                .filter(|at| now.duration_since(*at) < KEEP_AFTER_SCROLL)
        };
        // A frame shown only in part leaves other pixels of the render
        // target unknown. When `render_whole` already snapshotted this exact
        // revision, clone its contiguous buffers instead of walking `batches` again.
        let ink = match (active, only) {
            (Some(_), None) => match &r.last {
                Some(Last::Whole {
                    revision,
                    opaque: was_opaque,
                    ink: Some(whole),
                }) if scene.paint_revision != 0
                    && *revision == scene.paint_revision
                    && *was_opaque == opaque =>
                {
                    let mut copy = r.spare.pop().unwrap_or_default();
                    copy.clone_from(whole);
                    Some(copy)
                }
                _ => r.snapshot(scene, batches),
            },
            _ => None,
        };
        let (Some(active), Some(ink)) = (active, ink) else {
            r.recycle(previous.map(|copy| copy.ink));
            return Ok(());
        };
        // The preceding complete frame already has every pixel outside the
        // reported damage. A pooled texture after a large jump has frame 0.
        let current = previous.as_ref().is_some_and(|copy| {
            copy.frame != 0 && copy.frame + 1 == r.frames.drawn && copy.opaque == opaque
        });
        let mut canvas = match previous {
            Some(copy) => {
                r.recycle(Some(copy.ink));
                copy.canvas
            }
            None => unsafe {
                let target = r.render_target.as_ref().context("render target missing")?;
                let mut desc = D3D11_TEXTURE2D_DESC::default();
                target.GetDesc(&mut desc);
                desc.BindFlags = D3D11_BIND_SHADER_RESOURCE.0 as u32;
                desc.MiscFlags = 0;
                let mut canvas = None;
                if !canvas_allocated(devices.device.CreateTexture2D(
                    &desc,
                    None,
                    Some(&mut canvas),
                ))? {
                    // The frame is already complete. Present it and give the
                    // device time to free memory before requesting another copy.
                    r.scroll_copy_retry_at = Some(now + KEEP_AFTER_SCROLL);
                    r.recycle(Some(ink));
                    return Ok(());
                }
                let canvas = canvas.context("scroll copy texture")?;
                // A static page can stop requesting frames before the deadline.
                arm_scroll_copy_timer(self.hwnd, KEEP_AFTER_SCROLL);
                if chart_composition::diagnostics() {
                    let bytes = u64::from(desc.Width) * u64::from(desc.Height) * 4;
                    println!(
                        "{{\"event\":\"gpu-scroll-texture\",\"action\":\"create\",\"bytes\":{bytes}}}"
                    );
                }
                Canvas::new(canvas)
            },
        };
        let target = r.render_target.as_ref().context("render target missing")?;
        let full = u64::from(self.width) * u64::from(self.height);
        let before_save = self.work.copy_pixels;
        // On WARP, copy only what changed since the last present, including
        // the latest draw. Hardware does better with a single transfer and
        // an unrotated texture for the next scroll after a pause.
        if software
            && current
            && r.present_dirty.is_some()
            && let Damage::Rects(rects) = &r.frames.unpresented
            && rects.len() <= MAX_PASSES
            && rects.iter().map(area).sum::<u64>() * 4 <= full * 3
        {
            canvas.save(&devices.device_context, target, rects, &mut self.work);
        } else {
            unsafe { devices.device_context.CopyResource(&canvas.texture, target) };
            canvas = Canvas::new(canvas.texture);
            self.work.copies += 1;
            self.work.copy_pixels += full;
        }
        if chart_composition::diagnostics() {
            println!(
                "{{\"event\":\"gpu-scroll-refresh\",\"fullPixels\":{full},\"savedPixels\":{}}}",
                self.work.copy_pixels - before_save,
            );
        }
        r.scroll_copy = Some(ScrollCopy {
            canvas,
            frame: r.frames.drawn,
            ink,
            opaque,
            active,
        });
        Ok(())
    }

    pub(super) fn release_expired_scroll_copy(&mut self, now: std::time::Instant) {
        if let Some(r) = self.resources.as_mut()
            && r.scroll_copy
                .as_ref()
                .is_some_and(|copy| now.duration_since(copy.active) >= KEEP_AFTER_SCROLL)
            && let Some(copy) = r.scroll_copy.take()
        {
            r.recycle(Some(copy.ink));
            if chart_composition::diagnostics() {
                println!("{{\"event\":\"gpu-scroll-texture\",\"action\":\"expire\"}}");
            }
        }
    }

    pub fn on_scroll_copy_timer(&mut self, now: std::time::Instant) {
        self.release_expired_scroll_copy(now);
        if let Some(copy) = self.resources.as_ref().and_then(|r| r.scroll_copy.as_ref()) {
            let remaining = KEEP_AFTER_SCROLL.saturating_sub(now.duration_since(copy.active));
            arm_scroll_copy_timer(self.hwnd, remaining);
        } else {
            // The last active scroll is over, even if an intervening draw
            // already dropped the canvas. Keep only the next frame's working
            // set of snapshots, in the order in which snapshot() takes them.
            if let Some(r) = &mut self.resources {
                r.scroll_scratch = Default::default();
                let needed = if matches!(r.last, Some(Last::Cached { .. })) {
                    2
                } else {
                    1
                };
                let excess = r.spare.len().saturating_sub(needed);
                r.spare.drain(..excess);
            }
            // A hidden, resized or redrawn window may already have released
            // the copy. In every case this timer stops without painting a frame.
            unsafe {
                let _ = KillTimer(Some(self.hwnd), crate::SCROLL_COPY_TIMER_ID);
            }
        }
    }
}

fn arm_scroll_copy_timer(hwnd: HWND, delay: std::time::Duration) {
    let millis = delay.as_millis().clamp(1, u128::from(u32::MAX)) as u32;
    unsafe { SetTimer(Some(hwnd), crate::SCROLL_COPY_TIMER_ID, millis, None) };
}

#[cfg(test)]
mod tests {
    use super::{
        BLOCK_CHARTS_AFTER_SCROLL, E_OUTOFMEMORY, JOIN_LIMIT, MAX_PASSES, RECT, add_joined,
        canvas_allocated, contains, damage_passes, scroll_blocks_charts_at, scroll_offset_changed,
    };
    use gpui::{Bounds, ScaledPixels, ScrollRegion, point, size};

    fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT {
            left,
            top,
            right,
            bottom,
        }
    }

    #[test]
    fn a_rectangle_inside_a_listed_one_adds_nothing_and_one_around_others_replaces_them() {
        let mut rects = vec![rect(0, 0, 100, 20), rect(0, 60, 100, 80)];
        add_joined(&mut rects, rect(10, 4, 30, 16));
        assert_eq!(rects, vec![rect(0, 0, 100, 20), rect(0, 60, 100, 80)]);
        add_joined(&mut rects, rect(0, 50, 120, 90));
        assert_eq!(rects, vec![rect(0, 0, 100, 20), rect(0, 50, 120, 90)]);
        // Two that nearly cover their bounds still join.
        add_joined(&mut rects, rect(100, 0, 110, 20));
        assert_eq!(rects, vec![rect(0, 50, 120, 90), rect(0, 0, 110, 20)]);
    }

    #[test]
    fn scattered_damage_past_the_limit_draws_the_usual_way() {
        // Glyphs of rows a pixel apart from where the copy shows them: one
        // rectangle each, none worth joining with the next.
        let glyphs = |rows: i32| {
            (0..rows).flat_map(|row| {
                (0..40).map(move |column| {
                    let (x, y) = (column * 30, row * 30);
                    rect(x, y, x + 8, y + 12)
                })
            })
        };
        assert!(damage_passes(glyphs(100)).is_none());
        // The same glyphs in the strip that came into view, listed after it
        // (`Snapshot::scrolled` lists the strip first): one pass.
        let strip = rect(0, 0, 1200, 3000);
        assert_eq!(
            damage_passes(std::iter::once(strip).chain(glyphs(100))),
            Some(vec![strip])
        );
        // One row of forty stays under the limit, joined to a few passes
        // that hold every glyph.
        let row: Vec<RECT> = glyphs(1).collect();
        assert!(row.len() <= JOIN_LIMIT);
        let passes = damage_passes(row.clone()).expect("within the limit");
        assert!(passes.len() <= MAX_PASSES);
        assert!(
            row.iter()
                .all(|glyph| passes.iter().any(|pass| contains(pass, glyph)))
        );
    }

    #[test]
    fn missing_scroll_memory_keeps_the_drawn_frame_and_device_loss_propagates() {
        use windows::Win32::Graphics::Dxgi::DXGI_ERROR_DEVICE_REMOVED;
        use windows::core::Error;

        assert!(canvas_allocated(Ok(())).unwrap());
        assert!(!canvas_allocated(Err(Error::from_hresult(E_OUTOFMEMORY))).unwrap());
        let lost = Error::from_hresult(DXGI_ERROR_DEVICE_REMOVED);
        assert_eq!(
            canvas_allocated(Err(lost)).unwrap_err().code(),
            DXGI_ERROR_DEVICE_REMOVED
        );
    }

    #[test]
    fn scrolling_preempts_the_chart_tree_until_the_offset_settles() {
        let region = |x, w, offset| ScrollRegion {
            id: 1,
            clip: Bounds::new(
                point(ScaledPixels(x), ScaledPixels(0.)),
                size(ScaledPixels(w), ScaledPixels(100.)),
            ),
            offset: point(ScaledPixels(0.), ScaledPixels(offset)),
        };
        let table = region(0., 140., 0.);
        let scrolled = region(0., 140., -2.);
        assert!(!scroll_offset_changed(&table, None));
        assert!(scroll_offset_changed(&scrolled, Some(&table)));
        assert!(!scroll_offset_changed(&scrolled, Some(&scrolled)));
        let sidebar = region(140., 60., 0.);
        let shifted = region(140., 60., -2.);
        assert!(scroll_offset_changed(&shifted, Some(&sidebar)));
        assert!(scroll_offset_changed(&shifted, None));
        assert!(!scroll_offset_changed(&shifted, Some(&shifted)));

        let start = std::time::Instant::now();
        let mut until = None;
        assert!(!scroll_blocks_charts_at(false, &mut until, start));
        assert!(scroll_blocks_charts_at(true, &mut until, start));
        // Replayed sibling frames and brief reversal pauses stay blocked until the settle window ends.
        let mid = start + BLOCK_CHARTS_AFTER_SCROLL / 2;
        assert!(scroll_blocks_charts_at(false, &mut until, mid));
        // Another scroll frame extends the deadline from `mid`.
        assert!(scroll_blocks_charts_at(true, &mut until, mid));
        assert!(scroll_blocks_charts_at(
            false,
            &mut until,
            start + BLOCK_CHARTS_AFTER_SCROLL
        ));
        assert!(!scroll_blocks_charts_at(
            false,
            &mut until,
            mid + BLOCK_CHARTS_AFTER_SCROLL
        ));
        assert!(until.is_none());
    }
}
