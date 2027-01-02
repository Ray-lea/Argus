//! Per-executable metadata (version strings, icon) and packaged app names,
//! resolved off the sampling thread and cached by path or app.

#[cfg(windows)]
pub(crate) mod icons;

use std::collections::{HashMap, HashSet};
#[cfg(windows)]
use std::sync::Weak;
#[cfg(windows)]
use std::sync::mpsc::Receiver;
use std::sync::mpsc::{self, SyncSender};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

#[cfg(windows)]
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteObject, GetDC, GetDIBits,
    GetObjectW, HBITMAP, ReleaseDC,
};
#[cfg(windows)]
use windows::Win32::Storage::FileSystem::{
    FILE_FLAGS_AND_ATTRIBUTES, GetDriveTypeW, GetFileVersionInfoSizeW, GetFileVersionInfoW,
    VerQueryValueW,
};
#[cfg(windows)]
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
#[cfg(windows)]
use windows::Win32::System::SystemInformation::GetWindowsDirectoryW;
#[cfg(windows)]
use windows::Win32::UI::Shell::{
    SHDefExtractIconW, SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON, SHGetFileInfoW,
};
#[cfg(windows)]
use windows::Win32::UI::WindowsAndMessaging::{GetIconInfo, HICON, ICONINFO};
#[cfg(windows)]
use windows::core::PCWSTR;

#[cfg(windows)]
use crate::package::{self, AppMeta, Identity};
#[cfg(windows)]
use crate::util::{from_wide, wide};

/// Metadata shared by every process running the same executable.
#[derive(Debug, Default)]
pub struct FileMeta {
    pub description: Option<Arc<str>>,
    pub company: Option<Arc<str>>,
    pub version: Option<Arc<str>>,
    pub windows_component: bool,
    /// Stable icon ID, served to the UI as a PNG.
    pub icon: Option<u32>,
    /// `icon` is the one Windows shows for a program without its own.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub(crate) generic_icon: bool,
    pub artwork: Option<Arc<crate::artwork::Artwork>>,
    #[cfg(windows)]
    retries: u8,
    retry_at: Option<Instant>,
}

/// What came of reading an executable's icon.
#[cfg(windows)]
#[derive(Default)]
struct OwnIcon {
    png: Option<Vec<u8>>,
    /// It is the icon of a program without its own.
    generic: bool,
    /// The file could not be read now, but may be later.
    transient: bool,
}

impl FileMeta {
    pub(crate) fn needs_refresh(&self, now: Instant) -> bool {
        self.retry_at.is_some_and(|deadline| now >= deadline)
    }
}

/// How often paths no process runs any more are looked for, and how long one
/// stays cached after that: a program that starts again soon (a shell, a
/// compiler) keeps its entry, while the executables a build or an installer
/// runs once do not pile up for as long as Argus runs.
const SWEEP_EVERY: Duration = Duration::from_secs(60);
const KEEP_IDLE: Duration = Duration::from_secs(10 * 60);
const MAX_PENDING_PATHS: usize = 512;
#[cfg(windows)]
const MAX_PENDING_REMOTE_PATHS: usize = 32;
#[cfg(windows)]
const MAX_PENDING_APPS: usize = 64;
const MAX_PENDING_BYTES: usize = 4 * 1024 * 1024;
#[cfg(windows)]
const DRIVE_REMOTE: u32 = 4;

struct Cached<T> {
    meta: Arc<T>,
    /// Since when nothing but the store has held `meta`.
    idle_since: Option<Instant>,
}

impl<T> Cached<T> {
    fn keep(&mut self, now: Instant) -> bool {
        if Arc::strong_count(&self.meta) > 1 {
            self.idle_since = None;
            return true;
        }
        let since = *self.idle_since.get_or_insert(now);
        now.saturating_duration_since(since) < KEEP_IDLE
    }
}

#[cfg(windows)]
type AppKey = (Box<str>, Option<Box<str>>);

#[derive(Default)]
struct Inner {
    by_path: HashMap<String, Cached<FileMeta>>,
    pending: HashMap<String, usize>,
    pending_bytes: usize,
    /// IDs are never reused. A displayed snapshot pins its PNGs until replaced.
    icons: HashMap<u32, Arc<[u8]>>,
    #[cfg(windows)]
    next_icon: u32,
    /// Icon ids by PNG content. Most executables show one of a few icons
    /// (the generic program icon above all), so each image is kept once.
    icon_ids: HashMap<Arc<[u8]>, u32>,
    /// By package full name and optional app ID: one package version's app.
    #[cfg(windows)]
    apps: HashMap<AppKey, Cached<AppMeta>>,
    #[cfg(windows)]
    apps_pending: HashSet<AppKey>,
    /// Start-listed app count per package full name, shared across all
    /// processes in that package (so Runtime Broker / background task hosts
    /// know immediately without waiting for their own shell lookup).
    #[cfg(windows)]
    package_apps: HashMap<Box<str>, u16>,
}

pub struct MetaStore {
    inner: RwLock<Inner>,
    queue: SyncSender<String>,
    /// Network / UNC executable paths resolve on a separate lazily spawned
    /// worker so an offline SMB share never stalls icons for local processes.
    #[cfg(windows)]
    remote_queue: Mutex<Option<SyncSender<String>>>,
    #[cfg(windows)]
    self_weak: Weak<MetaStore>,
    /// Apps resolve on their own thread: the shell takes 10–50 ms per app,
    /// which would hold up every executable's icon queued behind it.
    #[cfg(windows)]
    apps: SyncSender<Identity>,
    last_sweep: Mutex<Option<Instant>>,
}

impl MetaStore {
    /// Creates the store and its background resolver threads.
    #[cfg(windows)]
    pub fn new() -> Arc<Self> {
        let (tx, rx) = mpsc::sync_channel(MAX_PENDING_PATHS);
        let (apps_tx, apps_rx) = mpsc::sync_channel(MAX_PENDING_APPS);
        let store = Arc::new_cyclic(|weak| Self {
            inner: RwLock::default(),
            queue: tx,
            remote_queue: Mutex::new(None),
            self_weak: weak.clone(),
            apps: apps_tx,
            last_sweep: Mutex::new(None),
        });
        let weak = Arc::downgrade(&store);
        let _ = std::thread::Builder::new()
            .name("argus-meta".into())
            .spawn(move || worker(weak, rx, true))
            .inspect_err(|error| {
                crate::diagnostics::warn("metadata worker creation", crate::diagnostics::io(error))
            });
        let weak = Arc::downgrade(&store);
        let _ = std::thread::Builder::new()
            .name("argus-apps".into())
            .spawn(move || app_worker(weak, apps_rx))
            .inspect_err(|error| {
                crate::diagnostics::warn("app name worker creation", crate::diagnostics::io(error))
            });
        store
    }

    /// Empty store without background resolver threads, for unit tests.
    pub fn inactive() -> Arc<Self> {
        let (queue, _) = mpsc::sync_channel(0);
        #[cfg(windows)]
        let (apps, _) = mpsc::sync_channel(0);
        Arc::new(Self {
            inner: RwLock::default(),
            queue,
            #[cfg(windows)]
            remote_queue: Mutex::new(None),
            #[cfg(windows)]
            self_weak: Weak::new(),
            #[cfg(windows)]
            apps,
            last_sweep: Mutex::new(None),
        })
    }

