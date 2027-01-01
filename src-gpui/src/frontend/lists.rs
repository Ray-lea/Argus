//! Rows of the service, startup and connection lists.
//!
//! A list is built from its source (the page's last read) and what the page
//! shows it with (`ListSpec`), all owned: the connection list, thousands of
//! rows that change with every read and name their owners from every sample,
//! is built off the UI thread, and the UI thread only installs the result
//! (`Desktop::refresh_connections`).
use super::collation::{self, SortKey};
use super::model::{Row, boolean};
use super::theme::label;
use super::*;
use argus_core::ProcessRow;
use argus_core::connections::Connection;
use argus_core::services::ServiceInfo;
use argus_core::startup::StartupItem;
use argus_view_logic::startup_place;
use std::cmp::Ordering;

/// What a connection row shows of the process that owns it.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Owner {
    app_key: String,
    pub name: String,
    pub description: String,
    pub icon: Option<u32>,
    pub source: argus_view_logic::process_icon::Source,
    pub windows: bool,
}

/// Loaded services and their precomputed PID -> display-name index so
/// snapshot row builds clone one `Arc` instead of rebuilding a `HashMap`.
#[derive(Clone)]
pub(in crate::frontend) struct ServiceList {
    items: Arc<Vec<Arc<ServiceInfo>>>,
    pub hosted: Arc<HashMap<u64, Vec<String>>>,
}

impl ServiceList {
    fn new(list: Vec<Arc<ServiceInfo>>) -> Self {
        let mut hosted: HashMap<u64, Vec<String>> = HashMap::new();
        for service in &list {
            if service.pid != 0 {
                hosted
                    .entry(u64::from(service.pid))
                    .or_default()
                    .push(service.display_name.clone());
            }
        }
        Self {
            items: Arc::new(list),
            hosted: Arc::new(hosted),
        }
    }
}

impl std::ops::Deref for ServiceList {
    type Target = Vec<Arc<ServiceInfo>>;

    fn deref(&self) -> &Self::Target {
        &self.items
    }
}

/// Connection list shared with UI-thread row builds.
pub(in crate::frontend) type ConnectionList = Arc<Vec<Arc<Connection>>>;
/// Connection owners by PID.
pub(super) type Owners = HashMap<u32, Owner>;

/// The owners of `connections` in a snapshot's process list.
pub(super) fn owners(processes: &[ProcessRow], connections: &[Arc<Connection>]) -> Owners {
    let owning: HashSet<u32> = connections.iter().map(|c| c.pid).collect();
    processes
        .iter()
        .filter(|p| owning.contains(&p.pid))
        .map(|p| {
            (
                p.pid,
                Owner {
                    app_key: match p.path.as_deref().filter(|s| !s.is_empty()) {
                        Some(path) => model::normalized_image_path(path),
                        None => p.name.to_lowercase(),
                    },
                    name: p.name.as_ref().to_owned(),
                    description: p.description.as_deref().unwrap_or("").to_owned(),
                    icon: p.icon,
                    source: argus_view_logic::process_icon::Source::of(p),
                    windows: p.windows_process,
                },
            )
        })
        .collect()
}

