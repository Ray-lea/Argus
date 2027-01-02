//! Regression cases use only the model, firmware and relevant SMART fields.
use super::{attribute, decode, details};
use crate::hardware::disk_details::{AtaAttribute, DiskDetails};
use serde_json::json;

mod firmware;
mod layouts;

#[test]
fn sandisk_plus_1tb_uses_packed_wear_and_host_counters_on_uh4400rl() {
    // #1257: replay the original report and the later CDI health reading.
    let ids = [
        165, 166, 167, 168, 169, 173, 174, 230, 232, 233, 234, 241, 242, 244,
    ];
    let mut disk = details(
        "SanDisk SSD PLUS 1000GB",
        ids.map(|id| {
            let raw = match id {
                230 => 0x1034_0350_1034,
                233 => 20198,
                241 => 31924,
                242 => 61154,
                _ => 0,
            };
            attribute(id, 100, raw)
        })
        .into(),
    );
    disk.identity.as_mut().unwrap().firmware_revision = Some("UH4400RL".into());
    let health = decode(&disk).unwrap();
    assert_eq!(health.remaining_life_percent, Some(84));
    assert_eq!(health.host_written_bytes.unwrap().0, 31924_u128 << 30);
    assert_eq!(health.host_read_bytes.unwrap().0, 61154_u128 << 30);
    let attributes = &mut disk.smart_health.as_mut().unwrap().attributes;
    for attr in attributes {
        match attr.id {
            230 => *attr = attribute(230, 100, 0x1039_0350_1039),
            242 => *attr = attribute(242, 100, 0xeef3),
            _ => {}
        }
    }
    let later = decode(&disk).unwrap();
    assert_eq!(later.remaining_life_percent, Some(84));
    assert_eq!(later.host_read_bytes.unwrap().0, 61171_u128 << 30);
    disk.identity.as_mut().unwrap().firmware_revision = Some("UF4304RL".into());
    assert!(decode(&disk).is_none());
    disk.identity.as_mut().unwrap().firmware_revision = Some("UH4400RL".into());
    disk.smart_health
        .as_mut()
        .unwrap()
        .attributes
        .retain(|a| a.id != 230);
    assert!(decode(&disk).is_none());
}

#[test]
fn sp900_uses_normalized_life_and_ignores_the_sub_hour_word() {
    let mut disk = details(
        "ADATA SP900",
        [9, 12, 171, 172, 174, 177, 187, 230, 231, 233, 234, 241, 242]
            .map(|id| match id {
                9 => attribute(id, 56, 0x7e7c_0000_97ff),
                12 => attribute(id, 99, 2046),
                174 => attribute(id, 0, 310),
                231 => attribute(id, 97, 0),
                241 => attribute(id, 0, 27087),
                242 => attribute(id, 0, 59996),
                _ => attribute(id, 100, 0),
            })
            .into(),
    );
    disk.identity.as_mut().unwrap().firmware_revision = Some("5.0.7b".into());
    let h = decode(&disk).unwrap();
    assert_eq!(h.power_on_hours.unwrap().0, 38911);
    assert_eq!(h.remaining_life_percent, Some(97));
    assert_eq!(h.unsafe_shutdowns.unwrap().0, 310);
    assert_eq!(h.host_written_bytes.unwrap().0, 27087_u128 << 30);
    assert_eq!(h.host_read_bytes.unwrap().0, 59996_u128 << 30);
    disk.identity.as_mut().unwrap().firmware_revision = Some("5.0.7c".into());
    assert!(decode(&disk).is_none());
}

