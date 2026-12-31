mod asrock;
mod asrock_intel;
mod dual;
mod inputs;
mod reports;
mod variants;
mod workstations;
use super::*;
use crate::sensors::cpu::board::{nct67xx, tests::BankedIo, wiring};
use std::collections::HashSet;

fn value(values: &[BoardMetric], kind: Kind) -> Option<f32> {
    values.iter().find(|m| m.kind == kind).map(|m| m.value)
}

fn expect(values: &[BoardMetric], kind: Kind, expected: f32) {
    let actual = value(values, kind).unwrap();
    assert!(
        (actual - expected).abs() < 0.0001,
        "{kind:?} {actual} != {expected}"
    );
}

fn profile(id: u16, vendor: &str, product: &str) -> nct67xx::Profile {
    profile_at(id, 0x2e, vendor, product)
}

fn profile_at(id: u16, port: u16, vendor: &str, product: &str) -> nct67xx::Profile {
    let mut chip = nct67xx::profile(id).unwrap();
    wiring::apply(&mut chip, port, vendor, product);
    chip
}

#[test]
fn all_banked_profiles_resolve_through_the_actual_id_and_have_unique_inputs() {
    let rows = serde_json::from_str::<Vec<Entry<'_>>>(CATALOG).unwrap();
    let mut keys = HashSet::new();
    let mut counts = [0; 3];
    for row in rows {
        let id = match row.chip {
            "NCT6776F" => 0xc333,
            "NCT6779D" => 0xc560,
            "NCT6791D" => 0xc803,
            "NCT6792D" => 0xc911,
            "NCT6793D" => 0xd121,
            "NCT6795D" => 0xd352,
            "NCT6796D" => 0xd423,
            "NCT5585D" | "NCT6796DR" | "NCT6796DE" => 0xd42a,
            "NCT6797D" => 0xd451,
            "NCT6798D" => 0xd42b,
            "NCT6799D" | "NCT6796DS" => 0xd802,
            "NCT6701D" => 0xd806,
            other => panic!("unmapped chip {other}"),
        };
        assert!(
            row.rails.valid(row.chip) && row.temperatures.valid(),
            "{}",
            row._source
        );
        assert!(!row.models.is_empty());
        let mut labels = HashSet::new();
        for name in row.headers.iter().flatten() {
            let fan = argus_core::hardware::CpuFanReading {
                header: Some((*name).into()),
                ..Default::default()
            };
            assert_eq!(fan.header_name(), Some(*name));
            assert!(labels.insert(*name), "{}", row._source);
        }
        let vendor = match row.vendor {
            Vendor::Asus => "ASUSTeK COMPUTER INC.",
            Vendor::Asrock => "ASRock",
            Vendor::Msi => "Micro-Star International Co., Ltd.",
        };
        let port = if row.chip == "NCT5585D" { 0x4e } else { 0x2e };
        for name in row.models {
            assert!(!name.is_empty() && name.trim() == name);
            if let Some(alias) = row.also {
                assert_eq!(
                    (row.vendor, row.chip, alias),
                    (Vendor::Asrock, "NCT6796D", "NCT6796DR")
                );
                assert!(keys.insert((vendor, 0xd42a, port, name.to_ascii_uppercase())));
                let variant = profile_at(0xd42a, port, vendor, name);
                assert_eq!(variant.name, alias);
                assert_eq!(variant.wiring.unwrap().headers, row.headers);
            }
            assert!(
                keys.insert((vendor, id, port, name.to_ascii_uppercase())),
                "{name}"
            );
            counts[row.vendor as usize] += 1;
            let chip = profile_at(id, port, vendor, name);
            assert_eq!(chip.name, row.chip);
            let model = chip.wiring.unwrap();
            assert_eq!(model.headers, row.headers);
            let readings = model.metrics(|reg| match reg {
                0x5d => Some(1),
                0x20..=0x26 | 0x550..=0x551 if id == 0xc333 => Some(200),
                0x480..=0x48e if id != 0xc333 => Some(200),
                0x100 => Some(1),
                0x73 => Some(35),
                0x74 => Some(128),
                0x490..=0x495 | 0x401 => Some(40),
                _ => None,
            });
            if row.chip == "NCT5585D" && name == "Z790 Nova WiFi" {
                assert!(readings.is_empty() && row.headers.len() == 2);
            } else {
                assert!(!readings.is_empty(), "{name}");
            }
            let mut kinds = HashSet::new();
            for metric in readings {
                assert!(kinds.insert(metric.kind.as_str()), "{name}");
            }
            for invalid in [None, Some(0), Some(0xff)] {
                assert!(model.metrics(|_| invalid).is_empty(), "{name}");
            }
        }
    }
    assert_eq!(counts, [83, 147, 16]);
}

