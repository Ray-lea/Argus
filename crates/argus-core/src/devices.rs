//! Read-only plug-and-play device inventory for the hardware center's device
//! manager: the device tree, per-device status and problem codes, driver
//! metadata and the property list shown on the details tabs.
//!
//! Everything here needs only ordinary user rights. Enabling, disabling,
//! removing, rescanning and driver changes live behind the privileged
//! service and are not part of this module.
use serde::{Deserialize, Serialize};

/// The most devices returned in one tree; a guard against pathological
/// machines, reported as `truncated`.
pub const MAX_DEVICES: usize = 4000;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct DeviceTree {
    pub devices: Vec<DeviceNode>,
    pub generated_at_ms: i64,
    pub truncated: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DeviceState {
    #[default]
    Unknown,
    /// Present and started with no problem code.
    Started,
    /// Present, disabled (problem code 22).
    Disabled,
    /// Present with another problem code.
    Problem,
    /// A non-present (phantom) device from the registry.
    NotPresent,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct DeviceDriver {
    pub version: String,
    pub date: String,
    pub provider: String,
    pub inf: String,
    pub description: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct DeviceNode {
    /// The PnP instance id, e.g. `PCI\VEN_8086&DEV_...`.
    pub id: String,
    /// Friendly name when the device has one, otherwise its description.
    pub name: String,
    pub description: String,
    /// The system class name, e.g. `Display`, `Net`, `USB`.
    pub class_key: String,
    pub class_guid: String,
    pub manufacturer: String,
    pub status: DeviceState,
    /// The configuration manager problem code; zero when there is none.
    pub problem_code: u32,
    pub parent: Option<String>,
    pub present: bool,
    pub driver: Option<DeviceDriver>,
    pub location: String,
    pub service: String,
    pub hardware_ids: Vec<String>,
    pub capabilities: u32,
}

/// One line of the details view's property tabs.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct DeviceProperty {
    pub key: String,
    /// The locale key of the property's label, when it has one.
    pub label_key: Option<String>,
    pub value: String,
}

pub use crate::device_resources::{DeviceResources, ResourceRange};

/// Power capabilities shown on the details view's power tab.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct DevicePower {
    pub can_wake: Option<bool>,
    pub wake_armed: Option<bool>,
}

/// A recent device event for the details view's events tab.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct DeviceEvent {
    pub time: String,
    pub level: String,
    pub source: String,
    /// The Windows event id; zero when the event did not carry one.
    pub event_id: u32,
    pub message: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct DeviceDetails {
    pub id: String,
    pub properties: Vec<DeviceProperty>,
    pub resources: DeviceResources,
    pub power: DevicePower,
    pub events: Vec<DeviceEvent>,
    /// True when the event log could not be read at all (for instance when
    /// access was refused), so the empty list is not "no events".
    pub events_unavailable: bool,
}

/// The icon name and the localized class key the device manager uses for a
/// system class name. Unknown classes fall back to a generic device entry.
pub fn class_presentation(class_key: &str) -> (&'static str, &'static str) {
    match class_key.to_ascii_lowercase().as_str() {
        "display" | "monitor" => ("DisplayIcon", "display"),
        "net" | "network" => ("NetworkIcon", "network"),
        "modem" => ("RouterIcon", "network"),
        "usb" => ("UsbIcon", "usb"),
        "bluetooth" => ("BluetoothIcon", "bluetooth"),
        "keyboard" => ("KeyboardIcon", "input"),
        "mouse" => ("MouseIcon", "input"),
        "hidclass" => ("KeyboardIcon", "input"),
        "media" | "audioendpoint" | "sound" => ("SpeakerIcon", "audio"),
        "diskdrive" | "scsiadapter" | "hdc" | "volume" | "storagevolume" => ("DiskIcon", "storage"),
        "processor" => ("CpuIcon", "processor"),
        "system" | "acpi" | "pci" | "firmware" => ("MicrochipIcon", "system"),
        "securitydevices" | "tpm" | "smartcardreader" => ("ShieldCheckIcon", "security"),
        "camera" | "image" => ("CameraIcon", "peripheral"),
        "printer" | "printqueue" | "wsdprintdevice" => ("PrinterIcon", "peripheral"),
        "battery" | "batterycharger" => ("BatteryIcon", "peripheral"),
        "ports" => ("PlugIcon", "peripheral"),
        _ => ("ComponentsIcon", "other"),
    }
}

/// The glyph for one device: its class's icon, refined by the device's name,
/// description and service where a class covers several kinds of hardware
/// (USB hubs, cameras, audio and Bluetooth radios; HID keyboards, mice and
/// gamepads; network adapters for Wi-Fi, Ethernet and Bluetooth).
pub fn device_glyph(node: &DeviceNode) -> &'static str {
    let class = node.class_key.to_ascii_lowercase();
    let hay = format!("{} {} {}", node.name, node.description, node.service).to_ascii_lowercase();
    let has = |needles: &[&str]| needles.iter().any(|needle| hay.contains(needle));
    match class.as_str() {
        "bluetooth" => {
            if has(&["mouse"]) {
                "MouseIcon"
            } else if has(&["keyboard"]) {
                "KeyboardIcon"
            } else if has(&["headphone", "headset", "earbud", "buds"]) {
                "HeadphonesIcon"
            } else if has(&["gamepad", "controller"]) {
                "GamepadIcon"
            } else {
                "BluetoothIcon"
            }
        }
        "net" | "network" => {
            if has(&["wi-fi", "wifi", "wlan", "wireless"]) {
                "WifiIcon"
            } else if has(&["bluetooth"]) {
                "BluetoothIcon"
            } else if has(&["ethernet", "gigabit"]) {
                "EthernetIcon"
            } else {
                "NetworkIcon"
            }
        }
        "usb" => {
            if has(&["camera", "webcam"]) {
                "CameraIcon"
            } else if has(&["bluetooth"]) {
                "BluetoothIcon"
            } else if has(&["audio", "speaker", "headphone", "headset"]) {
                "SpeakerIcon"
            } else if has(&["keyboard"]) {
                "KeyboardIcon"
            } else if has(&["mouse"]) {
                "MouseIcon"
            } else if has(&["printer"]) {
                "PrinterIcon"
            } else if has(&["storage", "disk", "flash", "ssd"]) {
                "DiskIcon"
            } else if has(&["gamepad", "controller"]) {
                "GamepadIcon"
            } else {
                "UsbIcon"
            }
        }
        "hidclass" => {
            if has(&["mouse"]) {
                "MouseIcon"
            } else if has(&["gamepad", "controller"]) {
                "GamepadIcon"
            } else {
                "KeyboardIcon"
            }
        }
        "media" | "audioendpoint" | "sound" => {
            if has(&["headphone", "headset", "earbud", "buds"]) {
                "HeadphonesIcon"
            } else if has(&["microphone"]) {
                "MicrophoneIcon"
            } else {
                "SpeakerIcon"
            }
        }
        "system" => {
            if has(&["wi-fi", "wifi", "wireless"]) {
                "WifiIcon"
            } else if has(&["bluetooth"]) {
                "BluetoothIcon"
            } else {
                "MicrochipIcon"
            }
        }
        _ => class_presentation(&node.class_key).0,
    }
}

