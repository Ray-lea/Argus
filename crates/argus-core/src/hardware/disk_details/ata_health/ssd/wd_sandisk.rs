//! WD and SanDisk SATA drives, including the distinct CloudSpeed layout.
use super::{Drive, GIB, Profile, raw};

pub(super) fn profile(drive: &Drive<'_>) -> Option<Profile> {
    let model = drive.model;
    // #1154: Lenovo G1001 (6S), not HP G1006. The normalized E9
    // is remaining life, while the two host counters are in GiB.
    if drive.matches(
        "SANDISK SD7TN6S256G1001",
        "X3561201",
        &[173, 174, 178, 180, 233, 234, 241, 242, 249],
    ) {
        return Some(Profile {
            life_ids: &[233],
            shutdown_ids: &[174],
            hours_bytes: 3,
            ..Profile::standard(Some(GIB))
        });
    }
    // #1064: CloudSpeed Gen II reports decimal GB in steps of 64 GB.
    // F5 is percent remaining. B2 has a different scale, E9 is NAND writes.
    if drive.matches(
        "SDLF1CRR-019T-1HA1",
        "ZR08RPA1",
        &[13, 178, 191, 192, 233, 241, 242, 245],
    ) {
        return Some(Profile {
            life_ids: &[245],
            hours_bytes: 3,
            error_ids: &[13],
            ..Profile::standard(Some(1_000_000_000))
        });
    }
    // #1010: the CZ880 reports the ATA name of an SSD PLUS. Other SSD PLUS
    // revisions use different controllers. Match the drive behind the bridge.
    let plus = drive.matches(
        "SANDISK SSD PLUS 240GB",
        "UF4304RL",
        &[165, 173, 230, 232, 233, 234, 241, 242],
    ) || drive.matches(
        // #1257: the 1 TB SATA revision also has the packed E6 wear bytes.
        "SANDISK SSD PLUS 1000GB",
        "UH4400RL",
        &[
            165, 166, 167, 168, 169, 173, 174, 230, 232, 233, 234, 241, 242, 244,
        ],
    );
    // #1093: Ultra Plus (Marvell 88SS9175) omits A5 and EA. E8 reports
    // reserved space, E9 counts NAND writes, F1/F2 count host GiB.
    let ultra_plus = drive.matches(
        "SANDISK SDSSDHP128G",
        "X2306RL",
        &[166, 167, 168, 169, 173, 174, 212, 230, 232, 233, 241, 242],
    );
    let wd_code = model.strip_prefix("WDC WDS").is_some_and(|part| {
        ["1B0", "2B0", "1G0", "2G0", "3G0", "5G0", "1R0", "2R0"]
            .iter()
            .any(|series| part.contains(series))
    });
    if plus
        || ultra_plus
        || wd_code
        || [
            "WDC WDBNCE",
            "WD BLUE SA510 ",
            "WD RED SA500 ",
            "WD GREEN 2.5 ",
            "WD GREEN M.2 ",
            "SANDISK SDSSDH3",
            "SANDISK SDSSDHII",
        ]
        .iter()
        .any(|prefix| model.starts_with(prefix))
    {
        let mut profile = Profile {
            life_ids: &[230],
            sandisk_marvell: plus || ultra_plus,
            // The second raw byte is the integer part of the percentage used.
            life: |a| raw(a, 2).map(|v| 100u8.saturating_sub((v >> 8) as u8)),
            shutdown_ids: &[174],
            ..Profile::standard(Some(GIB))
        };
        if ultra_plus {
            profile.hours_bytes = 3;
        }
        return Some(profile);
    }
    None
}
