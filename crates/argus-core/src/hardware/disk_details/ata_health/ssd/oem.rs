//! Drives of many brands around one controller. The same name may cover
//! several controllers, so a drive needs a known name, the controller's own
//! attributes and, where a name alone says too little, its firmware.
//! Sources: docs/architecture/core/disk-details.md, "ATA 健康数据".
use super::{Drive, GIB, MIB_32, Profile, raw_life};

/// `@` stands for a capacity: digits, then G, GB, T, TB or nothing.
fn is(pattern: &str, model: &str) -> bool {
    let Some((head, tail)) = pattern.split_once('@') else {
        return pattern == model;
    };
    let Some(rest) = model.strip_prefix(head) else {
        return false;
    };
    let digits = rest.trim_start_matches(|c: char| c.is_ascii_digit());
    digits.len() < rest.len()
        && ["GB", "G", "TB", "T", ""]
            .iter()
            .any(|unit| digits.strip_prefix(unit) == Some(tail))
}

fn any(patterns: &[&str], model: &str) -> bool {
    patterns.iter().any(|pattern| is(pattern, model))
}

fn begins(firmware: &str, prefixes: &[&str]) -> bool {
    prefixes.iter().any(|prefix| firmware.starts_with(prefix))
}

/// Maxio MAS0902 and MAS1102: smartmontools' variants 2 and 3, which count
/// host traffic alike.
const MAXIO: &[&str] = &[
    "@ SSD",
    "ACER SSD SA100 @",
    "FANXIANG S101 @",
    "FORESEE @ SSD",
    "HP SSD S600 @",
    "HS-SSD-E100 @",
    "HS-SSD-E100N @",
    "LEXAR @ SSD",
    "LEXAR SSD NQ100 @",
    "MT-@",
    "P3-@",
    "PATRIOT BURST ELITE @",
    "PNY @ SATA SSD",
    "SPCC SOLID STATE DISK",
    "SSDPR-CX400-@-G2",
    "V SERIES SATA SSD @",
    "VERBATIM VI550 S3",
    "VERBATIM VI560 S3",
    "VERBATIM VI560 SATA III M.2 SSD",
];
const MAXIO_FIRMWARE: &[&str] = &[
    "030FAA20", "031FAA20", "J00FAE20", "H19", "H2209", "H2212", "SN073", "SN089", "SN094",
    "SN118", "SN119", "SN125", "SN131", "SN141", "SN159", "SN195", "SN207", "SN81", "V1.2.7",
];

/// Phison S10 and S11 under names that say enough.
const PHISON: &[&str] = &[
    "CORSAIR FORCE LE SSD",
    "CORSAIR FORCE LE200 SSD",
    "CUBEX CS500 @",
    "DGSR2@P13T",
    "FOXLINE FLSSD@X5SE",
    "GIGABYTE GP-GSTFS31@NTD",
    "GOODRAM IRIDIUM PRO",
    "HOODISK SSD",
    "IR-SSDPR-S25A-@",
    "IRP-SSDPR-S25C-@",
    "MSI S270 @",
    "PATRIOT BLAST",
    "PATRIOT BLAZE",
    "PATRIOT BURST",
    "PATRIOT BURST @",
    "PATRIOT FLARE",
    "PATRIOT IGNITE",
    "PNY CS1311 @ SSD",
    "PNY CS2211 @ SSD",
    "PNY CS900 @ SSD",
    "PNY ELITE PSSD",
    "SSD SMARTBUY @",
    "SSDPR-CX400-@",
    "TEAM L3 EVO SSD @",
];
/// Names that Phison's own firmware versions must confirm.
const PHISON_BY_FIRMWARE: &[&str] = &[
    "GIGASTONE SSD",
    "GOODRAM",
    "INTENSO",
    "INTENSO SATA III SSD",
    "KINGMAX SATA SSD @",
    "SATA SSD",
    "SPCC SOLID STATE DISK",
    "SSDPR-CX400-@-G2",
];

