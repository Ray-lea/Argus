//! Window icon overrides belong to the window and process instance. A slow
//! window or shell extension must never hold up file icons or the sampler.
use crate::app_windows::{TaskbarWindow, app_window};
use crate::artwork::{Artwork, Family};
use crate::meta::{MetaStore, icons};
use crate::{NtBirthTicks, ProcessRow};
use std::collections::HashMap;
use std::sync::{
    Arc,
    mpsc::{self, Receiver, SyncSender},
};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HWND, LPARAM, PROPERTYKEY, WPARAM};
use windows::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize,
    StructuredStorage::PropVariantToString,
};
use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::GUID;

const MAX_WINDOWS: usize = 128;
const QUEUE: usize = 32;
const REFRESH: Duration = Duration::from_secs(15);

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
struct Key {
    pid: u32,
    birth: NtBirthTicks,
    handle: isize,
}

struct Cached {
    generation: u64,
    seen: bool,
    pending: bool,
    deferred: bool,
    due: Instant,
    icon: Option<Arc<Family>>,
}

struct Reply {
    key: Key,
    generation: u64,
    icon: Result<Option<Arc<Family>>, Unavailable>,
}

#[derive(Debug)]
struct Unavailable;

impl Cached {
    fn finish(&mut self, icon: Result<Option<Arc<Family>>, Unavailable>, now: Instant) {
        self.pending = false;
        self.due = now + REFRESH;
        // Keep a known icon for one missed refresh on this exact window.
        // An explicit removal or a changed identity takes effect immediately.
        if icon.is_err() && self.icon.is_some() && !self.deferred {
            self.deferred = true;
            return;
        }
        self.deferred = false;
        self.icon = icon.unwrap_or_default();
    }
}

pub(super) struct Resolver {
    requests: SyncSender<(Key, u64)>,
    replies: Receiver<Reply>,
    live: HashMap<Key, Cached>,
    generation: u64,
    pub(super) background: bool,
}

impl Resolver {
    pub(super) fn new(meta: Arc<MetaStore>) -> Option<Self> {
        let (requests, rx) = mpsc::sync_channel(QUEUE);
        let (tx, replies) = mpsc::sync_channel(QUEUE);
        std::thread::Builder::new()
            .name("argus-window-icons".into())
            .spawn(move || {
                crate::privilege::lower_current_thread_priority();
                let com = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok();
                let mut defaults = HashMap::new();
                while let Ok((key, generation)) = rx.recv() {
                    let icon = resolve(&meta, key, &mut defaults);
                    if tx
                        .send(Reply {
                            key,
                            generation,
                            icon,
                        })
                        .is_err()
                    {
                        break;
                    }
                }
                if com {
                    unsafe { CoUninitialize() };
                }
            })
            .ok()?;
        Some(Self {
            requests,
            replies,
            live: HashMap::new(),
            generation: 0,
            background: false,
        })
    }

    pub(super) fn update(
        &mut self,
        rows: &mut [ProcessRow],
        windows: &[TaskbarWindow],
        birth: impl Fn(u32) -> Option<NtBirthTicks>,
    ) {
        let now = Instant::now();
        for reply in self.replies.try_iter() {
            if let Some(entry) = self.live.get_mut(&reply.key)
                && entry.generation == reply.generation
            {
                entry.finish(reply.icon, now);
            }
        }
        for entry in self.live.values_mut() {
            entry.seen = false;
        }
        let mut by_pid = HashMap::new();
        for w in windows.iter().take(MAX_WINDOWS) {
            let Some(birth) = birth(w.pid).filter(|t| t.to_birth_ms().is_known()) else {
                continue;
            };
            let key = Key {
                pid: w.pid,
                birth,
                handle: w.handle,
            };
            let entry = self.live.entry(key).or_insert_with(|| {
                self.generation = self.generation.wrapping_add(1);
                Cached {
                    generation: self.generation,
                    seen: true,
                    pending: false,
                    deferred: false,
                    due: now,
                    icon: None,
                }
            });
            entry.seen = true;
            if !self.background && !entry.pending && entry.due <= now && w.hung_since.is_none() {
                entry.pending = self.requests.try_send((key, entry.generation)).is_ok();
            }
            if let Some(icon) = &entry.icon {
                by_pid
                    .entry((w.pid, birth.to_birth_ms()))
                    .or_insert_with(Vec::new)
                    .push((w.handle, icon.clone()));
            }
        }
        self.live.retain(|_, e| e.seen);
        let mut hosts = HashMap::new();
        for p in rows.iter_mut() {
            let owner = (p.pid, p.create_time);
            if let Some(windows) = by_pid.remove(&owner) {
                let base = p.artwork.as_deref();
                let unique = unanimous(&windows);
                // Packaged processes keep their app identity. Desktop windows
                // may override the executable when they agree.
                let app = if p.package.is_some() || base.is_some_and(|a| a.service_host) {
                    base.and_then(|a| a.app.clone()).or(unique)
                } else {
                    unique.or_else(|| base.and_then(|a| a.app.clone()))
                };
                p.artwork = Some(Arc::new(Artwork {
                    app,
                    windows,
                    service_host: base.is_some_and(|a| a.service_host),
                }));
            }
            if let Some(art) = &p.artwork
                && art.app.is_some()
                && p.web_view.is_none()
                && !art.service_host
            {
                hosts.insert(owner, art.clone());
            }
        }
        for row in rows {
            if let Some(web) = &row.web_view
                && let Some(host) = web.host_pid.zip(web.host_create_time)
                && let Some(art) = hosts.get(&host)
            {
                if let Some(own) = &row.artwork
                    && !own.windows.is_empty()
                {
                    row.artwork = Some(Arc::new(Artwork {
                        app: art.app.clone(),
                        windows: own.windows.clone(),
                        service_host: false,
                    }));
                } else {
                    row.artwork = Some(art.clone());
                }
            }
        }
    }
}