#[test]
fn board_and_chip_must_both_match_even_for_shared_ids() {
    let name = "ROG STRIX X670E-A GAMING WIFI";
    assert!(
        profile(
            0xd802,
            " ASUSTeK COMPUTER INC. ",
            &name.to_ascii_lowercase()
        )
        .wiring
        .is_some()
    );
    assert!(
        profile(0xd802, "ASUS", &format!("{name} II"))
            .wiring
            .is_none()
    );
    assert!(profile(0xd806, "ASUS", name).wiring.is_none());
    assert!(profile(0xd802, "ASRock", name).wiring.is_none());
    assert!(profile(0xd802, "ASUStek Labs", name).wiring.is_none());
    assert_eq!(profile(0xd802, "ASRock", "B650M-HDV/M.2").name, "NCT6796DS");
    assert_eq!(profile(0xd802, "ASRock", "B650M-HDV/M.2+").name, "NCT6799D");
    let nova = "X870E Nova WiFi";
    assert_eq!(profile(0xd802, "ASRock", nova).name, "NCT6796DS");
    assert_eq!(profile(0xd42a, "ASRock", nova).name, "NCT5585D");
    assert_eq!(profile(0xd42a, "MSI", nova).name, "NCT6796DR");
}

#[test]
fn b850_a_uses_the_physically_verified_tachos_instead_of_the_shared_btf_layout() {
    // LibreHardwareMonitor #2699 and Hush #3. Slots 3 and 5 were not tested.
    let board = profile(0xd806, "ASUS", "ROG STRIX B850-A GAMING WIFI");
    let headers = board.wiring.unwrap().headers;
    assert_eq!(
        headers,
        [
            Some("CHA_FAN1"),
            Some("CPU_FAN"),
            Some("CHA_FAN2"),
            None,
            Some("CPU_OPT"),
            None,
            Some("AIO_PUMP")
        ]
    );
    let btf = profile(0xd806, "ASUS", "TUF GAMING B850-BTF WIFI W");
    assert_eq!(btf.wiring.unwrap().headers[0], Some("CPU_FAN"));
}

#[test]
fn nova_reads_only_the_mos_counter_and_fixed_secondary_temperature() {
    let chip = profile(0xd42a, "ASRock", "X870E Nova WiFi");
    assert!(!chip.uses_latch());
    let io = BankedIo::new(0x4e, 0x81, |reg| {
        Some(match reg {
            0x804f => 0x5c,
            0x4f => 0xa3,
            0x4b2 => 0x15,
            0x4b3 => 3,
            0x482 => 205,
            0x75 => 57,
            0x76 => 0x80,
            _ => panic!("unmapped input {reg:#x}"),
        })
    });
    let data = chip.read(&io).unwrap();
    assert_eq!(io.bank.get(), 0x81);
    assert_eq!(data.fans.iter().flatten().count(), 1);
    assert_eq!(data.fans[1], Some(2000.));
    assert_eq!(data.headers[1], Some("MOS_FAN1"));
    expect(&data.metrics, Kind::VrmCelsius, 57.5);
    expect(&data.metrics, Kind::AvccVolts, 3.28);
    let metrics = chip.wiring.unwrap().metrics(|r| (r == 0x73).then_some(62));
    expect(&metrics, Kind::VrmCelsius, 62.);
    let taichi = profile(0xd42a, "ASRock", "Z790 Taichi Carrara");
    let data = taichi
        .read(&BankedIo::new(0x4e, 0, |r| {
            Some(match r {
                0x804f => 0x5c,
                0x4f => 0xa3,
                0x483 => 210,
                0x4b0..=0x4b3 | 0x4cc..=0x4cd => 0,
                _ => panic!("unexpected {r:#x}"),
            })
        }))
        .unwrap();
    assert_eq!(data.fans.iter().flatten().count(), 3);
    expect(&data.metrics, Kind::Plus3v3Volts, 3.36);
    assert_eq!(data.metrics.len(), 1);
}