/// Enumerates the device tree: every present device, plus non-present
/// (hidden) devices when `include_hidden` is set.
pub fn enumerate_devices(include_hidden: bool) -> DeviceTree {
    #[cfg(windows)]
    {
        native::enumerate(include_hidden)
    }
    #[cfg(not(windows))]
    {
        let _ = include_hidden;
        DeviceTree::default()
    }
}

/// The details of one device by instance id.
pub fn device_details(id: &str) -> Option<DeviceDetails> {
    #[cfg(windows)]
    {
        native::details(id)
    }
    #[cfg(not(windows))]
    {
        let _ = id;
        None
    }
}

#[cfg(windows)]
mod native {
    use std::mem::size_of;

    use windows::Win32::Devices::DeviceAndDriverInstallation::{
        CM_Get_DevNode_PropertyW, CM_Get_DevNode_Status, CM_Get_Device_IDW, CM_Get_Parent,
        CM_LOCATE_DEVNODE_NORMAL, CM_LOCATE_DEVNODE_PHANTOM, CM_Locate_DevNodeW, CM_PROB_DISABLED,
        CR_SUCCESS, DIGCF_ALLCLASSES, DIGCF_PRESENT, DN_STARTED, HDEVINFO, MAX_DEVICE_ID_LEN,
        SETUP_DI_GET_CLASS_DEVS_FLAGS, SETUP_DI_REGISTRY_PROPERTY, SP_DEVINFO_DATA,
        SPDRP_CAPABILITIES, SPDRP_CLASS, SPDRP_CLASSGUID, SPDRP_DEVICEDESC, SPDRP_FRIENDLYNAME,
        SPDRP_HARDWAREID, SPDRP_LOCATION_INFORMATION, SPDRP_MFG, SPDRP_SERVICE,
        SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInfo, SetupDiGetClassDevsW,
        SetupDiGetDeviceInstanceIdW, SetupDiGetDeviceRegistryPropertyW,
    };
    use windows::Win32::Devices::Properties::{
        DEVPKEY_Device_Capabilities, DEVPKEY_Device_Class, DEVPKEY_Device_ClassGuid,
        DEVPKEY_Device_CompatibleIds, DEVPKEY_Device_DeviceDesc, DEVPKEY_Device_DriverDate,
        DEVPKEY_Device_DriverInfPath, DEVPKEY_Device_DriverProvider, DEVPKEY_Device_DriverVersion,
        DEVPKEY_Device_FriendlyName, DEVPKEY_Device_HardwareIds, DEVPKEY_Device_LocationInfo,
        DEVPKEY_Device_Manufacturer, DEVPKEY_Device_Service, DEVPROPTYPE,
    };
    use windows::Win32::Foundation::{DEVPROPKEY, FILETIME, SYSTEMTIME};
    use windows::Win32::System::Time::FileTimeToSystemTime;
    use windows::core::PCWSTR;

    use super::{
        DeviceDetails, DeviceDriver, DeviceEvent, DeviceNode, DevicePower, DeviceProperty,
        DeviceResources, DeviceState, DeviceTree, MAX_DEVICES,
    };

    struct DeviceSet(HDEVINFO);

    impl Drop for DeviceSet {
        fn drop(&mut self) {
            unsafe {
                let _ = SetupDiDestroyDeviceInfoList(self.0);
            }
        }
    }

