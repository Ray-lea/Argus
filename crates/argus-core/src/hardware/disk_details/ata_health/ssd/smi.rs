//! Silicon Motion drives with the A0/A1/A9 SMART block. The same model
//! can ship with different controllers or a different life encoding.
use super::{AtaAttribute, Drive, MIB_32, Profile, normalized, raw};

/// These OEMs use raw A9 and 32 MiB F1/F2 counters (CrystalDiskInfo
/// IsSsdSiliconMotion). Require the firmware and the full attribute block.
const OEM: &[(&str, &str)] = &[
    ("SSD 1TB", "HPS2227P"),        // #974
    ("ROMSIA A400128G", "T0910A0"), // #1007
    ("SATA SSD", "U0409A0"),        // #1020
    ("TIGO SSD 120GB", "R0724A0"),  // #1094
];

fn oem_life(attribute: &AtaAttribute) -> Option<u8> {
    raw(attribute, 6)
        .filter(|value| *value <= 100)
        .map(|value| value as u8)
}

/// A few ADATA releases leave normalized A9 at 100 even after wear.
fn adata_life(attribute: &AtaAttribute) -> Option<u8> {
    if attribute.current == 100
        && let Some(value @ 1..=99) = oem_life(attribute)
    {
        return Some(value);
    }
    normalized(attribute)
}

pub(super) fn profile(drive: &Drive<'_>) -> Option<Profile> {
    let model = drive.model;
    let crucial = model.strip_prefix("CRUCIAL_").unwrap_or(model);
    let retail = [
        "ADATA SP550",
        "ADATA SU630",
        "ADATA SU635",
        "ADATA SU650",
        "ADATA SU655",
        "ADATA SU800",
        "ADATA SU900",
    ]
    .contains(&model)
        || model.starts_with("HP SSD S700 ")
        || crucial.strip_prefix("CT").is_some_and(|part| {
            let series = part.trim_start_matches(|c: char| c.is_ascii_digit());
            series.starts_with("BX100SSD") || series.starts_with("BX200SSD")
        });
    let oem = OEM
        .iter()
        .any(|&(name, rev)| model == name && drive.firmware.eq_ignore_ascii_case(rev));
    if !(retail || oem) || !drive.has(&[160, 161, 169]) {
        return None;
    }
    let mut result = Profile {
        life_ids: &[169],
        error_id: 160,
        ..Profile::standard(Some(MIB_32))
    };
    if oem {
        if !drive.has(&[163, 164, 165, 166, 167, 168, 241, 242, 245]) {
            return None;
        }
        result.life = oem_life;
    } else if [("ADATA SU800", "02K0S86D"), ("ADATA SU650", "XD0R024F")]
        .iter()
        .any(|&(name, rev)| model == name && drive.firmware.eq_ignore_ascii_case(rev))
    {
        result.life = adata_life;
    }
    Some(result)
}
