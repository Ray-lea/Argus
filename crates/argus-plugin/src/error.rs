//! Why a plugin, or one of its texts, is refused. None of these holds
//! anything the plugin wrote.

/// The whole file is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PluginError {
    /// More than [`crate::MAX_BYTES`].
    TooLarge,
    NotUtf8,
    /// The file starts with a byte order mark.
    ByteOrderMark,
    /// Not the JSON a plugin is made of: a syntax error, an unknown or
    /// missing field, or a value of another type.
    Malformed {
        line: usize,
        column: usize,
    },
    /// Made for a newer Argus: a format this one does not know.
    UnknownFormat,
    /// Not a language plugin.
    UnknownKind,
    /// A field of the manifest breaks its rule.
    Field(Field),
    /// More than [`crate::MAX_TEXTS`].
    TooManyTexts,
    DuplicateKey,
}

/// A field of the manifest.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Id,
    Version,
    Name,
    Authors,
    License,
    Catalog,
    Tag,
    Fallback,
}

impl PluginError {
    /// A name for logs and catalog keys.
    pub fn code(self) -> &'static str {
        match self {
            Self::TooLarge => "tooLarge",
            Self::NotUtf8 => "notUtf8",
            Self::ByteOrderMark => "byteOrderMark",
            Self::Malformed { .. } => "malformed",
            Self::UnknownFormat => "unknownFormat",
            Self::UnknownKind => "unknownKind",
            Self::Field(_) => "field",
            Self::TooManyTexts => "tooManyTexts",
            Self::DuplicateKey => "duplicateKey",
        }
    }
}

impl Field {
    /// The field as it is written in the file.
    pub fn name(self) -> &'static str {
        match self {
            Self::Id => "id",
            Self::Version => "version",
            Self::Name => "name",
            Self::Authors => "authors",
            Self::License => "license",
            Self::Catalog => "catalog",
            Self::Tag => "language.tag",
            Self::Fallback => "language.fallback",
        }
    }
}

/// One text is refused; the host shows its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Reason {
    /// Much longer than the English text.
    TooLong,
    /// The `{placeholders}` differ from the English text's.
    Placeholders,
    /// The `<tags>` differ from the English text's or do not pair up.
    Markup,
    /// More line breaks than the English text.
    LineBreaks,
    /// A web or mail address the English text does not have.
    Address,
    /// A character that is invisible, turns text around, or is not for text.
    Character,
    /// A file name, option or registry value the English text has is gone.
    Identifier,
    /// A list with another number of words than the English one.
    WordCount,
}

impl Reason {
    pub const ALL: [Self; 8] = [
        Self::TooLong,
        Self::Placeholders,
        Self::Markup,
        Self::LineBreaks,
        Self::Address,
        Self::Character,
        Self::Identifier,
        Self::WordCount,
    ];

    /// A name for logs and catalog keys.
    pub fn code(self) -> &'static str {
        match self {
            Self::TooLong => "tooLong",
            Self::Placeholders => "placeholders",
            Self::Markup => "markup",
            Self::LineBreaks => "lineBreaks",
            Self::Address => "address",
            Self::Character => "character",
            Self::Identifier => "identifier",
            Self::WordCount => "wordCount",
        }
    }
}
