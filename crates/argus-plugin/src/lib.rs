//! Argus plugins: a plugin is one JSON file of data. This crate turns its
//! bytes into checked values and does nothing else: it opens no file, runs
//! nothing a plugin holds and knows no path, address or command.
//!
//! The host says what its own texts are ([`Catalog`]); a language plugin is
//! checked against them text by text ([`load_language`]). What fails is left
//! out and counted, so a plugin made for another version of Argus still
//! works for what has not changed. The whole check runs at every load: a
//! note of an earlier one could be edited as easily as the file.
//!
//! What a plugin translates is the user's to decide, who is asked once whether
//! they trust where it comes from. The rules here keep a text from losing what
//! Argus puts into it, and say what a translator may want to look at again.
//!
//! Errors and reports carry kinds, counts and the host's own key names,
//! never the plugin's text. Format and rules: `docs/development/plugins.md`.
#![forbid(unsafe_code)]

mod author;
mod chars;
mod error;
mod file;
mod language;
mod plural;
mod rules;
mod tag;

pub use author::{Header, sync, template};
pub use chars::is_hidden;
pub use error::{Field, Note, PluginError, Reason};
pub use file::{FORMAT, MAX_BYTES, MAX_TEXTS, Manifest, inspect, is_id};
pub use language::{Coverage, LanguageTexts, Report, load_language};
pub use plural::PluralRule;
pub use tag::{LanguageTag, Script};

/// What the host knows about its own texts; a plugin is checked against it.
pub trait Catalog {
    /// The English text of `key`, none where a translation would have no
    /// effect. A message with plural forms has one entry per form
    /// (`rows.one`, `rows.other`) and none for `rows` itself.
    fn english(&self, key: &str) -> Option<&str>;
    /// Every key [`Catalog::english`] knows.
    fn keys(&self) -> Box<dyn Iterator<Item = &str> + '_>;
    /// Whether `tag` is one of the host's own languages, which alone can be
    /// what a plugin falls back to.
    fn has_language(&self, tag: &str) -> bool;
    /// Whether `key` is a list the host splits at spaces, so that its
    /// translation should have as many words as the English text.
    fn is_word_list(&self, _key: &str) -> bool {
        false
    }
}
