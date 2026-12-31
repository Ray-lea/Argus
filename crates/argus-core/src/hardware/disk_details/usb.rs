//! The negotiated speed of a USB disk, read from the port of the hub it hangs
//! on. The hub is opened without access rights: only the read-only connection
//! queries below are sent, the same that Device Manager's USB views use.

use serde::{Deserialize, Serialize};
#[cfg(windows)]
use windows::Win32::Devices::DeviceAndDriverInstallation::{
    CM_GET_DEVICE_INTERFACE_LIST_PRESENT, CM_Get_DevNode_PropertyW, CM_Get_Device_IDW,
    CM_Get_Device_Interface_List_SizeW, CM_Get_Device_Interface_ListW, CM_Get_Parent, CR_SUCCESS,
};
#[cfg(windows)]
use windows::Win32::Devices::Properties::{
    DEVPROP_TYPE_FILETIME, DEVPROP_TYPE_STRING_LIST, DEVPROP_TYPE_UINT32, DEVPROPTYPE,
};
#[cfg(windows)]
use windows::Win32::Foundation::DEVPROPKEY;
#[cfg(windows)]
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
#[cfg(windows)]
use windows::core::{GUID, PCWSTR};

#[cfg(windows)]
use crate::util::OwnedHandle;

/// GUID_DEVINTERFACE_USB_HUB (usbiodef.h).
#[cfg(windows)]
const HUB_INTERFACE: GUID = GUID::from_u128(0xf18a0e88_c30c_11d0_8815_00a0c906bed8);
/// DEVPKEY_Device_Address: a USB device's port number on its hub.
#[cfg(windows)]
const ADDRESS: DEVPROPKEY = DEVPROPKEY {
    fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0),
    pid: 30,
};
/// DEVPKEY_Device_HardwareIds: the first is `USB\VID_xxxx&PID_xxxx&REV_xxxx`.
#[cfg(windows)]
pub(super) const HARDWARE_IDS: DEVPROPKEY = DEVPROPKEY {
    fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0),
    pid: 3,
};
/// DEVPKEY_Device_LastArrivalDate: changes each time the device is plugged in.
#[cfg(windows)]
const LAST_ARRIVAL: DEVPROPKEY = DEVPROPKEY {
    fmtid: GUID::from_u128(0x83da6326_97a6_4088_9453_a1923f573b29),
    pid: 102,
};
/// IOCTL_USB_GET_NODE_CONNECTION_INFORMATION_EX and its _V2 (usbioctl.h).
#[cfg(windows)]
const CONNECTION: u32 = 0x22_0448;
#[cfg(windows)]
const CONNECTION_V2: u32 = 0x22_045c;
/// IOCTL_USB_GET_NODE_CONNECTION_SUPERSPEEDPLUS_INFORMATION (Windows 10 1709).
#[cfg(windows)]
const SUPER_SPEED_PLUS: u32 = 0x22_0484;
/// USB_NODE_CONNECTION_SUPERSPEEDPLUS_INFORMATION: the port, the length, then
/// the receive and transmit lane speeds, each followed by its lane count - 1.
#[cfg(any(windows, test))]
const SUPER_SPEED_PLUS_SIZE: usize = 24;
/// USB_NODE_CONNECTION_INFORMATION_EX up to its pipe list (packed).
#[cfg(any(windows, test))]
const CONNECTION_SIZE: usize = 35;
#[cfg(any(windows, test))]
const CONNECTION_V2_SIZE: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum UsbSpeed {
    /// 1.5 Mbps.
    Low,
    /// 12 Mbps.
    Full,
    /// USB 2.0, 480 Mbps.
    High,
    /// USB 3 at 5 Gbps or faster; the hub does not say how much faster.
    Super,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UsbLink {
    pub speed: UsbSpeed,
    /// Whether the device supports SuperSpeed; none when the hub cannot say.
    pub super_speed_capable: Option<bool>,
    /// Whether the link runs at SuperSpeedPlus (USB 3.2 at 10 Gbps or more,
    /// Gen 2 or two lanes); none when the hub cannot say.
    #[serde(default)]
    pub super_speed_plus: Option<bool>,
    /// Whether the device supports SuperSpeedPlus; none when the hub cannot say.
    #[serde(default)]
    pub super_speed_plus_capable: Option<bool>,
    /// A SuperSpeedPlus link's rate per lane in Mbps and its lane count.
    #[serde(default)]
    pub lane_mbps: Option<u32>,
    #[serde(default)]
    pub lanes: Option<u8>,
}

impl UsbLink {
    /// A USB 3 device held to a slower link, by its cable, port or hub: a
    /// SuperSpeed device below SuperSpeed, or a SuperSpeedPlus one at 5 Gbps.
    pub fn slower_than_capable(&self) -> bool {
        (self.super_speed_capable == Some(true) && self.speed != UsbSpeed::Super)
            || (self.super_speed_plus_capable == Some(true) && self.super_speed_plus != Some(true))
    }

    /// The link's total rate in Mbps, when the hub gave the lanes.
    pub fn total_mbps(&self) -> Option<u32> {
        (self.super_speed_plus == Some(true))
            .then(|| self.lane_mbps?.checked_mul(u32::from(self.lanes?)))
            .flatten()
    }
}

/// The USB device a disk sits on, as its hardware ID names it: the bridge
/// chip's vendor and product, and the device release (bcdDevice).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UsbDevice {
    pub vendor_id: u16,
    pub product_id: u16,
    pub revision: Option<u16>,
}

