//! Structured field filtering (`field:value`), OR (`|`), AND (whitespace),
//! safe plain-text fallback, and cursor-aware field/value completions for list
//! search boxes.

use std::ops::Range;

use crate::page::Page;
use crate::search_fold::{self, fold, pid_starts_with};

/// Which list page a search box filters: decides the recognized field names
/// and the suggestions offered under the search box.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SearchScope {
    Processes,
    Services,
    Startup,
    Network,
    History,
}

impl SearchScope {
    /// The search scope of `page`, if it uses a structured list search box.
    pub const fn for_page(page: Page) -> Option<Self> {
        match page {
            Page::Processes => Some(Self::Processes),
            Page::Services => Some(Self::Services),
            Page::Startup => Some(Self::Startup),
            Page::Network => Some(Self::Network),
            Page::History => Some(Self::History),
            Page::Performance | Page::Components | Page::Settings | Page::About => None,
        }
    }

    /// The fields recognized in this scope, in suggestion display order.
    pub const fn fields(self) -> &'static [FieldSpec] {
        match self {
            Self::Processes => PROCESS_FIELDS,
            Self::Services => SERVICE_FIELDS,
            Self::Startup => STARTUP_FIELDS,
            Self::Network => NETWORK_FIELDS,
            Self::History => HISTORY_FIELDS,
        }
    }

    /// Looks up a field by canonical name or alias (ASCII case-insensitive).
    pub fn find_field(self, key: &str) -> Option<&'static FieldSpec> {
        self.fields().iter().find(|spec| {
            spec.name.eq_ignore_ascii_case(key)
                || spec
                    .aliases
                    .iter()
                    .any(|alias| alias.eq_ignore_ascii_case(key))
        })
    }
}

/// One suggested value for an enumerated field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ValueSpec {
    /// Canonical value inserted after `field:`.
    pub value: &'static str,
    /// Optional locale key describing the value beside its token.
    pub label_key: Option<&'static str>,
}

/// Metadata for one structured search field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FieldSpec {
    /// Canonical field name (lowercase ASCII), e.g. `"pid"`.
    pub name: &'static str,
    /// Alternative accepted names (lowercase ASCII), e.g. `&["cmdline"]`.
    pub aliases: &'static [&'static str],
    /// Locale key for the short label shown beside the field in suggestions.
    pub label_key: &'static str,
    /// Static value suggestions for enumerated fields; empty for free-form fields.
    pub values: &'static [ValueSpec],
}

const fn val(value: &'static str, label_key: Option<&'static str>) -> ValueSpec {
    ValueSpec { value, label_key }
}

const PROCESS_ARCH_VALUES: &[ValueSpec] = &[
    val("x64", None),
    val("x86", None),
    val("arm64", None),
    val("arm", None),
];

const BOOL_YES_NO_VALUES: &[ValueSpec] = &[
    val("true", Some("processes.columns.yes")),
    val("false", Some("processes.columns.no")),
];

const PROCESS_STATUS_VALUES: &[ValueSpec] = &[
    val("suspended", Some("processes.suspended")),
    val("efficiency", Some("processes.column.efficiency.label")),
    val("frozen", Some("shell.search.suggest.frozen")),
    val("normal", Some("processes.priority.normal")),
];

const PROCESS_USER_VALUES: &[ValueSpec] = &[val("system", Some("processes.user.system"))];

const PROCESS_FIELDS: &[FieldSpec] = &[
    FieldSpec {
        name: "pid",
        aliases: &[],
        label_key: "processes.column.pid.title",
        values: &[],
    },
    FieldSpec {
        name: "ppid",
        aliases: &[],
        label_key: "processes.column.ppid.label",
        values: &[],
    },
    FieldSpec {
        name: "name",
        aliases: &[],
        label_key: "common.name",
        values: &[],
    },
    FieldSpec {
        name: "cmd",
        aliases: &["cmdline"],
        label_key: "processes.column.commandLine.label",
        values: &[],
    },
    FieldSpec {
        name: "path",
        aliases: &[],
        label_key: "processes.column.path.label",
        values: &[],
    },
    FieldSpec {
        name: "desc",
        aliases: &["description"],
        label_key: "processes.column.description.label",
        values: &[],
    },
    FieldSpec {
        name: "company",
        aliases: &[],
        label_key: "processes.column.company.label",
        values: &[],
    },
    FieldSpec {
        name: "win",
        aliases: &["title"],
        label_key: "shell.search.suggest.window",
        values: &[],
    },
    FieldSpec {
        name: "svc",
        aliases: &["service"],
        label_key: "shell.page.services",
        values: &[],
    },
    FieldSpec {
        name: "user",
        aliases: &[],
        label_key: "shell.search.suggest.user",
        values: PROCESS_USER_VALUES,
    },
    FieldSpec {
        name: "arch",
        aliases: &[],
        label_key: "processes.column.architecture.label",
        values: PROCESS_ARCH_VALUES,
    },
    FieldSpec {
        name: "elevated",
        aliases: &[],
        label_key: "processes.column.elevated.label",
        values: BOOL_YES_NO_VALUES,
    },
    FieldSpec {
        name: "status",
        aliases: &[],
        label_key: "common.status",
        values: PROCESS_STATUS_VALUES,
    },
];