pub(super) enum ListSource<'a> {
    Services(&'a [Arc<ServiceInfo>]),
    Startup(&'a [Arc<StartupItem>]),
    Connections(&'a [Arc<Connection>]),
}

/// What a list page shows its source with.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct ListSpec {
    pub page: Page,
    pub query: String,
    /// The column filters that narrow the list, as (column, choice).
    pub filters: Vec<(&'static str, String)>,
    /// The order of the list. With none, or with a column of another list's
    /// table, the rows stay as their source lists them.
    pub sort: Option<tables::Sort>,
    /// The page's row marks (notes and pins), by mark key.
    pub marks: Value,
    /// Titles and the collation order follow the interface language.
    pub language: Language,
    pub visibility: Option<visibility::Rules>,
    /// Connections gather under their programs (`group_connections`), with
    /// the programs whose connections show, by `app_key`.
    pub grouped: bool,
    pub opened: HashSet<String>,
}

/// How a row compares in the chosen order, computed once per row.
enum Order {
    Key(SortKey),
    Protocol(SortKey, bool),
    Bool(bool),
    Number(u64),
    Missing,
}
impl Order {
    fn cmp(&self, other: &Self) -> Ordering {
        match (self, other) {
            (Order::Key(a), Order::Key(b)) => a.cmp(b),
            (Order::Protocol(a, a6), Order::Protocol(b, b6)) => a.cmp(b).then_with(|| a6.cmp(b6)),
            (Order::Bool(a), Order::Bool(b)) => a.cmp(b),
            (Order::Number(a), Order::Number(b)) => a.cmp(b),
            // One column gives every row the same kind, except a mix of
            // values compared as text.
            _ => Ordering::Equal,
        }
    }
}

fn read_mark(marks: &Value, mark_key: Option<&String>) -> (Option<String>, bool) {
    let mark = mark_key.map(|key| &marks[key]);
    let note = mark.and_then(|m| m["note"].as_str()).map(str::to_owned);
    let pinned = mark.is_some_and(|m| boolean(m, "pinned"));
    (note, pinned)
}

fn finish_ordered(mut ordered: Vec<(Order, Row)>, spec: &ListSpec) -> Vec<Row> {
    // A column of numbers and missing values: the missing ones compare as 0;
    // a column without numbers compares them as empty text.
    let numbers = ordered
        .iter()
        .any(|(order, _)| matches!(order, Order::Number(_)));
    for (order, _) in &mut ordered {
        if matches!(order, Order::Missing) {
            *order = if numbers {
                Order::Number(0)
            } else {
                Order::Key(collation::key(""))
            };
        }
    }
    ordered.sort_by(|(a, _), (b, _)| {
        let order = a.cmp(b);
        if spec.sort.is_some_and(|sort| sort.descending) {
            order.reverse()
        } else {
            order
        }
    });
    let mut rows: Vec<Row> = ordered.into_iter().map(|(_, row)| row).collect();
    rows.sort_by_key(|row| !row.pinned);
    rows
}

fn service_order(s: &ServiceInfo, column: tables::ServiceSort) -> Order {
    use tables::ServiceSort as By;
    match column {
        // The first column: the row's title.
        By::DisplayName => Order::Key(collation::key(&s.display_name)),
        By::Name => Order::Key(collation::key(&s.name)),
        By::Account => Order::Key(collation::key(s.account.as_deref().unwrap_or_default())),
        By::State => Order::Key(collation::key(s.state)),
        By::StartType => {
            // A start type pending a restart sorts as what the row shows.
            let shown = s.pending_start_type.or(s.start_type).unwrap_or("");
            Order::Key(collation::key(shown))
        }
        By::Pid => Order::Number(u64::from(s.pid)),
    }
}

/// The language a list's rows are ordered in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Language {
    Shown(argus_core::i18n::Revision),
    /// Whatever the process's is.
    #[cfg(test)]
    Named(argus_core::i18n::Locale),
}

impl Language {
    pub(super) fn shown() -> Self {
        Self::Shown(argus_core::i18n::revision())
    }
    /// How the text for `key` compares.
    fn order<K: AsRef<str>>(self, texts: &[K]) -> Order {
        let text = |key: &K| match self {
            Self::Shown(_) => argus_core::i18n::text(key.as_ref()),
            #[cfg(test)]
            Self::Named(locale) => argus_core::i18n::text_in(locale, key.as_ref()),
        };
        let shown = texts.iter().map(text).collect::<Vec<_>>().join(" · ");
        Order::Key(match self {
            Self::Shown(_) => collation::key(&shown),
            #[cfg(test)]
            Self::Named(locale) => collation::key_for(locale.tag(), &shown),
        })
    }
}

fn startup_order(s: &StartupItem, column: tables::StartupSort, language: Language) -> Order {
    use tables::StartupSort as By;
    match column {
        // The first column: the row's title.
        By::Name => Order::Key(collation::key(&s.name)),
        By::Publisher => Order::Key(collation::key(s.publisher.as_deref().unwrap_or(""))),
        By::Enabled => Order::Bool(s.enabled),
        By::Location => language.order(startup_place::source_label(s.location).as_slice()),
        By::User => language.order(startup_place::user_label(s.location).as_slice()),
        By::Trigger => {
            let triggers = s.triggers.iter();
            let keys = triggers.map(|trigger| format!("startup.trigger.{trigger}"));
            language.order(&keys.collect::<Vec<_>>())
        }
    }
}

fn connection_order(c: &Connection, column: tables::ConnectionSort, owners: &Owners) -> Order {
    use tables::ConnectionSort as By;
    match column {
        By::Name => {
            // The first column: owners sort by executable name.
            let owner_name = (c.pid != 0)
                .then(|| owners.get(&c.pid))
                .flatten()
                .map_or("", |p| p.name.as_str());
            Order::Key(collation::key(owner_name))
        }
        By::Protocol => Order::Protocol(collation::key(c.protocol), c.ipv6),
        By::LocalAddress => Order::Key(collation::key(&c.local_address)),
        By::LocalPort => Order::Number(u64::from(c.local_port)),
        By::RemoteAddress => Order::Key(collation::key(c.remote_address.as_deref().unwrap_or(""))),
        By::RemotePort => c
            .remote_port
            .map_or(Order::Missing, |p| Order::Number(u64::from(p))),
        By::State => Order::Key(collation::key(c.state.unwrap_or(""))),
        By::Pid => Order::Number(u64::from(c.pid)),
    }
}

/// The rows of a service, startup or connection list, in the page's order with
/// pinned rows first, as the tables show them.
pub(super) fn list_rows(spec: &ListSpec, source: ListSource<'_>, owners: &Owners) -> Vec<Row> {
    use argus_view_logic::search_filter::{
        Clause, SearchScope, StructuredQuery, matches_bool, matches_enum, matches_protocol,
        number_starts_with,
    };
    let column = spec.sort.map(|sort| sort.key);

    match source {
        ListSource::Services(services) => {
            let query = StructuredQuery::parse(SearchScope::Services, &spec.query);
            let ordered: Vec<(Order, Row)> = services
                .iter()
                .filter(|s| {
                    spec.filters.iter().all(|(col, choice)| match *col {
                        "state" => s.state == choice,
                        "startType" => s.start_type == Some(choice.as_str()),
                        _ => false,
                    })
                })
                .filter_map(|s| {
                    let row_key = s.name.clone();
                    let mark_key = Some(row_key.to_lowercase());
                    let (note, pinned) = read_mark(&spec.marks, mark_key.as_ref());
                    if !query.is_empty() {
                        let found = query.matches(|clause, _| match clause {
                            Clause::Field { field, value } => match *field {
                                "pid" => number_starts_with(s.pid, value),
                                "name" => {
                                    model::contains_folded(&s.name, value)
                                        || model::contains_folded(&s.display_name, value)
                                }
                                "desc" => s
                                    .description
                                    .as_deref()
                                    .is_some_and(|d| model::contains_folded(d, value)),
                                "state" => {
                                    let loc = label(&format!("services.state.{}", s.state));
                                    matches_enum(s.state, Some(&loc), value)
                                }
                                "start" => {
                                    s.pending_start_type.or(s.start_type).is_some_and(|st| {
                                        let loc = label(&format!("services.startType.{st}"));
                                        matches_enum(st, Some(&loc), value)
                                    })
                                }
                                "path" => s
                                    .path
                                    .as_deref()
                                    .is_some_and(|p| model::contains_folded(p, value)),
                                "account" => s
                                    .account
                                    .as_deref()
                                    .is_some_and(|a| model::contains_folded(a, value)),
                                "note" => note
                                    .as_deref()
                                    .is_some_and(|n| model::contains_folded(n, value)),
                                _ => false,
                            },
                            Clause::Text(term) => {
                                (Clause::is_digits(term)
                                    && term.parse::<u32>().is_ok_and(|n| n == s.pid))
                                    || model::contains_folded(&s.name, term)
                                    || model::contains_folded(&s.display_name, term)
                                    || s.description
                                        .as_deref()
                                        .is_some_and(|d| model::contains_folded(d, term))
                                    || note
                                        .as_deref()
                                        .is_some_and(|n| model::contains_folded(n, term))
                            }
                        });
                        if !found {
                            return None;
                        }
                    }
                    let title = s.display_name.clone();
                    let order = match column {
                        Some(tables::SortColumn::Service(column)) => service_order(s, column),
                        _ => Order::Missing,
                    };
                    let mut row = Row::service(Arc::clone(s), row_key, title);
                    row.mark_key = mark_key;
                    row.note = note;
                    row.pinned = pinned;
                    Some((order, row))
                })
                .collect();
            finish_ordered(ordered, spec)
        }
        ListSource::Startup(items) => {
            let query = StructuredQuery::parse(SearchScope::Startup, &spec.query);
            let ordered: Vec<(Order, Row)> = items
                .iter()
                .filter(|s| {
                    spec.filters.iter().all(|(col, choice)| match *col {
                        "location" => startup_place::source(s.location) == choice,
                        "user" => startup_place::user(s.location) == choice,
                        "enabled" => {
                            (choice == "true" && s.enabled) || (choice == "false" && !s.enabled)
                        }
                        _ => false,
                    })
                })
                .filter_map(|s| {
                    let row_key = s.id.clone();
                    let mark_key = Some(row_key.clone());
                    let (note, pinned) = read_mark(&spec.marks, mark_key.as_ref());
                    if !query.is_empty() {
                        let found = query.matches(|clause, _| match clause {
                            Clause::Field { field, value } => match *field {
                                "name" => model::contains_folded(&s.name, value),
                                "entry" => model::contains_folded(&s.entry, value),
                                "publisher" => s
                                    .publisher
                                    .as_deref()
                                    .is_some_and(|p| model::contains_folded(p, value)),
                                "cmd" => model::contains_folded(&s.command, value),
                                "path" => s
                                    .path
                                    .as_deref()
                                    .is_some_and(|p| model::contains_folded(p, value)),
                                "location" => {
                                    let source = startup_place::source(s.location);
                                    let shown = startup_place::source_label(s.location).map(label);
                                    // The place with whom it is for, as the
                                    // delete dialog names it.
                                    let full = label(&format!("startup.location.{}", s.location));
                                    matches_enum(source, shown.as_deref(), value)
                                        || matches_enum(s.location, Some(&full), value)
                                }
                                "user" => {
                                    let user = startup_place::user(s.location);
                                    let shown = startup_place::user_label(s.location).map(label);
                                    matches_enum(user, shown.as_deref(), value)
                                }
                                "enabled" => {
                                    s.blocked != Some("unavailable")
                                        && matches_bool(s.enabled, value)
                                }
                                "trigger" => s.triggers.iter().any(|t| {
                                    let loc = label(&format!("startup.trigger.{t}"));
                                    matches_enum(t, Some(&loc), value)
                                }),
                                "note" => note
                                    .as_deref()
                                    .is_some_and(|n| model::contains_folded(n, value)),
                                _ => false,
                            },
                            Clause::Text(term) => {
                                model::contains_folded(&s.name, term)
                                    || model::contains_folded(&s.entry, term)
                                    || s.publisher
                                        .as_deref()
                                        .is_some_and(|p| model::contains_folded(p, term))
                                    || model::contains_folded(&s.command, term)
                                    || note
                                        .as_deref()
                                        .is_some_and(|n| model::contains_folded(n, term))
                            }
                        });
                        if !found {
                            return None;
                        }
                    }
                    let title = s.name.clone();
                    let order = match column {
                        Some(tables::SortColumn::Startup(column)) => {
                            startup_order(s, column, spec.language)
                        }
                        _ => Order::Missing,
                    };
                    let mut row = Row::startup(Arc::clone(s), row_key, title);
                    row.mark_key = mark_key;
                    row.note = note;
                    row.pinned = pinned;
                    Some((order, row))
                })
                .collect();
            finish_ordered(ordered, spec)
        }
        ListSource::Connections(connections) => {
            let query = StructuredQuery::parse(SearchScope::Network, &spec.query);
            // Listening sockets by owner and port: a connection on such a port is local.
            let listening: HashSet<(u32, u16)> = connections
                .iter()
                .filter(|c| c.state == Some("listen"))
                .map(|c| (c.pid, c.local_port))
                .collect();
            let exited = label("connections.exited");
            let owner_of = |c: &Connection| (c.pid != 0).then(|| owners.get(&c.pid)).flatten();
            // A process may bind one endpoint several times (browsers do so with
            // UDP 5353); each row needs a key of its own to be selected alone.
            let mut seen: HashMap<String, usize> = HashMap::new();
            let ordered: Vec<(Order, Row)> = connections
                .iter()
                .filter(|c| {
                    spec.visibility.as_ref().is_none_or(|rules| {
                        c.pid != 0 && owner_of(c).is_none_or(|p| !rules.hides(&p.name, p.windows))
                    })
                })
                .filter(|c| {
                    spec.filters.iter().all(|(col, choice)| match *col {
                        // "tcp6" is TCP over IPv6, "tcp" over IPv4.
                        "protocol" => {
                            let (protocol, ipv6) = choice
                                .strip_suffix('6')
                                .map_or((choice.as_str(), false), |protocol| (protocol, true));
                            c.protocol == protocol && c.ipv6 == ipv6
                        }
                        "state" => c.state == Some(choice.as_str()),
                        _ => false,
                    })
                })
                .filter_map(|c| {
                    let mut row_key = format!(
                        "{}|{}|{}|{}|{}|{}|{}",
                        c.protocol,
                        c.ipv6,
                        c.pid,
                        c.local_address,
                        c.local_port,
                        c.remote_address.as_deref().unwrap_or(""),
                        c.remote_port.map_or(String::new(), |p| p.to_string()),
                    );
                    let count = seen.entry(row_key.clone()).or_default();
                    *count += 1;
                    if *count > 1 {
                        row_key.push_str(&format!("|{count}"));
                    }
                    let process = owner_of(c);
                    let title = match process {
                        Some(p) if p.description.is_empty() => p.name.clone(),
                        Some(p) => p.description.clone(),
                        None if c.pid == 0 => label("connections.unowned"),
                        None => exited.clone(),
                    };
                    let mark_key = process.map(|process| {
                        let name = process.name.to_lowercase();
                        let local = c.remote_address.is_none()
                            || listening.contains(&(c.pid, c.local_port));
                        if local {
                            format!("{}|{name}|local|{}", c.protocol, c.local_port)
                        } else {
                            format!(
                                "{}|{name}|remote|{}|{}",
                                c.protocol,
                                c.remote_address.as_deref().unwrap_or(""),
                                c.remote_port.map_or(String::new(), |p| p.to_string()),
                            )
                        }
                    });
                    let (note, pinned) = read_mark(&spec.marks, mark_key.as_ref());
                    if !query.is_empty() {
                        let found = query.matches(|clause, _| match clause {
                            Clause::Field { field, value } => match *field {
                                "pid" => number_starts_with(c.pid, value),
                                "name" => {
                                    model::contains_folded(&title, value)
                                        || process.is_some_and(|p| {
                                            model::contains_folded(&p.name, value)
                                                || model::contains_folded(&p.description, value)
                                        })
                                }
                                "port" => {
                                    number_starts_with(u32::from(c.local_port), value)
                                        || c.remote_port.is_some_and(|p| {
                                            number_starts_with(u32::from(p), value)
                                        })
                                }
                                "lport" => number_starts_with(u32::from(c.local_port), value),
                                "rport" => c
                                    .remote_port
                                    .is_some_and(|p| number_starts_with(u32::from(p), value)),
                                "addr" => {
                                    model::contains_folded(&c.local_address, value)
                                        || c.remote_address
                                            .as_deref()
                                            .is_some_and(|a| model::contains_folded(a, value))
                                }
                                "local" => model::contains_folded(&c.local_address, value),
                                "remote" => c
                                    .remote_address
                                    .as_deref()
                                    .is_some_and(|a| model::contains_folded(a, value)),
                                "proto" => matches_protocol(c.protocol, c.ipv6, value),
                                "state" => c.state.is_some_and(|st| {
                                    let loc = label(&format!("connections.state.{st}"));
                                    matches_enum(st, Some(&loc), value)
                                }),
                                "note" => note
                                    .as_deref()
                                    .is_some_and(|n| model::contains_folded(n, value)),
                                _ => false,
                            },
                            Clause::Text(term) => match term.parse::<u64>() {
                                Ok(n) => {
                                    u64::from(c.local_port) == n
                                        || c.remote_port.is_some_and(|p| u64::from(p) == n)
                                        || u64::from(c.pid) == n
                                }
                                Err(_) => {
                                    let contains = |v: &str| model::contains_folded(v, term);
                                    contains(&title)
                                        || contains(&c.local_address)
                                        || c.remote_address.as_deref().is_some_and(contains)
                                        || process.is_some_and(|p| {
                                            contains(&p.name) || contains(&p.description)
                                        })
                                        || note.as_deref().is_some_and(contains)
                                }
                            },
                        });
                        if !found {
                            return None;
                        }
                    }
                    let order = match column {
                        Some(tables::SortColumn::Connection(column)) => {
                            connection_order(c, column, owners)
                        }
                        _ => Order::Missing,
                    };
                    let mut row = Row::connection(Arc::clone(c), row_key, title);
                    row.mark_key = mark_key;
                    row.note = note;
                    row.pinned = pinned;
                    Some((order, row))
                })
                .collect();
            let rows = finish_ordered(ordered, spec);
            if spec.grouped {
                return group_connections(rows, spec, owners);
            }
            rows
        }
    }
}

/// The key of a connection row's group heading.
pub(super) const APP_PREFIX: &str = "c:";

/// Unknown owners keep their fold state across interface languages.
fn app_key<'a>(row: &Row, owners: &'a Owners) -> &'a str {
    match row.connection_info().map(|c| c.pid) {
        Some(0) => "|unowned",
        Some(pid) => owners.get(&pid).map_or("|exited", |owner| &owner.app_key),
        None => "|exited",
    }
}