#[test]
fn strix_x670e_uses_source_ids_and_retains_the_validated_dividers() {
    for model in [
        "ROG STRIX X670E-A GAMING WIFI",
        "ROG STRIX X670E-E GAMING WIFI",
        "ROG STRIX X670E-F GAMING WIFI",
    ] {
        let wiring = profile(0xd802, "ASUS", model).wiring.unwrap();
        let readings = wiring.metrics(|r| match r {
            0x481 | 0x484 => Some(125),
            0x483 => Some(200),
            0x5d => Some(0),
            0x488 => panic!("VBAT disabled"),
            0x100 => Some(2),
            0x73 => Some(48),
            0x74 => Some(128),
            0x200 => Some(2),
            0x75 => panic!("duplicate source"),
            0x490 => Some(35),
            0x491 => panic!("a fractional reading is available"),
            _ => None,
        });
        expect(&readings, Kind::Plus5Volts, 5.);
        expect(&readings, Kind::Plus12Volts, 12.);
        assert!(value(&readings, Kind::BatteryVolts).is_none());
        expect(&readings, Kind::VrmCelsius, 48.5);
        expect(&readings, Kind::MotherboardCelsius, 35.);
    }
}

#[test]
fn prime_and_msi_use_different_thermal_sources() {
    let prime = profile(0xd806, "ASUS", "PRIME X870-P").wiring.unwrap();
    for (selector, expected) in [(7, Some(55.)), (0x27, None), (3, None)] {
        let values = prime.metrics(|reg| match reg {
            0x621 => Some(selector),
            0x27 if selector == 7 => Some(55),
            0x27 => panic!("unrelated source"),
            0x490 => Some(42),
            _ => None,
        });
        expect(&values, Kind::MotherboardCelsius, 42.);
        assert_eq!(value(&values, Kind::VrmCelsius), expected);
    }
    let msi = profile(0xd451, "MSI", "B450-A PRO (MS-7B86)")
        .wiring
        .unwrap();
    let values = msi.metrics(|reg| match reg {
        0x100 => Some(0x23),
        0x73 => Some(45),
        0x74 => Some(128),
        0x200 => Some(1),
        0x75 => Some(0xff),
        0x76 => Some(0),
        0x490 => Some(33),
        0x494 => Some(47),
        _ => None,
    });
    expect(&values, Kind::MotherboardCelsius, 33.);
    expect(&values, Kind::VrmCelsius, 45.5);
    expect(&values, Kind::ChipsetCelsius, 47.);
}