const NETWORK_PROTO_VALUES: &[ValueSpec] = &[
    val("tcp", Some("connections.protocolFilter.tcp")),
    val("tcp6", Some("connections.protocolFilter.tcp6")),
    val("udp", Some("connections.protocolFilter.udp")),
    val("udp6", Some("connections.protocolFilter.udp6")),
];

const NETWORK_STATE_VALUES: &[ValueSpec] = &[
    val("listen", Some("connections.state.listen")),
    val("established", Some("connections.state.established")),
    val("synSent", Some("connections.state.synSent")),
    val("synReceived", Some("connections.state.synReceived")),
    val("finWait1", Some("connections.state.finWait1")),
    val("finWait2", Some("connections.state.finWait2")),
    val("closeWait", Some("connections.state.closeWait")),
    val("closing", Some("connections.state.closing")),
    val("lastAck", Some("connections.state.lastAck")),
    val("timeWait", Some("connections.state.timeWait")),
    val("closed", Some("connections.state.closed")),
];

const NETWORK_FIELDS: &[FieldSpec] = &[
    FieldSpec {
        name: "pid",
        aliases: &[],
        label_key: "processes.column.pid.title",
        values: &[],
    },
    FieldSpec {
        name: "name",
        aliases: &["process"],
        label_key: "connections.column.process",
        values: &[],
    },
    FieldSpec {
        name: "port",
        aliases: &[],
        label_key: "shell.search.suggest.port",
        values: &[],
    },
    FieldSpec {
        name: "lport",
        aliases: &["localport"],
        label_key: "connections.column.localPort",
        values: &[],
    },
    FieldSpec {
        name: "rport",
        aliases: &["remoteport"],
        label_key: "connections.column.remotePort",
        values: &[],
    },
    FieldSpec {
        name: "addr",
        aliases: &["address"],
        label_key: "shell.search.suggest.address",
        values: &[],
    },
    FieldSpec {
        name: "local",
        aliases: &["localaddr"],
        label_key: "connections.column.localAddress",
        values: &[],
    },
    FieldSpec {
        name: "remote",
        aliases: &["remoteaddr"],
        label_key: "connections.column.remoteAddress",
        values: &[],
    },
    FieldSpec {
        name: "proto",
        aliases: &["protocol"],
        label_key: "connections.column.protocol",
        values: NETWORK_PROTO_VALUES,
    },
    FieldSpec {
        name: "state",
        aliases: &[],
        label_key: "common.status",
        values: NETWORK_STATE_VALUES,
    },
    FieldSpec {
        name: "note",
        aliases: &[],
        label_key: "common.marks.note",
        values: &[],
    },
];

const SERVICE_STATE_VALUES: &[ValueSpec] = &[
    val("running", Some("services.state.running")),
    val("stopped", Some("services.state.stopped")),
    val("paused", Some("services.state.paused")),
    val("startPending", Some("services.state.startPending")),
    val("stopPending", Some("services.state.stopPending")),
    val("pausePending", Some("services.state.pausePending")),
    val("continuePending", Some("services.state.continuePending")),
];

const SERVICE_START_VALUES: &[ValueSpec] = &[
    val("auto", Some("services.startType.auto")),
    val("autoDelayed", Some("services.startType.autoDelayed")),
    val("manual", Some("services.startType.manual")),
    val("disabled", Some("services.startType.disabled")),
    val("boot", Some("services.startType.boot")),
    val("system", Some("services.startType.system")),
];

