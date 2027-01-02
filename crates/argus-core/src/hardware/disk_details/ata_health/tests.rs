mod reports;

use super::decode;
use crate::hardware::disk_details::{AtaAttribute, DiskDetails};
use serde_json::json;

pub(super) fn attribute(id: u8, current: u8, raw: u64) -> AtaAttribute {
    AtaAttribute {
        id,
        flags: 0,
        current,
        worst: current,
        threshold: None,
        raw: raw.to_le_bytes()[..6].try_into().unwrap(),
        failing: false,
    }
}

pub(super) fn details(model: &str, attributes: Vec<AtaAttribute>) -> DiskDetails {
    serde_json::from_value(json!({
        "index":1,"queriedAt":0,"volumes":[],"viaService":true,"queries":[],"solidState":true,
        "identity":{"model":model,"bus":"sata","busCode":11,"removable":false},
        "smartHealth":{"source":"ata","predictFailure":false,"attributes":attributes,"counters":[]}
    }))
    .unwrap()
}

#[test]
fn smi_raw_a9_is_scoped_to_confirmed_model_and_firmware() {
    for (model, firmware, current, value, expected) in [
        ("ADATA SU800", "02K0S86D", 100, 77, 77),
        ("ADATA SU800", "02K0S86D", 86, 14, 86),
        ("ADATA SU800", "02K0S86D", 100, 0, 100),
        ("ADATA SU800", "02K0S86D", 100, 100, 100),
        ("ADATA SU800", "02K0S86D", 100, (1 << 40) | 77, 100),
        ("ADATA SU800", "", 100, 77, 100),
        ("ADATA SU800", "OTHER", 100, 77, 100),
        ("ADATA SU650", "XD0R3C0A", 100, 77, 100),
        ("ADATA SU650", "XD0R024F", 100, 98, 98),
        ("ADATA SU650", "XD0R024F", 86, 14, 86),
        ("ADATA SU650", "XD0R024F", 100, 0, 100),
        ("ADATA SU650", "XA003R17", 100, 99, 99),
        ("ADATA SU650", "XA003R17", 100, 100, 100),
        ("ADATA SU650", "OTHER", 100, 98, 100),
        ("ADATA SU900", "02K0S86D", 100, 77, 100),
    ] {
        let mut drive = details(
            model,
            vec![
                attribute(160, 100, 0),
                attribute(161, 100, 0),
                attribute(231, 100, 55),
                attribute(169, current, value),
            ],
        );
        drive.identity.as_mut().unwrap().firmware_revision = Some(firmware.into());
        assert_eq!(
            decode(&drive).unwrap().remaining_life_percent,
            Some(expected)
        );
        drive.smart_health.as_mut().unwrap().attributes.pop();
        assert!(decode(&drive).is_none());
    }
}

#[test]
fn raw_a9_life_handles_extra_model_whitespace() {
    let mut drive = details(
        "ADATA  SU650",
        vec![
            attribute(160, 100, 0),
            attribute(161, 100, 0),
            attribute(231, 100, 55),
            attribute(169, 100, 98),
        ],
    );
    drive.identity.as_mut().unwrap().firmware_revision = Some("XD0R024F".into());
    assert_eq!(decode(&drive).unwrap().remaining_life_percent, Some(98));
}

#[test]
fn samsung_uses_normalized_life_and_512_byte_units_even_on_4k_disks() {
    let mut disk = details(
        "Samsung SSD 870 EVO 1TB",
        vec![
            attribute(177, 92, 284),
            attribute(241, 99, 1 << 40),
            attribute(9, 99, 12345),
            attribute(12, 99, 55),
            attribute(194, 65, 35 | (60 << 32)),
            attribute(235, 99, 7),
        ],
    );
    disk.logical_sector_bytes = Some(4096);
    let health = decode(&disk).unwrap();
    assert_eq!(health.remaining_life_percent, Some(92));
    assert_eq!(health.host_written_bytes.unwrap().0, 1 << 49);
    assert!(health.host_read_bytes.is_none());
    assert_eq!(health.power_on_hours.unwrap().0, 12345);
    assert_eq!(health.power_cycles.unwrap().0, 55);
    assert_eq!(health.temperature_celsius, Some(35.));
    assert_eq!(health.unsafe_shutdowns.unwrap().0, 7);
}

