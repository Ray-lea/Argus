//! Firmware-specific ATA samples. Keep the original host counters and
//! deliberately different NAND/erase counters to catch source mix-ups.
use super::{DiskDetails, attribute, decode, reported_ssd, require_firmware_and_attribute};

#[test]
fn hpe_vk0480_does_not_confuse_free_blocks_with_remaining_life() {
    // #1215: no F1 or F2 in the eight SMART attributes.
    let disk = reported_ssd(
        "VK0480GDJXV",
        "4IWVHPG1",
        vec![
            attribute(1, 130, 2_066_656_154),
            attribute(5, 96, 0),
            attribute(9, 100, 48_420),
            attribute(173, 98, 0),
            attribute(175, 100, 1_048_544_805_523),
            attribute(180, 130, 0xffff_ffff),
            attribute(194, 100, 20),
            attribute(196, 100, 0),
        ],
    );
    let h = disk.ata_health.as_ref().unwrap();
    assert_eq!(h.remaining_life_percent, Some(98));
    assert_eq!(h.temperature_celsius, Some(20.));
    assert_eq!(h.power_on_hours.unwrap().0, 48_420);
    assert!(h.host_written_bytes.is_none() && h.host_read_bytes.is_none());
    require_firmware_and_attribute(disk, 173);
}

fn check(
    mut disk: DiskDetails,
    life: Option<u8>,
    temperature: f32,
    hours: u128,
    writes: u128,
    reads: Option<u128>,
    required: u8,
) {
    let h = disk.ata_health.as_ref().unwrap();
    assert!(!h.sandisk_marvell);
    assert_eq!(h.remaining_life_percent, life);
    assert_eq!(h.temperature_celsius, Some(temperature));
    assert_eq!(h.power_on_hours.unwrap().0, hours);
    assert_eq!(h.host_written_bytes.unwrap().0, writes);
    assert_eq!(h.host_read_bytes.map(|c| c.0), reads);
    let attrs = &mut disk.smart_health.as_mut().unwrap().attributes;
    attrs.iter_mut().find(|a| a.id == 241).unwrap().raw = [255; 6];
    assert!(decode(&disk).unwrap().host_written_bytes.is_none());
    require_firmware_and_attribute(disk, required);
}

#[test]
fn cf500_uses_the_realtek_prefix_and_whole_gib() {
    // #996: 1,721 GiB is NAND traffic.
    let mut attrs: Vec<_> = [1, 5, 9, 12, 161, 162, 163, 164, 166, 167]
        .map(|id| attribute(id, 100, 0))
        .into();
    attrs[2] = attribute(9, 100, 210);
    attrs.extend([
        attribute(169, 100, 100),
        attribute(174, 100, 19),
        attribute(194, 100, 39),
        attribute(241, 100, 1621),
        attribute(242, 100, 898),
        attribute(250, 100, 1721),
    ]);
    let mut disk = reported_ssd("CF500 256GB TLC", "VG110018", attrs);
    disk.smart_health.as_mut().unwrap().attributes.swap(4, 5);
    assert!(decode(&disk).is_none());
    disk.smart_health.as_mut().unwrap().attributes.swap(4, 5);
    check(disk, Some(100), 39., 210, 1621 << 30, Some(898 << 30), 162);
}

#[test]
fn lenovo_sandisk_takes_normalized_e9() {
    // #1154: normalization distinguishes wear from the large E9 raw count.
    let disk = reported_ssd(
        "SanDisk SD7TN6S256G1001",
        "X3561201",
        vec![
            attribute(9, 253, 18_303),
            attribute(173, 100, 178),
            attribute(174, 100, 175),
            attribute(178, 100, 0),
            attribute(180, 100, 100),
            attribute(194, 47, 0x0049_0002_0035),
            attribute(233, 55, 9_311_361),
            attribute(234, 100, 77_181),
            attribute(241, 253, 58_802),
            attribute(242, 253, 80_615),
            attribute(249, 100, 42_321),
        ],
    );
    check(
        disk,
        Some(55),
        53.,
        18_303,
        58_802 << 30,
        Some(80_615 << 30),
        233,
    );
}

