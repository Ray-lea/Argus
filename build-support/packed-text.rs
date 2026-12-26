//! Text compiled into the programs, deflated here and inflated by
//! `argus_core::packed` where it is first shown: the translation catalogs,
//! the changelogs and the licence texts would take several megabytes as they
//! are in the repository.
#![allow(dead_code)] // No build script uses all of it.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

/// The interface languages, as their folders in `locales/` are named, in the
/// order of `argus_core::i18n::Locale::ALL`.
pub const LANGUAGES: [&str; 16] = [
    "zh-CN", "zh-TW", "en-US", "es-ES", "de-DE", "ja-JP", "ko-KR", "fr-FR", "ru-RU", "tr-TR",
    "pt-BR", "it-IT", "he-IL", "uk-UA", "ar-SA", "vi-VN",
];

/// Packs the catalogs `locales/<language>/<file>.json`, given with what comes
/// before their keys, and writes `<name>.rs`, the expression that makes them
/// an `argus_core::i18n::Catalogs`.
///
/// The keys are in one list, and each language is the list of its texts in
/// the order of the keys, which takes a quarter less room than deflated JSON
/// and needs no parser. `\0` ends an entry, and `\u{1}` stands for a key the
/// language has no text for: they differ in their plural forms.
pub fn catalogs(name: &str, files: &[(&str, &str)]) {
    let languages = LANGUAGES.map(|language| {
        let mut texts = BTreeMap::new();
        for (prefix, file) in files {
            let path = source(&format!("locales/{language}/{file}.json"));
            let catalog = serde_json::from_slice(&fs::read(&path).unwrap())
                .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
            flatten(prefix, catalog, &mut texts);
        }
        (language, texts)
    });
    let keys: BTreeSet<_> = languages
        .iter()
        .flat_map(|(_, texts)| texts.keys())
        .collect();
    let join = |entries: Vec<&str>| {
        assert!(!entries.iter().any(|entry| entry.contains('\0')));
        entries.join("\0")
    };
    let include = |file: String, text: String| {
        let path = output(&file);
        fs::write(&path, deflate(text.as_bytes())).unwrap();
        format!("Text::new(include_bytes!({path:?})),")
    };
    let mut code = format!(
        "Catalogs::new({} [",
        include(
            format!("{name}-keys.z"),
            join(keys.iter().map(|key| key.as_str()).collect()),
        ),
    );
    for (language, texts) in &languages {
        let texts = keys.iter().map(|key| match texts.get(*key) {
            Some(text) => {
                assert_ne!(text, "\u{1}", "{key}");
                text.as_str()
            }
            None => "\u{1}",
        });
        code += &include(format!("{name}-{language}.z"), join(texts.collect()));
    }
    fs::write(output(&format!("{name}.rs")), code + "])").unwrap();
}

/// Packs one file of the repository as `<file name>.z`.
pub fn file(path: &str) {
    let path = source(path);
    let name = path.file_name().unwrap().to_str().unwrap();
    fs::write(
        output(&format!("{name}.z")),
        deflate(&fs::read(&path).unwrap()),
    )
    .unwrap();
}

/// Nested objects become dotted keys: `{"tray": {"quit": "…"}}` is `tray.quit`.
fn flatten(prefix: &str, value: serde_json::Value, out: &mut BTreeMap<String, String>) {
    match value {
        serde_json::Value::Object(map) => {
            for (key, value) in map {
                let key = if prefix.is_empty() {
                    key
                } else {
                    format!("{prefix}.{key}")
                };
                flatten(&key, value, out);
            }
        }
        serde_json::Value::String(text) => {
            out.insert(prefix.to_owned(), text);
        }
        value => panic!("{prefix} is not a text: {value}"),
    }
}

fn deflate(bytes: &[u8]) -> Vec<u8> {
    miniz_oxide::deflate::compress_to_vec(bytes, 9)
}

/// A file of the repository, whose changes run the build script again.
fn source(path: &str) -> PathBuf {
    let package = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap());
    let root = package
        .ancestors()
        .find(|path| path.join("Cargo.lock").is_file());
    let path = root.expect("the repository").join(path);
    println!("cargo:rerun-if-changed={}", path.display());
    path
}

fn output(name: &str) -> PathBuf {
    Path::new(&std::env::var_os("OUT_DIR").unwrap()).join(name)
}
