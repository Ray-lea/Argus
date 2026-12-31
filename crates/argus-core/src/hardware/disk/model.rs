//! Some NVMe miniports expose a 16-byte SCSI product ID to the storage
//! descriptor but publish the longer model on the disk's own PnP node.
use windows::Win32::Devices::DeviceAndDriverInstallation::{
    CM_Get_Device_Interface_PropertyW, CM_LOCATE_DEVNODE_NORMAL, CM_Locate_DevNodeW, CR_SUCCESS,
    MAX_DEVICE_ID_LEN,
};
use windows::Win32::Devices::Properties::{
    DEVPKEY_Device_BusReportedDeviceDesc, DEVPKEY_Device_FriendlyName, DEVPKEY_Device_InstanceId,
    DEVPROP_TYPE_STRING, DEVPROPTYPE,
};
use windows::core::PCWSTR;

use super::DiskInfo;

pub(super) fn complete(info: &mut DiskInfo, path: &str) {
    if let Some(full) = resolve(info.bus, &info.model, info.size, || disk_node(path)) {
        info.reported_model = Some(std::mem::replace(&mut info.model, full));
    }
}

/// Re-locate the present instance from its interface. A DEVINST from an old
/// enumeration could belong to a different device after a hot plug.
fn disk_node(path: &str) -> Option<u32> {
    let path = crate::util::wide(path);
    let mut id = [0u16; MAX_DEVICE_ID_LEN as usize];
    let mut bytes = size_of_val(&id) as u32;
    let mut kind = DEVPROPTYPE::default();
    let status = unsafe {
        CM_Get_Device_Interface_PropertyW(
            PCWSTR(path.as_ptr()),
            &DEVPKEY_Device_InstanceId,
            &mut kind,
            Some(id.as_mut_ptr().cast()),
            &mut bytes,
            0,
        )
    };
    if status != CR_SUCCESS || kind != DEVPROP_TYPE_STRING || !bytes.is_multiple_of(2) {
        return None;
    }
    let id = id.get(..bytes as usize / 2)?;
    if id.len() < 2 || id.last() != Some(&0) || id[..id.len() - 1].contains(&0) {
        return None;
    }
    let mut node = 0;
    (unsafe { CM_Locate_DevNodeW(&mut node, PCWSTR(id.as_ptr()), CM_LOCATE_DEVNODE_NORMAL) }
        == CR_SUCCESS)
        .then_some(node)
}

pub(in crate::hardware) fn resolve(
    bus: &str,
    model: &str,
    size: u64,
    locate: impl FnOnce() -> Option<u32>,
) -> Option<String> {
    let product = without_bus(model);
    // The last byte is often a space trimmed from the descriptor.
    if bus != "nvme" || !product.is_ascii() || !(15..=16).contains(&product.len()) {
        return None;
    }
    let node = locate()?;
    [
        DEVPKEY_Device_BusReportedDeviceDesc,
        DEVPKEY_Device_FriendlyName,
    ]
    .iter()
    .filter_map(|key| super::controller::text(node, key))
    .find_map(|name| matching(product, &name, size))
}

fn without_bus(name: &str) -> &str {
    match name.split_once(' ') {
        Some((bus, rest)) if bus.eq_ignore_ascii_case("NVMe") => rest.trim_start_matches(' '),
        _ => name,
    }
}