#[test]
fn galax_sbfm61_keeps_both_host_counters_over_sat() {
    // #1217: the normalized value of E7 is still 100. AA is not life.
    let mut disk = reported_ssd(
        "GALAX KA1D1024A",
        "SBFM61.3",
        vec![
            attribute(1, 100, 0),
            attribute(9, 100, 23_755),
            attribute(12, 100, 3942),
            attribute(168, 100, 0),
            attribute(170, 100, 986),
            attribute(173, 100, 0x008b_00aa),
            attribute(192, 100, 454),
            attribute(194, 67, 0x0021_0021_0021),
            attribute(218, 100, 0),
            attribute(231, 100, 95),
            attribute(241, 100, 61_242),
            attribute(242, 100, 141_336),
        ],
    );
    disk.identity.as_mut().unwrap().bus = "raid".into();
    disk.smart_health.as_mut().unwrap().source = crate::hardware::disk_details::SmartSource::Sat;
    disk.refresh_ata_health();
    assert!(!disk.wants_ata_statistics());
    let h = disk.ata_health.as_ref().unwrap();
    assert_eq!(h.power_cycles.unwrap().0, 3942);
    assert_eq!(h.unsafe_shutdowns.unwrap().0, 454);
    check(
        disk,
        Some(95),
        33.,
        23_755,
        61_242 << 30,
        Some(141_336 << 30),
        242,
    );
}

#[test]
fn ff952_matches_both_usb_samples_and_keeps_mirrored_counts_raw() {
    // #1200: original report, then CrystalDiskInfo after the next power cycle.
    for (cycles, temp, reads, erases, nand) in
        [(71, 43, 17_368, 344, 19_183), (72, 27, 19_362, 346, 19_276)]
    {
        let disk = reported_ssd(
            "Fanxiang FF952 512GB",
            "X0329B00",
            vec![
                attribute(5, 100, 208),
                attribute(9, 100, 24),
                attribute(12, 100, cycles),
                attribute(160, 100, 208),
                attribute(161, 0, 0),
                attribute(163, 100, 208),
                attribute(164, 100, erases),
                attribute(165, 100, 5),
                attribute(166, 100, 1),
                attribute(167, 100, 1),
                attribute(168, 100, 3000),
                attribute(169, 100, 100),
                attribute(187, 100, 208),
                attribute(192, 100, 34),
                attribute(194, temp, u64::from(temp)),
                attribute(196, 100, 208),
                attribute(218, 100, 0),
                attribute(231, 100, 100),
                attribute(233, 100, nand),
                attribute(241, 100, 14_519),
                attribute(242, 100, reads),
                attribute(244, 100, 1),
                attribute(245, 100, 5),
                attribute(246, 100, erases),
            ],
        );
        let mut usb = disk.clone();
        let outer = usb.identity.as_mut().unwrap();
        outer.bus = "usb".into();
        outer.model = Some("USB storage".into());
        outer.firmware_revision = None;
        usb.ata_identity = Some(
            serde_json::from_value(serde_json::json!({
                "model":"Fanxiang FF952 512GB", "firmwareRevision":"X0329B00", "solidState":true
            }))
            .unwrap(),
        );
        usb.smart_health.as_mut().unwrap().source = crate::hardware::disk_details::SmartSource::Sat;
        let h = decode(&usb).unwrap();
        assert_eq!(h.power_cycles.unwrap().0, u128::from(cycles));
        assert_eq!(h.host_read_bytes.unwrap().0, u128::from(reads) << 25);
        assert!(h.uncorrectable_errors.is_none());
        assert!(!usb.wants_ata_statistics());
        let attrs = &mut usb.smart_health.as_mut().unwrap().attributes;
        attrs.iter_mut().find(|a| a.id == 169).unwrap().raw[0] = 101;
        assert!(decode(&usb).unwrap().remaining_life_percent.is_none());
        check(
            disk,
            Some(100),
            f32::from(temp),
            24,
            14_519 << 25,
            Some(u128::from(reads) << 25),
            246,
        );
    }
}

