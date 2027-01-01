//! Some Radeon PRO drivers report the same adapter string as integrated
//! graphics. Use the full name from the matching display device in that case.

fn normalized(value: &str) -> String {
    let mut key = value.to_ascii_lowercase().replace("(tm)", "");
    key.retain(|c| !c.is_whitespace() && c != '™');
    key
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
    if vendor == Some(0x1002)
        && normalized(&reported) == "amdradeongraphics"
        && let Some(model) = names().find(|value| radeon_pro_model(value))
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
