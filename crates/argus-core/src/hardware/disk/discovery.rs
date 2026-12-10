//! Present disk interfaces complement drive letters and legacy device names.
//!
//! Enumeration (`enumerate_interfaces`, `dos_physical_drives`) reads only the
//! PnP tree and the kernel DOS device namespace without opening any storage
//! device, so a stalled drive cannot block discovery of healthy disks.
#[cfg(test)]
use super::DeviceHandle;
use super::{ioctl, native_code};
use crate::util::{AlignedBuf, from_wide, wide};
#[cfg(test)]
use std::collections::HashMap;
use std::collections::HashSet;
use std::ffi::c_void;
use std::mem::{offset_of, size_of};
use std::sync::atomic::{AtomicBool, Ordering};
use windows::Win32::Devices::DeviceAndDriverInstallation::{
    CM_NOTIFY_ACTION, CM_NOTIFY_ACTION_DEVICEINTERFACEARRIVAL,
    CM_NOTIFY_ACTION_DEVICEINTERFACEREMOVAL, CM_NOTIFY_EVENT_DATA, CM_NOTIFY_FILTER,
    CM_NOTIFY_FILTER_TYPE_DEVICEINTERFACE, CM_Register_Notification, CM_Unregister_Notification,
    CR_SUCCESS, DIGCF_DEVICEINTERFACE, DIGCF_PRESENT, HCMNOTIFICATION, HDEVINFO,
    SP_DEVICE_INTERFACE_DATA, SP_DEVICE_INTERFACE_DETAIL_DATA_W, SP_DEVINFO_DATA,
    SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInterfaces, SetupDiGetClassDevsW,
    SetupDiGetDeviceInterfaceDetailW,
};
use windows::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, GetLastError, HANDLE};
use windows::Win32::Storage::FileSystem::QueryDosDeviceW;
use windows::Win32::System::Ioctl::{GUID_DEVINTERFACE_DISK, IOCTL_STORAGE_GET_DEVICE_NUMBER};
use windows::core::PCWSTR;

/// A present disk interface from the PnP tree, before any device I/O.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct InterfaceEntry {
    /// Case-folded `path` used to match interfaces across scans.
    pub(super) key: String,
    pub(super) path: String,
    /// Service name of the driver that serves the disk (see `controller`).
    pub(super) controller: Option<String>,
}

/// A present disk interface, by its physical drive number.
#[cfg(test)]
pub(super) struct Found {
    pub(super) handle: DeviceHandle,
    /// Service name of the driver that serves the disk (see `controller`).
    pub(super) controller: Option<String>,
}

struct Devices(HDEVINFO);
impl Drop for Devices {
    fn drop(&mut self) {
        unsafe {
            let _ = SetupDiDestroyDeviceInfoList(self.0);
        }
    }
}

fn warn(stage: &'static str, ordinal: u32, code: u32) {
    crate::diagnostics::warn(
        stage,
        format!("interface={ordinal}; {}", crate::diagnostics::code(code)),
    );
}