#[test]
fn micron_distinguishes_consumed_raw_life_from_remaining_normalized_life() {
    let disk = details(
        "CT1000MX500SSD1",
        vec![
            attribute(202, 7, 93),
            attribute(246, 100, 4_000_000_000),
            attribute(242, 100, 123),
            attribute(174, 100, 8),
        ],
    );
    let health = decode(&disk).unwrap();
    assert_eq!(health.remaining_life_percent, Some(7));
    assert_eq!(health.host_written_bytes.unwrap().0, 2_048_000_000_000);
    assert!(health.host_read_bytes.is_none());
    assert_eq!(health.unsafe_shutdowns.unwrap().0, 8);
}

#[test]
fn intel_uses_32_mib_counters_and_reported_spare_threshold() {
    let mut spare = attribute(232, 98, 500);
    spare.threshold = Some(10);
    let disk = details(
        "INTEL SSDSC2BB480G4",
        vec![
            attribute(233, 75, 0),
            spare,
            attribute(241, 100, 32),
            attribute(225, 100, 900),
            attribute(242, 100, 64),
        ],
    );
    let health = decode(&disk).unwrap();
    assert_eq!(health.remaining_life_percent, Some(75));
    assert_eq!(health.available_spare_percent, Some(98));
    assert_eq!(health.spare_threshold_percent, Some(10));
    assert_eq!(health.host_written_bytes.unwrap().0, 1 << 30);
    assert_eq!(health.host_read_bytes.unwrap().0, 2 << 30);
}

#[test]
fn kingston_profiles_and_firmware_choose_distinct_units_and_life_fields() {
    for (model, unit, life) in [
        ("KINGSTON SA400S37480G", 1 << 30, 12),
        ("KINGSTON SUV400S37240G", 1 << 30, 88),
        ("KINGSTON SKC6001024G", 32 << 20, 88),
    ] {
        let disk = details(model, vec![attribute(231, 88, 12), attribute(241, 100, 10)]);
        let health = decode(&disk).unwrap();
        assert_eq!(health.remaining_life_percent, Some(life));
        assert_eq!(health.host_written_bytes.unwrap().0, 10 * unit);
    }
    let mut disk = details("KINGSTON  SA400S37240G", vec![attribute(231, 88, 12)]);
    disk.identity.as_mut().unwrap().firmware_revision = Some("03070009".into());
    assert_eq!(decode(&disk).unwrap().remaining_life_percent, Some(88));
}

#[test]
fn wd_life_uses_the_documented_raw_byte_and_gib_counters() {
    let disk = details(
        "WDC  WDS100T2B0A-00SM50",
        vec![
            attribute(230, 100, 7 << 8 | 13),
            attribute(241, 100, 9000),
            attribute(242, 100, 12000),
        ],
    );
    let health = decode(&disk).unwrap();
    assert_eq!(health.remaining_life_percent, Some(93));
    assert_eq!(health.host_read_bytes.unwrap().0, 12000 << 30);
}

#[test]
fn unknown_models_and_hdds_keep_vendor_attributes_uninterpreted() {
    for model in [
        "Generic SSD",
        "WDC WD40EZAZ",
        "Samsung SSD 990 PRO 2TB",
        "KINGSTON SNV2S1000G",
    ] {
        assert!(decode(&details(model, vec![attribute(231, 99, 99)])).is_none());
    }
    let mut disk = details("Samsung SSD 870 EVO 1TB", vec![attribute(177, 99, 9)]);
    disk.solid_state = Some(false);
    assert!(decode(&disk).is_none());
}

#[test]
fn exhausted_life_is_zero_and_invalid_values_stay_missing() {
    let disk = details(
        "Samsung SSD 870 EVO 1TB",
        vec![attribute(177, 0, 4000), attribute(241, 100, 0)],
    );
    let health = decode(&disk).unwrap();
    assert_eq!(health.remaining_life_percent, Some(0));
    assert_eq!(health.host_written_bytes.unwrap().0, 0);
    let disk = details(
        "Samsung SSD 870 EVO 1TB",
        vec![
            attribute(177, 255, 0),
            attribute(241, 100, (1 << 48) - 1),
            attribute(194, 100, 255),
        ],
    );
    let health = decode(&disk).unwrap();
    assert!(health.remaining_life_percent.is_none());
    assert!(health.host_written_bytes.is_none());
    assert!(health.temperature_celsius.is_none());
}