#[test]
fn cloudspeed_uses_decimal_gb_and_the_normalized_life_not_nand_writes() {
    // #1064: verify the low 24-bit hours even with the sub-hour field set.
    let mut disk = details(
        "SDLF1CRR-019T-1HA1",
        vec![
            attribute(9, 47, 0x0adb_1200_b7f7),
            attribute(13, 100, 3),
            attribute(178, 100, 9473),
            attribute(191, 100, 3401),
            attribute(192, 100, 0),
            attribute(194, 76, 0x290e0018),
            attribute(233, 100, 780_800),
            attribute(241, 100, 139_776),
            attribute(242, 100, 72_640),
            attribute(245, 95, 95),
        ],
    );
    disk.identity.as_mut().unwrap().firmware_revision = Some("ZR08RPA1".into());
    let h = decode(&disk).unwrap();
    assert_eq!(h.remaining_life_percent, Some(95));
    assert_eq!(h.temperature_celsius, Some(24.));
    assert_eq!(h.host_written_bytes.unwrap().0, 139_776_000_000_000);
    assert_eq!(h.host_read_bytes.unwrap().0, 72_640_000_000_000);
    assert_eq!(h.power_on_hours.unwrap().0, 47095);
    assert_eq!(h.unsafe_shutdowns.unwrap().0, 0);
    assert_eq!(h.uncorrectable_errors.unwrap().0, 3);
    assert!(h.power_cycles.is_none());
    disk.smart_health
        .as_mut()
        .unwrap()
        .attributes
        .last_mut()
        .unwrap()
        .current = 101;
    assert!(decode(&disk).unwrap().remaining_life_percent.is_none());
    disk.identity.as_mut().unwrap().firmware_revision = Some("OTHER".into());
    assert!(decode(&disk).is_none());
    disk.identity.as_mut().unwrap().firmware_revision = Some("ZR08RPA1".into());
    disk.smart_health.as_mut().unwrap().attributes.pop();
    assert!(decode(&disk).is_none());
}

#[test]
fn sc001_active_without_a7_uses_normalized_e7_and_counts_sectors() {
    // #1311: 7.5 TiB of host writes fit an average of 44 erases.
    let mut attributes = [168, 169, 170, 173, 206, 207, 208, 233, 234]
        .map(|id| attribute(id, 100, 0))
        .to_vec();
    attributes.extend([
        attribute(9, 100, 13657),
        attribute(12, 100, 820),
        attribute(190, 37, 0x0029_0020_0025),
        attribute(192, 100, 107),
        attribute(231, 98, 2),
        attribute(241, 100, 16_185_837_888),
        attribute(242, 100, 9_938_295_433),
    ]);
    let mut disk = details("ZHITAI SC001 Active 1TB SSD", attributes);
    disk.identity.as_mut().unwrap().firmware_revision = Some("ZT014200".into());
    let h = decode(&disk).unwrap();
    assert_eq!(h.remaining_life_percent, Some(98));
    assert_eq!(h.temperature_celsius, Some(37.));
    assert_eq!(h.power_on_hours.unwrap().0, 13657);
    assert_eq!(h.power_cycles.unwrap().0, 820);
    assert_eq!(h.unsafe_shutdowns.unwrap().0, 107);
    assert_eq!(h.host_written_bytes.unwrap().0, 16_185_837_888 * 512);
    assert_eq!(h.host_read_bytes.unwrap().0, 9_938_295_433 * 512);
    disk.identity.as_mut().unwrap().firmware_revision = Some("ZTA02001".into());
    assert!(decode(&disk).is_none());
    disk.identity.as_mut().unwrap().firmware_revision = Some("ZT014200".into());
    disk.smart_health
        .as_mut()
        .unwrap()
        .attributes
        .retain(|a| a.id != 231);
    assert!(decode(&disk).is_none());
}

#[test]
fn sc001_xt_1tb_counts_sectors_as_crystaldiskinfo_shows() {
    // #1364: 4,137 GB written, 8,899 GB read and 22 degrees.
    let disk = reported_ssd(
        "ZHITAI SC001 XT 1000GB",
        "ZTA02002",
        vec![
            attribute(9, 100, 1893),
            attribute(12, 100, 389),
            attribute(170, 100, 100),
            attribute(168, 100, 0),
            attribute(169, 100, 196_614),
            attribute(173, 200, 0x0004_009a_001c),
            attribute(187, 100, 0),
            attribute(192, 100, 26),
            attribute(190, 22, 0x0027_000b_0016),
            attribute(206, 200, 4),
            attribute(207, 200, 154),
            attribute(208, 200, 28),
            attribute(231, 100, 0),
            attribute(233, 100, 24_275),
            attribute(234, 100, 6_420_221),
            attribute(241, 100, 8_676_344_390),
            attribute(242, 100, 18_663_344_816),
        ],
    );
    let health = disk.ata_health.as_ref().unwrap();
    assert_eq!(health.remaining_life_percent, Some(100));
    assert_eq!(health.temperature_celsius, Some(22.));
    assert_eq!(health.power_on_hours.unwrap().0, 1893);
    assert_eq!(health.unsafe_shutdowns.unwrap().0, 26);
    assert_eq!(health.host_written_bytes.unwrap().0 >> 30, 4137);
    assert_eq!(health.host_read_bytes.unwrap().0 >> 30, 8899);
    require_firmware_and_attribute(disk, 231);
}