/// The USB device above a disk, and a key for this one connection of it:
/// its instance ID with the time it last arrived. The key holds the serial
/// number of the device; it stays in memory and is never logged.
#[cfg(windows)]
pub(super) fn device(index: u32) -> Option<(UsbDevice, String)> {
    let node = usb_device(super::pcie::disk_node(index)?)?;
    let ids = string_list(node, &HARDWARE_IDS)?;
    let device = ids.iter().find_map(|id| parse_hardware_id(id))?;
    let mut arrival = [0u8; 8];
    let mut size = arrival.len() as u32;
    let mut kind = DEVPROPTYPE::default();
    let arrived = unsafe {
        CM_Get_DevNode_PropertyW(
            node,
            &LAST_ARRIVAL,
            &mut kind,
            Some(arrival.as_mut_ptr()),
            &mut size,
            0,
        )
    } == CR_SUCCESS
        && size == 8
        && kind == DEVPROP_TYPE_FILETIME;
    let arrival = if arrived {
        u64::from_le_bytes(arrival)
    } else {
        0
    };
    Some((device, format!("{}|{arrival}", device_id(node)?)))
}

#[cfg(windows)]
pub(super) fn string_list(node: u32, key: &DEVPROPKEY) -> Option<Vec<String>> {
    let mut size = 0u32;
    let mut kind = DEVPROPTYPE::default();
    unsafe { CM_Get_DevNode_PropertyW(node, key, &mut kind, None, &mut size, 0) };
    if kind != DEVPROP_TYPE_STRING_LIST || !(4..=4096).contains(&size) {
        return None;
    }
    let mut value = vec![0u8; size as usize];
    if unsafe {
        CM_Get_DevNode_PropertyW(node, key, &mut kind, Some(value.as_mut_ptr()), &mut size, 0)
    } != CR_SUCCESS
    {
        return None;
    }
    let wide: Vec<u16> = value
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u16::from_le_bytes(*pair))
        .collect();
    Some(
        wide.split(|&c| c == 0)
            .filter(|id| !id.is_empty())
            .map(String::from_utf16_lossy)
            .collect(),
    )
}

