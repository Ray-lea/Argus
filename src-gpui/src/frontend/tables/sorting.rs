//! The columns the lists are ordered by, the order each opens in, and the
//! saved orders they keep.
use super::*;
use columns::ProcessColumn;

/// A table's first column, which orders by name.
pub(in crate::frontend) fn first_column(page: Page) -> &'static str {
    fields(page, columns::Sources::ALL, f32::MAX)
        .first()
        .map(|field| field.key)
        .unwrap_or("name")
}

/// Declares the columns one list is ordered by: the key of each in the
/// table here, and its id in the saved order. `tableSort.<table>` keeps
/// `{"id": column, "desc": bool}` as the earlier interface saved it, so the
/// ids never change. Columns the table does not sort by are left out.
macro_rules! sort_columns {
    (
        $(#[$meta:meta])*
        $name:ident in $table:literal {
            $($variant:ident = $field:literal, $id:literal;)+
        }
    ) => {
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub(in crate::frontend) enum $name {
            $($variant),+
        }

        impl $name {
            const ALL: &'static [$name] = &[$($name::$variant),+];
            /// The table whose order `tableSort.<table>` keeps.
            const TABLE: &'static str = $table;

            /// The key of the table's column.
            pub(in crate::frontend) const fn field(self) -> &'static str {
                match self {
                    $($name::$variant => $field),+
                }
            }

            /// The column's id in the saved order.
            const fn id(self) -> &'static str {
                match self {
                    $($name::$variant => $id),+
                }
            }

            fn of_field(field: &str) -> Option<$name> {
                $name::ALL.iter().copied().find(|column| column.field() == field)
            }

            fn of_id(id: &str) -> Option<$name> {
                $name::ALL.iter().copied().find(|column| column.id() == id)
            }
        }
    };
}

sort_columns! {
    /// A column the service list is ordered by.
    ServiceSort in "services" {
        DisplayName = "displayName", "display";
        Name = "name", "name";
        Pid = "pid", "pid";
        State = "state", "state";
        StartType = "startType", "start";
    }
}
sort_columns! {
    /// A column the startup list is ordered by.
    StartupSort in "startup" {
        Name = "name", "name";
        Publisher = "publisher", "publisher";
        Enabled = "enabled", "state";
        Location = "location", "location";
    }
}
sort_columns! {
    /// A column the connection list is ordered by.
    ConnectionSort in "connections" {
        Name = "name", "process";
        Pid = "pid", "pid";
        Protocol = "protocol", "proto";
        LocalAddress = "localAddress", "local";
        LocalPort = "localPort", "lport";
        RemoteAddress = "remoteAddress", "remote";
        RemotePort = "remotePort", "rport";
        State = "state", "state";
    }
}
sort_columns! {
    /// A column the event list is ordered by; not the description.
    EventSort in "events" {
        Source = "source", "source";
        Level = "level", "level";
        Time = "time", "time";
        EventId = "eventId", "id";
        Log = "log", "log";
    }
}
sort_columns! {
    /// A column the history page's process table is ordered by: every
    /// column it shows (`history::table`'s `MOMENT` and `RANGE`).
    HistorySort in "history" {
        Name = "name", "name";
        Pid = "pid", "pid";
        Cpu = "cpu", "cpu";
        CpuMax = "cpuMax", "cpuMax";
        Mem = "mem", "mem";
        Disk = "disk", "disk";
        DiskRead = "diskRead", "diskRead";
        DiskWrite = "diskWrite", "diskWrite";
        Io = "io", "io";
        Net = "net", "net";
        Gpu = "gpu", "gpu";
        GpuMem = "gpuMem", "gpuMem";
        Power = "power", "power";
        Seen = "seen", "seen";
        Threads = "threads", "threads";
        Handles = "handles", "handles";
    }
}

/// The column a list is ordered by: one of its own table's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(in crate::frontend) enum SortColumn {
    Process(ProcessColumn),
    Service(ServiceSort),
    Startup(StartupSort),
    Connection(ConnectionSort),
    Event(EventSort),
    History(HistorySort),
}

impl SortColumn {
    /// The column of `page`'s table with that key, if the table sorts by it;
    /// the table disables the headers of the others.
    pub(in crate::frontend) fn of(page: Page, field: &str) -> Option<SortColumn> {
        match page {
            Page::Processes => ProcessColumn::from_key(field).map(SortColumn::Process),
            Page::Services => ServiceSort::of_field(field).map(SortColumn::Service),
            Page::Startup => StartupSort::of_field(field).map(SortColumn::Startup),
            Page::Network => ConnectionSort::of_field(field).map(SortColumn::Connection),
            Page::Events => EventSort::of_field(field).map(SortColumn::Event),
            Page::History => HistorySort::of_field(field).map(SortColumn::History),
            Page::Performance | Page::Components | Page::Settings | Page::About => None,
        }
    }