    fn now_ms() -> i64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|elapsed| elapsed.as_millis() as i64)
            .unwrap_or(0)
    }

    fn wide_string(bytes: &[u8]) -> Option<String> {
        let (pairs, rest) = bytes.as_chunks::<2>();
        if !rest.is_empty() {
            return None;
        }
        let words: Vec<u16> = pairs.iter().copied().map(u16::from_le_bytes).collect();
        let end = words
            .iter()
            .position(|word| *word == 0)
            .unwrap_or(words.len());
        let value = String::from_utf16(&words[..end]).ok()?.trim().to_owned();
        (!value.is_empty()).then_some(value)
    }

    fn multi_string(bytes: &[u8]) -> Vec<String> {
        let (pairs, rest) = bytes.as_chunks::<2>();
        if !rest.is_empty() {
            return Vec::new();
        }
        let words: Vec<u16> = pairs.iter().copied().map(u16::from_le_bytes).collect();
        words
            .split(|word| *word == 0)
            .take_while(|part| !part.is_empty())
            .filter_map(|part| String::from_utf16(part).ok())
            .map(|value| value.trim().to_owned())
            .filter(|value| !value.is_empty())
            .collect()
    }

    fn open_set(present_only: bool) -> Option<DeviceSet> {
        let mut flags = SETUP_DI_GET_CLASS_DEVS_FLAGS(DIGCF_ALLCLASSES.0);
        if present_only {
            flags = SETUP_DI_GET_CLASS_DEVS_FLAGS(flags.0 | DIGCF_PRESENT.0);
        }
        unsafe { SetupDiGetClassDevsW(None, None, None, flags) }
            .ok()
            .map(DeviceSet)
    }

    fn instance_id(set: HDEVINFO, info: &SP_DEVINFO_DATA) -> Option<String> {
        let mut buffer = vec![0u16; MAX_DEVICE_ID_LEN as usize + 1];
        unsafe { SetupDiGetDeviceInstanceIdW(set, info, Some(&mut buffer), None) }.ok()?;
        let end = buffer
            .iter()
            .position(|word| *word == 0)
            .unwrap_or(buffer.len());
        let value = String::from_utf16_lossy(&buffer[..end]);
        (!value.is_empty()).then_some(value)
    }

    fn registry_bytes(
        set: HDEVINFO,
        info: &SP_DEVINFO_DATA,
        property: SETUP_DI_REGISTRY_PROPERTY,
    ) -> Option<Vec<u8>> {
        let mut required = 0u32;
        let _ = unsafe {
            SetupDiGetDeviceRegistryPropertyW(set, info, property, None, None, Some(&mut required))
        };
        let size = (required as usize).max(512);
        let mut buffer = vec![0u8; size];
        let result = unsafe {
            SetupDiGetDeviceRegistryPropertyW(
                set,
                info,
                property,
                None,
                Some(&mut buffer),
                Some(&mut required),
            )
        };
        result.ok()?;
        let used = (required as usize).min(buffer.len());
        buffer.truncate(used);
        Some(buffer)
    }

    fn registry_string(
        set: HDEVINFO,
        info: &SP_DEVINFO_DATA,
        property: SETUP_DI_REGISTRY_PROPERTY,
    ) -> Option<String> {
        registry_bytes(set, info, property).and_then(|bytes| wide_string(&bytes))
    }

    fn node_property(node: u32, key: &DEVPROPKEY) -> Option<(DEVPROPTYPE, Vec<u8>)> {
        let mut bytes = vec![0u8; 2048];
        let mut size = bytes.len() as u32;
        let mut kind = DEVPROPTYPE::default();
        let status = unsafe {
            CM_Get_DevNode_PropertyW(node, key, &mut kind, Some(bytes.as_mut_ptr()), &mut size, 0)
        };
        if status != CR_SUCCESS || size as usize > bytes.len() {
            return None;
        }
        bytes.truncate(size as usize);
        Some((kind, bytes))
    }

    fn node_string(node: u32, key: &DEVPROPKEY) -> Option<String> {
        node_property(node, key).and_then(|(_, bytes)| wide_string(&bytes))
    }

    fn node_u32(node: u32, key: &DEVPROPKEY) -> Option<u32> {
        node_property(node, key).and_then(|(_, bytes)| {
            bytes
                .get(..4)
                .and_then(|raw| raw.try_into().ok())
                .map(u32::from_le_bytes)
        })
    }

    fn node_date(node: u32, key: &DEVPROPKEY) -> Option<String> {
        let (_, bytes) = node_property(node, key)?;
        let ticks = u64::from_le_bytes(bytes.try_into().ok()?);
        if ticks == 0 || ticks == u64::MAX {
            return None;
        }
        let filetime = FILETIME {
            dwLowDateTime: ticks as u32,
            dwHighDateTime: (ticks >> 32) as u32,
        };
        let mut date = SYSTEMTIME::default();
        unsafe { FileTimeToSystemTime(&filetime, &mut date) }.ok()?;
        Some(format!(
            "{:04}-{:02}-{:02}",
            date.wYear, date.wMonth, date.wDay
        ))
    }

    fn parent_id(node: u32) -> Option<String> {
        let mut parent = 0u32;
        if unsafe { CM_Get_Parent(&mut parent, node, 0) } != CR_SUCCESS || parent == 0 {
            return None;
        }
        let mut buffer = vec![0u16; MAX_DEVICE_ID_LEN as usize + 1];
        if unsafe { CM_Get_Device_IDW(parent, &mut buffer, 0) } != CR_SUCCESS {
            return None;
        }
        let end = buffer
            .iter()
            .position(|word| *word == 0)
            .unwrap_or(buffer.len());
        let value = String::from_utf16_lossy(&buffer[..end]);
        (!value.is_empty()).then_some(value)
    }

    fn read_node(set: HDEVINFO, info: &SP_DEVINFO_DATA, id: &str, present: bool) -> DeviceNode {
        let description = registry_string(set, info, SPDRP_DEVICEDESC).unwrap_or_default();
        let name = registry_string(set, info, SPDRP_FRIENDLYNAME)
            .or_else(|| (!description.is_empty()).then(|| description.clone()))
            .or_else(|| node_string(info.DevInst, &DEVPKEY_Device_FriendlyName))
            .unwrap_or_else(|| id.to_owned());
        let class_key = registry_string(set, info, SPDRP_CLASS)
            .or_else(|| node_string(info.DevInst, &DEVPKEY_Device_Class))
            .unwrap_or_default();
        let class_guid = registry_string(set, info, SPDRP_CLASSGUID)
            .or_else(|| node_string(info.DevInst, &DEVPKEY_Device_ClassGuid))
            .unwrap_or_default();
        let manufacturer = registry_string(set, info, SPDRP_MFG)
            .or_else(|| node_string(info.DevInst, &DEVPKEY_Device_Manufacturer))
            .unwrap_or_default();
        let location = registry_string(set, info, SPDRP_LOCATION_INFORMATION)
            .or_else(|| node_string(info.DevInst, &DEVPKEY_Device_LocationInfo))
            .unwrap_or_default();
        let service = registry_string(set, info, SPDRP_SERVICE)
            .or_else(|| node_string(info.DevInst, &DEVPKEY_Device_Service))
            .unwrap_or_default();
        let hardware_ids = registry_bytes(set, info, SPDRP_HARDWAREID)
            .map(|bytes| multi_string(&bytes))
            .filter(|ids| !ids.is_empty())
            .or_else(|| {
                node_property(info.DevInst, &DEVPKEY_Device_HardwareIds)
                    .map(|(_, bytes)| multi_string(&bytes))
            })
            .unwrap_or_default();
        let capabilities = registry_bytes(set, info, SPDRP_CAPABILITIES)
            .and_then(|bytes| {
                bytes
                    .get(..4)
                    .and_then(|raw| raw.try_into().ok())
                    .map(u32::from_le_bytes)
            })
            .or_else(|| node_u32(info.DevInst, &DEVPKEY_Device_Capabilities))
            .unwrap_or(0);

        let mut status_flags =
            windows::Win32::Devices::DeviceAndDriverInstallation::CM_DEVNODE_STATUS_FLAGS::default(
            );
        let mut problem = windows::Win32::Devices::DeviceAndDriverInstallation::CM_PROB::default();
        let have_status =
            unsafe { CM_Get_DevNode_Status(&mut status_flags, &mut problem, info.DevInst, 0) }
                == CR_SUCCESS;
        let problem_code = if have_status { problem.0 } else { 0 };
        let state = if !present {
            DeviceState::NotPresent
        } else if problem_code == CM_PROB_DISABLED.0 {
            DeviceState::Disabled
        } else if problem_code != 0 {
            DeviceState::Problem
        } else if have_status && (status_flags.0 & DN_STARTED.0) != 0 {
            DeviceState::Started
        } else {
            DeviceState::Unknown
        };

        let driver_version =
            node_string(info.DevInst, &DEVPKEY_Device_DriverVersion).unwrap_or_default();
        let driver_provider =
            node_string(info.DevInst, &DEVPKEY_Device_DriverProvider).unwrap_or_default();
        let driver_inf =
            node_string(info.DevInst, &DEVPKEY_Device_DriverInfPath).unwrap_or_default();
        let driver_description =
            node_string(info.DevInst, &DEVPKEY_Device_DeviceDesc).unwrap_or_default();
        let driver_date = node_date(info.DevInst, &DEVPKEY_Device_DriverDate).unwrap_or_default();
        let driver = (!driver_version.is_empty()
            || !driver_provider.is_empty()
            || !driver_inf.is_empty()
            || !driver_date.is_empty())
        .then_some(DeviceDriver {
            version: driver_version,
            date: driver_date,
            provider: driver_provider,
            inf: driver_inf,
            description: driver_description,
        });

        DeviceNode {
            id: id.to_owned(),
            name,
            description,
            class_key,
            class_guid,
            manufacturer,
            status: state,
            problem_code,
            parent: parent_id(info.DevInst),
            present,
            driver,
            location,
            service,
            hardware_ids,
            capabilities,
        }
    }

    /// Instance IDs of devices that are currently present, enumerated the same
    /// way Device Manager does. `CM_Get_Device_ID_ListW(PRESENT)` misses some
    /// adapters (for example a discrete GPU paired with an integrated one), so
    /// use a present-only SetupDi class set instead.
    pub(super) fn present_ids() -> std::collections::HashSet<String> {
        let mut ids = std::collections::HashSet::new();
        let Some(set) = open_set(true) else {
            return ids;
        };
        let mut index = 0u32;
        loop {
            let mut info = SP_DEVINFO_DATA {
                cbSize: size_of::<SP_DEVINFO_DATA>() as u32,
                ..Default::default()
            };
            if unsafe { SetupDiEnumDeviceInfo(set.0, index, &mut info) }.is_err() {
                break;
            }
            index += 1;
            if let Some(id) = instance_id(set.0, &info) {
                ids.insert(id);
            }
        }
        ids
    }

    pub(super) fn enumerate(include_hidden: bool) -> DeviceTree {
        let present_ids = present_ids();
        let mut devices = Vec::new();
        let mut truncated = false;
        if let Some(set) = open_set(false) {
            let mut index = 0u32;
            loop {
                let mut info = SP_DEVINFO_DATA {
                    cbSize: size_of::<SP_DEVINFO_DATA>() as u32,
                    ..Default::default()
                };
                if unsafe { SetupDiEnumDeviceInfo(set.0, index, &mut info) }.is_err() {
                    break;
                }
                index += 1;
                let Some(id) = instance_id(set.0, &info) else {
                    continue;
                };
                let present = present_ids.contains(&id);
                if !present && !include_hidden {
                    continue;
                }
                if devices.len() >= MAX_DEVICES {
                    truncated = true;
                    break;
                }
                devices.push(read_node(set.0, &info, &id, present));
            }
        }
        devices.sort_by(|left, right| {
            right
                .present
                .cmp(&left.present)
                .then_with(|| left.class_key.cmp(&right.class_key))
                .then_with(|| left.name.to_lowercase().cmp(&right.name.to_lowercase()))
                .then_with(|| left.id.cmp(&right.id))
        });
        DeviceTree {
            devices,
            generated_at_ms: now_ms(),
            truncated,
        }
    }

    fn push_property(
        properties: &mut Vec<DeviceProperty>,
        key: &str,
        label_key: &str,
        value: Option<String>,
    ) {
        if let Some(value) = value.filter(|value| !value.is_empty()) {
            properties.push(DeviceProperty {
                key: key.to_owned(),
                label_key: Some(label_key.to_owned()),
                value,
            });
        }
    }

    pub(super) fn details(id: &str) -> Option<DeviceDetails> {
        if id.trim().is_empty() {
            return None;
        }
        let wide: Vec<u16> = id.encode_utf16().chain(std::iter::once(0)).collect();
        let mut node = 0u32;
        let mut located = unsafe {
            CM_Locate_DevNodeW(&mut node, PCWSTR(wide.as_ptr()), CM_LOCATE_DEVNODE_NORMAL)
        };
        if located != CR_SUCCESS {
            located = unsafe {
                CM_Locate_DevNodeW(&mut node, PCWSTR(wide.as_ptr()), CM_LOCATE_DEVNODE_PHANTOM)
            };
        }
        if located != CR_SUCCESS {
            return None;
        }
        let mut properties = Vec::new();
        push_property(
            &mut properties,
            "name",
            "hardware.deviceDetail.prop.name",
            node_string(node, &DEVPKEY_Device_FriendlyName)
                .or_else(|| node_string(node, &DEVPKEY_Device_DeviceDesc)),
        );
        push_property(
            &mut properties,
            "description",
            "hardware.deviceDetail.prop.description",
            node_string(node, &DEVPKEY_Device_DeviceDesc),
        );
        push_property(
            &mut properties,
            "manufacturer",
            "hardware.deviceDetail.prop.manufacturer",
            node_string(node, &DEVPKEY_Device_Manufacturer),
        );
        push_property(
            &mut properties,
            "class",
            "hardware.deviceDetail.prop.class",
            node_string(node, &DEVPKEY_Device_Class),
        );
        push_property(
            &mut properties,
            "classGuid",
            "hardware.deviceDetail.prop.classGuid",
            node_string(node, &DEVPKEY_Device_ClassGuid),
        );
        push_property(
            &mut properties,
            "location",
            "hardware.deviceDetail.prop.location",
            node_string(node, &DEVPKEY_Device_LocationInfo),
        );
        push_property(
            &mut properties,
            "service",
            "hardware.deviceDetail.prop.service",
            node_string(node, &DEVPKEY_Device_Service),
        );
        push_property(
            &mut properties,
            "hardwareIds",
            "hardware.deviceDetail.prop.hardwareIds",
            node_property(node, &DEVPKEY_Device_HardwareIds)
                .map(|(_, bytes)| multi_string(&bytes).join("; ")),
        );
        push_property(
            &mut properties,
            "compatibleIds",
            "hardware.deviceDetail.prop.compatibleIds",
            node_property(node, &DEVPKEY_Device_CompatibleIds)
                .map(|(_, bytes)| multi_string(&bytes).join("; ")),
        );
        push_property(
            &mut properties,
            "driverVersion",
            "hardware.deviceDetail.prop.driverVersion",
            node_string(node, &DEVPKEY_Device_DriverVersion),
        );
        push_property(
            &mut properties,
            "driverDate",
            "hardware.deviceDetail.prop.driverDate",
            node_date(node, &DEVPKEY_Device_DriverDate),
        );
        push_property(
            &mut properties,
            "driverProvider",
            "hardware.deviceDetail.prop.driverProvider",
            node_string(node, &DEVPKEY_Device_DriverProvider),
        );
        push_property(
            &mut properties,
            "driverInf",
            "hardware.deviceDetail.prop.driverInf",
            node_string(node, &DEVPKEY_Device_DriverInfPath),
        );
        if let Some(capabilities) = node_u32(node, &DEVPKEY_Device_Capabilities) {
            properties.push(DeviceProperty {
                key: "capabilities".into(),
                label_key: Some("hardware.deviceDetail.prop.capabilities".into()),
                value: format!("0x{capabilities:08X}"),
            });
        }
        let resources = read_resources(node);
        let power = read_power(node);
        let (events, events_unavailable) = read_events(id);
        Some(DeviceDetails {
            id: id.to_owned(),
            properties,
            resources,
            power,
            events,
            events_unavailable,
        })
    }

    /// The resources the device's current log configuration claims, decoded
    /// from the Configuration Manager resource descriptors.
    fn read_resources(node: u32) -> DeviceResources {
        use windows::Win32::Devices::DeviceAndDriverInstallation::{
            CM_Free_Log_Conf_Handle, CM_Free_Res_Des_Handle, CM_Get_First_Log_Conf,
            CM_Get_Next_Res_Des, CM_Get_Res_Des_Data, CM_Get_Res_Des_Data_Size, CM_LOG_CONF,
            CR_SUCCESS, ResType_All,
        };
        let mut resources = DeviceResources::default();
        let mut log_conf = 0usize;
        if unsafe { CM_Get_First_Log_Conf(Some(&mut log_conf), node, CM_LOG_CONF(0)) } != CR_SUCCESS
            || log_conf == 0
        {
            return resources;
        }
        let mut previous: Option<usize> = None;
        loop {
            let source = previous.unwrap_or(log_conf);
            let mut descriptor = 0usize;
            let mut kind = ResType_All;
            let status = unsafe {
                CM_Get_Next_Res_Des(&mut descriptor, source, ResType_All, Some(&mut kind), 0)
            };
            if let Some(old) = previous.take() {
                unsafe {
                    let _ = CM_Free_Res_Des_Handle(old);
                }
            }
            if status != CR_SUCCESS || descriptor == 0 {
                break;
            }
            let mut size = 0u32;
            if unsafe { CM_Get_Res_Des_Data_Size(&mut size, descriptor, 0) } == CR_SUCCESS
                && size > 0
                && size <= 4096
            {
                let mut buffer = vec![0u8; size as usize];
                if unsafe {
                    CM_Get_Res_Des_Data(
                        descriptor,
                        buffer.as_mut_ptr() as *mut core::ffi::c_void,
                        size,
                        0,
                    )
                } == CR_SUCCESS
                {
                    let decoded = crate::device_resources::decode_descriptor(&buffer);
                    resources.memory.extend(decoded.memory);
                    resources.io.extend(decoded.io);
                    resources.interrupts.extend(decoded.interrupts);
                    resources.dma.extend(decoded.dma);
                }
            }
            previous = Some(descriptor);
        }
        if let Some(old) = previous {
            unsafe {
                let _ = CM_Free_Res_Des_Handle(old);
            }
        }
        unsafe {
            let _ = CM_Free_Log_Conf_Handle(log_conf);
        }
        resources
    }

    /// Wake capabilities from `DEVPKEY_Device_PowerData` and whether wake is
    /// armed, which `powercfg /devicequery wake_armed` reports.
    fn read_power(node: u32) -> DevicePower {
        use windows::Win32::Devices::Properties::{
            DEVPKEY_Device_FriendlyName, DEVPKEY_Device_PowerData,
        };
        let Some((_, bytes)) = node_property(node, &DEVPKEY_Device_PowerData) else {
            return DevicePower::default();
        };
        let capabilities = bytes
            .get(8..12)
            .and_then(|raw| raw.try_into().ok())
            .map(u32::from_le_bytes)
            .unwrap_or(0);
        // PDCAP_WAKE_FROM_D0_SUPPORTED .. D3_SUPPORTED.
        const WAKE_FROM_SLEEP: u32 = 0x10 | 0x20 | 0x40 | 0x80;
        let can_wake = capabilities & WAKE_FROM_SLEEP != 0;
        let wake_armed = if can_wake {
            let name = node_string(node, &DEVPKEY_Device_FriendlyName)
                .or_else(|| node_string(node, &DEVPKEY_Device_DeviceDesc));
            match (name, wake_armed_names()) {
                (Some(name), Some(names)) => Some(
                    names
                        .iter()
                        .any(|armed| armed.eq_ignore_ascii_case(name.trim())),
                ),
                _ => None,
            }
        } else {
            None
        };
        DevicePower {
            can_wake: Some(can_wake),
            wake_armed,
        }
    }

    /// The device names `powercfg /devicequery wake_armed` lists; `None`
    /// when the query failed, so an unknown state is not reported as disarmed.
    fn wake_armed_names() -> Option<Vec<String>> {
        use std::os::windows::process::CommandExt;
        use std::path::PathBuf;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let program = std::env::var_os("SystemRoot")
            .map(|root| PathBuf::from(root).join("System32").join("powercfg.exe"))
            .filter(|path| path.exists())
            .unwrap_or_else(|| PathBuf::from("powercfg"));
        let output = std::process::Command::new(program)
            .args(["/devicequery", "wake_armed"])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .ok()?;
        if !output.status.success() {
            return None;
        }
        let text = crate::device_drivers::decode_console_output(&output.stdout);
        Some(
            text.lines()
                .map(str::trim)
                .filter(|line| !line.is_empty())
                .map(str::to_owned)
                .collect(),
        )
    }

    /// The recent Kernel-PnP events in the System log that name this device.
    fn read_events(instance_id: &str) -> (Vec<DeviceEvent>, bool) {
        use windows::Win32::System::EventLog::{
            EVT_HANDLE, EvtClose, EvtNext, EvtQuery, EvtQueryChannelPath, EvtQueryReverseDirection,
            EvtRender, EvtRenderEventXml,
        };
        use windows::core::PCWSTR;
        let channel: Vec<u16> = "System\0".encode_utf16().collect();
        let query: Vec<u16> = "*[System[Provider[@Name='Microsoft-Windows-Kernel-PnP']]]\0"
            .encode_utf16()
            .collect();
        let flags = EvtQueryChannelPath.0 | EvtQueryReverseDirection.0;
        let Ok(handle) = (unsafe {
            EvtQuery(
                None,
                PCWSTR(channel.as_ptr()),
                PCWSTR(query.as_ptr()),
                flags,
            )
        }) else {
            return (Vec::new(), true);
        };
        let mut events = Vec::new();
        let mut scanned = 0usize;
        const MAX_SCANNED: usize = 2000;
        'outer: loop {
            let mut batch = [0isize; 32];
            let mut returned = 0u32;
            if unsafe { EvtNext(handle, &mut batch, 1000, 0, &mut returned) }.is_err()
                || returned == 0
            {
                break;
            }
            for raw in &batch[..returned as usize] {
                scanned += 1;
                if scanned > MAX_SCANNED {
                    break 'outer;
                }
                let event = EVT_HANDLE(*raw);
                let mut used = 0u32;
                let mut properties = 0u32;
                let _ = unsafe {
                    EvtRender(
                        None,
                        event,
                        EvtRenderEventXml.0,
                        0,
                        None,
                        &mut used,
                        &mut properties,
                    )
                };
                let mut buffer = vec![0u16; (used as usize).div_ceil(2).max(1)];
                let rendered = unsafe {
                    EvtRender(
                        None,
                        event,
                        EvtRenderEventXml.0,
                        (buffer.len() * 2) as u32,
                        Some(buffer.as_mut_ptr() as *mut core::ffi::c_void),
                        &mut used,
                        &mut properties,
                    )
                };
                let _ = unsafe { EvtClose(event) };
                if rendered.is_err() {
                    continue;
                }
                let xml = String::from_utf16_lossy(&buffer);
                let xml = xml.trim_end_matches('\0');
                if let Some(event) = parse_event_xml(xml, instance_id) {
                    events.push(event);
                    if events.len() >= 20 {
                        break 'outer;
                    }
                }
            }
        }
        unsafe {
            let _ = EvtClose(handle);
        }
        (events, false)
    }

    /// Extracts the fields the events tab shows from one event's XML, when
    /// the event mentions `instance_id`.
    fn parse_event_xml(xml: &str, instance_id: &str) -> Option<DeviceEvent> {
        let lower_xml = xml.to_ascii_lowercase();
        let lower_id = instance_id.to_ascii_lowercase();
        let escaped_id = lower_id.replace('&', "&amp;");
        if !lower_xml.contains(&lower_id) && !lower_xml.contains(&escaped_id) {
            return None;
        }
        let event_id = xml_tag(xml, "EventID")
            .and_then(|text| text.trim().parse::<u32>().ok())
            .unwrap_or(0);
        let source = xml_attribute_in_tag(xml, "Provider", "Name").unwrap_or_default();
        let time = xml_attribute_in_tag(xml, "TimeCreated", "SystemTime")
            .map(|raw| {
                let trimmed = raw.trim();
                if trimmed.len() >= 19 {
                    format!("{} {}", &trimmed[..10], &trimmed[11..19])
                } else {
                    trimmed.to_owned()
                }
            })
            .unwrap_or_default();
        let level = match xml_tag(xml, "Level").and_then(|text| text.trim().parse::<u32>().ok()) {
            Some(1) => "critical",
            Some(2) => "error",
            Some(3) => "warning",
            Some(4) => "information",
            Some(5) => "verbose",
            _ => "",
        };
        let message = xml_tag(xml, "Message")
            .map(|raw| decode_entities(&raw))
            .map(|raw| raw.split_whitespace().collect::<Vec<_>>().join(" "))
            .unwrap_or_default();
        Some(DeviceEvent {
            time,
            level: level.to_owned(),
            source,
            event_id,
            message,
        })
    }

    fn xml_tag(xml: &str, tag: &str) -> Option<String> {
        let open = format!("<{tag}");
        let close = format!("</{tag}>");
        let mut search_from = 0usize;
        while let Some(relative) = xml[search_from..].find(&open) {
            let start = search_from + relative;
            let after_open = &xml[start + open.len()..];
            let name_end = after_open.chars().next()?;
            if name_end == '>' || name_end.is_whitespace() || name_end == '/' {
                let content_start = after_open.find('>')? + 1;
                let body = &after_open[content_start..];
                let end = body.find(&close)?;
                return Some(body[..end].to_owned());
            }
            search_from = start + open.len();
        }
        None
    }

    fn xml_attribute_in_tag(xml: &str, tag: &str, attribute: &str) -> Option<String> {
        let open = format!("<{tag}");
        let start = xml.find(&open)?;
        let after_open = &xml[start + open.len()..];
        let tag_end = after_open.find('>')?;
        let tag_text = &after_open[..tag_end];
        let needle = format!("{attribute}=");
        let attr_start = tag_text.find(&needle)? + needle.len();
        let rest = tag_text[attr_start..].trim_start();
        let quote = rest.chars().next()?;
        if quote != '"' && quote != '\'' {
            return None;
        }
        let rest = &rest[1..];
        let end = rest.find(quote)?;
        Some(decode_entities(&rest[..end]))
    }

    fn decode_entities(text: &str) -> String {
        text.replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&quot;", "\"")
            .replace("&apos;", "'")
            .replace("&amp;", "&")
    }
}