/// `USB\VID_0BDA&PID_9210&REV_F001`, case ignored; REV is optional.
#[cfg(any(windows, test))]
fn parse_hardware_id(id: &str) -> Option<UsbDevice> {
    let id = id.to_ascii_uppercase();
    let rest = id.strip_prefix("USB\\")?;
    let field = |name: &str| {
        rest.split('&')
            .find_map(|part| part.strip_prefix(name))
            .filter(|hex| hex.len() == 4)
            .and_then(|hex| u16::from_str_radix(hex, 16).ok())
    };
    Some(UsbDevice {
        vendor_id: field("VID_")?,
        product_id: field("PID_")?,
        revision: field("REV_"),
    })
}

/// The disk's USB link, when the disk sits on a USB device and the hub port
/// that device occupies answers.
#[cfg(windows)]
pub(super) fn query(index: u32) -> Option<UsbLink> {
    let device = usb_device(super::pcie::disk_node(index)?)?;
    let port = port(device)?;
    let mut hub = 0;
    if unsafe { CM_Get_Parent(&mut hub, device, 0) } != CR_SUCCESS {
        return None;
    }
    let path = hub_path(hub)?;
    let handle = unsafe {
        CreateFileW(
            PCWSTR(path.as_ptr()),
            0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            FILE_FLAGS_AND_ATTRIBUTES(0),
            None,
        )
    }
    .ok()
    .map(OwnedHandle)?;
    // The hub fills in the pipe list after the fixed part; leave room for it.
    let mut input = vec![0u8; CONNECTION_SIZE + 30 * 11];
    input[..4].copy_from_slice(&port.to_le_bytes());
    let capacity = input.len();
    let connection = super::io::control(handle.0, CONNECTION, &input, capacity).ok()?;
    let mut input = [0u8; CONNECTION_V2_SIZE];
    input[..4].copy_from_slice(&port.to_le_bytes());
    input[4..8].copy_from_slice(&(CONNECTION_V2_SIZE as u32).to_le_bytes());
    // USB 1.1, 2.0 and 3.x, the protocols the caller asks about.
    input[8..12].copy_from_slice(&7u32.to_le_bytes());
    let v2 = super::io::control(handle.0, CONNECTION_V2, &input, CONNECTION_V2_SIZE).ok();
    let mut link = decode(&connection, v2.as_deref())?;
    if link.super_speed_plus == Some(true) {
        let mut input = [0u8; SUPER_SPEED_PLUS_SIZE];
        input[..4].copy_from_slice(&port.to_le_bytes());
        input[4..8].copy_from_slice(&(SUPER_SPEED_PLUS_SIZE as u32).to_le_bytes());
        if let Ok(answer) =
            super::io::control(handle.0, SUPER_SPEED_PLUS, &input, SUPER_SPEED_PLUS_SIZE)
            && let Some((lane_mbps, lanes)) = lanes(&answer)
        {
            link.lane_mbps = Some(lane_mbps);
            link.lanes = Some(lanes);
        }
    }
    Some(link)
}

/// The slower direction's lane rate in Mbps and lane count from
/// USB_NODE_CONNECTION_SUPERSPEEDPLUS_INFORMATION. Each speed is a
/// USB_DEVICE_CAPABILITY_SUPERSPEEDPLUS_SPEED: the exponent (b/s, Kb/s,
/// Mb/s, Gb/s) at bits 4-5 and the mantissa at bits 16-31.
#[cfg(any(windows, test))]
fn lanes(answer: &[u8]) -> Option<(u32, u8)> {
    if answer.len() < SUPER_SPEED_PLUS_SIZE {
        return None;
    }
    let word = |at: usize| u32::from_le_bytes(answer[at..at + 4].try_into().unwrap());
    let mbps = |speed: u32| {
        let mantissa = u64::from(speed >> 16);
        let bps = mantissa * 1000u64.pow((speed >> 4) & 0b11);
        u32::try_from(bps / 1_000_000).ok().filter(|&mbps| mbps > 0)
    };
    let count = |lanes: u32| lanes.checked_add(1).filter(|lanes| (1..=4).contains(lanes));
    let lane_mbps = mbps(word(8))?.min(mbps(word(16))?);
    let lanes = count(word(12))?.min(count(word(20))?);
    Some((lane_mbps, lanes as u8))
}