    /// The page whose table the column is of.
    pub(in crate::frontend) const fn page(self) -> Page {
        match self {
            SortColumn::Process(_) => Page::Processes,
            SortColumn::Service(_) => Page::Services,
            SortColumn::Startup(_) => Page::Startup,
            SortColumn::Connection(_) => Page::Network,
            SortColumn::Event(_) => Page::Events,
            SortColumn::History(_) => Page::History,
        }
    }

    /// The key of the table's column.
    pub(in crate::frontend) const fn field(self) -> &'static str {
        match self {
            SortColumn::Process(column) => column.key(),
            SortColumn::Service(column) => column.field(),
            SortColumn::Startup(column) => column.field(),
            SortColumn::Connection(column) => column.field(),
            SortColumn::Event(column) => column.field(),
            SortColumn::History(column) => column.field(),
        }
    }

    /// Text columns start ascending and figures descending, the useful first view.
    pub(in crate::frontend) fn descending_first(self) -> bool {
        match self {
            SortColumn::Process(column) => !matches!(
                column.format(),
                columns::Format::Name
                    | columns::Format::Text
                    | columns::Format::Identifier
                    | columns::Format::Timestamp
            ),
            SortColumn::Service(column) => column == ServiceSort::Pid,
            SortColumn::Startup(column) => column == StartupSort::Enabled,
            SortColumn::Connection(column) => matches!(
                column,
                ConnectionSort::Pid | ConnectionSort::LocalPort | ConnectionSort::RemotePort
            ),
            // The newest first; a level by severity, the most severe first.
            SortColumn::Event(column) => matches!(column, EventSort::Time | EventSort::Level),
            // Every column but the name is a figure.
            SortColumn::History(column) => column != HistorySort::Name,
        }
    }
}

/// A list's order: the column and the direction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::frontend) struct Sort {
    pub key: SortColumn,
    pub descending: bool,
}

impl Sort {
    /// The order `page`'s table opens in, if the page has one.
    pub(in crate::frontend) fn initial(page: Page) -> Option<Sort> {
        let (key, descending) = match page {
            Page::Processes => (SortColumn::Process(ProcessColumn::Cpu), true),
            Page::Services => (SortColumn::Service(ServiceSort::DisplayName), false),
            Page::Startup => (SortColumn::Startup(StartupSort::Name), false),
            Page::Network => (SortColumn::Connection(ConnectionSort::LocalPort), false),
            Page::Events => (SortColumn::Event(EventSort::Time), true),
            Page::History => (SortColumn::History(HistorySort::Cpu), true),
            Page::Performance | Page::Components | Page::Settings | Page::About => return None,
        };
        Some(Sort { key, descending })
    }

    /// A saved value as an order of `page`'s table. The process list's
    /// `{"key", "desc"}` reads each half by itself, a column that is none
    /// as the one the list opens with. A `tableSort.<table>` value is an
    /// order only when it names one of the table's sortable columns and a
    /// direction (the earlier interface's validator).
    fn restore(page: Page, saved: &Value) -> Option<Sort> {
        if page == Page::Processes {
            let first = Sort::initial(page)?;
            return Some(Sort {
                key: saved["key"]
                    .as_str()
                    .and_then(|key| SortColumn::of(page, key))
                    .unwrap_or(first.key),
                descending: saved["desc"].as_bool().unwrap_or(first.descending),
            });
        }
        let id = saved["id"].as_str()?;
        let descending = saved["desc"].as_bool()?;
        let key = match page {
            Page::Services => SortColumn::Service(ServiceSort::of_id(id)?),
            Page::Startup => SortColumn::Startup(StartupSort::of_id(id)?),
            Page::Network => SortColumn::Connection(ConnectionSort::of_id(id)?),
            Page::Events => SortColumn::Event(EventSort::of_id(id)?),
            Page::History => SortColumn::History(HistorySort::of_id(id)?),
            Page::Processes
            | Page::Performance
            | Page::Components
            | Page::Settings
            | Page::About => return None,
        };
        Some(Sort { key, descending })
    }

    /// The order `page`'s list opens in after a restart: the saved one, else
    /// the table's own. None for a page without a table.
    pub(in crate::frontend) fn saved(page: Page, prefs: &prefs::Prefs) -> Option<Sort> {
        let first = Sort::initial(page)?;
        let saved = prefs.get(&first.preference().0, Value::Null);
        Some(Sort::restore(page, &saved).unwrap_or(first))
    }

