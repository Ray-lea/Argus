//! Performance device rail layout, drag reorder, hide/restore, and host view shell.
use super::super::super::*;
use super::disk::disk_title;
use super::{battery_state, duration, gb, gb_symbol, ghz, missing, npu_percent, rail};
use crate::frontend::layout::{PERFORMANCE_DEVICE_PICKER, Side};
use argus_view_logic::disk_health_sheet::disk_kind;
use charts::{Line, RateScale, Scale};
use gpui_kit::base::ElementExt;
use gpui_kit::component::ActiveTheme;

/// Device rail row geometry.
pub(super) const ROW_HEIGHT: f32 = 58.;
pub(super) const ROW_PADDING_LEFT: f32 = 12.;
pub(super) const ROW_PADDING: f32 = 8.;
pub(super) const PREVIEW_WIDTH: f32 = 76.;
pub(super) const PREVIEW_GAP: f32 = 10.;
pub(super) const ROW_GAP: f32 = 4.;
/// The text size of a row's lines under its title.
const SMALL_TEXT: f32 = 12.;
pub(super) const SIDE_DEFAULT: f32 = 248.;
pub(super) const SIDE_MIN: f32 = 200.;
pub(super) const SIDE_MAX: f32 = 440.;
/// Space between the device list and the detail card.
pub(super) const PAGE_GAP: f32 = 12.;
/// The narrowest chart beside the device list: below it the list folds
/// away and the toolbar switches devices instead.
const MIN_DEVICE_GRAPH_WIDTH: f32 = 128.;
/// The detail card's border, both sides.
const CARD_BORDER_WIDTH: f32 = 2.;
/// The detail card's padding, both sides.
const CARD_HORIZONTAL_PADDING: f32 = 40.;
/// A detail card at most this tall (its content box) draws the chart
/// captions inside the frames: `@container perf (max-height: 640px)`.
const SHORT_CARD: f32 = 640.;

/// A row's height: its title and, under it, the device's name, both wrapped
/// to `width`, then one line of readings. The selection marker follows these
/// heights, including when the rail is resized or the user changes the base
/// font size.
pub(super) fn row_height(
    title: &str,
    model: Option<&str>,
    width: Pixels,
    window: &Window,
    cx: &App,
) -> Pixels {
    let readings = text_line_height(theme::font(SMALL_TEXT), window);
    let title = wrapped_height(title, 13., theme::LABEL_WEIGHT, width, window, cx);
    let model = model.map_or(px(0.), |model| {
        wrapped_height(model, SMALL_TEXT, FontWeight::NORMAL, width, window, cx)
    });
    px(ROW_HEIGHT).max(title + model + readings + px(2. * ROW_PADDING + 2.))
}

fn text_line_height(size: Pixels, window: &Window) -> Pixels {
    window.pixel_snap(theme::line_height().to_pixels(size.into(), window.rem_size()))
}

/// The height of `text` wrapped to `width`, at `size` in the theme's 13 px
/// base. Kept across frames: the list asks for every row on each of them.
fn wrapped_height(
    text: &str,
    size: f32,
    weight: FontWeight,
    width: Pixels,
    window: &Window,
    cx: &App,
) -> Pixels {
    type StyleSig = (u32, u32, u32, SharedString);
    /// The width and the text size, as bits.
    type Measure = (u32, u32);
    type HeightCache = (Option<StyleSig>, HashMap<Measure, HashMap<String, Pixels>>);
    thread_local! {
        static HEIGHTS: RefCell<HeightCache> = RefCell::new((None, HashMap::new()));
    }
    let sig = (
        f32::from(theme::font(13.)).to_bits(),
        f32::from(window.rem_size()).to_bits(),
        window.scale_factor().to_bits(),
        cx.theme().font_family.clone(),
    );
    let measure = (f32::from(width).to_bits(), size.to_bits());
    if let Some(cached) = HEIGHTS.with(|cache| {
        let mut cache = cache.borrow_mut();
        if cache.0.as_ref() != Some(&sig) {
            cache.0 = Some(sig.clone());
            cache.1.clear();
        }
        cache
            .1
            .get(&measure)
            .and_then(|by_text| by_text.get(text).copied())
    }) {
        return cached;
    }
    let size = theme::font(size);
    let line = text_line_height(size, window);
    let run = theme::text_run(text, weight, cx);
    let height = window
        .text_system()
        .shape_text(text.to_owned().into(), size, &[run], Some(width), None)
        .map_or(line, |lines| {
            lines.iter().map(|shaped| shaped.size(line).height).sum()
        });
    HEIGHTS.with(|cache| {
        let mut cache = cache.borrow_mut();
        let total: usize = cache.1.values().map(HashMap::len).sum();
        if total >= 256 {
            cache.1.clear();
        }
        cache
            .1
            .entry(measure)
            .or_default()
            .insert(text.to_owned(), height);
    });
    height
}

/// How far a storage pool member's row is indented under its storage space.
const MEMBER_INDENT: f32 = 16.;

#[derive(Clone)]
pub(in crate::frontend::pages::performance) struct Device {
    pub(in crate::frontend::pages::performance) id: String,
    pub(in crate::frontend::pages::performance) title: String,
    pub(in crate::frontend::pages::performance) model: String,
    pub(in crate::frontend::pages::performance) color: Hsla,
    pub(in crate::frontend::pages::performance) kind: &'static str,
    pub(in crate::frontend::pages::performance) index: usize,
    /// What the device is remembered by once hidden from the list (`rail::disk_key` and the like).
    pub(in crate::frontend::pages::performance) stable: String,
    /// A disk's number and first drive letter, which the list can order disks by.
    pub(in crate::frontend::pages::performance) disk: Option<(u64, Option<String>)>,
    /// A physical disk that is a member of a Storage Spaces pool: listed
    /// under the storage space that owns it, folded away until opened.
    pub(in crate::frontend::pages::performance) pool: bool,
    /// The Storage Spaces pool this disk belongs to, shared by its members
    /// and the virtual disk created from it.
    pub(in crate::frontend::pages::performance) pool_id: String,
    /// The physical disk's row id (`disk:<number>`) for a disk row or a
    /// drive letter's row: what the two display modes share.
    pub(in crate::frontend::pages::performance) disk_id: Option<String>,
}

impl Device {
    /// What the device is, shown under its title in the list: the processor,
    /// the memory's capacity and type, a disk's, adapter's, GPU's, NPU's or
    /// battery's model (issues #374, #480: the title alone tells neither two
    /// GPUs nor two adapters apart). None where it has none, or where it is
    /// the title itself.
    pub(in crate::frontend::pages::performance) fn model_line(&self) -> Option<&str> {
        let model = self.model.trim();
        (!model.is_empty() && model != self.title.trim()).then_some(model)
    }
}

