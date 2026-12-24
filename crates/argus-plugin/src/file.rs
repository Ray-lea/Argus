//! The file itself: its JSON and its manifest.
use crate::{Field, LanguageTag, PluginError, Script, chars, rules};
use serde::de::{Deserialize, Deserializer, Error, IgnoredAny, MapAccess, SeqAccess, Visitor};
use std::borrow::Cow;
use std::fmt;

/// The format this version reads and writes.
pub const FORMAT: u32 = 1;
/// The largest file read.
pub const MAX_BYTES: usize = 1 << 20;
/// The most texts a file may hold.
pub const MAX_TEXTS: usize = 8192;
/// The longest a name, an author or a licence may be, in characters.
const MAX_NAME: usize = 64;
const MAX_AUTHORS: usize = 8;

/// What a plugin says about itself. Every field has been checked; the names
/// are still its author's words, to be shown as such.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manifest {
    pub id: String,
    pub version: String,
    pub name: String,
    pub authors: Vec<String>,
    pub license: String,
    /// The version of Argus the texts were translated from.
    pub catalog: String,
    pub tag: LanguageTag,
    /// The built-in language shown for what the plugin does not translate.
    /// Whether the host has it is checked by `load_language`.
    pub fallback: String,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
#[serde(bound(deserialize = "T: serde::Deserialize<'de>"))]
pub(crate) struct File<'a, T> {
    #[serde(rename = "argusPlugin")]
    format: u32,
    #[serde(borrow)]
    kind: Text<'a>,
    #[serde(borrow)]
    id: Text<'a>,
    #[serde(borrow)]
    version: Text<'a>,
    #[serde(borrow)]
    name: Text<'a>,
    #[serde(borrow)]
    authors: Vec<Text<'a>>,
    #[serde(borrow)]
    license: Text<'a>,
    #[serde(borrow)]
    catalog: Text<'a>,
    #[serde(borrow)]
    language: Language<'a>,
    pub(crate) texts: T,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Language<'a> {
    #[serde(borrow)]
    tag: Text<'a>,
    #[serde(borrow)]
    fallback: Text<'a>,
}

/// A string, borrowed from the file where it has no escapes.
pub(crate) struct Text<'a>(pub(crate) Cow<'a, str>);

impl<'de: 'a, 'a> Deserialize<'de> for Text<'a> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Read;
        impl<'de> Visitor<'de> for Read {
            type Value = Text<'de>;
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("a string")
            }
            fn visit_borrowed_str<E: Error>(self, text: &'de str) -> Result<Self::Value, E> {
                Ok(Text(Cow::Borrowed(text)))
            }
            fn visit_str<E: Error>(self, text: &str) -> Result<Self::Value, E> {
                Ok(Text(Cow::Owned(text.to_owned())))
            }
        }
        deserializer.deserialize_str(Read)
    }
}

/// `[translation, fingerprint]`, or with the English text after them for
/// whoever edits the file; the host does not use that one.
pub(crate) struct Entry<'a> {
    pub(crate) text: Cow<'a, str>,
    pub(crate) fingerprint: Cow<'a, str>,
}

impl<'de: 'a, 'a> Deserialize<'de> for Entry<'a> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Read;
        impl<'de> Visitor<'de> for Read {
            type Value = Entry<'de>;
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("two or three strings")
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                let missing = || A::Error::custom("too few");
                let Text(text) = seq.next_element()?.ok_or_else(missing)?;
                let Text(fingerprint) = seq.next_element()?.ok_or_else(missing)?;
                let _: Option<Text> = seq.next_element()?;
                if seq.next_element::<IgnoredAny>()?.is_some() {
                    return Err(A::Error::custom("too many"));
                }
                Ok(Entry { text, fingerprint })
            }
        }
        deserializer.deserialize_seq(Read)
    }
}

/// The texts in the file's order, repeated keys included: whoever uses them
/// refuses those. Past [`MAX_TEXTS`] nothing more is kept.
pub(crate) struct Texts<'a> {
    pub(crate) entries: Vec<(Cow<'a, str>, Entry<'a>)>,
    pub(crate) too_many: bool,
}

impl<'de: 'a, 'a> Deserialize<'de> for Texts<'a> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Read;
        impl<'de> Visitor<'de> for Read {
            type Value = Texts<'de>;
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("texts by key")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut texts = Texts {
                    entries: Vec::new(),
                    too_many: false,
                };
                while texts.entries.len() < MAX_TEXTS {
                    let Some((Text(key), entry)) = map.next_entry()? else {
                        return Ok(texts);
                    };
                    texts.entries.push((key, entry));
                }
                while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {
                    texts.too_many = true;
                }
                Ok(texts)
            }
        }
        deserializer.deserialize_map(Read)
    }
}