#[cfg(test)]
mod tests {
    use super::{DeviceNode, DeviceState, DeviceTree, class_presentation};

    #[test]
    fn an_empty_tree_serializes_with_camel_case_fields() {
        let tree = DeviceTree::default();
        let json = serde_json::to_string(&tree).unwrap();
        assert!(json.contains("\"generatedAtMs\""));
        assert!(json.contains("\"truncated\":false"));
        let back: DeviceTree = serde_json::from_str(&json).unwrap();
        assert_eq!(back, tree);
    }

    #[test]
    fn device_nodes_round_trip_and_default_missing_fields() {
        let json = r#"{"id":"PCI\\VEN_0000&DEV_0001","name":"Contoso Device","classKey":"Display","status":"disabled","problemCode":22,"present":true}"#;
        let node: DeviceNode = serde_json::from_str(json).unwrap();
        assert_eq!(node.status, DeviceState::Disabled);
        assert_eq!(node.problem_code, 22);
        assert!(node.hardware_ids.is_empty());
        assert!(node.driver.is_none());
        let back = serde_json::to_value(&node).unwrap();
        assert_eq!(back["classKey"], "Display");
        assert_eq!(back["problemCode"], 22);
    }

    #[test]
    fn known_classes_get_an_icon_and_key_and_unknown_ones_fall_back() {
        assert_eq!(class_presentation("Display").0, "DisplayIcon");
        assert_eq!(class_presentation("USB").1, "usb");
        assert_eq!(class_presentation("Bluetooth").0, "BluetoothIcon");
        assert_eq!(class_presentation("Mouse").0, "MouseIcon");
        assert_eq!(class_presentation("SomeFutureClass").1, "other");
    }

