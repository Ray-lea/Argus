//! The desktop registers its existing catalogs with the shared translation API.
//! Setting the language stays in the interface (`catalog::set_locale` in
//! `src-gpui`), which passes it on to the component library as well.
pub fn register() {
    use argus_core::i18n::{Locale, register_embedded_catalog};
    macro_rules! catalogs { ($locale:literal,$($name:literal),*) => { &[$(($name,include_str!(concat!("../../../locales/",$locale,"/",$name,".json")))),*] }; }
    macro_rules! register {
        ($locale:ident, $tag:literal) => {
            register_embedded_catalog(
                Locale::$locale,
                catalogs!(
                    $tag,
                    "actions",
                    "common",
                    "components",
                    "connections",
                    "details",
                    "events",
                    "fileLock",
                    "format",
                    "history",
                    "onboarding",
                    "performance",
                    "processes",
                    "services",
                    "settings",
                    "shell",
                    "startup",
                    "tasks",
                    "updates"
                ),
            );
        };
    }
    register!(ZhCn, "zh-CN");
    register!(ZhTw, "zh-TW");
    register!(EnUs, "en-US");
    register!(EsEs, "es-ES");
    register!(DeDe, "de-DE");
    register!(JaJp, "ja-JP");
    register!(KoKr, "ko-KR");
    register!(FrFr, "fr-FR");
    register!(RuRu, "ru-RU");
    register!(TrTr, "tr-TR");
    register!(PtBr, "pt-BR");
    register!(HeIl, "he-IL");
    register!(UkUa, "uk-UA");
    register!(ArSa, "ar-SA");
}

#[cfg(test)]
mod tests {
    use argus_core::i18n::{Locale, text_in};
    use std::path::Path;

    #[test]
    fn every_desktop_catalog_is_embedded() {
        super::register();
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../locales");
        for locale in Locale::ALL {
            let sections: std::collections::HashSet<_> = argus_core::i18n::texts(locale)
                .filter_map(|(key, _)| key.split_once('.').map(|(section, _)| section))
                .collect();
            for entry in std::fs::read_dir(root.join(locale.tag())).unwrap() {
                let path = entry.unwrap().path();
                if path.extension().is_some_and(|ext| ext == "json") {
                    let section = path.file_stem().unwrap().to_str().unwrap();
                    if !matches!(section, "native" | "installer") {
                        assert!(sections.contains(section), "missing {}", path.display());
                    }
                }
            }
        }
    }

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
}