#[test]
fn phison_uses_raw_e7_and_does_not_invent_f2() {
    // #1162: HWiNFO reports 29% while normalized E7 is still 100.
    let disk = reported_ssd(
        "Phison SATA SSD",
        "SBFMB1.2",
        vec![
            attribute(9, 100, 55_032),
            attribute(168, 100, 0),
            attribute(170, 66, 128),
            attribute(173, 100, 0x02be_02d6),
            attribute(192, 100, 5927),
            attribute(194, 67, 33),
            attribute(218, 100, 2),
            attribute(231, 100, 29),
            attribute(241, 100, 78_441),
        ],
    );
    check(disk, Some(29), 33., 55_032, 78_441 << 30, None, 218);
}

#[test]
fn hk4r_and_intel_oem_count_in_32_mib() {
    // #1189: AD carries the normalized wear value plus 100.
    let disk = reported_ssd(
        "TOSHIBA THNSN8960PCSE",
        "8EET6101",
        vec![
            attribute(9, 100, 73_089),
            attribute(167, 100, 0),
            attribute(168, 100, 554),
            attribute(169, 100, 100),
            attribute(173, 191, 0x0509_0146_c8d5),
            attribute(174, 194, 0),
            attribute(194, 75, 25),
            attribute(241, 100, 21_957_965),
            attribute(242, 100, 11_010_259),
            attribute(243, 100, 372),
            attribute(249, 100, 1_054_067),
        ],
    );
    check(
        disk,
        Some(91),
        25.,
        73_089,
        21_957_965 << 25,
        Some(11_010_259 << 25),
        173,
    );
    // #1191: 09 also includes a partial hour. E1 mirrors F1.
    let disk = reported_ssd(
        "INTEL SSDSC2BF180A4H",
        "LH6i",
        vec![
            attribute(9, 100, 0x1022_0000_0fcc),
            attribute(174, 100, 3185),
            attribute(190, 17, 17),
            attribute(225, 100, 510_376),
            attribute(232, 100, 0),
            attribute(233, 89, 0),
            attribute(241, 100, 510_376),
            attribute(242, 100, 662_355),
            attribute(249, 100, 69_531),
        ],
    );
    check(
        disk,
        Some(89),
        17.,
        4044,
        510_376 << 25,
        Some(662_355 << 25),
        232,
    );
}

#[test]
fn sn14546_and_sn15628_report_gib_but_only_one_has_life() {
    // #1196: A4-A7 are erase counts.
    let disk = reported_ssd(
        "Lexar SSD NS100 2TB",
        "SN14546",
        vec![
            attribute(9, 100, 4049),
            attribute(164, 100, 0x000d_002f_001f),
            attribute(165, 100, 47),
            attribute(166, 100, 13),
            attribute(167, 100, 31),
            attribute(194, 27, 27),
            attribute(199, 100, 0),
            attribute(241, 100, 19_236),
            attribute(242, 100, 20_303),
        ],
    );
    check(disk, None, 27., 4049, 19_236 << 30, Some(20_303 << 30), 167);
    // #1198: E7 gives 97% left, 3% used.
    let disk = reported_ssd(
        "Fanxiang S100Pro 1TB",
        "SN15628",
        vec![
            attribute(9, 100, 5999),
            attribute(167, 100, 0),
            attribute(168, 100, 0),
            attribute(169, 100, 65538),
            attribute(173, 200, 0x0004_00ee_0072),
            attribute(177, 100, 1_925_684),
            attribute(192, 100, 38),
            attribute(194, 37, 37),
            attribute(206, 200, 4),
            attribute(207, 200, 238),
            attribute(208, 200, 114),
            attribute(231, 97, 3),
            attribute(241, 100, 17_050),
            attribute(242, 100, 36_207),
            attribute(245, 100, 65537),
        ],
    );
    check(
        disk,
        Some(97),
        37.,
        5999,
        17_050 << 30,
        Some(36_207 << 30),
        208,
    );
}