    #[test]
    fn device_glyph_refines_classes_that_span_several_kinds_of_hardware() {
        let glyph = |class: &str, name: &str, description: &str| {
            super::device_glyph(&DeviceNode {
                class_key: class.to_owned(),
                name: name.to_owned(),
                description: description.to_owned(),
                ..DeviceNode::default()
            })
        };
        assert_eq!(
            glyph("Net", "Contoso Wireless Adapter", "Wi-Fi 6 Adapter"),
            "WifiIcon"
        );
        assert_eq!(
            glyph("Net", "Contoso Ethernet Adapter", "Gigabit Ethernet"),
            "EthernetIcon"
        );
        assert_eq!(
            glyph("Bluetooth", "BT5.2 Mouse", "Bluetooth Mouse"),
            "MouseIcon"
        );
        assert_eq!(
            glyph("Bluetooth", "iFLYBuds EDU", "Bluetooth Earbuds"),
            "HeadphonesIcon"
        );
        assert_eq!(
            glyph("Bluetooth", "Bluetooth LE Enumerator", ""),
            "BluetoothIcon"
        );
        assert_eq!(
            glyph("USB", "Contoso USB Hub", "USB Composite Device"),
            "UsbIcon"
        );
        assert_eq!(
            glyph("USB", "Contoso HD Webcam", "USB Camera"),
            "CameraIcon"
        );
        assert_eq!(glyph("HIDClass", "HID-compliant mouse", ""), "MouseIcon");
        assert_eq!(
            glyph("MEDIA", "Contoso Speakers", "High Definition Audio"),
            "SpeakerIcon"
        );
        assert_eq!(glyph("DiskDrive", "Contoso SSD", "Disk drive"), "DiskIcon");
        assert_eq!(glyph("System", "Contoso Power Button", ""), "MicrochipIcon");
    }

    #[cfg(windows)]
    #[test]
    fn enumerating_this_machine_yields_unique_present_devices() {
        let tree = super::enumerate_devices(false);
        assert!(
            !tree.devices.is_empty(),
            "present tree empty; hidden={}",
            super::enumerate_devices(true).devices.len()
        );
        assert!(tree.devices.iter().any(|device| device.present));
        assert!(tree.devices.iter().all(|device| device.present));
        let mut ids: Vec<&str> = tree
            .devices
            .iter()
            .map(|device| device.id.as_str())
            .collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), tree.devices.len());
        assert!(super::device_details("").is_none());
    }

    #[cfg(windows)]
    #[test]
    fn present_tree_matches_the_present_class_set() {
        let tree = super::enumerate_devices(false);
        let actual: std::collections::HashSet<&str> = tree
            .devices
            .iter()
            .map(|device| device.id.as_str())
            .collect();
        let expected = super::native::present_ids();
        let expected: std::collections::HashSet<&str> =
            expected.iter().map(String::as_str).collect();
        assert_eq!(actual, expected);
    }
}
