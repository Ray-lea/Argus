//! Mounted fixed volumes and their capacity, for the space checks.
use serde::{Deserialize, Serialize};

/// One mounted fixed volume with its capacity.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct VolumeSpace {
    /// The drive letter with its colon, as `C:`.
    pub letter: String,
    pub total_bytes: u64,
    pub free_bytes: u64,
}

/// Lists the fixed local volumes that have a drive letter.
pub fn list_volumes() -> Vec<VolumeSpace> {
    #[cfg(windows)]
    {
        windows_volumes()
    }
    #[cfg(not(windows))]
    {
        Vec::new()
    }
}

#[cfg(windows)]
fn windows_volumes() -> Vec<VolumeSpace> {
    use windows::Win32::Storage::FileSystem::{
        GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives,
    };
    use windows::Win32::System::WindowsProgramming::DRIVE_FIXED;
    use windows::core::PCWSTR;
    let mask = unsafe { GetLogicalDrives() };
    let mut volumes = Vec::new();
    for bit in 0..26u32 {
        if mask & (1 << bit) == 0 {
            continue;
        }
        let letter = (b'A' + bit as u8) as char;
        let root = format!("{letter}:\\");
        let wide: Vec<u16> = root.encode_utf16().chain(std::iter::once(0)).collect();
        if unsafe { GetDriveTypeW(PCWSTR(wide.as_ptr())) } != DRIVE_FIXED {
            continue;
        }
        let mut free_available = 0u64;
        let mut total = 0u64;
        if unsafe {
            GetDiskFreeSpaceExW(
                PCWSTR(wide.as_ptr()),
                Some(&mut free_available),
                Some(&mut total),
                None,
            )
        }
        .is_err()
        {
            continue;
        }
        if total == 0 {
            continue;
        }
        volumes.push(VolumeSpace {
            letter: format!("{letter}:"),
            total_bytes: total,
            free_bytes: free_available,
        });
    }
    volumes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn volumes_have_letter_colons_and_sane_capacity() {
        for volume in list_volumes() {
            assert_eq!(volume.letter.len(), 2, "{}", volume.letter);
            assert!(volume.letter.ends_with(':'), "{}", volume.letter);
            assert!(volume.total_bytes > 0);
            assert!(volume.free_bytes <= volume.total_bytes);
        }
    }

    #[test]
    fn volume_space_round_trips_through_json() {
        let volume = VolumeSpace {
            letter: "C:".into(),
            total_bytes: 1000,
            free_bytes: 400,
        };
        let json = serde_json::to_value(&volume).unwrap();
        assert_eq!(json["letter"], "C:");
        assert_eq!(json["totalBytes"], 1000);
        assert_eq!(json["freeBytes"], 400);
        let back: VolumeSpace = serde_json::from_value(json).unwrap();
        assert_eq!(back, volume);
    }
}