const SERVICE_FIELDS: &[FieldSpec] = &[
    FieldSpec {
        name: "pid",
        aliases: &[],
        label_key: "processes.column.pid.title",
        values: &[],
    },
    FieldSpec {
        name: "name",
        aliases: &[],
        label_key: "services.column.display",
        values: &[],
    },
    FieldSpec {
        name: "desc",
        aliases: &["description"],
        label_key: "services.column.description",
        values: &[],
    },
    FieldSpec {
        name: "state",
        aliases: &[],
        label_key: "common.status",
        values: SERVICE_STATE_VALUES,
    },
    FieldSpec {
        name: "start",
        aliases: &["starttype"],
        label_key: "services.column.startType",
        values: SERVICE_START_VALUES,
    },
    FieldSpec {
        name: "path",
        aliases: &["cmd"],
        label_key: "common.command",
        values: &[],
    },
    FieldSpec {
        name: "account",
        aliases: &[],
        label_key: "shell.search.suggest.account",
        values: &[],
    },
    FieldSpec {
        name: "note",
        aliases: &[],
        label_key: "common.marks.note",
        values: &[],
    },
];

const STARTUP_LOCATION_VALUES: &[ValueSpec] = &[
    val("registry", Some("startup.locationFilter.registry")),
    val("folder", Some("startup.locationFilter.folder")),
    val("package", Some("startup.locationFilter.package")),
    val("task", Some("startup.locationFilter.task")),
];

const STARTUP_USER_VALUES: &[ValueSpec] = &[
    val("current", Some("startup.user.current")),
    val("everyone", Some("startup.user.everyone")),
    val("system", Some("startup.user.system")),
    val("other", Some("startup.user.other")),
];

const STARTUP_ENABLED_VALUES: &[ValueSpec] = &[
    val("true", Some("common.enabled")),
    val("false", Some("common.disabled")),
];

const STARTUP_TRIGGER_VALUES: &[ValueSpec] = &[
    val("boot", Some("startup.trigger.boot")),
    val("logon", Some("startup.trigger.logon")),
    val("time", Some("startup.trigger.time")),
    val("daily", Some("startup.trigger.daily")),
    val("weekly", Some("startup.trigger.weekly")),
    val("monthly", Some("startup.trigger.monthly")),
];

const STARTUP_FIELDS: &[FieldSpec] = &[
    FieldSpec {
        name: "name",
        aliases: &[],
        label_key: "common.name",
        values: &[],
    },
    FieldSpec {
        name: "entry",
        aliases: &[],
        label_key: "shell.search.suggest.entry",
        values: &[],
    },
    FieldSpec {
        name: "publisher",
        aliases: &[],
        label_key: "startup.column.publisher",
        values: &[],
    },
    FieldSpec {
        name: "cmd",
        aliases: &["command"],
        label_key: "common.command",
        values: &[],
    },
    FieldSpec {
        name: "path",
        aliases: &[],
        label_key: "processes.column.path.label",
        values: &[],
    },
    FieldSpec {
        name: "location",
        aliases: &[],
        label_key: "startup.column.location",
        values: STARTUP_LOCATION_VALUES,
    },
    FieldSpec {
        name: "user",
        aliases: &[],
        label_key: "startup.column.user",
        values: STARTUP_USER_VALUES,
    },
    FieldSpec {
        name: "enabled",
        aliases: &[],
        label_key: "common.status",
        values: STARTUP_ENABLED_VALUES,
    },
    FieldSpec {
        name: "trigger",
        aliases: &[],
        label_key: "startup.column.trigger",
        values: STARTUP_TRIGGER_VALUES,
    },
    FieldSpec {
        name: "note",
        aliases: &[],
        label_key: "common.marks.note",
        values: &[],
    },
];

const HISTORY_FIELDS: &[FieldSpec] = &[FieldSpec {
    name: "name",
    aliases: &[],
    label_key: "common.name",
    values: &[],
}];

/// One AND-ed condition inside an OR branch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Clause {
    /// A recognized `field:value` filter; `field` is the canonical lowercase
    /// field name and `value` is folded with [`fold`].
    Field { field: &'static str, value: String },
    /// A plain fuzzy term (folded); matches across default searchable fields.
    Text(String),
}

impl Clause {
    pub fn is_digits(text: &str) -> bool {
        !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit())
    }
}

/// Parsed search expression: OR across `branches` (`|`), AND across clauses
/// within each branch (whitespace). Empty `branches` matches everything.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StructuredQuery {
    branches: Vec<Vec<Clause>>,
}

