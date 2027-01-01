//! A language plugin's texts, checked one by one against the host's.
use crate::file::{Entry, Texts, parse};
use crate::rules::{Source, check, notes};
use crate::{Catalog, Field, Manifest, Note, PluginError, PluralRule, Reason};
use sha2::{Digest, Sha256};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

const FORMS: [&str; 6] = ["zero", "one", "two", "few", "many", "other"];

/// The texts of a plugin the host may show, by key: `rows.one` and
/// `rows.other`, or `rows` alone where one text does for every number.
#[derive(Debug)]
pub struct LanguageTexts {
    pub manifest: Manifest,
    pub plural: PluralRule,
    pub texts: HashMap<String, String>,
}

/// How much of what a plugin may translate it does translate.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Coverage {
    pub translated: usize,
    pub total: usize,
}

impl Coverage {
    /// Whole percent, and 100 only when nothing is missing.
    pub fn percent(self) -> usize {
        (self.translated * 100).checked_div(self.total).unwrap_or(0)
    }
}

/// What became of a plugin's texts. Keys are the host's own names.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Report {
    /// How many are used.
    pub used: usize,
    /// Left empty by the plugin.
    pub empty: usize,
    /// For keys this version of the host does not have.
    pub unknown: usize,
    pub refused: Vec<(String, Reason)>,
    /// Used, and worth another look; a text may have several notes.
    pub noted: Vec<(String, Note)>,
    /// Used, though the English text has changed since.
    pub stale: Vec<String>,
    /// Texts the plugin may translate and does not, by message.
    pub missing: Vec<String>,
    pub coverage: Coverage,
}

/// In English, a line per text and with nothing of the plugin's own: for
/// whoever writes the plugin, not for the interface.
impl std::fmt::Display for Report {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Coverage { translated, total } = self.coverage;
        let percent = self.coverage.percent();
        writeln!(f, "translated: {translated} of {total} ({percent}%)")?;
        writeln!(
            f,
            "refused: {}; to check: {}; stale: {}; missing: {}; unknown: {}",
            self.refused.len(),
            self.noted.len(),
            self.stale.len(),
            self.missing.len(),
            self.unknown
        )?;
        for (key, reason) in &self.refused {
            writeln!(f, "refused {key}: {}", reason.code())?;
        }
        for (key, note) in &self.noted {
            writeln!(f, "to check {key}: {}", note.code())?;
        }
        for key in &self.stale {
            writeln!(f, "stale {key}")?;
        }
        for key in &self.missing {
            writeln!(f, "missing {key}")?;
        }
        Ok(())
    }
}

/// A key as the host knows it.
pub(crate) struct Known<'k> {
    /// The message: the key without a plural form.
    pub(crate) root: &'k str,
    pub(crate) form: Option<&'k str>,
    pub(crate) plural: bool,
}

/// What `key` stands for: a plural message's form or its one text for all
/// numbers, or any other text. None where the host has no such text.
pub(crate) fn known<'k>(host: &dyn Catalog, key: &'k str) -> Option<Known<'k>> {
    if let Some((root, form)) = key.rsplit_once('.')
        && FORMS.contains(&form)
        && is_plural(host, root)
    {
        return Some(Known {
            root,
            form: Some(form),
            plural: true,
        });
    }
    let plural = is_plural(host, key);
    (plural || host.english(key).is_some()).then_some(Known {
        root: key,
        form: None,
        plural,
    })
}

/// Whether a message may have a text per plural form: English has them, or
/// says a number with one text where another language may need several.
fn is_plural(host: &dyn Catalog, root: &str) -> bool {
    host.english(root).map_or_else(
        || {
            host.english(&format!("{root}.one")).is_some()
                && host.english(&format!("{root}.other")).is_some()
        },
        |english| english.contains("{count}"),
    )
}

