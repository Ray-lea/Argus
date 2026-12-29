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

fn apply(profile: &mut super::nct67xx::Profile, vendor: &str, product: &str) {
    let Some(vendor) = Vendor::from_smbios(vendor) else {
        return;
    };
    let product = product.trim();
    // ASRock reuses the IDs of two other Nuvoton parts (LHM #2005).
    if vendor == Vendor::Asrock {
        let nova = product.eq_ignore_ascii_case("X870E Nova WiFi");
        if profile.name == "NCT6799D" && (nova || product.eq_ignore_ascii_case("B650M-HDV/M.2")) {
            profile.name = "NCT6796DS";
        } else if profile.name == "NCT6796DR" && nova {
            profile.name = "NCT5585D";
        }
    }
    profile.wiring = Model::lookup(profile.name, vendor, product);
}

pub(super) fn identity() -> Option<(String, String)> {
    let board = argus_core::hardware::board_identity();
    Some((board.manufacturer?, board.product?))
}
