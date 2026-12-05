//! Physical disks: identity via storage IOCTLs, activity via IOCTL_DISK_PERFORMANCE.
//! Device presence is independent of performance counter support.
#[cfg(windows)]
mod access;
#[cfg(windows)]
pub(super) mod controller;
#[cfg(windows)]
mod discovery;
#[cfg(all(test, windows))]
mod tests;
#[cfg(windows)]
mod volumes;

use std::sync::Arc;
#[cfg(windows)]
use std::{
    collections::{BTreeSet, HashMap},
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};
#[cfg(windows)]
use windows::Win32::Foundation::HANDLE;
#[cfg(windows)]
use windows::Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives};
#[cfg(windows)]
use windows::Win32::System::IO::DeviceIoControl;
#[cfg(windows)]
use windows::Win32::System::Ioctl::{
    DEVICE_SEEK_PENALTY_DESCRIPTOR, DISK_EXTENT, DISK_GEOMETRY_EX, DISK_PERFORMANCE,
    IOCTL_DISK_GET_DRIVE_GEOMETRY_EX, IOCTL_DISK_PERFORMANCE, IOCTL_STORAGE_QUERY_PROPERTY,
    PropertyStandardQuery, STORAGE_DEVICE_DESCRIPTOR, STORAGE_PROPERTY_QUERY,
    STORAGE_TEMPERATURE_DATA_DESCRIPTOR, StorageDeviceProperty, StorageDeviceSeekPenaltyProperty,
    StorageDeviceTemperatureProperty, VOLUME_DISK_EXTENTS,
};
#[cfg(windows)]
use windows::Win32::System::Power::GetDevicePowerState;
#[cfg(windows)]
use windows::core::PCWSTR;

#[cfg(windows)]
use crate::util::{AlignedBuf, wide};
#[cfg(windows)]
use access::DeviceHandle;

#[cfg(windows)]
const IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS: u32 = 0x0056_0000;

