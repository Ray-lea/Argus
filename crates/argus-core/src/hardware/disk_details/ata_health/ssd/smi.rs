//! Drives with the Silicon Motion A0/A1/A9 SMART layout. The same model
//! can ship with different controllers or a different life encoding.
use super::{AtaAttribute, Drive, MIB_32, Profile, normalized, raw};

/// These OEMs use raw A9 and 32 MiB F1/F2 counters (CrystalDiskInfo
/// IsSsdSiliconMotion). Require the firmware and the full attribute block.
const OEM: &[(&str, &str)] = &[
    ("SSD 1TB", "HPS2227P"),           // #974
    ("ROMSIA A400128G", "T0910A0"),    // #1007
    ("SATA SSD", "U0409A0"),           // #1020
    ("TIGO SSD 120GB", "R0724A0"),     // #1094
    ("TEAM T253X6002T", "U0817A0"),    // #1186
    ("NETAC SSD 512GB", "HCS2426H"),   // #1214
    ("NETAC SSD 256GB", "U0430A0"),    // #1258
    ("M.2 SSD 1TB", "V1021B0"),        // #1289
    ("KINGBANK KP330", "X0806A0"),     // #1304
    ("Q600S 512GB", "X0122A0"),        // #1339
    (SP580, "XA003R17"),               // #1365
    ("HP SSD S650 1920GB", "W0419B0"), // #1384
];

const SP580: &str = "ADATA SP580";

/// Drives in CrystalDiskInfo's attribute order without NAND writes (F5).
struct WithoutNand {
    model: &'static str,
    firmware: &'static str,
    prefix: &'static [u8],
    life_ids: &'static [u8],
}

const ORDERED: &[u8] = &[
    1, 5, 9, 12, 160, 161, 163, 164, 165, 166, 167, 168, 169, 175, 176, 177, 178, 181, 182, 192,
];

const WITHOUT_NAND: &[WithoutNand] = &[
    // #1121
    WithoutNand {
        model: "GREAT WALL GW500 240GB",
        firmware: "HP3C09B3",
        prefix: ORDERED,
        life_ids: &[169],
    },
    // #1335
    WithoutNand {
        model: "GREAT WALL T30 512GB",
        firmware: "HP3C09B8",
        prefix: ORDERED,
        life_ids: &[169],
    },
    // #1332: A9 is still 100 after an average of 137 erases, and the rated
    // count (A8) is zero, so A9 does not follow wear on this firmware.
    WithoutNand {
        model: "TECLAST 512GB SSD",
        firmware: "HT3414B2",
        prefix: ORDERED,
        life_ids: &[],
    },
    // #1372: a new drive whose rated count (A8) is zero. Other SL500
    // releases named HP* keep A9 at 100 after up to 37 average erases.
    WithoutNand {
        model: "COLORFUL SL500 512GB",
        firmware: "HP5A21A7",
        prefix: ORDERED,
        life_ids: &[],
    },
    // #1287: no A9 at all. CrystalDiskInfo shows no life either.
    WithoutNand {
        model: "FASPEED K5-240G",
        firmware: "02000007",
        prefix: &[
            1, 5, 9, 12, 160, 161, 163, 164, 165, 166, 167, 172, 173, 192,
        ],
        life_ids: &[],
    },
];

fn without_nand(drive: &Drive<'_>) -> Option<Profile> {
    WITHOUT_NAND
        .iter()
        .find(|known| {
            drive.matches(known.model, known.firmware, &[241, 242])
                && drive
                    .attributes
                    .iter()
                    .take(known.prefix.len())
                    .map(|a| a.id)
                    .eq(known.prefix.iter().copied())
        })
        .map(|known| Profile {
            life_ids: known.life_ids,
            life: oem_life,
            error_ids: &[160],
            ..Profile::standard(Some(MIB_32))
        })
}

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
    // #1200: the USB firmware repeats the initial bad block count (A3)
    // in 05, A0, BB and C4. Keep these raw; none is verified as a count
    // of uncorrectable host I/O errors. F1/F2 are in 32 MiB, not GiB.
    if drive.matches(
        "FANXIANG FF952 512GB",
        "X0329B00",
        &[
            160, 161, 163, 164, 165, 166, 167, 168, 169, 218, 231, 233, 241, 242, 244, 245, 246,
        ],
    ) {
        return Some(Profile {
            life_ids: &[169],
            life: oem_life,
            error_ids: &[],
            ..Profile::standard(Some(MIB_32))
        });
    }
    if let Some(profile) = without_nand(drive) {
        return Some(profile);
    }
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
    let oem = OEM.iter().any(|&(name, rev)| {
        drive.matches(name, rev, &[163, 164, 165, 166, 167, 168, 241, 242, 245])
    });
    if !(retail || oem) || !drive.has(&[160, 161, 169]) {
        return None;
    }
    let mut result = Profile {
        life_ids: &[169],
        error_ids: &[160],
        ..Profile::standard(Some(MIB_32))
    };
    if oem {
        result.life = oem_life;
        // #1365: A0 repeats the reallocated count (05), so it is not a
        // separate count of uncorrectable errors.
        if model == SP580 {
            result.error_ids = &[];
        }
    } else if [
        ("ADATA SU800", "02K0S86D"),
        ("ADATA SU650", "XD0R024F"),
        // Public reports: raw A9 is 99 after 40 and 45 average erases.
        ("ADATA SU650", "XA003R17"),
    ]
    .iter()
    .any(|&(name, rev)| model == name && drive.firmware.eq_ignore_ascii_case(rev))
    {
        result.life = adata_life;
    }
    Some(result)
}
