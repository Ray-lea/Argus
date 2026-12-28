//! Regression cases use only the model, firmware and relevant SMART fields.
use super::{attribute, decode, details};
use crate::hardware::disk_details::{AtaAttribute, DiskDetails};
use serde_json::json;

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