impl StructuredQuery {
    pub fn parse(scope: SearchScope, text: &str) -> Self {
        let mut branches = Vec::new();
        for branch_slice in split_unquoted(text, |ch| ch == '|') {
            let mut clauses = Vec::new();
            for raw in split_unquoted(branch_slice, char::is_whitespace) {
                if let Some(clause) = parse_token(scope, raw)
                    && !clauses.contains(&clause)
                {
                    clauses.push(clause);
                }
            }
            if !clauses.is_empty() && !branches.contains(&clauses) {
                branches.push(clauses);
            }
        }
        Self { branches }
    }

    /// True when the query has no active terms (matches everything).
    pub fn is_empty(&self) -> bool {
        self.branches.is_empty()
    }

    /// True when any clause constrains a specific field (`field:value`).
    pub fn has_fields(&self) -> bool {
        self.branches
            .iter()
            .any(|b| b.iter().any(|c| matches!(c, Clause::Field { .. })))
    }

    /// The OR branches, each holding AND-ed clauses.
    pub fn branches(&self) -> &[Vec<Clause>] {
        &self.branches
    }

    /// Evaluates the query: returns `true` when empty, or when at least one OR
    /// branch has every clause satisfied. The callback receives `(clause, branch_len)`.
    pub fn matches(&self, mut eval: impl FnMut(&Clause, usize) -> bool) -> bool {
        if self.branches.is_empty() {
            return true;
        }
        self.branches
            .iter()
            .any(|branch| branch.iter().all(|clause| eval(clause, branch.len())))
    }

    /// A plain-text branch can match an app as a whole even if a different
    /// OR branch restricts individual processes by field.
    pub fn matches_plain_text(&self, haystack: &str) -> bool {
        self.matches(|clause, _| match clause {
            Clause::Text(term) => search_fold::contains(haystack, term),
            Clause::Field { .. } => false,
        })
    }
}

/// Fast check matching [`StructuredQuery::is_empty`] for UI guards.
pub fn is_blank(scope: SearchScope, text: &str) -> bool {
    if search_fold::is_blank(text) {
        return true;
    }
    if !text.contains(':') && !text.contains('"') {
        return false;
    }
    split_unquoted(text, |ch| ch == '|' || ch.is_whitespace())
        .all(|raw| token_parts(scope, raw).1.is_empty())
}

/// Prefix match on a decimal `u32` (PID, PPID, port).
pub fn number_starts_with(number: u32, prefix: &str) -> bool {
    !prefix.is_empty() && Clause::is_digits(prefix) && pid_starts_with(number, prefix)
}

/// Parses a folded boolean filter value (`true`/`yes`/`1`/`on` vs `false`/`no`/`0`/`off`,
/// including unambiguous prefixes like `t`/`f`/`y`/`n`).
pub fn matches_bool(actual: bool, value: &str) -> bool {
    if value.is_empty() {
        return false;
    }
    if "true".starts_with(value) || "yes".starts_with(value) || value == "1" || value == "on" {
        actual
    } else if "false".starts_with(value)
        || "no".starts_with(value)
        || value == "0"
        || value == "off"
    {
        !actual
    } else {
        false
    }
}

/// Matches a protocol tag (`tcp`, `tcp6`, `udp`, `udp6`, plus explicit `tcp4`/`udp4`).
pub fn matches_protocol(protocol: &str, ipv6: bool, value: &str) -> bool {
    if value.is_empty() {
        return false;
    }
    let tag = match (protocol, ipv6) {
        ("tcp", false) => "tcp",
        ("tcp", true) => "tcp6",
        ("udp", false) => "udp",
        ("udp", true) => "udp6",
        _ => protocol,
    };
    if value == "tcp4" {
        return protocol == "tcp" && !ipv6;
    }
    if value == "udp4" {
        return protocol == "udp" && !ipv6;
    }
    tag.starts_with(value)
}

/// Matches an enumerated canonical code (ASCII case-insensitive prefix or substring)
/// or an optional localized label (folded substring).
pub fn matches_enum(code: &str, localized: Option<&str>, value: &str) -> bool {
    if value.is_empty() {
        return false;
    }
    search_fold::contains(code, value)
        || localized.is_some_and(|label| search_fold::contains(label, value))
}

// ---- Tokenization ---------------------------------------------------------------

