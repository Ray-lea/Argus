//! What Argus's own texts are to a language plugin (`argus_plugin`): the
//! English catalogs it is checked against. It may translate all of them but
//! those its translations would have no effect on, which
//! `resources/plugin-policy.json` names. Call `catalog::register` first.
use argus_core::i18n::{self, Locale};
use argus_plugin::Catalog;
use std::collections::HashSet;
use std::sync::OnceLock;

/// The built-in catalogs, as plugins see them.
#[derive(Default, serde::Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct BuiltIn {
    /// Groups, each ending in a dot: the installer, which loads no plugin,
    /// and the languages' own names, which stay as they are so that there is
    /// a way back from a language one cannot read.
    no_effect: Vec<String>,
    same_word_count: HashSet<String>,
}

impl BuiltIn {
    pub fn get() -> &'static Self {
        static BUILT_IN: OnceLock<BuiltIn> = OnceLock::new();
        // Compiled in, and read by the tests.
        BUILT_IN.get_or_init(|| {
            serde_json::from_str(include_str!("../../../resources/plugin-policy.json"))
                .unwrap_or_default()
        })
    }

    fn is_shown(&self, key: &str) -> bool {
        !self.no_effect.iter().any(|group| key.starts_with(group))
    }
}

impl Catalog for BuiltIn {
    fn english(&self, key: &str) -> Option<&str> {
        i18n::own_text(Locale::EnUs, key).filter(|_| self.is_shown(key))
    }
    fn keys(&self) -> Box<dyn Iterator<Item = &str> + '_> {
        Box::new(
            i18n::texts(Locale::EnUs)
                .map(|(key, _)| key)
                .filter(|key| self.is_shown(key)),
        )
    }
    fn has_language(&self, tag: &str) -> bool {
        Locale::ALL.iter().any(|locale| locale.tag() == tag)
    }
    fn is_word_list(&self, key: &str) -> bool {
        self.same_word_count.contains(key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use argus_plugin::{Header, load_language, template};

    /// A built-in language's catalogs as the plugin file they would be.
    fn as_plugin(locale: Locale) -> Vec<u8> {
        let texts: serde_json::Map<_, _> = i18n::texts(locale)
            .map(|(key, text)| (key.to_owned(), serde_json::json!([text, ""])))
            .collect();
        serde_json::to_vec(&serde_json::json!({
            "argusPlugin": 1, "kind": "language", "id": "argus.official", "version": "1.0.0",
            "name": "Official", "authors": ["Argus"], "license": "AGPL-3.0-or-later", "catalog": "0.9.2",
            "language": { "tag": locale.tag(), "fallback": "en-US" }, "texts": texts,
        }))
        .unwrap()
    }

    #[test]
    fn every_official_translation_passes_the_plugin_rules() {
        crate::catalog::register();
        for locale in Locale::ALL {
            let (language, report) = load_language(&as_plugin(locale), BuiltIn::get()).unwrap();
            assert_eq!(report.refused, [], "{}", locale.tag());
            assert_eq!(report.missing, [""; 0], "{}", locale.tag());
            assert_eq!(report.noted, [], "{}", locale.tag());
            assert_eq!(report.empty, 0, "{}", locale.tag());
            assert_eq!(report.coverage.percent(), 100);
            for (key, text) in &language.texts {
                assert_eq!(i18n::own_text(locale, key), Some(text.as_str()));
            }
        }
    }

    #[test]
    fn every_text_is_open_but_those_a_translation_has_no_effect_on() {
        crate::catalog::register();
        let host = BuiltIn::get();
        for key in [
            "common.cancel",
            "actions.end.title",
            "tasks.danger.confirm",
            "settings.plugins.title",
            "shell.page.processes",
        ] {
            assert!(host.english(key).is_some(), "{key}");
        }
        for key in ["installer.title", "common.languageName.enUS", "no.key", ""] {
            assert_eq!(host.english(key), None, "{key}");
        }
        let left_out = i18n::texts(Locale::EnUs).count() - host.keys().count();
        assert!((1..200).contains(&left_out), "{left_out}");
        // The file could be read, so what is left out is so by its word.
        assert!(host.is_word_list("format.monthNames"));
    }

    #[test]
    fn a_template_holds_every_text_and_fits_a_plugin() {
        crate::catalog::register();
        let file = template(
            BuiltIn::get(),
            &Header {
                id: "contoso.th",
                name: "ไทย",
                author: "Contoso",
                catalog: "0.9.2",
                tag: "th-TH",
                fallback: "en-US",
            },
        );
        // Room for a translation three bytes a letter beside the English.
        assert!(file.len() < argus_plugin::MAX_BYTES / 2, "{}", file.len());
        let (_, report) = load_language(file.as_bytes(), BuiltIn::get()).unwrap();
        assert_eq!(report.empty, report.coverage.total);
        assert_eq!((report.used, report.unknown), (0, 0));
    }

    /// How long a load takes: `cargo test --release -p argus-view-logic
    /// loading_time -- --ignored --nocapture`.
    #[test]
    #[ignore = "a measurement"]
    fn loading_time() {
        crate::catalog::register();
        for locale in [Locale::EnUs, Locale::FrFr, Locale::ArSa] {
            let bytes = as_plugin(locale);
            let mut times: Vec<_> = (0..200)
                .map(|_| {
                    let started = std::time::Instant::now();
                    std::hint::black_box(load_language(&bytes, BuiltIn::get()).unwrap());
                    started.elapsed().as_secs_f64() * 1e3
                })
                .collect();
            times.sort_by(f64::total_cmp);
            println!(
                "{}: {} KiB, median {:.2} ms, p95 {:.2} ms",
                locale.tag(),
                bytes.len() / 1024,
                times[100],
                times[190]
            );
        }
    }
}