/// The USB device above the disk: the composite parent when the disk hangs
/// on one interface of it. None when a PCI device (an NVMe drive or a
/// Thunderbolt enclosure) or the tree's root comes first.
#[cfg(windows)]
fn usb_device(mut node: u32) -> Option<u32> {
    for _ in 0..8 {
        let id = device_id(node)?;
        if id.starts_with("USB\\") {
            if !id.contains("&MI_") {
                return Some(node);
            }
        } else if id.starts_with("PCI\\") || id.starts_with("ROOT\\") || id.starts_with("ACPI\\") {
            return None;
        }
        let mut parent = 0;
        if unsafe { CM_Get_Parent(&mut parent, node, 0) } != CR_SUCCESS || parent == node {
            return None;
        }
        node = parent;
    }
    None
}

#[cfg(windows)]
pub(super) fn device_id(node: u32) -> Option<String> {
    let mut id = [0u16; 512];
    if unsafe { CM_Get_Device_IDW(node, &mut id, 0) } != CR_SUCCESS {
        return None;
    }
    let end = id.iter().position(|&c| c == 0)?;
    Some(String::from_utf16_lossy(&id[..end]).to_ascii_uppercase())
}

#[cfg(windows)]
fn port(device: u32) -> Option<u32> {
    let mut value = [0u8; 4];
    let mut size = value.len() as u32;
    let mut kind = DEVPROPTYPE::default();
    let status = unsafe {
        CM_Get_DevNode_PropertyW(
            device,
            &ADDRESS,
            &mut kind,
            Some(value.as_mut_ptr()),
            &mut size,
            0,
        )
    };
    (status == CR_SUCCESS && size == 4 && kind == DEVPROP_TYPE_UINT32)
        .then(|| u32::from_le_bytes(value))
        .filter(|port| (1..=255).contains(port))
}

/// The hub's one interface path, null-terminated.
#[cfg(windows)]
fn hub_path(hub: u32) -> Option<Vec<u16>> {
    let mut id = [0u16; 512];
    if unsafe { CM_Get_Device_IDW(hub, &mut id, 0) } != CR_SUCCESS {
        return None;
    }
    let mut size = 0;
    if unsafe {
        CM_Get_Device_Interface_List_SizeW(
            &mut size,
            &HUB_INTERFACE,
            PCWSTR(id.as_ptr()),
            CM_GET_DEVICE_INTERFACE_LIST_PRESENT,
        )
    } != CR_SUCCESS
        || !(2..=32 * 1024).contains(&size)
    {
        return None;
    }
    let mut list = vec![0u16; size as usize];
    if unsafe {
        CM_Get_Device_Interface_ListW(
            &HUB_INTERFACE,
            PCWSTR(id.as_ptr()),
            &mut list,
            CM_GET_DEVICE_INTERFACE_LIST_PRESENT,
        )
    } != CR_SUCCESS
    {
        return None;
    }
    let mut paths = list.split(|&c| c == 0).filter(|path| !path.is_empty());
    let path = paths.next()?;
    // A hub with two interfaces would leave the port ambiguous.
    if paths.next().is_some() {
        return None;
    }
    Some(path.iter().copied().chain([0]).collect())
}