#[test]
fn bridge_identity_and_old_service_replies_are_supported() {
    let mut disk = details("USB bridge", vec![attribute(177, 91, 500)]);
    disk.ata_identity = Some(
        serde_json::from_value(json!({
            "model":"Samsung SSD 860 EVO 1TB", "solidState":true
        }))
        .unwrap(),
    );
    assert!(disk.ata_health.is_none());
    disk.refresh_ata_health();
    assert_eq!(disk.ata_health.unwrap().remaining_life_percent, Some(91));
}

#[test]
fn additional_sata_families_keep_distinct_life_encodings_and_io_units() {
    for (model, id, current, raw_life, expected, unit) in [
        ("ADATA SU800", 169, 86, 14, 86, 32u128 << 20),
        ("CT500BX100SSD1", 169, 86, 14, 86, 32 << 20),
        ("HP SSD S700 512GB", 169, 86, 14, 86, 32 << 20),
        ("PLEXTOR PX-256M6S", 232, 86, 14, 86, 32 << 20),
        ("TOSHIBA-TR200", 173, 186, 500, 86, 32 << 20),
        ("KIOXIA-EXCERIA SATA SSD", 173, 186, 500, 86, 32 << 20),
        (
            "Seagate BarraCuda 120 SSD ZA1000CM10003",
            231,
            100,
            86,
            86,
            1 << 30,
        ),
        ("SOLIDIGM SSDSC2KB960GZ", 233, 86, 0, 86, 32 << 20),
        ("INTEL SSDSA2CT160G3", 233, 86, 0, 86, 32 << 20),
        ("KINGSTON SKC400S37512G", 231, 86, 14, 86, 1 << 30),
    ] {
        let disk = details(
            model,
            vec![
                attribute(id, current, raw_life),
                attribute(241, 100, 100),
                attribute(160, 100, 0),
                attribute(161, 100, 500),
            ],
        );
        let health = decode(&disk).unwrap();
        assert_eq!(health.remaining_life_percent, Some(expected), "{model}");
        assert_eq!(health.host_written_bytes.unwrap().0, 100 * unit, "{model}");
        assert!(!health.rotational);
    }
    let disk = details(
        "Micron_5300_MTFDDAK1T9TDS",
        vec![attribute(202, 72, 28), attribute(246, 100, 1_000_000)],
    );
    assert_eq!(
        decode(&disk).unwrap().host_written_bytes.unwrap().0,
        512_000_000
    );
}

#[test]
fn enterprise_samsung_life_precedes_the_wear_leveling_counter() {
    let disk = details(
        "SAMSUNG MZ7LH960HAJR-00005",
        vec![attribute(177, 99, 100), attribute(233, 72, 0)],
    );
    assert_eq!(decode(&disk).unwrap().remaining_life_percent, Some(72));
}

#[test]
fn hynix_life_is_decoded_without_assuming_host_counter_units() {
    for (model, current, raw_life, life) in [
        ("SHGS31-1000GS-2", 92, 8, 92),
        ("SK hynix SC311 SATA 512GB", 100, 92, 92),
    ] {
        let disk = details(
            model,
            vec![attribute(231, current, raw_life), attribute(241, 100, 123)],
        );
        let health = decode(&disk).unwrap();
        assert_eq!(health.remaining_life_percent, Some(life));
        assert!(health.host_written_bytes.is_none());
    }
    for model in [
        "PLEXTOR PX-512M8PeG",
        "KIOXIA-EXCERIA PLUS NVME",
        "ADATA SX8200PNP",
        "Samsung SSD 990 PRO 2TB",
    ] {
        assert!(decode(&details(model, vec![attribute(231, 92, 8)])).is_none());
    }
    assert!(
        decode(&details(
            "ADATA SU650",
            vec![attribute(169, 100, 8), attribute(241, 100, 100)]
        ))
        .is_none()
    );
}
