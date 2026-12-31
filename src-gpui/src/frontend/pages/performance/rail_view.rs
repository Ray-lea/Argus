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
            // Every disk keeps its sort key: expanded and orphaned members
            // sort and drag like any other disk, while folded groups place
            // their members after their owner (`grouped`).
            disk: Some((u64::from(info.index), info.volumes.iter().min().cloned())),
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
            let mut seen_letters = HashSet::new();
            // A multi-disk volume is listed on every backing disk: visit disks
            // by physical number so the lowest-numbered backing disk supplies
            // each volume row, once per letter.
            let mut disk_order = (0..hw.disks.len()).collect::<Vec<_>>();
            disk_order.sort_by_key(|&index| hw.disks[index].info.index);
            for index in disk_order {
                let disk = &hw.disks[index];
                let info = &disk.info;
                for letter in &info.volumes {
                    if !seen_letters.insert(letter.clone()) {
                        continue;
                    }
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

/// How long a cached volume label stays fresh before a background refresh.
const LABEL_TTL: std::time::Duration = std::time::Duration::from_secs(10);

#[derive(Default)]
struct VolumeLabels {
    labels: HashMap<String, (String, Instant)>,
    pending: HashSet<String>,
}

fn volume_labels() -> &'static std::sync::Mutex<VolumeLabels> {
    static LABELS: std::sync::OnceLock<std::sync::Mutex<VolumeLabels>> = std::sync::OnceLock::new();
    LABELS.get_or_init(|| std::sync::Mutex::new(VolumeLabels::default()))
}

/// A volume's label (`C:` → its name) from the in-memory cache only, so row
/// building never blocks the UI thread on a volume query. Empty until the
/// background read lands (or when the volume has no label).
fn volume_label(letter: &str) -> String {
    volume_labels()
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .labels
        .get(letter)
        .map(|(label, _)| label.clone())
        .unwrap_or_default()
}

/// Reads a local volume's label synchronously. Only called on a background
/// executor. Empty when the volume has none or cannot be read.
fn read_volume_label(letter: &str) -> String {
    use windows::Win32::Storage::FileSystem::GetVolumeInformationW;
    use windows::core::PCWSTR;
    let root = format!("{letter}\\")
        .encode_utf16()
        .chain([0])
        .collect::<Vec<_>>();
    let mut name = [0u16; 261];
    let ok = unsafe {
        GetVolumeInformationW(
            PCWSTR(root.as_ptr()),
            Some(&mut name),
            None,
            None,
            None,
            None,
        )
    }
    .is_ok();
    if !ok {
        return String::new();
    }
    let end = name.iter().position(|&c| c == 0).unwrap_or(name.len());
    String::from_utf16_lossy(&name[..end])
}

/// Picks volume labels missing or older than `LABEL_TTL`, pairs each with its
/// lowest-numbered backing disk (for the read marker), and marks it pending
/// so another frame does not queue the same volume again.
fn pending_volume_label_reads(
    cache: &mut VolumeLabels,
    snapshot: &argus_core::Snapshot,
    now: Instant,
) -> Vec<(String, u32)> {
    if cache.labels.len() >= 64 {
        cache
            .labels
            .retain(|_, (_, at)| now.saturating_duration_since(*at) < LABEL_TTL);
    }
    let mut disks = snapshot.hardware.disks.iter().collect::<Vec<_>>();
    disks.sort_by_key(|disk| disk.info.index);
    let mut to_read = Vec::new();
    for disk in disks {
        for letter in &disk.info.volumes {
            if cache.pending.contains(letter) {
                continue;
            }
            let fresh = cache
                .labels
                .get(letter)
                .is_some_and(|(_, at)| now.saturating_duration_since(*at) < LABEL_TTL);
            if !fresh {
                cache.pending.insert(letter.clone());
                to_read.push((letter.clone(), disk.info.index));
            }
        }
    }
    to_read
}

/// Stores one finished background label read in the cache, clears its
/// pending flag and notifies the view.
fn queue_volume_label_result<T: 'static>(
    cx: &mut Context<T>,
    task: impl std::future::Future<Output = (String, String)> + Send + 'static,
) {
    cx.spawn(async move |this, cx| {
        let (letter, label) = task.await;
        let _ = this.update(cx, |_this, cx| {
            {
                let mut cache = volume_labels()
                    .lock()
                    .unwrap_or_else(|error| error.into_inner());
                cache.pending.remove(&letter);
                cache.labels.insert(letter, (label, Instant::now()));
            }
            cx.notify();
        });
    })
    .detach();
}

/// Production label refresh scheduling shared by `ensure_volume_labels` and
/// tests: marks stale/missing labels pending and runs one independent
/// background task per volume (bounded by the distinct pending-marked letters,
/// so later frames never re-queue a read in flight). Each task wraps its native
/// query in `disk_reads::read` and publishes its own result as soon as it
/// finishes, so a stalled volume never delays labels already read for others.
fn schedule_volume_label_reads<T: 'static>(
    executor: &gpui::BackgroundExecutor,
    cx: &mut Context<T>,
    snapshot: &argus_core::Snapshot,
    read_label: impl Fn(&str) -> String + Send + Sync + 'static,
) {
    let now = Instant::now();
    let to_read = {
        let mut cache = volume_labels()
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        pending_volume_label_reads(&mut cache, snapshot, now)
    };
    let read_label = std::sync::Arc::new(read_label);
    for (letter, disk) in to_read {
        let reader = std::sync::Arc::clone(&read_label);
        let task = executor.spawn(async move {
            let label = crate::disk_reads::read(disk, || reader(&letter));
            (letter, label)
        });
        queue_volume_label_result(cx, task);
    }
}

/// The physical disk id to match when switching away from row `current_id`:
/// the physical disk a shared volume row was switched to from (`origin`), or
/// the row's own `disk_id` when there is none.
fn switch_disk_identity<'a>(
    current_id: &'a str,
    row_disk_id: &'a str,
    origin: Option<&'a (String, String)>,
) -> &'a str {
    origin
        .filter(|(row_id, _)| row_id == current_id)
        .map(|(_, disk_id)| disk_id.as_str())
        .unwrap_or(row_disk_id)
}

/// Whether a drag's row `order` kept `disk_order` for the rows that place
/// themselves. Members nested under a shown owner sit where `grouped` puts
/// them, so only owners, standalone and orphan disks take part; expanded and
/// ungrouped members keep their sort keys.
fn drag_keeps_disk_order(
    devices: &[Device],
    shown: &[bool],
    order: &[String],
    disk_order: rail::DiskOrder,
    pools_nested: bool,
) -> bool {
    let shown_owners = shown_pool_owners(devices, shown);
    let sortable = devices
        .iter()
        .filter(|device| !pools_nested || !is_nested_member(device, &shown_owners))
        .collect::<Vec<_>>();
    let entries = sortable
        .iter()
        .map(|device| rail::Entry {
            key: &device.stable,
            disk: device
                .disk
                .as_ref()
                .map(|(number, letter)| (*number, letter.as_deref())),
        })
        .collect::<Vec<_>>();
    let indices = order
        .iter()
        .filter_map(|id| sortable.iter().position(|device| &device.id == id))
        .collect::<Vec<_>>();
    rail::keeps(&entries, &indices, disk_order)
}

