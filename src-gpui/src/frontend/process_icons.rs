//! One icon owner for the displayed snapshot, shared by tables and details.
use super::{Desktop, model};
use argus_core::ProcessRow;
use argus_view_logic::{process_icon::Source, views::ProcessView};
use gpui_kit::gpui::{
    AnyWindowHandle, App, Image, ImageFormat, Subscription, Window, WindowVisibility,
};
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    hash::{DefaultHasher, Hash, Hasher},
    rc::Rc,
    sync::{Arc, Weak},
};

/// Maximum decoded `Image` / GPU atlas entries retained while the main window
/// is visible (~3–4 full viewports of unique icons during rapid scrolling).
const MAX_DECODED_VISIBLE: usize = 128;

/// Decoded `Image` assets kept in CPU RAM immediately upon hiding or
/// minimizing, while their GPU/WARP `DirectXAtlas` tiles are dropped at once
/// so `Polychrome` texture pages can be reclaimed by `IDXGIDevice3::Trim()`.
/// Restoring the window re-uploads those visible icons on frame 1 without
/// waiting for async PNG decoding.
const MAX_DECODED_HIDDEN: usize = 24;

#[derive(Clone, Copy, Default)]
pub(super) struct Picture {
    pub id: Option<u32>,
    pub glyph: Option<&'static str>,
}

fn task_glyph(p: &ProcessRow) -> Option<&'static str> {
    let units = &p.subprocess.as_ref()?.work_units;
    let first = units.first()?.kind;
    if units.iter().any(|unit| unit.kind != first) {
        return None;
    }
    if p.web_view.is_none() && !p.name.eq_ignore_ascii_case("msedge.exe") {
        return None;
    }
    match first {
        1001..=1004 | 1010 | 1011 | 1018 => Some("ServicesIcon"),
        1005..=1007 | 1014..=1017 | 1022 => Some("DocumentIcon"),
        1008 | 1009 | 1020 => Some("NoteIcon"),
        1012 | 1013 => Some("GaugeIcon"),
        1019 => Some("UtilityIcon"),
        1021 => Some("ChipIcon"),
        1023 | 1024 => Some("AppIcon"),
        _ => None,
    }
}

impl Desktop {
    pub(super) fn row_picture(&self, row: &model::Row, pixels: f32) -> Picture {
        if let Some((window, p)) = row.window() {
            if let Some(image) = p.artwork.as_ref().and_then(|a| a.window(window.handle)) {
                return Picture {
                    id: Some(image.select(self.nav.palette.dark, pixels)),
                    glyph: None,
                };
            }
            return self.process_picture(p, pixels);
        }
        let Some(p) = row.primary_process() else {
            return Picture::default();
        };
        if row.depth > 0
            && self.process.view == ProcessView::Apps
            && row.member_count() == 1
            && let Some(glyph) = task_glyph(p)
        {
            return Picture {
                id: None,
                glyph: Some(glyph),
            };
        }
        self.process_picture(p, pixels)
    }

    pub(super) fn process_picture(&self, p: &ProcessRow, pixels: f32) -> Picture {
        self.source_picture(&Source::of(p), pixels, false)
    }

    pub(super) fn source_picture(&self, source: &Source, pixels: f32, grouped: bool) -> Picture {
        let many = source.service_pid.is_some_and(|pid| {
            grouped
                || self
                    .net_lists
                    .services
                    .as_ref()
                    .and_then(|list| list.hosted.get(&u64::from(pid)))
                    .is_some_and(|names| names.len() > 1)
        });
        Picture {
            id: if many {
                None
            } else {
                source.select(self.nav.palette.dark, pixels)
            },
            glyph: if many {
                Some("ServiceHostIcon")
            } else if source.service_pid.is_some() {
                Some("SettingsIcon")
            } else if source.kernel {
                Some("KernelIcon")
            } else {
                None
            },
        }
    }
}

struct Entry {
    // Pin the core's PNG while a paused or hidden snapshot can still show it.
    png: Arc<[u8]>,
    png_hash: u64,
    image: Option<Arc<Image>>,
    last_used: u64,
}

