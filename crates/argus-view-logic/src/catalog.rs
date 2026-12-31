//! The desktop registers its existing catalogs with the shared translation API.
//! Setting the language stays in the interface (`catalog::set_locale` in
//! `src-gpui`), which passes it on to the component library as well.

use argus_core::i18n::{Catalogs, register_catalogs};
use argus_core::packed::Text;

static DESKTOP: Catalogs = include!(concat!(env!("OUT_DIR"), "/desktop.rs"));

pub fn register() {
    register_catalogs(&DESKTOP);
}

#[cfg(test)]
mod tests {
    use argus_core::i18n::{Locale, text_in, texts};
    use std::{collections::BTreeMap, path::Path};

    #[test]
    fn explicit_language_lookups_use_the_registered_desktop_resources() {
        super::register();
        let locales = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../locales");
        for locale in Locale::ALL {
            let bytes = std::fs::read(locales.join(locale.tag()).join("common.json")).unwrap();
            let common: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
            assert_eq!(
                text_in(locale, "common.cancel"),
                common["cancel"].as_str().unwrap()
            );
        }
    }

    /// Nested objects, plural forms among them, as dotted keys.
    fn flatten(prefix: &str, value: &serde_json::Value, out: &mut BTreeMap<String, String>) {
        match value {
            serde_json::Value::Object(map) => {
                for (key, value) in map {
                    let dot = if prefix.is_empty() { "" } else { "." };
                    flatten(&format!("{prefix}{dot}{key}"), value, out);
                }
            }
            value => {
                let text = value.as_str().expect("a text");
                assert_eq!(out.insert(prefix.into(), text.into()), None, "{prefix}");
            }
        }
    }

    #[test]
    fn every_text_of_every_language_is_packed_unchanged() {
        super::register();
        let locales = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../locales");
        for locale in Locale::ALL {
            let mut source = BTreeMap::new();
            for file in std::fs::read_dir(locales.join(locale.tag())).unwrap() {
                let path = file.unwrap().path();
                let prefix = match path.file_stem().and_then(|name| name.to_str()).unwrap() {
                    // Compiled into the installer instead.
                    "installer" => continue,
                    "native" => "",
                    name => name,
                };
                let catalog = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
                flatten(prefix, &catalog, &mut source);
            }
            let packed: Vec<_> = texts(locale).collect();
            assert_eq!(packed.len(), source.len(), "{}", locale.tag());
            for (key, text) in packed {
                assert_eq!(source.get(key).map(String::as_str), Some(text), "{key}");
            }
        }
    }
}