#[cfg(windows)]
pub(super) fn bus_name(code: u32) -> &'static str {
    match code {
        1 => "scsi",
        3 => "ata",
        7 => "usb",
        8 => "raid",
        10 => "sas",
        11 => "sata",
        12 => "sd",
        13 => "mmc",
        14 | 15 => "virtual",
        16 => "spaces",
        17 => "nvme",
        _ => "other",
    }
}
/// Whether a disk is asked for its temperature: by its bus, and by the driver
/// that serves it (`controller`, a service name from the PnP tree).
///
/// Storport hands `StorageDeviceTemperatureProperty` to the adapter's miniport
/// driver, and nothing in user mode can cancel a request the miniport never
/// completes. Microsoft's NVMe and AHCI miniports answer or decline at once.
/// Vendor miniports (Intel RST and VMD, vendor RAID) serve every disk behind
/// them, the system disk included: an Intel RST release has been seen to leave
/// the request for an NVMe drive pending forever, which stalls the controller
/// and with it Windows until the PC is powered off. The bus type does not tell
/// such a disk apart: Intel RST VMD presents the NVMe drives it passes through
/// as NVMe. A disk on another bus, behind another driver, or behind one PnP
/// does not name therefore reports no temperature rather than risk that.
#[cfg(windows)]
pub(super) fn temperature_query_allowed(bus: &str, controller: Option<&str>) -> bool {
    matches!(bus, "nvme" | "sata" | "ata") && controller::answers_temperature(controller)
}
#[cfg(windows)]
const DRIVE_REMOVABLE: u32 = 2;
#[cfg(windows)]
const DRIVE_FIXED: u32 = 3;
#[cfg(windows)]
const RESCAN_EVERY: Duration = Duration::from_secs(15);
/// The drive reads its sensor for every query; temperature moves slowly anyway.
#[cfg(windows)]
const TEMPERATURE_EVERY: Duration = Duration::from_secs(5);
#[cfg(windows)]
const LEGACY_PROBE_DISKS: u32 = 32;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiskInfo {
    pub index: u32,
    #[serde(skip)]
    pub(crate) history_id: String,
    /// Empty when the drive does not report one.
    pub model: String,
    pub size: u64,
    /// `nvme` | `sata` | `usb` | `sd` | `other`
    pub bus: &'static str,
    /// False for spinning disks; None when the drive does not say.
    pub ssd: Option<bool>,
    pub removable: bool,
    /// Drive letters on this disk, e.g. `["C:", "D:"]`.
    pub volumes: Vec<String>,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct DiskInfoWire {
    index: u32,
    model: String,
    size: u64,
    bus: String,
    ssd: Option<bool>,
    removable: bool,
    volumes: Vec<String>,
}

impl<'de> serde::Deserialize<'de> for DiskInfo {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let w = <DiskInfoWire as serde::Deserialize>::deserialize(deserializer)?;
        Ok(Self {
            index: w.index,
            history_id: String::new(),
            model: w.model,
            size: w.size,
            bus: if w.bus.is_empty() {
                ""
            } else {
                crate::serde_intern::intern(&w.bus, crate::serde_intern::DISK_BUSES)
            },
            ssd: w.ssd,
            removable: w.removable,
            volumes: w.volumes,
        })
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct DiskStats {
    pub info: Arc<DiskInfo>,
    /// Percent of time the disk was busy, 0–100; unknown without a valid interval.
    pub active: Option<f32>,
    /// Bytes per second; unavailable counters remain unknown.
    #[serde(deserialize_with = "crate::serde_intern::flex_opt_u64")]
    pub read: Option<u64>,
    #[serde(deserialize_with = "crate::serde_intern::flex_opt_u64")]
    pub write: Option<u64>,
    /// Average time per transfer, ms.
    pub response_ms: Option<f32>,
    /// °C, for drives that report it (most NVMe and SATA SSDs).
    pub temperature: Option<f32>,
    /// The drive's own warning threshold, °C.
    pub temperature_warning: Option<f32>,
    /// Mounted-volume coverage when physical-device counters are unavailable.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub performance_volumes: Option<Vec<String>>,
}

#[cfg(windows)]
struct Disk {
    handle: Option<DeviceHandle>,
    generation: u64,
    info: Arc<DiskInfo>,
    /// Service name of the driver that serves the disk, when PnP names it.
    controller: Option<String>,
    prev: Option<DISK_PERFORMANCE>,
    fallback: volumes::Counters,
    fallback_reported: bool,
    /// Last reading as (°C, warning °C); None once the drive declines.
    temperature: Option<(f32, Option<f32>)>,
    temperature_at: Option<Instant>,
    temperature_supported: bool,
    /// Read and write counts at the last temperature query; None before one.
    temperature_transfers: Option<(u32, u32)>,
}

#[cfg(windows)]
impl Disk {
    fn new(handle: Option<DeviceHandle>, info: DiskInfo, controller: Option<String>) -> Self {
        Self {
            handle,
            generation: 0,
            temperature_supported: temperature_query_allowed(info.bus, controller.as_deref()),
            info: Arc::new(info),
            controller,
            prev: None,
            fallback: volumes::Counters::default(),
            fallback_reported: false,
            temperature: None,
            temperature_at: None,
            temperature_transfers: None,
        }
    }

    fn temperature_allowed(&self) -> bool {
        temperature_query_allowed(self.info.bus, self.controller.as_deref())
    }

    /// Lets a drive that declined the temperature query be asked again, only
    /// where the query is sent at all.
    fn arm_temperature(&mut self) {
        self.temperature_supported = self.temperature_allowed();
        if !self.temperature_supported {
            self.temperature = None;
        }
    }

    fn sample_with(
        &mut self,
        read: impl FnOnce(HANDLE) -> Result<DISK_PERFORMANCE, u32>,
    ) -> Option<DISK_PERFORMANCE> {
        self.sample_with_queries(read, temperature)
    }

    fn sample_with_queries(
        &mut self,
        read: impl FnOnce(HANDLE) -> Result<DISK_PERFORMANCE, u32>,
        temperature: impl FnOnce(HANDLE) -> Option<(f32, Option<f32>)>,
    ) -> Option<DISK_PERFORMANCE> {
        self.sample_with_power(read, temperature, working)
    }

    /// The temperature query is the only request here that reaches the
    /// miniport driver and the drive itself. Like any command sent to a drive,
    /// it starts one that has powered down and counts as activity towards the
    /// idle time after which Windows turns a hard disk off. A drive that is
    /// not in its working state is therefore not asked, and a hard disk is
    /// asked only after transfers that others caused: an idle one keeps its
    /// last reading and can spin down.
    fn sample_with_power(
        &mut self,
        read: impl FnOnce(HANDLE) -> Result<DISK_PERFORMANCE, u32>,
        temperature: impl FnOnce(HANDLE) -> Option<(f32, Option<f32>)>,
        working: impl FnOnce(HANDLE) -> bool,
    ) -> Option<DISK_PERFORMANCE> {
        let handle = self.handle.as_ref()?;
        let result = handle.read(|raw, generation| {
            if self.generation != generation {
                self.generation = generation;
                self.prev = None;
                self.fallback.clear();
                self.temperature_at = None;
                self.temperature_transfers = None;
                // Field by field: the closure must not borrow all of `self`.
                self.temperature_supported =
                    temperature_query_allowed(self.info.bus, self.controller.as_deref());
            }
            // The counters come from the partition manager, not the drive.
            let now = read(raw);
            if self.temperature_supported
                && self
                    .temperature_at
                    .is_none_or(|t| t.elapsed() > TEMPERATURE_EVERY)
            {
                self.temperature_at = Some(Instant::now());
                let transfers = now.as_ref().ok().map(|p| (p.ReadCount, p.WriteCount));
                if !working(raw) {
                    self.temperature = None;
                    // Awake again, it is asked once whatever woke it.
                    self.temperature_transfers = None;
                } else if self.info.ssd != Some(false)
                    || transfers.is_none()
                    || transfers != self.temperature_transfers
                {
                    // Leave a durable record before it when startup is traced.
                    self.temperature = crate::diagnostics::startup_query(
                        "hardware.disk-temperature",
                        u64::from(self.info.index),
                        0,
                        || temperature(raw),
                    );
                    self.temperature_supported = self.temperature.is_some();
                    self.temperature_transfers = transfers;
                }
            }
            now
        });
        match result {
            Ok(now) => Some(now),
            Err(code) => {
                if handle.suspended() || handle.removed() {
                    self.temperature = None;
                    self.temperature_at = None;
                } else {
                    failure("disk.performance", self.info.index, code);
                }
                None
            }
        }
    }
}

#[cfg(windows)]
pub(crate) struct DiskTracker {
    disks: Vec<Disk>,
    scanned_at: Instant,
}

#[cfg(windows)]
impl DiskTracker {
    pub fn new() -> Self {
        let mut t = Self {
            disks: Vec::new(),
            scanned_at: Instant::now(),
        };
        t.rescan();
        t
    }

    fn rescan(&mut self) {
        // A query-remove is a pause, not permission to reopen the same device
        // through a fresh interface or volume handle during enumeration.
        if self
            .disks
            .iter()
            .any(|d| d.handle.as_ref().is_some_and(DeviceHandle::suspended))
        {
            return;
        }
        let volumes = volume_map();
        let mut discovered = discovery::disks();
        let mut old: HashMap<u32, Disk> = self.disks.drain(..).map(|d| (d.info.index, d)).collect();
        let indices: BTreeSet<_> = (0..LEGACY_PROBE_DISKS)
            .chain(discovered.keys().copied())
            .chain(volumes.keys().copied())
            .filter(|index| *index <= 4095)
            .collect();
        for index in indices {
            // The interface names the driver that serves the disk even when
            // its handle is not the one kept.
            let (interface, controller, path) = match discovered.remove(&index) {
                Some(found) => (Some(found.handle), found.controller, found.path),
                None => (None, None, String::new()),
            };
            let opened = DeviceHandle::open(&format!(r"\\.\PhysicalDrive{index}"))
                .or_else(|code| interface.ok_or(code));
            let handle = match opened {
                Ok(handle) => Some(handle),
                Err(code) => {
                    if !matches!(code, 2 | 3 | 21 | 1112) {
                        failure("disk.open", index, code);
                    }
                    if let Some(disk) = old.remove(&index).filter(|_| !matches!(code, 2 | 3)) {
                        self.disks.push(disk);
                        continue;
                    }
                    if !volumes.contains_key(&index) {
                        continue;
                    }
                    None
                }
            };
            let vols = volumes.get(&index).cloned().unwrap_or_default();
            let (mut info, geometry_error) = match &handle {
                Some(handle) => handle
                    .read(|raw, _| Ok(describe(raw, index, vols.clone())))
                    .unwrap_or_else(|_| (unknown_disk(index, vols), None)),
                None => (
                    DiskInfo {
                        index,
                        model: String::new(),
                        history_id: String::new(),
                        size: 0,
                        bus: "other",
                        ssd: None,
                        removable: false,
                        volumes: vols,
                    },
                    None,
                ),
            };
            if !path.is_empty() {
                info.history_id = path;
            }
            if no_media(&info, geometry_error) {
                continue;
            }
            // Refresh handles and metadata on hotplug without resetting a
            // healthy counter stream for a disk whose identity is unchanged.
            if let Some(mut d) = old.remove(&index) {
                let identity_changed = d.info.model != info.model
                    || d.info.size != info.size
                    || d.info.bus != info.bus;
                if identity_changed || d.prev.is_none() || d.handle.is_none() {
                    d.handle = handle;
                    d.generation = 0;
                    d.prev = None;
                    if identity_changed {
                        d.fallback.clear();
                        d.fallback_reported = false;
                    }
                }
                if *d.info != info {
                    d.info = Arc::new(info);
                }
                d.controller = controller;
                d.arm_temperature();
                self.disks.push(d);
                continue;
            }
            let disk = Disk::new(handle, info, controller);
            if disk.handle.is_some() {
                // Names the storage driver in a report, and answers "why is
                // there no temperature" for an internal drive.
                log::info!(target: "argus::disk", "disk: {}; bus={}; storage driver={}; temperature query: {}", disk.info.index, disk.info.bus, controller::label(disk.controller.as_deref()), if disk.temperature_supported { "yes" } else { "no" });
            }
            self.disks.push(disk);
        }
        self.scanned_at = Instant::now();
    }

    pub fn sample(&mut self) -> Vec<DiskStats> {
        let count = self.disks.len();
        self.disks
            .retain(|d| !d.handle.as_ref().is_some_and(DeviceHandle::removed));
        if self.disks.len() != count {
            // Finish removal before the next regular inventory scan. Dropping
            // the notifications here is outside the PnP callback.
            self.scanned_at = Instant::now();
        }
        if self.scanned_at.elapsed() > RESCAN_EVERY {
            self.rescan();
        }
        self.collect_with_fallback(performance, volumes::read)
    }

    fn collect_with_fallback(
        &mut self,
        mut primary: impl FnMut(HANDLE) -> Result<DISK_PERFORMANCE, u32>,
        mut volume: impl FnMut(u32, &str) -> Result<volumes::Reading, u32>,
    ) -> Vec<DiskStats> {
        let paths = volumes::exclusive_paths(self.disks.iter().map(|disk| &*disk.info));
        let mut fallback = HashMap::new();
        let mut out = self.collect(|disk| {
            let index = disk.info.index;
            disk.sample_with(|handle| {
                let result = primary(handle);
                if matches!(result, Err(1 | 5 | 13 | 50 | 87))
                    && let Some(paths) = paths.get(&index)
                {
                    // The physical read guard covers every child volume query.
                    // Removal waits until these scoped handles have all closed.
                    fallback.insert(index, volumes::read_set(index, paths, &mut volume));
                }
                result
            })
        });
        for (disk, stats) in self.disks.iter_mut().zip(&mut out) {
            match fallback.remove(&disk.info.index) {
                Some(Ok(readings)) => {
                    let reading = disk.fallback.update(readings);
                    if !disk.fallback_reported {
                        log::info!(target: "argus::disk", "disk performance compatibility path active; disk={}; volume_counters={}", disk.info.index, reading.volumes.is_some());
                        disk.fallback_reported = true;
                    }
                    stats.performance_volumes = reading.volumes;
                    if let Some(rates) = reading.rates {
                        stats.apply(rates);
                    }
                }
                Some(Err(code)) => {
                    disk.fallback.clear();
                    failure("disk.performance.volume", disk.info.index, code);
                }
                None => disk.fallback.clear(),
            }
        }
        out
    }

    fn collect(
        &mut self,
        mut read: impl FnMut(&mut Disk) -> Option<DISK_PERFORMANCE>,
    ) -> Vec<DiskStats> {
        self.disks
            .iter_mut()
            .map(|d| {
                let now = read(d);
                let mut stats = DiskStats {
                    info: d.info.clone(),
                    active: None,
                    read: None,
                    write: None,
                    response_ms: None,
                    temperature: d.temperature.map(|t| t.0),
                    temperature_warning: d.temperature.and_then(|t| t.1),
                    performance_volumes: None,
                };
                if let (Some(prev), Some(now)) = (d.prev, now)
                    && let Some(rates) = rates(&prev, &now)
                {
                    stats.apply(rates);
                }
                // Failure resets the baseline, so recovery never averages across
                // a missing interval or reports an old sample as current activity.
                d.prev = now;
                stats
            })
            .collect()
    }
}

#[cfg(windows)]
#[derive(Clone, Copy)]
struct Rates {
    active: Option<f32>,
    read: u64,
    write: u64,
    io_time: f64,
    transfers: u64,
}

#[cfg(windows)]
impl DiskStats {
    fn apply(&mut self, rates: Rates) {
        self.active = rates.active;
        self.read = Some(rates.read);
        self.write = Some(rates.write);
        self.response_ms = Some(if rates.transfers == 0 {
            0.
        } else {
            (rates.io_time / rates.transfers as f64 / 10_000.) as f32
        });
    }
}

#[cfg(windows)]
fn rates(previous: &DISK_PERFORMANCE, now: &DISK_PERFORMANCE) -> Option<Rates> {
    if !valid_performance(previous)
        || !valid_performance(now)
        || previous.StorageDeviceNumber != now.StorageDeviceNumber
        || previous.StorageManagerName != now.StorageManagerName
        || now.QueryTime <= previous.QueryTime
        || now.BytesRead < previous.BytesRead
        || now.BytesWritten < previous.BytesWritten
        || now.IdleTime < previous.IdleTime
        || now.ReadTime < previous.ReadTime
        || now.WriteTime < previous.WriteTime
    {
        return None;
    }
    let elapsed = (now.QueryTime - previous.QueryTime) as f64;
    let rate = |bytes: i64| {
        let value = bytes as f64 * 1e7 / elapsed;
        (value.is_finite() && value >= 0. && value < u64::MAX as f64).then_some(value as u64)
    };
    Some(Rates {
        active: Some(
            ((1. - (now.IdleTime - previous.IdleTime) as f64 / elapsed) * 100.).clamp(0., 100.)
                as f32,
        ),
        read: rate(now.BytesRead - previous.BytesRead)?,
        write: rate(now.BytesWritten - previous.BytesWritten)?,
        io_time: (now.ReadTime - previous.ReadTime) as f64
            + (now.WriteTime - previous.WriteTime) as f64,
        transfers: u64::from(now.ReadCount.wrapping_sub(previous.ReadCount))
            + u64::from(now.WriteCount.wrapping_sub(previous.WriteCount)),
    })
}

#[cfg(windows)]
fn unknown_disk(index: u32, volumes: Vec<String>) -> DiskInfo {
    DiskInfo {
        index,
        model: String::new(),
        history_id: String::new(),
        size: 0,
        bus: "other",
        ssd: None,
        removable: false,
        volumes,
    }
}

#[cfg(windows)]
fn no_media(info: &DiskInfo, geometry_error: Option<u32>) -> bool {
    info.size == 0
        && info.volumes.is_empty()
        && (geometry_error == Some(1112) || (info.removable && geometry_error == Some(21)))
}

#[cfg(windows)]
fn native_code(error: windows::core::Error) -> u32 {
    let code = error.code().0 as u32;
    if code >> 16 == 0x8007 {
        code & 0xffff
    } else {
        code
    }
}

#[cfg(windows)]
fn failure(stage: &'static str, index: u32, code: u32) {
    crate::diagnostics::warn(
        stage,
        format!("disk={index}; {}", crate::diagnostics::code(code)),
    );
}

#[cfg(windows)]
fn ioctl(
    handle: HANDLE,
    code: u32,
    input: Option<&[u8]>,
    out: &mut AlignedBuf,
) -> Result<u32, u32> {
    let mut returned = 0u32;
    unsafe {
        DeviceIoControl(
            handle,
            code,
            input.map(|i| i.as_ptr().cast()),
            input.map_or(0, |i| i.len() as u32),
            Some(out.as_mut_ptr()),
            out.len() as u32,
            Some(&mut returned),
            None,
        )
    }
    .map_err(native_code)
    .map(|_| returned)
}

#[cfg(windows)]
mod ops {
    use super::*;

    pub(super) fn performance(handle: HANDLE) -> Result<DISK_PERFORMANCE, u32> {
        let mut buf = AlignedBuf::with_capacity(std::mem::size_of::<DISK_PERFORMANCE>());
        let returned = ioctl(handle, IOCTL_DISK_PERFORMANCE, None, &mut buf)?;
        if returned as usize != std::mem::size_of::<DISK_PERFORMANCE>() {
            return Err(13);
        }
        let value = unsafe { std::ptr::read(buf.as_ptr() as *const DISK_PERFORMANCE) };
        if !valid_performance(&value) {
            return Err(13);
        }
        Ok(value)
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub(super) fn valid_performance(value: &DISK_PERFORMANCE) -> bool {
        value.QueryTime > 0
            && value.BytesRead >= 0
            && value.BytesWritten >= 0
            && value.IdleTime >= 0
            && value.ReadTime >= 0
            && value.WriteTime >= 0
    }

    fn query_property(
        handle: HANDLE,
        id: windows::Win32::System::Ioctl::STORAGE_PROPERTY_ID,
    ) -> Result<(AlignedBuf, usize), u32> {
        let query = STORAGE_PROPERTY_QUERY {
            PropertyId: id,
            QueryType: PropertyStandardQuery,
            AdditionalParameters: [0],
        };
        let input = unsafe {
            std::slice::from_raw_parts(
                (&query as *const STORAGE_PROPERTY_QUERY).cast::<u8>(),
                std::mem::size_of::<STORAGE_PROPERTY_QUERY>(),
            )
        };
        let mut buf = AlignedBuf::with_capacity(1024);
        let returned = ioctl(handle, IOCTL_STORAGE_QUERY_PROPERTY, Some(input), &mut buf)? as usize;
        if returned > buf.len() {
            return Err(13);
        }
        Ok((buf, returned))
    }

    /// Whether the drive is in its working state (D0), as the power manager
    /// records it; no request is sent to the drive. An unknown state counts as
    /// working.
    pub(super) fn working(handle: HANDLE) -> bool {
        let mut on = windows::core::BOOL(1);
        !unsafe { GetDevicePowerState(handle, &mut on) }.as_bool() || on.as_bool()
    }

    /// The drive's composite temperature and warning threshold (°C).
    pub(super) fn temperature(handle: HANDLE) -> Option<(f32, Option<f32>)> {
        let (buf, returned) = query_property(handle, StorageDeviceTemperatureProperty).ok()?;
        if returned < std::mem::size_of::<STORAGE_TEMPERATURE_DATA_DESCRIPTOR>() {
            return None;
        }
        // SAFETY: the buffer holds the descriptor the IOCTL wrote (1 KB, aligned).
        let d = unsafe { &*(buf.as_ptr() as *const STORAGE_TEMPERATURE_DATA_DESCRIPTOR) };
        if d.InfoCount == 0 {
            return None;
        }
        let t = d.TemperatureInfo[0].Temperature;
        // Unreported values come back as 0 or wildly out of range.
        (t > 0 && t < 120).then(|| {
            (
                t as f32,
                (d.WarningTemperature > 0).then_some(d.WarningTemperature as f32),
            )
        })
    }

    pub(super) fn describe(
        handle: HANDLE,
        index: u32,
        mut volumes: Vec<String>,
    ) -> (DiskInfo, Option<u32>) {
        volumes.sort();
        let mut info = DiskInfo {
            index,
            model: String::new(),
            history_id: String::new(),
            size: 0,
            bus: "other",
            ssd: None,
            removable: false,
            volumes,
        };

        if let Ok((buf, returned)) = query_property(handle, StorageDeviceProperty)
            .and_then(|(buf, returned)| {
                if returned >= std::mem::offset_of!(STORAGE_DEVICE_DESCRIPTOR, RawDeviceProperties)
                {
                    Ok((buf, returned))
                } else {
                    Err(13)
                }
            })
            .inspect_err(|code| failure("disk.identity", index, *code))
        {
            let desc = unsafe { &*(buf.as_ptr() as *const STORAGE_DEVICE_DESCRIPTOR) };
            let raw = unsafe { std::slice::from_raw_parts(buf.as_ptr(), returned) };
            let string_at = |offset: u32| -> String {
                let o = offset as usize;
                if o == 0 || o >= raw.len() {
                    return String::new();
                }
                let end = raw[o..]
                    .iter()
                    .position(|&b| b == 0)
                    .map_or(raw.len(), |p| o + p);
                String::from_utf8_lossy(&raw[o..end]).trim().to_owned()
            };
            info.history_id = string_at(desc.SerialNumberOffset);
            let vendor = string_at(desc.VendorIdOffset);
            let product = string_at(desc.ProductIdOffset);
            let model = if vendor.is_empty() || product.starts_with(&vendor) {
                product
            } else {
                format!("{vendor} {product}")
            };
            if !model.is_empty() {
                info.model = model;
            }
            info.removable = desc.RemovableMedia != 0;
            info.bus = bus_name(desc.BusType.0 as u32);
        }

        if let Ok((buf, returned)) = query_property(handle, StorageDeviceSeekPenaltyProperty)
            && returned >= std::mem::size_of::<DEVICE_SEEK_PENALTY_DESCRIPTOR>()
        {
            let desc = unsafe { &*(buf.as_ptr() as *const DEVICE_SEEK_PENALTY_DESCRIPTOR) };
            info.ssd = Some(desc.IncursSeekPenalty == 0);
        }
        if info.bus == "nvme" {
            info.ssd = Some(true);
        }

        let mut geo = AlignedBuf::with_capacity(256);
        let geometry =
            ioctl(handle, IOCTL_DISK_GET_DRIVE_GEOMETRY_EX, None, &mut geo).and_then(|returned| {
                if (returned as usize) < std::mem::offset_of!(DISK_GEOMETRY_EX, DiskSize) + 8 {
                    return Err(13);
                }
                Ok(())
            });
        if geometry.is_ok() {
            let g = unsafe { &*(geo.as_ptr() as *const DISK_GEOMETRY_EX) };
            info.size = g.DiskSize.max(0) as u64;
        } else if let Err(code) = geometry
            && !no_media(&info, Some(code))
        {
            failure("disk.geometry", index, code);
        }
        (info, geometry.err())
    }

    /// Maps physical disk number to the drive letters that live on it.
    pub(crate) fn volume_map() -> HashMap<u32, Vec<String>> {
        let mut map: HashMap<u32, Vec<String>> = HashMap::new();
        let mask = unsafe { GetLogicalDrives() };
        for i in 0..26u8 {
            if mask & (1 << i) == 0 {
                continue;
            }
            let letter = format!("{}:", (b'A' + i) as char);
            // Only local disks: probing optical or network drives can block.
            let root = wide(&format!(r"{letter}\"));
            let kind = unsafe { GetDriveTypeW(PCWSTR(root.as_ptr())) };
            if kind != DRIVE_FIXED && kind != DRIVE_REMOVABLE {
                continue;
            }
            let Ok(h) = DeviceHandle::open(&format!(r"\\.\{letter}")) else {
                continue;
            };
            let Ok(indices) = h.read(|raw, _| volume_disks(raw)) else {
                continue;
            };
            for index in indices {
                let list = map.entry(index).or_default();
                if !list.contains(&letter) {
                    list.push(letter.clone());
                }
            }
        }
        map
    }

    pub(super) fn volume_disks(handle: HANDLE) -> Result<Vec<u32>, u32> {
        let mut buf = AlignedBuf::with_capacity(512);
        let returned =
            ioctl(handle, IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS, None, &mut buf)? as usize;
        let offset = std::mem::offset_of!(VOLUME_DISK_EXTENTS, Extents);
        if returned < offset || returned > buf.len() {
            return Err(13);
        }
        let ext = unsafe { &*(buf.as_ptr() as *const VOLUME_DISK_EXTENTS) };
        let count = ext.NumberOfDiskExtents as usize;
        let available = (returned - offset) / std::mem::size_of_val(&ext.Extents[0]);
        if count == 0 || count > available {
            return Err(13);
        }
        let extents = unsafe { std::slice::from_raw_parts(ext.Extents.as_ptr(), count) };
        extent_disks(extents)
    }

    /// The disks holding a volume's extents. Virtual drives that look local
    /// answer the query too: Dokan (Google Drive's drive letter) reports one
    /// extent and fills in nothing else, which reads as an empty extent on disk
    /// 0. Space on a disk has a length, so a volume with an empty extent is on
    /// none of them.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(super) fn extent_disks(extents: &[DISK_EXTENT]) -> Result<Vec<u32>, u32> {
        if extents.iter().any(|extent| extent.ExtentLength <= 0) {
            return Err(13);
        }
        let mut disks: Vec<_> = extents.iter().map(|extent| extent.DiskNumber).collect();
        disks.sort_unstable();
        disks.dedup();
        Ok(disks)
    }
}

#[cfg(all(test, windows))]
use ops::extent_disks;
#[cfg(windows)]
pub(crate) use ops::volume_map;
#[cfg(windows)]
use ops::{describe, performance, temperature, valid_performance, volume_disks, working};