pub(in crate::frontend::pages::performance) fn available_devices(
    snapshot: Option<&argus_core::Snapshot>,
    p: Palette,
    display: rail::DiskDisplay,
) -> Vec<Device> {
    let empty;
    let snapshot = match snapshot {
        Some(snapshot) => snapshot,
        None => {
            empty = argus_core::Snapshot::default();
            &empty
        }
    };
    let hw = &snapshot.hardware;
    let mut out = vec![
        Device {
            id: "cpu".into(),
            title: label("common.resource.cpu"),
            model: hw.cpu.name.clone(),
            color: p.cpu,
            kind: "cpu",
            index: 0,
            stable: "cpu".into(),
            disk: None,
            pool: false,
            pool_id: String::new(),
            disk_id: None,
        },
        Device {
            id: "memory".into(),
            title: label("common.resource.memory"),
            model: super::memory::memory_model(snapshot),
            color: p.memory,
            kind: "memory",
            index: 0,
            stable: "memory".into(),
            disk: None,
            pool: false,
            pool_id: String::new(),
            disk_id: None,
        },
    ];
    let disk_device = |index: usize, disk: &argus_core::hardware::DiskStats| {
        let info = &disk.info;
        Device {
            id: format!("disk:{}", info.index),
            title: disk_title(info),
            model: info.model.clone(),
            color: p.io,
            kind: "disk",
            index,
            stable: rail::disk_key(info),
            // Pool members are listed in their group, in the collector's
            // order, rather than sorted among the disks that stand alone.
            disk: (!info.storage_pool)
                .then(|| (u64::from(info.index), info.volumes.iter().min().cloned())),
            pool: info.storage_pool,
            pool_id: info.pool_id.clone(),
            disk_id: Some(format!("disk:{}", info.index)),
        }
    };
    match display {
        rail::DiskDisplay::Physical => {
            for (index, disk) in hw.disks.iter().enumerate() {
                out.push(disk_device(index, disk));
            }
        }
        rail::DiskDisplay::Letter => {
            let mut volumes = Vec::new();
            for (index, disk) in hw.disks.iter().enumerate() {
                let info = &disk.info;
                for letter in &info.volumes {
                    let rank = letter.as_bytes().first().copied().unwrap_or(0);
                    let volume = volume_label(letter);
                    // The volume's label, then the disk's own name: a row
                    // names both the volume and the drive it lives on.
                    let model = match (volume.is_empty(), info.model.trim().is_empty()) {
                        (true, _) => info.model.clone(),
                        (false, true) => volume,
                        (false, false) if volume == info.model.trim() => volume,
                        (false, false) => format!("{volume} · {}", info.model.trim()),
                    };
                    volumes.push((
                        rank,
                        Device {
                            id: format!("volume:{letter}"),
                            title: letter.clone(),
                            model,
                            color: p.io,
                            kind: "disk",
                            index,
                            stable: format!("volume:{letter}"),
                            disk: Some((u64::from(rank), Some(letter.clone()))),
                            pool: false,
                            // A volume of a storage space carries the pool,
                            // so its member disks nest under it like they do
                            // under the storage space disk.
                            pool_id: info.pool_id.clone(),
                            disk_id: Some(format!("disk:{}", info.index)),
                        },
                    ));
                }
            }
            volumes.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.id.cmp(&b.1.id)));
            out.extend(volumes.into_iter().map(|(_, device)| device));
            // The pool members themselves: folded under their volume row in
            // the folded pool display, or listed there in the expanded one.
            for (index, disk) in hw.disks.iter().enumerate() {
                if disk.info.storage_pool {
                    out.push(disk_device(index, disk));
                }
            }
        }
    }
    for (index, nic) in hw.nics.iter().enumerate() {
        let info = &nic.info;
        out.push(Device {
            id: format!("nic:{}", info.id),
            title: info.name.clone(),
            model: info.description.clone(),
            color: p.network,
            kind: "network",
            index,
            stable: rail::nic_key(info),
            disk: None,
            pool: false,
            pool_id: String::new(),
            disk_id: None,
        });
    }
    for (index, gpu) in hw.gpus.iter().enumerate() {
        let info = &gpu.info;
        out.push(Device {
            id: format!("gpu:{}", info.id),
            title: format!("{} {index}", label("common.resource.gpu")),
            model: info.name.clone(),
            color: p.gpu,
            kind: "gpu",
            index,
            stable: rail::gpu_key(info),
            disk: None,
            pool: false,
            pool_id: String::new(),
            disk_id: None,
        });
    }
    for (index, npu) in hw.npus.iter().enumerate() {
        out.push(Device {
            id: format!("npu:{}", npu.id),
            title: format!("{} {index}", label("common.resource.npu")),
            model: npu.name.clone(),
            color: p.npu,
            kind: "npu",
            index,
            stable: rail::npu_key(npu),
            disk: None,
            pool: false,
            pool_id: String::new(),
            disk_id: None,
        });
    }
    let batteries = hw.batteries.len();
    for (index, battery) in hw.batteries.iter().enumerate() {
        let info = &battery.info;
        out.push(Device {
            id: format!("bat:{}", info.id),
            title: if batteries > 1 {
                tr!("performance.battery.titleNumbered", id = info.id.as_str())
            } else {
                label("performance.battery.title")
            },
            model: info.name.clone(),
            color: p.battery,
            kind: "battery",
            index,
            stable: rail::battery_key(info),
            disk: None,
            pool: false,
            pool_id: String::new(),
            disk_id: None,
        });
    }
    let stable = rail::distinct(
        out.iter_mut()
            .map(|device| std::mem::take(&mut device.stable))
            .collect(),
    );
    for (device, stable) in out.iter_mut().zip(stable) {
        device.stable = stable;
    }
    out
}

/// A local volume's label (`C:` → its name), cached briefly: the rail asks
/// for it on every frame. Empty when the volume has none or cannot be read.
fn volume_label(letter: &str) -> String {
    use windows::Win32::Storage::FileSystem::GetVolumeInformationW;
    use windows::core::PCWSTR;
    const TTL: std::time::Duration = std::time::Duration::from_secs(10);
    thread_local! {
        static LABELS: RefCell<HashMap<String, (String, Instant)>> = RefCell::new(HashMap::new());
    }
    let now = Instant::now();
    let cached = LABELS.with(|labels| {
        labels
            .borrow()
            .get(letter)
            .filter(|(_, at)| now.saturating_duration_since(*at) < TTL)
            .map(|(label, _)| label.clone())
    });
    if let Some(label) = cached {
        return label;
    }
    let root = format!("{letter}\\")
        .encode_utf16()
        .chain([0])
        .collect::<Vec<_>>();
    let mut name = [0u16; 261];
    let label = if unsafe {
        GetVolumeInformationW(
            PCWSTR(root.as_ptr()),
            Some(&mut name),
            None,
            None,
            None,
            None,
        )
    }
    .is_ok()
    {
        let end = name.iter().position(|&c| c == 0).unwrap_or(0);
        String::from_utf16_lossy(&name[..end])
    } else {
        String::new()
    };
    LABELS.with(|labels| {
        let mut labels = labels.borrow_mut();
        if labels.len() >= 64 {
            labels.clear();
        }
        labels.insert(letter.to_owned(), (label.clone(), now));
    });
    label
}

/// What the list orders `devices` by (`rail::arrange`).
fn order_entries(devices: &[Device]) -> Vec<rail::Entry<'_>> {
    devices
        .iter()
        .map(|device| rail::Entry {
            key: &device.stable,
            disk: device
                .disk
                .as_ref()
                .map(|(number, letter)| (*number, letter.as_deref())),
        })
        .collect()
}

/// `devices` with each storage pool's member disks directly below the
/// storage space (or volume) that owns them, in the collector's order.
/// Members whose pool has no parent row here stay where they are.
fn grouped(devices: Vec<Device>) -> Vec<Device> {
    let parents = devices
        .iter()
        .filter(|device| !device.pool && !device.pool_id.is_empty())
        .map(|device| device.pool_id.clone())
        .collect::<HashSet<_>>();
    let mut attached: HashMap<String, Vec<Device>> = HashMap::new();
    let mut member_ids = HashSet::new();
    for device in &devices {
        if device.pool && !device.pool_id.is_empty() && parents.contains(&device.pool_id) {
            attached
                .entry(device.pool_id.clone())
                .or_default()
                .push(device.clone());
            member_ids.insert(device.id.clone());
        }
    }
    let mut out = Vec::with_capacity(devices.len());
    for device in devices {
        if member_ids.contains(&device.id) {
            continue;
        }
        let pool_id = (!device.pool).then(|| device.pool_id.clone());
        out.push(device);
        if let Some(pool_id) = pool_id
            && let Some(mut members) = attached.remove(&pool_id)
        {
            members.sort_by(|a, b| a.index.cmp(&b.index));
            out.extend(members);
        }
    }
    out
}

/// The row the list marks: the chosen device while the list shows it, else
/// the first row it shows.
pub(in crate::frontend::pages::performance) fn selected_device(
    devices: &[Device],
    shown: &[bool],
    chosen: &str,
) -> usize {
    devices
        .iter()
        .zip(shown)
        .position(|(device, shown)| *shown && device.id == chosen)
        .or_else(|| shown.iter().position(|shown| *shown))
        .unwrap_or(0)
}

/// What a dragged device row carries; the list keeps the drag itself
/// (`rail::RowDrag`).
struct DevicePayload;
/// Nothing follows the pointer but the row itself.
struct DeviceGhost;
impl Render for DeviceGhost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

/// The common look of a device row, whatever element draws it.
fn device_row<E: Styled>(row: E, p: Palette, height: Pixels) -> E {
    row.line_height(theme::line_height())
        .flex()
        .items_center()
        .flex_shrink_0()
        .text_color(p.ink)
        .relative()
        .h(height)
        .w_full()
        .justify_start()
        .pl(px(ROW_PADDING_LEFT))
        .pr(px(ROW_PADDING))
        .py(px(ROW_PADDING))
        .gap(px(PREVIEW_GAP))
        .border_1()
        .border_color(gpui_kit::gpui::transparent_black())
        .rounded(px(6.))
}

impl Desktop {
    pub(super) fn net_bits(&self) -> bool {
        self.prefs.get::<String>("netUnit", "bytes".into()) == "bits"
    }

    /// The stable keys of the devices hidden from the list.
    pub(super) fn hidden_devices(&self) -> HashSet<String> {
        self.prefs
            .get::<Vec<String>>(rail::HIDDEN, Vec::new())
            .into_iter()
            .collect()
    }

