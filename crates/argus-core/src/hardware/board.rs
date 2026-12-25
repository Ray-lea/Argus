//! The motherboard's model and firmware version, for reports about hardware
//! support. Read by name from what Windows copied out of SMBIOS: serial
//! numbers, asset tags and the UUID are not asked for.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct BoardIdentity {
    pub manufacturer: Option<String>,
    pub product: Option<String>,
    pub bios: Option<String>,
}

#[cfg(windows)]
pub fn board_identity() -> BoardIdentity {
    use super::registry::reg_string;
    use windows::core::w;
    let key = w!(r"HARDWARE\DESCRIPTION\System\BIOS");
    let read = |value| reg_string(key, value).filter(|text| !text.is_empty());
    BoardIdentity {
        manufacturer: read(w!("BaseBoardManufacturer")),
        product: read(w!("BaseBoardProduct")),
        bios: read(w!("BIOSVersion")),
    }
}