/// Such as `SBFM61.3` and `S9FM02.1`.
fn phison_firmware(firmware: &str) -> bool {
    let [b'S', series, b'F', b'D' | b'M', _, _, b'.', minor] = firmware.as_bytes() else {
        return false;
    };
    matches!(series, b'8' | b'9' | b'A' | b'B' | b'H') && minor.is_ascii_digit()
}

/// `model` in capitals with single spaces.
pub(super) fn profile(drive: &Drive<'_>) -> Option<Profile> {
    let has = |ids: &[u8]| drive.has(ids);
    let model = drive.model;
    let firmware = drive.firmware.to_ascii_uppercase();
    // Silicon Motion's block of attributes, which shares 167 to 169.
    if has(&[160]) || has(&[161]) {
        return None;
    }
    // #1063 and #1311 lack A7. E7 reports remaining life. Nobody has
    // confirmed the F1/F2 unit of the 2 TB XT. The Active release counts
    // sectors: its D0 (average erases) rules out 32 MiB and GiB.
    // #1364: the 1 TB XT counts sectors too, as CrystalDiskInfo shows.
    let unit = match (model, firmware.as_str()) {
        ("ZHITAI SC001 XT 2000GB", "ZTA02001") => Some(None),
        ("ZHITAI SC001 XT 1000GB", "ZTA02002") => Some(Some(512)),
        ("ZHITAI SC001 ACTIVE 1TB SSD", "ZT014200") => Some(Some(512)),
        _ => None,
    };
    if let Some(unit) = unit
        && !has(&[167])
        && has(&[168, 169, 170, 173, 190, 206, 207, 208, 231, 233, 234])
    {
        return Some(Profile::standard(unit));
    }
    if has(&[167, 168, 169, 231]) {
        // #1198: both the S100Pro and the SN15628 S101 count whole GiB.
        // #1336: smartmontools' variant 2, which has no NAND sectors (E9/EA).
        if [
            ("FANXIANG S100PRO 1TB", "SN15628"),
            ("ACER SSD RE100 2.5 512GB", "SN21803"),
        ]
        .iter()
        .any(|(name, rev)| drive.matches(name, rev, &[173, 177, 192, 206, 207, 208, 241, 242, 245]))
        {
            return Some(Profile::standard(Some(GIB)));
        }
        // #1131: Maxio variant 1. E9/EA count NAND sectors, F1/F2 host
        // sectors. E7's raw value counts wear, its current value life left.
        if drive.matches(
            "HKVSN HS-SSD-E200PRO/PLP/1024G",
            "A10XEK15",
            &[173, 180, 192, 206, 207, 208, 233, 234, 241, 242],
        ) {
            return Some(Profile::standard(Some(512)));
        }
        // The original SC001 layout reports sectors.
        if any(&["ZHITAI SC001 ACTIVE @ SSD", "ZHITAI SC001 XT @"], model) {
            return Some(Profile::standard(Some(512)));
        }
        if any(MAXIO, model) && begins(&firmware, MAXIO_FIRMWARE) {
            // CrystalDiskInfo counts Lexar's SN0 releases in another unit.
            let unit =
                (!(model.starts_with("LEXAR") && firmware.starts_with("SN0"))).then_some(GIB);
            return Some(Profile::standard(unit));
        }
        // An older variant whose counters nobody has confirmed.
        if any(&["NT-@", "P3-@"], model) && begins(&firmware, &["S180718Z", "T18"]) {
            return Some(Profile::standard(None));
        }
    }
    // #1196: SN14546 reports host GiB but no remaining-life attribute.
    if !has(&[231])
        && drive.matches(
            "LEXAR SSD NS100 2TB",
            "SN14546",
            &[164, 165, 166, 167, 194, 199, 241, 242],
        )
    {
        return Some(Profile {
            life_ids: &[],
            ..Profile::standard(Some(GIB))
        });
    }
    // These other NS100 revisions use 32 MiB units.
    if has(&[164, 165, 166, 167])
        && !has(&[231])
        && is("LEXAR SSD NS100 @", model)
        && begins(&firmware, &["SN177", "V1.0.5A"])
    {
        return Some(Profile {
            life_ids: &[],
            ..Profile::standard(Some(MIB_32))
        });
    }
    // #1100 and #1162: no SMART read counter on these two revisions.
    let writes_only = drive.matches("PHISON SSO512GTLC9-SBC-4", "SBFM61.3", &[241])
        || drive.matches("PHISON SATA SSD", "SBFMB1.2", &[241]) && !has(&[242]);
    // #1217: unlike the SSO512G with the same firmware, this drive
    // exposes both host counters through SAT.
    let galax = drive.matches("GALAX KA1D1024A", "SBFM61.3", &[241, 242]);
    if has(&[168, 170, 173, 192, 218, 231])
        && (writes_only
            || galax
            || any(PHISON, model)
            || any(PHISON_BY_FIRMWARE, model) && phison_firmware(&firmware))
    {
        // The sources disagree on the unit of the S9 releases.
        let unit = (!firmware.starts_with("S9")).then_some(GIB);
        return Some(Profile {
            life: raw_life,
            read_ids: if writes_only { &[] } else { &[242] },
            statistics: writes_only,
            ..Profile::standard(unit)
        });
    }
    None
}

