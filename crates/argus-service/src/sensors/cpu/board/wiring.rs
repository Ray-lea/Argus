//! Board-specific voltage dividers and temperature wiring. A chip ID
//! alone never identifies a connector, voltage rail or temperature source.
pub(super) mod gigabyte;
mod nuvoton;

use super::{BoardMetric, valid};
pub(super) use nuvoton::Model;
use serde::Deserialize;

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

pub(super) fn detect(profile: &mut super::nct67xx::Profile) {
    if let Some((vendor, product)) = identity() {
        apply(profile, &vendor, &product);
    }
}

/// These boards have a second Super I/O on the other configuration port.
/// The same silicon IDs also occur on unrelated single-controller boards.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Pair {
    X870Taichi,
    X870Nova,
    Z790Taichi,
}

impl Pair {
    pub(super) fn lookup(vendor: &str, product: &str) -> Option<Self> {
        if Vendor::from_smbios(vendor)? != Vendor::Asrock {
            return None;
        }
        match product.trim().to_ascii_uppercase().as_str() {
            "X870E TAICHI" | "X870E TAICHI LITE" => Some(Self::X870Taichi),
            "X870E NOVA WIFI" => Some(Self::X870Nova),
            "Z790 TAICHI" | "Z790 TAICHI CARRARA" => Some(Self::Z790Taichi),
            _ => None,
        }
    }
}

pub(super) fn apply(profile: &mut super::nct67xx::Profile, vendor: &str, product: &str) {
    let pair = Pair::lookup(vendor, product);
    let Some(vendor) = Vendor::from_smbios(vendor) else {
        return;
    };
    let product = product.trim();
    // Check the SIO part numbers in each ASRock manual's block diagram.
    if vendor == Vendor::Asrock {
        if profile.name == "NCT6799D"
            && (matches!(pair, Some(Pair::X870Taichi | Pair::X870Nova))
                || product.eq_ignore_ascii_case("B650M-HDV/M.2"))
        {
            profile.name = "NCT6796DS";
        } else if profile.name == "NCT6796DR" {
            match pair {
                Some(Pair::X870Nova) => profile.as_nct5585(1 << 1),
                Some(Pair::Z790Taichi) => profile.as_nct5585(1 | 1 << 1 | 1 << 6),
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
