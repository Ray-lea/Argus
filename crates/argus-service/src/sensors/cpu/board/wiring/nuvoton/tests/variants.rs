//! Boards which share a controller or input number but use different wiring.
use super::*;

#[test]
fn x570_headers_leave_the_separate_monitor_and_thermal_inputs_alone() {
    for name in [
        "MEG X570 ACE (MS-7C35)",
        "MEG X570 UNIFY",
        "MPG X570 GAMING PLUS (MS-7C37)",
    ] {
        let chip = profile(0xd451, "Micro-Star International Co., Ltd.", name);
        let map = chip.wiring.unwrap();
        let values = map.metrics(|reg| match reg {
            0x480 => Some(136),
            0x481 => Some(125),
            0x482 => Some(201),
            0x483 => Some(211),
            0x484 => Some(126),
            0x48c => Some(130),
            0x48d => Some(84),
            0x486 | 0x48b => panic!("thermistor used as a voltage"),
            0x490 => Some(36),
            0x491 => Some(42),
            0x492 => Some(49),
            0x494 => Some(51),
            _ => None,
        });
        expect(&values, Kind::Plus5Volts, 5.);
        expect(&values, Kind::Plus12Volts, 12.096);
        expect(&values, Kind::VcoreVolts, 1.088);
        expect(&values, Kind::SocVolts, 1.04);
        expect(&values, Kind::DramVolts, 1.344);
        expect(&values, Kind::MotherboardCelsius, 36.);
        expect(&values, Kind::VrmCelsius, 49.);
        expect(&values, Kind::ChipsetCelsius, 51.);
        assert_eq!(
            value(&values, Kind::CpuSocketCelsius),
            name.starts_with("MEG").then_some(42.)
        );
        assert_eq!(map.headers[..2], [Some("PUMP_FAN1"), Some("CPU_FAN1")]);
        assert_eq!(map.headers[5..], [Some("SYS_FAN4"), Some("PCH_FAN")]);
        assert!(!map.headers.contains(&Some("SYS_FAN5")));
    }
    assert!(
        profile(0xd451, "MSI", "MEG X570 ACE MAX (MS-7C35)")
            .wiring
            .is_none()
    );
    assert!(profile(0xd42b, "MSI", "MEG X570 ACE").wiring.is_none());
}

#[test]
fn steel_legend_and_pro_rs_use_the_same_atx_inputs_but_not_the_same_dimm_supply() {
    for (id, model, ddr4) in [
        (0xd42b, "Z690 Steel Legend WiFi 6E", true),
        (0xd42a, "Z790 Pro RS WiFi", false),
    ] {
        let chip = profile(id, "ASRock", model);
        let wiring = chip.wiring.unwrap();
        let values = wiring.metrics(|r| match r {
            0x481 => Some(211),
            0x484 => Some(124),
            0x486 if ddr4 => Some(163),
            0x486 => panic!("DDR5 VDD_CPU must not be reported as DIMM voltage"),
            0x490 => Some(34),
            0x491 => Some(43),
            _ => None,
        });
        expect(&values, Kind::Plus5Volts, 5.064);
        expect(&values, Kind::Plus12Volts, 11.904);
        assert_eq!(value(&values, Kind::DramVolts), ddr4.then_some(1.304));
        assert_eq!(value(&values, Kind::VrmCelsius), ddr4.then_some(43.));
        assert_eq!(wiring.headers[6], Some("CHA_FAN5"));
    }
}

#[test]
fn x570_taichi_uses_the_amd_dividers_and_fan_order() {
    let chip = profile(0xd42a, "ASRock", "X570 Taichi");
    let model = chip.wiring.unwrap();
    let values = model.metrics(|r| match r {
        0x480 => Some(73),
        0x484 => Some(227),
        0x485 => Some(135),
        0x486 => Some(169),
        _ => None,
    });
    expect(&values, Kind::VcoreVolts, 1.168);
    expect(&values, Kind::Plus12Volts, 11.9856);
    expect(&values, Kind::SocVolts, 1.08);
    expect(&values, Kind::DramVolts, 1.352);
    assert_eq!(model.headers[5..], [Some("SB_FAN1"), Some("CHA_FAN4")]);
}
