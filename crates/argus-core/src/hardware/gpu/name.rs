//! Resolve generic or internal GPU names from the matching display device:
//! Radeon PRO cards that report the generic integrated string, and Qualcomm
//! Adreno adapters that report an internal numeric code instead of the
//! official marketing name.

fn normalized(value: &str) -> String {
    let mut key = value.to_ascii_lowercase().replace("(tm)", "");
    key.retain(|c| !c.is_whitespace() && c != '™');
    key
}

fn strip_brand_marks(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut rest = value;
    while !rest.is_empty() {
        if rest.get(..3).is_some_and(|s| s.eq_ignore_ascii_case("(r)")) {
            rest = &rest[3..];
            continue;
        }
        if rest
            .get(..4)
            .is_some_and(|s| s.eq_ignore_ascii_case("(tm)"))
        {
            rest = &rest[4..];
            continue;
        }
        let ch = rest.chars().next().expect("non-empty string");
        rest = &rest[ch.len_utf8()..];
        if ch != '®' && ch != '™' {
            out.push(ch);
        }
    }
    out
}

fn clean_words(value: &str) -> Vec<&str> {
    value.split_whitespace().collect()
}

fn is_qualcomm_vendor(vendor: Option<u32>) -> bool {
    matches!(vendor, Some(0x5143 | 0x4D4F4351))
}

/// D3DKMT's `AdapterString` on Qualcomm SoCs can be an internal code such as
/// “Adreno 741” instead of the marketing model name.
fn is_qualcomm_internal_code(value: &str) -> bool {
    if value.chars().any(char::is_control) {
        return false;
    }
    let cleaned = strip_brand_marks(value);
    let mut words = clean_words(&cleaned);
    if words
        .first()
        .is_some_and(|word| word.eq_ignore_ascii_case("qualcomm"))
    {
        words.remove(0);
    }
    if words
        .last()
        .is_some_and(|word| word.eq_ignore_ascii_case("gpu"))
    {
        words.pop();
    }
    words.len() == 2
        && words[0].eq_ignore_ascii_case("adreno")
        && !words[1].is_empty()
        && words[1].chars().all(|c| c.is_ascii_digit())
}

/// The official Adreno marketing name from a PnP property. It is returned
/// unchanged to match Task Manager, including marks such as `(R)` and `(TM)`
/// and the trailing `GPU`: “Qualcomm(R) Adreno(TM) X1-85 GPU” stays as is.
/// Generic names and bare internal numeric codes are refused so a missing
/// official name falls back to the adapter string.
fn qualcomm_marketing_name(value: &str) -> Option<String> {
    if value.chars().any(char::is_control) {
        return None;
    }
    let cleaned = strip_brand_marks(value);
    let mut words = clean_words(&cleaned);
    if words
        .last()
        .is_some_and(|word| word.eq_ignore_ascii_case("gpu"))
    {
        words.pop();
    }
    let brand_index = if words
        .first()
        .is_some_and(|word| word.eq_ignore_ascii_case("qualcomm"))
    {
        1
    } else {
        0
    };
    if !words
        .get(brand_index)
        .is_some_and(|word| word.eq_ignore_ascii_case("adreno"))
    {
        return None;
    }
    let model = words.get(brand_index + 1..)?;
    if model.is_empty() {
        return None;
    }
    if model.len() == 1
        && (model[0].eq_ignore_ascii_case("graphics") || model[0].eq_ignore_ascii_case("gpu"))
    {
        return None;
    }
    if model.len() == 1 && model[0].chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    Some(value.to_owned())
}

fn radeon_pro_model(value: &str) -> bool {
    if value.chars().any(char::is_control) {
        return false;
    }
    let key = normalized(value);
    let key = key.strip_prefix("amd").unwrap_or(&key);
    let Some(model) = key.strip_prefix("radeonpro") else {
        return false;
    };
    model.starts_with(|c: char| c.is_ascii_alphanumeric())
        && !matches!(model, "graphics" | "series")
        && value
            .split_whitespace()
            .any(|s| s.eq_ignore_ascii_case("pro"))
}

/// Keep the original spelling for preferences only when the display name changes.
pub(super) fn resolve<I: Iterator<Item = String>>(
    reported: String,
    vendor: Option<u32>,
    names: impl FnOnce() -> I,
) -> (String, Option<String>) {
    if vendor == Some(0x1002) && normalized(&reported) == "amdradeongraphics" {
        if let Some(model) = names().find(|value| radeon_pro_model(value)) {
            return (model, Some(reported));
        }
    } else if is_qualcomm_vendor(vendor)
        && is_qualcomm_internal_code(&reported)
        && let Some(model) = names().find_map(|value| qualcomm_marketing_name(&value))
    {
        return (model, Some(reported));
    }
    (reported, None)
}

#[cfg(test)]
mod tests {
    use super::*;

    const GENERIC: &str = "AMD Radeon(TM) Graphics";
    const AMD: Option<u32> = Some(0x1002);
    const QUALCOMM: Option<u32> = Some(0x5143);
    const QUALCOMM_D3D: Option<u32> = Some(0x4D4F4351);