/// Reads the manifest alone, for a list or a question: the texts have to be
/// JSON and are otherwise not looked at.
pub fn inspect(bytes: &[u8]) -> Result<Manifest, PluginError> {
    parse::<IgnoredAny>(bytes).map(|(manifest, _)| manifest)
}

pub(crate) fn parse<'a, T: Deserialize<'a>>(bytes: &'a [u8]) -> Result<(Manifest, T), PluginError> {
    if bytes.len() > MAX_BYTES {
        return Err(PluginError::TooLarge);
    }
    if bytes.starts_with(b"\xef\xbb\xbf") {
        return Err(PluginError::ByteOrderMark);
    }
    let json = std::str::from_utf8(bytes).map_err(|_| PluginError::NotUtf8)?;
    let file: File<T> = serde_json::from_str(json).map_err(|error| explain(json, &error))?;
    if file.format != FORMAT {
        return Err(PluginError::UnknownFormat);
    }
    if file.kind.0 != "language" {
        return Err(PluginError::UnknownKind);
    }
    let texts = file.texts;
    let field = |ok: bool, field| {
        if ok {
            Ok(())
        } else {
            Err(PluginError::Field(field))
        }
    };
    field(is_id(&file.id.0), Field::Id)?;
    field(is_version(&file.version.0), Field::Version)?;
    let tag = LanguageTag::parse(&file.language.tag.0).ok_or(PluginError::Field(Field::Tag))?;
    let script = tag.script();
    field(is_name(&file.name.0, script), Field::Name)?;
    field(
        (1..=MAX_AUTHORS).contains(&file.authors.len())
            && file.authors.iter().all(|author| is_name(&author.0, script)),
        Field::Authors,
    )?;
    field(is_name(&file.license.0, Script::Latin), Field::License)?;
    field(is_version(&file.catalog.0), Field::Catalog)?;
    field(
        LanguageTag::parse(&file.language.fallback.0).is_some(),
        Field::Fallback,
    )?;
    let manifest = Manifest {
        id: file.id.0.into_owned(),
        version: file.version.0.into_owned(),
        name: file.name.0.into_owned(),
        authors: file
            .authors
            .into_iter()
            .map(|author| author.0.into_owned())
            .collect(),
        license: file.license.0.into_owned(),
        catalog: file.catalog.0.into_owned(),
        tag,
        fallback: file.language.fallback.0.into_owned(),
    };
    Ok((manifest, texts))
}

/// A file of a later format may have fields this version does not know:
/// say which of the two it is, not where the JSON surprised us.
fn explain(json: &str, error: &serde_json::Error) -> PluginError {
    #[derive(serde::Deserialize)]
    struct Probe<'a> {
        #[serde(rename = "argusPlugin")]
        format: Option<u32>,
        #[serde(borrow)]
        kind: Option<Text<'a>>,
    }
    match serde_json::from_str::<Probe>(json) {
        Ok(Probe {
            format: Some(format),
            ..
        }) if format != FORMAT => PluginError::UnknownFormat,
        Ok(Probe {
            kind: Some(kind), ..
        }) if kind.0 != "language" => PluginError::UnknownKind,
        _ => PluginError::Malformed {
            line: error.line(),
            column: error.column(),
        },
    }
}

/// `contoso.nl-nl`: two to four segments of lower case letters, digits and
/// inner hyphens.
pub fn is_id(id: &str) -> bool {
    let segments = id.split('.');
    (2..=4).contains(&segments.clone().count())
        && segments.into_iter().all(|segment| {
            (1..=32).contains(&segment.len())
                && !segment.starts_with('-')
                && !segment.ends_with('-')
                && segment
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        })
}

/// A semantic version of at most [`MAX_NAME`] characters.
fn is_version(version: &str) -> bool {
    if version.len() > MAX_NAME {
        return false;
    }
    let identifiers = |text: &str| {
        text.split('.').all(|part| {
            !part.is_empty() && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
    };
    let (rest, build) = version
        .split_once('+')
        .map_or((version, None), |(rest, build)| (rest, Some(build)));
    let (core, pre) = rest
        .split_once('-')
        .map_or((rest, None), |(core, pre)| (core, Some(pre)));
    let mut numbers = 0;
    core.split('.').all(|part| {
        numbers += 1;
        !part.is_empty()
            && part.len() <= 9
            && part.bytes().all(|b| b.is_ascii_digit())
            && (part == "0" || !part.starts_with('0'))
    }) && numbers == 3
        && pre.is_none_or(identifiers)
        && build.is_none_or(identifiers)
}

/// One line of plain words: shown in Argus's own question before a plugin is
/// used, so it may not look like anything else.
fn is_name(name: &str, script: Script) -> bool {
    !name.trim().is_empty()
        && name.chars().count() <= MAX_NAME
        && !name.contains(['\n', '\t'])
        && chars::allowed(name, script)
        && !rules::has_address(name)
}