/// Pool `selected` should unfold so it stays visible: it is a member nested
/// under a shown owner row in `devices`, whereas in `old_devices` it was not
/// nested under a shown owner. That covers both a disk newly gaining pool
/// membership and a member whose pool's owner row only just arrived (its
/// `pool_id` already matched, so checking `pool_id` changes alone misses it).
/// Callers skip already-unfolded pools so manual folding is never undone.
fn newly_nested_selected(
    devices: &[Device],
    old_devices: &[Device],
    selected: &str,
    shown: &[bool],
    old_shown: &[bool],
) -> Option<String> {
    let current = devices
        .iter()
        .find(|device| device.id == selected && device.pool && !device.pool_id.is_empty())?;
    let owners = shown_pool_owners(devices, shown);
    if !is_nested_member(current, &owners) {
        return None;
    }
    let old_owners = shown_pool_owners(old_devices, old_shown);
    let already_nested_in_same_pool = old_devices
        .iter()
        .find(|device| device.id == selected)
        .is_some_and(|device| {
            device.pool_id == current.pool_id && is_nested_member(device, &old_owners)
        });
    (!already_nested_in_same_pool).then(|| current.pool_id.clone())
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

/// Each listed pool's single owning parent row id (`pool_id` → row `id`):
/// the first non-member row with that `pool_id` when the pool has members.
/// `grouped`, drag blocks, chevrons and pool counts all use this one rule so
/// two volumes of the same pool never both claim its members.
fn pool_owners(devices: &[Device]) -> HashMap<String, String> {
    let mut owners = HashMap::new();
    for device in devices {
        if device.pool || device.pool_id.is_empty() || owners.contains_key(&device.pool_id) {
            continue;
        }
        if devices
            .iter()
            .any(|member| member.pool && member.pool_id == device.pool_id)
        {
            owners.insert(device.pool_id.clone(), device.id.clone());
        }
    }
    owners
}

/// The pool owners whose rows are shown in the list (`shown` from `rail::shown`
/// on the hidden keys). A pool whose owner row is hidden has no parent on
/// screen, so its members behave as standalone rows.
fn shown_pool_owners(devices: &[Device], shown: &[bool]) -> HashMap<String, String> {
    pool_owners(devices)
        .into_iter()
        .filter(|(_, owner_id)| {
            devices
                .iter()
                .zip(shown)
                .any(|(device, shown)| *shown && &device.id == owner_id)
        })
        .collect()
}

/// Whether a member disk is grouped under a shown parent row in `owners`.
fn is_nested_member(device: &Device, owners: &HashMap<String, String>) -> bool {
    device.pool && !device.pool_id.is_empty() && owners.contains_key(&device.pool_id)
}

/// `devices` with each storage pool's member disks directly below the
/// single shown parent row that owns them (`shown_pool_owners`). Members
/// whose pool has no shown parent row stay where they are as standalone rows.
fn grouped(devices: Vec<Device>, shown: &[bool]) -> Vec<Device> {
    let owners = shown_pool_owners(&devices, shown);
    let mut attached: HashMap<String, Vec<Device>> = HashMap::new();
    let mut grouped_positions = HashSet::new();
    for (position, device) in devices.iter().enumerate() {
        if is_nested_member(device, &owners) {
            attached
                .entry(device.pool_id.clone())
                .or_default()
                .push(device.clone());
            grouped_positions.insert(position);
        }
    }
    let mut out = Vec::with_capacity(devices.len());
    for (position, device) in devices.into_iter().enumerate() {
        if grouped_positions.contains(&position) {
            continue;
        }
        let is_owner = !device.pool
            && owners
                .get(&device.pool_id)
                .is_some_and(|owner| *owner == device.id);
        let pool_id = is_owner.then(|| device.pool_id.clone());
        out.push(device);
        if let Some(pool_id) = pool_id
            && let Some(mut members) = attached.remove(&pool_id)
        {
            members.sort_by_key(|member| member.index);
            out.extend(members);
        }
    }
    out
}

/// Lists `devices` exactly as `listed_devices` does (`rail::arrange`, then
/// `grouped` while `nested`), returning the listed rows and their aligned
/// `shown` flags.
fn arrange_listed(
    devices: Vec<Device>,
    saved: &[String],
    disk_order: rail::DiskOrder,
    nested: bool,
    shown_for: impl Fn(&[Device]) -> Vec<bool>,
) -> (Vec<Device>, Vec<bool>) {
    let order = rail::arrange(&order_entries(&devices), saved, disk_order);
    let mut slots = devices.into_iter().map(Some).collect::<Vec<_>>();
    let listed: Vec<Device> = order
        .into_iter()
        .filter_map(|index| slots.get_mut(index)?.take())
        .collect();
    let shown_before = shown_for(&listed);
    let listed = if nested {
        grouped(listed, &shown_before)
    } else {
        listed
    };
    let shown = shown_for(&listed);
    (listed, shown)
}

/// Resolves a shortcut's target row id (see `Desktop::device_target`).
/// `volumes` are `preferred`'s drive letters and `physical_exists` says whether
/// `preferred` is a `disk:N` present in the current snapshot.
fn shortcut_target(
    devices: &[Device],
    shown: &[bool],
    hidden: &HashSet<String>,
    volumes: &[String],
    physical_exists: bool,
    kind: &str,
    preferred: String,
) -> String {
    if kind == "disk" && preferred.starts_with("disk:") && physical_exists {
        return preferred;
    }
    let candidates = devices
        .iter()
        .zip(shown)
        .filter(|(device, shown)| **shown && device.kind == kind)
        .map(|(device, _)| &device.id)
        .collect::<Vec<_>>();
    if candidates.iter().any(|id| **id == preferred) {
        return preferred;
    }
    if kind == "disk"
        && let Some(id) = matching_disk_row(devices, hidden, &preferred, volumes)
        && let Some(device) = devices
            .iter()
            .zip(shown)
            .find(|(device, shown)| device.id == id && **shown && device.kind == kind)
    {
        return device.0.id.clone();
    }
    candidates
        .first()
        .map(|id| (*id).clone())
        .unwrap_or(preferred)
}

/// Which rows are drawn given `shown` (those not hidden by the user): in the
/// folded pool display a member shows while its pool is unfolded, or while
/// its pool's owner row (`pool_owners`, the one row with the unfold control)
/// is not shown. Never shows a row the user hid, and always leaves at least
/// one row drawable when `shown` has one.
fn visible_with_pools(
    devices: &[Device],
    shown: &[bool],
    folded: bool,
    unfolded: &HashSet<String>,
) -> Vec<bool> {
    if !folded {
        return shown.to_vec();
    }
    let shown_owners = shown_pool_owners(devices, shown);
    devices
        .iter()
        .zip(shown)
        .map(|(device, shown)| {
            if device.pool && !device.pool_id.is_empty() {
                *shown
                    && (unfolded.contains(&device.pool_id)
                        || !shown_owners.contains_key(device.pool_id.as_str()))
            } else {
                *shown
            }
        })
        .collect()
}

/// A row in `devices` that stands for physical disk `disk_id` (`disk:<n>`):
/// a visible non-member row of that disk first (preferring a row `disk_id`
/// ties directly to the disk over a shared volume row of another disk), then
/// a visible member row, then a non-member row. `volumes` are the disk's
/// drive letters: a multi-disk volume's row carries its lowest-numbered
/// backing disk's `disk_id`, yet stands for every disk sharing the letter.
/// Used to open `disk:<n>` targets in the drive letter display.
fn matching_disk_row(
    devices: &[Device],
    hidden: &HashSet<String>,
    disk_id: &str,
    volumes: &[String],
) -> Option<String> {
    let exact = |device: &Device| device.disk_id.as_deref() == Some(disk_id);
    let matches = |device: &Device| {
        exact(device)
            || (device.id.starts_with("volume:")
                && volumes
                    .iter()
                    .any(|letter| device.id == format!("volume:{letter}")))
    };
    let visible_exact_non_member = devices
        .iter()
        .find(|device| exact(device) && !device.pool && !hidden.contains(&device.stable));
    let visible_non_member = devices
        .iter()
        .find(|device| matches(device) && !device.pool && !hidden.contains(&device.stable));
    let visible_member = devices
        .iter()
        .find(|device| matches(device) && !hidden.contains(&device.stable));
    let non_member = devices
        .iter()
        .find(|device| matches(device) && !device.pool);
    visible_exact_non_member
        .or(visible_non_member)
        .or(visible_member)
        .or(non_member)
        .map(|device| device.id.clone())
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

    /// How storage pool member disks are listed: folded under the parent row
    /// that owns them, or on their own rows flat.
    pub(in crate::frontend) fn pool_display(&self) -> rail::PoolDisplay {
        rail::PoolDisplay::parse(&self.prefs.get::<String>(rail::POOL_DISPLAY, String::new()))
    }

    /// Whether storage pools are shown folded (the default): member disks
    /// sit under the storage space (or drive letter) that owns them and stay
    /// hidden until it is clicked.
    pub(in crate::frontend) fn pools_folded(&self) -> bool {
        self.pool_display() == rail::PoolDisplay::Folded
    }

    /// Whether member disks are nested under their parent row: while pools
    /// are shown folded, in either disk display. Expanded pools list every
    /// disk flat and let members drag on their own.
    fn pools_nested(&self) -> bool {
        self.pools_folded()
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
        let hidden = self.hidden_devices();
        let mut next_origin = None;
        if !new.iter().any(|device| device.id == self.perf.device)
            && let Some(current) = old.iter().find(|device| device.id == self.perf.device)
            && let Some(row_disk) = current.disk_id.as_deref()
        {
            let disk =
                switch_disk_identity(&self.perf.device, row_disk, self.volume_origin.as_ref());
            if let Some(next_id) = matching_disk_row(&new, &hidden, disk, &self.disk_volumes(disk))
            {
                if next_id.starts_with("volume:") {
                    next_origin = Some((next_id.clone(), disk.to_owned()));
                }
                self.perf.device = next_id;
                self.prefs.set("perfDevice", &self.perf.device);
            }
        }
        self.volume_origin = next_origin;
        self.prefs.set(rail::DISK_DISPLAY, display.key());
        // A selected member disk stays visible: its pool unfolds in the
        // folded pool display.
        let selected = self.perf.device.clone();
        self.expand_pool_for(&selected);
    }

    /// Switches pool display (`Folded` / `Expanded`), keeping the selected
    /// member disk in view: switching to folded unfolds that member's pool
    /// and leaves every other pool as it was.
    pub(in crate::frontend) fn set_pool_display(&mut self, display: rail::PoolDisplay) {
        if self.pool_display() == display {
            return;
        }
        let selected_pool = (display == rail::PoolDisplay::Folded)
            .then(|| {
                self.listed_devices()
                    .into_iter()
                    .find(|device| {
                        device.id == self.perf.device && device.pool && !device.pool_id.is_empty()
                    })
                    .map(|device| device.pool_id)
            })
            .flatten();
        self.prefs.set(rail::POOL_DISPLAY, display.key());
        if let Some(pool_id) = selected_pool {
            let mut pools = self.expanded_pools();
            pools.insert(pool_id);
            self.prefs
                .set(rail::EXPANDED_POOLS, pools.into_iter().collect::<Vec<_>>());
        }
    }

    /// Resolves a device id requested from outside the list (overview parts,
    /// vitals cards, tray, test controls) to a row of the active disk display:
    /// `disk:<n>` becomes a row of that disk in drive-letter mode, or switches
    /// back to physical display when the disk has no row there (no letter).
    pub(in crate::frontend) fn resolve_action_device(&mut self, preferred: String) -> String {
        if !preferred.starts_with("disk:") {
            return preferred;
        }
        let display = self.disk_display();
        let devices = available_devices(self.snapshot.as_deref(), self.nav.palette, display);
        if devices.iter().any(|device| device.id == preferred) {
            return preferred;
        }
        let exists = self.snapshot.as_deref().is_some_and(|snapshot| {
            snapshot
                .hardware
                .disks
                .iter()
                .any(|disk| format!("disk:{}", disk.info.index) == preferred)
        });
        if !exists {
            return preferred;
        }
        if let Some(id) = matching_disk_row(
            &devices,
            &self.hidden_devices(),
            &preferred,
            &self.disk_volumes(&preferred),
        ) {
            return id;
        }
        self.set_disk_display(rail::DiskDisplay::Physical);
        preferred
    }

    /// The drive letters of physical disk `disk_id` (`disk:<n>`) in the
    /// current snapshot, empty when unknown.
    fn disk_volumes(&self, disk_id: &str) -> Vec<String> {
        self.snapshot
            .as_deref()
            .and_then(|snapshot| {
                snapshot
                    .hardware
                    .disks
                    .iter()
                    .find(|disk| format!("disk:{}", disk.info.index) == disk_id)
                    .map(|disk| disk.info.volumes.clone())
            })
            .unwrap_or_default()
    }

    /// Starts a background read for volume labels that are missing or past
    /// `LABEL_TTL`, under the `disk_reads` marker, then refreshes the page once
    /// they arrive. Never runs on the UI thread and never touches real
    /// volumes in fixture runs.
    fn ensure_volume_labels(&mut self, cx: &mut Context<Self>) {
        if self.options.fixture.is_some()
            || self.disk_display() != rail::DiskDisplay::Letter
            || crate::disk_reads::held()
        {
            return;
        }
        let Some(snapshot) = self.snapshot.as_deref() else {
            return;
        };
        let executor = cx.background_executor().clone();
        schedule_volume_label_reads(&executor, cx, snapshot, read_volume_label);
    }

    /// The devices in the order the list shows them (`rail::arrange`), with
    /// each storage pool's member disks right after the storage space that
    /// owns them while pools are folded; in the expanded pool display the
    /// member disks keep their own places among the disks.
    pub(super) fn listed_devices(&self) -> Vec<Device> {
        let devices = available_devices(
            self.snapshot.as_deref(),
            self.nav.palette,
            self.disk_display(),
        );
        arrange_listed(
            devices,
            &self.prefs.get::<Vec<String>>(rail::ORDER, Vec::new()),
            self.disk_order(),
            self.pools_nested(),
            |listed| self.shown_devices(listed),
        )
        .0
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
        // Match `performance_view` (`listed_devices` + `shown_pool_owners`):
        // picking owners from the un-arranged slice could pick a hidden
        // earlier candidate while the list nested under a shown later one.
        let devices = self.listed_devices();
        let shown = self.shown_devices(&devices);
        if !drag_keeps_disk_order(
            &devices,
            &shown,
            order,
            self.disk_order(),
            self.pools_nested(),
        ) {
            self.prefs
                .set(rail::DISK_ORDER, rail::DiskOrder::Custom.key());
        }
        let indices = order
            .iter()
            .filter_map(|id| devices.iter().position(|device| &device.id == id))
            .collect::<Vec<_>>();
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

    /// Which of `devices` the list draws: those not hidden, and in the folded
    /// pool display a pool's member disks only while the pool is unfolded or
    /// has no shown owner row to unfold them from.
    pub(super) fn visible_devices(&self, devices: &[Device]) -> Vec<bool> {
        self.visible_with(devices, &self.hidden_devices())
    }

    fn visible_with(&self, devices: &[Device], hidden: &HashSet<String>) -> Vec<bool> {
        let keys = devices
            .iter()
            .map(|device| device.stable.as_str())
            .collect::<Vec<_>>();
        let shown = rail::shown(&keys, hidden);
        visible_with_pools(devices, &shown, self.pools_folded(), &self.expanded_pools())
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
                    self.volume_origin = None;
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

    /// Keeps the selected disk visible when a fresh snapshot newly nests it
    /// under a shown pool owner (new pool membership, or the pool's owner row
    /// only just arrived from its worker): otherwise folding hides it.
    pub(in crate::frontend) fn keep_selected_pool_member_visible(
        &mut self,
        previous: Option<&argus_core::Snapshot>,
    ) {
        if !self.pools_folded() {
            return;
        }
        let display = self.disk_display();
        let saved = self.prefs.get::<Vec<String>>(rail::ORDER, Vec::new());
        let disk_order = self.disk_order();
        let nested = self.pools_nested();
        let hidden = self.hidden_devices();
        let shown_for = |listed: &[Device]| {
            let keys = listed
                .iter()
                .map(|device| device.stable.as_str())
                .collect::<Vec<_>>();
            rail::shown(&keys, &hidden)
        };
        let (devices, shown) = arrange_listed(
            available_devices(self.snapshot.as_deref(), self.nav.palette, display),
            &saved,
            disk_order,
            nested,
            shown_for,
        );
        let (old_devices, old_shown) = arrange_listed(
            available_devices(previous, self.nav.palette, display),
            &saved,
            disk_order,
            nested,
            shown_for,
        );
        if let Some(pool_id) = newly_nested_selected(
            &devices,
            &old_devices,
            &self.perf.device,
            &shown,
            &old_shown,
        ) && !self.pool_unfolded(&pool_id)
        {
            self.toggle_pool(&pool_id);
        }
    }

    /// The device a shortcut to one of `kind` opens. An existing physical
    /// `disk:N` target passes through unchanged so `FrontendAction::Device`
    /// resolves its row (`resolve_action_device` falls back to physical
    /// display for unlettered disks, keeps `volume_origin` for shared
    /// volumes, and applies the handler's hidden-reveal policy). Other
    /// targets return `preferred` while shown, else the first shown row of
    /// `kind`, else `preferred`.
    pub(in crate::frontend) fn device_target(&self, kind: &str, preferred: String) -> String {
        let devices = self.listed_devices();
        let shown = self.shown_devices(&devices);
        let physical_exists = kind == "disk"
            && preferred
                .strip_prefix("disk:")
                .and_then(|number| number.parse::<u32>().ok())
                .is_some_and(|index| {
                    self.snapshot.as_deref().is_some_and(|snapshot| {
                        snapshot
                            .hardware
                            .disks
                            .iter()
                            .any(|disk| disk.info.index == index)
                    })
                });
        let hidden = self.hidden_devices();
        let volumes = self.disk_volumes(&preferred);
        shortcut_target(
            &devices,
            &shown,
            &hidden,
            &volumes,
            physical_exists,
            kind,
            preferred,
        )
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
        let shown = self.shown_devices(&devices);
        // Folded members stay in the picker: opening one through `Device`
        // unfolds its pool, which compact mode relies on as it hides the rail.
        let mut items: Vec<_> = devices
            .iter()
            .zip(&shown)
            .filter(|(device, is_shown)| **is_shown && device.kind != "pool")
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

    fn device_sub(&self, device: &Device, pool_group: bool) -> String {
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
                if self.pools_folded() && pool_group {
                    let count = hw
                        .disks
                        .iter()
                        .filter(|member| {
                            member.info.storage_pool && member.info.pool_id == device.pool_id
                        })
                        .count();
                    if count > 0 {
                        parts.insert(
                            0,
                            theme::counted("performance.devices.pool.count", count as u64, &[]),
                        );
                    }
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
        self.ensure_volume_labels(cx);
        let shown_keys = self.shown_devices(&devices);
        let pool_owner_map = shown_pool_owners(&devices, &shown_keys);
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
            pool_owner_map
                .iter()
                .map(|(pool_id, owner_id)| {
                    let members = devices
                        .iter()
                        .filter(|device| device.pool && &device.pool_id == pool_id)
                        .map(|device| device.id.clone())
                        .collect::<Vec<_>>();
                    (owner_id.clone(), members)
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
            if nested && is_nested_member(device, &pool_owner_map) {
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
                && pool_owner_map
                    .get(&device.pool_id)
                    .is_some_and(|owner| *owner == device.id);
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
                            self.device_sub(device, has_pool)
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
                .when(
                    !nested || !is_nested_member(device, &pool_owner_map),
                    |row| {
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
                    },
                )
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

#[cfg(test)]
mod tests {
    use super::{
        Device, Hsla, Instant, VolumeLabels, arrange_listed, drag_keeps_disk_order, grouped,
        is_nested_member, matching_disk_row, newly_nested_selected, pending_volume_label_reads,
        pool_owners, rail, schedule_volume_label_reads, shortcut_target, shown_pool_owners,
        switch_disk_identity, visible_with_pools, volume_label, volume_labels,
    };
    use std::collections::HashSet;

    fn row(id: &str, kind: &'static str, index: usize, pool: bool, pool_id: &str) -> Device {
        Device {
            id: id.to_owned(),
            title: id.to_owned(),
            model: String::new(),
            color: Hsla::default(),
            kind,
            index,
            stable: id.to_owned(),
            disk: (kind == "disk").then_some((index as u64, None)),
            pool,
            pool_id: pool_id.to_owned(),
            disk_id: (kind == "disk").then(|| id.to_owned()),
        }
    }

    fn ids(devices: &[Device]) -> Vec<&str> {
        devices.iter().map(|device| device.id.as_str()).collect()
    }

    #[test]
    fn pool_ownership_groups_under_one_parent_and_leaves_orphans_alone() {
        let devices = vec![
            row("cpu", "cpu", 0, false, ""),
            row("volume:D:", "disk", 3, false, "pool-a"),
            row("disk:5", "disk", 0, true, "pool-a"),
            row("volume:E:", "disk", 3, false, "pool-a"),
            row("disk:6", "disk", 1, true, "pool-a"),
            row("disk:9", "disk", 2, true, "pool-b"),
        ];
        let owners = pool_owners(&devices);
        assert_eq!(owners.len(), 1);
        assert_eq!(owners.get("pool-a").map(String::as_str), Some("volume:D:"));
        assert!(!owners.contains_key("pool-b"));

        let all_shown = vec![true; devices.len()];
        let grouped_list = grouped(devices.clone(), &all_shown);
        assert_eq!(
            ids(&grouped_list),
            vec![
                "cpu",
                "volume:D:",
                "disk:5",
                "disk:6",
                "volume:E:",
                "disk:9"
            ]
        );
        assert!(is_nested_member(&grouped_list[2], &owners));
        assert!(is_nested_member(&grouped_list[3], &owners));
        assert!(
            !is_nested_member(&grouped_list[5], &owners),
            "an orphan member without a parent row is not a nested member"
        );
    }

    #[test]
    fn visibility_never_hides_everything_or_revives_hidden_rows() {
        let devices = vec![
            row("cpu", "cpu", 0, false, ""),
            row("memory", "memory", 0, false, ""),
            row("volume:D:", "disk", 3, false, "pool-a"),
            row("disk:5", "disk", 0, true, "pool-a"),
            row("disk:6", "disk", 1, true, "pool-a"),
            row("disk:9", "disk", 2, true, "pool-b"),
        ];
        for folded in [false, true] {
            for unfold_pool_a in [false, true] {
                let mut unfolded = HashSet::new();
                if unfold_pool_a {
                    unfolded.insert("pool-a".to_owned());
                }
                for mask in 0u32..(1 << devices.len()) {
                    let mut hidden = HashSet::new();
                    for (index, device) in devices.iter().enumerate() {
                        if mask & (1 << index) != 0 {
                            hidden.insert(device.stable.clone());
                        }
                    }
                    let keys = devices
                        .iter()
                        .map(|device| device.stable.as_str())
                        .collect::<Vec<_>>();
                    let shown = rail::shown(&keys, &hidden);
                    let visible = visible_with_pools(&devices, &shown, folded, &unfolded);
                    assert!(
                        visible.contains(&true),
                        "folded={folded} mask={mask} left no row drawable"
                    );
                    for (index, is_visible) in visible.iter().enumerate() {
                        if *is_visible {
                            assert!(shown[index], "a hidden row was revived");
                        }
                    }
                    // An orphan pool member is independent of fold state.
                    assert_eq!(visible[5], shown[5]);
                }
            }
        }

        // Hiding the parent of a closed pool exposes its still-unhidden members.
        let mut hidden = HashSet::from(["cpu".to_owned(), "memory".to_owned()]);
        let keys = devices
            .iter()
            .map(|device| device.stable.as_str())
            .collect::<Vec<_>>();
        hidden.insert("volume:D:".to_owned());
        let shown = rail::shown(&keys, &hidden);
        let visible = visible_with_pools(&devices, &shown, true, &HashSet::new());
        assert!(!visible[2] && visible[3] && visible[4]);

        // Two non-member rows of one pool: only the owner row unfolds them, so
        // hiding the owner exposes members even while another row of the pool
        // stays shown, and hiding only the non-owner row keeps them folded.
        let mut second = row("volume:E:", "disk", 3, false, "pool-a");
        second.disk_id = Some("disk:3".to_owned());
        let two_parents = vec![
            devices[0].clone(),
            devices[1].clone(),
            devices[2].clone(),
            second,
            devices[3].clone(),
            devices[4].clone(),
        ];
        let keys = two_parents
            .iter()
            .map(|device| device.stable.as_str())
            .collect::<Vec<_>>();
        let hidden = HashSet::from(["volume:D:".to_owned()]);
        let shown = rail::shown(&keys, &hidden);
        let visible = visible_with_pools(&two_parents, &shown, true, &HashSet::new());
        assert!(!visible[2] && visible[3] && visible[4] && visible[5]);

        let hidden = HashSet::from(["volume:E:".to_owned()]);
        let shown = rail::shown(&keys, &hidden);
        let visible = visible_with_pools(&two_parents, &shown, true, &HashSet::new());
        assert!(visible[2] && !visible[3] && !visible[4] && !visible[5]);
    }

    #[test]
    fn matching_disk_row_prefers_a_visible_volume_row() {
        let mut d = row("volume:D:", "disk", 0, false, "");
        d.disk_id = Some("disk:1".to_owned());
        let mut e = row("volume:E:", "disk", 1, false, "");
        e.disk_id = Some("disk:1".to_owned());
        let letters = vec!["D:".to_owned(), "E:".to_owned()];
        let devices = vec![d, e];
        assert_eq!(
            matching_disk_row(&devices, &HashSet::new(), "disk:1", &letters).as_deref(),
            Some("volume:D:")
        );
        let hidden = HashSet::from(["volume:D:".to_owned()]);
        assert_eq!(
            matching_disk_row(&devices, &hidden, "disk:1", &letters).as_deref(),
            Some("volume:E:")
        );

        // A spanned volume row belongs to its lowest-numbered disk (disk 1),
        // yet still stands for the other backing disk (disk 7). And when disk 7
        // also has a row of its own (F:), that row wins over the shared one.
        let mut g = row("volume:G:", "disk", 0, false, "");
        g.disk_id = Some("disk:1".to_owned());
        let mut f = row("volume:F:", "disk", 0, false, "");
        f.disk_id = Some("disk:7".to_owned());
        let shared_only = vec![g.clone()];
        assert_eq!(
            matching_disk_row(&shared_only, &HashSet::new(), "disk:7", &["G:".to_owned()])
                .as_deref(),
            Some("volume:G:")
        );
        let mut b = row("volume:B:", "disk", 0, false, "");
        b.disk_id = Some("disk:1".to_owned());
        let both = vec![b, f];
        let shared_letters = vec!["B:".to_owned(), "F:".to_owned()];
        assert_eq!(
            matching_disk_row(&both, &HashSet::new(), "disk:7", &shared_letters).as_deref(),
            Some("volume:F:")
        );
    }

    #[test]
    fn orphan_members_of_a_hidden_owner_are_not_nested() {
        let devices = vec![
            row("volume:E:", "disk", 3, false, "pool-b"),
            row("disk:4", "disk", 0, true, "pool-b"),
            row("disk:5", "disk", 1, true, "pool-b"),
            row("volume:C:", "disk", 0, false, "pool-a"),
            row("disk:2", "disk", 2, true, "pool-a"),
        ];
        let all_shown = vec![true; devices.len()];
        let shown_owners = shown_pool_owners(&devices, &all_shown);
        assert!(is_nested_member(&devices[1], &shown_owners));
        assert!(is_nested_member(&devices[4], &shown_owners));

        let hidden = HashSet::from(["volume:E:".to_owned(), "volume:C:".to_owned()]);
        let keys = devices
            .iter()
            .map(|device| device.stable.as_str())
            .collect::<Vec<_>>();
        let shown = rail::shown(&keys, &hidden);
        let shown_owners = shown_pool_owners(&devices, &shown);
        assert!(shown_owners.is_empty());
        for index in [1, 2, 4] {
            assert!(
                !is_nested_member(&devices[index], &shown_owners),
                "member of a hidden owner must behave as a standalone row"
            );
        }

        // Grouping only nests under shown owners: with owner volume:E: hidden,
        // its members keep their arranged places instead of being pulled back.
        let arranged = vec![
            row("disk:4", "disk", 0, true, "pool-b"),
            row("cpu", "cpu", 0, false, ""),
            row("volume:E:", "disk", 3, false, "pool-b"),
            row("disk:5", "disk", 1, true, "pool-b"),
        ];
        let hidden_owner = HashSet::from(["volume:E:".to_owned()]);
        let keys = arranged
            .iter()
            .map(|device| device.stable.as_str())
            .collect::<Vec<_>>();
        let shown_orphans = rail::shown(&keys, &hidden_owner);
        assert_eq!(
            ids(&grouped(arranged.clone(), &shown_orphans)),
            vec!["disk:4", "cpu", "volume:E:", "disk:5"]
        );
        let shown_all = vec![true; arranged.len()];
        assert_eq!(
            ids(&grouped(arranged, &shown_all)),
            vec!["cpu", "volume:E:", "disk:4", "disk:5"]
        );
    }

    #[test]
    fn nested_followers_do_not_flip_disk_order_on_non_disk_drag() {
        let devices = vec![
            row("cpu", "cpu", 0, false, ""),
            row("memory", "memory", 0, false, ""),
            row("disk:0", "disk", 0, true, "pool-a"),
            row("disk:1", "disk", 1, false, ""),
            row("disk:5", "disk", 5, false, "pool-a"),
        ];
        let shown = vec![true; devices.len()];
        // Folded list renders [cpu, memory, disk:1, disk:5, disk:0] because the
        // member sits under owner disk:5. Moving only CPU past memory must not
        // turn disk order into Custom.
        let moved_cpu = ["memory", "cpu", "disk:1", "disk:5", "disk:0"]
            .map(str::to_owned)
            .to_vec();
        assert!(drag_keeps_disk_order(
            &devices,
            &shown,
            &moved_cpu,
            rail::DiskOrder::Number,
            true,
        ));

        // Moving the owner past a standalone disk still changes disk order.
        let moved_owner = ["cpu", "memory", "disk:5", "disk:0", "disk:1"]
            .map(str::to_owned)
            .to_vec();
        assert!(!drag_keeps_disk_order(
            &devices,
            &shown,
            &moved_owner,
            rail::DiskOrder::Number,
            true,
        ));

        // The very same row order after member disk:0 passes disk:1: nested
        // under a shown owner it follows its group and does not flip Number
        // order; expanded, or orphaned under a hidden owner, it does.
        let reordered_member = ["cpu", "memory", "disk:1", "disk:0", "disk:5"]
            .map(str::to_owned)
            .to_vec();
        assert!(drag_keeps_disk_order(
            &devices,
            &shown,
            &reordered_member,
            rail::DiskOrder::Number,
            true,
        ));
        assert!(!drag_keeps_disk_order(
            &devices,
            &shown,
            &reordered_member,
            rail::DiskOrder::Number,
            false,
        ));
        let owner_hidden = vec![true, true, true, true, false];
        assert!(!drag_keeps_disk_order(
            &devices,
            &owner_hidden,
            &reordered_member,
            rail::DiskOrder::Number,
            true,
        ));
    }

    #[test]
    fn shared_volume_round_trip_keeps_origin_disk() {
        let origin = ("volume:G:".to_owned(), "disk:7".to_owned());
        assert_eq!(
            switch_disk_identity("volume:G:", "disk:1", Some(&origin)),
            "disk:7"
        );
        assert_eq!(switch_disk_identity("volume:G:", "disk:1", None), "disk:1");
        let other_row = ("volume:E:".to_owned(), "disk:9".to_owned());
        assert_eq!(
            switch_disk_identity("volume:G:", "disk:1", Some(&other_row)),
            "disk:1"
        );

        let physical = vec![
            row("disk:1", "disk", 0, false, ""),
            row("disk:7", "disk", 1, false, ""),
        ];
        let back = switch_disk_identity("volume:G:", "disk:1", Some(&origin));
        assert_eq!(
            matching_disk_row(&physical, &HashSet::new(), back, &["G:".to_owned()]).as_deref(),
            Some("disk:7")
        );
    }

    #[test]
    fn pool_membership_recovery_unfolds_only_newly_pooled_selection() {
        let owner_a = row("volume:D:", "disk", 3, false, "pool-a");
        let owner_b = row("volume:E:", "disk", 3, false, "pool-b");
        let member = row("disk:2", "disk", 2, true, "pool-a");
        let standalone = row("disk:2", "disk", 2, false, "");
        let with_a = [owner_a.clone(), member.clone()];
        let standalone_with_a = [owner_a, standalone.clone()];
        assert_eq!(
            newly_nested_selected(
                &with_a,
                &standalone_with_a,
                "disk:2",
                &[true, true],
                &[true, true]
            ),
            Some("pool-a".to_owned())
        );
        assert_eq!(
            newly_nested_selected(&with_a, &with_a, "disk:2", &[true, true], &[true, true]),
            None
        );
        assert_eq!(
            newly_nested_selected(
                &standalone_with_a,
                &with_a,
                "disk:2",
                &[true, true],
                &[true, true]
            ),
            None
        );
        assert_eq!(
            newly_nested_selected(
                &with_a,
                &standalone_with_a,
                "disk:9",
                &[true, true],
                &[true, true]
            ),
            None
        );
        let other_pool = row("disk:2", "disk", 2, true, "pool-b");
        let with_b = [owner_b, other_pool];
        assert_eq!(
            newly_nested_selected(&with_a, &with_b, "disk:2", &[true, true], &[true, true]),
            Some("pool-a".to_owned())
        );
    }

    #[test]
    fn selected_member_unfolds_when_its_owner_row_arrives_later() {
        // Member already has pool_id = pool-a in the previous snapshot, but
        // pool-a's owner row (the virtual space disk) is not initialized yet,
        // so the member is listed standalone and visible.
        let member = row("disk:2", "disk", 2, true, "pool-a");
        let owner = row("disk:10", "disk", 10, false, "pool-a");
        let old = [member.clone()];
        let now = [owner.clone(), member.clone()];
        assert_eq!(
            newly_nested_selected(&now, &old, "disk:2", &[true, true], &[true]),
            Some("pool-a".to_owned())
        );

        // Once nested in both snapshots, an already-folded/unfolded state is
        // left alone (no repeated unfolding of a group the user manages).
        assert_eq!(
            newly_nested_selected(&now, &now, "disk:2", &[true, true], &[true, true]),
            None
        );

        // If the arriving owner row is itself hidden, the member stays an
        // exposed orphan rather than becoming nested, so no unfold is needed.
        assert_eq!(
            newly_nested_selected(&now, &old, "disk:2", &[false, true], &[true]),
            None
        );
    }

    #[test]
    fn keep_device_order_uses_listed_owners_not_unarranged_owners() {
        let mut owner_e = row("volume:E:", "disk", 3, false, "pool-a");
        owner_e.disk = Some((69, Some("E:".to_owned())));
        let mut owner_d = row("volume:D:", "disk", 3, false, "pool-a");
        owner_d.disk = Some((68, Some("D:".to_owned())));
        let mut m4 = row("disk:4", "disk", 0, true, "pool-a");
        m4.disk = Some((4, Some("D:".to_owned())));
        let mut m5 = row("disk:5", "disk", 1, true, "pool-a");
        m5.disk = Some((5, None));
        let raw = vec![
            row("cpu", "cpu", 0, false, ""),
            owner_e, // Earlier in slice order than volume:D:, and hidden.
            owner_d,
            m4,
            m5,
            row("memory", "memory", 0, false, ""),
        ];
        let hidden = HashSet::from(["volume:E:".to_owned()]);
        let shown_for = |listed: &[Device]| {
            let keys = listed
                .iter()
                .map(|device| device.stable.as_str())
                .collect::<Vec<_>>();
            rail::shown(&keys, &hidden)
        };
        let raw_shown = shown_for(&raw);
        let (listed, listed_shown) =
            arrange_listed(raw.clone(), &[], rail::DiskOrder::Letter, true, shown_for);

        // The list groups members under the shown volume:D: (owner before
        // volume:E: after Letter arrange), while volume:E: is hidden.
        assert_eq!(
            ids(&listed),
            [
                "cpu",
                "volume:D:",
                "disk:4",
                "disk:5",
                "volume:E:",
                "memory"
            ]
        );

        // Drag CPU past the group: nested members move with their block.
        let order: Vec<String> = [
            "volume:D:",
            "disk:4",
            "disk:5",
            "memory",
            "cpu",
            "volume:E:",
        ]
        .map(str::to_owned)
        .to_vec();

        // Checking owners on the un-arranged slice picked the hidden
        // volume:E: as owner (no shown owner -> members treated standalone),
        // which wrongly flips diskOrder to Custom.
        assert!(!drag_keeps_disk_order(
            &raw,
            &raw_shown,
            &order,
            rail::DiskOrder::Letter,
            true,
        ));
        // Using the same listed rows as the view excludes nested members and
        // leaves the letter order of the remaining disks (D: then E:) intact.
        assert!(drag_keeps_disk_order(
            &listed,
            &listed_shown,
            &order,
            rail::DiskOrder::Letter,
            true,
        ));
    }

    fn disk_stats(index: u32, volumes: &[&str]) -> argus_core::hardware::DiskStats {
        let info: argus_core::hardware::DiskInfo =
            serde_json::from_value(serde_json::json!({ "index": index, "volumes": volumes }))
                .expect("disk info from fixture json");
        argus_core::hardware::DiskStats {
            info: std::sync::Arc::new(info),
            ..Default::default()
        }
    }

    #[test]
    fn pending_volume_labels_pair_lowest_disk_and_dedup() {
        let mut cache = VolumeLabels::default();
        let now = Instant::now();
        let mut snapshot = argus_core::Snapshot::default();
        snapshot.hardware.disks = vec![disk_stats(7, &["G:"]), disk_stats(1, &["E:", "G:"])];
        assert_eq!(
            pending_volume_label_reads(&mut cache, &snapshot, now),
            vec![("E:".to_owned(), 1), ("G:".to_owned(), 1)]
        );
        assert!(pending_volume_label_reads(&mut cache, &snapshot, now).is_empty());

        cache.pending.clear();
        cache
            .labels
            .insert("E:".to_owned(), ("Label E".to_owned(), now));
        assert_eq!(
            pending_volume_label_reads(&mut cache, &snapshot, now),
            vec![("G:".to_owned(), 1)]
        );
    }

    #[test]
    fn a_slow_volume_read_never_blocks_the_ui_and_refreshes_its_label() {
        use gpui_test::{AppContext as _, BackgroundExecutor, TestAppContext, ThreadedDispatcher};
        use std::sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
            mpsc,
        };
        use std::time::Duration;

        const LETTER: &str = "Z:";
        const LABEL: &str = "SlowVolumeLabel";
        {
            let mut cache = volume_labels()
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            cache.labels.remove(LETTER);
            cache.pending.remove(LETTER);
        }

        let mut snapshot = argus_core::Snapshot::default();
        snapshot.hardware.disks = vec![disk_stats(4, &[LETTER])];

        // Real multithreaded worker-pool executor (mirrors the production
        // platform background dispatcher), unlike the single-threaded
        // TestDispatcher that would block the test thread on a stalled read.
        let threaded = Arc::new(ThreadedDispatcher::new());
        let background_executor = BackgroundExecutor::new(threaded);

        let main_tid = std::thread::current().id();
        let (gate_tx, gate_rx) = mpsc::channel::<()>();
        let gate_rx = Arc::new(std::sync::Mutex::new(gate_rx));
        let (started_tx, started_rx) = mpsc::channel::<std::thread::ThreadId>();
        let read_finished = Arc::new(AtomicUsize::new(0));
        let calls = Arc::new(AtomicUsize::new(0));
        let (reader_finished, reader_calls) = (read_finished.clone(), calls.clone());

        let reader = move |letter: &str| {
            assert_eq!(letter, LETTER);
            reader_calls.fetch_add(1, Ordering::SeqCst);
            let _ = started_tx.send(std::thread::current().id());
            // Simulated stalled/disconnected volume: blocks until released.
            let _ = gate_rx
                .lock()
                .unwrap()
                .recv_timeout(Duration::from_secs(10));
            reader_finished.fetch_add(1, Ordering::SeqCst);
            LABEL.to_owned()
        };

        let notified = Arc::new(AtomicUsize::new(0));
        let label_at_notify = Arc::new(std::sync::Mutex::new(String::new()));
        let (notified_in, label_in) = (notified.clone(), label_at_notify.clone());
        struct Host {
            ui_actions: u32,
        }
        let mut cx = TestAppContext::single();
        // Runs the production scheduling function itself: pending marking,
        // executor.spawn with disk_reads markers, and queue_volume_label_result
        // (task.await -> this.update -> cache write -> cx.notify()).
        let host = cx.new(|cx| {
            schedule_volume_label_reads(&background_executor, cx, &snapshot, reader);
            cx.observe_self(move |_host, _cx| {
                notified_in.fetch_add(1, Ordering::SeqCst);
                *label_in.lock().unwrap() = volume_label(LETTER);
            })
            .detach();
            Host { ui_actions: 0 }
        });

        let read_tid = started_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("slow volume read started on background executor");
        assert_ne!(
            read_tid, main_tid,
            "volume label read must run off the UI thread"
        );

        // While the slow read is still blocked, drive the UI loop on the main
        // thread: entity updates and foreground runnables must all finish
        // immediately without waiting for the volume.
        let started_pumping = Instant::now();
        for _ in 0..100 {
            cx.update_entity(&host, |h, _| h.ui_actions += 1);
            while cx.dispatcher.tick(false) {}
            cx.update(|_| ());
            assert_eq!(
                volume_label(LETTER),
                "",
                "label must stay uncached while the slow read is still blocked"
            );
        }
        let pump_elapsed = started_pumping.elapsed();
        assert_eq!(
            read_finished.load(Ordering::SeqCst),
            0,
            "slow read was still in flight during the UI pump"
        );
        assert_eq!(cx.read_entity(&host, |h, _| h.ui_actions), 100);
        assert!(
            pump_elapsed < Duration::from_secs(2),
            "UI loop must not wait for the stalled volume: took {pump_elapsed:?}"
        );

        // Calling the production scheduler again for another frame while the
        // first read is still pending must dedup and queue nothing new.
        let dedup_calls = Arc::new(AtomicUsize::new(0));
        let dedup_in = dedup_calls.clone();
        let _host2 = cx.new(|cx| {
            schedule_volume_label_reads(&background_executor, cx, &snapshot, move |_| {
                dedup_in.fetch_add(1, Ordering::SeqCst);
                String::new()
            });
            Host { ui_actions: 0 }
        });
        std::thread::sleep(Duration::from_millis(30));
        assert_eq!(
            dedup_calls.load(Ordering::SeqCst),
            0,
            "in-flight volume deduped"
        );
        assert_eq!(calls.load(Ordering::SeqCst), 1);

        // Release the volume: production write-back stores the label and
        // notifies the entity; on that notification the label is readable.
        gate_tx.send(()).ok();
        let deadline = Instant::now() + Duration::from_secs(5);
        while volume_label(LETTER) != LABEL {
            cx.update(|_| ());
            while cx.dispatcher.tick(false) {}
            cx.update(|_| ());
            assert!(
                Instant::now() < deadline,
                "volume label was not refreshed after the slow read finished"
            );
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(
            notified.load(Ordering::SeqCst) >= 1,
            "cx.notify() must reach view observers to trigger a redraw"
        );
        assert_eq!(
            label_at_notify.lock().unwrap().as_str(),
            LABEL,
            "label must already be readable when the view is notified"
        );
        {
            let mut cache = volume_labels()
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            assert!(!cache.pending.contains(LETTER));
            cache.labels.remove(LETTER);
        }
    }

    #[test]
    fn completed_volume_label_publishes_while_another_volume_stalls() {
        use gpui_test::{AppContext as _, BackgroundExecutor, TestAppContext, ThreadedDispatcher};
        use std::sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
            mpsc,
        };
        use std::time::Duration;

        // Distinct letters from other tests: volume_labels() is a process-wide
        // cache and parallel tests must not share a drive letter's pending flag.
        // Sorted by disk index: slow U: (disk 1) is queued BEFORE fast V: (disk 4),
        // so a batched collect() could never publish V: until U: unblocked.
        let (slow_letter, fast_letter) = ("U:", "V:");
        let mut snapshot = argus_core::Snapshot::default();
        snapshot.hardware.disks =
            vec![disk_stats(1, &[slow_letter]), disk_stats(4, &[fast_letter])];
        {
            let mut cache = volume_labels()
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            for letter in [slow_letter, fast_letter] {
                cache.labels.remove(letter);
                cache.pending.remove(letter);
            }
        }

        let background_executor = BackgroundExecutor::new(Arc::new(ThreadedDispatcher::new()));
        let (slow_gate_tx, slow_gate_rx) = mpsc::channel::<()>();
        let slow_gate_rx = Arc::new(std::sync::Mutex::new(slow_gate_rx));
        let (slow_started_tx, slow_started_rx) = mpsc::channel::<()>();
        let slow_finished = Arc::new(AtomicUsize::new(0));
        let slow_finished_in = slow_finished.clone();

        let reader = move |letter: &str| {
            if letter == slow_letter {
                let _ = slow_started_tx.send(());
                let _ = slow_gate_rx
                    .lock()
                    .unwrap()
                    .recv_timeout(Duration::from_secs(10));
                slow_finished_in.fetch_add(1, Ordering::SeqCst);
                "SlowU".to_owned()
            } else {
                "FastV".to_owned()
            }
        };

        let notified = Arc::new(AtomicUsize::new(0));
        let notified_in = notified.clone();
        struct Host;
        let mut cx = TestAppContext::single();
        let _host = cx.new(|cx| {
            schedule_volume_label_reads(&background_executor, cx, &snapshot, reader);
            cx.observe_self(move |_host, _cx| {
                notified_in.fetch_add(1, Ordering::SeqCst);
            })
            .detach();
            Host
        });

        slow_started_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("stalled volume read started");
        let deadline = Instant::now() + Duration::from_secs(5);
        while volume_label(fast_letter) != "FastV" {
            cx.update(|_| ());
            while cx.dispatcher.tick(false) {}
            cx.update(|_| ());
            assert!(
                Instant::now() < deadline,
                "fast volume label must publish without waiting for the stalled volume"
            );
            std::thread::sleep(Duration::from_millis(2));
        }

        // The stalled volume is still blocked, yet V: is cached, cleared from
        // pending, and its notification already reached observers.
        assert_eq!(slow_finished.load(Ordering::SeqCst), 0);
        assert_eq!(volume_label(slow_letter), "");
        assert!(notified.load(Ordering::SeqCst) >= 1);
        {
            let cache = volume_labels()
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            assert!(cache.pending.contains(slow_letter));
            assert!(!cache.pending.contains(fast_letter));
        }

        // Release the stalled volume and confirm it lands and clears pending too.
        slow_gate_tx.send(()).ok();
        let deadline = Instant::now() + Duration::from_secs(5);
        while volume_label(slow_letter) != "SlowU" {
            cx.update(|_| ());
            while cx.dispatcher.tick(false) {}
            cx.update(|_| ());
            assert!(
                Instant::now() < deadline,
                "slow volume label arrived after release"
            );
            std::thread::sleep(Duration::from_millis(2));
        }
        {
            let mut cache = volume_labels()
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            assert!(!cache.pending.contains(slow_letter));
            cache.labels.remove(slow_letter);
            cache.labels.remove(fast_letter);
        }
    }

    #[test]
    fn shortcut_target_passes_physical_disk_ids_to_action_handler() {
        let mut vol_c = row("volume:C:", "disk", 0, false, "");
        vol_c.disk = Some((67, Some("C:".to_owned())));
        vol_c.disk_id = Some("disk:0".to_owned());
        let mut vol_g = row("volume:G:", "disk", 8, false, "");
        vol_g.disk = Some((71, Some("G:".to_owned())));
        vol_g.disk_id = Some("disk:1".to_owned());
        // Letter mode: physical disk ids are not row ids.
        let devices = vec![
            row("cpu", "cpu", 0, false, ""),
            vol_c,
            vol_g,
            row("nic:1", "network", 0, false, ""),
        ];
        let shown = vec![true, true, true, true];
        let hidden = HashSet::new();

        // 1) Unlettered non-pool physical disk: must NOT fall back to someone
        // else's volume:C:; pass disk:30 so the handler switches to physical.
        assert_eq!(
            shortcut_target(
                &devices,
                &shown,
                &hidden,
                &[],
                true,
                "disk",
                "disk:30".to_owned(),
            ),
            "disk:30"
        );

        // 2) Secondary backing disk of a shared spanned volume G:: must pass
        // disk:7 (not volume:G:) so the handler records volume_origin = disk:7.
        assert_eq!(
            shortcut_target(
                &devices,
                &shown,
                &hidden,
                &["G:".to_owned()],
                true,
                "disk",
                "disk:7".to_owned(),
            ),
            "disk:7"
        );

        // 3) Nonexistent physical disk keeps the existing shown-candidate fallback.
        assert_eq!(
            shortcut_target(
                &devices,
                &shown,
                &hidden,
                &[],
                false,
                "disk",
                "disk:99".to_owned(),
            ),
            "volume:C:"
        );

        // 4) Non-disk kinds keep the shown-candidate fallback unchanged.
        assert_eq!(
            shortcut_target(
                &devices,
                &shown,
                &hidden,
                &[],
                false,
                "network",
                "nic:9".to_owned(),
            ),
            "nic:1"
        );
        assert_eq!(
            shortcut_target(
                &devices,
                &shown,
                &hidden,
                &[],
                false,
                "network",
                "nic:1".to_owned(),
            ),
            "nic:1"
        );
    }
}