    #[test]
    fn generic_adapter_uses_a_specific_model_from_the_same_device() {
        for (reported, model) in [
            (GENERIC, "AMD Radeon PRO W6600"),
            (GENERIC, "AMD Radeon Pro SSG"),
            (GENERIC, "Radeon Pro WX Vega M GL"),
            (GENERIC, "Radeon PRO W7800 48GB"),
            ("AMD Radeon Graphics", "AMD Radeon PRO W 6600"),
            ("AMD Radeon™ Graphics", "AMD Radeon(TM) Pro W6600M"),
            (" amd radeon(tm) GRAPHICS ", "Radeon Pro WX 7100"),
        ] {
            for candidates in [
                [model, GENERIC, GENERIC],
                [GENERIC, model, GENERIC],
                [GENERIC, GENERIC, model],
            ] {
                assert_eq!(
                    resolve(reported.into(), AMD, || candidates
                        .into_iter()
                        .map(str::to_owned)),
                    (model.into(), Some(reported.into()))
                );
            }
        }
    }

    #[test]
    fn qualcomm_internal_adreno_code_uses_the_devices_official_marketing_name() {
        for (vendor, reported, official) in [
            (
                QUALCOMM_D3D,
                "Adreno 741",
                "Qualcomm(R) Adreno(TM) X1-85 GPU",
            ),
            (QUALCOMM, "Adreno 741", "Qualcomm(R) Adreno(TM) X1-85 GPU"),
            (
                QUALCOMM_D3D,
                "Adreno 741",
                "Qualcomm(R) Adreno(TM) X1-45 GPU",
            ),
            (
                QUALCOMM,
                "Adreno(TM) 741",
                "Qualcomm(R) Adreno(TM) X1-45 GPU",
            ),
            (QUALCOMM_D3D, "Adreno 741 GPU", "Qualcomm Adreno X1-85"),
            (QUALCOMM_D3D, "Adreno 741", "Adreno(TM) X1-45 GPU"),
        ] {
            for candidates in [
                [official, "Qualcomm(R) Adreno(TM) GPU", ""],
                ["Qualcomm(R) Adreno(TM) GPU", official, ""],
            ] {
                assert_eq!(
                    resolve(reported.into(), vendor, || candidates
                        .into_iter()
                        .map(str::to_owned)),
                    (official.into(), Some(reported.into()))
                );
            }
        }
    }

    #[test]
    fn qualcomm_missing_or_generic_official_name_keeps_the_reported_code() {
        let candidates = [
            "Qualcomm(R) Adreno(TM) GPU",
            "Qualcomm(R) Adreno(TM) Graphics",
            "Qualcomm(R) Adreno(TM) 741 GPU",
            "Adreno(TM) 741",
            "NVIDIA GeForce RTX 4060 Laptop GPU",
            "GPU 0",
            "",
            "Qualcomm(R) Adreno(TM) X1-85 GPU\nGPU 1",
        ];
        assert_eq!(
            resolve("Adreno 741".into(), QUALCOMM_D3D, || candidates
                .into_iter()
                .map(str::to_owned)),
            ("Adreno 741".into(), None)
        );
        assert_eq!(
            resolve("Adreno 741".into(), QUALCOMM, std::iter::empty),
            ("Adreno 741".into(), None)
        );
    }

    #[test]
    fn qualcomm_marketing_names_and_other_names_skip_pnp_queries() {
        for (vendor, name) in [
            (QUALCOMM_D3D, "Qualcomm(R) Adreno(TM) X1-85 GPU"),
            (QUALCOMM, "Qualcomm Adreno X1-85"),
            (QUALCOMM_D3D, "Adreno 8cx Gen 3"),
            (QUALCOMM_D3D, ""),
            (Some(0x10de), "Adreno 741"),
            (AMD, "Adreno 741"),
            (None, "Adreno 741"),
        ] {
            assert_eq!(
                resolve(name.into(), vendor, || -> std::iter::Empty<String> {
                    panic!("unexpected name query for {name}")
                }),
                (name.into(), None)
            );
        }
    }

    #[test]
    fn concrete_models_and_other_vendors_skip_pnp_name_queries() {
        for (vendor, name) in [
            (AMD, "AMD Radeon PRO W6600"),
            (AMD, "AMD Radeon(TM) 780M Graphics"),
            (AMD, "AMD Radeon RX 7900 XTX"),
            (AMD, "AMD Radeon(TM) Graphics 2"),
            (AMD, ""),
            (Some(0x10de), "NVIDIA GeForce RTX 4060 Laptop GPU"),
            (Some(0x8086), "Intel(R) UHD Graphics 770"),
            (Some(0x8086), "Intel(R) Arc(TM) A770 Graphics"),
            (Some(0x1414), "Microsoft Basic Render Driver"),
            (Some(0x10de), GENERIC),
            (None, GENERIC),
        ] {
            assert_eq!(
                resolve(name.into(), vendor, || -> std::iter::Empty<String> {
                    panic!("unexpected name query for {name}")
                }),
                (name.into(), None)
            );
        }
    }

    #[test]
    fn generic_integrated_graphics_and_unusable_properties_keep_the_reported_name() {
        let candidates = [
            GENERIC,
            "AMD Radeon Graphics",
            "AMD Radeon(TM) 780M Graphics",
            "AMD Radeon RX 6600",
            "NVIDIA RTX A6000",
            "GPU 0",
            "",
            "AMD Radeon PRO",
            "AMD Radeon PRO Graphics",
            "AMD Radeon PRO Series",
            "AMD Radeon Professional",
            "AMD Radeon PRO W6600\nGPU 1",
        ];
        assert_eq!(
            resolve(GENERIC.into(), AMD, || candidates
                .into_iter()
                .map(str::to_owned)),
            (GENERIC.into(), None)
        );
        assert_eq!(
            resolve(GENERIC.into(), AMD, std::iter::empty),
            (GENERIC.into(), None)
        );
    }
}
