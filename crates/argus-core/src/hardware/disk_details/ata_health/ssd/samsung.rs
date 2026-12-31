//! Samsung consumer and enterprise SATA layouts.
use super::{Drive, Profile};

pub(super) fn profile(drive: &Drive<'_>) -> Option<Profile> {
    let model = drive.model;
    let samsung = model.strip_prefix("SAMSUNG ").unwrap_or(model);
    let consumer = Profile {
        life_ids: &[177],
        shutdown_ids: &[235],
        ..Profile::standard(Some(512))
    };
    if [
        "MZ7KM",
        "MZ7KH",
        "MZ7LM",
        "MZ7L3",
        "SSD 883 DCT ",
        "SSD PM863",
        "SSD SM863",
        "SSD PM883",
        "SSD SM883",
        "SSD PM893",
    ]
    .iter()
    .any(|prefix| samsung.starts_with(prefix))
        || samsung.strip_prefix("MZ7LH").is_some_and(|part| {
            ["240", "480", "960", "1T9", "3T8", "7T6"]
                .iter()
                .any(|size| part.starts_with(size))
        })
    {
        return Some(Profile {
            life_ids: &[233, 177],
            ..consumer
        });
    }
    // #979: normalized B1 and 512-byte F1/F2 counters, confirmed by HWiNFO.
    if model == "SAMSUNG SSD PM851A MSATA 1TB" && drive.has(&[177, 241, 242]) {
        return Some(consumer);
    }
    if [
        "SSD 750 ", "SSD 830 ", "SSD 840 ", "SSD 850 ", "SSD 860 ", "SSD 870 ",
    ]
    .iter()
    .any(|prefix| samsung.starts_with(prefix))
        && model.starts_with("SAMSUNG ")
        || [
            "MZ7PC", "MZMPC", "MZ7TD", "MZMTD", "MZ7PD", "MZ7TE", "MZNTE", "MZ7LN", "MZNLN",
            "MZYLN",
        ]
        .iter()
        .any(|prefix| samsung.starts_with(prefix))
    {
        return Some(consumer);
    }
    None
}