/// Read the connection answers. The first is
/// USB_NODE_CONNECTION_INFORMATION_EX: the device descriptor at 4, the speed
/// at 23, whether it is a hub at 24 and the connection status at 31.
#[cfg(any(windows, test))]
fn decode(connection: &[u8], v2: Option<&[u8]>) -> Option<UsbLink> {
    if connection.len() < CONNECTION_SIZE
        // bLength and bDescriptorType of a device descriptor.
        || connection[4..6] != [18, 1]
        || connection[24] != 0
        || u32::from_le_bytes(connection[31..35].try_into().ok()?) != 1
    {
        return None;
    }
    // USB_NODE_CONNECTION_INFORMATION_EX_V2_FLAGS: operating at SuperSpeed,
    // SuperSpeed capable, and the same two for SuperSpeedPlus.
    let flags = v2
        .filter(|v2| v2.len() >= CONNECTION_V2_SIZE)
        .and_then(|v2| v2[12..16].try_into().ok())
        .map(u32::from_le_bytes);
    let operating = flags.is_some_and(|flags| flags & 0b0101 != 0);
    let speed = match connection[23] {
        _ if operating => UsbSpeed::Super,
        0 => UsbSpeed::Low,
        1 => UsbSpeed::Full,
        2 => UsbSpeed::High,
        3 => UsbSpeed::Super,
        _ => return None,
    };
    Some(UsbLink {
        speed,
        super_speed_capable: flags.map(|flags| flags & 0b1111 != 0),
        super_speed_plus: flags.map(|flags| flags & 0b0100 != 0),
        super_speed_plus_capable: flags.map(|flags| flags & 0b1100 != 0),
        lane_mbps: None,
        lanes: None,
    })
}