    /// Cached metadata for `path`; schedules resolution on a miss.
    pub fn get_or_request(&self, path: &str) -> Option<Arc<FileMeta>> {
        let key = path.to_lowercase();
        let now = Instant::now();
        {
            let inner = self.inner.read().unwrap();
            if let Some(cached) = inner.by_path.get(&key)
                && !cached.meta.needs_refresh(now)
            {
                return Some(cached.meta.clone());
            }
            if inner.pending.contains_key(&key) {
                return None;
            }
        }
        #[cfg(windows)]
        let remote = is_remote_path(path);
        #[cfg(not(windows))]
        let remote = false;
        // Initialize the remote worker outside `self.inner.write()` so spawning
        // an OS thread never stalls concurrent metadata/icon readers.
        #[cfg(windows)]
        let remote_tx = if remote {
            self.ensure_remote_worker()
        } else {
            None
        };
        let mut inner = self.inner.write().unwrap();
        if let Some(cached) = inner.by_path.get(&key)
            && !cached.meta.needs_refresh(now)
        {
            return Some(cached.meta.clone());
        }
        let bytes = key.capacity().saturating_add(path.len());
        if !inner.pending.contains_key(&key)
            && inner.pending.len() < MAX_PENDING_PATHS
            && bytes <= MAX_PENDING_BYTES.saturating_sub(inner.pending_bytes)
        {
            let queued = if remote {
                #[cfg(windows)]
                {
                    remote_tx.is_some_and(|tx| tx.try_send(path.to_owned()).is_ok())
                }
                #[cfg(not(windows))]
                {
                    false
                }
            } else {
                self.queue.try_send(path.to_owned()).is_ok()
            };
            if queued {
                inner.pending_bytes += bytes;
                inner.pending.insert(key, bytes);
            }
        }
        None
    }

    #[cfg(windows)]
    fn ensure_remote_worker(&self) -> Option<mpsc::SyncSender<String>> {
        if self.self_weak.strong_count() == 0 {
            return None;
        }
        let mut slot = self.remote_queue.lock().unwrap();
        if slot.is_none() {
            let (tx, rx) = mpsc::sync_channel(MAX_PENDING_REMOTE_PATHS);
            let weak = self.self_weak.clone();
            if let Err(error) = std::thread::Builder::new()
                .name("argus-meta-remote".into())
                .spawn(move || worker(weak, rx, false))
            {
                crate::diagnostics::warn(
                    "remote metadata worker creation",
                    crate::diagnostics::io(&error),
                );
                return None;
            }
            *slot = Some(tx);
        }
        slot.clone()
    }

    /// Cached Start-listed app count for `full_name`, if any process of this
    /// package has already resolved its manifest.
    #[cfg(windows)]
    pub(crate) fn cached_package_apps(&self, full_name: &str) -> Option<u16> {
        self.inner
            .read()
            .unwrap()
            .package_apps
            .get(full_name)
            .copied()
    }

    /// The packaged app a process runs as; schedules resolution on a miss.
    #[cfg(windows)]
    pub(crate) fn app_or_request(&self, identity: &Identity) -> Option<Arc<AppMeta>> {
        let key = (identity.full_name.clone(), identity.aumid.clone());
        let now = Instant::now();
        {
            let inner = self.inner.read().unwrap();
            if let Some(app) = inner.apps.get(&key)
                && app.meta.retry_at.is_none_or(|t| t > now)
            {
                return Some(app.meta.clone());
            }
            if inner.apps_pending.contains(&key) {
                return None;
            }
        }
        let mut inner = self.inner.write().unwrap();
        if let Some(cached) = inner.apps.get(&key)
            && cached.meta.retry_at.is_none_or(|t| t > now)
        {
            return Some(cached.meta.clone());
        }
        if !inner.apps_pending.contains(&key)
            && inner.apps_pending.len() < MAX_PENDING_APPS
            && self.apps.try_send(identity.clone()).is_ok()
        {
            inner.apps_pending.insert(key);
        }
        None
    }

    /// Count the existing source cache without querying or queueing a file.
    pub fn icon_cache_memory(&self) -> serde_json::Value {
        let inner = self.inner.read().unwrap();
        serde_json::json!({
            "paths":inner.by_path.len(), "pathCapacity":inner.by_path.capacity(),
            "pendingPaths":inner.pending.len(), "pendingBytes":inner.pending_bytes,
            "sourceImages":inner.icons.len(), "sourcePngBytes":inner.icons.values().map(|p| p.len()).sum::<usize>()
        })
    }

    pub fn cache_sizes(&self) -> Option<[crate::diagnostics::memory::Estimate; 2]> {
        use crate::diagnostics::memory::Estimate;
        let inner = self.inner.try_read().ok()?;
        let mut paths = Estimate::sampled_map(&inner.by_path, |path, _| path.capacity());
        paths += Estimate::map(&inner.pending);
        paths.bytes += inner.pending_bytes;
        let mut icons = Estimate::sampled_map(&inner.icons, |_, png| png.len());
        icons.bytes += Estimate::map(&inner.icon_ids).bytes;
        Some([paths, icons])
    }

    /// PNG bytes of a previously resolved icon.
    pub fn icon_png(&self, id: u32) -> Option<Arc<[u8]>> {
        self.inner.read().unwrap().icons.get(&id).cloned()
    }