#[derive(Default)]
struct Inner {
    entries: HashMap<u32, Entry>,
    /// Deduplicates `Arc<Image>` across icon IDs whose PNG bytes match, avoiding
    /// duplicate PNG byte copies and premature `remove_asset` collisions.
    shared_images: HashMap<u64, Weak<Image>>,
    /// Active `Entry::image` count per `Image::id()`.
    image_refs: HashMap<u64, usize>,
    clock: u64,
    main_window: Option<AnyWindowHandle>,
    hidden: bool,
    dropped_atlas_while_hidden: bool,
}

fn hash_png(bytes: &[u8]) -> u64 {
    let mut hasher = DefaultHasher::new();
    bytes.hash(&mut hasher);
    hasher.finish()
}

fn evict_decoded(image: Arc<Image>, window: &mut Window, cx: &mut App) {
    // Decoded assets and atlas tiles have separate ownership in GPUI.
    // A pending load has no tiles; removing the asset cancels it.
    let rendered = image.clone().get_render_image(window, cx);
    image.remove_asset(cx);
    if let Some(rendered) = rendered {
        cx.drop_image(rendered, Some(window));
    }
}

impl Inner {
    fn release_image_ref(&mut self, image: Arc<Image>, window: &mut Window, cx: &mut App) {
        let id = image.id();
        let still_referenced = match self.image_refs.get_mut(&id) {
            Some(count) if *count > 1 => {
                *count -= 1;
                true
            }
            Some(_) => {
                self.image_refs.remove(&id);
                false
            }
            None => false,
        };
        if !still_referenced {
            self.shared_images.retain(|_, weak| weak.strong_count() > 0);
            evict_decoded(image, window, cx);
        }
    }

    /// Evicts LRU decoded icons down to `max_decoded`. When `drop_kept_atlas`
    /// is set (hidden/minimized), also drops the main window's GPU/WARP sprite
    /// atlas tiles for the kept MRU icons while preserving their decoded
    /// `RenderImage` in CPU RAM for flicker-free restore.
    fn enforce_budget(
        &mut self,
        max_decoded: usize,
        drop_kept_atlas: bool,
        window: &mut Window,
        cx: &mut App,
    ) {
        let mut decoded: Vec<(u64, u32)> = self
            .entries
            .iter()
            .filter_map(|(&id, entry)| entry.image.as_ref().map(|_| (entry.last_used, id)))
            .collect();
        if decoded.len() <= max_decoded && !drop_kept_atlas {
            return;
        }
        decoded.sort_unstable_by_key(|a| std::cmp::Reverse(a.0));
        let keep = decoded.len().min(max_decoded);
        for &(_, id) in &decoded[keep..] {
            if let Some(image) = self.entries.get_mut(&id).and_then(|e| e.image.take()) {
                if drop_kept_atlas {
                    self.dropped_atlas_while_hidden = true;
                }
                self.release_image_ref(image, window, cx);
            }
        }
        if drop_kept_atlas {
            for &(_, id) in &decoded[..keep] {
                if let Some(image) = self.entries.get(&id).and_then(|e| e.image.as_ref())
                    && let Some(rendered) = image.clone().get_render_image(window, cx)
                {
                    let _ = window.drop_image(rendered);
                    self.dropped_atlas_while_hidden = true;
                }
            }
        }
    }

    fn on_visibility(&mut self, visibility: WindowVisibility, window: &mut Window, cx: &mut App) {
        let is_hidden = visibility == WindowVisibility::Hidden;
        if is_hidden == self.hidden {
            return;
        }
        self.hidden = is_hidden;
        if is_hidden {
            let flyout_open = crate::shell::flyout_open();
            self.enforce_budget(MAX_DECODED_HIDDEN, !flyout_open, window, cx);
            crate::memory_pressure::decommit_unused_heaps();
        } else if std::mem::take(&mut self.dropped_atlas_while_hidden) {
            window.invalidate_render_cache();
        }
    }
}

#[derive(Default)]
pub(super) struct ProcessIcons {
    inner: Rc<RefCell<Inner>>,
    _visibility: Option<Subscription>,
}

