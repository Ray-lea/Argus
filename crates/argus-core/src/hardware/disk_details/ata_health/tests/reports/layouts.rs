//! Drives told apart by the order or the absence of attributes. Every
//! attribute of the report is kept, with zero raw values left out of `raws`.
use super::{DiskDetails, attribute, decode, reported_ssd, require_firmware_and_attribute};

const MIB_32: u128 = 32 << 20;
const GIB: u128 = 1 << 30;

fn report(model: &str, firmware: &str, ids: &[u8], raws: &[(u8, u64)]) -> DiskDetails {
    let attributes = ids
        .iter()
        .map(|id| {
            let raw = raws.iter().find(|(known, _)| known == id);
            attribute(*id, 100, raw.map_or(0, |(_, raw)| *raw))
        })
        .collect();
    reported_ssd(model, firmware, attributes)
}

struct Expected {
    life: Option<u8>,
    temperature: Option<f32>,
    hours: u128,
    shutdowns: u128,
    writes: u128,
    reads: Option<u128>,
}

fn check(disk: &DiskDetails, expected: Expected) {
    let health = disk.ata_health.as_ref().unwrap();
    assert_eq!(health.remaining_life_percent, expected.life);
    assert_eq!(health.temperature_celsius, expected.temperature);
    assert_eq!(health.power_on_hours.unwrap().0, expected.hours);
    assert_eq!(health.unsafe_shutdowns.unwrap().0, expected.shutdowns);
    assert_eq!(health.host_written_bytes.unwrap().0, expected.writes);
    assert_eq!(health.host_read_bytes.map(|c| c.0), expected.reads);
}

/// Swapping two attributes breaks the controller's signature.
fn require_order(mut disk: DiskDetails) {
    disk.smart_health.as_mut().unwrap().attributes.swap(5, 6);
    assert!(decode(&disk).is_none());
}

#[test]
fn great_wall_t30_counts_32_mib_without_a_nand_counter() {
    // #1335: 14,102 GiB in 62 hours would exceed what SATA can sustain.
    let disk = report(
        "Great Wall T30 512GB",
        "HP3C09B8",
        &[
            1, 5, 9, 12, 160, 161, 163, 164, 165, 166, 167, 168, 169, 175, 176, 177, 178, 181, 182,
            192, 194, 195, 196, 197, 198, 199, 232, 241, 242,
        ],
        &[
            (9, 62),
            (12, 12),
            (161, 16_740),
            (163, 104),
            (169, 100),
            (175, 167_772_160),
            (176, 1805),
            (177, 16_895_417),
            (192, 3),
            (194, 28),
            (195, 190_109),
            (232, 100),
            (241, 14_102),
            (242, 8852),
        ],
    );
    check(
        &disk,
        Expected {
            life: Some(100),
            temperature: Some(28.),
            hours: 62,
            shutdowns: 3,
            writes: 14_102 * MIB_32,
            reads: Some(8852 * MIB_32),
        },
    );
    require_order(disk.clone());
    require_firmware_and_attribute(disk, 242);
}

#[test]
fn teclast_does_not_report_a_life_that_contradicts_its_erase_count() {
    // #1332: A9 is 100 after 137 average erases. The sensor reads zero.
    let disk = report(
        "Teclast 512GB SSD",
        "HT3414B2",
        &[
            1, 5, 9, 12, 160, 161, 163, 164, 165, 166, 167, 168, 169, 175, 176, 177, 178, 181, 182,
            192, 194, 198, 232, 241, 242,
        ],
        &[
            (9, 6871),
            (12, 1429),
            (161, 100),
            (163, 60),
            (164, 174),
            (165, 243),
            (166, 78),
            (167, 137),
            (169, 100),
            (175, 16_777_216),
            (176, 1_890_335),
            (177, 76_597_954),
            (178, 1),
            (192, 182),
            (232, 100),
            (241, 1_035_062),
            (242, 1_323_907),
        ],
    );
    check(
        &disk,
        Expected {
            life: None,
            temperature: None,
            hours: 6871,
            shutdowns: 182,
            writes: 1_035_062 * MIB_32,
            reads: Some(1_323_907 * MIB_32),
        },
    );
    require_order(disk.clone());
    require_firmware_and_attribute(disk, 241);
}

#[test]
fn faspeed_k5_without_a9_keeps_life_unknown() {
    // #1287. CrystalDiskInfo in #1286 shows 5,883 GB for a count of 188,272.
    let disk = report(
        "faspeed K5-240G",
        "02000007",
        &[
            1, 5, 9, 12, 160, 161, 163, 164, 165, 166, 167, 172, 173, 192, 194, 196, 198, 199, 241,
            242,
        ],
        &[
            (9, 11_977),
            (12, 1098),
            (161, 152),
            (163, 91),
            (164, 463_820),
            (165, 68),
            (167, 45),
            (192, 382),
            (194, 40),
            (241, 188_119),
            (242, 90_794),
        ],
    );
    check(
        &disk,
        Expected {
            life: None,
            temperature: Some(40.),
            hours: 11_977,
            shutdowns: 382,
            writes: 188_119 * MIB_32,
            reads: Some(90_794 * MIB_32),
        },
    );
    assert_eq!(188_272 * MIB_32 / GIB, 5883);
    require_order(disk.clone());
    require_firmware_and_attribute(disk, 173);
}