/// The English text a message's fingerprint is made of.
pub(crate) fn english<'h>(host: &'h dyn Catalog, known: &Known) -> &'h str {
    host.english(known.root)
        .or_else(|| host.english(&format!("{}.other", known.root)))
        .unwrap_or_default()
}

/// The first eight hexadecimal digits of the text's SHA-256: tells that a
/// text has changed since it was translated, and secures nothing.
pub(crate) fn fingerprint(english: &str) -> String {
    use std::fmt::Write;
    let digest = Sha256::digest(english.as_bytes());
    digest[..4]
        .iter()
        .fold(String::with_capacity(8), |mut out, byte| {
            let _ = write!(out, "{byte:02x}");
            out
        })
}

/// Checks a whole plugin. The texts that pass are in the first part, what
/// became of the others in the second; an error refuses the plugin.
pub fn load_language(
    bytes: &[u8],
    host: &dyn Catalog,
) -> Result<(LanguageTexts, Report), PluginError> {
    let (manifest, entries) = read(bytes, host)?;
    let plural = PluralRule::of(manifest.tag.language());
    let mut report = Report::default();
    let mut texts = HashMap::with_capacity(entries.len());
    for (key, entry) in entries {
        let Some(known) = known(host, &key) else {
            report.unknown += 1;
            continue;
        };
        if entry.text.trim().is_empty() {
            report.empty += 1;
            continue;
        }
        let english = english(host, &known);
        let source = source(host, &known, english);
        if let Err(reason) = check(&entry.text, &source) {
            report.refused.push((key.into_owned(), reason));
            continue;
        }
        for note in notes(&entry.text, &source) {
            report.noted.push((key.to_string(), note));
        }
        if !entry.fingerprint.is_empty() && entry.fingerprint != fingerprint(english) {
            report.stale.push(key.to_string());
        }
        texts.insert(key.into_owned(), entry.text.into_owned());
    }
    report.used = texts.len();
    report.refused.sort_unstable();
    report.noted.sort_unstable();
    report.stale.sort_unstable();
    for root in roots(host) {
        report.coverage.total += 1;
        let has = |form: &&str| texts.contains_key(&format!("{root}.{form}"));
        if texts.contains_key(root) || is_plural(host, root) && plural.forms().iter().all(has) {
            report.coverage.translated += 1;
        } else {
            report.missing.push(root.to_owned());
        }
    }
    report.missing.sort_unstable();
    Ok((
        LanguageTexts {
            manifest,
            plural,
            texts,
        },
        report,
    ))
}

/// The manifest and the texts of a file, each key once.
pub(crate) fn read<'a>(
    bytes: &'a [u8],
    host: &dyn Catalog,
) -> Result<(Manifest, HashMap<Cow<'a, str>, Entry<'a>>), PluginError> {
    let (manifest, texts) = parse::<Texts>(bytes)?;
    if !host.has_language(&manifest.fallback) {
        return Err(PluginError::Field(Field::Fallback));
    }
    if texts.too_many {
        return Err(PluginError::TooManyTexts);
    }
    let count = texts.entries.len();
    let entries: HashMap<_, _> = texts.entries.into_iter().collect();
    if entries.len() != count {
        return Err(PluginError::DuplicateKey);
    }
    Ok((manifest, entries))
}

/// What a text for this key is checked against.
fn source<'h>(host: &'h dyn Catalog, known: &Known, english: &'h str) -> Source<'h> {
    let forms = if known.plural {
        FORMS
            .iter()
            .filter_map(|form| host.english(&format!("{}.{form}", known.root)))
            .collect()
    } else {
        Vec::new()
    };
    Source {
        english,
        forms,
        may_spell_count: matches!(known.form, Some("zero" | "one" | "two")),
        word_list: host.is_word_list(known.root),
    }
}

/// The messages a plugin may translate, each once.
pub(crate) fn roots(host: &dyn Catalog) -> HashSet<&str> {
    host.keys()
        .filter_map(|key| known(host, key).map(|known| known.root))
        .collect()
}
