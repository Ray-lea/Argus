use super::*;
use crate::sensors::cpu::board::tests::BankedIo;

fn value(readings: &Readings, kind: Kind) -> Option<f32> {
    readings
        .metrics
        .iter()
        .find(|m| m.kind == kind)
        .map(|m| m.value)
}

fn frame(wiring: Wiring, enabled: u8) -> Readings {
    let mut result = Readings::default();
    wiring.read(
        &BankedIo::new(6, 0, |r| {
            Some(match r {
                0x20 => 57,
                0x21 => 62,
                0x22 => 184,
                0x23 => 185,
                0x24 => 51,
                0x2a => 32,
                0x2b => 43,
                0x2d => 55,
                0x2e => 57,
                _ => panic!("unexpected sensor {r:#x}"),
            })
        }),
        enabled,
        &mut result,
    );
    result
}

#[test]
fn a_chip_match_does_not_transfer_the_routes_to_a_similar_model() {
    for (chip, name, board) in [
        (0x8655, "PRIME B350-PLUS", Wiring::PrimeB350),
        (0x8655, "TUF B450M-PRO GAMING", Wiring::TufB450M),
        (0x8665, "PRIME B450-PLUS", Wiring::PrimeB450),
        (0x8665, "PRIME X370-PRO", Wiring::PrimeX370),
        (0x8665, "CROSSHAIR VI HERO", Wiring::CrosshairVi),
        (0x8665, "TUF GAMING B450-PLUS II", Wiring::TufB450),
        (0x8665, "ROG STRIX B450-F GAMING", Wiring::StrixB450),
        (0x8665, "TUF X470-PLUS GAMING", Wiring::StrixB450),
        (0x8665, "ROG STRIX X470-I GAMING", Wiring::StrixX470I),
        (0x8665, "ROG ZENITH EXTREME", Wiring::Zenith),
    ] {
        assert_eq!(
            lookup(chip, "ASUSTeK COMPUTER INC.", &name.to_lowercase()),
            Some(board)
        );
        assert_eq!(lookup(chip, "ASRock", name), None);
        assert_eq!(lookup(0x8625, "ASUS", name), None);
        assert_eq!(lookup(chip, "ASUS", &format!("{name} II")), None);
        assert!(board.headers().len() <= if chip == 0x8655 { 3 } else { 6 });
        for header in board.headers().iter().flatten() {
            let reading = argus_core::hardware::CpuFanReading {
                header: Some((*header).to_owned()),
                ..Default::default()
            };
            assert_eq!(reading.header_name(), Some(*header));
        }
    }
    assert_eq!(lookup(0x8665, "ASUS", "PRIME B350-PLUS"), None);
    assert_eq!(lookup(0x8655, "ASUS", "PRIME B450-PLUS"), None);
}

#[test]
fn the_same_pins_can_be_probes_sockets_or_chipset_thermistors() {
    let tuf = frame(Wiring::StrixB450, 0xff);
    assert_eq!(value(&tuf, Kind::MotherboardCelsius), Some(32.));
    assert_eq!(value(&tuf, Kind::ChipsetCelsius), Some(43.));
    assert_eq!(value(&tuf, Kind::VrmCelsius), None);
    let strix = frame(Wiring::StrixX470I, 0xff);
    assert_eq!(value(&strix, Kind::Probe1Celsius), Some(43.));
    assert_eq!(value(&strix, Kind::VrmCelsius), Some(55.));
    assert_eq!(value(&strix, Kind::ChipsetCelsius), None);
    let zenith = frame(Wiring::Zenith, 0xff);
    assert_eq!(value(&zenith, Kind::CpuSocketCelsius), Some(43.));
    assert_eq!(value(&zenith, Kind::VrmCelsius), Some(57.));
    assert_eq!(value(&zenith, Kind::DramVolts), None);
}

#[test]
fn external_voltage_dividers_and_enables_are_board_specific() {
    let hero = frame(Wiring::CrosshairVi, 0xff);
    assert_eq!(value(&hero, Kind::VcoreVolts), Some(1.2426));
    assert_eq!(value(&hero, Kind::DramVolts), Some(1.3516));
    assert_eq!(value(&hero, Kind::SocVolts), Some(1.1118));
    assert_eq!(value(&hero, Kind::Plus12Volts), Some(12.0336));
    assert_eq!(value(&hero, Kind::Plus5Volts), Some(5.04125));
    let prime = frame(Wiring::PrimeX370, 0x09);
    assert_eq!(value(&prime, Kind::VcoreVolts), Some(0.6213));
    assert_eq!(value(&prime, Kind::Plus12Volts), None);
    assert_eq!(value(&prime, Kind::Plus5Volts), Some(5.04125));
    assert_eq!(prime.headers[5], Some("W_PUMP+"));
    let partial = frame(Wiring::PrimeB450, 0xff);
    assert!(partial.metrics.is_empty());
    assert_eq!(partial.headers[3], None);
    assert_eq!(partial.headers[5], Some("AIO_PUMP"));
}

#[test]
fn no_reads_for_disabled_voltages_and_no_temperature_from_an_open_diode() {
    for fill in [None, Some(127), Some(0xff), Some(0)] {
        let mut result = Readings::default();
        Wiring::TufB450.read(
            &BankedIo::new(6, 0, |r| {
                assert_eq!(r, 0x2a);
                fill
            }),
            0,
            &mut result,
        );
        assert!(result.metrics.is_empty());
        assert_eq!(result.headers[4], None);
        assert_eq!(result.headers[5], Some("AIO_PUMP"));
    }
}
