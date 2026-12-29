//! Board-specific voltage dividers and temperature wiring. A chip ID
//! alone never identifies a connector, voltage rail or temperature source.
pub(super) mod asus_ite;
pub(super) mod gigabyte;
mod nuvoton;

use super::{BoardMetric, valid};
use argus_core::hardware::BoardMetricKind as Kind;
pub(super) use nuvoton::Model;
use serde::Deserialize;

/// Broad plausibility limits for different ADC layouts. These reject
/// mismatched dividers and inactive channels, not out-of-tolerance supplies.
pub(super) fn rail_voltage(kind: Kind, volts: f64) -> Option<f32> {
    let (low, high) = match kind {
        Kind::Plus12Volts => (8., 16.),
        Kind::Plus5Volts => (3.5, 6.5),
        Kind::AvccVolts | Kind::AvsbVolts | Kind::Plus3v3Volts | Kind::Standby3v3Volts => {
            (2., 4.095)
        }
        Kind::BatteryVolts => (0.1, 4.095),
        Kind::VcoreVolts => (0.1, 2.4),
        Kind::SocVolts => (0.3, 2.),
        Kind::VddioVolts => (0.5, 2.4),
        Kind::DramVolts => (0.75, 2.5),
        _ => return None,
    };
    valid(volts, low, high)
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
pub(super) enum Vendor {
    #[serde(rename = "ASUS")]
    Asus,
    #[serde(rename = "ASRock")]
    Asrock,
    #[serde(rename = "MSI")]
    Msi,
}

impl Vendor {
    pub(super) fn from_smbios(name: &str) -> Option<Self> {
        let name = name.trim().trim_end_matches('.');
        for (vendor, aliases) in [
            (Self::Asus, ["ASUSTeK COMPUTER INC", "ASUS"]),
            (Self::Asrock, ["ASRock", "ASRock Inc"]),
            (Self::Msi, ["Micro-Star International Co., Ltd", "MSI"]),
        ] {
            if aliases.iter().any(|s| s.eq_ignore_ascii_case(name)) {
                return Some(vendor);
            }
        }
        None
    }
}

pub(super) fn detect(profile: &mut super::nct67xx::Profile, port: u16) {
    if let Some((vendor, product)) = identity() {
        apply(profile, port, &vendor, &product);
    }
}

/// These boards have a second Super I/O on the other configuration port.
/// The same silicon IDs also occur on unrelated single-controller boards.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Pair {
    AmdTaichi,
    X870Nova,
    Z790Taichi,
    Z790Nova,
}

impl Pair {
    pub(super) fn lookup(vendor: &str, product: &str) -> Option<Self> {
        if Vendor::from_smbios(vendor)? != Vendor::Asrock {
            return None;
        }
        match product.trim().to_ascii_uppercase().as_str() {
            "B650E TAICHI" | "B650E TAICHI LITE" | "X670E TAICHI" | "X870E TAICHI"
            | "X870E TAICHI LITE" => Some(Self::AmdTaichi),
            "X870E NOVA WIFI" => Some(Self::X870Nova),
            "Z790 TAICHI" | "Z790 TAICHI CARRARA" | "Z790 TAICHI LITE" => Some(Self::Z790Taichi),
            "Z790 NOVA WIFI" => Some(Self::Z790Nova),
            _ => None,
        }
    }
}

pub(super) fn apply(profile: &mut super::nct67xx::Profile, port: u16, vendor: &str, product: &str) {
    let pair = Pair::lookup(vendor, product);
    let Some(vendor) = Vendor::from_smbios(vendor) else {
        return;
    };
    let product = product.trim();
    // Check the SIO part numbers in each ASRock manual's block diagram.
    if vendor == Vendor::Asrock {
        if profile.name == "NCT6799D"
            && (matches!(pair, Some(Pair::AmdTaichi | Pair::X870Nova))
                || product.eq_ignore_ascii_case("B650M-HDV/M.2"))
        {
            profile.name = "NCT6796DS";
        } else if profile.name == "NCT6796DR" {
            match pair {
                Some(Pair::X870Nova) => profile.as_nct5585(1 << 1),
                Some(Pair::Z790Taichi) => profile.as_nct5585(1 | 1 << 1 | 1 << 6),
                // LHM #1278: both chips have the same ID. The ASRock
                // configuration puts VRM and MOS on port 0x4e only.
                Some(Pair::Z790Nova) if port == 0x2e => profile.name = "NCT6796DE",
                Some(Pair::Z790Nova) if port == 0x4e => profile.as_nct5585(0b11),
                None if product.eq_ignore_ascii_case("Z790 Pro RS")
                    || product.eq_ignore_ascii_case("Z790 Pro RS WiFi") =>
                {
                    profile.name = "NCT6796DE"
                }
                _ => {}
            }
        }
    }
    profile.wiring = Model::lookup(profile.name, vendor, product);
}

pub(super) fn identity() -> Option<(String, String)> {
    let board = argus_core::hardware::board_identity();
    Some((board.manufacturer?, board.product?))
}