#[test]
fn sc001_xt_2tb_preserves_unverified_host_counters_as_raw_attributes() {
    let mut attributes = [168, 169, 170, 173, 206, 207, 208, 233, 234]
        .map(|id| attribute(id, 100, 0))
        .to_vec();
    attributes.extend([
        attribute(9, 100, 6015),
        attribute(12, 100, 2081),
        attribute(190, 10, 0x300002000a),
        attribute(192, 100, 123),
        attribute(231, 100, 0),
        attribute(241, 100, 13602),
        attribute(242, 100, 25491),
        attribute(245, 100, 0xffff_ffff),
    ]);
    let mut disk = details("ZHITAI SC001 XT 2000GB", attributes);
    disk.identity.as_mut().unwrap().firmware_revision = Some("ZTA02001".into());
    let h = decode(&disk).unwrap();
    assert_eq!(h.remaining_life_percent, Some(100));
    assert_eq!(h.power_on_hours.unwrap().0, 6015);
    assert_eq!(h.power_cycles.unwrap().0, 2081);
    assert_eq!(h.unsafe_shutdowns.unwrap().0, 123);
    assert_eq!(h.temperature_celsius, Some(10.));
    assert!(h.host_read_bytes.is_none() && h.host_written_bytes.is_none());
    assert!(!h.attributes.iter().any(|a| matches!(a.id, 241 | 242)));
    disk.identity.as_mut().unwrap().firmware_revision = Some("OTHER".into());
    assert!(decode(&disk).is_none());
    disk.identity.as_mut().unwrap().firmware_revision = Some("ZTA02001".into());
    disk.smart_health
        .as_mut()
        .unwrap()
        .attributes
        .retain(|a| a.id != 231);
    assert!(decode(&disk).is_none());
}

#[test]
fn pm851a_msata_matches_the_reported_life_and_sector_totals() {
    // #979: the raw B1 count is 45, while the normalized life is 96%.
    let mut disk = details(
        "SAMSUNG SSD PM851a mSATA 1TB",
        vec![
            attribute(177, 96, 45),
            attribute(241, 99, 60_233_397_619),
            attribute(242, 99, 85_067_810_699),
        ],
    );
    disk.identity.as_mut().unwrap().firmware_revision = Some("EXV42D0Q".into());
    disk.refresh_ata_health();
    assert!(disk.unsupported().is_none());
    let health = disk.ata_health.as_ref().unwrap();
    assert_eq!(health.remaining_life_percent, Some(96));
    assert_eq!(health.host_written_bytes.as_ref().unwrap().0 >> 30, 28_721);
    assert_eq!(health.host_read_bytes.as_ref().unwrap().0 >> 30, 40_563);
    disk.smart_health.as_mut().unwrap().attributes.remove(0);
    disk.refresh_ata_health();
    assert!(disk.unsupported().is_some());
}