fn split_unquoted(text: &str, separator: impl Fn(char) -> bool) -> impl Iterator<Item = &str> {
    let mut in_quotes = false;
    text.split(move |ch| {
        if ch == '"' {
            in_quotes = !in_quotes;
        }
        !in_quotes && separator(ch)
    })
    .filter(|part| !part.is_empty())
}

fn strip_quotes(raw: &str) -> &str {
    let raw = raw.strip_prefix('"').unwrap_or(raw);
    raw.strip_suffix('"').unwrap_or(raw)
}

fn is_field_key_char(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || ch == '_' || ch == '-'
}

/// Splits `raw` into `(field_spec, value_slice)` only when `raw` starts with a
/// recognized unquoted `key:` for `scope`.
fn split_known_field(scope: SearchScope, raw: &str) -> Option<(&'static FieldSpec, &str)> {
    if raw.starts_with('"') {
        return None;
    }
    let colon = raw.find(':')?;
    let key = &raw[..colon];
    if key.is_empty() || !key.chars().all(is_field_key_char) {
        return None;
    }
    let spec = scope.find_field(key)?;
    Some((spec, &raw[colon + 1..]))
}

fn token_parts(scope: SearchScope, raw: &str) -> (Option<&'static str>, &str) {
    let (field, value) =
        split_known_field(scope, raw).map_or((None, raw), |(spec, value)| (Some(spec.name), value));
    (field, strip_quotes(value).trim())
}

fn parse_token(scope: SearchScope, raw: &str) -> Option<Clause> {
    let (field, cleaned) = token_parts(scope, raw);
    if cleaned.is_empty() {
        return None;
    }
    let value = fold(cleaned);
    Some(match field {
        Some(field) => Clause::Field { field, value },
        None => Clause::Text(value),
    })
}

// ---- Autocomplete Engine --------------------------------------------------------

/// Whether the suggestion menu is offering field names or values for one field.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CompletionKind {
    Fields,
    Values { field: &'static str },
}

/// One selectable item in the search suggestion popover.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompletionItem {
    /// Text displayed in the primary monospace/code badge, e.g. `"pid:"` or `"tcp6"`.
    pub display: String,
    /// Text inserted to replace `CompletionSet::replace`.
    pub insert: String,
    /// Optional locale key for the right-hand description.
    pub label_key: Option<&'static str>,
    /// Optional literal description (used for dynamic values such as user names).
    pub label_literal: Option<String>,
    /// Whether picking this item should keep the popup open (true for fields
    /// that have value completions, or to immediately transition into values).
    pub keep_open: bool,
}

/// All completions applicable at the current cursor position.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompletionSet {
    pub kind: CompletionKind,
    /// UTF-8 byte range in the input text that picking an item replaces.
    pub replace: Range<usize>,
    pub items: Vec<CompletionItem>,
}

