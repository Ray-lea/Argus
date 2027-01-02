//! SATA families identified by the manufacturer's model string.
use super::{Drive, GIB, MIB_32, Profile, normalized, raw_life};

pub(super) fn micron(model: &str) -> Option<Profile> {
    let crucial = model.strip_prefix("CRUCIAL_").unwrap_or(model);
    if crucial.strip_prefix("CT").is_some_and(|part| {
        let series = part.trim_start_matches(|c: char| c.is_ascii_digit());
        [
            "MX100SSD", "MX200SSD", "MX300SSD", "MX500SSD", "BX300SSD", "BX500SSD", "M500SSD",
            "M550SSD",
        ]
        .iter()
        .any(|prefix| series.starts_with(prefix))
    }) || [
        "MICRON_1100_",
        "MICRON 1100 SATA ",
        "MICRON_1300_",
        "MICRON_M500_",
        "MICRON_M600_",
        "MICRON_5100_",
        "MICRON_5200_",
        "MICRON_5210_",
        "MICRON_5300_",
        "MICRON_5300HC_",
        "MICRON_5400_",
    ]
    .iter()
    .any(|prefix| model.starts_with(prefix))
    {
        // These Micron families expose host writes but no total host reads.
        return Some(Profile {
            life_ids: &[202],
            shutdown_ids: &[174],
            write_ids: &[246],
            read_ids: &[],
            ..Profile::standard(Some(512))
        });
    }
    None
}

pub(super) fn intel(drive: &Drive<'_>) -> Option<Profile> {
    // #1099, #1215: HPE's eight-attribute layout puts life in normalized
    // AD. Host totals come from Device Statistics when available.
    let hpe = &[1, 5, 9, 173, 175, 180, 194, 196];
    if drive.matches("MK0800GCTZB", "5DV1HPG4", hpe)
        || drive.matches("VK0480GDJXV", "4IWVHPG1", hpe)
    {
        return Some(Profile {
            life_ids: &[173],
            shutdown_ids: &[],
            write_ids: &[],
            read_ids: &[],
            statistics: true,
            ..Profile::standard(None)
        });
    }
    let model = drive.model;
    // #1191: Intel OEM. Restrict the BF family to the reported
    // firmware and layout. The upper bytes of 09 contain milliseconds.
    if drive.matches(
        "INTEL SSDSC2BF180A4H",
        "LH6I",
        &[174, 190, 225, 232, 233, 241, 242, 249],
    ) || model
        .strip_prefix("INTEL ")
        .or_else(|| model.strip_prefix("SOLIDIGM "))
        .is_some_and(|part| {
            [
                "SSDSC2BB", "SSDSC2BP", "SSDSC2BX", "SSDSC2BA", "SSDSC2BW", "SSDSC2CW", "SSDSC2CT",
                "SSDSC2KB", "SSDSC2KG", "SSDSCKKB", "SSDSCKKG", "SSDSC2KW", "SSDSCKKW", "SSDSA2MH",
                "SSDSA2M", "SSDSA2CT", "SSDSC2MH", "SSDMCEAC", "SSDMCEAW",
            ]
            .iter()
            .any(|prefix| part.starts_with(prefix))
        })
    {
        return Some(Profile {
            life_ids: &[233],
            shutdown_ids: &[174, 192],
            spare_id: Some(232),
            write_ids: &[241, 225],
            ..Profile::standard(Some(MIB_32))
        });
    }
    None
}

pub(super) fn kingston(model: &str, firmware: &str) -> Option<Profile> {
    let part = model.strip_prefix("KINGSTON ")?;
    if part.starts_with("SA400S37") || part.starts_with("SA400M8") {
        return Some(Profile {
            life: if firmware.starts_with("03070009") {
                normalized
            } else {
                raw_life
            },
            ..Profile::standard(Some(GIB))
        });
    }
    if part.starts_with("SKC600") {
        return Some(Profile {
            error_ids: &[160],
            ..Profile::standard(Some(MIB_32))
        });
    }
    if ["SKC400", "SKC310", "SHSS", "SEDC500"]
        .iter()
        .any(|prefix| part.starts_with(prefix))
    {
        return Some(Profile::standard(Some(GIB)));
    }
    if part.starts_with("SUV400") || part.starts_with("SUV500") {
        return Some(Profile {
            shutdown_ids: &[174],
            ..Profile::standard(Some(GIB))
        });
    }
    None
}