    /// The preference that keeps this order, and its value: the process
    /// list's own `sort`, or the table's `tableSort.<table>`.
    pub(in crate::frontend) fn preference(self) -> (String, Value) {
        let (table, id) = match self.key {
            SortColumn::Process(column) => {
                let value = json!({"key": column.key(), "desc": self.descending});
                return ("sort".into(), value);
            }
            SortColumn::Service(column) => (ServiceSort::TABLE, column.id()),
            SortColumn::Startup(column) => (StartupSort::TABLE, column.id()),
            SortColumn::Connection(column) => (ConnectionSort::TABLE, column.id()),
            SortColumn::Event(column) => (EventSort::TABLE, column.id()),
            SortColumn::History(column) => (HistorySort::TABLE, column.id()),
        };
        (
            format!("tableSort.{table}"),
            json!({"id": id, "desc": self.descending}),
        )
    }
}

/// The order of each list page. The history page's table keeps its own in
/// the preferences alone (`Sort::saved`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::frontend) struct Sorts {
    pub processes: (ProcessColumn, bool),
    pub services: (ServiceSort, bool),
    pub startup: (StartupSort, bool),
    pub connections: (ConnectionSort, bool),
    pub events: (EventSort, bool),
}

impl Default for Sorts {
    /// The order each list opens in.
    fn default() -> Self {
        Sorts {
            processes: (ProcessColumn::Cpu, true),
            services: (ServiceSort::DisplayName, false),
            startup: (StartupSort::Name, false),
            connections: (ConnectionSort::LocalPort, false),
            events: (EventSort::Time, true),
        }
    }
}

impl Sorts {
    /// The orders the lists open in after a restart.
    pub(in crate::frontend) fn saved(prefs: &prefs::Prefs) -> Sorts {
        let mut sorts = Sorts::default();
        for page in [
            Page::Processes,
            Page::Services,
            Page::Startup,
            Page::Network,
            Page::Events,
        ] {
            if let Some(sort) = Sort::saved(page, prefs) {
                sorts.set(sort);
            }
        }
        sorts
    }

    /// The order of `page`'s list, if it is one of these.
    pub(in crate::frontend) fn of(&self, page: Page) -> Option<Sort> {
        let (key, descending) = match page {
            Page::Processes => (SortColumn::Process(self.processes.0), self.processes.1),
            Page::Services => (SortColumn::Service(self.services.0), self.services.1),
            Page::Startup => (SortColumn::Startup(self.startup.0), self.startup.1),
            Page::Network => (
                SortColumn::Connection(self.connections.0),
                self.connections.1,
            ),
            Page::Events => (SortColumn::Event(self.events.0), self.events.1),
            Page::Performance | Page::History | Page::Components | Page::Settings | Page::About => {
                return None;
            }
        };
        Some(Sort { key, descending })
    }

    /// Orders the list `sort` is of. The history page's order is not kept
    /// here.
    pub(in crate::frontend) fn set(&mut self, sort: Sort) {
        match sort.key {
            SortColumn::Process(column) => self.processes = (column, sort.descending),
            SortColumn::Service(column) => self.services = (column, sort.descending),
            SortColumn::Startup(column) => self.startup = (column, sort.descending),
            SortColumn::Connection(column) => self.connections = (column, sort.descending),
            SortColumn::Event(column) => self.events = (column, sort.descending),
            SortColumn::History(_) => {}
        }
    }
}

impl Desktop {
    /// The order of `page`'s table: a list page's as kept, the history
    /// page's as saved.
    pub(in crate::frontend) fn sort_of(&self, page: Page) -> Option<Sort> {
        match page {
            Page::History => Sort::saved(page, &self.prefs),
            _ => self.process.sorts.of(page),
        }
    }

    /// Orders the list `sort` is of, and saves the order.
    pub(in crate::frontend) fn set_sort(&mut self, sort: Sort) {
        self.process.sorts.set(sort);
        let (key, value) = sort.preference();
        self.prefs.set(&key, value);
    }

    /// The order of the page shown as the test controls report it: the key
    /// of the column and whether it descends; no key on a page without a
    /// table.
    pub(in crate::frontend) fn sort_report(&self) -> (Option<&'static str>, bool) {
        match self.sort_of(self.nav.page) {
            Some(sort) => (Some(sort.key.field()), sort.descending),
            None => (None, false),
        }
    }
}

#[cfg(test)]
mod tests {
    // Named imports keep the glob-imported GPUI `test` macro out of scope.
    use super::{
        ConnectionSort, EventSort, HistorySort, Page, ProcessColumn, ServiceSort, Sort, SortColumn,
        Sorts, StartupSort, Value, json,
    };

