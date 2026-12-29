//! ASUS ROG STRIX X670E-A GAMING WIFI on NCT6799D only.
use super::valid;
use argus_core::hardware::{BoardMetric, BoardMetricKind as Kind};

pub(super) fn matches_board(vendor: Option<&str>, model: Option<&str>) -> bool {
    vendor.is_some_and(|v| v.trim().eq_ignore_ascii_case("ASUSTeK COMPUTER INC."))
        && model.is_some_and(|m| {
            m.trim()
                .eq_ignore_ascii_case("ROG STRIX X670E-A GAMING WIFI")
        })
}

// This board's divider network and temperature source identities are pinned
// in vendor/cpu-layouts/manifest.json. Vcore and termination are deliberately
// absent: the upstream board profile itself marks those mappings as wrong.
pub(super) fn board_metrics(read: impl Fn(u16) -> Option<u8>) -> Vec<BoardMetric> {
    let mut values = Vec::new();
    for (kind, channel, factor) in [
        (Kind::Plus5Volts, 1, 5.),
        (Kind::AvccVolts, 2, 2.),
        (Kind::Plus3v3Volts, 3, 2.),
        (Kind::Plus12Volts, 4, 12.),
        (Kind::Standby3v3Volts, 7, 2.),
        (Kind::BatteryVolts, 8, 2.),
    ] {
        if kind == Kind::BatteryVolts && read(0x5d).is_none_or(|v| v & 1 == 0) {
            continue;
        }
        if let Some(raw) = read(0x480 + channel).filter(|v| *v > 0 && *v != 255) {
            values.push(BoardMetric {
                kind,
                value: f32::from(raw) * 0.008 * factor,
            });
        }
    }
    let mut temperatures = [None; 2];
    // Multiplexed temperature registers are identified by their source, never
    // by the slot number. Prefer their half-degree samples over integer fallbacks.
    for (register, half, bit, selector) in [
        (0x73, 0x74, 7, 0x100),
        (0x75, 0x76, 7, 0x200),
        (0x77, 0x78, 7, 0x300),
        (0x79, 0x7a, 7, 0x800),
        (0x7b, 0x7c, 7, 0x900),
        (0x7d, 0x7e, 7, 0xa00),
        (0x4a0, 0x49e, 6, 0xb00),
        (0x4a2, 0x4a1, 7, 0xc00),
    ] {
        let Some(source @ 1..=2) = read(selector).map(|v| v & 31) else {
            continue;
        };
        let value = read(register).zip(read(half)).and_then(|(raw, fraction)| {
            valid(
                f64::from(raw as i8) + f64::from((fraction >> bit) & 1) * 0.5,
                1.,
                125.,
            )
        });
        if temperatures[source as usize - 1].is_none() {
            temperatures[source as usize - 1] = value;
        }
    }
    for (index, kind, fallback) in [
        (0, Kind::MotherboardCelsius, 0x490),
        (1, Kind::VrmCelsius, 0x491),
    ] {
        let value = temperatures[index]
            .or_else(|| read(fallback).and_then(|raw| valid(f64::from(raw as i8), 1., 125.)));
        if let Some(value) = value {
            values.push(BoardMetric { kind, value });
        }
    }
    values
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn board_dividers_and_mux_sources_require_the_exact_profile() {
        assert!(matches_board(
            Some("ASUSTeK COMPUTER INC."),
            Some("ROG STRIX X670E-A GAMING WIFI")
        ));
        assert!(!matches_board(
            Some("ASUSTeK COMPUTER INC."),
            Some("ROG STRIX X670E-E GAMING WIFI")
        ));
        assert!(!matches_board(None, Some("ROG STRIX X670E-A GAMING WIFI")));
        let readings = board_metrics(|r| match r {
            0x481 | 0x484 => Some(125),
            0x483 | 0x488 => Some(200),
            0x5d => Some(0), // VBAT disabled must not be enabled as a side effect.
            0x100 => Some(2),
            0x73 => Some(48),
            0x74 => Some(128),
            0x490 => Some(35),
            0x491 => Some(70),
            _ => None,
        });
        let value = |kind| readings.iter().find(|m| m.kind == kind).map(|m| m.value);
        assert_eq!(value(Kind::Plus5Volts), Some(5.));
        assert_eq!(value(Kind::Plus12Volts), Some(12.));
        assert_eq!(value(Kind::BatteryVolts), None);
        assert_eq!(value(Kind::VrmCelsius), Some(48.5));
        assert_eq!(value(Kind::MotherboardCelsius), Some(35.));
        assert!(board_metrics(|_| Some(255)).is_empty());
    }
}