#[test]
fn sandisk_plus_uses_the_inner_drive_and_requires_the_confirmed_layout() {
    // #1010: E6 raw bytes 07 12 14 18 07 12, not the spare percentage in E8.
    let mut disk = details(
        "USB bridge",
        vec![
            attribute(165, 100, 6325),
            attribute(173, 100, 121),
            attribute(230, 100, 0x1207_1814_1207),
            attribute(232, 100, 92),
            attribute(233, 100, 30_135),
            attribute(234, 100, 50_412),
            attribute(241, 100, 10_318),
            attribute(242, 100, 17_621),
            attribute(194, 59, 356_482_547_753),
        ],
    );
    disk.identity.as_mut().unwrap().bus = "usb".into();
    disk.ata_identity = Some(
        serde_json::from_value(json!({
            "model":"SanDisk SSD PLUS 240GB", "firmwareRevision":"UF4304RL", "solidState":true
        }))
        .unwrap(),
    );
    let health = decode(&disk).unwrap();
    assert!(health.sandisk_marvell);
    let saved = serde_json::to_value(&health).unwrap();
    assert_eq!(saved["sandiskMarvell"], true);
    let mut restored: super::super::AtaHealth = serde_json::from_value(saved.clone()).unwrap();
    assert!(restored.sandisk_marvell);
    restored.sandisk_marvell = false;
    let old = serde_json::to_value(&restored).unwrap();
    assert!(old.get("sandiskMarvell").is_none());
    assert!(
        !serde_json::from_value::<super::super::AtaHealth>(old)
            .unwrap()
            .sandisk_marvell
    );
    assert_eq!(health.remaining_life_percent, Some(82));
    assert_eq!(health.host_written_bytes.unwrap().0, 10_318 << 30);
    assert_eq!(health.host_read_bytes.unwrap().0, 17_621 << 30);
    assert_eq!(health.temperature_celsius, Some(41.));
    disk.ata_identity.as_mut().unwrap().firmware_revision = Some("OTHER".into());
    assert!(decode(&disk).is_none());
    disk.ata_identity.as_mut().unwrap().firmware_revision = Some("UF4304RL".into());
    disk.smart_health
        .as_mut()
        .unwrap()
        .attributes
        .retain(|a| a.id != 230);
    assert!(decode(&disk).is_none());
}

fn reported_ssd(model: &str, firmware: &str, attributes: Vec<AtaAttribute>) -> DiskDetails {
    let mut disk = details(model, attributes);
    disk.identity.as_mut().unwrap().firmware_revision = Some(firmware.into());
    disk.refresh_ata_health();
    assert!(disk.unsupported().is_none());
    disk
}

fn require_firmware_and_attribute(mut disk: DiskDetails, id: u8) {
    let revision = disk.identity.as_mut().unwrap().firmware_revision.take();
    for other in [None, Some("OTHER".to_owned())] {
        disk.identity.as_mut().unwrap().firmware_revision = other;
        disk.refresh_ata_health();
        assert!(disk.unsupported().is_some());
    }
    disk.identity.as_mut().unwrap().firmware_revision = revision;
    disk.smart_health
        .as_mut()
        .unwrap()
        .attributes
        .retain(|a| a.id != id);
    disk.refresh_ata_health();
    assert!(disk.unsupported().is_some());
}

#[test]
fn ultra_plus_distinguishes_wear_spare_and_host_traffic() {
    // #1093: E6 is 0x090D. E8 is 99% reserve and E9 is 35,795 GiB of NAND writes.
    let mut disk = reported_ssd(
        "SanDisk SDSSDHP128G",
        "X2306RL",
        vec![
            attribute(9, 253, 9289),
            attribute(12, 100, 3605),
            attribute(166, 100, 145),
            attribute(167, 100, 18),
            attribute(168, 100, 388),
            attribute(169, 100, 186),
            attribute(173, 100, 274),
            attribute(174, 100, 498),
            attribute(187, 100, 0),
            attribute(194, 86, 0x0084_0001_000e),
            attribute(212, 100, 0),
            attribute(230, 100, 0x090d),
            attribute(232, 100, 99),
            attribute(233, 100, 35_795),
            attribute(241, 253, 11_967),
            attribute(242, 253, 15_557),
        ],
    );
    let h = disk.ata_health.as_ref().unwrap();
    assert_eq!(h.remaining_life_percent, Some(91));
    assert_eq!(h.host_written_bytes.as_ref().unwrap().0, 11_967 << 30);
    assert_eq!(h.host_read_bytes.as_ref().unwrap().0, 15_557 << 30);
    assert_eq!(h.temperature_celsius, Some(14.));
    assert_eq!(h.unsafe_shutdowns.as_ref().unwrap().0, 498);
    let attrs = &mut disk.smart_health.as_mut().unwrap().attributes;
    attrs.iter_mut().find(|a| a.id == 9).unwrap().raw[3] = 42;
    attrs.iter_mut().find(|a| a.id == 230).unwrap().raw = [255; 6];
    let h = decode(&disk).unwrap();
    assert_eq!(h.power_on_hours.unwrap().0, 9289);
    assert!(h.remaining_life_percent.is_none());
    require_firmware_and_attribute(disk, 230);
}