#[cfg(test)]
mod tests {
    use super::super::super::{
        AtaAttribute, decode,
        tests::{attribute, details},
    };
    use super::*;
    use crate::hardware::disk_details::DiskDetails;

    fn drive(model: &str, firmware: &str, attributes: Vec<AtaAttribute>) -> DiskDetails {
        let mut drive = details(model, attributes);
        drive.identity.as_mut().unwrap().firmware_revision = Some(firmware.into());
        drive
    }

    fn maxio() -> Vec<AtaAttribute> {
        let mut attributes: Vec<_> = [5, 167, 168, 169, 173]
            .into_iter()
            .map(|id| attribute(id, 100, 0))
            .collect();
        attributes.extend([
            attribute(9, 100, 4321),
            attribute(12, 100, 77),
            attribute(187, 100, 2),
            attribute(192, 100, 9),
            attribute(194, 65, 35),
            attribute(231, 93, 7),
            attribute(241, 100, 1000),
            attribute(242, 100, 2000),
        ]);
        attributes
    }

    fn phison() -> Vec<AtaAttribute> {
        let mut attributes: Vec<_> = [1, 168, 170, 173, 218]
            .into_iter()
            .map(|id| attribute(id, 100, 0))
            .collect();
        attributes.extend([
            attribute(9, 100, 4321),
            attribute(192, 100, 9),
            attribute(231, 100, 88),
            attribute(241, 100, 1000),
        ]);
        attributes
    }

    #[test]
    fn patterns_take_a_capacity_and_nothing_else() {
        for model in ["P3-256", "P3-1TB", "P3-512G"] {
            assert!(is("P3-@", model), "{model}");
        }
        for model in ["P3-", "P3-TB", "P3-256GB X", "P3-256M", "XP3-256"] {
            assert!(!is("P3-@", model), "{model}");
        }
        assert!(is("GIGABYTE GP-GSTFS31@NTD", "GIGABYTE GP-GSTFS31120GNTD"));
        assert!(!is("SATA SSD", "SATA SSD 1TB"));
    }

