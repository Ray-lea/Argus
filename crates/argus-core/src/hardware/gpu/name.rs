//! Resolve generic Radeon adapter strings using the matching display device.

#[derive(Default)]
pub(super) struct DeviceNames {
    pub device: Option<String>,
    pub driver: Option<String>,
    pub friendly: Option<String>,
}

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
    let Some(model) = key.strip_prefix("radeonprow") else {
        return false;
    };
    // W6600, W 6600, W6600M, WX 7100. Preserve the driver's spelling.
    let model = model.strip_prefix('x').unwrap_or(model);
    model.bytes().take_while(u8::is_ascii_digit).count() == 4
}

fn model_key(value: &str) -> Option<String> {
    if value.chars().any(char::is_control) {
        return None;
    }
    let key = normalized(value);
    let product = key
        .strip_prefix("amd")
        .unwrap_or(&key)
        .strip_prefix("radeon")?;
    if matches!(product, "" | "graphics" | "pro" | "prographics") {
        return None;
    }
    Some(product.to_owned())
}

impl DeviceNames {
    fn model(self) -> Option<String> {
        // DEVPKEY_NAME can be user-edited or repeat DeviceDesc. It cannot
        // corroborate a model outside the existing PRO W fallback.
        if let (Some(device), Some(driver)) = (&self.device, &self.driver)
            && let Some(key) = model_key(device)
            && model_key(driver).as_ref() == Some(&key)
        {
            return self.device;
        }
        [self.device, self.friendly, self.driver]
            .into_iter()
            .flatten()
            .find(|name| radeon_pro_model(name))
    }
}

/// Keep the original spelling for preferences only when the display name changes.
pub(super) fn resolve(
    reported: String,
    vendor: Option<u32>,
    names: impl FnOnce() -> DeviceNames,
) -> (String, Option<String>) {
    if vendor == Some(0x1002)
        && matches!(
            normalized(&reported).as_str(),
            "amdradeon" | "amdradeongraphics"
        )
        && let Some(model) = names().model()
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
                    resolve(reported.into(), AMD, || DeviceNames {
                        device: Some(candidates[0].into()),
                        friendly: Some(candidates[1].into()),
                        driver: Some(candidates[2].into()),
                    }),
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
                resolve(name.into(), vendor, || {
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
            "AMD Radeon PRO W",
            "AMD Radeon PRO W66",
            "AMD Radeon PRO W6600\nGPU 1",
        ];
        for candidate in candidates {
            assert_eq!(
                resolve(GENERIC.into(), AMD, || DeviceNames {
                    device: Some(candidate.into()),
                    friendly: Some(candidate.into()),
                    driver: None,
                }),
                (GENERIC.into(), None)
            );
        }
        assert_eq!(
            resolve(GENERIC.into(), AMD, DeviceNames::default),
            (GENERIC.into(), None)
        );
    }

    #[test]
    fn matching_descriptions_preserve_the_device_spelling_and_preference_key() {
        for reported in [GENERIC, "AMD Radeon"] {
            for suffix in ["Pro Example", "Example 123"] {
                let device = format!("AMD Radeon {suffix}");
                let driver = format!("Radeon(TM) {suffix}").to_ascii_uppercase();
                assert_eq!(
                    resolve(reported.into(), AMD, || DeviceNames {
                        device: Some(device.clone()),
                        driver: Some(driver),
                        friendly: None,
                    }),
                    (device, Some(reported.into()))
                );
            }
        }
    }

    #[test]
    fn agreement_requires_two_specific_radeon_descriptions() {
        for (device, driver) in [
            ("AMD Radeon Example", "AMD Radeon Other"),
            (GENERIC, GENERIC),
            ("AMD Radeon", "Radeon"),
            ("Display Adapter", "Display Adapter"),
            ("AMD Radeon A\nB", "AMD Radeon AB"),
        ] {
            assert_eq!(
                resolve(GENERIC.into(), AMD, || DeviceNames {
                    device: Some(device.into()),
                    driver: Some(driver.into()),
                    friendly: Some(device.into()),
                }),
                (GENERIC.into(), None)
            );
        }
    }
}