/// Lists present disk interfaces from PnP without opening any storage handle.
/// Returns `None` when `SetupDiGetClassDevsW` itself fails so callers keep
/// their existing inventory instead of dropping every disk.
pub(super) fn enumerate_interfaces() -> Option<Vec<InterfaceEntry>> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let set = unsafe {
        SetupDiGetClassDevsW(
            Some(&GUID_DEVINTERFACE_DISK),
            None,
            None,
            DIGCF_PRESENT | DIGCF_DEVICEINTERFACE,
        )
    };
    let set = match set {
        Ok(set) => Devices(set),
        Err(error) => {
            warn("disk.enumeration", 0, native_code(error));
            return None;
        }
    };
    for ordinal in 0..4096 {
        let mut interface = SP_DEVICE_INTERFACE_DATA {
            cbSize: size_of::<SP_DEVICE_INTERFACE_DATA>() as u32,
            ..Default::default()
        };
        if let Err(error) = unsafe {
            SetupDiEnumDeviceInterfaces(
                set.0,
                None,
                &GUID_DEVINTERFACE_DISK,
                ordinal,
                &mut interface,
            )
        } {
            let code = native_code(error);
            if code != 259 {
                warn("disk.enumeration", ordinal, code);
            }
            break;
        }
        let mut needed = 0;
        unsafe {
            let _ = SetupDiGetDeviceInterfaceDetailW(
                set.0,
                &interface,
                None,
                0,
                Some(&mut needed),
                None,
            );
        }
        if !(size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32..=64 * 1024).contains(&needed) {
            warn("disk.interface.size", ordinal, 13);
            continue;
        }
        let mut data = AlignedBuf::with_capacity(needed as usize);
        let detail = data
            .as_mut_ptr()
            .cast::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>();
        unsafe {
            (*detail).cbSize = size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
        }
        let mut device = SP_DEVINFO_DATA {
            cbSize: size_of::<SP_DEVINFO_DATA>() as u32,
            ..Default::default()
        };
        if let Err(error) = unsafe {
            SetupDiGetDeviceInterfaceDetailW(
                set.0,
                &interface,
                Some(detail),
                needed,
                None,
                Some(&mut device),
            )
        } {
            warn("disk.interface.detail", ordinal, native_code(error));
            continue;
        }
        let offset = offset_of!(SP_DEVICE_INTERFACE_DETAIL_DATA_W, DevicePath);
        let raw_path = unsafe {
            std::slice::from_raw_parts(
                data.as_ptr().add(offset).cast::<u16>(),
                (needed as usize - offset) / 2,
            )
        };
        if !raw_path.contains(&0) {
            warn("disk.interface.path", ordinal, 13);
            continue;
        }
        let path = from_wide(raw_path);
        let key = path.to_ascii_lowercase();
        if !seen.insert(key.clone()) {
            continue;
        }
        out.push(InterfaceEntry {
            key,
            path,
            controller: super::controller::of_disk(device.DevInst),
        });
    }
    Some(out)
}

/// Resolves a disk's physical drive number (`FILE_DEVICE_DISK`).
pub(super) fn device_number(handle: HANDLE) -> Result<u32, u32> {
    let mut number = AlignedBuf::with_capacity(12);
    let returned = ioctl(handle, IOCTL_STORAGE_GET_DEVICE_NUMBER, None, &mut number)?;
    if returned != 12 {
        return Err(13);
    }
    let raw = unsafe { std::slice::from_raw_parts(number.as_ptr(), 12) };
    let kind = u32::from_le_bytes(raw[0..4].try_into().unwrap());
    let index = u32::from_le_bytes(raw[4..8].try_into().unwrap());
    if kind == 7 && index <= 4095 {
        Ok(index)
    } else {
        Err(13)
    }
}

/// Reads a Win32 DOS device symlink target (e.g. `C:` or `PhysicalDrive0`)
/// from the kernel object manager without touching any storage driver.
pub(super) fn query_dos_device(name: &str) -> Option<String> {
    let name_w = wide(name);
    let mut stack = [0u16; 512];
    let len = unsafe { QueryDosDeviceW(PCWSTR(name_w.as_ptr()), Some(&mut stack)) } as usize;
    if len > 0 {
        let end = stack[..len].iter().position(|&c| c == 0).unwrap_or(len);
        return (end > 0).then(|| String::from_utf16_lossy(&stack[..end]));
    }
    if unsafe { GetLastError() } != ERROR_INSUFFICIENT_BUFFER {
        return None;
    }
    let mut heap = vec![0u16; 4096];
    let len = unsafe { QueryDosDeviceW(PCWSTR(name_w.as_ptr()), Some(&mut heap)) } as usize;
    if len == 0 {
        return None;
    }
    let end = heap[..len].iter().position(|&c| c == 0).unwrap_or(len);
    (end > 0).then(|| String::from_utf16_lossy(&heap[..end]))
}

/// Existing `PhysicalDrive0..31` symlinks in `\GLOBAL??`, without opening any disk.
pub(super) fn dos_physical_drives() -> Vec<(u32, String)> {
    (0..super::LEGACY_PROBE_DISKS)
        .filter_map(|index| {
            let target = query_dos_device(&format!("PhysicalDrive{index}"))?;
            Some((index, target))
        })
        .collect()
}