impl ProcessIcons {
    pub fn synchronize(
        &mut self,
        ids: HashSet<u32>,
        mut load: impl FnMut(u32) -> Option<Arc<[u8]>>,
        window: &mut Window,
        cx: &mut App,
    ) {
        if self._visibility.is_none() {
            let shared = self.inner.clone();
            self._visibility = Some(window.observe_window_visibility(
                move |visibility, window, cx| {
                    if let Ok(mut inner) = shared.try_borrow_mut() {
                        inner.on_visibility(visibility, window, cx);
                    }
                },
            ));
        }
        let mut inner = self.inner.borrow_mut();
        inner.main_window = Some(window.window_handle());
        let mut removed_images = Vec::new();
        inner.entries.retain(|id, entry| {
            if ids.contains(id) {
                return true;
            }
            if let Some(image) = entry.image.take() {
                removed_images.push(image);
            }
            false
        });
        for image in removed_images {
            inner.release_image_ref(image, window, cx);
        }
        for id in ids {
            if let std::collections::hash_map::Entry::Vacant(entry) = inner.entries.entry(id)
                && let Some(png) = load(id)
            {
                let png_hash = hash_png(&png);
                entry.insert(Entry {
                    png,
                    png_hash,
                    image: None,
                    last_used: 0,
                });
            }
        }
        let visible = window.is_visible();
        inner.hidden = !visible;
        if visible {
            inner.enforce_budget(MAX_DECODED_VISIBLE, false, window, cx);
        } else {
            let flyout_open = crate::shell::flyout_open();
            inner.enforce_budget(MAX_DECODED_HIDDEN, !flyout_open, window, cx);
        }
        let reserve = inner.entries.len() + 64;
        if inner.entries.capacity() > reserve * 2 {
            inner.entries.shrink_to(reserve);
        }
        inner
            .shared_images
            .retain(|_, weak| weak.strong_count() > 0);
        if inner.shared_images.capacity() > reserve * 2 {
            inner.shared_images.shrink_to(reserve);
        }
        if inner.image_refs.capacity() > reserve * 2 {
            inner.image_refs.shrink_to(reserve);
        }
    }

    /// Drops all remaining decoded `Image` and `RenderImage` buffers once the
    /// window has stayed hidden past `memory.releaseHidden` (`PNG` sources remain
    /// pinned for exited-free restore). Uses `window` directly when already
    /// executing inside `main_window`'s update callback.
    pub fn release_hidden(&mut self, window: Option<&mut Window>, cx: &mut App) {
        let handle = self.inner.borrow().main_window;
        let Some(handle) = handle else {
            return;
        };
        if let Some(window) = window.filter(|window| window.window_handle() == handle) {
            if let Ok(mut inner) = self.inner.try_borrow_mut() {
                inner.enforce_budget(0, true, window, cx);
            }
            return;
        }
        let shared = self.inner.clone();
        let _ = handle.update(cx, |_, window, cx| {
            if let Ok(mut inner) = shared.try_borrow_mut() {
                inner.enforce_budget(0, true, window, cx);
            }
        });
    }

    pub fn get(&mut self, id: u32) -> Option<Arc<Image>> {
        let mut inner = self.inner.borrow_mut();
        inner.clock = inner.clock.wrapping_add(1);
        let tick = inner.clock;
        let Inner {
            entries,
            shared_images,
            image_refs,
            ..
        } = &mut *inner;
        let entry = entries.get_mut(&id)?;
        entry.last_used = tick;
        if let Some(existing) = &entry.image {
            return Some(existing.clone());
        }
        let image = match shared_images
            .get(&entry.png_hash)
            .and_then(Weak::upgrade)
            .filter(|img| img.bytes() == entry.png.as_ref())
        {
            Some(shared) => shared,
            None => {
                let created = Arc::new(Image::from_bytes(ImageFormat::Png, entry.png.to_vec()));
                shared_images.insert(entry.png_hash, Arc::downgrade(&created));
                created
            }
        };
        *image_refs.entry(image.id()).or_insert(0) += 1;
        entry.image = Some(image.clone());
        Some(image)
    }

    pub fn len(&self) -> usize {
        self.inner.borrow().entries.len()
    }

    pub(super) fn retained(&self) -> argus_core::diagnostics::memory::Estimate {
        use argus_core::diagnostics::memory::Estimate;
        let inner = self.inner.borrow();
        let mut size = Estimate::map(&inner.entries);
        size.bytes +=
            Estimate::map(&inner.shared_images).bytes + Estimate::map(&inner.image_refs).bytes;
        size.bytes += inner.entries.values().map(|e| e.png.len()).sum::<usize>()
            + inner
                .shared_images
                .values()
                .filter_map(Weak::upgrade)
                .map(|i| i.bytes.len())
                .sum::<usize>();
        size
    }