#[test]
fn hpe_s3700_uses_normalized_ad_and_omits_unreported_totals() {
    // #1099: HWiNFO shows 96% despite a zero raw AD. Its host totals
    // cannot be obtained from the eight attributes supplied by this disk.
    let mut disk = reported_ssd(
        "MK0800GCTZB",
        "5DV1HPG4",
        vec![
            attribute(1, 130, 243_539),
            attribute(5, 100, 1),
            attribute(9, 100, 79_306),
            attribute(173, 96, 0),
            attribute(175, 100, 0x0149_003e_027d),
            attribute(180, 130, 249_309),
            attribute(194, 100, 27),
            attribute(196, 99, 1),
        ],
    );
    let h = disk.ata_health.as_ref().unwrap();
    assert_eq!(h.remaining_life_percent, Some(96));
    assert_eq!(h.power_on_hours.as_ref().unwrap().0, 79_306);
    assert_eq!(h.temperature_celsius, Some(27.));
    assert!(h.host_read_bytes.is_none() && h.host_written_bytes.is_none());
    assert!(h.power_cycles.is_none() && h.unsafe_shutdowns.is_none());
    assert!(h.available_spare_percent.is_none() && !h.rotational);
    let attrs = &mut disk.smart_health.as_mut().unwrap().attributes;
    attrs.iter_mut().find(|a| a.id == 173).unwrap().current = 101;
    assert!(decode(&disk).unwrap().remaining_life_percent.is_none());
    require_firmware_and_attribute(disk, 173);
}

#[test]
fn hpe_vk1920_hpg0_counts_host_gib_and_checks_life() {
    // #1042. The RAID bridge passed through the drive's ATA attributes.
    let mut disk = reported_ssd(
        "VK1920GFLKL",
        "HPG0",
        vec![
            attribute(9, 75, 22_800),
            attribute(12, 100, 367),
            attribute(173, 100, 1_355_456),
            attribute(174, 100, 65),
            attribute(175, 100, 0),
            attribute(180, 100, 0),
            attribute(194, 61, 0x0038_0012_0027),
            attribute(204, 100, 9),
            attribute(231, 100, 100),
            attribute(234, 100, 7129),
            attribute(241, 100, 4812),
            attribute(242, 100, 3567),
            attribute(250, 100, 98_934),
        ],
    );
    let h = disk.ata_health.as_ref().unwrap();
    assert_eq!(h.remaining_life_percent, Some(100));
    assert_eq!(h.temperature_celsius, Some(39.));
    assert_eq!(h.power_on_hours.as_ref().unwrap().0, 22_800);
    assert_eq!(h.unsafe_shutdowns.as_ref().unwrap().0, 65);
    assert_eq!(h.host_written_bytes.as_ref().unwrap().0, 4812 << 30);
    assert_eq!(h.host_read_bytes.as_ref().unwrap().0, 3567 << 30);
    for (current, raw, expected) in [(97, 97, Some(97)), (100, 97, None), (101, 101, None)] {
        let attrs = &mut disk.smart_health.as_mut().unwrap().attributes;
        *attrs.iter_mut().find(|a| a.id == 231).unwrap() = attribute(231, current, raw);
        assert_eq!(decode(&disk).unwrap().remaining_life_percent, expected);
    }
    require_firmware_and_attribute(disk, 234);
}