    /// Forgets the paths no process has run for `KEEP_IDLE`. Called on every
    /// sample; looks at most once every `SWEEP_EVERY`.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub(crate) fn sweep(&self) {
        self.sweep_at(Instant::now());
    }

    fn sweep_at(&self, now: Instant) {
        {
            let mut last = self.last_sweep.lock().unwrap();
            if last.is_some_and(|last| now.saturating_duration_since(last) < SWEEP_EVERY) {
                return;
            }
            *last = Some(now);
        }
        let mut inner = self.inner.write().unwrap();
        // Processes hold their executable's metadata while they run.
        inner.by_path.retain(|_, cached| cached.keep(now));
        #[cfg(windows)]
        {
            inner.apps.retain(|_, cached| cached.keep(now));
            let live_packages: HashSet<&str> = inner
                .apps
                .keys()
                .map(|(full_name, _)| full_name.as_ref())
                .collect();
            let stale_packages: Vec<Box<str>> = inner
                .package_apps
                .keys()
                .filter(|full_name| !live_packages.contains(full_name.as_ref()))
                .cloned()
                .collect();
            for full_name in stale_packages {
                inner.package_apps.remove(&full_name);
            }
        }
        let referenced: HashSet<_> = inner
            .by_path
            .values()
            .filter_map(|entry| entry.meta.icon)
            .collect();
        // The two maps own one PNG reference each. Any other reference belongs
        // to a consumer, including the UI's paused or hidden snapshot.
        inner
            .icons
            .retain(|id, png| referenced.contains(id) || Arc::strong_count(png) > 2);
        let Inner {
            icons, icon_ids, ..
        } = &mut *inner;
        icon_ids.retain(|_, id| icons.contains_key(id));
        let reserve = inner.by_path.len() + 64;
        if inner.by_path.capacity() > reserve * 2 {
            inner.by_path.shrink_to(reserve);
        }
        #[cfg(windows)]
        {
            let reserve = inner.apps.len() + 16;
            if inner.apps.capacity() > reserve * 2 {
                inner.apps.shrink_to(reserve);
            }
            let pkg_reserve = inner.package_apps.len() + 16;
            if inner.package_apps.capacity() > pkg_reserve * 2 {
                inner.package_apps.shrink_to(pkg_reserve);
            }
        }
        let reserve = inner.icons.len() + 64;
        if inner.icons.capacity() > reserve * 2 {
            inner.icons.shrink_to(reserve);
            inner.icon_ids.shrink_to(reserve);
        }
        let pending_reserve = inner.pending.len() + 32;
        if inner.pending.capacity() > pending_reserve * 2 {
            inner.pending.shrink_to(pending_reserve);
        }
        #[cfg(windows)]
        {
            let apps_pending_reserve = inner.apps_pending.len() + 16;
            if inner.apps_pending.capacity() > apps_pending_reserve * 2 {
                inner.apps_pending.shrink_to(apps_pending_reserve);
            }
        }
    }

    #[cfg(all(windows, test))]
    fn insert(
        &self,
        path: &str,
        version: VersionInfo,
        icon_png: Option<Vec<u8>>,
        system_root: &str,
    ) {
        let icon = OwnIcon {
            png: icon_png,
            ..Default::default()
        };
        self.insert_file(path, version, icon, system_root, None);
    }

    #[cfg(windows)]
    fn intern(&self, png: Vec<u8>) -> Option<crate::artwork::Image> {
        let mut inner = self.inner.write().unwrap();
        if let Some((bytes, &id)) = inner.icon_ids.get_key_value(png.as_slice()) {
            return Some(crate::artwork::Image {
                id,
                _png: bytes.clone(),
            });
        }
        let id = inner.next_icon;
        inner.next_icon = id.checked_add(1)?;
        let bytes: Arc<[u8]> = png.into();
        inner.icons.insert(id, bytes.clone());
        inner.icon_ids.insert(bytes.clone(), id);
        Some(crate::artwork::Image { id, _png: bytes })
    }

    #[cfg(windows)]
    fn insert_file(
        &self,
        path: &str,
        version: VersionInfo,
        icon: OwnIcon,
        system_root: &str,
        artwork: Option<Arc<crate::artwork::Artwork>>,
    ) {
        let key = path.to_lowercase();
        let image = icon.png.and_then(|bytes| self.intern(bytes));
        let mut inner = self.inner.write().unwrap();
        let retries = inner
            .by_path
            .get(&key)
            .map_or(0, |c| c.meta.retries.saturating_add(1));
        let retry_at = if icon.transient {
            retry_deadline(retries)
        } else {
            None
        };
        let meta = FileMeta {
            windows_component: windows_component(path, &version, system_root),
            description: version.description.map(Into::into),
            company: version.company.map(Into::into),
            version: version.file_version.map(Into::into),
            icon: image.as_ref().map(|i| i.id),
            generic_icon: icon.generic,
            artwork,
            retry_at,
            retries,
        };
        if let Some(bytes) = inner.pending.remove(&key) {
            inner.pending_bytes -= bytes;
        }
        inner.by_path.insert(
            key,
            Cached {
                meta: Arc::new(meta),
                idle_since: None,
            },
        );
    }

    #[cfg(windows)]
    fn insert_app(&self, identity: Identity, mut app: AppMeta) {
        let full_name = identity.full_name.clone();
        let key = (identity.full_name, identity.aumid);
        let mut inner = self.inner.write().unwrap();
        inner.apps_pending.remove(&key);
        if let Some(previous) = inner.apps.get(&key) {
            // A failed refresh must not remove an established identity.
            if previous.meta.name.is_some() && (app.name.is_none() || !app.has_executable()) {
                app = (*previous.meta).clone();
            }
            app.retries = previous.meta.retries.saturating_add(1);
        }
        if app.name.is_some() && app.artwork.is_none() && app.has_executable() {
            app.retry_at = retry_deadline(app.retries);
        }
        if let Some(count) = app.package_apps {
            inner.package_apps.insert(full_name, count);
        }
        inner.apps.insert(
            key,
            Cached {
                meta: Arc::new(app),
                idle_since: None,
            },
        );
    }
}

#[cfg(windows)]
fn retry_deadline(attempt: u8) -> Option<Instant> {
    [3, 30, 180]
        .get(attempt as usize)
        .map(|&s| Instant::now() + Duration::from_secs(s))
}