#[test]
fn asrock_reverses_the_atx_inputs_and_older_parts_use_the_right_bank() {
    for (id, product, five, twelve) in [
        (0xd802, "B650M-HDV/M.2", 0x484, 0x481),
        (0xd42a, "B550M Pro4", 0x481, 0x484),
        (0xc560, "B450M Pro4", 0x48c, 0x484),
        (0xc330, "H61M-DGS", 0x25, 0x21),
    ] {
        let model = profile(id, "ASRock", product).wiring.unwrap();
        let values = model.metrics(|reg| match reg {
            r if r == five => Some(210),
            r if r == twelve => Some(228),
            0x5d => Some(1),
            0x551 if id == 0xc330 => Some(195),
            0x488 if id != 0xc330 => Some(195),
            0x100 => Some(1),
            0x73 => Some(37),
            0x74 => Some(128),
            0x480..=0x4ff if id == 0xc330 => panic!("bank 4 on NCT6776F"),
            _ => None,
        });
        expect(&values, Kind::Plus5Volts, 5.04);
        expect(&values, Kind::Plus12Volts, 12.0384);
        expect(&values, Kind::BatteryVolts, 3.12);
        expect(&values, Kind::MotherboardCelsius, 37.5);
    }
}

#[test]
fn conflicting_or_unidentified_inputs_stay_unread() {
    let model = profile(0xd42b, "ASUS", "ROG MAXIMUS XI FORMULA")
        .wiring
        .unwrap();
    let values = model.metrics(|reg| match reg {
        0x484 | 0x48a => panic!("unconfirmed divider, LHM #2614"),
        0x481 => Some(0x78),
        _ => None,
    });
    expect(&values, Kind::Plus5Volts, 4.8);
    assert_eq!(value(&values, Kind::Plus12Volts), None);
}

// LibreHardwareMonitor #2654, ASUS ROG STRIX X870-I GAMING WIFI. Only
// public sensor bytes, with independent whole-RPM registers for comparison.
#[test]
fn x870i_report_replays_the_voltage_temperature_and_tachometer_banks() {
    let chip = profile(0xd806, "ASUS", "ROG STRIX X870-I GAMING WIFI");
    for fail in [None, Some(0x481), Some(0x490)] {
        let io = BankedIo::new(0x4e, 3, |reg| match reg {
            _ if fail == Some(reg) => None,
            0x804f => Some(0x5c),
            0x4f => Some(0xa3),
            0x5d => Some(1),
            0x480..=0x488 => Some(
                [0x73, 0x7c, 0xd3, 0xd0, 0x7e, 0x80, 0x42, 0xd4, 0xcd][usize::from(reg - 0x480)],
            ),
            0x48a => Some(0x56),
            0x490 => Some(0x27),
            0x4b0..=0x4bb => Some(
                [0x3c, 0x1e, 0x3a, 7, 0xff, 31, 0xff, 31, 0xff, 31, 0xff, 31]
                    [usize::from(reg - 0x4b0)],
            ),
            0x4cc => Some(0x3b),
            0x4cd => Some(0x11),
            _ => panic!("unexpected register {reg:#x}"),
        });
        let data = chip.read(&io).unwrap();
        for (index, direct) in [(0, 0x2b4), (1, 0x2d4), (6, 0x2c4)] {
            assert!((data.fans[index].unwrap() - direct as f32).abs() < 1.);
        }
        expect(&data.metrics, Kind::Plus12Volts, 12.07584);
        expect(&data.metrics, Kind::VcoreVolts, 0.920);
        expect(&data.metrics, Kind::VddioVolts, 1.376);
        expect(&data.metrics, Kind::AvsbVolts, 3.376);
        expect(&data.metrics, Kind::Plus3v3Volts, 3.328);
        expect(&data.metrics, Kind::Standby3v3Volts, 3.392);
        expect(&data.metrics, Kind::BatteryVolts, 3.28);
        if fail == Some(0x481) {
            assert!(value(&data.metrics, Kind::Plus5Volts).is_none());
        } else {
            expect(&data.metrics, Kind::Plus5Volts, 4.97984);
        }
        assert_eq!(
            value(&data.metrics, Kind::MotherboardCelsius),
            (fail != Some(0x490)).then_some(39.)
        );
        assert_eq!(io.bank.get(), 3);
    }
    // #2613 returned a filled bus, not valid voltages or zero RPM.
    let filled = BankedIo::new(0x4e, 0, |_| Some(0xff));
    assert!(chip.read(&filled).is_none());
    assert_eq!(filled.bank.get(), 0);
}