#[test]
fn hikvision_e200pro_keeps_host_sectors_separate_from_nand() {
    // #1131. The two host counters need more than 32 bits.
    let mut disk = reported_ssd(
        "HKVSN HS-SSD-E200PRO/PLP/1024G",
        "A10XEK15",
        vec![
            attribute(9, 100, 5496),
            attribute(12, 100, 2234),
            attribute(167, 100, 0),
            attribute(168, 100, 0),
            attribute(169, 96, 0x01c0_000e),
            attribute(173, 200, 0x000d_002a_0019),
            attribute(180, 100, 544),
            attribute(190, 75, 60),
            attribute(192, 100, 195),
            attribute(194, 36, 0x003c_0010_0024),
            attribute(206, 200, 13),
            attribute(207, 200, 42),
            attribute(208, 200, 25),
            attribute(231, 99, 1),
            attribute(233, 100, 67_437_827_776),
            attribute(234, 100, 78_411_454_034),
            attribute(241, 100, 35_791_609_459),
            attribute(242, 100, 35_130_645_230),
        ],
    );
    let h = disk.ata_health.as_ref().unwrap();
    assert_eq!(h.remaining_life_percent, Some(99));
    assert_eq!(h.temperature_celsius, Some(36.));
    assert_eq!(h.power_on_hours.as_ref().unwrap().0, 5496);
    assert_eq!(h.power_cycles.as_ref().unwrap().0, 2234);
    assert_eq!(
        h.host_written_bytes.as_ref().unwrap().0,
        35_791_609_459 * 512
    );
    assert_eq!(h.host_read_bytes.as_ref().unwrap().0, 35_130_645_230 * 512);
    let attrs = &mut disk.smart_health.as_mut().unwrap().attributes;
    attrs.iter_mut().find(|a| a.id == 231).unwrap().current = 255;
    attrs.iter_mut().find(|a| a.id == 241).unwrap().raw = [255; 6];
    let h = decode(&disk).unwrap();
    assert!(h.remaining_life_percent.is_none() && h.host_written_bytes.is_none());
    require_firmware_and_attribute(disk, 167);
}

#[test]
fn phison_sso_uses_raw_life_and_only_the_reported_write_counter() {
    // #1100: CrystalDiskInfo reports 99% and 10,453 GiB. AA is a bad block count.
    let mut disk = reported_ssd(
        "Phison SSO512GTLC9-SBC-4",
        "SBFM61.3",
        vec![
            attribute(1, 100, 0),
            attribute(9, 100, 4138),
            attribute(12, 100, 2136),
            attribute(168, 100, 0),
            attribute(170, 89, 191),
            attribute(173, 100, 0x001e_003d),
            attribute(192, 100, 93),
            attribute(194, 67, 0x0021_0021_0021),
            attribute(218, 100, 0),
            attribute(231, 100, 99),
            attribute(241, 100, 10_453),
        ],
    );
    let h = disk.ata_health.as_ref().unwrap();
    assert_eq!(h.remaining_life_percent, Some(99));
    assert_eq!(h.host_written_bytes.as_ref().unwrap().0, 10_453 << 30);
    assert!(h.host_read_bytes.is_none());
    assert_eq!(h.power_on_hours.as_ref().unwrap().0, 4138);
    assert_eq!(h.power_cycles.as_ref().unwrap().0, 2136);
    assert_eq!(h.temperature_celsius, Some(33.));
    let attrs = &mut disk.smart_health.as_mut().unwrap().attributes;
    attrs.iter_mut().find(|a| a.id == 231).unwrap().raw[0] = 101;
    attrs.push(attribute(242, 100, 123));
    let h = decode(&disk).unwrap();
    assert!(h.remaining_life_percent.is_none() && h.host_read_bytes.is_none());
    require_firmware_and_attribute(disk, 218);
}

fn smi_drive(
    model: &str,
    firmware: &str,
    life: u64,
    writes: u64,
    reads: u64,
    nand: u64,
) -> DiskDetails {
    let mut attrs: Vec<AtaAttribute> = [160, 161, 163, 164, 165, 166, 167, 168]
        .into_iter()
        .map(|id| attribute(id, 100, 0))
        .collect();
    attrs.extend([
        attribute(169, 100, life),
        attribute(241, 100, writes),
        attribute(242, 100, reads),
        attribute(245, 100, nand),
    ]);
    let mut disk = details(model, attrs);
    disk.identity.as_mut().unwrap().firmware_revision = Some(firmware.into());
    disk
}

