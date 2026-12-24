//! What Argus's own texts are to a language plugin (`argus_plugin`): the
//! English catalogs it is checked against, and which of them it may
//! translate (`resources/plugin-policy.json`, whose every key `pnpm i18n`
//! wants classified). Call `catalog::register` first.
use argus_core::i18n::{self, Locale};
use argus_plugin::{Catalog, KeyClass};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::OnceLock;

/// The built-in catalogs, as plugins see them.
pub struct BuiltIn {
    /// By entry: a group ends in a dot, any other is a message.
    classes: HashMap<String, KeyClass>,
    word_lists: HashSet<String>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Policy {
    /// By the reason they are, for whoever reads the file.
    protected: BTreeMap<String, Vec<String>>,
    open: Vec<String>,
    same_word_count: HashSet<String>,
}

impl BuiltIn {
    pub fn get() -> &'static Self {
        static BUILT_IN: OnceLock<BuiltIn> = OnceLock::new();
        BUILT_IN.get_or_init(|| {
            // Compiled in and checked by the tests: a broken one opens nothing.
            let policy =
                serde_json::from_str(include_str!("../../../resources/plugin-policy.json"))
                    .unwrap_or(Policy {
                        protected: BTreeMap::new(),
                        open: Vec::new(),
                        same_word_count: HashSet::new(),
                    });
            let open = policy.open.into_iter().map(|entry| (entry, KeyClass::Open));
            let protected = policy.protected.into_values().flatten();
            Self {
                classes: open
                    .chain(protected.map(|entry| (entry, KeyClass::Protected)))
                    .collect(),
                word_lists: policy.same_word_count,
            }
        })
    }

    fn entry(&self, key: &str) -> Option<KeyClass> {
        if let Some(class) = self.classes.get(key) {
            return Some(*class);
        }
        // The innermost group decides.
        key.match_indices('.')
            .rev()
            .find_map(|(dot, _)| self.classes.get(&key[..=dot]).copied())
    }
}

impl Catalog for BuiltIn {
    fn english(&self, key: &str) -> Option<&str> {
        i18n::own_text(Locale::EnUs, key)
    }
    /// `key` is a message, without a plural form (`argus_plugin` asks so).
    fn class(&self, key: &str) -> KeyClass {
        self.entry(key).unwrap_or(KeyClass::Protected)
    }
    fn keys(&self) -> Box<dyn Iterator<Item = &str> + '_> {
        Box::new(i18n::texts(Locale::EnUs).map(|(key, _)| key))
    }
    fn has_language(&self, tag: &str) -> bool {
        Locale::ALL.iter().any(|locale| locale.tag() == tag)
    }
    fn is_word_list(&self, key: &str) -> bool {
        self.word_lists.contains(key)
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
            assert_eq!((report.unknown, report.empty), (0, 0), "{}", locale.tag());
            assert_eq!(report.coverage.percent(), 100);
            assert!(report.protected > 500, "{}", report.protected);
            for (key, text) in &language.texts {
                assert_eq!(i18n::own_text(locale, key), Some(text.as_str()));
            }
        }
    }

    #[test]
    fn texts_that_grant_or_delete_stay_the_hosts() {
        crate::catalog::register();
        let host = BuiltIn::get();
        for key in [
            "common.cancel",
            "common.delete",
            "tasks.danger.confirm",
            "actions.end.title",
            "actions.endTree.body",
            "services.delete.title",
            "taskManager.recoveryFile",
            "settings.privilege.title",
            "details.signature.verified",
            "history.watch.delete",
            "no.such.key",
            "",
        ] {
            assert_eq!(host.class(key), KeyClass::Protected, "{key}");
        }
        for key in [
            "shell.page.processes",
            "history.watch.title",
            "shell.more.csvRows",
        ] {
            assert_eq!(host.class(key), KeyClass::Open, "{key}");
        }
        // The file could be read, so what is open is open by its word.
        assert!(host.is_word_list("format.monthNames"));
    }

    #[test]
    fn a_template_holds_every_open_text_and_fits_a_plugin() {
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
        assert_eq!((report.used, report.unknown, report.protected), (0, 0, 0));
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