    #[test]
    fn maxio_drives_give_life_and_the_unit_of_their_variant() {
        for (model, firmware, unit) in [
            ("ZHITAI SC001 Active 256GB SSD", "ZTA00000", Some(512)),
            ("ZHITAI SC001 XT 500GB", "", Some(512)),
            ("Fanxiang S101 2TB", "SN14130", Some(GIB)),
            ("SPCC Solid State Disk", "H190117H", Some(GIB)),
            ("HS-SSD-E100 512G", "031fAA20", Some(GIB)),
            ("Patriot Burst Elite 1920GB", "H220916a", Some(GIB)),
            ("512GB SSD", "SN11986", Some(GIB)),
            ("Lexar 2TB SSD", "SN13132", Some(GIB)),
            ("Lexar 128GB SSD", "SN08900", None),
            ("P3-256", "T180718", None),
        ] {
            let health = decode(&drive(model, firmware, maxio())).expect(model);
            assert_eq!(health.remaining_life_percent, Some(93), "{model}");
            assert_eq!(health.power_on_hours.unwrap().0, 4321);
            assert_eq!(health.power_cycles.unwrap().0, 77);
            assert_eq!(health.unsafe_shutdowns.unwrap().0, 9);
            assert_eq!(health.uncorrectable_errors.unwrap().0, 2);
            assert_eq!(health.temperature_celsius, Some(35.));
            let bytes = |count: u64| unit.map(|unit| u128::from(count * unit));
            assert_eq!(
                health.host_written_bytes.map(|c| c.0),
                bytes(1000),
                "{model}"
            );
            assert_eq!(health.host_read_bytes.map(|c| c.0), bytes(2000), "{model}");
        }
    }

    #[test]
    fn a_maxio_variant_without_life_left_keeps_it_unknown() {
        let mut attributes: Vec<_> = [164, 165, 166, 167]
            .into_iter()
            .map(|id| attribute(id, 100, 0))
            .collect();
        attributes.push(attribute(241, 100, 64));
        let health = decode(&drive("Lexar SSD NS100 256GB", "SN17776", attributes)).unwrap();
        assert_eq!(health.remaining_life_percent, None);
        assert_eq!(health.host_written_bytes.unwrap().0, 2 << 30);
    }

    #[test]
    fn phison_drives_give_raw_life_and_gibibytes() {
        for (model, firmware, unit) in [
            ("PNY CS900 240GB SSD", "CS900613", Some(GIB)),
            ("Patriot Burst", "SBFM11.2", Some(GIB)),
            ("SPCC Solid State Disk", "SBFM61.2", Some(GIB)),
            ("SSDPR-CX400-512-G2", "SBFMLA.5", Some(GIB)),
            ("Patriot Blaze", "S9FM02", None),
            ("SATA SSD", "S9FM02.1", None),
        ] {
            let health = decode(&drive(model, firmware, phison())).expect(model);
            assert_eq!(health.remaining_life_percent, Some(88), "{model}");
            assert_eq!(health.unsafe_shutdowns.unwrap().0, 9);
            assert_eq!(
                health.host_written_bytes.map(|c| c.0),
                unit.map(|unit| u128::from(1000 * unit)),
                "{model}"
            );
        }
    }

    #[test]
    fn a_name_without_its_controller_stays_uninterpreted() {
        // Another controller's firmware, or none the drive reports.
        for (model, firmware) in [
            ("SPCC Solid State Disk", "Y0106A0"),
            ("SPCC Solid State Disk", ""),
            ("512GB SSD", "V1.0"),
            ("Contoso S500", "SN11986"),
        ] {
            assert!(
                decode(&drive(model, firmware, maxio())).is_none(),
                "{model}"
            );
            assert!(
                decode(&drive(model, firmware, phison())).is_none(),
                "{model}"
            );
        }
        // The right name and firmware, but Silicon Motion's attributes.
        for (model, firmware, mut attributes) in [
            ("ZHITAI SC001 Active 256GB SSD", "ZTA00000", maxio()),
            ("PNY CS900 240GB SSD", "CS900613", phison()),
        ] {
            attributes.push(attribute(161, 100, 0));
            assert!(decode(&drive(model, firmware, attributes)).is_none());
        }
        let mut attributes = maxio();
        attributes.retain(|attribute| attribute.id != 169);
        assert!(decode(&drive("ZHITAI SC001 XT 500GB", "ZTA00000", attributes)).is_none());
    }
}
