//! Regression cases use only the model, firmware and relevant SMART fields.
use super::{attribute, decode, details};
use crate::hardware::disk_details::{AtaAttribute, DiskDetails};
use serde_json::json;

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
        ("SSD 1TB", "HPS2227P", 100, 17_465, 10_505, 24_610), // #974
        ("ROMSIA A400128G", "T0910A0", 98, 84_449, 88_792, 83_134), // #1007
        ("SATA SSD", "U0409A0", 80, 828_138, 696_226, 775_102), // #1020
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
