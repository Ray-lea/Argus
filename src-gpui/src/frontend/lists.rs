//! Rows of the service, startup, connection and event lists.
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
use argus_core::eventlog::{EventLevel, EventLog, EventRecord};
use argus_core::i18n::Locale;
use argus_core::services::ServiceInfo;
use argus_core::startup::StartupItem;
use argus_view_logic::events::EventFilter;
use std::cmp::Ordering;

/// What a connection row shows of the process that owns it.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Owner {
    app_key: String,
    pub name: String,
    pub description: String,
    pub icon: Option<u32>,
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
                    windows: p.windows_process,
                },
            )
        })
        .collect()
}

/// The event logs as one read gave them.
#[derive(Clone, Default)]
pub(in crate::frontend) struct EventRead {
    /// Both logs' records, the newest first.
    pub records: Arc<Vec<Arc<EventRecord>>>,
    /// The logs the read took only their newest records of.
    pub truncated: Vec<EventLog>,
    /// The logs the read could not open.
    pub unreadable: Vec<EventLog>,
    /// How far back the read went.
    pub span: EventSpan,
    /// Whole-read totals for the footer, independent of the displayed rows.
    pub errors: usize,
    pub warnings: usize,
    /// Matches before the level choice, so each shortcut predicts its result.
    pub levels: [usize; EventLevel::ALL.len()],
}