/// Computes field or value suggestions for `text` at UTF-8 byte `cursor`.
/// Returns `None` when no suggestions apply (popup stays hidden).
pub fn completions(
    scope: SearchScope,
    text: &str,
    cursor: usize,
    dynamic_users: &[String],
) -> Option<CompletionSet> {
    let cursor = clamp_char_boundary(text, cursor);
    let token_range = active_token_range(text, cursor)?;
    let token = &text[token_range.clone()];

    // Check whether the active token starts with a known `field:`.
    if let Some((spec, val_raw)) = split_known_field(scope, token) {
        let val_clean = strip_quotes(val_raw);
        let prefix = fold(val_clean);
        let mut candidates: Vec<(String, Option<&'static str>, Option<String>)> = spec
            .values
            .iter()
            .map(|v| (v.value.to_owned(), v.label_key, None))
            .collect();
        if scope == SearchScope::Processes && spec.name == "user" {
            for user in dynamic_users {
                let trimmed = user.trim();
                if !trimmed.is_empty()
                    && !candidates
                        .iter()
                        .any(|(existing, _, _)| existing.eq_ignore_ascii_case(trimmed))
                {
                    candidates.push((trimmed.to_owned(), None, None));
                }
            }
        }
        if candidates.is_empty() {
            return None;
        }
        let mut items: Vec<CompletionItem> = candidates
            .into_iter()
            .filter(|(value, _, _)| prefix.is_empty() || fold(value).starts_with(&prefix))
            .map(|(value, label_key, label_literal)| {
                let formatted = if value.chars().any(char::is_whitespace) {
                    format!("{}:\"{value}\" ", spec.name)
                } else {
                    format!("{}:{value} ", spec.name)
                };
                CompletionItem {
                    display: value,
                    insert: formatted,
                    label_key,
                    label_literal,
                    keep_open: false,
                }
            })
            .collect();
        if items.is_empty() {
            return None;
        }
        // Hide once the user already finished typing the only exact value.
        if items.len() == 1 && !prefix.is_empty() && fold(&items[0].display) == prefix {
            return None;
        }
        items.truncate(12);
        return Some(CompletionSet {
            kind: CompletionKind::Values { field: spec.name },
            replace: token_range,
            items,
        });
    }

    // Do not suggest fields if the token already contains `:` (unknown prefix
    // like `C:\` or `127.0.0.1:80`) or starts with a quote.
    if token.contains(':') || token.starts_with('"') {
        return None;
    }

    let prefix = fold(token);
    let items: Vec<CompletionItem> = scope
        .fields()
        .iter()
        .filter(|spec| {
            prefix.is_empty()
                || spec.name.starts_with(&prefix)
                || spec.aliases.iter().any(|alias| alias.starts_with(&prefix))
        })
        .map(|spec| {
            let has_values = !spec.values.is_empty()
                || (scope == SearchScope::Processes
                    && spec.name == "user"
                    && !dynamic_users.is_empty());
            CompletionItem {
                display: format!("{}:", spec.name),
                insert: format!("{}:", spec.name),
                label_key: Some(spec.label_key),
                label_literal: None,
                keep_open: has_values,
            }
        })
        .collect();

    if items.is_empty() {
        return None;
    }
    Some(CompletionSet {
        kind: CompletionKind::Fields,
        replace: token_range,
        items,
    })
}

/// Applies `item` over `replace` in `text`, returning `(new_text, new_cursor_byte)`.
pub fn apply_completion(
    text: &str,
    replace: Range<usize>,
    item: &CompletionItem,
) -> (String, usize) {
    let start = clamp_char_boundary(text, replace.start);
    let end = clamp_char_boundary(text, replace.end).max(start);
    let before = &text[..start];
    let after = &text[end..];
    // Avoid doubling whitespace when a value completion already ends with a space;
    // keep the cursor after the preserved whitespace so the user can type the next term.
    let trailing_ws = if item.insert.ends_with(' ') && after.starts_with(char::is_whitespace) {
        after.chars().next().map_or(0, char::len_utf8)
    } else {
        0
    };
    let insert = if trailing_ws > 0 {
        item.insert.trim_end_matches(' ')
    } else {
        item.insert.as_str()
    };
    let mut out = String::with_capacity(before.len() + insert.len() + after.len());
    out.push_str(before);
    out.push_str(insert);
    let new_cursor = out.len() + trailing_ws;
    out.push_str(after);
    (out, new_cursor)
}

fn clamp_char_boundary(text: &str, mut byte: usize) -> usize {
    byte = byte.min(text.len());
    while byte > 0 && !text.is_char_boundary(byte) {
        byte -= 1;
    }
    byte
}

/// Finds the active token's byte range around `cursor` (boundaries are unquoted
/// whitespace and unquoted `|`). Returns `None` if the cursor is inside a
/// quoted literal that does not belong to a `field:"..."` token.
fn active_token_range(text: &str, cursor: usize) -> Option<Range<usize>> {
    let mut in_quotes = false;
    let mut token_start: Option<usize> = None;
    for (idx, ch) in text.char_indices() {
        if idx == cursor {
            let start = token_start.unwrap_or(cursor);
            // Extend to the end of this token so replacing edits the whole word.
            let end = token_end_from(text, cursor, in_quotes);
            return Some(start..end);
        }
        if ch == '"' {
            if token_start.is_none() {
                token_start = Some(idx);
            }
            in_quotes = !in_quotes;
        } else if (ch.is_whitespace() || ch == '|') && !in_quotes {
            token_start = None;
        } else if token_start.is_none() {
            token_start = Some(idx);
        }
    }
    // Cursor is at the end of `text`.
    let start = token_start.unwrap_or(cursor);
    Some(start..cursor)
}

fn token_end_from(text: &str, from: usize, mut in_quotes: bool) -> usize {
    for (offset, ch) in text[from..].char_indices() {
        if ch == '"' {
            in_quotes = !in_quotes;
        } else if (ch.is_whitespace() || ch == '|') && !in_quotes {
            return from + offset;
        }
    }
    text.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_fields_and_plain_terms_with_or_and_and() {
        let q = StructuredQuery::parse(
            SearchScope::Processes,
            "pid:10068 chrome | cmd:\"server --port 4200\" node",
        );
        assert!(q.has_fields());
        assert_eq!(q.branches().len(), 2);
        assert_eq!(
            q.branches()[0],
            vec![
                Clause::Field {
                    field: "pid",
                    value: "10068".into(),
                },
                Clause::Text("chrome".into()),
            ]
        );
        assert_eq!(
            q.branches()[1],
            vec![
                Clause::Field {
                    field: "cmd",
                    value: "server --port 4200".into(),
                },
                Clause::Text("node".into()),
            ]
        );
    }

    #[test]
    fn resolves_field_aliases_and_falls_back_on_unknown_prefixes() {
        let q = StructuredQuery::parse(
            SearchScope::Processes,
            "cmdline:stdio title:Argus C:\\Windows\\explorer.exe http://localhost:3000",
        );
        assert_eq!(
            q.branches()[0],
            vec![
                Clause::Field {
                    field: "cmd",
                    value: "stdio".into(),
                },
                Clause::Field {
                    field: "win",
                    value: "argus".into(),
                },
                Clause::Text("c:\\windows\\explorer.exe".into()),
                Clause::Text("http://localhost:3000".into()),
            ]
        );

        let net = StructuredQuery::parse(SearchScope::Network, "127.0.0.1:8080 ::1 lport:443");
        assert_eq!(
            net.branches()[0],
            vec![
                Clause::Text("127.0.0.1:8080".into()),
                Clause::Text("::1".into()),
                Clause::Field {
                    field: "lport",
                    value: "443".into(),
                },
            ]
        );
    }

    #[test]
    fn incomplete_field_stays_blank_until_value_is_typed() {
        for text in ["", "   ", "|", "pid:", "pid: | name:"] {
            assert!(
                StructuredQuery::parse(SearchScope::Processes, text).is_empty(),
                "{text:?}"
            );
            assert!(is_blank(SearchScope::Processes, text), "{text:?}");
        }
        assert!(!is_blank(SearchScope::Processes, "pid:1"));
        assert!(!is_blank(SearchScope::Processes, "pid: chrome"));
        for scope in [
            SearchScope::Processes,
            SearchScope::Network,
            SearchScope::Services,
        ] {
            for text in [
                r#"name:"  " | pid:"#,
                r#""pid:""#,
                "lport:",
                "cmd:",
                "state: |",
                r#"name:"a | b""#,
                "|| |",
                "地址",
            ] {
                assert_eq!(
                    is_blank(scope, text),
                    StructuredQuery::parse(scope, text).is_empty(),
                    "{scope:?}: {text:?}"
                );
            }
        }
    }

    #[test]
    fn field_and_value_completions_work_across_scopes() {
        // Empty box suggests all fields for the current page.
        let set = completions(SearchScope::Network, "", 0, &[]).unwrap();
        assert_eq!(set.kind, CompletionKind::Fields);
        assert!(set.items.iter().any(|i| i.display == "pid:"));
        assert!(set.items.iter().any(|i| i.display == "proto:"));

        // Typing `p` filters to fields starting with `p` (or alias starting with `p`).
        let set = completions(SearchScope::Network, "p", 1, &[]).unwrap();
        assert_eq!(set.kind, CompletionKind::Fields);
        assert!(set.items.iter().any(|i| i.display == "pid:"));
        assert!(set.items.iter().any(|i| i.display == "port:"));
        assert!(set.items.iter().any(|i| i.display == "proto:"));
        assert!(!set.items.iter().any(|i| i.display == "state:"));

        // Picking `proto:` inserts `proto:` and keeps popup open for values.
        let proto = set.items.iter().find(|i| i.display == "proto:").unwrap();
        assert!(proto.keep_open);
        let (next, cursor) = apply_completion("p", set.replace.clone(), proto);
        assert_eq!(next, "proto:");
        assert_eq!(cursor, 6);

        // Immediately offers enum values for `proto:`.
        let vals = completions(SearchScope::Network, &next, cursor, &[]).unwrap();
        assert_eq!(vals.kind, CompletionKind::Values { field: "proto" });
        assert_eq!(
            vals.items
                .iter()
                .map(|i| i.display.as_str())
                .collect::<Vec<_>>(),
            vec!["tcp", "tcp6", "udp", "udp6"]
        );

        // Filtering values by prefix `t` narrows to `tcp` and `tcp6`.
        let vals = completions(SearchScope::Network, "proto:t", 7, &[]).unwrap();
        assert_eq!(
            vals.items
                .iter()
                .map(|i| i.display.as_str())
                .collect::<Vec<_>>(),
            vec!["tcp", "tcp6"]
        );

        // Applying `tcp6` inserts trailing space and advances cursor.
        let tcp6 = vals.items.iter().find(|i| i.display == "tcp6").unwrap();
        let (done, cursor) = apply_completion("proto:t", vals.replace.clone(), tcp6);
        assert_eq!(done, "proto:tcp6 ");
        assert_eq!(cursor, 11);

        // Exact sole match hides popup.
        assert!(completions(SearchScope::Network, "proto:tcp6", 10, &[]).is_none());

        // Free-form field value (`pid:100`) hides popup.
        assert!(completions(SearchScope::Network, "pid:100", 7, &[]).is_none());

        // After trailing space, field completions reappear for the next AND term.
        let after_space = completions(SearchScope::Network, "proto:tcp6 ", 11, &[]).unwrap();
        assert_eq!(after_space.kind, CompletionKind::Fields);
        assert_eq!(after_space.replace, 11..11);

        // Dynamic users appear in `user:` completions on Processes, including
        // ordinary spaces and Unicode whitespace (e.g. U+00A0).
        let nbsp_user = "Carol\u{00a0}Lee".to_owned();
        let users = vec![
            "Alice".to_owned(),
            "Bob Smith".to_owned(),
            nbsp_user.clone(),
        ];
        let user_vals = completions(SearchScope::Processes, "user:", 5, &users).unwrap();
        assert_eq!(user_vals.kind, CompletionKind::Values { field: "user" });
        assert!(user_vals.items.iter().any(|i| i.display == "system"));
        assert!(user_vals.items.iter().any(|i| i.display == "Alice"));
        let bob = user_vals
            .items
            .iter()
            .find(|i| i.display == "Bob Smith")
            .unwrap();
        assert_eq!(bob.insert, "user:\"Bob Smith\" ");
        let carol = user_vals
            .items
            .iter()
            .find(|i| i.display == nbsp_user)
            .unwrap();
        assert_eq!(carol.insert, "user:\"Carol\u{00a0}Lee\" ");
        let parsed = StructuredQuery::parse(SearchScope::Processes, &carol.insert);
        assert_eq!(
            parsed.branches()[0],
            vec![Clause::Field {
                field: "user",
                value: fold(&nbsp_user),
            }]
        );
    }

    #[test]
    fn protocol_and_bool_helpers_match_expected_values() {
        assert!(matches_protocol("tcp", false, "tcp"));
        assert!(matches_protocol("tcp", true, "tcp"));
        assert!(matches_protocol("tcp", true, "tcp6"));
        assert!(!matches_protocol("tcp", false, "tcp6"));
        assert!(matches_protocol("tcp", false, "tcp4"));
        assert!(!matches_protocol("tcp", true, "tcp4"));
        assert!(matches_bool(true, "true"));
        assert!(matches_bool(true, "t"));
        assert!(matches_bool(false, "false"));
        assert!(matches_bool(false, "no"));
        assert!(!matches_bool(true, "false"));
    }

    #[test]
    fn cursor_in_middle_of_query_replaces_only_active_token() {
        let text = "pi | state:listen";
        let set = completions(SearchScope::Network, text, 2, &[]).unwrap();
        let pid = set.items.iter().find(|i| i.display == "pid:").unwrap();
        let (out, cursor) = apply_completion(text, set.replace, pid);
        assert_eq!(out, "pid: | state:listen");
        assert_eq!(cursor, 4);

        // When a value completion trims its duplicate trailing space before
        // existing whitespace, the cursor still advances past that whitespace.
        let text = "proto:t | state:listen";
        let set = completions(SearchScope::Network, text, 7, &[]).unwrap();
        let tcp6 = set.items.iter().find(|i| i.display == "tcp6").unwrap();
        let (out, cursor) = apply_completion(text, set.replace, tcp6);
        assert_eq!(out, "proto:tcp6 | state:listen");
        assert_eq!(cursor, 11);
        assert_eq!(&out[cursor..], "| state:listen");
    }
}
