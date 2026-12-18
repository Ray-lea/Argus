//! What a table cell shows as text, and what copying it gives.
use super::*;

/// A process's base priority as its priority class, or as the number Windows
/// reports when it matches no class.
pub(in crate::frontend) fn base_priority(process: &argus_core::ProcessRow) -> Option<String> {
    let value = i64::from(process.base_priority);
    Some(match model::priority_class(process) {
        Some(class) => label(&format!("processes.priority.{class}")),
        None => crate::regional::number!("{value}"),
    })
}

/// Why a base priority shows as a number: it lies between two classes.
pub(in crate::frontend) fn base_priority_hint(process: &argus_core::ProcessRow) -> Option<String> {
    if model::priority_class(process).is_some() {
        return None;
    }
    let base = i64::from(process.base_priority);
    let class = |(value, class): (i64, &str)| {
        format!(
            "{} ({value})",
            label(&format!("processes.priority.{class}"))
        )
    };
    Some(match model::priority_neighbours(base) {
        (Some(below), Some(above)) => tr!(
            "processes.basePriorityBetween",
            below = class(below),
            above = class(above)
        ),
        _ => label("processes.basePriorityCustom"),
    })
}

/// A service, startup, connection or event entry measured or drawn as a cell.
pub(super) enum ListEntry<'a> {
    Service(&'a argus_core::services::ServiceInfo),
    Startup(&'a argus_core::startup::StartupItem),
    Connection(&'a argus_core::connections::Connection),
    Event(&'a argus_core::eventlog::EventRecord),
}

impl<'a> ListEntry<'a> {
    fn from_row(row: &'a Row) -> Option<Self> {
        match &row.kind {
            model::RowKind::Service(service) => Some(Self::Service(service)),
            model::RowKind::Startup(startup) => Some(Self::Startup(startup)),
            model::RowKind::Connection(connection) => Some(Self::Connection(connection)),
            model::RowKind::Event(record) => Some(Self::Event(record)),
            model::RowKind::Process { .. }
            | model::RowKind::ProcessGroup { .. }
            | model::RowKind::Window { .. }
            | model::RowKind::ConnectionGroup { .. } => None,
        }
    }
}

fn cell(row: &Row, field: &Field) -> String {
    let missing = || label("format.missing");
    let col = columns::ProcessColumn::from_key(field.key);
    let metric = || col.and_then(|c| row.metric(c));
    // A window has a title and no figures, as in Windows Task Manager.
    if row.window().is_some() && field.kind != CellKind::Name {
        return String::new();
    }
    match field.kind {
        CellKind::Name => row.title.clone(),
        CellKind::ProcessText | CellKind::ProcessType => col
            .and_then(|c| row.column_text(c))
            .map(|value| columns::shown(field.key, value).into_owned())
            .unwrap_or_else(missing),
        // A process's priority class by name; groups mix them and show none.
        CellKind::Identifier if field.key == "basePriority" => metric()
            .and_then(|_| row.primary_process().and_then(base_priority))
            .unwrap_or_else(missing),
        CellKind::Identifier => metric()
            .map(|value| crate::regional::number!("{value:.0}"))
            .unwrap_or_else(missing),
        CellKind::Duration => metric().map(pages::cpu_time).unwrap_or_else(missing),
        CellKind::Timestamp => metric().map(pages::date_time).unwrap_or_else(missing),
        CellKind::AddressSpace => metric()
            .map(|value| theme::bytes(value, false))
            .unwrap_or_else(missing),
        CellKind::ProcessBoolean => metric()
            .map(|value| {
                label(match (field.key, value > 0.) {
                    ("suspended" | "elevated", true) => "processes.columns.yes",
                    ("suspended" | "elevated", false) => "processes.columns.no",
                    (_, true) => "common.on",
                    (_, false) => "common.off",
                })
            })
            .unwrap_or_else(missing),
        CellKind::Pid => {
            if row.member_count() > 1 || row.section.is_some() {
                String::new()
            } else {
                row.pid()
                    .filter(|&pid| pid != 0)
                    .map(|v| v.to_string())
                    .unwrap_or_default()
            }
        }
        CellKind::Count | CellKind::EventRate => metric().map(theme::count).unwrap_or_else(missing),
        CellKind::Percent => metric()
            .map(|value| format!("{}%", theme::cpu(value)))
            .unwrap_or_else(missing),
        CellKind::Memory => metric()
            .map(|value| {
                if columns::byte_count(field.key) {
                    theme::bytes(value, false)
                } else {
                    theme::memory(value)
                }
            })
            .unwrap_or_else(missing),
        CellKind::Rate | CellKind::NetworkRate => metric()
            .map(|v| theme::bytes(v, true))
            .unwrap_or_else(missing),
        CellKind::Power => metric().map(columns::power_label).unwrap_or_else(missing),
        _ => ListEntry::from_row(row)
            .map(|entry| entry_cell(entry, field))
            .unwrap_or_default(),
    }
}

/// What a service, startup or connection cell shows, read from the entry
/// alone (the lists' widths measure entries, not rows); empty for a name or
/// a process reading.
pub(super) fn entry_cell(entry: ListEntry<'_>, field: &Field) -> String {
    let missing = || label("format.missing");
    match (entry, field.kind) {
        (ListEntry::Service(s), CellKind::Dim | CellKind::Mono | CellKind::MonoDim) => {
            match field.key {
                "displayName" => s.display_name.clone(),
                "name" => s.name.clone(),
                "description" => s.description.as_deref().unwrap_or("").to_owned(),
                _ => String::new(),
            }
        }
        (ListEntry::Startup(s), CellKind::Dim | CellKind::Mono | CellKind::MonoDim) => {
            match field.key {
                "name" => s.name.clone(),
                "publisher" => s.publisher.clone().unwrap_or_else(missing),
                "command" => s.command.clone(),
                _ => String::new(),
            }
        }
        (ListEntry::Connection(c), CellKind::Dim | CellKind::Mono | CellKind::MonoDim) => {
            match field.key {
                "localAddress" => c.local_address.clone(),
                "remoteAddress" => c.remote_address.clone().unwrap_or_default(),
                _ => String::new(),
            }
        }
        // A stopped service has no process.
        (ListEntry::Service(s), CellKind::ServicePid) => {
            if s.pid != 0 {
                s.pid.to_string()
            } else {
                String::new()
            }
        }
        (ListEntry::Service(s), CellKind::ServiceState) => {
            label(&format!("services.state.{}", s.state))
        }
        (ListEntry::Service(s), CellKind::StartType) => {
            match (s.start_type, s.pending_start_type) {
                (None, _) => missing(),
                (_, Some(pending)) => {
                    // Written to the registry; the SCM still runs the old value.
                    pending_start_type(pending)
                }
                (Some(start_type), None) => label(&format!("services.startType.{start_type}")),
            }
        }
        (ListEntry::Startup(s), CellKind::Enabled) => label(if s.blocked == Some("unavailable") {
            "startup.stateUnavailable"
        } else if s.enabled {
            "common.enabled"
        } else {
            "common.disabled"
        }),
        (ListEntry::Startup(s), CellKind::StartupLocation) => {
            label(&format!("startup.location.{}", s.location))
        }
        (ListEntry::Connection(c), CellKind::Protocol) => c.protocol.to_uppercase(),
        (ListEntry::Connection(c), CellKind::Port | CellKind::PortDim) => match field.key {
            "localPort" => c.local_port.to_string(),
            "remotePort" => c.remote_port.map(|v| v.to_string()).unwrap_or_default(),
            _ => String::new(),
        },
        (ListEntry::Connection(c), CellKind::ConnectionState) => match c.state {
            Some(state) if !state.is_empty() => label(&format!("connections.state.{state}")),
            _ => String::new(),
        },
        // The description's first line, or the event's values without one.
        (ListEntry::Event(e), CellKind::Dim) => match field.key {
            "message" => e.summary(),
            _ => String::new(),
        },
        (ListEntry::Event(e), CellKind::EventLevel) => {
            label(&format!("events.level.{}", e.level.as_str()))
        }
        (ListEntry::Event(e), CellKind::EventTime) => pages::date_time(e.time as f64),
        (ListEntry::Event(e), CellKind::EventId) => e.event_id.to_string(),
        (ListEntry::Event(e), CellKind::EventLog) => {
            label(&format!("events.log.{}", e.log.as_str()))
        }
        _ => String::new(),
    }
}

/// What copying `row`'s cell in `field` gives: its text, with what the cell
/// draws apart from the text, such as an IPv6 connection's "v6" tag, and an
/// event's whole description rather than the line the list shows.
pub(super) fn copied_cell(row: &Row, field: &Field, bits: bool) -> String {
    if let Some(record) = row.event_info()
        && field.key == "message"
    {
        return argus_view_logic::events::full_text(record);
    }
    let text = display_cell(row, field, bits);
    if field.kind == CellKind::Protocol {
        let ipv6 = row.connection_info().is_some_and(|c| c.ipv6);
        protocol_copy(text, ipv6)
    } else {
        text
    }
}

/// A protocol as copied: "TCPv6" for IPv6, as the protocol filter names it.
fn protocol_copy(protocol: String, ipv6: bool) -> String {
    if ipv6 && !protocol.is_empty() {
        format!("{protocol}v6")
    } else {
        protocol
    }
}

pub(super) fn display_cell(row: &Row, field: &Field, bits: bool) -> String {
    if row.window().is_some() {
        return cell(row, field);
    }
    if field.kind == CellKind::NetworkRate {
        columns::ProcessColumn::from_key(field.key)
            .and_then(|c| row.metric(c))
            .map(|value| {
                if value < 1. {
                    "0".into()
                } else {
                    theme::network(value, bits)
                }
            })
            .unwrap_or_else(|| label("format.missing"))
    } else {
        cell(row, field)
    }
}
/// A start type written to the registry that takes effect after a restart.
pub(super) fn pending_start_type(start_type: &str) -> String {
    argus_core::i18n::format(
        "services.startType.pending",
        &[(
            "type",
            &label(&format!("services.startType.{start_type}")) as &dyn std::fmt::Display,
        )],
    )
}
impl Desktop {
    /// The name of the current table's column `key`, and `row`'s cell in it
    /// as the table shows it.
    pub(in crate::frontend) fn cell_copy(
        &self,
        row: &Row,
        key: &str,
        cx: &App,
    ) -> Option<(String, String)> {
        let delegate = self.exportable_table(cx)?;
        let field = delegate.fields.iter().find(|field| field.key == key)?;
        Some((field.label.clone(), copied_cell(row, field, delegate.bits)))
    }
    /// Every column of the current table with `row`'s cell in it, as the
    /// table shows them.
    pub(in crate::frontend) fn row_cells(&self, row: &Row, cx: &App) -> Vec<(String, String)> {
        let Some(delegate) = self.exportable_table(cx) else {
            return Vec::new();
        };
        delegate
            .fields
            .iter()
            .map(|field| (field.label.clone(), copied_cell(row, field, delegate.bits)))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    // Named imports keep the glob-imported GPUI `test` macro out of scope.
    use super::protocol_copy;

    #[test]
    fn copied_protocols_keep_the_ipv6_tag() {
        assert_eq!(protocol_copy("TCP".into(), true), "TCPv6");
        assert_eq!(protocol_copy("UDP".into(), false), "UDP");
        assert_eq!(protocol_copy(String::new(), true), "");
    }
}
