//! Gigabyte ITE board layouts from LibreHardwareMonitor. The data file and
//! sources are pinned in vendor/cpu-layouts/manifest.json. Only fixed input
//! combinations below are accepted. No register address comes from SMBIOS.
use super::{BoardMetric, identity, valid};
use argus_core::hardware::BoardMetricKind as Kind;
use serde::Deserialize;

const TABLE: &str = include_str!("../../../../../vendor/cpu-layouts/gigabyte-ite.json");

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Group<'a> {
    chip: &'a str,
    divider: Divider,
    vrm: u8,
    chipset: u8,
    #[serde(borrow)]
    models: Vec<&'a str>,
}

#[derive(Deserialize)]
enum Divider {
    #[serde(rename = "6.49/10")]
    R649,
    #[serde(rename = "6.5/10")]
    R650,
    #[serde(rename = "29.4/45.3")]
    R2940,
}

pub(in super::super) struct Wiring {
    factor: f32,
    vrm: u8,
    chipset: u8,
    pub(in super::super) fan_headers: [Option<&'static str>; 6],
}

pub(in super::super) fn is_vendor(name: &str) -> bool {
    name.trim()
        .eq_ignore_ascii_case("Gigabyte Technology Co., Ltd.")
}

pub(in super::super) fn detect(chip: &str) -> Option<Wiring> {
    if !matches!(chip, "IT8686E" | "IT8688E" | "IT8689E" | "IT8696E") {
        return None;
    }
    let (vendor, product) = identity()?;
    lookup(chip, &vendor, &product)
}

pub(in super::super) fn lookup(chip: &str, vendor: &str, product: &str) -> Option<Wiring> {
    if !is_vendor(vendor) {
        return None;
    }
    // Parse once during chip detection. Only the selected wiring survives.
    let groups: Vec<Group<'_>> = serde_json::from_str(TABLE).ok()?;
    let group = groups.into_iter().find(|g| {
        g.chip == chip
            && g.models
                .iter()
                .any(|name| name.eq_ignore_ascii_case(product.trim()))
    })?;
    let factor = 1.
        + match group.divider {
            Divider::R649 => 6.49 / 10.,
            Divider::R650 => 6.5 / 10.,
            Divider::R2940 => 29.4 / 45.3,
        };
    let (vrm, chipset) = match (group.vrm, group.chipset) {
        (4, 1) => (0x2d, 0x2a),
        (4, 5) => (0x2d, 0x2e),
        (1, 4) => (0x2a, 0x2d),
        _ => return None,
    };
    // #1152: F6/F7 BIOS fan table, primary inputs 0..4 on this PCB.
    // Leave the other headers and all look-alike board revisions unnamed.
    let mut fan_headers = [None; 6];
    if chip == "IT8696E" && product.trim().eq_ignore_ascii_case("X870E AORUS PRO X3D") {
        fan_headers[0] = Some("CPU_FAN");
        fan_headers[1] = Some("SYS_FAN1");
        fan_headers[2] = Some("SYS_FAN2");
        fan_headers[3] = Some("SYS_FAN3");
        fan_headers[4] = Some("CPU_OPT");
    }
    Some(Wiring {
        factor,
        vrm,
        chipset,
        fan_headers,
    })
}

impl Wiring {
    pub(in super::super) fn metrics(
        &self,
        read: impl Fn(u8) -> Option<u8>,
        low: Option<u8>,
    ) -> Vec<BoardMetric> {
        let mut values = Vec::with_capacity(7);
        for (kind, input, scale) in [
            (Kind::Plus3v3Volts, 1, self.factor),
            (Kind::Plus12Volts, 2, 6.),
            (Kind::Plus5Volts, 3, 2.5),
            (Kind::Standby3v3Volts, 7, 2.),
        ] {
            // VIN7 has no fractional bits. VBAT would require triggering a
            // conversion, so it is intentionally absent from this profile.
            let fraction = if input == 7 {
                0
            } else if let Some(bits) = low {
                (bits >> (2 * input)) & 3
            } else {
                continue;
            };
            if let Some(raw @ 1..=254) = read(0x20 + input) {
                let value = (f32::from(raw) * 0.012 + f32::from(fraction) * 0.003) * scale;
                values.push(BoardMetric { kind, value });
            }
        }
        // TEMP5/6 double as voltage inputs. Linux it87 uses the high bit of
        // each two-bit selector to distinguish temperature from voltage.
        let mux = read(0x77).filter(|&v| v != 0xff).unwrap_or(0);
        for (kind, reg) in [
            (Kind::MotherboardCelsius, 0x29),
            (Kind::VrmCelsius, self.vrm),
            (Kind::ChipsetCelsius, self.chipset),
        ] {
            if (reg == 0x2d && mux & 0x08 == 0) || (reg == 0x2e && mux & 0x20 == 0) {
                continue;
            }
            if let Some(value) = read(reg).and_then(|v| valid(f64::from(v as i8), 1., 125.)) {
                values.push(BoardMetric { kind, value });
            }
        }
        values
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    const VENDOR: &str = "Gigabyte Technology Co., Ltd.";

    #[test]
    fn primary_headers_follow_the_exact_board_and_preserve_channel_gaps() {
        let table = |name| lookup("IT8696E", VENDOR, name).unwrap().fan_headers;
        assert_eq!(
            table(" x870e aorus pro x3d "),
            [
                Some("CPU_FAN"),
                Some("SYS_FAN1"),
                Some("SYS_FAN2"),
                Some("SYS_FAN3"),
                Some("CPU_OPT"),
                None
            ]
        );
        assert_eq!(table("X870E AORUS PRO X3D ICE"), [None; 6]);
        assert!(lookup("IT8689E", VENDOR, "X870E AORUS PRO X3D").is_none());
        assert!(lookup("IT8696E", "Other", "X870E AORUS PRO X3D").is_none());
    }

    #[test]
    fn embedded_table_only_contains_unique_exact_models_and_known_routes() {
        let groups: Vec<Group<'_>> = serde_json::from_str(TABLE).unwrap();
        let mut seen = HashSet::new();
        for group in groups {
            assert!(matches!(
                group.chip,
                "IT8686E" | "IT8688E" | "IT8689E" | "IT8696E"
            ));
            assert!(lookup(group.chip, VENDOR, group.models[0]).is_some());
            for name in group.models {
                assert!(!name.is_empty() && name == name.trim());
                assert!(seen.insert(name.to_ascii_uppercase()), "{name}");
            }
        }
        assert!(seen.len() >= 821);
        let product = "B450M S2H";
        assert!(lookup("IT8686E", VENDOR, " b450m s2h ").is_some());
        assert!(lookup("IT8688E", VENDOR, product).is_none());
        assert!(lookup("IT8686E", "Other", product).is_none());
        assert!(lookup("IT8686E", VENDOR, "B450M S2H V2").is_none());
    }

    #[test]
    fn similar_boards_use_their_own_dividers_and_temperature_sources() {
        for (chip, name, factor, vrm, chipset) in [
            ("IT8686E", "B450M S2H", 1.65, 52., 38.),
            ("IT8689E", "B550M AORUS ELITE", 1.65, 52., 46.),
            ("IT8689E", "B650 EAGLE AX", 1. + 29.4 / 45.3, 52., 38.),
            ("IT8696E", "B850 AORUS ARI", 1.649, 38., 52.),
        ] {
            let wiring = lookup(chip, VENDOR, name).unwrap();
            let readings = wiring.metrics(
                |reg| {
                    Some(match reg {
                        0x21..=0x23 => 167,
                        0x27 => 138,
                        0x29 => 32,
                        0x2a => 38,
                        0x2d => 52,
                        0x2e => 46,
                        0x77 => 0x28,
                        _ => panic!("unexpected input {reg:#x}"),
                    })
                },
                Some(0),
            );
            let value = |kind| readings.iter().find(|m| m.kind == kind).unwrap().value;
            assert_eq!(readings.len(), 7);
            assert!((value(Kind::Plus3v3Volts) - 2.004 * factor).abs() < 0.00001);
            assert_eq!(value(Kind::MotherboardCelsius), 32.);
            assert_eq!(value(Kind::VrmCelsius), vrm);
            assert_eq!(value(Kind::ChipsetCelsius), chipset);
        }
    }

    #[test]
    fn inactive_or_repurposed_inputs_are_never_reported() {
        let wiring = lookup("IT8689E", VENDOR, "B550M AORUS ELITE").unwrap();
        for mux in [None, Some(0xff), Some(0x14)] {
            let readings = wiring.metrics(
                |reg| match reg {
                    0x77 => mux,
                    0x21 | 0x23 => Some(0),
                    0x22 | 0x27 => Some(255),
                    0x29 => Some(127),
                    _ => panic!("unexpected input {reg:#x}"),
                },
                Some(0xff),
            );
            assert!(readings.is_empty());
        }
    }
}