#[cfg(test)]
pub(super) fn fuzz(data: &[u8]) {
    let (connection, v2) = data.split_at(data.len().min(CONNECTION_SIZE + 22));
    std::hint::black_box((decode(connection, None), decode(connection, Some(v2))));
    parse_hardware_id(&String::from_utf8_lossy(data));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn connection(speed: u8, hub: u8, status: u32) -> Vec<u8> {
        let mut data = vec![0u8; CONNECTION_SIZE + 22];
        data[4..6].copy_from_slice(&[18, 1]);
        data[23] = speed;
        data[24] = hub;
        data[31..35].copy_from_slice(&status.to_le_bytes());
        data
    }

    fn v2(flags: u32) -> Vec<u8> {
        let mut data = vec![0u8; CONNECTION_V2_SIZE];
        data[12..16].copy_from_slice(&flags.to_le_bytes());
        data
    }

    #[test]
    fn hardware_ids_give_vendor_product_and_release() {
        assert_eq!(
            parse_hardware_id(r"USB\VID_0bda&PID_9210&REV_F001"),
            Some(UsbDevice {
                vendor_id: 0x0bda,
                product_id: 0x9210,
                revision: Some(0xf001),
            })
        );
        assert_eq!(
            parse_hardware_id(r"USB\VID_152D&PID_0583")
                .unwrap()
                .revision,
            None
        );
        for id in [
            r"USB\ROOT_HUB30&VID8086&PID7A60",
            r"USB\VID_12&PID_9210",
            r"USB\Class_08&SubClass_06",
            r"SCSI\DiskRealtek_RTL9210",
        ] {
            assert!(parse_hardware_id(id).is_none(), "{id}");
        }
    }

    #[test]
    fn a_usb3_device_on_a_usb2_link_is_told_apart() {
        let slow = decode(&connection(2, 0, 1), Some(&v2(0b0010))).unwrap();
        assert_eq!(slow.speed, UsbSpeed::High);
        assert!(slow.slower_than_capable());
        let fast = decode(&connection(3, 0, 1), Some(&v2(0b0011))).unwrap();
        assert_eq!(fast.speed, UsbSpeed::Super);
        assert!(!fast.slower_than_capable());
        // SuperSpeedPlus alone still counts as operating at SuperSpeed.
        let plus = decode(&connection(2, 0, 1), Some(&v2(0b1100))).unwrap();
        assert_eq!(plus.speed, UsbSpeed::Super);
        let usb2 = decode(&connection(2, 0, 1), Some(&v2(0))).unwrap();
        assert_eq!(usb2.super_speed_capable, Some(false));
        assert!(!usb2.slower_than_capable());
    }

    #[test]
    fn super_speed_plus_is_told_apart_from_super_speed() {
        let gen1 = decode(&connection(3, 0, 1), Some(&v2(0b1011))).unwrap();
        assert_eq!(gen1.super_speed_plus, Some(false));
        assert!(gen1.slower_than_capable(), "a 10 Gbps device at 5 Gbps");
        let plus = decode(&connection(3, 0, 1), Some(&v2(0b1111))).unwrap();
        assert_eq!(plus.super_speed_plus, Some(true));
        assert!(!plus.slower_than_capable());
        assert_eq!(plus.total_mbps(), None, "no lanes yet");
        let usb3 = decode(&connection(3, 0, 1), Some(&v2(0b0011))).unwrap();
        assert!(!usb3.slower_than_capable());
    }

    fn speed(mantissa: u32, exponent: u32) -> u32 {
        mantissa << 16 | exponent << 4
    }

    fn super_speed_plus(rx: u32, rx_lanes: u32, tx: u32, tx_lanes: u32) -> Vec<u8> {
        [1, SUPER_SPEED_PLUS_SIZE as u32, rx, rx_lanes, tx, tx_lanes]
            .iter()
            .flat_map(|word| word.to_le_bytes())
            .collect()
    }

    #[test]
    fn lane_rates_and_counts_give_the_usb_3_2_modes() {
        // Gen 2x1, Gen 2x2 and Gen 1x2, the lane count stored minus one.
        assert_eq!(
            lanes(&super_speed_plus(speed(10, 3), 0, speed(10, 3), 0)),
            Some((10_000, 1))
        );
        assert_eq!(
            lanes(&super_speed_plus(speed(10, 3), 1, speed(10, 3), 1)),
            Some((10_000, 2))
        );
        assert_eq!(
            lanes(&super_speed_plus(speed(5000, 2), 1, speed(5, 3), 1)),
            Some((5_000, 2))
        );
        // The slower direction, and nothing for an empty or short answer.
        assert_eq!(
            lanes(&super_speed_plus(speed(10, 3), 1, speed(5, 3), 0)),
            Some((5_000, 1))
        );
        assert_eq!(lanes(&super_speed_plus(0, 0, speed(10, 3), 0)), None);
        assert_eq!(
            lanes(&super_speed_plus(speed(10, 3), 7, speed(10, 3), 0)),
            None
        );
        assert_eq!(lanes(&[0; 16]), None);
        let link = UsbLink {
            speed: UsbSpeed::Super,
            super_speed_capable: Some(true),
            super_speed_plus: Some(true),
            super_speed_plus_capable: Some(true),
            lane_mbps: Some(10_000),
            lanes: Some(2),
        };
        assert_eq!(link.total_mbps(), Some(20_000));
    }

    #[test]
    fn without_the_v2_answer_capability_is_unknown() {
        let link = decode(&connection(1, 0, 1), None).unwrap();
        assert_eq!(
            (link.speed, link.super_speed_capable),
            (UsbSpeed::Full, None)
        );
        assert!(!link.slower_than_capable());
        assert!(
            decode(&connection(2, 0, 1), Some(&[0; 8]))
                .unwrap()
                .super_speed_capable
                .is_none()
        );
    }

    #[test]
    fn hubs_absent_devices_and_odd_layouts_give_nothing() {
        assert!(decode(&connection(2, 1, 1), None).is_none());
        assert!(decode(&connection(2, 0, 0), None).is_none());
        assert!(decode(&connection(9, 0, 1), None).is_none());
        assert!(decode(&connection(2, 0, 1)[..34], None).is_none());
        let mut odd = connection(2, 0, 1);
        odd[4] = 9;
        assert!(decode(&odd, None).is_none());
    }
}
