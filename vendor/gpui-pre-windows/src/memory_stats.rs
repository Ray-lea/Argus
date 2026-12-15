//! Process totals. The diagnostic reader never enters a renderer or locks an atlas.
use crate::DirectXDevices;
use gpui::AtlasTextureKind;
use std::sync::{
    OnceLock,
    atomic::{AtomicU64, Ordering::Relaxed},
};
use windows::{Win32::Foundation::DXGI_STATUS_OCCLUDED, core::HRESULT};

static DRAWS: AtomicU64 = AtomicU64::new(0);
static WINDOWS: AtomicU64 = AtomicU64::new(0);

pub(crate) fn windows(count: usize) {
    WINDOWS.store(count as u64, Relaxed);
}
static PRESENTS: AtomicU64 = AtomicU64::new(0);
static NON_OK: AtomicU64 = AtomicU64::new(0);
static OCCLUDED: AtomicU64 = AtomicU64::new(0);
static LOSSES: AtomicU64 = AtomicU64::new(0);
static LAYERS: AtomicU64 = AtomicU64::new(0);
static LUID: AtomicU64 = AtomicU64::new(0);
static NOTIFY: OnceLock<fn(DeviceEvent)> = OnceLock::new();
static PAGES: [(AtomicU64, AtomicU64); 4] = [const { (AtomicU64::new(0), AtomicU64::new(0)) }; 4];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeviceEvent {
    Lost,
    Rebuilt,
    Switched,
}

/// Invalidation also covers healthy replacements. Only the device health
/// check starts a loss episode, which can span several recovery attempts.
#[derive(Default)]
pub(crate) struct DeviceRecovery {
    lost: bool,
}

impl DeviceRecovery {
    pub(crate) fn lost(&mut self) {
        if !std::mem::replace(&mut self.lost, true) {
            device(DeviceEvent::Lost);
        }
    }

    pub(crate) fn recovered(&mut self) {
        device(if std::mem::take(&mut self.lost) {
            DeviceEvent::Rebuilt
        } else {
            DeviceEvent::Switched
        });
    }
}

pub fn on_device_event(callback: fn(DeviceEvent)) {
    let _ = NOTIFY.set(callback);
}

#[derive(Clone, Copy, Default)]
pub struct Stats {
    pub windows: u64,
    pub draws: u64,
    pub presents: u64,
    pub non_ok: u64,
    pub occluded: u64,
    pub losses: u64,
    pub layers: u64,
    pub adapter_luid: u64,
    /// (count, bytes) for monochrome, color (including coverage), subpixel and spare.
    pub pages: [(u64, u64); 4],
}

pub fn frame_counts() -> (u64, u64, u64) {
    (
        DRAWS.load(Relaxed),
        PRESENTS.load(Relaxed),
        OCCLUDED.load(Relaxed),
    )
}

pub fn snapshot() -> Stats {
    let (draws, presents, occluded) = frame_counts();
    Stats {
        windows: WINDOWS.load(Relaxed),
        draws,
        presents,
        non_ok: NON_OK.load(Relaxed),
        occluded,
        losses: LOSSES.load(Relaxed),
        layers: LAYERS.load(Relaxed),
        adapter_luid: LUID.load(Relaxed),
        pages: PAGES
            .each_ref()
            .map(|(n, bytes)| (n.load(Relaxed), bytes.load(Relaxed))),
    }
}

pub(crate) fn adapter(devices: &DirectXDevices) {
    let luid = unsafe { devices.adapter.GetDesc1() }.map_or(0, |desc| {
        (u64::from(desc.AdapterLuid.HighPart as u32) << 32) | u64::from(desc.AdapterLuid.LowPart)
    });
    LUID.store(luid, Relaxed);
}

fn device(event: DeviceEvent) {
    if matches!(event, DeviceEvent::Lost) {
        LOSSES.fetch_add(1, Relaxed);
    }
    if let Some(notify) = NOTIFY.get() {
        notify(event);
    }
}

pub(crate) fn draw() {
    DRAWS.fetch_add(1, Relaxed);
}

pub(crate) fn present(result: HRESULT) {
    PRESENTS.fetch_add(1, Relaxed);
    if result.0 != 0 {
        NON_OK.fetch_add(1, Relaxed);
        if result == DXGI_STATUS_OCCLUDED {
            OCCLUDED.fetch_add(1, Relaxed);
        }
    }
}

pub(crate) struct Layers(u64);

impl Layers {
    pub(crate) fn new(count: usize) -> Self {
        LAYERS.fetch_add(count as u64, Relaxed);
        Self(count as u64)
    }
}

impl Drop for Layers {
    fn drop(&mut self) {
        LAYERS.fetch_sub(self.0, Relaxed);
    }
}

pub(crate) struct Page {
    bucket: usize,
    bytes: u64,
}

impl Page {
    pub(crate) fn new(kind: Option<AtlasTextureKind>, bytes: u64) -> Self {
        let bucket = match kind {
            Some(AtlasTextureKind::Monochrome) => 0,
            Some(AtlasTextureKind::Polychrome | AtlasTextureKind::Coverage) => 1,
            Some(AtlasTextureKind::Subpixel) => 2,
            None => 3,
        };
        let (count, size) = &PAGES[bucket];
        count.fetch_add(1, Relaxed);
        size.fetch_add(bytes, Relaxed);
        Self { bucket, bytes }
    }
}

impl Drop for Page {
    fn drop(&mut self) {
        let (count, size) = &PAGES[self.bucket];
        count.fetch_sub(1, Relaxed);
        size.fetch_sub(self.bytes, Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::{AtlasTextureKind, DXGI_STATUS_OCCLUDED, HRESULT, Layers, Page, present, snapshot};

    #[test]
    #[ignore = "process counters; run separately from other renderer tests"]
    fn page_lifetime_reuse_layers_and_present_status() {
        let previous = snapshot();
        let mut page = Page::new(Some(AtlasTextureKind::Coverage), 1024);
        let layers = Layers::new(4);
        assert_eq!(snapshot().pages[1].1, previous.pages[1].1 + 1024);
        page = Page::new(None, page.bytes);
        assert_eq!(snapshot().pages[1], previous.pages[1]);
        assert_eq!(snapshot().pages[3].0, previous.pages[3].0 + 1);
        assert_eq!(snapshot().layers, previous.layers + 4);
        drop((page, layers));
        present(HRESULT(0));
        present(DXGI_STATUS_OCCLUDED);
        present(HRESULT(-1));
        let end = snapshot();
        assert_eq!(end.pages, previous.pages);
        assert_eq!(end.layers, previous.layers);
        assert_eq!(end.presents, previous.presents + 3);
        assert_eq!(end.non_ok, previous.non_ok + 2);
        assert_eq!(end.occluded, previous.occluded + 1);
    }

    #[test]
    fn replacements_do_not_start_a_loss_and_retries_share_one_loss() {
        use super::{DeviceEvent::*, DeviceRecovery, on_device_event};
        use std::sync::Mutex;

        static EVENTS: Mutex<Vec<super::DeviceEvent>> = Mutex::new(Vec::new());
        on_device_event(|event| EVENTS.lock().unwrap().push(event));
        let before = snapshot().losses;
        let mut recovery = DeviceRecovery::default();
        recovery.recovered();
        assert_eq!(snapshot().losses, before);
        recovery.lost();
        recovery.lost();
        recovery.recovered();
        recovery.recovered();
        assert_eq!(snapshot().losses, before + 1);
        assert_eq!(*EVENTS.lock().unwrap(), [Switched, Lost, Rebuilt, Switched]);
    }
}
