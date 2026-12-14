//! Read-only diagnosis of the package bound to a failed PawnIO device.
//! Never select a package by enumerating FileRepository or by trusting ImagePath.
use std::path::{Path, PathBuf};

use windows::Win32::Devices::DeviceAndDriverInstallation::{
    CM_Get_DevNode_PropertyW, CM_MapCrToWin32Err, CR_SUCCESS, SetupGetInfDriverStoreLocationW,
};
use windows::Win32::Devices::Properties::{
    DEVPKEY_Device_DriverInfPath, DEVPROP_TYPE_STRING, DEVPROPTYPE,
};
use windows::core::PCWSTR;

use super::probe::{self, Inspection, PinnedImage};
use super::{device, legacy};
use crate::util::{Result, wide, win};

#[derive(Debug)]
pub(super) struct BoundPackage {
    pub(super) published_inf: String,
    pub(super) missing_sys: bool,
}

/// Only collected around an explicit install, never during sampling or a ready check.
pub(super) fn snapshot() -> String {
    let registration = legacy::registration();
    let pnp = device::inspect();
    let package = pnp
        .as_ref()
        .ok()
        .and_then(device::State::single_node)
        .map(inspect);
    format!("uninstall={registration:?}, pnp={pnp:?}, package={package:?}")
}

fn published_inf(value: &[u16]) -> Option<String> {
    let name = String::from_utf16(value.strip_suffix(&[0])?)
        .ok()?
        .to_ascii_lowercase();
    let number = name.strip_prefix("oem")?.strip_suffix(".inf")?;
    (!number.is_empty() && number.bytes().all(|b| b.is_ascii_digit())).then_some(name)
}

fn store_image(inf: &Path, windows: &Path) -> Option<PathBuf> {
    let folder = inf.parent()?;
    let root = windows.join(r"System32\DriverStore\FileRepository");
    if !inf.file_name()?.eq_ignore_ascii_case("pawnio.inf")
        || crate::security::path_relation(folder.parent()?, &root) != Some(false)
    {
        return None;
    }
    let name = folder.file_name()?.to_str()?.to_ascii_lowercase();
    let suffix = name.strip_prefix("pawnio.inf_amd64_")?;
    (!suffix.is_empty() && suffix.bytes().all(|b| b.is_ascii_hexdigit()))
        .then(|| folder.join("PawnIO.sys"))
}

pub(super) fn inspect(node: u32) -> Result<BoundPackage> {
    let mut value = [0u16; 64];
    let mut size = size_of_val(&value) as u32;
    let mut kind = DEVPROPTYPE::default();
    let status = unsafe {
        CM_Get_DevNode_PropertyW(
            node,
            &DEVPKEY_Device_DriverInfPath,
            &mut kind,
            Some(value.as_mut_ptr().cast()),
            &mut size,
            0,
        )
    };
    if status != CR_SUCCESS {
        return Err(unsafe { CM_MapCrToWin32Err(status, 31) });
    }
    if kind != DEVPROP_TYPE_STRING || !size.is_multiple_of(2) {
        return Err(13);
    }
    let published_inf = value
        .get(..size as usize / 2)
        .and_then(published_inf)
        .ok_or(13u32)?;
    let windows = probe::windows_dir()?;
    let installed = windows.join("INF").join(&published_inf);
    let mut location = [0u16; 260];
    unsafe {
        SetupGetInfDriverStoreLocationW(
            PCWSTR(wide(&installed.to_string_lossy()).as_ptr()),
            None,
            PCWSTR::null(),
            &mut location,
            None,
        )
    }
    .map_err(win)?;
    let end = location.iter().position(|v| *v == 0).ok_or(13u32)?;
    let path = String::from_utf16(&location[..end]).map_err(|_| 13u32)?;
    let image = store_image(Path::new(&path), &windows).ok_or(13u32)?;
    let mut trace = Inspection::default();
    let pins = probe::pin_image(&image, &windows, &probe::program_files()?, &mut trace)?;
    // A missing ancestor or an access error isn't proof of a missing payload.
    let missing_sys =
        matches!(pins, PinnedImage::Missing) && trace.failed_path.as_deref() == Some(&image);
    Ok(BoundPackage {
        published_inf,
        missing_sys,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_only_published_inf_names_and_direct_pawnio_packages() {
        assert_eq!(
            published_inf(&wide("OEM53.INF")).as_deref(),
            Some("oem53.inf")
        );
        for name in [
            "oem.inf",
            "oem1.inf\0other",
            r"..\oem1.inf",
            "oem+1.inf",
            "driver.inf",
        ] {
            assert_eq!(published_inf(&wide(name)), None);
        }
        let windows = Path::new(r"C:\Windows");
        let root = windows.join(r"System32\DriverStore\FileRepository");
        let dir = root.join("pawnio.inf_amd64_a0b1");
        assert_eq!(
            store_image(&dir.join("PawnIO.inf"), windows),
            Some(dir.join("PawnIO.sys"))
        );
        for path in [
            dir.join("other.inf"),
            root.join(r"other.inf_amd64_123\pawnio.inf"),
            root.join(r"pawnio.inf_amd64_123\extra\pawnio.inf"),
            windows.join(r"pawnio.inf_amd64_123\pawnio.inf"),
        ] {
            assert_eq!(store_image(&path, windows), None);
        }
    }
}