fn unanimous(windows: &[(isize, Arc<Family>)]) -> Option<Arc<Family>> {
    let first = &windows.first()?.1;
    windows
        .iter()
        .all(|(_, i)| i == first)
        .then(|| first.clone())
}

fn resolve(
    store: &MetaStore,
    key: Key,
    defaults: &mut HashMap<u32, Vec<u8>>,
) -> Result<Option<Arc<Family>>, Unavailable> {
    let Some(_instance) = crate::process::query_handle(key.pid, key.birth) else {
        return Ok(None);
    };
    let frame = HWND(key.handle as _);
    let Some((pid, target)) = app_window(frame).filter(|(pid, _)| *pid == key.pid) else {
        return Ok(None);
    };
    if unsafe { IsHungAppWindow(target) }.as_bool() {
        return Err(Unavailable);
    }
    let icon = match window_icon(store, target, defaults) {
        Ok(Some(icon)) => Ok(Some(icon)),
        other => registered_icon(store, frame).map_or(other, |icon| Ok(Some(icon))),
    };
    if app_window(frame) == Some((pid, target)) {
        icon
    } else {
        Ok(None)
    }
}

fn registered_icon(store: &MetaStore, hwnd: HWND) -> Option<Arc<Family>> {
    const APP_ID: PROPERTYKEY = PROPERTYKEY {
        fmtid: GUID::from_u128(0x9f4c2855_9f79_4b39_a8d0_e1d42de1d5f3),
        pid: 5,
    };
    let properties: IPropertyStore = unsafe { SHGetPropertyStoreForWindow(hwnd) }.ok()?;
    let value = unsafe { properties.GetValue(&APP_ID) }.ok()?;
    let mut buf = [0u16; 130];
    unsafe { PropVariantToString(&value, &mut buf) }.ok()?;
    let id = crate::util::from_wide(&buf);
    if id.is_empty()
        || !id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-!".contains(&b))
    {
        return None;
    }
    let item = crate::package::shell_item(&id)?;
    icons::family(store, &item, icons::generic().as_deref())
}

fn window_icon(
    store: &MetaStore,
    hwnd: HWND,
    defaults: &mut HashMap<u32, Vec<u8>>,
) -> Result<Option<Arc<Family>>, Unavailable> {
    let small = request_icon(hwnd, &[ICON_SMALL2, ICON_SMALL], GCLP_HICONSM)?;
    let small = pixels(small, defaults);
    // A window can supply a different big icon from its class. Only ask
    // for it if the primary image could need enlargement in the inspector.
    let big = if small.as_ref().is_none_or(|(w, _)| *w <= 32) {
        match request_icon(hwnd, &[ICON_BIG], GCLP_HICON) {
            Ok(value) => pixels(value, defaults),
            Err(_) if small.is_some() => None,
            Err(e) => return Err(e),
        }
    } else {
        None
    };
    let (w, rgba, detail) = match (small, big) {
        (Some((w, rgba)), detail) => (w, rgba, detail),
        (None, Some((w, rgba))) => (w, rgba, None),
        (None, None) => return Ok(None),
    };
    Ok(icons::window_with_detail(store, w, w, &rgba, detail))
}

fn request_icon(
    hwnd: HWND,
    sizes: &[u32],
    class: GET_CLASS_LONG_INDEX,
) -> Result<usize, Unavailable> {
    let mut value = 0;
    for &size in sizes {
        if unsafe {
            SendMessageTimeoutW(
                hwnd,
                WM_GETICON,
                WPARAM(size as usize),
                LPARAM(0),
                SMTO_BLOCK | SMTO_ABORTIFHUNG | SMTO_ERRORONEXIT,
                50,
                Some(&mut value),
            )
        }
        .0 == 0
        {
            return Err(Unavailable);
        }
        if value != 0 {
            return Ok(value);
        }
    }
    Ok(unsafe { GetClassLongPtrW(hwnd, class) })
}