#[cfg(windows)]
pub(crate) fn is_remote_path(path: &str) -> bool {
    let trimmed = path.trim();
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with(r"\\?\unc\")
        || lower.starts_with(r"\??\unc\")
        || lower.starts_with(r"\device\mup\")
        || lower.starts_with(r"\\?\globalroot\device\mup\")
    {
        return true;
    }
    if trimmed.starts_with(r"\\") && !trimmed.starts_with(r"\\?\") && !trimmed.starts_with(r"\\.\")
    {
        return true;
    }
    let candidate = trimmed
        .strip_prefix(r"\\?\")
        .or_else(|| trimmed.strip_prefix(r"\??\"))
        .unwrap_or(trimmed);
    let bytes = candidate.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        let root = [u16::from(bytes[0]), u16::from(b':'), u16::from(b'\\'), 0];
        return unsafe { GetDriveTypeW(PCWSTR(root.as_ptr())) } == DRIVE_REMOTE;
    }
    false
}

#[cfg(windows)]
struct ShellApartment;

#[cfg(windows)]
impl ShellApartment {
    fn enter() -> Option<Self> {
        if unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_err() {
            return None;
        }
        Some(Self)
    }
}

#[cfg(windows)]
impl Drop for ShellApartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() };
    }
}

#[cfg(windows)]
fn worker(store: Weak<MetaStore>, rx: Receiver<String>, local: bool) {
    crate::privilege::lower_current_thread_priority();
    let _apartment = ShellApartment::enter();
    let system_root = windows_directory();
    let desktop_roots = package::DesktopRoots::current(&system_root);
    let generic = std::cell::OnceCell::new();
    while let Ok(path) = rx.recv() {
        let mut version = version_info(&path);
        version.description = version
            .description
            .map(|desc| clean_file_description(&path, desc));
        let desktop = local
            .then(|| package::desktop_item(&path, &desktop_roots))
            .flatten();
        if let Some((name, _)) = &desktop {
            version.description = Some(name.clone());
        }
        let png = extract_icon_png(&path);
        let icon = OwnIcon {
            generic: png.is_some()
                && png.as_deref() == generic.get_or_init(icons::generic).as_deref(),
            transient: local && png.is_none() && icons::retryable(&path),
            png,
        };
        let Some(store) = store.upgrade() else { return };
        let artwork = if local && icons::service_host(&path, &system_root) {
            Some(icons::service(&store, &system_root))
        } else {
            // Only a desktop item registered for this local executable can
            // supply a shortcut override. Leave unrelated paths untouched.
            desktop.as_ref().and_then(|(_, item)| {
                icons::application(&store, item, generic.get_or_init(icons::generic).as_deref())
            })
        };
        store.insert_file(&path, version, icon, &system_root, artwork);
    }
}

/// Strips a redundant trailing `.exe` suffix from a PE `FileDescription`
/// (matching Windows 11 Task Manager's `Feature_57159351`) when the
/// description is a bare executable name or matches the binary's filename.
/// Leaves phrases such as `"Helper for tool.exe"` and non-`.exe` names such
/// as `"paint.net"` untouched.
#[cfg(windows)]
fn clean_file_description(path: &str, description: String) -> String {
    let trimmed = description.trim();
    let bytes = trimmed.as_bytes();
    if bytes.len() <= 4 || !bytes[bytes.len() - 4..].eq_ignore_ascii_case(b".exe") {
        return description;
    }
    let stem = trimmed[..bytes.len() - 4].trim_end();
    if stem.is_empty() {
        return description;
    }
    let exe_name = path.rsplit(['\\', '/']).next().unwrap_or("");
    let matches_exe = !exe_name.is_empty() && trimmed.eq_ignore_ascii_case(exe_name);
    let bare_exe_name = !trimmed.contains(['\\', '/']) && !trimmed.contains(char::is_whitespace);
    if matches_exe || bare_exe_name {
        stem.to_owned()
    } else {
        description
    }
}

#[cfg(windows)]
fn app_worker(store: Weak<MetaStore>, rx: Receiver<Identity>) {
    crate::privilege::lower_current_thread_priority();
    let _apartment = ShellApartment::enter();
    let generic = std::cell::OnceCell::new();
    while let Ok(identity) = rx.recv() {
        let app = package::resolve_with(&identity, |item| {
            icons::application(
                store.upgrade()?.as_ref(),
                item,
                generic.get_or_init(icons::generic).as_deref(),
            )
        });
        match store.upgrade() {
            Some(store) => store.insert_app(identity, app),
            None => return,
        }
    }
}

#[cfg(windows)]
pub(crate) fn windows_directory() -> String {
    let mut directory = vec![0; 260];
    let mut len = unsafe { GetWindowsDirectoryW(Some(&mut directory)) } as usize;
    if len >= directory.len() && len < 32_768 {
        directory.resize(len + 1, 0);
        len = unsafe { GetWindowsDirectoryW(Some(&mut directory)) } as usize;
    }
    if len > 0 && len < directory.len() {
        String::from_utf16_lossy(&directory[..len])
    } else {
        String::new()
    }
}

/// A display category, not a signature check or permission to terminate a process.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn windows_component(path: &str, version: &VersionInfo, system_root: &str) -> bool {
    if system_root.is_empty()
        || !version
            .company
            .as_deref()
            .is_some_and(|v| v.eq_ignore_ascii_case("Microsoft Corporation"))
        || !version.product_name.as_deref().is_some_and(|v| {
            v.replace('®', "")
                .eq_ignore_ascii_case("Microsoft Windows Operating System")
        })
    {
        return false;
    }
    let path = path.replace('/', "\\").to_lowercase();
    let root = format!("{}\\", system_root.trim_end_matches('\\').to_lowercase());
    let Some(relative) = path.strip_prefix(&root) else {
        return false;
    };
    // Third-party drivers and temp installers can also live under Windows.
    // Require OS version metadata and an OS component location together.
    match relative.split_once('\\') {
        None => !relative.is_empty(),
        Some((dir, _)) => matches!(
            dir,
            "system32" | "syswow64" | "systemapps" | "winsxs" | "servicing"
        ),
    }
}

/// String fields from an executable's version resource.
#[derive(Debug, Default, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VersionInfo {
    pub description: Option<String>,
    pub company: Option<String>,
    pub product_name: Option<String>,
    pub file_version: Option<String>,
}

#[cfg(windows)]
pub fn version_info(path: &str) -> VersionInfo {
    let wpath = wide(path);
    let size = unsafe { GetFileVersionInfoSizeW(PCWSTR(wpath.as_ptr()), None) };
    if size == 0 {
        return VersionInfo::default();
    }
    let mut data = vec![0u8; size as usize];
    if unsafe { GetFileVersionInfoW(PCWSTR(wpath.as_ptr()), None, size, data.as_mut_ptr().cast()) }
        .is_err()
    {
        return VersionInfo::default();
    }

    // A value of the block, and its length as Windows gives it: in bytes for the
    // translations, in characters for a string.
    let value = |name: &str| {
        let mut ptr = std::ptr::null_mut();
        let mut len = 0u32;
        let name = wide(name);
        unsafe {
            VerQueryValueW(
                data.as_ptr().cast(),
                PCWSTR(name.as_ptr()),
                &mut ptr,
                &mut len,
            )
        }
        .as_bool()
        .then_some((ptr as *const u16, len as usize))
    };

    // Prefer the first declared translation, then the common English fallbacks.
    let mut prefixes = Vec::new();
    if let Some((ptr, bytes)) = value(r"\VarFileInfo\Translation") {
        for pair in units_within(&data, ptr, bytes / 2).as_chunks::<2>().0 {
            prefixes.push(format!(r"\StringFileInfo\{:04x}{:04x}\", pair[0], pair[1]));
        }
    }
    prefixes.push(r"\StringFileInfo\040904b0\".into());
    prefixes.push(r"\StringFileInfo\040904e4\".into());

    let query = |field: &str| -> Option<String> {
        prefixes.iter().find_map(|prefix| {
            let (ptr, len) = value(&format!("{prefix}{field}"))?;
            version_string(units_within(&data, ptr, len))
        })
    };

    VersionInfo {
        description: query("FileDescription"),
        company: query("CompanyName"),
        product_name: query("ProductName"),
        file_version: query("FileVersion"),
    }
}

/// The `len` units at `ptr`, those of them that lie in `data`: any program
/// can hold a version resource that states other lengths than it has.
#[cfg(windows)]
fn units_within(data: &[u8], ptr: *const u16, len: usize) -> &[u16] {
    let Some(at) = (ptr as usize)
        .checked_sub(data.as_ptr() as usize)
        .filter(|at| *at < data.len() && ptr.is_aligned())
    else {
        return &[];
    };
    let len = len.min((data.len() - at) / 2);
    unsafe { std::slice::from_raw_parts(ptr, len) }
}

#[cfg(windows)]
fn version_string(value: &[u16]) -> Option<String> {
    // An overstated resource length can include data after the terminator.
    let s = from_wide(value);
    let s = s.trim();
    (!s.is_empty()).then(|| s.to_owned())
}

#[cfg(windows)]
fn extract_icon_png(path: &str) -> Option<Vec<u8>> {
    let wpath = wide(path);
    let extended = path.starts_with(r"\\?\");
    if !extended {
        let mut info = SHFILEINFOW::default();
        let result = unsafe {
            SHGetFileInfoW(
                PCWSTR(wpath.as_ptr()),
                FILE_FLAGS_AND_ATTRIBUTES(0),
                Some(&mut info),
                std::mem::size_of::<SHFILEINFOW>() as u32,
                SHGFI_ICON | SHGFI_LARGEICON,
            )
        };
        let rgba = icons::take_icon(info.hIcon);
        if result != 0
            && let Some((w, h, px)) = rgba
            && px.as_chunks::<4>().0.iter().any(|p| p[3] != 0)
        {
            return encode_png(w, h, &px);
        }
        // Shell startup can race other file lookups. Only use the PE
        // fallback on absolute drive paths, never on raw NT device names.
        if !matches!(path.as_bytes(), [letter, b':', b'\\'|b'/', ..] if letter.is_ascii_alphabetic())
            || !path
                .as_bytes()
                .last_chunk::<4>()
                .is_some_and(|s| s.eq_ignore_ascii_case(b".exe"))
        {
            return None;
        }
    }
    let mut icon = HICON::default();
    let result =
        unsafe { SHDefExtractIconW(PCWSTR(wpath.as_ptr()), 0, 0, Some(&mut icon), None, 32) };
    let (w, h, px) = icons::take_icon(icon)?;
    if result.is_err() || px.as_chunks::<4>().0.iter().all(|p| p[3] == 0) {
        return None;
    }
    encode_png(w, h, &px)
}

/// Reads an icon's pixels as straight-alpha RGBA.
#[cfg(windows)]
unsafe fn hicon_to_rgba(icon: HICON) -> Option<(u32, u32, Vec<u8>)> {
    let mut ii = ICONINFO::default();
    unsafe { GetIconInfo(icon, &mut ii) }.ok()?;
    let result = unsafe { read_icon_bitmaps(ii.hbmColor, Some(ii.hbmMask)) };
    unsafe {
        if !ii.hbmColor.is_invalid() {
            let _ = DeleteObject(ii.hbmColor.into());
        }
        if !ii.hbmMask.is_invalid() {
            let _ = DeleteObject(ii.hbmMask.into());
        }
    }
    result
}

#[cfg(windows)]
unsafe fn read_icon_bitmaps(color: HBITMAP, mask: Option<HBITMAP>) -> Option<(u32, u32, Vec<u8>)> {
    if color.is_invalid() {
        return None; // Monochrome icons are not worth supporting.
    }
    let mut bm = BITMAP::default();
    let got = unsafe {
        GetObjectW(
            color.into(),
            std::mem::size_of::<BITMAP>() as i32,
            Some((&mut bm as *mut BITMAP).cast()),
        )
    };
    if got == 0 || bm.bmWidth <= 0 || bm.bmHeight <= 0 || bm.bmWidth > 256 || bm.bmHeight > 256 {
        return None;
    }
    let (w, h) = (bm.bmWidth, bm.bmHeight);
    let header = BITMAPINFOHEADER {
        biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: w,
        biHeight: -h, // top-down
        biPlanes: 1,
        biBitCount: 32,
        biCompression: BI_RGB.0,
        ..Default::default()
    };

    let hdc = unsafe { GetDC(None) };
    let read = |bitmap: HBITMAP| -> Option<Vec<u8>> {
        let mut px = vec![0u8; (w * h * 4) as usize];
        let mut bmi = BITMAPINFO {
            bmiHeader: header,
            ..Default::default()
        };
        let lines = unsafe {
            GetDIBits(
                hdc,
                bitmap,
                0,
                h as u32,
                Some(px.as_mut_ptr().cast()),
                &mut bmi,
                DIB_RGB_COLORS,
            )
        };
        (lines == h).then_some(px)
    };
    let mut px = read(color);
    if let Some(px) = px.as_mut()
        && let Some(mask) = mask
        && !px.as_chunks::<4>().0.iter().any(|p| p[3] != 0)
    {
        // Legacy icon without an alpha channel: derive alpha from the AND mask.
        match (!mask.is_invalid()).then(|| read(mask)).flatten() {
            Some(m) => {
                for (p, m) in px
                    .as_chunks_mut::<4>()
                    .0
                    .iter_mut()
                    .zip(m.as_chunks::<4>().0)
                {
                    p[3] = if m[0] == 0 { 255 } else { 0 };
                }
            }
            None => px
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .for_each(|p| p[3] = 255),
        }
    }
    unsafe {
        ReleaseDC(None, hdc);
    }

    let mut px = px?;
    for p in px.as_chunks_mut::<4>().0 {
        p.swap(0, 2); // BGRA -> RGBA
    }
    Some((w as u32, h as u32, px))
}

#[cfg(windows)]
fn encode_png(w: u32, h: u32, rgba: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(rgba.len() / 2);
    {
        let mut enc = png::Encoder::new(&mut out, w, h);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        enc.set_compression(png::Compression::Fast);
        let mut writer = enc.write_header().ok()?;
        writer.write_image_data(rgba).ok()?;
    }
    Some(out)
}

#[cfg(test)]
#[cfg(windows)]
mod category_tests {
    use super::*;

    #[test]
    fn version_strings_stop_before_adjacent_resource_data() {
        // An overstated length includes padding and the next FileVersion block:
        // its 0x38-byte size, value length, type, and the start of its key.
        let value: Vec<_> = "WinSCP\0\08\u{c}\u{1}Fil".encode_utf16().collect();
        assert_eq!(version_string(&value).as_deref(), Some("WinSCP"));
    }

    #[test]
    fn version_values_outside_their_resource_are_not_read() {
        let block: Vec<u16> = (1..=8).collect();
        let bytes = unsafe { std::slice::from_raw_parts(block.as_ptr().cast::<u8>(), 16) };
        let at = |units: usize| block.as_ptr().wrapping_add(units);
        assert_eq!(units_within(bytes, at(2), 3), [3, 4, 5]);
        assert_eq!(units_within(bytes, at(6), 1000), [7, 8]);
        assert!(units_within(bytes, at(8), 1).is_empty());
        assert!(units_within(bytes, at(0).wrapping_sub(1), 1).is_empty());
        assert!(units_within(bytes, std::ptr::null(), 4).is_empty());
        assert_eq!(units_within(&bytes[..15], at(6), 2), [7]);
    }

    #[test]
    fn version_strings_empty_before_nul_allow_translation_fallback() {
        for value in ["", "\0", "\0FileVersion", " \t\r\n", " \t\0FileVersion"] {
            let value: Vec<_> = value.encode_utf16().collect();
            assert!(version_string(&value).is_none(), "{value:?}");
        }
    }

    #[test]
    fn version_strings_preserve_unicode_and_trim_whitespace_with_or_without_nul() {
        let expected = "工具 🦀";
        for value in [format!(" \t{expected}\r\n"), format!(" \t{expected}\r\n\0")] {
            let value: Vec<_> = value.encode_utf16().collect();
            assert_eq!(version_string(&value).as_deref(), Some(expected));
        }
    }

    #[test]
    fn stalled_resolvers_keep_the_request_backlog_bounded_and_retryable() {
        let (queue, pending) = mpsc::sync_channel(MAX_PENDING_PATHS);
        let (apps, app_pending) = mpsc::sync_channel(MAX_PENDING_APPS);
        let store = MetaStore {
            inner: RwLock::default(),
            queue,
            remote_queue: Mutex::new(None),
            self_weak: Weak::new(),
            apps,
            last_sweep: Mutex::new(None),
        };
        let begin = Instant::now();
        for serial in 0..20_000 {
            store.get_or_request(&format!(r"c:\pressure\{serial}\app.exe"));
            store.app_or_request(&Identity {
                full_name: format!("package-{serial}").into(),
                aumid: Some("Package!App".into()),
            });
        }
        let inner = store.inner.read().unwrap();
        println!(
            "paths={} apps={} elapsed_ms={}",
            inner.pending.len(),
            inner.apps_pending.len(),
            begin.elapsed().as_millis()
        );
        assert!(inner.pending.len() <= 512 && inner.apps_pending.len() <= 64);
        drop(inner);
        let path = pending.try_recv().unwrap();
        store.insert(&path, VersionInfo::default(), None, "");
        let identity = app_pending.try_recv().unwrap();
        store.insert_app(identity, AppMeta::default());
        store.get_or_request(r"c:\pressure\retry.exe");
        let retry = Identity {
            full_name: "retry-package".into(),
            aumid: Some("Package!App".into()),
        };
        store.app_or_request(&retry);
        let inner = store.inner.read().unwrap();
        assert!(inner.pending.contains_key(r"c:\pressure\retry.exe"));
        assert!(inner.apps_pending.contains(&(retry.full_name, retry.aumid)));
    }

    #[test]
    fn pending_metadata_has_a_byte_budget_and_closed_workers_leave_no_pending_entries() {
        let (queue, pending) = mpsc::sync_channel(MAX_PENDING_PATHS);
        let (apps, app_pending) = mpsc::sync_channel(MAX_PENDING_APPS);
        let store = MetaStore {
            inner: RwLock::default(),
            queue,
            remote_queue: Mutex::new(None),
            self_weak: Weak::new(),
            apps,
            last_sweep: Mutex::new(None),
        };
        for n in 0..100 {
            store.get_or_request(&format!("c:\\{n}\\{}.exe", "x".repeat(32 * 1024)));
        }
        let before = store.inner.read().unwrap().pending_bytes;
        assert!(before > MAX_PENDING_BYTES / 2 && before <= MAX_PENDING_BYTES);
        for path in pending.try_iter() {
            store.insert(&path, VersionInfo::default(), None, "");
        }
        assert_eq!(store.inner.read().unwrap().pending_bytes, 0);
        drop(pending);
        drop(app_pending);
        store.get_or_request(r"c:\closed-worker.exe");
        store.app_or_request(&Identity {
            full_name: "closed-worker".into(),
            aumid: Some("Package!App".into()),
        });
        let inner = store.inner.read().unwrap();
        assert!(inner.pending.is_empty() && inner.apps_pending.is_empty());
    }

    #[test]
    fn device_paths_need_a_win32_namespace_for_file_metadata() {
        use windows::Win32::Storage::FileSystem::QueryDosDeviceW;

        // Mirror the resolver worker's COM apartment for the Shell calls below.
        let _apartment = ShellApartment::enter().unwrap();

        let root = windows_directory();
        let drive = wide(&root[..2]);
        let mut target = [0u16; 32768];
        assert!(unsafe { QueryDosDeviceW(PCWSTR(drive.as_ptr()), Some(&mut target)) } > 0);
        let native = format!(
            "{}{}\\explorer.exe",
            crate::util::from_wide(&target),
            &root[2..]
        );
        let win32 = format!(r"\\?\GLOBALROOT{native}");
        assert!(version_info(&native).description.is_none());
        assert!(extract_icon_png(&native).is_none());
        assert!(version_info(&win32).description.is_some());
        assert!(extract_icon_png(&win32).is_some());
        let ordinary = format!(r"{root}\explorer.exe");
        assert_eq!(
            version_info(&win32).description,
            version_info(&ordinary).description
        );
        assert!(extract_icon_png(&ordinary).is_some());
    }

    fn windows_version() -> VersionInfo {
        VersionInfo {
            company: Some("Microsoft Corporation".into()),
            product_name: Some("Microsoft® Windows® Operating System".into()),
            ..VersionInfo::default()
        }
    }

    #[test]
    fn os_metadata_requires_a_component_location_in_the_actual_windows_directory() {
        let version = windows_version();
        for path in [
            r"D:\WinNT\explorer.exe",
            r"d:\WINNT\System32\svchost.exe",
            r"D:\WinNT\SysWOW64\dllhost.exe",
            r"D:\WinNT\SystemApps\Shell\ShellExperienceHost.exe",
            r"D:\WinNT\WinSxS\component\worker.exe",
        ] {
            assert!(windows_component(path, &version, r"D:\WinNT"), "{path}");
        }
        for path in [
            r"C:\Windows\System32\svchost.exe",
            r"D:\WinNT-copy\System32\svchost.exe",
            r"D:\Apps\svchost.exe",
            r"D:\WinNT\Temp\setup.exe",
            r"D:\WinNT\Installer\setup.exe",
        ] {
            assert!(!windows_component(path, &version, r"D:\WinNT"), "{path}");
        }
        assert!(!windows_component(r"D:\WinNT\explorer.exe", &version, ""));
    }

    #[test]
    fn third_party_drivers_and_other_microsoft_products_are_not_windows_components() {
        let path = r"C:\Windows\System32\service.exe";
        for (company, product) in [
            ("Realtek", "Realtek HD Audio Universal Service"),
            ("Microsoft Corporation", "Microsoft Edge WebView2"),
            ("Microsoft Corporation", "Microsoft Office"),
            ("Example", "Microsoft Windows Operating System"),
        ] {
            let version = VersionInfo {
                company: Some(company.into()),
                product_name: Some(product.into()),
                ..VersionInfo::default()
            };
            assert!(!windows_component(path, &version, r"C:\Windows"));
        }
        assert!(!windows_component(
            path,
            &VersionInfo::default(),
            r"C:\Windows"
        ));
    }

    #[test]
    fn icon_retry_expires_and_is_bounded_until_a_successful_refresh() {
        let store = MetaStore::inactive();
        let path = r"C:\Apps\Contoso\Retry.exe";
        for attempt in 0..4 {
            let unread = OwnIcon {
                transient: true,
                ..Default::default()
            };
            store.insert_file(path, VersionInfo::default(), unread, "", None);
            let cached = store.get_or_request(path).unwrap();
            assert_eq!(
                cached.needs_refresh(Instant::now() + Duration::from_secs(240)),
                attempt < 3
            );
        }
        store.insert(path, VersionInfo::default(), Some(vec![4, 5, 6]), "");
        let cached = store.get_or_request(path).unwrap();
        assert!(cached.icon.is_some());
        assert!(!cached.needs_refresh(Instant::now() + KEEP_IDLE));
    }

    #[test]
    fn snapshot_owned_artwork_survives_collection_and_releases_its_variants() {
        let store = MetaStore::inactive();
        let start = Instant::now();
        let family = icons::window(&store, 2, 1, &[255, 255, 255, 255, 0, 0, 0, 0]).unwrap();
        let main = family.normal.id;
        let light = family.light.as_ref().unwrap().id;
        assert_ne!(main, light);
        store.sweep_at(start);
        assert!(store.icon_png(main).is_some() && store.icon_png(light).is_some());
        drop(family);
        store.sweep_at(start + SWEEP_EVERY);
        assert!(store.icon_png(main).is_none() && store.icon_png(light).is_none());
    }

    #[test]
    fn executables_with_the_same_icon_share_one_image() {
        let store = MetaStore::new();
        let add = |path: &str, png: &[u8]| {
            store.insert(path, VersionInfo::default(), Some(png.to_vec()), "");
            store.get_or_request(path).unwrap().icon.unwrap()
        };
        let first = add(r"C:\build\a\build-script-build.exe", &[1, 2, 3]);
        let second = add(r"C:\build\b\build-script-build.exe", &[1, 2, 3]);
        let other = add(r"C:\Apps\tool.exe", &[4, 5, 6]);
        assert_eq!(first, second);
        assert_ne!(first, other);
        assert_eq!(store.inner.read().unwrap().icons.len(), 2);
        assert_eq!(&*store.icon_png(other).unwrap(), &[4, 5, 6]);
    }

    #[test]
    fn paths_no_process_runs_are_forgotten_after_a_while() {
        let store = MetaStore::new();
        let cached = |path: &str| store.inner.read().unwrap().by_path.contains_key(path);
        for path in [r"c:\apps\running.exe", r"c:\build\once.exe"] {
            store.insert(path, VersionInfo::default(), None, "");
        }
        let running = store.get_or_request(r"C:\Apps\running.exe").unwrap();
        let start = Instant::now();
        store.sweep_at(start);
        assert!(cached(r"c:\build\once.exe"));
        // Not yet idle for long enough, and not swept again within a minute.
        store.sweep_at(start + KEEP_IDLE - SWEEP_EVERY / 2);
        store.sweep_at(start + KEEP_IDLE + SWEEP_EVERY / 4);
        assert!(cached(r"c:\build\once.exe"));
        let later = start + KEEP_IDLE + SWEEP_EVERY;
        store.sweep_at(later);
        assert!(!cached(r"c:\build\once.exe"));
        assert!(cached(r"c:\apps\running.exe"));
        // Once its last process exits, the running one goes the same way.
        drop(running);
        store.sweep_at(later + SWEEP_EVERY);
        store.sweep_at(later + SWEEP_EVERY * 2 + KEEP_IDLE);
        assert!(!cached(r"c:\apps\running.exe"));
    }

    #[test]
    fn unique_icons_and_package_versions_are_reclaimed_after_idle_expiry() {
        let store = MetaStore::new();
        let start = Instant::now();
        for id in 0u32..4096 {
            let mut png = vec![0; 4096];
            png[..4].copy_from_slice(&id.to_le_bytes());
            store.insert(
                &format!(r"c:\build\{id}\app.exe"),
                VersionInfo::default(),
                Some(png),
                "",
            );
            let mut app = AppMeta::default();
            app.package_apps = Some(1);
            store.insert_app(
                Identity {
                    full_name: format!("TestPackage_{id}").into(),
                    aumid: Some("TestPackage!App".into()),
                },
                app,
            );
        }
        store.sweep_at(start);
        store.sweep_at(start + KEEP_IDLE + SWEEP_EVERY);
        let inner = store.inner.read().unwrap();
        assert!(inner.by_path.is_empty());
        assert!(
            inner.icons.is_empty(),
            "{} orphaned icons remain after expiry",
            inner.icons.len()
        );
        assert!(
            inner.apps.is_empty(),
            "{} obsolete package versions remain after expiry",
            inner.apps.len()
        );
        assert!(
            inner.package_apps.is_empty(),
            "{} obsolete package counts remain after expiry",
            inner.package_apps.len()
        );
    }

    #[test]
    fn displayed_icons_survive_expiry_and_reclaimed_ids_are_never_reused() {
        let store = MetaStore::new();
        let path = r"c:\apps\paused.exe";
        store.insert(path, VersionInfo::default(), Some(vec![1, 2, 3]), "");
        let id = store.get_or_request(path).unwrap().icon.unwrap();
        let displayed = store.icon_png(id).unwrap();
        let start = Instant::now();
        store.sweep_at(start);
        store.sweep_at(start + KEEP_IDLE + SWEEP_EVERY);
        assert!(store.inner.read().unwrap().by_path.is_empty());
        assert!(Arc::ptr_eq(&displayed, &store.icon_png(id).unwrap()));
        drop(displayed);
        store.sweep_at(start + KEEP_IDLE + SWEEP_EVERY * 2);
        assert!(store.icon_png(id).is_none());
        store.insert(path, VersionInfo::default(), Some(vec![4, 5, 6]), "");
        assert_ne!(store.get_or_request(path).unwrap().icon, Some(id));
    }

    #[test]
    fn a_program_without_an_icon_of_its_own_is_told_from_one_with() {
        // The shell's image cache needs an apartment, as the worker has.
        let _apartment = ShellApartment::enter();
        let generic = icons::generic();
        assert!(generic.is_some());
        // A test program embeds no icon; Windows' own Explorer does.
        let bare = std::env::current_exe().unwrap();
        assert!(extract_icon_png(&bare.to_string_lossy()) == generic);
        let explorer = format!(r"{}\explorer.exe", windows_directory());
        let own = extract_icon_png(&explorer);
        assert!(own.is_some() && own != generic);
    }

    #[test]
    fn running_packaged_apps_keep_metadata_until_their_last_process_exits() {
        let store = MetaStore::new();
        let identity = Identity {
            full_name: "TestPackage_1".into(),
            aumid: Some("TestPackage!App".into()),
        };
        let mut app = AppMeta::default();
        app.package_apps = Some(1);
        store.insert_app(identity.clone(), app);
        assert_eq!(store.cached_package_apps("TestPackage_1"), Some(1));
        let running = store.app_or_request(&identity).unwrap();
        let start = Instant::now();
        store.sweep_at(start);
        store.sweep_at(start + KEEP_IDLE + SWEEP_EVERY);
        assert!(Arc::ptr_eq(
            &running,
            &store.app_or_request(&identity).unwrap()
        ));
        assert_eq!(store.cached_package_apps("TestPackage_1"), Some(1));
        drop(running);
        let idle = start + KEEP_IDLE + SWEEP_EVERY * 2;
        store.sweep_at(idle);
        store.sweep_at(idle + KEEP_IDLE + SWEEP_EVERY);
        assert!(store.inner.read().unwrap().apps.is_empty());
        assert_eq!(store.cached_package_apps("TestPackage_1"), None);
    }

    #[test]
    fn clean_file_description_strips_redundant_exe_suffix_only() {
        assert_eq!(
            clean_file_description(r"C:\Apps\contoso.exe", "Contoso.exe".into()),
            "Contoso"
        );
        assert_eq!(
            clean_file_description(r"C:\Apps\My App.exe", "My App.EXE".into()),
            "My App"
        );
        assert_eq!(
            clean_file_description(r"C:\Apps\contoso_x64.exe", "ContosoApp.exe".into()),
            "ContosoApp"
        );
        // Phrases, non-.exe names and bare ".exe" stay untouched.
        assert_eq!(
            clean_file_description(r"C:\Apps\helper.exe", "Launcher for tool.exe".into()),
            "Launcher for tool.exe"
        );
        assert_eq!(
            clean_file_description(r"C:\Apps\paint.exe", "paint.net".into()),
            "paint.net"
        );
        assert_eq!(
            clean_file_description(r"C:\Apps\tool.exe", ".exe".into()),
            ".exe"
        );
    }

    #[test]
    fn thirty_days_of_metadata_churn_keep_only_live_icons() {
        let store = MetaStore::new();
        let start = Instant::now();
        for hour in 0..720 {
            for item in 0..128 {
                let serial: u32 = hour * 128 + item;
                store.insert(
                    &format!(r"c:\build\{serial}\app.exe"),
                    VersionInfo::default(),
                    Some(serial.to_le_bytes().to_vec()),
                    "",
                );
            }
            let now = start + Duration::from_secs(u64::from(hour) * 3600);
            store.sweep_at(now);
            store.sweep_at(now + KEEP_IDLE + SWEEP_EVERY);
            let inner = store.inner.read().unwrap();
            assert!(inner.by_path.is_empty());
            assert!(inner.icons.is_empty());
            assert!(inner.icon_ids.is_empty());
            assert!(inner.icons.capacity() <= 256);
        }
    }

    #[test]
    #[ignore = "live GDI resource soak; run alone with --test-threads=1"]
    fn resource_soak_icon_extraction() {
        use windows::Win32::System::Threading::{
            GR_GDIOBJECTS, GR_USEROBJECTS, GetCurrentProcess, GetGuiResources,
            GetProcessHandleCount,
        };
        let counts = || unsafe {
            let process = GetCurrentProcess();
            let mut handles = 0;
            GetProcessHandleCount(process, &mut handles).unwrap();
            (
                handles,
                GetGuiResources(process, GR_GDIOBJECTS),
                GetGuiResources(process, GR_USEROBJECTS),
            )
        };
        // GLOBALROOT uses direct PE icon extraction, without Shell extensions.
        let path = format!(r"\\?\{}\explorer.exe", windows_directory());
        for _ in 0..10 {
            assert!(extract_icon_png(&path).is_some());
        }
        let before = counts();
        for batch in 0..8 {
            for _ in 0..250 {
                assert!(extract_icon_png(&path).is_some());
            }
            let after = counts();
            println!(
                "icon extraction batch={} handles={} gdi={} user={}",
                batch + 1,
                after.0,
                after.1,
                after.2
            );
            assert!(after.0 <= before.0 + 4);
            assert_eq!((after.1, after.2), (before.1, before.2));
        }
    }
}

#[cfg(all(test, windows))]
mod fuzz {
    use super::*;

    fn block(path: &str) -> Vec<u8> {
        let path = wide(path);
        unsafe {
            let size = GetFileVersionInfoSizeW(PCWSTR(path.as_ptr()), None);
            let mut data = vec![0u8; size as usize];
            GetFileVersionInfoW(PCWSTR(path.as_ptr()), None, size, data.as_mut_ptr().cast())
                .unwrap();
            data
        }
    }

    unsafe extern "system" {
        fn BeginUpdateResourceW(file: PCWSTR, delete: i32) -> isize;
        fn UpdateResourceW(
            update: isize,
            kind: usize,
            name: usize,
            language: u16,
            data: *const u8,
            size: u32,
        ) -> i32;
        fn EndUpdateResourceW(update: isize, discard: i32) -> i32;
    }

    /// A program file whose version resource can be replaced: never run.
    struct Program {
        path: std::path::PathBuf,
        bytes: Vec<u8>,
        /// Where the resource and the entry that says its size are.
        data: usize,
        entry: usize,
        room: usize,
    }

    impl Program {
        fn new(name: &str, room: usize) -> Self {
            let root = std::env::var("SystemRoot").unwrap();
            let folder =
                std::env::temp_dir().join(format!("argus-fuzz-version-{}", std::process::id()));
            std::fs::create_dir_all(&folder).unwrap();
            let path = folder.join(name);
            std::fs::write(
                &path,
                std::fs::read(format!(r"{root}\System32\where.exe")).unwrap(),
            )
            .unwrap();
            let mark: Vec<u8> = (0..room).map(|i| (i * 31 % 251) as u8).collect();
            let wpath = wide(&path.to_string_lossy());
            unsafe {
                let update = BeginUpdateResourceW(PCWSTR(wpath.as_ptr()), 1);
                assert_ne!(update, 0);
                assert_ne!(
                    UpdateResourceW(update, 16, 1, 0x409, mark.as_ptr(), room as u32),
                    0
                );
                assert_ne!(EndUpdateResourceW(update, 0), 0);
            }
            let bytes = std::fs::read(&path).unwrap();
            let data = bytes.windows(room).position(|w| w == mark).unwrap();
            // The one resource data entry left: RVA, size, code page 0, reserved 0.
            let size = (room as u32).to_le_bytes();
            let entry = (0..data)
                .rev()
                .find(|&at| bytes[at..at + 4] == size && bytes[at + 4..at + 12] == [0; 8])
                .unwrap();
            Self {
                path,
                bytes,
                data,
                entry,
                room,
            }
        }

        fn set(&mut self, resource: &[u8]) {
            let size = resource.len().min(self.room);
            self.bytes[self.entry..self.entry + 4].copy_from_slice(&(size as u32).to_le_bytes());
            let place = &mut self.bytes[self.data..self.data + self.room];
            place.fill(0);
            place[..size].copy_from_slice(&resource[..size]);
            std::fs::write(&self.path, &self.bytes).unwrap();
        }
    }

    impl Drop for Program {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(self.path.parent().unwrap());
        }
    }

    /// The version resource of any program that runs, damaged in the file and
    /// read through Windows, as `version_info` gets it.
    #[test]
    fn fuzz_version_files() {
        let root = std::env::var("SystemRoot").unwrap();
        let mut program = Program::new("fuzz.exe", 4096);
        let seeds = [r"System32\kernel32.dll", r"System32\notepad.exe"].map(|name| {
            let block = block(&format!(r"{root}\{name}"));
            let length = u16::from_le_bytes([block[0], block[1]]) as usize;
            block[..length.min(block.len())].to_vec()
        });
        // The whole path works before it is damaged.
        program.set(&seeds[0]);
        let read = version_info(&program.path.to_string_lossy());
        assert_eq!(
            read.company.as_deref(),
            Some("Microsoft Corporation"),
            "{read:?}"
        );
        argus_fuzz::Fuzz::new("core-version-files", seeds)
            .longest(4096)
            .cases(50)
            .run(|input| {
                program.set(input);
                std::hint::black_box(version_info(&program.path.to_string_lossy()));
            });
    }
}
