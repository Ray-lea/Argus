//! WD and SanDisk SATA drives, including the distinct CloudSpeed layout.
use super::{Drive, GIB, Profile, raw};

pub(super) fn profile(drive: &Drive<'_>) -> Option<Profile> {
    let model = drive.model;
    // #1064: CloudSpeed Gen II reports decimal GB in steps of 64 GB.
    // F5 is percent remaining. B2 has a different scale, E9 is NAND writes.
    if model == "SDLF1CRR-019T-1HA1"
        && drive.firmware.eq_ignore_ascii_case("ZR08RPA1")
        && drive.has(&[13, 178, 191, 192, 233, 241, 242, 245])
    {
        return Some(Profile {
            life_ids: &[245],
            hours_bytes: 3,
            error_id: 13,
            ..Profile::standard(Some(1_000_000_000))
        });
    }
    // #1010: the CZ880 reports the ATA name of an SSD PLUS. Other SSD PLUS
    // revisions use different controllers. Match the drive behind the bridge.
    let plus = model == "SANDISK SSD PLUS 240GB"
        && drive.firmware.eq_ignore_ascii_case("UF4304RL")
        && drive.has(&[165, 173, 230, 232, 233, 234, 241, 242]);
    let wd_code = model.strip_prefix("WDC WDS").is_some_and(|part| {
        ["1B0", "2B0", "1G0", "2G0", "3G0", "5G0", "1R0", "2R0"]
            .iter()
            .any(|series| part.contains(series))
    });
    if plus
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
        return Some(Profile {
            life_ids: &[230],
            // The second raw byte is the integer part of the percentage used.
            life: |a| raw(a, 2).map(|v| 100u8.saturating_sub((v >> 8) as u8)),
            shutdown_ids: &[174],
            ..Profile::standard(Some(GIB))
        });
    }
    None
}