pub(super) enum ListSource<'a> {
    Services(&'a [Arc<ServiceInfo>]),
    Startup(&'a [Arc<StartupItem>]),
    Connections(&'a [Arc<Connection>]),
    Events(&'a mut EventRead),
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
    pub locale: Locale,
    pub visibility: Option<visibility::Rules>,
    /// Connections gather under their programs (`group_connections`), with
    /// the programs whose connections show, by `app_key`.
    pub grouped: bool,
    pub opened: HashSet<String>,
    /// The event list shows only crashes and stop errors
    /// (`EventRecord::is_crash`).
    pub crashes: bool,
    pub errors_and_warnings: bool,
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
        By::State => Order::Key(collation::key(s.state)),
        By::StartType => {
            // A start type pending a restart sorts as what the row shows.
            let shown = s.pending_start_type.or(s.start_type).unwrap_or("");
            Order::Key(collation::key(shown))
        }
        By::Pid => Order::Number(u64::from(s.pid)),
    }
}

fn startup_order(
    s: &StartupItem,
    column: tables::StartupSort,
    locale: argus_core::i18n::Locale,
) -> Order {
    use tables::StartupSort as By;
    match column {
        // The first column: the row's title.
        By::Name => Order::Key(collation::key(&s.name)),
        By::Publisher => Order::Key(collation::key(s.publisher.as_deref().unwrap_or(""))),
        By::Enabled => Order::Bool(s.enabled),
        By::Location => {
            let shown =
                argus_core::i18n::text_in(locale, &format!("startup.location.{}", s.location));
            Order::Key(collation::key_for(&locale, &shown))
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

fn event_order(e: &EventRecord, column: tables::EventSort, locale: Locale) -> Order {
    use tables::EventSort as By;
    match column {
        // The first column: the row's title.
        By::Source => Order::Key(collation::key(&e.source)),
        // By severity, the least severe lowest.
        By::Level => Order::Number(match e.level {
            EventLevel::Verbose => 0,
            EventLevel::Information => 1,
            EventLevel::Warning => 2,
            EventLevel::Error => 3,
            EventLevel::Critical => 4,
        }),
        By::Time => Order::Number(u64::try_from(e.time).unwrap_or(0)),
        By::EventId => Order::Number(u64::from(e.event_id)),
        By::Log => {
            let shown =
                argus_core::i18n::text_in(locale, &format!("events.log.{}", e.log.as_str()));
            Order::Key(collation::key_for(&locale, &shown))
        }
    }
}

/// The rows of a service, startup or connection list, in the page's order with
/// pinned rows first, as the tables show them.
pub(super) fn list_rows(spec: &ListSpec, source: ListSource<'_>, owners: &Owners) -> Vec<Row> {
    let query = argus_view_logic::search_fold::Query::parse(&spec.query);
    let contains = |value: &str| query.finds(value);
    let column = spec.sort.map(|sort| sort.key);

    match source {
        ListSource::Services(services) => {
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
                        let found_note = note.as_deref().is_some_and(contains);
                        let found = query.finds_number(u64::from(s.pid))
                            || contains(&s.name)
                            || contains(&s.display_name)
                            || s.description.as_deref().is_some_and(contains)
                            || found_note;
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
            let ordered: Vec<(Order, Row)> = items
                .iter()
                .filter(|s| {
                    spec.filters.iter().all(|(col, choice)| match *col {
                        "location" => startup_location_group(s.location) == choice,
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
                        let found_note = note.as_deref().is_some_and(contains);
                        let found = contains(&s.name)
                            || contains(&s.entry)
                            || s.publisher.as_deref().is_some_and(contains)
                            || contains(&s.command)
                            || found_note;
                        if !found {
                            return None;
                        }
                    }
                    let title = s.name.clone();
                    let order = match column {
                        Some(tables::SortColumn::Startup(column)) => {
                            startup_order(s, column, spec.locale)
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
            // Listening sockets by owner and port: a connection on such a port is local.
            let listening: HashSet<(u32, u16)> = connections
                .iter()
                .filter(|c| c.state == Some("listen"))
                .map(|c| (c.pid, c.local_port))
                .collect();
            let exited = label("connections.exited");
            let owner_of = |c: &Connection| (c.pid != 0).then(|| owners.get(&c.pid)).flatten();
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
                    let row_key = format!(
                        "{}|{}|{}|{}|{}|{}|{}",
                        c.protocol,
                        c.ipv6,
                        c.pid,
                        c.local_address,
                        c.local_port,
                        c.remote_address.as_deref().unwrap_or(""),
                        c.remote_port.map_or(String::new(), |p| p.to_string()),
                    );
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
                        // A number finds ports and PIDs; other terms, text.
                        let found = query.terms().iter().any(|term| match term.parse::<u64>() {
                            Ok(n) => {
                                u64::from(c.local_port) == n
                                    || c.remote_port.is_some_and(|p| u64::from(p) == n)
                                    || u64::from(c.pid) == n
                            }
                            Err(_) => {
                                let contains = |value: &str| model::contains_folded(value, term);
                                contains(&title)
                                    || c.local_address.contains(term.as_str())
                                    || c.remote_address
                                        .as_deref()
                                        .is_some_and(|a| a.contains(term.as_str()))
                                    || process.is_some_and(|p| {
                                        contains(&p.name) || contains(&p.description)
                                    })
                                    || note.as_deref().is_some_and(contains)
                            }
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
        // Records have no marks: a log keeps them as written.
        ListSource::Events(read) => {
            let mut filter = EventFilter {
                crashes: spec.crashes,
                errors_and_warnings: spec.errors_and_warnings,
                terms: query.terms(),
                ..EventFilter::default()
            };
            for (column, choice) in &spec.filters {
                match *column {
                    "level" => {
                        filter.level = EventLevel::ALL
                            .into_iter()
                            .find(|level| level.as_str() == choice);
                    }
                    "log" => {
                        filter.log = EventLog::ALL.into_iter().find(|log| log.as_str() == choice);
                    }
                    _ => {}
                }
            }
            let level = filter.level.take();
            read.levels.fill(0);
            let ordered: Vec<(Order, Row)> = read
                .records
                .iter()
                .filter(|e| filter.shows(e))
                .inspect(|e| read.levels[e.level as usize] += 1)
                .filter(|e| level.is_none_or(|level| e.level == level))
                .map(|e| {
                    let order = match column {
                        Some(tables::SortColumn::Event(column)) => {
                            event_order(e, column, spec.locale)
                        }
                        _ => Order::Missing,
                    };
                    (order, Row::event(Arc::clone(e), e.key(), e.source.clone()))
                })
                .collect();
            finish_ordered(ordered, spec)
        }
    }
}

/// The key of a connection row's group heading.
pub(super) const APP_PREFIX: &str = "c:";

/// Maps a user-scoped startup `location` key to its user-agnostic source kind
/// for the `location` column filter.
fn startup_location_group(location: &str) -> &'static str {
    match location {
        "hkcuRun" | "hklmRun" | "hklmRun32" => "registry",
        "userFolder" | "commonFolder" => "folder",
        "package" => "package",
        "userTask" | "commonTask" | "systemTask" | "otherTask" => "task",
        _ => "",
    }
}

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
    let searching = !argus_view_logic::search_fold::Query::parse(&spec.query).is_empty();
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
        let icon = first_pid
            .filter(|&pid| pid != 0)
            .and_then(|pid| owners.get(&pid))
            .and_then(|owner| owner.icon);
        let opened = searching || spec.opened.contains(app);
        let mut heading = Row::connection_group(
            one.then_some(first_pid).flatten(),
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
            locale: argus_core::i18n::locale(),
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
            crashes: page == Page::Events && self.event_crashes(),
            errors_and_warnings: page == Page::Events
                && self.prefs.get(event_list::ERRORS_WARNINGS, false),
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
            Page::Services | Page::Startup | Page::Network | Page::Events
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
    use super::{ListSource, ListSpec, Page, Row, collation, list_rows, owners};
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
            locale: argus_core::i18n::locale(),
            visibility: None,
            grouped: false,
            opened: Default::default(),
            crashes: false,
            errors_and_warnings: false,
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
    fn startup_location_filter_groups_sources_without_splitting_by_user() {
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
        let shown = |choice: &str| {
            let mut list_spec = spec("name", false, "", json!({}));
            list_spec.page = Page::Startup;
            list_spec.sort = Some(Sort {
                key: SortColumn::Startup(StartupSort::Name),
                descending: false,
            });
            list_spec.filters = vec![("location", choice.into())];
            list_rows(
                &list_spec,
                ListSource::Startup(&source),
                &std::collections::HashMap::new(),
            )
            .into_iter()
            .map(|row| row.title)
            .collect::<Vec<_>>()
        };
        assert_eq!(shown("registry"), ["Driver", "OneDrive", "Updater"]);
        assert_eq!(shown("folder"), ["Kiosk", "Note"]);
        assert_eq!(shown("package"), ["Contoso"]);
        assert_eq!(shown("task"), ["Agent", "AllLogon", "Guest", "Sync"]);
    }

    #[test]
    fn startup_location_sort_uses_the_displayed_source_in_the_list_locale() {
        use argus_core::i18n::Locale;
        crate::catalog::register();
        let mut list_spec = spec("name", false, "", json!({}));
        list_spec.page = Page::Startup;
        list_spec.sort = Some(Sort {
            key: SortColumn::Startup(StartupSort::Location),
            descending: false,
        });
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
        let mut orders = Vec::new();
        for locale in Locale::ALL {
            list_spec.locale = locale;
            let rows = list_rows(
                &list_spec,
                ListSource::Startup(&source),
                &Default::default(),
            );
            let keys: Vec<_> = rows.iter().map(|row| row.key.to_string()).collect();
            // As the column shows the source in the list's language, whatever
            // the process's.
            let mut expected = locations.map(|location| {
                let shown =
                    argus_core::i18n::text_in(locale, &format!("startup.location.{location}"));
                (
                    collation::key_for(&locale, &shown),
                    format!("{location}|Contoso"),
                )
            });
            expected.sort_by(|(a, _), (b, _)| a.cmp(b));
            assert_eq!(keys, expected.map(|(_, key)| key), "{locale:?}");
            orders.push(keys);
        }
        // Not the internal names' order everywhere.
        assert!(
            orders.iter().any(|keys| {
                !keys.is_sorted_by(|a, b| a.split('|').next() <= b.split('|').next())
            })
        );
    }

    #[test]
    fn events_narrow_by_level_log_crashes_and_search_and_sort_by_severity() {
        use super::tables::EventSort;
        use argus_core::eventlog::EventRecord;
        // The newest first, as a read gives them.
        let source: Vec<Arc<EventRecord>> = [
            (
                "system",
                5,
                4_000,
                "critical",
                "Microsoft-Windows-Kernel-Power",
                41,
            ),
            (
                "application",
                9,
                3_000,
                "information",
                "Contoso Updater",
                100,
            ),
            ("application", 8, 2_000, "error", "Application Error", 1000),
            (
                "system",
                4,
                1_000,
                "warning",
                "Service Control Manager",
                7031,
            ),
        ]
        .into_iter()
        .map(|(log, record_id, time, level, provider, id)| {
            let source = argus_core::eventlog::shown_source(provider, None);
            let value = json!({"log": log, "recordId": record_id, "time": time, "level": level,
                               "provider": provider, "source": source, "eventId": id});
            Arc::new(serde_json::from_value(value).unwrap())
        })
        .collect();
        let mut read = super::EventRead {
            records: Arc::new(source),
            ..Default::default()
        };
        let mut shown = |sort: Option<(EventSort, bool)>,
                         filters: Vec<(&'static str, String)>,
                         crashes: bool,
                         query: &str| {
            let mut list_spec = spec("localPort", false, query, json!({}));
            list_spec.page = Page::Events;
            list_spec.sort = sort.map(|(column, descending)| Sort {
                key: SortColumn::Event(column),
                descending,
            });
            list_spec.filters = filters;
            list_spec.crashes = crashes;
            list_rows(
                &list_spec,
                ListSource::Events(&mut read),
                &Default::default(),
            )
            .into_iter()
            .map(|row| {
                assert!(matches!(row.kind, RowKind::Event(_)));
                // Named here by log and number, without the time the key ends with.
                row.key.rsplit_once('|').unwrap().0.to_owned()
            })
            .collect::<Vec<_>>()
        };
        let newest = Some((EventSort::Time, true));
        assert_eq!(
            shown(newest, Vec::new(), false, ""),
            ["system|5", "application|9", "application|8", "system|4"]
        );
        assert_eq!(
            shown(newest, vec![("log", "system".into())], false, ""),
            ["system|5", "system|4"]
        );
        assert_eq!(
            shown(
                newest,
                vec![("level", "error".into()), ("log", "application".into())],
                false,
                ""
            ),
            ["application|8"]
        );
        // A crash or a stop error, and a search by source or event ID.
        assert_eq!(
            shown(newest, Vec::new(), true, ""),
            ["system|5", "application|8"]
        );
        assert_eq!(
            shown(newest, Vec::new(), false, "kernel-power"),
            ["system|5"]
        );
        assert_eq!(shown(newest, Vec::new(), false, "7031"), ["system|4"]);
        assert_eq!(
            shown(newest, Vec::new(), false, "7031 | kernel-power"),
            ["system|5", "system|4"]
        );
        // The most severe first, the oldest first.
        assert_eq!(
            shown(Some((EventSort::Level, true)), Vec::new(), false, ""),
            ["system|5", "application|8", "system|4", "application|9"]
        );
        assert_eq!(
            shown(Some((EventSort::Time, false)), Vec::new(), false, ""),
            ["system|4", "application|8", "application|9", "system|5"]
        );
        shown(
            newest,
            vec![("level", "error".into()), ("log", "application".into())],
            false,
            "",
        );
        // Changing the level would also offer the other application record.
        assert_eq!(read.levels, [0, 1, 0, 1, 0]);
    }
}