fn pixels(value: usize, defaults: &mut HashMap<u32, Vec<u8>>) -> Option<(u32, Vec<u8>)> {
    if value == 0 {
        return None;
    }
    let copy = unsafe { CopyIcon(HICON(value as _)) }.ok()?;
    let (w, h, pixels) = icons::take_icon(copy)?;
    if w != h || !icons::usable(w, h, &pixels) {
        return None;
    }
    if defaults.len() >= 12 && !defaults.contains_key(&w) {
        defaults.clear();
    }
    let default = defaults.entry(w).or_insert_with(|| {
        let borrowed = unsafe {
            LoadImageW(
                None,
                IDI_APPLICATION,
                IMAGE_ICON,
                w as i32,
                w as i32,
                LR_SHARED,
            )
        };
        borrowed
            .ok()
            .and_then(|h| unsafe { CopyIcon(HICON(h.0)) }.ok())
            .and_then(icons::take_icon)
            .map(|(_, _, rgba)| rgba)
            .unwrap_or_default()
    });
    if *default == pixels {
        return None;
    }
    Some((w, pixels))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_failed_refresh_keeps_the_icon_but_removal_or_repeated_failure_clears_it() {
        let now = Instant::now();
        let icon = icons::window(&MetaStore::inactive(), 1, 1, &[20, 30, 40, 255]);
        let mut cached = Cached {
            generation: 1,
            seen: true,
            pending: true,
            deferred: false,
            due: now,
            icon: icon.clone(),
        };
        cached.finish(Err(Unavailable), now);
        assert!(cached.icon.is_some() && !cached.pending);
        assert_eq!(cached.due, now + REFRESH);
        cached.finish(Err(Unavailable), now + REFRESH);
        assert!(cached.icon.is_none());
        cached.finish(Ok(icon), now);
        cached.finish(Ok(None), now);
        assert!(cached.icon.is_none());
    }

    #[test]
    fn different_window_icons_never_choose_a_group_by_z_order() {
        let store = MetaStore::inactive();
        let a = icons::window(&store, 1, 1, &[100, 0, 50, 255]).unwrap();
        let b = icons::window(&store, 1, 1, &[100, 0, 51, 255]).unwrap();
        assert!(unanimous(&[]).is_none());
        assert!(unanimous(&[(1, a.clone()), (2, a.clone())]).is_some());
        assert!(unanimous(&[(1, a), (2, b)]).is_none());
    }

    #[test]
    fn different_details_cannot_choose_a_group_by_z_order() {
        let store = MetaStore::inactive();
        let small = [40, 80, 160, 255].repeat(16 * 16);
        let pair = |red| {
            let detail = [red, 80, 160, 255].repeat(32 * 32);
            icons::window_with_detail(&store, 16, 16, &small, Some((32, detail))).unwrap()
        };
        assert!(unanimous(&[(1, pair(40)), (2, pair(40))]).is_some());
        assert!(unanimous(&[(1, pair(40)), (2, pair(50))]).is_none());
    }

    #[test]
    fn late_window_replies_cannot_cross_close_reopen_or_pid_reuse() {
        let (requests, rx) = mpsc::sync_channel(2);
        let (tx, replies) = mpsc::sync_channel(2);
        let mut cache = Resolver {
            requests,
            replies,
            live: HashMap::new(),
            generation: 0,
            background: true,
        };
        let window = TaskbarWindow {
            pid: 42,
            handle: 1,
            title: Default::default(),
            hung_since: None,
        };
        let windows = std::slice::from_ref(&window);
        let original = NtBirthTicks(134_000_000_000_000_000);
        let next = NtBirthTicks(original.0 + 10_000);
        let row = |birth: NtBirthTicks| ProcessRow {
            pid: 42,
            create_time: birth.to_birth_ms(),
            ..Default::default()
        };
        let store = MetaStore::inactive();
        let icon = icons::window(&store, 1, 1, &[10, 20, 30, 255]);
        cache.update(&mut [row(original)], windows, |_| Some(original));
        assert!(rx.try_recv().is_err());
        cache.background = false;
        cache.update(&mut [row(original)], windows, |_| Some(original));
        let (key, generation) = rx.try_recv().unwrap();
        cache.update(&mut [], &[], |_| None);
        cache.update(&mut [row(original)], windows, |_| Some(original));
        let (same, reopened) = rx.try_recv().unwrap();
        assert_eq!(key, same);
        assert_ne!(generation, reopened);
        tx.send(Reply {
            key,
            generation,
            icon: Ok(icon.clone()),
        })
        .unwrap();
        let mut rows = [row(original)];
        cache.update(&mut rows, windows, |_| Some(original));
        assert!(rows[0].artwork.is_none());
        tx.send(Reply {
            key,
            generation: reopened,
            icon: Ok(icon),
        })
        .unwrap();
        cache.update(&mut rows, windows, |_| Some(original));
        assert!(rows[0].artwork.as_ref().unwrap().window(1).is_some());
        let mut replacement = [row(next)];
        cache.update(&mut replacement, windows, |_| Some(next));
        assert!(replacement[0].artwork.is_none());
        assert_eq!(rx.try_recv().unwrap().0.birth, next);
    }
}
