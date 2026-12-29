//! Board-specific voltage dividers and temperature wiring. A chip ID
//! alone never identifies a connector, voltage rail or temperature source.
pub(super) mod gigabyte;
mod strix_x670e;

use super::{BoardMetric, valid};
use windows::core::{PCWSTR, w};

pub(super) enum Model {
    StrixX670eA,
}

impl Model {
    pub(super) fn metrics(&self, read: impl Fn(u16) -> Option<u8>) -> Vec<BoardMetric> {
        match self {
            Self::StrixX670eA => strix_x670e::board_metrics(read),
        }
    }
}

pub(super) fn detect(chip: u16) -> Option<Model> {
    if chip != 0xd802 {
        return None;
    }
    let (vendor, product) = identity()?;
    strix_x670e::matches_board(Some(&vendor), Some(&product)).then_some(Model::StrixX670eA)
}

fn identity() -> Option<(String, String)> {
    use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
    let read = |name: PCWSTR| -> Option<String> {
        let mut data = [0u16; 256];
        let mut bytes = std::mem::size_of_val(&data) as u32;
        unsafe {
            RegGetValueW(
                HKEY_LOCAL_MACHINE,
                w!(r"HARDWARE\DESCRIPTION\System\BIOS"),
                name,
                RRF_RT_REG_SZ,
                None,
                Some(data.as_mut_ptr().cast()),
                Some(&mut bytes),
            )
        }
        .ok()
        .ok()?;
        let end = data.iter().position(|v| *v == 0)?;
        Some(String::from_utf16_lossy(&data[..end]))
    };
    Some((
        read(w!("BaseBoardManufacturer"))?,
        read(w!("BaseBoardProduct"))?,
    ))
}