/// The connection rows gathered under their programs, in the place each
/// program's first row takes in the list's order. A program with more than
/// one connection gets a heading that folds them; it shows them only when
/// opened (`ListSpec::opened`), or while a search narrows the list.
fn group_connections(rows: Vec<Row>, spec: &ListSpec, owners: &Owners) -> Vec<Row> {
    let searching = !argus_view_logic::search_filter::is_blank(
        argus_view_logic::search_filter::SearchScope::Network,
        &spec.query,
    );
    let mut order = Vec::new();
    let mut groups: HashMap<&str, Vec<Row>> = HashMap::new();
    for row in rows {
        let app = app_key(&row, owners);
        groups
            .entry(app)
            .or_insert_with(|| {
                order.push(app);
                Vec::new()
            })
            .push(row);
    }
    let mut grouped = Vec::new();
    for app in order {
        let mut members = groups.remove(app).expect("group in insertion order");
        if members.len() == 1 {
            grouped.append(&mut members);
            continue;
        }
        let first = &members[0];
        // One process (most programs) also gives the heading its PID, so
        // that it can go to the process; several leave it empty.
        let first_pid = first.connection_info().map(|c| c.pid);
        let one = members
            .iter()
            .all(|row| row.connection_info().map(|c| c.pid) == first_pid);
        let first_owner = first_pid
            .filter(|&pid| pid != 0)
            .and_then(|pid| owners.get(&pid));
        let icon = first_owner.and_then(|owner| owner.icon);
        let icon_pid = first_pid.filter(|_| {
            one || first_owner.is_some_and(|first| {
                members.iter().all(|row| {
                    row.connection_info()
                        .and_then(|c| owners.get(&c.pid))
                        .is_some_and(|owner| first.source.matches(&owner.source))
                })
            })
        });
        let opened = searching || spec.opened.contains(app);
        let mut heading = Row::connection_group(
            one.then_some(first_pid).flatten(),
            icon_pid,
            icon,
            members.len(),
            app.to_owned(),
            format!("{APP_PREFIX}{app}"),
            first.title.clone(),
        );
        heading.expandable = true;
        heading.expanded = opened;
        grouped.push(heading);
        if opened {
            for mut row in members {
                row.depth = 1;
                grouped.push(row);
            }
        }
    }
    grouped
}

