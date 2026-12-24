//! Plugin files for those who write them: an empty one with every text to
//! translate, and an existing one brought up to the host's present texts.
use crate::language::{english, fingerprint, known, read, roots};
use crate::{Catalog, FORMAT, LanguageTag, Manifest, PluginError, PluralRule};
use std::collections::BTreeMap;
use std::fmt::Write;

/// The manifest of a new plugin.
#[derive(Debug, Clone)]
pub struct Header<'a> {
    pub id: &'a str,
    pub name: &'a str,
    pub author: &'a str,
    /// The version of Argus the texts are taken from.
    pub catalog: &'a str,
    pub tag: &'a str,
    pub fallback: &'a str,
}

/// A plugin file with every text a plugin may translate, empty, beside its
/// English one. The texts of `header` are written as they are; a file with
/// a wrong one is refused when it is read.
pub fn template(host: &dyn Catalog, header: &Header) -> String {
    let rule = LanguageTag::parse(header.tag).map(|tag| PluralRule::of(tag.language()));
    let forms = rule.map_or(&["one", "other"][..], PluralRule::forms);
    let mut lines = BTreeMap::new();
    for root in roots(host) {
        add(&mut lines, host, root, forms, |_| None);
    }
    write(
        &[
            ("id", header.id),
            ("version", "0.1.0"),
            ("name", header.name),
        ],
        &[header.author.to_owned()],
        &[
            ("license", "AGPL-3.0-or-later"),
            ("catalog", header.catalog),
        ],
        (header.tag, header.fallback),
        &lines,
    )
}

/// The plugin with the host's present texts: those it lacks are added empty,
/// those the host no longer has or keeps to itself are gone, and the
/// English beside each is today's. A translation of a text that has changed
/// keeps its old fingerprint, and so its mark, unless `accept` says that
/// they have all been looked at.
pub fn sync(
    bytes: &[u8],
    host: &dyn Catalog,
    catalog: &str,
    accept: bool,
) -> Result<String, PluginError> {
    let (manifest, entries) = read(bytes, host)?;
    let forms = PluralRule::of(manifest.tag.language()).forms();
    let mut lines = BTreeMap::new();
    for root in roots(host) {
        add(&mut lines, host, root, forms, |key| {
            let entry = entries
                .get(key)
                .filter(|entry| !entry.text.trim().is_empty())?;
            let old =
                (!accept && !entry.fingerprint.is_empty()).then(|| entry.fingerprint.to_string());
            Some((entry.text.to_string(), old))
        });
    }
    let Manifest {
        id,
        version,
        name,
        authors,
        license,
        tag,
        fallback,
        ..
    } = &manifest;
    Ok(write(
        &[("id", id), ("version", version), ("name", name)],
        authors,
        &[("license", license), ("catalog", catalog)],
        (tag.as_str(), fallback),
        &lines,
    ))
}

/// Key to translation, fingerprint and English text.
type Lines<'h> = BTreeMap<String, (String, String, &'h str)>;

fn add<'h>(
    lines: &mut Lines<'h>,
    host: &'h dyn Catalog,
    root: &str,
    forms: &[&str],
    translated: impl Fn(&str) -> Option<(String, Option<String>)>,
) {
    let Some(message) = known(host, root) else {
        return;
    };
    let source = english(host, &message);
    let print = fingerprint(source);
    let mut line = |key: String, english: &'h str| {
        let (text, old) = translated(&key).unwrap_or_default();
        lines.insert(key, (text, old.unwrap_or_else(|| print.clone()), english));
    };
    if !message.plural || translated(root).is_some() {
        line(root.to_owned(), source);
        return;
    }
    for form in forms {
        let key = format!("{root}.{form}");
        let own = host.english(&key).unwrap_or(source);
        line(key, own);
    }
}

fn write(
    first: &[(&str, &str)],
    authors: &[String],
    second: &[(&str, &str)],
    (tag, fallback): (&str, &str),
    lines: &Lines,
) -> String {
    // Writing to a string does not fail, nor does a string as JSON.
    let quoted = |text: &str| serde_json::Value::from(text).to_string();
    let mut out = format!("{{\n  \"argusPlugin\": {FORMAT},\n  \"kind\": \"language\",\n");
    for (name, value) in first {
        let _ = writeln!(out, "  \"{name}\": {},", quoted(value));
    }
    let authors: Vec<_> = authors.iter().map(|author| quoted(author)).collect();
    let _ = writeln!(out, "  \"authors\": [{}],", authors.join(", "));
    for (name, value) in second {
        let _ = writeln!(out, "  \"{name}\": {},", quoted(value));
    }
    let _ = writeln!(
        out,
        "  \"language\": {{ \"tag\": {}, \"fallback\": {} }},\n  \"texts\": {{",
        quoted(tag),
        quoted(fallback)
    );
    for (index, (key, (text, print, english))) in lines.iter().enumerate() {
        let comma = if index + 1 < lines.len() { "," } else { "" };
        let _ = writeln!(
            out,
            "    {}: [{}, {}, {}]{comma}",
            quoted(key),
            quoted(text),
            quoted(print),
            quoted(english)
        );
    }
    out.push_str("  }\n}\n");
    out
}