#[test]
fn smi_oem_uses_raw_life_and_counts_host_io_separately_from_nand() {
    for (model, firmware, life, writes, reads, nand) in [
        (
            "Netac SSD 512GB",
            "HCS2426H",
            100,
            150_020,
            110_803,
            417_779,
        ), // #1214
        (
            "TEAM T253X6002T",
            "U0817A0",
            99,
            1_160_271,
            2_446_363,
            1_341_755,
        ), // #1186
        ("SSD 1TB", "HPS2227P", 100, 17_465, 10_505, 24_610), // #974
        ("ROMSIA A400128G", "T0910A0", 98, 84_449, 88_792, 83_134), // #1007
        ("SATA SSD", "U0409A0", 80, 828_138, 696_226, 775_102), // #1020
        (
            "tigo SSD 120GB",
            "R0724A0",
            88,
            811_298,
            1_181_733,
            1_121_274,
        ), // #1094
        ("Netac SSD 256GB", "U0430A0", 99, 258_377, 136_511, 197_686), // #1258
        ("M.2 SSD 1TB", "V1021B0", 100, 173_528, 190_037, 144_576), // #1289
        ("KINGBANK KP330", "X0806A0", 100, 115_198, 218_932, 145_366), // #1304
        ("Q600S 512GB", "X0122A0", 99, 418_997, 824_861, 398_884), // #1339
        (
            "HP SSD S650 1920GB",
            "W0419B0",
            99,
            635_589,
            746_813,
            1_808_806,
        ), // #1384
    ] {
        let mut disk = smi_drive(model, firmware, life, writes, reads, nand);
        let health = decode(&disk).unwrap();
        assert_eq!(health.remaining_life_percent, Some(life as u8));
        assert_eq!(
            health.host_written_bytes.unwrap().0,
            u128::from(writes) << 25
        );
        assert_eq!(health.host_read_bytes.unwrap().0, u128::from(reads) << 25);
        disk.smart_health
            .as_mut()
            .unwrap()
            .attributes
            .retain(|a| a.id != 168);
        assert!(decode(&disk).is_none());
        for other in ["", "OTHER"] {
            assert!(decode(&smi_drive(model, other, life, writes, reads, nand)).is_none());
        }
    }
}

#[test]
fn gw500_requires_its_ordered_signature_but_no_nand_counter() {
    // #1121: no F5 on this firmware. F1/F2 still count 32 MiB each.
    let attrs = [
        1, 5, 9, 12, 160, 161, 163, 164, 165, 166, 167, 168, 169, 175, 176, 177, 178, 181, 182,
        192, 194, 195, 196, 197, 198, 232, 241, 242,
    ]
    .map(|id| {
        let raw = match id {
            9 => 326,
            12 => 78,
            169 => 100,
            192 => 7,
            194 => 45,
            241 => 12_558,
            242 => 11_890,
            _ => 0,
        };
        attribute(id, 100, raw)
    });
    let mut disk = reported_ssd("Great Wall GW500 240GB", "HP3C09B3", attrs.to_vec());
    let h = decode(&disk).unwrap();
    assert_eq!(h.remaining_life_percent, Some(100));
    assert_eq!(h.power_on_hours.unwrap().0, 326);
    assert_eq!(h.power_cycles.unwrap().0, 78);
    assert_eq!(h.unsafe_shutdowns.unwrap().0, 7);
    assert_eq!(h.temperature_celsius, Some(45.));
    assert_eq!(h.host_written_bytes.unwrap().0, 12_558 << 25);
    assert_eq!(h.host_read_bytes.unwrap().0, 11_890 << 25);
    require_firmware_and_attribute(disk.clone(), 242);
    disk.smart_health.as_mut().unwrap().attributes.swap(13, 14);
    assert!(decode(&disk).is_none());
    for (model, firmware) in [
        ("Great Wall GW500 480GB", "HP3C09B3"),
        ("SSD 1TB", "HPS2227P"),
    ] {
        let mut other = details(model, attrs.to_vec());
        other.identity.as_mut().unwrap().firmware_revision = Some(firmware.into());
        assert!(decode(&other).is_none());
    }
}

#[test]
fn smi_oem_does_not_apply_a_firmware_to_other_names_or_guess_invalid_life() {
    for model in ["SATA SSD", "SSD 2TB", "Unknown"] {
        assert!(decode(&smi_drive(model, "HPS2227P", 98, 1, 2, 3)).is_none());
    }
    for (raw, expected) in [
        (0, Some(0)),
        (101, None),
        (0x0162, None),
        ((1 << 48) - 1, None),
    ] {
        let disk = smi_drive("SATA  SSD", " u0409a0 ", raw, 1, 2, 3);
        assert_eq!(decode(&disk).unwrap().remaining_life_percent, expected);
    }
}