/// The connection list's inputs, to tell whether rows built from them are current.
#[derive(Clone, PartialEq)]
pub(super) struct ConnectionInputs {
    /// Which read of the list (`Desktop::connections_read`).
    pub read: u64,
    /// Which owners (`Desktop::owners_read`).
    pub owners: u64,
    pub spec: ListSpec,
}

/// Connection rows built for the network page, shown or not.
pub(super) struct ConnectionRows {
    pub inputs: ConnectionInputs,
    pub rows: Arc<Vec<Row>>,
}

impl Desktop {
    pub(in crate::frontend) fn set_services(&mut self, list: Vec<Arc<ServiceInfo>>) -> bool {
        if self.net_lists.services.as_ref().is_some_and(|existing| {
            existing.len() == list.len() && existing.iter().zip(&list).all(|(a, b)| a == b)
        }) {
            return false;
        }
        self.net_lists.services = Some(ServiceList::new(list));
        true
    }

    pub(in crate::frontend) fn set_startup(&mut self, list: Vec<Arc<StartupItem>>) -> bool {
        if self.net_lists.startup.as_ref().is_some_and(|existing| {
            existing.len() == list.len() && existing.iter().zip(&list).all(|(a, b)| a == b)
        }) {
            return false;
        }
        self.net_lists.startup = Some(Arc::new(list));
        true
    }

    /// Keeps a new read of the connection list; returns whether it changed.
    pub(in crate::frontend) fn set_connections(&mut self, list: Vec<Arc<Connection>>) -> bool {
        if self.net_lists.connections.as_ref().is_some_and(|existing| {
            existing.len() == list.len() && existing.iter().zip(&list).all(|(a, b)| a == b)
        }) {
            return false;
        }
        let mut listen = 0usize;
        let mut established = 0usize;
        let mut udp = 0usize;
        for conn in &list {
            match conn.state {
                Some("listen") => listen += 1,
                Some("established") => established += 1,
                _ => {}
            }
            if conn.protocol == "udp" {
                udp += 1;
            }
        }
        self.net_lists.connection_counts = (listen, established, udp);
        self.net_lists.connections = Some(Arc::new(list));
        self.net_lists.connections_read = self.net_lists.connections_read.wrapping_add(1);
        true
    }