    fn save_hidden_devices(&mut self, hidden: &HashSet<String>) {
        let mut keys = hidden.iter().cloned().collect::<Vec<_>>();
        keys.sort();
        self.prefs.set(rail::HIDDEN, keys);
    }

    /// The stable keys of the devices listed without their names.
    pub(super) fn nameless_devices(&self) -> HashSet<String> {
        self.prefs
            .get::<Vec<String>>(rail::NAMELESS, Vec::new())
            .into_iter()
            .collect()
    }

    fn save_nameless_devices(&mut self, nameless: &HashSet<String>) {
        let mut keys = nameless.iter().cloned().collect::<Vec<_>>();
        keys.sort();
        self.prefs.set(rail::NAMELESS, keys);
    }

    /// The name line `device`'s row shows under its title, unless turned off.
    pub(super) fn shown_model<'a>(
        device: &'a Device,
        nameless: &HashSet<String>,
    ) -> Option<&'a str> {
        device
            .model_line()
            .filter(|_| !nameless.contains(&device.stable))
    }

    /// Shows a device's name in the list or leaves it out (`rail::HIDE_NAME`).
    pub(in crate::frontend) fn set_device_name_hidden(&mut self, change: &Value) {
        let Some(key) = change["key"].as_str() else {
            return;
        };
        let mut nameless = self.nameless_devices();
        let changed = if boolean(change, "hidden") {
            nameless.insert(key.to_owned())
        } else {
            nameless.remove(key)
        };
        if changed {
            self.save_nameless_devices(&nameless);
        }
        // A check in the open menu: its entries follow what came of it.
        if let Some(menu) = change.get("menu") {
            let items = if boolean(menu, "picker") {
                self.device_picker_items()
            } else {
                self.device_menu_items(menu["target"].as_str(), false)
            };
            self.update_popup(items);
        }
    }

    /// How the disks are ordered among themselves.
    pub(super) fn disk_order(&self) -> rail::DiskOrder {
        rail::DiskOrder::parse(&self.prefs.get::<String>(rail::DISK_ORDER, String::new()))
    }

    /// How the disks are listed: as physical disks or one row per drive letter.
    pub(in crate::frontend) fn disk_display(&self) -> rail::DiskDisplay {
        rail::DiskDisplay::parse(&self.prefs.get::<String>(rail::DISK_DISPLAY, String::new()))
    }

    /// How storage pool member disks are listed in the physical disk display:
    /// folded under their storage space, or on their own rows as before.
    pub(in crate::frontend) fn pool_display(&self) -> rail::PoolDisplay {
        rail::PoolDisplay::parse(&self.prefs.get::<String>(rail::POOL_DISPLAY, String::new()))
    }

    /// Whether storage pools are shown folded (the default): member disks
    /// sit under the storage space (or drive letter) that owns them and stay
    /// hidden until it is clicked.
    pub(in crate::frontend) fn pools_folded(&self) -> bool {
        self.pool_display() == rail::PoolDisplay::Folded
    }

    /// Whether member disks are nested under their parent row: folded pools
    /// in either display, and every pool in the drive letter display (where
    /// a storage space is one volume row). Only the expanded physical disk
    /// display lists every disk flat.
    fn pools_nested(&self) -> bool {
        self.pools_folded() || self.disk_display() == rail::DiskDisplay::Letter
    }

    /// The storage pools whose member disks are unfolded.
    pub(super) fn expanded_pools(&self) -> HashSet<String> {
        self.prefs
            .get::<Vec<String>>(rail::EXPANDED_POOLS, Vec::new())
            .into_iter()
            .collect()
    }

    /// Whether pool `id` shows its member disks.
    fn pool_unfolded(&self, id: &str) -> bool {
        self.expanded_pools().contains(id)
    }

    /// Folds or unfolds the member disks of pool `id`.
    fn toggle_pool(&mut self, id: &str) {
        let mut pools = self.expanded_pools();
        if !pools.remove(id) {
            pools.insert(id.to_owned());
        }
        self.prefs
            .set(rail::EXPANDED_POOLS, pools.into_iter().collect::<Vec<_>>());
    }

    /// Lists the disks in `display`, keeping the chosen device on the same
    /// disk: its row or one of its drive letters.
    pub(in crate::frontend) fn set_disk_display(&mut self, display: rail::DiskDisplay) {
        let previous = self.disk_display();
        if previous == display {
            return;
        }
        let old = available_devices(self.snapshot.as_deref(), self.nav.palette, previous);
        let new = available_devices(self.snapshot.as_deref(), self.nav.palette, display);
        if !new.iter().any(|device| device.id == self.perf.device)
            && let Some(current) = old.iter().find(|device| device.id == self.perf.device)
            && let Some(disk) = current.disk_id.as_deref()
            && let Some(next) = new
                .iter()
                .find(|device| device.disk_id.as_deref() == Some(disk))
        {
            self.perf.device = next.id.clone();
            self.prefs.set("perfDevice", &self.perf.device);
        }
        self.prefs.set(rail::DISK_DISPLAY, display.key());
        // A selected member disk stays visible: its pool unfolds in the
        // folded pool display.
        let selected = self.perf.device.clone();
        self.expand_pool_for(&selected);
    }

    /// The devices in the order the list shows them (`rail::arrange`), with
    /// each storage pool's member disks right after the storage space that
    /// owns them while pools are folded; in the expanded pool display the
    /// member disks keep their own places among the disks.
    pub(super) fn listed_devices(&self) -> Vec<Device> {
        let mut devices = available_devices(
            self.snapshot.as_deref(),
            self.nav.palette,
            self.disk_display(),
        );
        if !self.pools_folded() && self.disk_display() == rail::DiskDisplay::Physical {
            let disks = self
                .snapshot
                .as_deref()
                .map(|snapshot| &snapshot.hardware.disks);
            for device in &mut devices {
                if device.pool && device.kind == "disk" && device.disk.is_none() {
                    if let Some(info) = disks
                        .and_then(|disks| disks.get(device.index))
                        .map(|disk| &disk.info)
                    {
                        device.disk =
                            Some((u64::from(info.index), info.volumes.iter().min().cloned()));
                    }
                }
            }
        }
        let order = rail::arrange(
            &order_entries(&devices),
            &self.prefs.get::<Vec<String>>(rail::ORDER, Vec::new()),
            self.disk_order(),
        );
        let mut slots = devices.into_iter().map(Some).collect::<Vec<_>>();
        let listed = order
            .into_iter()
            .filter_map(|index| slots.get_mut(index)?.take())
            .collect();
        if self.pools_nested() {
            grouped(listed)
        } else {
            listed
        }
    }

    /// Whether the device `id` is on this machine now, listed or hidden.
    pub(in crate::frontend) fn device_exists(&self, id: &str) -> bool {
        available_devices(
            self.snapshot.as_deref(),
            self.nav.palette,
            self.disk_display(),
        )
        .iter()
        .any(|device| device.id.as_str() == id)
    }

    /// Rebuilds the open device picker when a sample adds or removes a
    /// device, so that it never offers one that is gone.
    pub(in crate::frontend) fn refresh_device_picker_after_snapshot(
        &mut self,
        previous: Option<&argus_core::Snapshot>,
    ) {
        if !self.device_picker_is_open() {
            return;
        }
        let display = self.disk_display();
        let device_ids = |snapshot| {
            available_devices(snapshot, self.nav.palette, display)
                .into_iter()
                .map(|device| device.id)
        };
        if device_ids(previous).ne(device_ids(self.snapshot.as_deref())) {
            let items = self.device_picker_items();
            self.update_popup(items);
        }
    }

    /// Orders the disks by `order` (`rail::DISK_ORDER`). Ordering them by
    /// hand starts from the list as it is, to drag from there.
    pub(in crate::frontend) fn set_disk_order(&mut self, order: rail::DiskOrder) {
        if order == rail::DiskOrder::Custom && self.disk_order() != order {
            let keys = self
                .listed_devices()
                .into_iter()
                .map(|device| device.stable)
                .collect::<Vec<_>>();
            self.save_device_order(&keys);
        }
        self.prefs.set(rail::DISK_ORDER, order.key());
    }

    /// Saves the order of the devices present now (stable keys); devices
    /// absent now keep their saved places (`rail::merged_order`).
    fn save_device_order(&mut self, present: &[String]) {
        let saved = self.prefs.get::<Vec<String>>(rail::ORDER, Vec::new());
        self.prefs
            .set(rail::ORDER, rail::merged_order(&saved, present));
    }

    /// Puts every device back in the collector's order (`rail::RESET_ORDER`).
    pub(in crate::frontend) fn reset_device_order(&mut self) {
        self.prefs.set(rail::ORDER, Vec::<String>::new());
        self.prefs
            .set(rail::DISK_ORDER, rail::DiskOrder::default().key());
    }

    /// Lets go of a dragged device row: it glides into its place, and the
    /// list keeps the order it arranged.
    fn finish_device_drag(
        &mut self,
        rail: &Entity<rail::RailMotion>,
        animate: bool,
        cx: &mut Context<Self>,
    ) {
        let cancels = cx.cancelled_drags();
        let released = rail.update(cx, |rail, _| {
            rail.release(px(ROW_GAP), animate, Instant::now(), cancels)
        });
        if let Some(drag) = released
            && drag.order != drag.initial
        {
            self.keep_device_order(&drag.order);
        }
    }

    /// Keeps the order a drag left the rows in (`order`, by id). The disks
    /// keep the order chosen for them only while the drag kept it too;
    /// otherwise they stay where they were dragged.
    fn keep_device_order(&mut self, order: &[String]) {
        let devices = available_devices(
            self.snapshot.as_deref(),
            self.nav.palette,
            self.disk_display(),
        );
        let indices = order
            .iter()
            .filter_map(|id| devices.iter().position(|device| &device.id == id))
            .collect::<Vec<_>>();
        if !rail::keeps(&order_entries(&devices), &indices, self.disk_order()) {
            self.prefs
                .set(rail::DISK_ORDER, rail::DiskOrder::Custom.key());
        }
        let keys = indices
            .into_iter()
            .map(|index| devices[index].stable.clone())
            .collect::<Vec<_>>();
        self.save_device_order(&keys);
    }

    /// Which of `devices` the list shows: those not hidden. Menus and the
    /// hiding of devices follow this, whether or not a group is folded.
    pub(super) fn shown_devices(&self, devices: &[Device]) -> Vec<bool> {
        let keys = devices
            .iter()
            .map(|device| device.stable.as_str())
            .collect::<Vec<_>>();
        rail::shown(&keys, &self.hidden_devices())
    }

    /// Which of `devices` the list draws: those not hidden, and a storage
    /// pool's member disks only while their storage space is unfolded.
    pub(super) fn visible_devices(&self, devices: &[Device]) -> Vec<bool> {
        self.visible_with(devices, &self.hidden_devices())
    }

    fn visible_with(&self, devices: &[Device], hidden: &HashSet<String>) -> Vec<bool> {
        let keys = devices
            .iter()
            .map(|device| device.stable.as_str())
            .collect::<Vec<_>>();
        let shown = rail::shown(&keys, hidden);
        // With pools expanded (or listed by drive letter) every disk is a
        // row of its own: only hidden devices are left out.
        if !self.pools_folded() {
            return shown;
        }
        let unfolded = self.expanded_pools();
        // A member whose storage space is not listed stays visible: there is
        // no row to unfold it from.
        let orphaned = devices
            .iter()
            .filter(|device| device.pool && !device.pool_id.is_empty())
            .map(|device| device.pool_id.as_str())
            .filter(|id| {
                !devices
                    .iter()
                    .any(|parent| !parent.pool && &parent.pool_id == id)
            })
            .collect::<HashSet<_>>();
        devices
            .iter()
            .zip(&shown)
            .map(|(device, shown)| {
                if device.pool && !device.pool_id.is_empty() {
                    *shown
                        && (unfolded.contains(&device.pool_id)
                            || orphaned.contains(device.pool_id.as_str()))
                } else {
                    *shown
                }
            })
            .collect()
    }

    /// Hides a device from the list or shows it again (`rail::HIDE`). A
    /// hidden row's selection goes to the row after it.
    pub(in crate::frontend) fn set_device_hidden(&mut self, change: &Value) {
        let Some(key) = change["key"].as_str() else {
            return;
        };
        let hide = boolean(change, "hidden");
        let devices = self.listed_devices();
        let keys = devices
            .iter()
            .map(|device| device.stable.as_str())
            .collect::<Vec<_>>();
        let hidden = self.hidden_devices();
        if let Some(next) = rail::with_hidden(&keys, &hidden, key, hide) {
            let visible = self.visible_devices(&devices);
            let selected = selected_device(&devices, &visible, &self.perf.device);
            if hide && devices[selected].stable == key {
                let after = self.visible_with(&devices, &next);
                if let Some(successor) = rail::successor(&after, selected) {
                    self.perf.device = devices[successor].id.clone();
                    self.prefs.set("perfDevice", &self.perf.device);
                }
            }
            self.save_hidden_devices(&next);
        }
        // A check in the open menu: its entries follow what came of it.
        if let Some(menu) = change.get("menu") {
            let items = if boolean(menu, "picker") {
                self.device_picker_items()
            } else {
                self.device_menu_items(menu["target"].as_str(), false)
            };
            self.update_popup(items);
        }
    }

    /// Shows every device again, each with its name (`rail::RESTORE`).
    pub(in crate::frontend) fn restore_devices(&mut self) {
        if !self.hidden_devices().is_empty() {
            self.save_hidden_devices(&HashSet::new());
        }
        if !self.nameless_devices().is_empty() {
            self.save_nameless_devices(&HashSet::new());
        }
    }

    /// Returns device `id` to the list if it was hidden: opened from
    /// elsewhere (the overview's parts, a vitals card), it is one the user
    /// asked to see.
    pub(in crate::frontend) fn reveal_device(&mut self, id: &str) {
        let mut hidden = self.hidden_devices();
        if hidden.is_empty() {
            return;
        }
        let devices = available_devices(
            self.snapshot.as_deref(),
            self.nav.palette,
            self.disk_display(),
        );
        if let Some(device) = devices.iter().find(|device| device.id == id)
            && hidden.remove(&device.stable)
        {
            self.save_hidden_devices(&hidden);
        }
    }

    /// Unfolds a storage pool when one of its member disks is opened from
    /// elsewhere (the overview's parts, a vitals card), so its row shows.
    pub(in crate::frontend) fn expand_pool_for(&mut self, id: &str) {
        if !self.pools_folded() {
            return;
        }
        let devices = available_devices(
            self.snapshot.as_deref(),
            self.nav.palette,
            self.disk_display(),
        );
        if let Some(member) = devices.iter().find(|device| device.id == id && device.pool)
            && !member.pool_id.is_empty()
            && !self.pool_unfolded(&member.pool_id)
        {
            self.toggle_pool(&member.pool_id);
        }
    }

    /// The device a shortcut to one of `kind` opens: `preferred` while the
    /// list shows it, else the first of its kind the list shows. With none
    /// of them shown it is `preferred`, which opening returns to the list.
    pub(in crate::frontend) fn device_target(&self, kind: &str, preferred: String) -> String {
        if self.hidden_devices().is_empty() {
            return preferred;
        }
        let devices = self.listed_devices();
        let shown = self.shown_devices(&devices);
        let mut candidates = devices
            .iter()
            .zip(&shown)
            .filter(|(device, shown)| **shown && device.kind == kind)
            .map(|(device, _)| &device.id);
        let first = candidates.next();
        if first == Some(&preferred) || candidates.any(|id| *id == preferred) {
            return preferred;
        }
        first.cloned().unwrap_or(preferred)
    }

    /// The device list's menu, opened on `target`'s row or on the list itself.
    fn device_menu_items(&self, target: Option<&str>, picker: bool) -> Vec<MenuItem> {
        let devices = self.listed_devices();
        let shown = self.shown_devices(&devices);
        // The pool's group row only folds its members: it is not a device
        // of its own to hide or name.
        let listed = devices
            .iter()
            .zip(&shown)
            .filter(|(device, _)| device.kind != "pool")
            .collect::<Vec<_>>();
        let visible = listed.iter().filter(|(_, shown)| **shown).count();
        let change = |device: &Device, hide: bool, staying: bool| {
            let mut change = json!({"key": device.stable, "hidden": hide});
            if staying {
                change["menu"] = json!({"target": target, "picker": picker});
            }
            FrontendAction::SetDeviceHidden(change)
        };
        let mut items = Vec::new();
        if let Some((device, shown)) = listed
            .iter()
            .find(|(device, _)| Some(device.id.as_str()) == target)
        {
            items.push(
                MenuItem::new(
                    tr!("performance.devices.hide", name = device.title),
                    change(device, true, false),
                )
                .icon("EyeOffIcon")
                // The list keeps its last row.
                .disabled(!**shown || visible <= 1),
            );
            items.push(MenuItem::separator());
        }
        let children = listed
            .iter()
            .map(|(device, shown)| {
                MenuItem::new(device.title.clone(), change(device, **shown, true))
                    .checked(**shown)
                    .disabled(**shown && visible <= 1)
                    .stay()
            })
            .collect::<Vec<_>>();
        // Every device, to check in and out. A list too long for the window
        // (a machine with dozens of adapters) scrolls.
        items.push(
            MenuItem::new(
                label("performance.devices.shown"),
                FrontendAction::CloseOverlay,
            )
            .icon("EyeIcon")
            .detail(format!("{visible}/{}", listed.len()))
            .submenu(children)
            .scrollable(),
        );
        // Every device with a name, to show it under the title or leave it
        // out; all shown until turned off.
        let nameless = self.nameless_devices();
        let named = listed
            .iter()
            .map(|(device, _)| *device)
            .filter(|device| device.model_line().is_some())
            .collect::<Vec<_>>();
        let names = named
            .iter()
            .map(|device| {
                let on = !nameless.contains(&device.stable);
                let change = json!({
                    "key": device.stable,
                    "hidden": on,
                    "menu": {"target": target, "picker": picker},
                });
                MenuItem::new(
                    device.title.clone(),
                    FrontendAction::SetDeviceNameHidden(change),
                )
                .checked(on)
                .stay()
            })
            .collect::<Vec<_>>();
        let names_on = named
            .iter()
            .filter(|device| !nameless.contains(&device.stable))
            .count();
        items.push(
            MenuItem::new(
                label("performance.devices.names"),
                FrontendAction::CloseOverlay,
            )
            .icon("ChipIcon")
            .detail(format!("{names_on}/{}", named.len()))
            .disabled(named.is_empty())
            .submenu(names)
            .scrollable(),
        );
        // How the disks are ordered: by number, by drive letter, or as
        // dragged. A drag that breaks the chosen order checks the last.
        let disks = devices
            .iter()
            .filter(|device| device.disk.is_some())
            .count();
        let ordered = self.disk_order();
        let orders = rail::DiskOrder::ALL
            .into_iter()
            .map(|order| {
                MenuItem::new(
                    label(&format!("performance.devices.diskOrder.{}", order.key())),
                    FrontendAction::SetDiskOrder(order),
                )
                .checked(order == ordered)
            })
            .collect::<Vec<_>>();
        items.push(
            MenuItem::new(
                label("performance.devices.diskOrder.title"),
                FrontendAction::CloseOverlay,
            )
            .icon("OrderIcon")
            .disabled(disks < 2)
            .submenu(orders),
        );
        items.push(MenuItem::separator());
        items.push(
            MenuItem::new(
                label("performance.devices.restore"),
                FrontendAction::RestoreDevices,
            )
            .icon("ResetIcon")
            .disabled(self.hidden_devices().is_empty() && nameless.is_empty()),
        );
        items.push(
            MenuItem::new(
                label("performance.devices.resetOrder"),
                FrontendAction::ResetDeviceOrder,
            )
            .icon("ResetIcon")
            .disabled(
                ordered == rail::DiskOrder::default()
                    && self
                        .prefs
                        .get::<Vec<String>>(rail::ORDER, Vec::new())
                        .is_empty(),
            ),
        );
        items
    }

    pub(in crate::frontend) fn device_menu(
        &mut self,
        target: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let items = self.device_menu_items(target.as_deref(), false);
        self.open_popup(items, window, cx);
    }

    /// The compact toolbar's device menu: the shown devices to switch to,
    /// then the device list's own menu.
    fn device_picker_items(&self) -> Vec<MenuItem> {
        let devices = self.listed_devices();
        let visible = self.visible_devices(&devices);
        let mut items: Vec<_> = devices
            .iter()
            .zip(&visible)
            .filter(|(device, is_visible)| **is_visible && device.kind != "pool")
            .map(|(device, _)| {
                MenuItem::new(
                    device.title.clone(),
                    FrontendAction::Device(device.id.clone()),
                )
                .checked(device.id == self.perf.device)
            })
            .collect();
        items.push(MenuItem::separator());
        items.extend(self.device_menu_items(None, true));
        items
    }

    fn device_picker_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let items = self.device_picker_items();
        self.open_anchored(items, PERFORMANCE_DEVICE_PICKER, Side::Under, window, cx);
    }

    /// The "⋯" button that opens the device menu.
    fn device_picker(&self, cx: &mut Context<Self>) -> AnyElement {
        let palette = self.nav.palette;
        let title = label("performance.devices.switch");
        Button::new(PERFORMANCE_DEVICE_PICKER)
            .relative()
            .w(px(32.))
            .h(px(32.))
            .flex()
            .items_center()
            .justify_center()
            .border_1()
            .border_color(palette.stroke)
            .rounded(px(4.))
            .bg(palette.control_face)
            .text_color(palette.muted)
            .hover(move |style| style.bg(palette.control_hover).text_color(palette.ink))
            .accessibility_label(title.clone())
            .tooltip(move |window, cx| widgets::tooltip(title.clone(), window, cx))
            .child(icon("MoreIcon", palette.muted).size(px(14.)))
            .child(crate::frontend::layout::anchor_probe(
                PERFORMANCE_DEVICE_PICKER,
                self.nav.anchors.clone(),
            ))
            .on_click(cx.listener(|this, _, window, cx| {
                this.device_picker_menu(window, cx);
            }))
            .into_any_element()
    }

    /// The page bar's controls while the device list is folded away: CPU and
    /// Memory as buttons, the other devices in the menu.
    pub(in crate::frontend) fn compact_device_controls(
        &self,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let devices = self.listed_devices();
        let visible = self.visible_devices(&devices);
        let mut controls = div().flex().items_center().gap_1().flex_shrink_0();
        for (device, is_visible) in devices.iter().zip(&visible) {
            if !is_visible || !matches!(device.kind, "cpu" | "memory") {
                continue;
            }
            let title = device.title.clone();
            let control = self
                .tool_button(
                    SharedString::from(format!("device-{}", device.id)),
                    String::new(),
                    Some(if device.kind == "cpu" {
                        "CpuIcon"
                    } else {
                        "MemoryIcon"
                    }),
                    FrontendAction::Device(device.id.clone()),
                    device.id == self.perf.device,
                    cx,
                )
                .accessibility_label(title.clone())
                .tooltip(move |window, cx| widgets::tooltip(title.clone(), window, cx));
            controls = controls.child(control);
        }
        let other_devices_shown = devices
            .iter()
            .zip(&visible)
            .any(|(device, visible)| *visible && !matches!(device.kind, "cpu" | "memory" | "pool"));
        if other_devices_shown || !self.hidden_devices().is_empty() {
            controls = controls.child(self.device_picker(cx));
        }
        controls.into_any_element()
    }

    /// The device list's width: at most half the page, so the detail never gets squeezed.
    fn side_width(&self, page: f32) -> f32 {
        self.perf
            .sidebar_width
            .value
            .min(SIDE_MAX)
            .min(page / 2.)
            .max(SIDE_MIN)
            .round()
    }

    fn page_width(&self, window: &Window) -> f32 {
        let navigation = self.chart_nav_width(window);
        f32::from(window.viewport_size().width) - navigation - 2. * PAGE_GAP
    }

    /// Whether the device list folds away: beside it, the detail card would
    /// leave its charts less than `MIN_DEVICE_GRAPH_WIDTH`.
    pub(in crate::frontend) fn compact_device_layout(&self, window: &Window) -> bool {
        let page = self.page_width(window);
        let side = self.side_width(page);
        let chrome = CARD_BORDER_WIDTH + CARD_HORIZONTAL_PADDING + scrollbar::SIZE;
        page - side - PAGE_GAP - chrome < MIN_DEVICE_GRAPH_WIDTH
    }

    /// The detail card's content height (the interface's `100cqh`), once laid
    /// out: the card fills the page's height whatever it holds, so in this
    /// viewport it is the viewport's less what surrounds the card.
    pub(super) fn perf_card_height(&self, window: &Window) -> Option<Pixels> {
        self.perf
            .card_chrome
            .get()
            .map(|chrome| window.viewport_size().height - chrome)
    }

    /// The detail card's content width: the page less the list, gap, border, padding and scrollbar.
    pub(super) fn detail_width(&self, window: &Window) -> f32 {
        let page = self.page_width(window);
        let chrome = CARD_BORDER_WIDTH + CARD_HORIZONTAL_PADDING + scrollbar::SIZE;
        let side = if self.compact_device_layout(window) {
            0.
        } else {
            self.side_width(page) + PAGE_GAP
        };
        (page - side - chrome).max(0.)
    }

    fn device_sub(&self, device: &Device) -> String {
        let Some(snapshot) = self.snapshot.as_deref() else {
            return device.model.clone();
        };
        let hw = &snapshot.hardware;
        let sys = &snapshot.system;
        match device.kind {
            "cpu" => {
                let load = format!("{}%", f64::from(sys.cpu).round());
                match hw.cpu_mhz.map(f64::from).filter(|v| *v > 0.) {
                    Some(mhz) => format!("{load}  {}", ghz(mhz)),
                    None => load,
                }
            }
            "memory" => tr!(
                "performance.memory.sub",
                used = gb(sys.mem_used as f64),
                total = gb(sys.mem_total as f64),
                unit = gb_symbol(),
                percent = (sys.mem_used as f64 / (sys.mem_total as f64).max(1.) * 100.).round()
            ),
            "disk" => {
                let Some(disk) = hw.disks.get(device.index) else {
                    return device.model.clone();
                };
                let mut parts = vec![
                    disk.active
                        .map(|v| format!("{}%", f64::from(v).round()))
                        .unwrap_or_else(missing),
                ];
                let kind = disk_kind(&disk.info);
                if !kind.is_empty() {
                    parts.insert(0, kind);
                }
                if let Some(celsius) = disk.temperature.map(f64::from) {
                    parts.push(format!("{} °C", celsius.round()));
                }
                if self.pools_folded()
                    && !device.pool
                    && !device.pool_id.is_empty()
                    && let count = hw
                        .disks
                        .iter()
                        .filter(|member| {
                            member.info.storage_pool && member.info.pool_id == device.pool_id
                        })
                        .count()
                    && count > 0
                {
                    parts.insert(0, tr!("performance.devices.pool.count", count = count));
                }
                parts.join("  ")
            }
            "network" => {
                let Some(nic) = hw.nics.get(device.index) else {
                    return device.model.clone();
                };
                let bits = self.net_bits();
                tr!(
                    "performance.network.sub",
                    rx = charts::net_rate(nic.rx as f64, bits),
                    tx = charts::net_rate(nic.tx as f64, bits)
                )
            }
            "gpu" => {
                let Some(gpu) = hw.gpus.get(device.index) else {
                    return device.model.clone();
                };
                let mut parts = vec![format!("{}%", f64::from(gpu.util).round())];
                if let Some(celsius) = gpu.temperature.map(f64::from) {
                    parts.push(format!("{} °C", celsius.round()));
                }
                if let Some(power) = gpu.board_power.map(f64::from) {
                    parts.push(format!("{} W", units::watts(power)));
                }
                parts.join("  ")
            }
            "npu" => hw
                .npus
                .get(device.index)
                .and_then(npu_percent)
                .map(|v| format!("{v}%"))
                .unwrap_or_else(missing),
            "battery" => {
                let Some(battery) = hw.batteries.get(device.index) else {
                    return device.model.clone();
                };
                let percent = format!("{}%", f64::from(battery.percent).round());
                let state = battery.state;
                if state == "discharging" {
                    match battery.remaining.map(f64::from).filter(|v| *v > 0.) {
                        Some(seconds) => format!(
                            "{percent}  {}",
                            tr!("performance.battery.timeLeft", time = duration(seconds))
                        ),
                        None => format!("{percent}  {}", label("performance.battery.onBattery")),
                    }
                } else {
                    format!("{percent}  {}", battery_state(state))
                }
            }
            _ => device.model.clone(),
        }
    }

    /// A device's preview chart and its scale.
    fn device_lines(&self, device: &Device) -> (Vec<Line>, Scale) {
        let c = device.color;
        match device.kind {
            "cpu" => (vec![Line::new("system.cpu", c)], Scale::Fixed(100.)),
            "memory" => (
                vec![Line::new("system.memUsed", c)],
                Scale::Fixed(
                    self.snapshot
                        .as_deref()
                        .map_or(1., |snap| (snap.system.mem_total as f64).max(1.)),
                ),
            ),
            "disk" => (
                vec![Line::new(
                    format!("hardware.disks.{}.active", device.index),
                    c,
                )],
                Scale::Fixed(100.),
            ),
            "network" => (
                vec![
                    Line::new(format!("hardware.nics.{}.rx", device.index), c),
                    Line::new(format!("hardware.nics.{}.tx", device.index), c).dashed(),
                ],
                Scale::Rate(RateScale::Network(self.net_bits())),
            ),
            "gpu" => (
                vec![Line::new(format!("hardware.gpus.{}.util", device.index), c)],
                Scale::Fixed(100.),
            ),
            "npu" => (
                vec![Line::new(format!("hardware.npus.{}.util", device.index), c)],
                Scale::Fixed(100.),
            ),
            _ => (
                vec![Line::new(
                    format!("hardware.batteries.{}.percent", device.index),
                    c,
                )],
                Scale::Fixed(100.),
            ),
        }
    }

    pub(in crate::frontend) fn performance_view(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.perf.sidebar_width.advance(window, cx);
        // A device hidden from the list collapses, and one shown again
        // returns, while the rows below glide to their places (`rail`).
        let rail =
            window.use_keyed_state("perf-device-rail", cx, |_, _| rail::RailMotion::default());
        let now = Instant::now();
        let animate = !cx.reduce_motion();
        // A row let go away from the list (no drop there) settles too.
        if rail.read(cx).drag.is_some() && !cx.has_active_drag() {
            self.finish_device_drag(&rail, animate, cx);
        }
        let device_list = window
            .use_keyed_state("devices-scroll", cx, |_, _| ScrollHandle::new())
            .read(cx)
            .clone();
        // A wheel scrolls the list under a dragged row without moving the
        // pointer: the row keeps to the pointer and the order follows.
        if rail.read(cx).drag.is_some() {
            let scroll = f32::from(device_list.offset().y);
            rail.update(cx, |rail, _| rail.scrolled(scroll, px(ROW_GAP)));
        }
        // While a row is dragged, the rows are in the order it arranges.
        let mut devices = self.listed_devices();
        self.forget_gone_previews(devices.iter().map(|device| device.id.as_str()));
        let dragged = rail.read(cx).drag.clone();
        if let Some(drag) = &dragged {
            devices.sort_by_key(|device| {
                drag.order
                    .iter()
                    .position(|id| *id == device.id)
                    .unwrap_or(usize::MAX)
            });
        }
        let visible = self.visible_devices(&devices);
        let nameless = self.nameless_devices();
        let selected_index = selected_device(&devices, &visible, &self.perf.device);
        let selected = devices.get(selected_index).cloned();
        self.open_disk_details(selected.as_ref(), window, cx);
        let p = self.nav.palette;
        let page = self.page_width(window);
        let compact = self.compact_device_layout(window);
        let side_width = self.side_width(page);
        let title_width = px(side_width
            - scrollbar::SIZE
            - 2.
            - ROW_PADDING_LEFT
            - ROW_PADDING
            - PREVIEW_GAP
            - PREVIEW_WIDTH);
        let expanded_pools = self.expanded_pools();
        let folded = self.pools_folded();
        let nested = self.pools_nested();
        // A storage space (or volume) and the member disks it unfolds move
        // as one block.
        let blocks = if nested {
            devices
                .iter()
                .filter(|device| {
                    !device.pool
                        && !device.pool_id.is_empty()
                        && devices
                            .iter()
                            .any(|member| member.pool && member.pool_id == device.pool_id)
                })
                .map(|parent| {
                    let members = devices
                        .iter()
                        .filter(|device| device.pool && device.pool_id == parent.pool_id)
                        .map(|device| device.id.clone())
                        .collect::<Vec<_>>();
                    (parent.id.clone(), members)
                })
                .collect::<HashMap<_, _>>()
        } else {
            HashMap::new()
        };
        let presence = rail.update(cx, |rail, _| {
            rail.set_blocks(blocks);
            rail.presence(
                &devices
                    .iter()
                    .zip(&visible)
                    .map(|(device, visible)| (device.id.as_str(), *visible))
                    .collect::<Vec<_>>(),
                animate,
                now,
            )
        });
        let indent = |device: &Device| {
            if nested && device.pool {
                px(MEMBER_INDENT)
            } else {
                px(0.)
            }
        };
        let heights: Vec<_> = devices
            .iter()
            .zip(&presence)
            .map(|(device, presence)| {
                if *presence > 0. {
                    row_height(
                        &device.title,
                        Self::shown_model(device, &nameless),
                        title_width - indent(device),
                        window,
                        cx,
                    )
                } else {
                    px(0.)
                }
            })
            .collect();
        let places = rail::layout(&heights, &presence, px(ROW_GAP));
        // Rows the order moved (a drag, another disk order, a device come or
        // gone) glide from where they were to their new places.
        let offsets = rail.update(cx, |rail, _| {
            rail.arranged(
                devices.iter().map(|device| device.id.clone()).collect(),
                devices
                    .iter()
                    .zip(&heights)
                    .zip(&presence)
                    .map(|((device, height), presence)| (device.id.clone(), (*height, *presence)))
                    .collect(),
                px(ROW_GAP),
                animate,
                now,
            );
            devices
                .iter()
                .map(|device| rail.offset(&device.id, now))
                .collect::<Vec<_>>()
        });
        // The dragged row is drawn under the pointer, within the list.
        let list_end = places
            .last()
            .map_or(0., |place| f32::from(place.top + place.height));
        let lifted = dragged.as_ref().and_then(|drag| {
            let index = devices.iter().position(|device| device.id == drag.id)?;
            let height = f32::from(heights[index]);
            Some((index, drag.at().clamp(0., (list_end - height).max(0.))))
        });
        // Let go, it glides into its place from where it was drawn.
        if let Some((_, top)) = lifted {
            rail.update(cx, |rail, _| {
                if let Some(drag) = rail.drag.as_mut() {
                    drag.drawn = Some(top);
                }
            });
        }
        // Where each row is drawn: its place, moved by its glide or the pointer.
        let drawn_top = |index: usize| match lifted {
            Some((lifted, top)) if lifted == index => px(top),
            _ => places[index].top + px(offsets[index]),
        };
        let selected_place = places[selected_index];
        let selected_height = selected_place.height;
        // The selected device: a raised surface with an accent pill, sliding
        // between rows and keeping to its row while the list rearranges.
        let mark_top = rail.update(cx, |rail, _| {
            rail.mark_top(
                selected.as_ref().map_or("", |device| device.id.as_str()),
                drawn_top(selected_index),
                animate,
                now,
            )
        });
        if rail.read(cx).moving(now) {
            window.request_animation_frame();
        }
        // Reserve `scrollbar::SIZE` on the right whether or not the bar shows.
        let mut list = div()
            .id("devices")
            .track_scroll(&device_list)
            .relative()
            .w(px(side_width))
            .flex_shrink_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .pr(px(scrollbar::SIZE))
            // The list's own menu, where no row takes the press.
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, _, window, cx| this.device_menu(None, window, cx)),
            )
            // A dragged row follows the pointer and the others make room.
            .on_drag_move(cx.listener({
                let rail = rail.clone();
                move |_, event: &DragMoveEvent<DevicePayload>, _, cx| {
                    let pointer = f32::from(event.event.position.y);
                    rail.update(cx, |rail, _| rail.follow(pointer, px(ROW_GAP)));
                    cx.notify();
                }
            }))
            .on_drop(cx.listener({
                let rail = rail.clone();
                move |this, _: &DevicePayload, _, cx| {
                    this.finish_device_drag(&rail, !cx.reduce_motion(), cx);
                    cx.notify();
                }
            }))
            .child(
                div()
                    .absolute()
                    .left_0()
                    .right(px(scrollbar::SIZE))
                    .top(mark_top)
                    .h(selected_height)
                    .border_1()
                    .border_color(p.stroke)
                    .rounded(px(6.))
                    .bg(p.layer_strong)
                    .child(
                        div()
                            .absolute()
                            .left(px(-1.))
                            .top((selected_height - px(2. + 18.)) / 2.)
                            .w(px(3.))
                            .h(px(18.))
                            .rounded(px(2.))
                            .bg(p.accent),
                    ),
            );
        let mut raised = None;
        let raised_rect = lifted.map(|(index, top)| (top, top + f32::from(heights[index])));
        let rail_devices: &[Device] = if compact { &[] } else { &devices };
        for (index, device) in rail_devices.iter().enumerate() {
            let present = presence[index];
            if present <= 0. {
                continue;
            }
            let (place, height) = (places[index], heights[index]);
            let lifted = lifted
                .filter(|(lifted, _)| *lifted == index)
                .map(|(_, top)| top);
            // A row on its way in or out fades, and one gliding to a new
            // place moves; its curve, which the chart layer draws, with it.
            let dy = if lifted.is_some() { 0. } else { offsets[index] };
            // A row the dragged one passes over fades as far as it is
            // covered: the chart layer draws every curve above the rows, and
            // this one would show through the raised row.
            let covered = raised_rect
                .filter(|_| lifted.is_none())
                .map_or(0., |(top, bottom)| {
                    let (own_top, own_bottom) = (
                        f32::from(place.top) + dy,
                        f32::from(place.top + height) + dy,
                    );
                    (own_bottom.min(bottom) - own_top.max(top)).max(0.) / f32::from(height).max(1.)
                });
            let opacity = rail::opacity(present) * (1. - covered).clamp(0., 1.);
            let fading = (present < 1. || dy != 0. || covered > 0.).then(|| charts::Live {
                transform: LiveTransform::new(LiveTransformValue {
                    offset: point(px(0.), px(dy)),
                    ..LiveTransformValue::zoom(1., opacity)
                }),
                anchor: Rc::new(Cell::new(Point::default())),
            });
            let has_pool = folded
                && !device.pool
                && !device.pool_id.is_empty()
                && devices
                    .iter()
                    .any(|member| member.pool && member.pool_id == device.pool_id);
            let pool_open = has_pool && expanded_pools.contains(&device.pool_id);
            let current = selected_index == index;
            let text = div()
                .w(title_width - indent(device))
                .flex_shrink_0()
                .flex()
                .flex_col()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .font_weight(theme::LABEL_WEIGHT)
                        .when(has_pool, |line| {
                            line.child(
                                icon(
                                    if pool_open {
                                        "ChevronDown"
                                    } else {
                                        "ChevronRight"
                                    },
                                    p.muted,
                                )
                                .size(px(11.)),
                            )
                        })
                        .child(device.title.clone()),
                )
                // A name too long for the row wraps (`row_height`): the end
                // of it is often what tells two devices apart.
                .children(Self::shown_model(device, &nameless).map(|model| {
                    div()
                        .text_size(theme::font(SMALL_TEXT))
                        .text_color(p.muted)
                        .child(model.to_owned())
                }))
                .child(
                    div()
                        .text_size(theme::font(SMALL_TEXT))
                        .text_color(p.muted)
                        .truncate()
                        // Collapse runs of whitespace in the device subtitle.
                        .child(
                            self.device_sub(device)
                                .split_whitespace()
                                .collect::<Vec<_>>()
                                .join(" "),
                        ),
                );
            let graph = {
                let _lives = fading.as_ref().map(|live| {
                    crate::frontend::state::ChartLivesGuard::push(&self.charts.lives, live.clone())
                });
                let (lines, scale) = self.device_lines(device);
                self.chart_view(
                    &charts::device_preview(&device.id),
                    &lines,
                    Some(scale),
                    px(38.),
                    charts::Look::default(),
                    cx,
                )
            };
            let preview = div()
                .w(px(PREVIEW_WIDTH))
                .h(px(40.))
                .flex_shrink_0()
                .border_1()
                .border_color(device.color.opacity(0.45))
                .rounded(px(3.))
                .overflow_hidden()
                .child(div().size_full().bg(p.chart_surface).child(graph))
                .into_any_element();
            // The dragged row rises over the list under the pointer; its
            // place stays as a tinted slot for it to drop into.
            if let Some(top) = lifted {
                raised = Some(
                    device_row(div(), p, height)
                        .absolute()
                        .left_0()
                        .top(px(top))
                        .w(px(side_width - scrollbar::SIZE))
                        .pl(px(ROW_PADDING_LEFT) + indent(device))
                        .bg(p.raised)
                        .border_color(p.accent.opacity(0.55))
                        .cursor_grabbing()
                        .when(current, |row| {
                            row.child(
                                div()
                                    .absolute()
                                    .left(px(-1.))
                                    .top((height - px(2. + 18.)) / 2.)
                                    .w(px(3.))
                                    .h(px(18.))
                                    .rounded(px(2.))
                                    .bg(p.accent),
                            )
                        })
                        .child(text)
                        .child(preview),
                );
                list = list.child(
                    div()
                        .w_full()
                        .flex_shrink_0()
                        .mt(place.gap)
                        .h(place.height)
                        .rounded(px(6.))
                        .bg(p.accent.opacity(0.08)),
                );
                continue;
            }
            let row = if visible[index] {
                device_row(
                    Button::new(SharedString::from(format!("device-{}", device.id)))
                        .accessibility_label(device.title.clone()),
                    p,
                    height,
                )
                .pl(px(ROW_PADDING_LEFT) + indent(device))
                .when(!current, |row| row.hover(move |style| style.bg(p.hover)))
                .on_click(cx.listener({
                    let id = device.id.clone();
                    let pool = has_pool.then(|| device.pool_id.clone());
                    move |this, _, window, cx| {
                        this.act(FrontendAction::Device(id.clone()), window, cx);
                        // Clicking a storage space (or its volume) also folds
                        // or unfolds the member disks of the pool it comes from.
                        if let Some(pool) = &pool {
                            this.toggle_pool(pool);
                        }
                    }
                }))
                // Dragged up or down, the row takes another place in the
                // list. While members are nested, they stay under their
                // storage space (or volume), which moves as a whole by its
                // own row.
                .when(!device.pool || !nested, |row| {
                    row.on_drag(DevicePayload, {
                        let rail = rail.clone();
                        let id = device.id.clone();
                        let top = f32::from(drawn_top(index));
                        let desktop = cx.entity().downgrade();
                        let device_list = device_list.clone();
                        move |_, _, window, cx| {
                            let pointer = f32::from(window.mouse_position().y);
                            let scroll = f32::from(device_list.offset().y);
                            let cancels = cx.cancelled_drags();
                            rail.update(cx, |rail, _| {
                                rail.take(&id, top, pointer, scroll, cancels)
                            });
                            let _ = desktop.update(cx, |_, cx| cx.notify());
                            cx.new(|_| DeviceGhost)
                        }
                    })
                })
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener({
                        let id = device.id.clone();
                        move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.device_menu(Some(id.clone()), window, cx);
                        }
                    }),
                )
                .child(text)
                .child(preview)
                .into_any_element()
            } else {
                // On its way out: drawn as it was, taking no input or focus.
                device_row(div(), p, height)
                    .pl(px(ROW_PADDING_LEFT) + indent(device))
                    .child(text)
                    .child(preview)
                    .into_any_element()
            };
            let row = match fading {
                Some(live) => super::super::super::shift::live(
                    row,
                    live.transform,
                    super::super::super::shift::Anchor::TopLeft,
                    live.anchor,
                )
                .into_any_element(),
                None => row,
            };
            // Where tests reach the row.
            let anchor = self.options.test.then(|| {
                let anchors = self.nav.anchors.clone();
                let name = SharedString::from(format!("device-{}", device.id));
                canvas(
                    move |bounds, _, _| {
                        anchors.borrow_mut().insert(name.clone(), bounds);
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0()
            });
            list = list.child(
                div()
                    .relative()
                    .w_full()
                    .flex_shrink_0()
                    .mt(place.gap)
                    .h(place.height)
                    .when(present < 1., |slot| slot.overflow_hidden())
                    .child(row)
                    .children(anchor),
            );
        }
        // Drawn after the rows, over them.
        list = list.children(raised);
        // Replace the device at full contrast and slide it from its direction
        // in the list. Layout stays in place so the scroll range is stable.
        let arrival = window.use_keyed_state("perf-device-arrival", cx, |_, _| {
            (String::new(), 0usize, 0f32, None::<Instant>)
        });
        let (previous_id, previous_index, mut direction, mut started) = arrival.read(cx).clone();
        let current_id = selected.as_ref().map(|d| d.id.clone()).unwrap_or_default();
        let cpu_details = current_id == "cpu" && self.perf.cpu_page == DevicePage::Details;
        if previous_id != current_id {
            if !previous_id.is_empty() {
                direction = (selected_index as f32 - previous_index as f32).signum();
                started = Some(Instant::now());
                self.perf.device_scroll.set_offset(point(px(0.), px(0.)));
            }
            arrival.update(cx, |state, _| {
                *state = (current_id, selected_index, direction, started)
            });
        }
        let progress = started
            .filter(|_| !cx.reduce_motion())
            .map(|at| (at.elapsed().as_secs_f32() / 0.25).min(1.))
            .unwrap_or(1.);
        let arriving = if progress < 1. {
            window.request_animation_frame();
            theme::ease_out(progress)
        } else {
            1.
        };
        let offset = point(
            px(0.),
            window.pixel_snap(px(direction * 16. * (1. - arriving))),
        );
        // Give the separately painted charts the same offset and viewport.
        self.charts.slide = (progress < 1.).then(|| charts::DeviceSlide {
            offset,
            viewport: Rc::new(Cell::new(Bounds::default())),
        });
        // A short card (the interface's size container query on the card)
        // takes the chart captions into the frames.
        let short = self
            .perf_card_height(window)
            .is_some_and(|card| card <= px(SHORT_CARD));
        let content = {
            let _inside = crate::frontend::state::CaptionsInsideGuard::set(
                &self.charts.captions_inside,
                short,
            );
            selected
                .map(|device| self.device_view(&device, window, cx))
                .unwrap_or_else(|| div().into_any_element())
        };
        let viewport = self.charts.slide.take().map(|slide| slide.viewport);
        let content = super::super::super::shift::shifted(
            div().flex_1().flex().flex_col().child(content),
            offset,
            1.,
        )
        .within_viewport(viewport)
        .into_any_element();
        let anchors = self.nav.anchors.clone();
        let splitter = div()
            .id("perf-sidebar-splitter")
            .group("perf-splitter")
            .relative()
            .w(px(PAGE_GAP))
            .h_full()
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .cursor_col_resize()
            .child(
                div()
                    .w(px(2.))
                    .h(px(24.))
                    .rounded(px(1.))
                    .invisible()
                    .group_hover("perf-splitter", |s| s.visible())
                    .bg(p.stroke_strong),
            )
            // Where tests take hold of it.
            .when(self.options.test, |d| {
                d.child(
                    canvas(
                        move |bounds, _, _| {
                            anchors
                                .borrow_mut()
                                .insert("perf-sidebar-splitter".into(), bounds);
                        },
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .inset_0(),
                )
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    let start = this.side_width(this.page_width(window));
                    if event.click_count >= 2 {
                        this.perf.sidebar_width = PanelSize::resetting(start, SIDE_DEFAULT, cx);
                        this.prefs.set("perfSideWidth", SIDE_DEFAULT);
                        this.nav.drag = None;
                    } else {
                        this.perf.sidebar_width.interrupt();
                        this.nav.drag = Some(("perf-sidebar".into(), event.position, start));
                    }
                    cx.stop_propagation();
                    cx.notify();
                }),
            );
        let chrome = self.perf.card_chrome.clone();
        let owner = cx.entity().downgrade();
        let device_card = div()
            .id("device-content")
            .track_scroll(&self.perf.device_scroll)
            .flex_1()
            .min_w_0()
            .min_h_0()
            .border_1()
            .border_color(p.stroke)
            .rounded(px(8.))
            .bg(p.layer)
            .overflow_y_scroll()
            // A sideways gesture at the end of a sensor table stays on that axis.
            .when(cpu_details, |card| card.restrict_scroll_to_axis())
            .flex()
            .flex_col()
            // Always reserve the scrollbar gutter so content width stays stable.
            .pr(px(scrollbar::SIZE))
            .child(content)
            // Keep the scrollbar track clear of the card's 8 px rounded corners.
            .child(
                scrollbar::scrollbar("device-scrollbar", &self.perf.device_scroll, p.dark)
                    .border(1.)
                    .track_margin(8.),
            );
        div()
            .size_full()
            .min_h_0()
            .px(px(PAGE_GAP))
            .flex()
            // The interface body line height; GPUI's default is taller.
            .line_height(relative(1.4))
            // The card is as tall as the page; its content box is inside the
            // border. What surrounds it changes rarely (text size, navigation,
            // toolbar rows): the views sized by it are built again then.
            .on_prepaint(move |bounds, window, cx| {
                let scale = window.scale_factor();
                let card = bounds.size.height - px(2.);
                let measured = window.viewport_size().height - card;
                let previous = chrome.get();
                if previous.is_none_or(|prev| {
                    crate::frontend::state::measurement_changed(prev, measured, scale)
                }) {
                    chrome.set(Some(measured));
                    // The first layout uses the viewport height for chart sizing.
                    if (previous.is_none() || short != (card <= px(SHORT_CARD)))
                        && !bounds.is_empty()
                    {
                        window.defer_presentation_until_layout();
                    }
                    window.defer(cx, move |_, cx| {
                        let _ = owner.update(cx, |_, cx| cx.notify());
                    });
                }
            })
            .when(!compact, |body| {
                body.child(list.child(scrollbar::scrollbar(
                    "devices-scrollbar",
                    &device_list,
                    p.dark,
                )))
                .child(splitter)
            })
            .child(device_card)
            .into_any_element()
    }
}