    pub(super) fn memory_snapshot(&self, cx: &App) -> serde_json::Value {
        let inner = self.inner.borrow();
        let mut sources = HashSet::new();
        let mut images = HashSet::new();
        let mut decoded = HashSet::new();
        let (mut source_bytes, mut encoded_bytes, mut decoded_bytes) = (0, 0, 0);
        for entry in inner.entries.values() {
            if sources.insert(entry.png.as_ptr()) {
                source_bytes += entry.png.len();
            }
            if let Some(image) = &entry.image
                && images.insert(Arc::as_ptr(image))
            {
                encoded_bytes += image.bytes.len();
                if let Some(rendered) = image.cached_render_image(cx)
                    && decoded.insert(rendered.id)
                {
                    decoded_bytes += (0..rendered.frame_count())
                        .filter_map(|i| rendered.as_bytes(i))
                        .map(<[u8]>::len)
                        .sum::<usize>();
                }
            }
        }
        serde_json::json!({
            "entries":inner.entries.len(), "entryCapacity":inner.entries.capacity(),
            "uniqueSources":sources.len(), "pinnedPngBytes":source_bytes,
            "encodedImages":images.len(), "encodedImageBytes":encoded_bytes,
            "decodedImages":decoded.len(), "decodedPixelBytes":decoded_bytes
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{MAX_DECODED_HIDDEN, MAX_DECODED_VISIBLE, ProcessIcons};
    use gpui_kit::gpui::WindowVisibility;
    use gpui_test::{AppContext, Context, Image, IntoElement, Render, TestAppContext, Window, img};
    use std::{collections::HashSet, sync::Arc};

    #[test]
    fn task_glyphs_need_a_recognized_browser_and_an_unambiguous_role() {
        let mut p = argus_core::ProcessRow {
            name: "msedge.exe".into(),
            ..Default::default()
        };
        let set = |kinds: &[u32]| {
            Some(Arc::new(argus_core::SubprocessInfo {
                work_units: kinds
                    .iter()
                    .map(|&kind| argus_core::WorkUnit {
                        kind,
                        title: Default::default(),
                    })
                    .collect(),
                ..Default::default()
            }))
        };
        for kinds in [&[][..], &[1000], &[2001], &[1001, 1005]] {
            p.subprocess = set(kinds);
            assert!(super::task_glyph(&p).is_none());
        }
        p.subprocess = set(&[1001]);
        let extension = super::task_glyph(&p).unwrap();
        p.subprocess = set(&[1021]);
        assert_ne!(extension, super::task_glyph(&p).unwrap());
        for kind in 1001..=1024 {
            p.subprocess = set(&[kind]);
            assert!(super::task_glyph(&p).is_some(), "{kind}");
        }
        p.subprocess = set(&[1014, 1014]);
        let renderer = super::task_glyph(&p).unwrap();
        p.subprocess = set(&[1012]);
        assert_ne!(renderer, super::task_glyph(&p).unwrap());
        p.subprocess = set(&[1025]);
        assert!(super::task_glyph(&p).is_none());
        p.subprocess = set(&[1014]);
        p.name = "helper.exe".into();
        assert!(super::task_glyph(&p).is_none());
        p.web_view = Some(Default::default());
        assert!(super::task_glyph(&p).is_some());
    }

    struct Picture(Arc<Image>);
    impl Render for Picture {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            img(self.0.clone())
        }
    }

    #[test]
    fn inspecting_an_unloaded_icon_leaves_its_decoder_idle_and_deduplicates_owners() {
        let mut cx = TestAppContext::single();
        let mut icons = ProcessIcons::default();
        let window = cx.add_window(|_, _| {
            Picture(Arc::new(Image::from_bytes(
                gpui_test::ImageFormat::Png,
                include_bytes!("../../../resources/icons/32x32.png").to_vec(),
            )))
        });
        let png: Arc<[u8]> = Arc::from([1u8, 2, 3]);
        cx.update_window(window.into(), |_, window, cx| {
            icons.synchronize(HashSet::from([1, 2]), |_| Some(png.clone()), window, cx);
            let image = icons.get(1).unwrap();
            assert!(Arc::ptr_eq(&image, &icons.get(2).unwrap()));
            assert!(!image.is_asset_cached(cx));
            let counters = icons.memory_snapshot(cx);
            assert_eq!(counters["pinnedPngBytes"], 3);
            assert_eq!(counters["encodedImageBytes"], 3);
            assert_eq!(counters["decodedPixelBytes"], 0);
            assert!(!image.is_asset_cached(cx));
        })
        .unwrap();
    }

    #[test]
    fn replacing_the_snapshot_releases_decoded_assets_and_pins_only_displayed_pngs() {
        let mut cx = TestAppContext::single();
        let png: Arc<[u8]> = include_bytes!("../../../resources/icons/32x32.png")
            .as_slice()
            .into();
        let source = Arc::downgrade(&png);
        let mut icons = ProcessIcons::default();
        let window = cx.add_window(|_, _| {
            Picture(Arc::new(Image::from_bytes(
                gpui_test::ImageFormat::Png,
                png.to_vec(),
            )))
        });
        cx.update_window(window.into(), |_, window, cx| {
            icons.synchronize(HashSet::from([1]), |_| Some(png.clone()), window, cx)
        })
        .unwrap();
        drop(png);
        let image = icons.get(1).unwrap();
        assert!(Arc::ptr_eq(&image, &icons.get(1).unwrap()));
        window
            .update(&mut cx, |view, _, _| view.0 = image.clone())
            .unwrap();
        cx.update_window(window.into(), |_, window, cx| {
            window.draw(cx).clear(cx);
        })
        .unwrap();
        cx.run_until_parked();
        cx.update_window(window.into(), |_, window, cx| {
            window.draw(cx).clear(cx);
        })
        .unwrap();
        let decoded = cx
            .update_window(window.into(), |_, window, cx| {
                image.clone().get_render_image(window, cx).unwrap()
            })
            .unwrap();
        cx.update_window(window.into(), |_, window, _| {
            assert!(window.has_image_atlas_entry(&decoded))
        })
        .unwrap();
        cx.update(|cx| {
            assert!(image.is_asset_cached(cx));
            assert_eq!(icons.memory_snapshot(cx)["decodedPixelBytes"], 32 * 32 * 4);
        });
        assert!(source.upgrade().is_some());
        cx.update_window(window.into(), |_, window, cx| {
            icons.synchronize(HashSet::new(), |_| unreachable!(), window, cx)
        })
        .unwrap();
        cx.update(|cx| assert!(!image.is_asset_cached(cx)));
        cx.update_window(window.into(), |_, window, _| {
            assert!(!window.has_image_atlas_entry(&decoded))
        })
        .unwrap();
        assert!(source.upgrade().is_none());
        assert_eq!(icons.len(), 0);
    }

    fn unique_png(id: u32) -> Arc<[u8]> {
        use image::{ImageEncoder, Rgba, RgbaImage, codecs::png::PngEncoder};
        let img = RgbaImage::from_pixel(
            2,
            2,
            Rgba([(id & 255) as u8, ((id >> 8) & 255) as u8, 96, 255]),
        );
        let mut bytes = Vec::new();
        PngEncoder::new(&mut bytes)
            .write_image(img.as_raw(), 2, 2, image::ExtendedColorType::Rgba8)
            .unwrap();
        bytes.into()
    }

    #[test]
    fn lru_bounds_visible_decoded_icons_and_hiding_drops_atlas_tiles_before_full_reclaim() {
        let mut cx = TestAppContext::single();
        let mut icons = ProcessIcons::default();
        let total = (MAX_DECODED_VISIBLE + 20) as u32;
        let ids: HashSet<u32> = (1..=total).collect();
        let seed = unique_png(0);
        let window = cx.add_window(|_, _| {
            Picture(Arc::new(Image::from_bytes(
                gpui_test::ImageFormat::Png,
                seed.to_vec(),
            )))
        });
        cx.update_window(window.into(), |_, window, cx| {
            icons.synchronize(ids.clone(), |id| Some(unique_png(id)), window, cx)
        })
        .unwrap();
        let oldest = icons.get(1).unwrap();
        for id in 2..=total {
            let _ = icons.get(id).unwrap();
        }
        let newest = icons.get(total).unwrap();
        window
            .update(&mut cx, |view, _, _| view.0 = newest.clone())
            .unwrap();
        cx.update_window(window.into(), |_, window, cx| {
            window.draw(cx).clear(cx);
        })
        .unwrap();
        cx.run_until_parked();
        cx.update_window(window.into(), |_, window, cx| {
            window.draw(cx).clear(cx);
            icons.synchronize(ids.clone(), |id| Some(unique_png(id)), window, cx);
        })
        .unwrap();
        let decoded_count = icons
            .inner
            .borrow()
            .entries
            .values()
            .filter(|e| e.image.is_some())
            .count();
        assert_eq!(decoded_count, MAX_DECODED_VISIBLE);
        assert!(icons.inner.borrow().entries[&1].image.is_none());
        cx.update(|cx| assert!(!oldest.is_asset_cached(cx)));

        let newest_rendered = cx
            .update_window(window.into(), |_, window, cx| {
                newest.clone().get_render_image(window, cx).unwrap()
            })
            .unwrap();
        cx.update_window(window.into(), |_, window, _| {
            assert!(window.has_image_atlas_entry(&newest_rendered));
        })
        .unwrap();

        // Hiding drops GPU atlas tiles immediately while keeping MRU `RenderImage`s in RAM.
        cx.update_window(window.into(), |_, window, cx| {
            icons
                .inner
                .borrow_mut()
                .on_visibility(WindowVisibility::Hidden, window, cx);
            assert!(!window.has_image_atlas_entry(&newest_rendered));
        })
        .unwrap();
        let hidden_decoded = icons
            .inner
            .borrow()
            .entries
            .values()
            .filter(|e| e.image.is_some())
            .count();
        assert_eq!(hidden_decoded, MAX_DECODED_HIDDEN);
        cx.update(|cx| assert!(newest.is_asset_cached(cx)));

        // Full hidden reclamation drops the remaining MRU assets too, while keeping PNGs.
        cx.update(|cx| icons.release_hidden(None, cx));
        cx.update(|cx| assert!(!newest.is_asset_cached(cx)));
        assert_eq!(icons.len(), total as usize);
        assert!(icons.get(total).is_some());
    }

    #[test]
    fn hidden_reclamation_inside_main_window_update_drops_all_retained_decoded_icons() {
        let mut cx = TestAppContext::single();
        let mut icons = ProcessIcons::default();
        let total = (MAX_DECODED_HIDDEN + 8) as u32;
        let ids: HashSet<u32> = (1..=total).collect();
        let seed = unique_png(0);
        let window = cx.add_window(|_, _| {
            Picture(Arc::new(Image::from_bytes(
                gpui_test::ImageFormat::Png,
                seed.to_vec(),
            )))
        });
        cx.update_window(window.into(), |_, window, cx| {
            icons.synchronize(ids.clone(), |id| Some(unique_png(id)), window, cx)
        })
        .unwrap();

        let retained: Vec<Arc<Image>> = (1..=total).map(|id| icons.get(id).unwrap()).collect();
        for image in &retained {
            window
                .update(&mut cx, |view, _, _| view.0 = image.clone())
                .unwrap();
            cx.update_window(window.into(), |_, window, cx| {
                window.draw(cx).clear(cx);
            })
            .unwrap();
        }
        cx.run_until_parked();
        for image in &retained {
            window
                .update(&mut cx, |view, _, _| view.0 = image.clone())
                .unwrap();
            cx.update_window(window.into(), |_, window, cx| {
                window.draw(cx).clear(cx);
            })
            .unwrap();
        }

        // First transition to hidden retains `MAX_DECODED_HIDDEN` (24) decoded icons in RAM.
        cx.update_window(window.into(), |_, window, cx| {
            icons
                .inner
                .borrow_mut()
                .on_visibility(WindowVisibility::Hidden, window, cx);
        })
        .unwrap();
        let hidden_decoded = icons
            .inner
            .borrow()
            .entries
            .values()
            .filter(|e| e.image.is_some())
            .count();
        assert_eq!(hidden_decoded, MAX_DECODED_HIDDEN);

        // Calling `release_hidden(Some(window), cx)` from INSIDE `main_window`'s
        // update callback must evict all 24 remaining decoded icons without hitting
        // a re-entrant `window not found` failure.
        cx.update_window(window.into(), |_, window, cx| {
            assert!(window.window_handle().update(cx, |_, _, _| ()).is_err());
            icons.release_hidden(Some(window), cx);
            for image in &retained {
                assert!(!image.is_asset_cached(cx));
            }
        })
        .unwrap();
        let after_reclaim = icons
            .inner
            .borrow()
            .entries
            .values()
            .filter(|e| e.image.is_some())
            .count();
        assert_eq!(after_reclaim, 0);
        assert_eq!(icons.len(), total as usize);
    }
}