/// Accept only an extension of the actual product, with a retail capacity.
/// A friendly name can be edited and may contain a class suffix or a user label.
fn matching(product: &str, name: &str, size: u64) -> Option<String> {
    if !name
        .bytes()
        .all(|c| c.is_ascii_alphanumeric() || b" .-+_()".contains(&c))
    {
        return None;
    }
    let clean = name.split_ascii_whitespace().collect::<Vec<_>>().join(" ");
    let mut model = without_bus(&clean);
    for suffix in [" SCSI Disk Device", " Disk Device"] {
        if let Some((prefix, tail)) =
            model.split_at_checked(model.len().saturating_sub(suffix.len()))
            && tail.eq_ignore_ascii_case(suffix)
        {
            model = prefix;
            break;
        }
    }
    // NVMe Identify Controller MN has 40 bytes.
    if model.len() > 40
        || model.len() <= product.len()
        || !model[..product.len()].eq_ignore_ascii_case(product)
    {
        return None;
    }
    let (start, unit) = model.split_at(model.len() - 2);
    let scale = if unit.eq_ignore_ascii_case("TB") {
        1_000_000_000_000
    } else if unit.eq_ignore_ascii_case("GB") {
        1_000_000_000
    } else {
        return None;
    };
    let (_, digits) = start.trim_end().rsplit_once(' ')?;
    if !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let capacity = digits.parse::<u64>().ok()?.checked_mul(scale)?;
    if capacity == 0 || (size != 0 && capacity.abs_diff(size) > capacity / 50) {
        return None;
    }
    Some(model.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    const DRIVE: &str = "NVMe Samsung SSD 970";
    const SIZE: u64 = 1_000_204_886_016;

    #[test]
    #[ignore = "reads present disk interface properties without opening any disks"]
    fn live_disk_nodes_match_setupdi() {
        let entries = super::super::discovery::enumerate_interfaces().unwrap();
        let mut names = 0;
        for entry in &entries {
            let node = disk_node(&entry.path).expect("present disk instance");
            assert_eq!(super::super::controller::of_disk(node), entry.controller);
            if super::super::controller::text(node, &DEVPKEY_Device_BusReportedDeviceDesc).is_some()
                || super::super::controller::text(node, &DEVPKEY_Device_FriendlyName).is_some()
            {
                names += 1;
            }
        }
        eprintln!("disk interfaces={} with PnP model={names}", entries.len());
    }

    #[test]
    fn a_longer_model_must_come_from_the_same_product_and_capacity() {
        let product = without_bus(DRIVE);
        for name in ["Samsung SSD 970 EVO Plus 1TB", "Samsung SSD 970 PRO 1TB"] {
            let pnp = format!("  Nvme   {name} SCSI Disk Device ");
            assert_eq!(matching(product, &pnp, SIZE).as_deref(), Some(name));
        }
        assert_eq!(
            matching(product, "SAMSUNG SSD 970 EVO Plus 500 GB", 500_107_862_016).as_deref(),
            Some("SAMSUNG SSD 970 EVO Plus 500 GB")
        );
        assert_eq!(
            matching("Contoso SSD 1234", "Contoso SSD 1234X 2TB", 0).as_deref(),
            Some("Contoso SSD 1234X 2TB")
        );
        for name in [
            DRIVE,
            "NVMe Samsung SSD 970 SCSI Disk Device",
            "Samsung SSD 990 EVO Plus 1TB",
            "Samsung SSD 970 EVO Plus 2TB",
            "Samsung SSD 970 EVO Plus 0GB",
            "Samsung SSD 970 EVO Plus 1TB (backup)",
            "Samsung SSD 970 EVO Plus 1TB\n",
            "Samsung SSD 970 /Backup 1TB",
            "Samsung SSD 970 EVO Plus 18446744073709TB",
            "Samsung SSD 970 very long unrelated name 1TB",
        ] {
            assert_eq!(matching(product, name, SIZE), None, "{name}");
        }
    }

    #[test]
    fn no_pnp_lookup_for_other_buses_or_complete_products() {
        for (bus, model) in [
            ("usb", DRIVE),
            ("raid", DRIVE),
            ("scsi", DRIVE),
            ("nvme", ""),
            ("nvme", "Samsung SSD 990 EVO Plus 1TB"),
            ("nvme", "Short SSD"),
        ] {
            assert_eq!(resolve(bus, model, SIZE, || unreachable!()), None);
        }
        assert_eq!(resolve("nvme", DRIVE, SIZE, || None), None);
    }
}