#[test]
fn sccts_602_counts_gib_and_leaves_a_zero_a9_alone() {
    // #1286: the CrystalDiskInfo totals equal the raw counts.
    let disk = report(
        "SCCTS-602-128G SSD",
        "V4.7",
        &[
            5, 9, 12, 161, 164, 165, 166, 167, 169, 176, 177, 178, 192, 194, 195, 199, 241, 242,
            243, 244, 245, 246, 248, 250, 251, 252, 253, 254,
        ],
        &[
            (9, 807),
            (12, 369),
            (164, 20_888),
            (165, 60),
            (167, 48),
            (194, 46),
            (241, 4712),
            (242, 4630),
        ],
    );
    check(
        &disk,
        Expected {
            life: None,
            temperature: Some(46.),
            hours: 807,
            shutdowns: 0,
            writes: 4712 * GIB,
            reads: Some(4630 * GIB),
        },
    );
    require_firmware_and_attribute(disk, 254);
}

#[test]
fn lenovo_pssd_takes_the_realtek_layout_through_its_usb_bridge() {
    // #1356: F9 is NAND traffic, 12 average erases of the whole 1 TB.
    let disk = report(
        "Lenovo PSSD",
        "VE1R910F",
        &[
            1, 5, 9, 12, 161, 162, 163, 164, 166, 167, 168, 169, 171, 172, 174, 175, 181, 187, 194,
            195, 196, 199, 206, 207, 232, 241, 242, 249, 250,
        ],
        &[
            (9, 1244),
            (12, 11_364),
            (162, 18_125),
            (163, 3000),
            (164, 12),
            (166, 98),
            (169, 100),
            (174, 15),
            (181, 59_954_898),
            (194, 40),
            (206, 2),
            (207, 25),
            (232, 100),
            (241, 4559),
            (242, 40_198),
            (249, 12_227),
            (250, 4576),
        ],
    );
    check(
        &disk,
        Expected {
            life: Some(100),
            temperature: Some(40.),
            hours: 1244,
            shutdowns: 15,
            writes: 4559 * GIB,
            reads: Some(40_198 * GIB),
        },
    );
    require_order(disk.clone());
    require_firmware_and_attribute(disk, 174);
}

#[test]
fn acer_re100_reads_life_from_the_normalized_value() {
    // #1336: a raw E7 of zero means no wear, not an exhausted drive.
    let disk = report(
        "Acer SSD RE100 2.5 512GB",
        "SN21803",
        &[
            5, 9, 12, 167, 168, 169, 171, 172, 173, 175, 177, 180, 187, 192, 194, 196, 199, 206,
            207, 208, 209, 210, 211, 231, 241, 242, 245,
        ],
        &[
            (9, 3),
            (12, 3),
            (169, 43_844_139),
            (173, 4_295_753_732),
            (180, 755),
            (192, 3),
            (194, 214_749_020_190),
            (206, 1),
            (207, 12),
            (208, 4),
            (241, 620),
            (242, 509),
        ],
    );
    check(
        &disk,
        Expected {
            life: Some(100),
            temperature: Some(30.),
            hours: 3,
            shutdowns: 3,
            writes: 620 * GIB,
            reads: Some(509 * GIB),
        },
    );
    require_firmware_and_attribute(disk, 208);
}

#[test]
fn micron_m500_reports_life_and_sectors_but_no_reads() {
    // #1333: F6 counts sectors, and F7 pages of 16 KiB agree with it.
    let mut disk = report(
        "Micron_M500_MTFDDAK960MAV",
        "MU05",
        &[
            1, 5, 9, 12, 171, 172, 173, 174, 180, 183, 184, 187, 194, 196, 197, 198, 199, 202, 206,
            210, 246, 247, 248,
        ],
        &[
            (9, 16_929),
            (12, 2281),
            (173, 10),
            (174, 191),
            (180, 16_523),
            (194, 309_237_645_359),
            (246, 7_521_458_566),
            (247, 235_625_433),
            (248, 356_722_054),
        ],
    );
    check(
        &disk,
        Expected {
            life: Some(100),
            temperature: Some(47.),
            hours: 16_929,
            shutdowns: 191,
            writes: 7_521_458_566 * 512,
            reads: None,
        },
    );
    disk.identity.as_mut().unwrap().model = Some("Micron_M500DC_MTFDDAK480MBB".into());
    assert!(decode(&disk).is_none());
}