    fn every_key(page: Page) -> Vec<SortColumn> {
        match page {
            Page::Services => ServiceSort::ALL
                .iter()
                .map(|c| SortColumn::Service(*c))
                .collect(),
            Page::Startup => StartupSort::ALL
                .iter()
                .map(|c| SortColumn::Startup(*c))
                .collect(),
            Page::Network => ConnectionSort::ALL
                .iter()
                .map(|c| SortColumn::Connection(*c))
                .collect(),
            Page::Events => EventSort::ALL
                .iter()
                .map(|c| SortColumn::Event(*c))
                .collect(),
            Page::History => HistorySort::ALL
                .iter()
                .map(|c| SortColumn::History(*c))
                .collect(),
            _ => Vec::new(),
        }
    }

    #[test]
    fn saved_orders_keep_persistent_column_ids() {
        // Values a preferences.json from the saved preferences holds.
        assert_eq!(
            Sort::restore(Page::Services, &json!({"id":"start","desc":true})),
            Some(Sort {
                key: SortColumn::Service(ServiceSort::StartType),
                descending: true
            })
        );
        assert_eq!(
            Sort::restore(Page::Network, &json!({"id":"lport","desc":false})),
            Some(Sort {
                key: SortColumn::Connection(ConnectionSort::LocalPort),
                descending: false
            })
        );
        assert_eq!(
            Sort::restore(Page::Startup, &json!({"id":"state","desc":true})),
            Some(Sort {
                key: SortColumn::Startup(StartupSort::Enabled),
                descending: true
            })
        );
        for page in [
            Page::Services,
            Page::Startup,
            Page::Network,
            Page::Events,
            Page::History,
        ] {
            let keys = every_key(page);
            assert!(!keys.is_empty());
            for key in keys {
                assert_eq!(key.page(), page);
                assert_eq!(SortColumn::of(page, key.field()), Some(key));
                let sort = Sort {
                    key,
                    descending: true,
                };
                // One preference keeps the table's order, whatever the column.
                let (preference, value) = sort.preference();
                assert_eq!(preference, Sort::initial(page).unwrap().preference().0);
                assert!(preference.starts_with("tableSort."));
                assert_eq!(Sort::restore(page, &value), Some(sort));
            }
        }
        let cpu = Sort {
            key: SortColumn::Process(ProcessColumn::Cpu),
            descending: true,
        };
        assert_eq!(
            cpu.preference(),
            ("sort".into(), json!({"key":"cpu","desc":true}))
        );
        assert_eq!(
            Sort::restore(Page::Processes, &cpu.preference().1),
            Some(cpu)
        );
    }

    #[test]
    fn only_supported_columns_sort() {
        assert_eq!(SortColumn::of(Page::Services, "description"), None);
        assert_eq!(SortColumn::of(Page::Startup, "command"), None);
        assert_eq!(SortColumn::of(Page::Events, "message"), None);
        assert!(SortColumn::of(Page::Services, "startType").is_some());
        assert!(SortColumn::of(Page::Processes, "threads").is_some());
        // A column of another list's table is none of this one's.
        assert_eq!(SortColumn::of(Page::Startup, "displayName"), None);
        assert_eq!(SortColumn::of(Page::Performance, "name"), None);
        // The earlier interface's validator: unsortable or unknown columns and
        // malformed values give way to the default order.
        for saved in [
            json!({"id":"desc","desc":false}),
            json!({"id":"displayName","desc":false}),
            json!({"id":"display"}),
            json!({"id":"display","desc":"true"}),
            Value::Null,
        ] {
            assert_eq!(Sort::restore(Page::Services, &saved), None);
        }
    }

    #[test]
    fn a_saved_process_order_reads_each_half_by_itself() {
        let read = |saved: Value| Sort::restore(Page::Processes, &saved).unwrap();
        let first = Sort::initial(Page::Processes).unwrap();
        assert_eq!(read(Value::Null), first);
        // A column this version has none of, with the direction as saved.
        assert_eq!(
            read(json!({"key":"gone","desc":false})),
            Sort {
                key: first.key,
                descending: false
            }
        );
        assert_eq!(
            read(json!({"key":"name"})),
            Sort {
                key: SortColumn::Process(ProcessColumn::Name),
                descending: first.descending
            }
        );
    }

    #[test]
    fn each_list_keeps_an_order_of_its_own() {
        let mut sorts = Sorts::default();
        for page in [
            Page::Processes,
            Page::Services,
            Page::Startup,
            Page::Network,
            Page::Events,
        ] {
            assert_eq!(sorts.of(page), Sort::initial(page));
        }
        assert_eq!(sorts.of(Page::History), None);
        assert_eq!(sorts.of(Page::Settings), None);
        let by_state = Sort {
            key: SortColumn::Service(ServiceSort::State),
            descending: true,
        };
        sorts.set(by_state);
        assert_eq!(sorts.of(Page::Services), Some(by_state));
        // The other lists stay as they were.
        assert_eq!(sorts.of(Page::Startup), Sort::initial(Page::Startup));
        assert_eq!(sorts.processes, (ProcessColumn::Cpu, true));
    }
}