/// Watches `GUID_DEVINTERFACE_DISK` arrival and removal notifications so
/// hotplug triggers immediate reconciliation without periodic full probes.
pub(super) struct InterfaceWatcher {
    dirty: Option<Box<AtomicBool>>,
    notification: Option<HCMNOTIFICATION>,
}

// The PnP callback touches only the boxed AtomicBool, and Drop unregisters
// before freeing it (leaking it if unregister unexpectedly fails).
unsafe impl Send for InterfaceWatcher {}

impl InterfaceWatcher {
    pub(super) fn new() -> Self {
        let dirty = Box::new(AtomicBool::new(false));
        let mut filter = CM_NOTIFY_FILTER {
            cbSize: size_of::<CM_NOTIFY_FILTER>() as u32,
            FilterType: CM_NOTIFY_FILTER_TYPE_DEVICEINTERFACE,
            ..Default::default()
        };
        filter.u.DeviceInterface.ClassGuid = GUID_DEVINTERFACE_DISK;
        let mut notification = HCMNOTIFICATION::default();
        let result = unsafe {
            CM_Register_Notification(
                &filter,
                Some((&*dirty as *const AtomicBool).cast()),
                Some(interface_notified),
                &mut notification,
            )
        };
        if result != CR_SUCCESS {
            crate::diagnostics::warn(
                "disk.interface.watch",
                format!("config_ret=0x{:08X}", result.0),
            );
            return Self {
                dirty: None,
                notification: None,
            };
        }
        Self {
            dirty: Some(dirty),
            notification: Some(notification),
        }
    }

    pub(super) fn take_changed(&self) -> bool {
        self.dirty
            .as_deref()
            .is_some_and(|flag| flag.swap(false, Ordering::AcqRel))
    }

    #[cfg(test)]
    pub(super) fn fixture() -> Self {
        Self {
            dirty: Some(Box::new(AtomicBool::new(false))),
            notification: None,
        }
    }

    #[cfg(test)]
    pub(super) fn signal(&self) {
        if let Some(flag) = self.dirty.as_deref() {
            flag.store(true, Ordering::Release);
        }
    }
}

impl Drop for InterfaceWatcher {
    fn drop(&mut self) {
        if let Some(notification) = self.notification.take() {
            let result = unsafe { CM_Unregister_Notification(notification) };
            if result != CR_SUCCESS {
                crate::diagnostics::warn(
                    "disk.interface.unwatch",
                    format!("config_ret=0x{:08X}", result.0),
                );
                if let Some(dirty) = self.dirty.take() {
                    Box::leak(dirty);
                }
            }
        }
    }
}

unsafe extern "system" fn interface_notified(
    _: HCMNOTIFICATION,
    context: *const c_void,
    action: CM_NOTIFY_ACTION,
    _: *const CM_NOTIFY_EVENT_DATA,
    _: u32,
) -> u32 {
    if matches!(
        action,
        CM_NOTIFY_ACTION_DEVICEINTERFACEARRIVAL | CM_NOTIFY_ACTION_DEVICEINTERFACEREMOVAL
    ) && let Some(flag) = unsafe { context.cast::<AtomicBool>().as_ref() }
    {
        flag.store(true, Ordering::Release);
    }
    0
}

#[cfg(test)]
pub(super) fn disks() -> HashMap<u32, Found> {
    let mut out = HashMap::new();
    for (ordinal, entry) in enumerate_interfaces()
        .unwrap_or_default()
        .into_iter()
        .enumerate()
    {
        let ordinal = ordinal as u32;
        let handle = match DeviceHandle::open(&entry.path) {
            Ok(handle) => handle,
            Err(code) => {
                warn("disk.interface.open", ordinal, code);
                continue;
            }
        };
        match handle.read(|raw, _| device_number(raw)) {
            Ok(index) => {
                out.entry(index).or_insert_with(|| Found {
                    handle,
                    controller: entry.controller,
                });
            }
            Err(code) => warn("disk.interface.number", ordinal, code),
        }
    }
    out
}