    /// What a list page's rows are shown with.
    pub(in crate::frontend) fn list_spec(&self, page: Page) -> ListSpec {
        ListSpec {
            page,
            query: if page == self.nav.page {
                self.process.query.clone()
            } else {
                self.process.queries.get(&page).cloned().unwrap_or_default()
            },
            filters: super::tables::column_filters(page)
                .iter()
                .filter_map(|filter| {
                    let choice = self.table_chrome.filters.get(filter.preference)?;
                    (choice != "all").then(|| (filter.column, choice.clone()))
                })
                .collect(),
            sort: self.process.sorts.of(page),
            marks: self.marks_of(page),
            language: Language::shown(),
            visibility: self.visibility_rules(page),
            grouped: page == Page::Network
                && self.net_lists.connection_view == ConnectionView::Apps,
            opened: if page == Page::Network
                && self.net_lists.connection_view == ConnectionView::Apps
            {
                self.net_lists.connection_folds.clone()
            } else {
                HashSet::new()
            },
        }
    }
    /// The connections' owners in the current snapshot, read again only for
    /// a new sample or list, and replaced only when a connection's title,
    /// icon, mark or order could change: other processes come and go all the time.
    fn sync_owners(&mut self) {
        let at = (self.sequence, self.net_lists.connections_read);
        if self.net_lists.owners_sequence == Some(at) {
            return;
        }
        self.net_lists.owners_sequence = Some(at);
        let processes = self
            .snapshot
            .as_deref()
            .map(|s| s.processes.as_slice())
            .unwrap_or_default();
        let connections = self
            .net_lists
            .connections
            .as_deref()
            .map(Vec::as_slice)
            .unwrap_or_default();
        let owners = owners(processes, connections);
        if *self.net_lists.owners != owners {
            self.net_lists.owners = Arc::new(owners);
            self.net_lists.owners_read = self.net_lists.owners_read.wrapping_add(1);
        }
    }
    fn connection_inputs(&mut self) -> ConnectionInputs {
        self.sync_owners();
        ConnectionInputs {
            read: self.net_lists.connections_read,
            owners: self.net_lists.owners_read,
            spec: self.list_spec(Page::Network),
        }
    }
    /// The connections and owners for a build on the UI thread.
    pub(in crate::frontend) fn connection_source(
        &mut self,
    ) -> (Option<ConnectionList>, Arc<Owners>) {
        self.sync_owners();
        (
            self.net_lists.connections.clone(),
            self.net_lists.owners.clone(),
        )
    }
    /// Records rows the UI thread built for the network page, so that the
    /// page can show them again without building them.
    pub(in crate::frontend) fn keep_connection_rows(&mut self, rows: Arc<Vec<Row>>) {
        let inputs = self.connection_inputs();
        // A build still running started earlier: these rows are newer.
        self.net_lists.connection_build = self.net_lists.connection_build.wrapping_add(1);
        self.net_lists.connection_building = None;
        self.net_lists.connection_rows = Some(ConnectionRows { inputs, rows });
    }
    /// Shows the network page's last rows if they were built for what the page
    /// shows now (perhaps from an earlier read or sample, which a build off the
    /// UI thread then replaces). Returns whether it did.
    pub(in crate::frontend) fn show_kept_connections(&mut self, cx: &mut Context<Self>) -> bool {
        let spec = self.list_spec(Page::Network);
        let Some(rows) = self
            .net_lists
            .connection_rows
            .as_ref()
            .filter(|kept| kept.inputs.spec == spec)
            .map(|kept| kept.rows.clone())
        else {
            return false;
        };
        self.install_rows(rows, cx);
        self.refresh_connections(cx);
        true
    }
    /// Builds the connection rows off the UI thread when the list, its owners
    /// or how the page shows it changed since the rows last built, and installs
    /// them if the network page is shown; after its entrance if it is entering.
    pub(in crate::frontend) fn refresh_connections(&mut self, cx: &mut Context<Self>) {
        let Some(source) = self.net_lists.connections.clone() else {
            return;
        };
        let inputs = self.connection_inputs();
        let current = self
            .net_lists
            .connection_rows
            .as_ref()
            .is_some_and(|kept| kept.inputs == inputs);
        if current || self.net_lists.connection_building.as_ref() == Some(&inputs) {
            if current && self.nav.page == Page::Network {
                self.install_kept_connections(cx);
            }
            return;
        }
        self.net_lists.connection_build = self.net_lists.connection_build.wrapping_add(1);
        let build = self.net_lists.connection_build;
        self.net_lists.connection_building = Some(inputs.clone());
        let owners = self.net_lists.owners.clone();
        let spec = inputs.spec.clone();
        let task = cx.background_executor().spawn(async move {
            let started = Instant::now();
            let rows = list_rows(&spec, ListSource::Connections(&source), &owners);
            (rows, started.elapsed().as_micros() as u64)
        });
        cx.spawn(async move |this, cx| {
            let (rows, us) = task.await;
            let _ = this.update(cx, |this, cx| {
                if this.net_lists.connection_build != build {
                    return;
                }
                this.net_lists.connection_building = None;
                this.work.background_list_us += us;
                this.net_lists.connection_rows = Some(ConnectionRows {
                    inputs,
                    rows: Arc::new(rows),
                });
                if this.nav.page == Page::Network {
                    this.install_kept_connections(cx);
                }
            });
        })
        .detach();
    }
    /// Installs the kept connection rows on the shown network page, unless
    /// they are already shown. While the page enters it replays its first
    /// frame moved and faded: new rows would draw the whole table again in the
    /// middle of it, so they wait for its end.
    fn install_kept_connections(&mut self, cx: &mut Context<Self>) {
        let Some(rows) = self
            .net_lists
            .connection_rows
            .as_ref()
            .map(|kept| kept.rows.clone())
        else {
            return;
        };
        if Arc::ptr_eq(&rows, &self.process.rows) {
            return;
        }
        if self.list_page_entering(cx) {
            self.after_entrance(cx);
            return;
        }
        let started = Instant::now();
        self.install_rows(rows, cx);
        super::trace_work(
            "rows",
            Some(&format!("network {} installed", self.process.rows.len())),
            started,
        );
        // The page's summary counts the list the rows came from.
        cx.notify();
    }
    /// Whether a service, startup or connection list is entering. It replays
    /// its first frame at the animated offset; drawing it again (new rows, or a sample,
    /// which changes nothing there but the status bar) would stall the entrance
    /// for as long as the whole table takes to draw.
    pub(in crate::frontend) fn list_page_entering(&self, cx: &App) -> bool {
        matches!(
            self.nav.page,
            Page::Services | Page::Startup | Page::Network
        ) && (self.nav.page_enter_pending || self.page_entering(cx))
    }
    /// Draws the desktop again (and installs the connection rows built
    /// meanwhile) once the page's entrance is over.
    pub(in crate::frontend) fn after_entrance(&mut self, cx: &mut Context<Self>) {
        if self.nav.entrance_queued {
            return;
        }
        self.nav.entrance_queued = true;
        // Before its first frame the entrance has not started.
        let remaining = if self.nav.page_enter_pending {
            widgets::PAGE_ENTER
        } else {
            widgets::PAGE_ENTER.saturating_sub(self.nav.page_switched.elapsed())
        };
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(remaining).await;
            let _ = this.update(cx, |this, cx| {
                this.nav.entrance_queued = false;
                // The entrance restarts with its first frames (`hold_entrance`):
                // the history page, which waits for it too, may still be sliding.
                if this.list_page_entering(cx)
                    || (this.nav.page == Page::History && this.page_entering(cx))
                {
                    // Another page change: wait for its entrance instead.
                    this.after_entrance(cx);
                    return;
                }
                if this.nav.page == Page::Network {
                    this.install_kept_connections(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    // Not the glob: the frontend's imports bring GPUI's own `test` attribute.
    use super::tables::{ServiceSort, Sort, SortColumn, StartupSort};
    use super::{Language, ListSource, ListSpec, Page, Row, collation, list_rows, owners};
    use argus_core::ProcessRow;
    use argus_core::connections::Connection;
    use argus_core::services::ServiceInfo;
    use argus_core::startup::StartupItem;
    use argus_view_logic::model::RowKind;
    use serde_json::{Value, json};
    use std::sync::Arc;

    /// The connection list ordered by its column of that key.
    fn spec(sort: &str, descending: bool, query: &str, marks: Value) -> ListSpec {
        let key = SortColumn::of(Page::Network, sort).unwrap();
        ListSpec {
            page: Page::Network,
            query: query.into(),
            filters: Vec::new(),
            sort: Some(Sort { key, descending }),
            marks,
            language: Language::shown(),
            visibility: None,
            grouped: false,
            opened: Default::default(),
        }
    }
    fn conns_from(list: Vec<Value>) -> Vec<Arc<Connection>> {
        list.into_iter()
            .map(|v| Arc::new(serde_json::from_value(v).unwrap()))
            .collect()
    }
    fn procs_from(list: Vec<Value>) -> Vec<ProcessRow> {
        list.into_iter()
            .map(|v| serde_json::from_value(v).unwrap())
            .collect()
    }
    fn connections() -> Vec<Arc<Connection>> {
        conns_from(vec![
            json!({"protocol":"tcp","ipv6":false,"localAddress":"0.0.0.0","localPort":8080,"remoteAddress":null,"remotePort":null,"state":"listen","pid":10}),
            json!({"protocol":"tcp","ipv6":false,"localAddress":"10.0.0.2","localPort":50000,"remoteAddress":"1.1.1.1","remotePort":443,"state":"established","pid":20}),
            json!({"protocol":"udp","ipv6":false,"localAddress":"0.0.0.0","localPort":80,"remoteAddress":null,"remotePort":null,"state":null,"pid":10}),
            json!({"protocol":"tcp","ipv6":false,"localAddress":"10.0.0.2","localPort":8080,"remoteAddress":"10.0.0.3","remotePort":51000,"state":"established","pid":10}),
        ])
    }
    fn processes() -> Vec<ProcessRow> {
        procs_from(vec![
            json!({"pid":10,"name":"server.exe","description":"","icon":1}),
            json!({"pid":20,"name":"browser.exe","description":"Browser","icon":2}),
            json!({"pid":30,"name":"idle.exe","description":"","icon":3}),
        ])
    }
    fn ports(rows: &[Row]) -> Vec<(u16, Option<u16>)> {
        rows.iter()
            .map(|row| {
                let c = row.connection_info().unwrap();
                (c.local_port, c.remote_port)
            })
            .collect()
    }

    #[test]
    fn a_start_type_pending_a_restart_sorts_as_shown() {
        let source: Vec<Arc<ServiceInfo>> = [
            ("a", "auto", None),
            ("b", "manual", None),
            ("c", "auto", Some("manual")),
            ("d", "disabled", None),
        ]
        .into_iter()
        .map(|(name, start, pending)| {
            Arc::new(
                serde_json::from_value(
                    json!({"name":name,"displayName":name,"startType":start,"pendingStartType":pending}),
                )
                .unwrap(),
            )
        })
        .collect();
        let spec = ListSpec {
            page: Page::Services,
            sort: Some(Sort {
                key: SortColumn::Service(ServiceSort::StartType),
                descending: false,
            }),
            ..spec("localPort", false, "", json!({}))
        };
        let names = list_rows(&spec, ListSource::Services(&source), &Default::default())
            .iter()
            .map(|row| row.key.clone())
            .collect::<Vec<_>>();
        // "c" is still automatic in the SCM but shows as manual after restart.
        let position = |name: &str| names.iter().position(|n| n == name).unwrap();
        assert!(position("c").abs_diff(position("b")) == 1);
        assert!(position("a") < position("d"));
    }

    #[test]
    fn owners_cover_only_processes_with_connections() {
        let owners = owners(&processes(), &connections());
        assert_eq!(owners.len(), 2);
        assert!(!owners.contains_key(&30));
    }

    #[test]
    fn visibility_filters_system_and_unowned_connections_without_hiding_unknown_owners() {
        let source = conns_from(
            [0, 10, 20, 30, 40]
                .into_iter()
                .map(|pid| json!({"protocol":"tcp","pid":pid,"localPort":pid+1000,"state":if pid==0{"timeWait"}else{"established"}}))
                .collect(),
        );
        let processes = procs_from(vec![
            json!({"pid":10,"name":"svchost.exe","windowsProcess":true}),
            json!({"pid":20,"name":"cmd.exe","windowsProcess":true}),
            json!({"pid":30,"name":"msedge.exe","windowsProcess":false}),
        ]);
        let owners = owners(&processes, &source);
        let mut spec = spec("pid", false, "", Value::Null);
        assert_eq!(
            list_rows(&spec, ListSource::Connections(&source), &owners).len(),
            5
        );
        spec.visibility = Some(crate::frontend::visibility::Rules::default());
        let rows = list_rows(&spec, ListSource::Connections(&source), &owners);
        assert_eq!(
            rows.iter()
                .map(|r| r.connection_info().unwrap().pid)
                .collect::<Vec<_>>(),
            [20, 30, 40]
        );
        spec.query = "0".into();
        assert!(list_rows(&spec, ListSource::Connections(&source), &owners).is_empty());
        spec.visibility = None;
        assert_eq!(
            list_rows(&spec, ListSource::Connections(&source), &owners).len(),
            1
        );
    }

    #[test]
    fn connections_take_titles_icons_and_marks_from_their_owners() {
        let source = connections();
        let owners = owners(&processes(), &source);
        let rows = list_rows(
            &spec("localPort", false, "", json!({})),
            ListSource::Connections(&source),
            &owners,
        );
        let browser = rows
            .iter()
            .find(|row| row.connection_info().unwrap().pid == 20)
            .unwrap();
        assert_eq!(browser.title, "Browser");
        assert_eq!(owners.get(&20).and_then(|o| o.icon), Some(2));
        assert_eq!(
            browser.mark_key.as_deref(),
            Some("tcp|browser.exe|remote|1.1.1.1|443")
        );
        // A connection to a port its owner listens on is local.
        let served = rows
            .iter()
            .find(|row| row.connection_info().unwrap().remote_port == Some(51000))
            .unwrap();
        assert_eq!(served.title, "server.exe");
        assert_eq!(
            served.mark_key.as_deref(),
            Some("tcp|server.exe|local|8080")
        );
    }

    #[test]
    fn missing_ports_sort_as_zero_and_equal_rows_keep_their_order() {
        let source = connections();
        let owners = owners(&processes(), &source);
        let rows = list_rows(
            &spec("remotePort", false, "", json!({})),
            ListSource::Connections(&source),
            &owners,
        );
        assert_eq!(
            ports(&rows),
            vec![
                (8080, None),
                (80, None),
                (50000, Some(443)),
                (8080, Some(51000))
            ]
        );
        let rows = list_rows(
            &spec("localPort", true, "", json!({})),
            ListSource::Connections(&source),
            &owners,
        );
        assert_eq!(
            ports(&rows),
            vec![
                (50000, Some(443)),
                (8080, None),
                (8080, Some(51000)),
                (80, None)
            ]
        );
    }

    #[test]
    fn a_number_finds_ports_and_pids_exactly_and_pinned_rows_lead() {
        let source = connections();
        let owners = owners(&processes(), &source);
        let rows = list_rows(
            &spec("localPort", false, "80", json!({})),
            ListSource::Connections(&source),
            &owners,
        );
        assert_eq!(ports(&rows), vec![(80, None)]);
        let rows = list_rows(
            &spec("localPort", false, "20", json!({})),
            ListSource::Connections(&source),
            &owners,
        );
        assert_eq!(ports(&rows), vec![(50000, Some(443))]);
        let marks = json!({"tcp|browser.exe|remote|1.1.1.1|443":{"pinned":true,"note":"vpn"}});
        let rows = list_rows(
            &spec("localPort", false, "", marks.clone()),
            ListSource::Connections(&source),
            &owners,
        );
        assert_eq!(rows[0].connection_info().unwrap().pid, 20);
        assert!(rows[0].pinned);
        // Notes are searched too.
        let rows = list_rows(
            &spec("localPort", false, "vpn", marks),
            ListSource::Connections(&source),
            &owners,
        );
        assert_eq!(ports(&rows), vec![(50000, Some(443))]);
    }
    #[test]
    fn grouped_connections_fold_under_their_programs() {
        let source = connections();
        let owners = owners(&processes(), &source);
        let mut spec = spec("localPort", false, "", json!({}));
        spec.grouped = true;
        let shape = |rows: &[Row]| {
            rows.iter()
                .map(|row| (row.key.clone(), row.depth, row.entry_count(), row.expanded))
                .collect::<Vec<_>>()
        };
        // Folded: one heading for the server's three, the browser's one as it is.
        let rows = list_rows(&spec, ListSource::Connections(&source), &owners);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].key, "c:server.exe");
        assert_eq!((rows[0].depth, rows[0].entry_count()), (0, Some(3)));
        assert!(rows[0].expandable && !rows[0].expanded);
        assert_eq!(rows[0].title, "server.exe");
        match &rows[0].kind {
            RowKind::ConnectionGroup { pid, icon, .. } => {
                assert_eq!(*pid, Some(10));
                assert_eq!(*icon, Some(1));
            }
            _ => panic!("expected ConnectionGroup"),
        }
        assert_eq!(rows[1].connection_info().unwrap().pid, 20);
        assert!(!rows[1].expandable);
        // Opened: its connections follow it, one step in, in the list's order.
        spec.opened.insert("server.exe".into());
        let rows = list_rows(&spec, ListSource::Connections(&source), &owners);
        assert_eq!(rows.len(), 5);
        assert!(rows[0].expanded);
        assert_eq!(
            ports(&rows[1..4]),
            [(80, None), (8080, None), (8080, Some(51000))]
        );
        assert!(rows[1..4].iter().all(|row| row.depth == 1));
        assert_eq!(
            (rows[4].connection_info().unwrap().pid, rows[4].depth),
            (20, 0)
        );
        // A search opens every group with a match, folded or not.
        spec.opened.clear();
        spec.query = "8080".into();
        let rows = list_rows(&spec, ListSource::Connections(&source), &owners);
        assert_eq!(
            shape(&rows)[0],
            ("c:server.exe".to_owned(), 0, Some(2), true)
        );
        assert_eq!(ports(&rows[1..]), [(8080, None), (8080, Some(51000))]);
    }

    #[test]
    fn connections_separate_paths_and_group_names_without_a_path() {
        let source = conns_from(
            (1..=5)
                .map(|pid| json!({"pid":pid,"localPort":pid}))
                .collect::<Vec<_>>(),
        );
        let processes = procs_from(vec![
            json!({"pid":1,"name":"App.exe","path":r"C:\Apps\App.exe"}),
            json!({"pid":2,"name":"app.exe","path":r"\\?\C:\APPS\app.exe"}),
            json!({"pid":3,"name":"app.exe","path":r"D:\Apps\app.exe"}),
            json!({"pid":4,"name":"APP.exe"}),
            json!({"pid":5,"name":"app.exe","path":""}),
        ]);
        let mut spec = spec("localPort", false, "", Value::Null);
        spec.grouped = true;
        let owners = owners(&processes, &source);
        let rows = list_rows(&spec, ListSource::Connections(&source), &owners);
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].key, r"c:c:\apps\app.exe");
        assert_eq!(rows[0].entry_count(), Some(2));
        assert_eq!(rows[1].connection_info().unwrap().pid, 3);
        assert!(!rows[1].expandable);
        assert_eq!(rows[2].key, "c:app.exe");
        assert_eq!(rows[2].entry_count(), Some(2));
    }

    #[test]
    fn a_program_with_several_processes_is_one_group_without_a_pid() {
        let source = conns_from(vec![
            json!({"protocol":"tcp","localPort":1,"pid":10,"state":"established"}),
            json!({"protocol":"tcp","localPort":2,"pid":11,"state":"established"}),
            json!({"protocol":"tcp","localPort":3,"pid":99,"state":"established"}),
            json!({"protocol":"tcp","localPort":4,"pid":98,"state":"established"}),
        ]);
        let processes = procs_from(vec![
            json!({"pid":10,"name":"Chrome.exe","description":"Google Chrome"}),
            json!({"pid":11,"name":"chrome.exe","description":"Google Chrome"}),
        ]);
        let owners = owners(&processes, &source);
        let mut spec = spec("localPort", false, "", json!({}));
        spec.grouped = true;
        let rows = list_rows(&spec, ListSource::Connections(&source), &owners);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].key, "c:chrome.exe");
        assert_eq!(rows[0].entry_count(), Some(2));
        match &rows[0].kind {
            RowKind::ConnectionGroup { pid, .. } => assert!(pid.is_none()),
            _ => panic!("expected ConnectionGroup"),
        }
        // Connections whose processes exited gather under that title.
        assert_eq!(rows[1].entry_count(), Some(2));
        assert!(rows[1].key.starts_with("c:|"));
    }

    #[test]
    fn sockets_on_one_endpoint_have_their_own_row_keys() {
        let socket = json!({"protocol":"udp","ipv6":false,"localAddress":"0.0.0.0","localPort":5353,"pid":10});
        let source = conns_from(vec![
            socket.clone(),
            json!({"protocol":"udp","ipv6":false,"localAddress":"0.0.0.0","localPort":6000,"pid":10}),
            socket.clone(),
            socket,
        ]);
        let owners = owners(&processes(), &source);
        for descending in [false, true] {
            let rows = list_rows(
                &spec("localPort", descending, "", json!({})),
                ListSource::Connections(&source),
                &owners,
            );
            let endpoint = "udp|false|10|0.0.0.0|5353||";
            let keys: Vec<&str> = rows
                .iter()
                .filter(|row| row.connection_info().unwrap().local_port == 5353)
                .map(|row| row.key.as_str())
                .collect();
            assert_eq!(
                keys,
                [
                    endpoint.to_owned(),
                    format!("{endpoint}|2"),
                    format!("{endpoint}|3"),
                ]
            );
        }
    }

    #[test]
    fn protocol_and_state_filters_narrow_together() {
        let mut source = connections();
        source.extend(conns_from(vec![
            json!({"protocol":"tcp","ipv6":true,"localAddress":"::","localPort":8080,"remoteAddress":null,"remotePort":null,"state":"listen","pid":10}),
            json!({"protocol":"udp","ipv6":true,"localAddress":"::","localPort":5353,"remoteAddress":null,"remotePort":null,"state":null,"pid":10}),
        ]));
        let owners = owners(&processes(), &source);
        let shown = |filters: &[(&'static str, &str)]| {
            let mut spec = spec("localPort", false, "", json!({}));
            spec.filters = filters.iter().map(|(c, v)| (*c, (*v).to_owned())).collect();
            list_rows(&spec, ListSource::Connections(&source), &owners)
                .iter()
                .map(|row| {
                    let c = row.connection_info().unwrap();
                    (c.local_port, c.ipv6)
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(shown(&[("protocol", "udp")]), [(80, false)]);
        assert_eq!(shown(&[("protocol", "udp6")]), [(5353, true)]);
        assert_eq!(shown(&[("protocol", "tcp6")]), [(8080, true)]);
        assert_eq!(shown(&[("protocol", "tcp")]).len(), 3);
        assert_eq!(
            shown(&[("protocol", "tcp"), ("state", "listen")]),
            [(8080, false)]
        );
        assert!(shown(&[("protocol", "udp"), ("state", "listen")]).is_empty());
    }

    #[test]
    fn startup_filters_narrow_by_place_and_by_user() {
        let source: Vec<Arc<StartupItem>> = [
            json!({"id":"hkcuRun|OneDrive","name":"OneDrive","location":"hkcuRun"}),
            json!({"id":"hklmRun|Driver","name":"Driver","location":"hklmRun"}),
            json!({"id":"hklmRun32|Updater","name":"Updater","location":"hklmRun32"}),
            json!({"id":"userFolder|Note.lnk","name":"Note","location":"userFolder"}),
            json!({"id":"commonFolder|Kiosk.lnk","name":"Kiosk","location":"commonFolder"}),
            json!({"id":"package|Contoso!Start","name":"Contoso","location":"package"}),
            json!({"id":"userTask|\\Sync","name":"Sync","location":"userTask"}),
            json!({"id":"commonTask|\\AllLogon","name":"AllLogon","location":"commonTask"}),
            json!({"id":"systemTask|\\Agent","name":"Agent","location":"systemTask"}),
            json!({"id":"otherTask|\\Guest","name":"Guest","location":"otherTask"}),
        ]
        .into_iter()
        .map(|v| Arc::new(serde_json::from_value(v).unwrap()))
        .collect();
        let shown = |filters: &[(&'static str, &str)]| {
            let mut list_spec = spec("name", false, "", json!({}));
            list_spec.page = Page::Startup;
            list_spec.sort = Some(Sort {
                key: SortColumn::Startup(StartupSort::Name),
                descending: false,
            });
            list_spec.filters = filters.iter().map(|(c, v)| (*c, (*v).to_owned())).collect();
            list_rows(
                &list_spec,
                ListSource::Startup(&source),
                &std::collections::HashMap::new(),
            )
            .into_iter()
            .map(|row| row.title)
            .collect::<Vec<_>>()
        };
        let place = |choice| shown(&[("location", choice)]);
        assert_eq!(place("registry"), ["Driver", "OneDrive", "Updater"]);
        assert_eq!(place("folder"), ["Kiosk", "Note"]);
        assert_eq!(place("package"), ["Contoso"]);
        assert_eq!(place("task"), ["Agent", "AllLogon", "Guest", "Sync"]);
        let user = |choice| shown(&[("user", choice)]);
        assert_eq!(user("current"), ["Contoso", "Note", "OneDrive", "Sync"]);
        assert_eq!(user("everyone"), ["AllLogon", "Driver", "Kiosk", "Updater"]);
        assert_eq!(user("system"), ["Agent"]);
        assert_eq!(user("other"), ["Guest"]);
        assert_eq!(
            shown(&[("location", "task"), ("user", "current")]),
            ["Sync"]
        );
        assert!(shown(&[("location", "package"), ("user", "system")]).is_empty());
    }

    #[test]
    fn every_choice_of_the_startup_filters_names_a_value_of_its_column() {
        use argus_view_logic::startup_place;
        let locations = [
            "hkcuRun",
            "hklmRun",
            "hklmRun32",
            "userFolder",
            "commonFolder",
            "package",
            "userTask",
            "commonTask",
            "systemTask",
            "otherTask",
        ];
        for filter in super::tables::column_filters(Page::Startup) {
            let value: fn(&str) -> &'static str = match filter.column {
                "location" => startup_place::source,
                "user" => startup_place::user,
                other => panic!("no values known for {other}"),
            };
            // "all" leaves the list whole, so no entry may have it as a value.
            assert!(locations.iter().all(|location| value(location) != "all"));
            for (choice, _) in &filter.choices[1..] {
                assert!(locations.iter().any(|location| value(location) == *choice));
            }
            for location in locations {
                assert!(filter.offers(value(location)), "{location}");
            }
        }
    }

    #[test]
    fn startup_place_and_user_sort_as_shown_in_the_list_locale() {
        use argus_core::i18n::Locale;
        use argus_view_logic::startup_place;
        crate::catalog::register();
        let mut list_spec = spec("name", false, "", json!({}));
        list_spec.page = Page::Startup;
        let locations = [
            "hkcuRun",
            "hklmRun",
            "hklmRun32",
            "userFolder",
            "commonFolder",
            "package",
            "userTask",
            "commonTask",
            "systemTask",
            "otherTask",
        ];
        let source: Vec<Arc<StartupItem>> = locations
            .iter()
            .map(|location| {
                let value = json!({"id": format!("{location}|Contoso"), "name": "Contoso",
                                   "location": location});
                Arc::new(serde_json::from_value(value).unwrap())
            })
            .collect();
        type Shown = fn(&str) -> Option<&'static str>;
        let columns: [(StartupSort, Shown); 2] = [
            (StartupSort::Location, startup_place::source_label),
            (StartupSort::User, startup_place::user_label),
        ];
        for (column, text) in columns {
            list_spec.sort = Some(Sort {
                key: SortColumn::Startup(column),
                descending: false,
            });
            let mut orders = Vec::new();
            for locale in Locale::ALL {
                list_spec.language = Language::Named(locale);
                let rows = list_rows(
                    &list_spec,
                    ListSource::Startup(&source),
                    &Default::default(),
                );
                let keys: Vec<_> = rows.iter().map(|row| row.key.to_string()).collect();
                // As the column shows it in the list's language, whatever the
                // process's; entries that show the same keep the source's order.
                let mut expected = locations.map(|location| {
                    let shown = argus_core::i18n::text_in(locale, text(location).unwrap());
                    (
                        collation::key_for(locale.tag(), &shown),
                        format!("{location}|Contoso"),
                    )
                });
                expected.sort_by(|(a, _), (b, _)| a.cmp(b));
                assert_eq!(keys, expected.map(|(_, key)| key), "{column:?} {locale:?}");
                orders.push(keys);
            }
            // Not the internal names' order everywhere.
            assert!(orders.iter().any(|keys| {
                !keys.is_sorted_by(|a, b| a.split('|').next() <= b.split('|').next())
            }));
        }
    }

    #[test]
    fn startup_trigger_sort_follows_the_shown_trigger_text() {
        use argus_core::i18n::Locale;
        crate::catalog::register();
        let mut list_spec = spec("name", false, "", json!({}));
        list_spec.page = Page::Startup;
        list_spec.sort = Some(Sort {
            key: SortColumn::Startup(StartupSort::Trigger),
            descending: false,
        });
        let source: Vec<Arc<StartupItem>> = [
            json!({"id": "userTask|\\Time", "name": "Time", "location": "userTask", "triggers": ["time"]}),
            json!({"id": "userTask|\\Logon", "name": "Logon", "location": "userTask", "triggers": ["logon"]}),
            json!({"id": "hkcuRun|None", "name": "None", "location": "hkcuRun"}),
        ]
        .into_iter()
        .map(|value| Arc::new(serde_json::from_value(value).unwrap()))
        .collect();
        for locale in Locale::ALL {
            list_spec.language = Language::Named(locale);
            let rows = list_rows(
                &list_spec,
                ListSource::Startup(&source),
                &Default::default(),
            );
            let keys: Vec<_> = rows.iter().map(|row| row.key.to_string()).collect();
            let logon = argus_core::i18n::text_in(locale, "startup.trigger.logon");
            let time = argus_core::i18n::text_in(locale, "startup.trigger.time");
            let mut expected = vec![
                (
                    collation::key_for(locale.tag(), ""),
                    "hkcuRun|None".to_owned(),
                ),
                (
                    collation::key_for(locale.tag(), &logon),
                    "userTask|\\Logon".to_owned(),
                ),
                (
                    collation::key_for(locale.tag(), &time),
                    "userTask|\\Time".to_owned(),
                ),
            ];
            expected.sort_by(|(a, _), (b, _)| a.cmp(b));
            assert_eq!(
                keys,
                expected.into_iter().map(|(_, key)| key).collect::<Vec<_>>(),
                "{locale:?}"
            );
        }
    }

    #[test]
    fn structured_search_filters_connections_services_and_startup() {
        use super::{Owner, Owners};
        crate::catalog::register();
        // Connections: `pid:` prefix, `lport:`/`rport:`/`port:`, `proto:`, `state:`, AND/OR, and IP:port fallback.
        let connections: Vec<Arc<Connection>> = [
            json!({"protocol": "tcp", "ipv6": false, "localAddress": "127.0.0.1", "localPort": 8080, "remoteAddress": null, "remotePort": null, "state": "listen", "pid": 10068}),
            json!({"protocol": "tcp", "ipv6": true, "localAddress": "::1", "localPort": 443, "remoteAddress": "2001:db8::1", "remotePort": 50000, "state": "established", "pid": 10069}),
            json!({"protocol": "udp", "ipv6": false, "localAddress": "0.0.0.0", "localPort": 5353, "remoteAddress": null, "remotePort": null, "state": null, "pid": 2048}),
        ]
        .into_iter()
        .map(|value| Arc::new(serde_json::from_value(value).unwrap()))
        .collect();
        let mut owners = Owners::default();
        owners.insert(
            10068,
            Owner {
                name: "node.exe".into(),
                description: "Node.js".into(),
                app_key: "node.exe".into(),
                icon: None,
                source: Default::default(),
                windows: false,
            },
        );
        owners.insert(
            10069,
            Owner {
                name: "chrome.exe".into(),
                description: "Chrome".into(),
                app_key: "chrome.exe".into(),
                icon: None,
                source: Default::default(),
                windows: false,
            },
        );
        let conn_pids = |query: &str| -> Vec<u32> {
            let mut s = spec("pid", false, query, json!({}));
            s.page = Page::Network;
            s.grouped = false;
            list_rows(&s, ListSource::Connections(&connections), &owners)
                .into_iter()
                .filter_map(|r| r.connection_info().map(|c| c.pid))
                .collect()
        };
        assert_eq!(conn_pids("pid:10068"), [10068]);
        assert!(conn_pids("80").is_empty());
        assert_eq!(conn_pids("port:80"), [10068]);
        assert_eq!(conn_pids("pid:100"), [10068, 10069]);
        assert_eq!(conn_pids("proto:tcp6"), [10069]);
        assert_eq!(conn_pids("proto:tcp state:listen"), [10068]);
        assert_eq!(conn_pids("proto:udp | lport:443"), [2048, 10069]);
        assert_eq!(conn_pids("rport:5000"), [10069]);
        assert_eq!(conn_pids("::1"), [10069]);
        assert_eq!(conn_pids("pid:"), [2048, 10068, 10069]);

        // Services: `pid:`, `state:`, `start:` (including pending_start_type), `account:`, AND/OR.
        let services: Vec<Arc<ServiceInfo>> = [
            json!({"name": "Dnscache", "displayName": "DNS Client", "state": "running", "startType": "auto", "pid": 1200, "account": "NT AUTHORITY\\NetworkService"}),
            json!({"name": "Spooler", "displayName": "Print Spooler", "state": "stopped", "startType": "auto", "pendingStartType": "manual", "pid": 0, "account": "LocalSystem"}),
        ]
        .into_iter()
        .map(|value| Arc::new(serde_json::from_value(value).unwrap()))
        .collect();
        let svc_names = |query: &str| -> Vec<String> {
            let mut s = spec("name", false, query, json!({}));
            s.page = Page::Services;
            list_rows(&s, ListSource::Services(&services), &owners)
                .into_iter()
                .map(|r| r.key)
                .collect()
        };
        assert_eq!(svc_names("pid:12"), ["Dnscache"]);
        assert_eq!(svc_names("state:stopped start:manual"), ["Spooler"]);
        assert_eq!(svc_names("start:auto"), ["Dnscache"]);
        assert_eq!(svc_names("account:networkservice"), ["Dnscache"]);
        assert_eq!(
            svc_names("pid:1200 | name:spooler"),
            ["Dnscache", "Spooler"]
        );

        // Startup: `location:`, `user:`, `enabled:`, `trigger:`, `publisher:`.
        let startup: Vec<Arc<StartupItem>> = [
            json!({"id": "hkcuRun|One", "name": "One", "entry": "OneEntry", "command": "one.exe", "location": "hkcuRun", "enabled": true, "publisher": "Contoso"}),
            json!({"id": "userTask|\\Two", "name": "Two", "entry": "TwoTask", "command": "two.exe", "location": "userTask", "enabled": false, "triggers": ["logon"]}),
            json!({"id": "package|Three", "name": "Three", "location": "package", "enabled": false, "blocked": "unavailable"}),
            json!({"id": "systemTask|\\Four", "name": "Four", "location": "systemTask", "enabled": true, "triggers": ["boot"]}),
        ]
        .into_iter()
        .map(|value| Arc::new(serde_json::from_value(value).unwrap()))
        .collect();
        let st_names = |query: &str| -> Vec<String> {
            let mut s = spec("name", false, query, json!({}));
            s.page = Page::Startup;
            list_rows(&s, ListSource::Startup(&startup), &owners)
                .into_iter()
                .map(|r| r.title)
                .collect()
        };
        assert_eq!(st_names("location:registry enabled:true"), ["One"]);
        assert_eq!(st_names("enabled:false"), ["Two"]);
        assert_eq!(st_names("location:package"), ["Three"]);
        assert_eq!(st_names("user:current"), ["One", "Two", "Three"]);
        assert_eq!(st_names("location:task user:system"), ["Four"]);
        assert!(st_names("user:everyone").is_empty());
        assert_eq!(st_names("trigger:logon enabled:false"), ["Two"]);
        assert_eq!(
            st_names("publisher:contoso | entry:twotask"),
            ["One", "Two"]
        );
    }
}