pub(super) fn other_brands(drive: &Drive<'_>) -> Option<Profile> {
    let model = drive.model;
    // #1276: the SP900 reports remaining life in normalized E7 (raw zero).
    // The high two bytes of 09 contain sub-hour data, AE counts power loss.
    if drive.matches(
        "ADATA SP900",
        "5.0.7b",
        &[9, 12, 171, 172, 174, 177, 187, 230, 231, 233, 234, 241, 242],
    ) {
        return Some(Profile {
            shutdown_ids: &[174],
            ..Profile::standard(Some(GIB))
        });
    }
    // #1286: CrystalDiskInfo counts GiB and shows no life. A9 stays at zero.
    if drive.matches(
        "SCCTS-602-128G SSD",
        "V4.7",
        &[
            161, 164, 165, 166, 167, 169, 176, 177, 178, 192, 241, 242, 246, 248, 254,
        ],
    ) {
        return Some(Profile {
            life_ids: &[],
            ..Profile::standard(Some(GIB))
        });
    }
    // #996, #1356: CrystalDiskInfo's Realtek signature, distinct from SMI's
    // A0/A1. F9 and FA hold NAND writes.
    if [("CF500 256GB TLC", "VG110018"), ("LENOVO PSSD", "VE1R910F")]
        .iter()
        .any(|(name, rev)| drive.matches(name, rev, &[169, 174, 241, 242, 250]))
        && drive
            .attributes
            .iter()
            .take(10)
            .map(|a| a.id)
            .eq([1, 5, 9, 12, 161, 162, 163, 164, 166, 167])
    {
        return Some(Profile {
            life_ids: &[169],
            shutdown_ids: &[174],
            ..Profile::standard(Some(GIB))
        });
    }
    if model.strip_prefix("PLEXTOR PX-").is_some_and(|part| {
        let series = part.trim_start_matches(|c: char| c.is_ascii_digit());
        ["M3", "M5", "M6", "M7VC", "M8VC", "S2G"]
            .iter()
            .any(|prefix| series.starts_with(prefix))
    }) {
        return Some(Profile {
            life_ids: &[232],
            shutdown_ids: &[],
            ..Profile::standard(Some(MIB_32))
        });
    }
    // #1189: HK4R, host I/O in 32 MiB, not sectors.
    if drive.matches(
        "TOSHIBA THNSN8960PCSE",
        "8EET6101",
        &[167, 168, 169, 173, 174, 241, 242, 243, 249],
    ) || [
        "TOSHIBA-TR150",
        "TOSHIBA-TR200",
        "TOSHIBA TR150",
        "TOSHIBA TR200",
        "TOSHIBA TL100",
        "TOSHIBA THNSNC",
        "TOSHIBA THNSNJ",
        "TOSHIBA THNSNK",
        "TOSHIBA KSG60",
        "KIOXIA-EXCERIA SATA SSD",
    ]
    .iter()
    .any(|prefix| model.starts_with(prefix))
    {
        return Some(Profile {
            life_ids: &[173],
            // Toshiba/Kioxia encode remaining life as 100..200.
            life: |a| a.current.checked_sub(100).filter(|v| *v <= 100),
            ..Profile::standard(Some(MIB_32))
        });
    }
    // Hynix generations use different host-counter units.
    // #1042: HPG0 F1/F2 match whole GiB in the ATA device statistics.
    // The available samples agree on both representations of E7.
    if drive.matches(
        "VK1920GFLKL",
        "HPG0",
        &[173, 174, 175, 180, 204, 231, 234, 241, 242, 250],
    ) {
        return Some(Profile {
            life: |a| normalized(a).filter(|&v| raw_life(a) == Some(v)),
            shutdown_ids: &[174],
            ..Profile::standard(Some(GIB))
        });
    }
    let hynix = || Profile {
        life_ids: &[233, 231],
        shutdown_ids: &[174],
        ..Profile::standard(None)
    };
    if model.starts_with("SHGS31-") || model.starts_with("SK HYNIX GOLD S31 ") {
        return Some(hynix());
    }
    if [
        "SK HYNIX SC311 ",
        "SK HYNIX SC401 ",
        "SKHYNIX SC311 ",
        "SKHYNIX SC401 ",
    ]
    .iter()
    .any(|prefix| model.starts_with(prefix))
        || model.starts_with("HFS") && model.contains("G32TNF-N3A0A")
    {
        return Some(Profile {
            life: raw_life,
            ..hynix()
        });
    }
    if model.starts_with("SEAGATE BARRACUDA ") && model.contains("SSD ZA")
        || model.starts_with("SEAGATE IRONWOLF ZA")
        || model.starts_with("SEAGATE IRONWOLFPRO ZA")
        || model.starts_with("ZA") && (model.ends_with("CM10002") || model.ends_with("CM10003"))
    {
        return Some(Profile {
            life: raw_life,
            shutdown_ids: &[192, 174],
            ..Profile::standard(Some(GIB))
        });
    }
    None
}
