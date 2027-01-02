//! What a table cell shows as text, and what copying it gives.
use super::*;
use columns::ResourceScale;

pub(super) fn resource_value(scale: ResourceScale, metric: f64) -> Option<String> {
    let value = scale.convert(metric)?;
    let number = theme::cpu(value);
    Some(match scale {
        ResourceScale::BusyTime(_) => format!("{number} ms/s"),
        ResourceScale::Memory(_) => format!("{number}%"),
        _ if value == 0. => format!("{number}%"),
        ResourceScale::Disk { .. } | ResourceScale::Network(_) => format!("≈{number}%"),
    })
}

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

/// A service, startup or connection entry measured or drawn as a cell.
pub(super) enum ListEntry<'a> {
    Service(&'a argus_core::services::ServiceInfo),
    Startup(&'a argus_core::startup::StartupItem),
    Connection(&'a argus_core::connections::Connection),
}

impl<'a> ListEntry<'a> {
    fn from_row(row: &'a Row) -> Option<Self> {
        match &row.kind {
            model::RowKind::Service(service) => Some(Self::Service(service)),
            model::RowKind::Startup(startup) => Some(Self::Startup(startup)),
            model::RowKind::Connection(connection) => Some(Self::Connection(connection)),
            model::RowKind::Process { .. }
            | model::RowKind::ProcessGroup { .. }
            | model::RowKind::Window { .. }
            | model::RowKind::ConnectionGroup { .. } => None,
        }
    }
}

/// None is a missing reading. An empty string is an intentionally blank cell,
/// e.g. a listener's remote address or a group without a single PID.
pub(super) fn cell_value(row: &Row, field: &Field, bits: bool) -> Option<String> {
    let col = columns::ProcessColumn::from_key(field.key);
    let metric = || col.and_then(|c| row.metric(c));
    // A window has a title and no figures, as in Windows Task Manager.
    if row.window().is_some() && field.kind != CellKind::Name {
        return Some(String::new());
    }
    if let Some(scale) = field.scale {
        return resource_value(scale, metric()?);
    }
    Some(match field.kind {
        CellKind::Name => row.title.clone(),
        CellKind::ProcessText | CellKind::ProcessType => {
            columns::shown(field.key, row.column_text(col?)?).into_owned()
        }
        // A process's priority class by name; groups mix them and show none.
        CellKind::Identifier if field.key == "basePriority" => {
            metric()?;
            base_priority(row.primary_process()?)?
        }
        CellKind::Identifier => {
            let value = metric()?;
            crate::regional::number!("{value:.0}")
        }
        CellKind::Duration => pages::cpu_time(metric()?),
        CellKind::Timestamp => pages::date_time(metric()?),
        CellKind::AddressSpace => theme::bytes(metric()?, false),
        CellKind::ProcessBoolean => label(match (field.key, metric()? > 0.) {
            ("suspended" | "elevated", true) => "processes.columns.yes",
            ("suspended" | "elevated", false) => "processes.columns.no",
            (_, true) => "common.on",
            (_, false) => "common.off",
        }),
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
        CellKind::Count | CellKind::EventRate => theme::count(metric()?),
        CellKind::Percent => format!("{}%", theme::cpu(metric()?)),
        CellKind::Memory if columns::byte_count(field.key) => theme::bytes(metric()?, false),
        CellKind::Memory => theme::memory(metric()?),
        CellKind::Rate => theme::bytes(metric()?, true),
        CellKind::NetworkRate => {
            let value = metric()?;
            if value < 1. {
                "0".into()
            } else {
                theme::network(value, bits)
            }
        }
        CellKind::Power => columns::power_label(metric()?),
        CellKind::Cores => {
            let (layout, limits) = cores::of_row(row)?;
            cores::brief_limits(&layout, limits)
        }
        _ => match ListEntry::from_row(row) {
            Some(entry) => entry_value(entry, field)?,
            None => String::new(),
        },
    })
}

/// What a service, startup or connection cell shows, read from the entry
/// alone (the lists' widths measure entries, not rows); empty for a name or
/// a process reading.
pub(super) fn entry_cell(entry: ListEntry<'_>, field: &Field) -> String {
    entry_value(entry, field).unwrap_or_else(|| label("format.missing"))
}

fn entry_value(entry: ListEntry<'_>, field: &Field) -> Option<String> {
    Some(match (entry, field.kind) {
        (ListEntry::Service(s), CellKind::Text) => match field.key {
            "displayName" => s.display_name.clone(),
            "name" => s.name.clone(),
            "account" => s.account.as_deref().unwrap_or_default().to_owned(),
            "description" => s.description.as_deref().unwrap_or("").to_owned(),
            _ => String::new(),
        },
        (ListEntry::Startup(s), CellKind::Text | CellKind::Mono) => match field.key {
            "name" => s.name.clone(),
            "publisher" => s.publisher.clone()?,
            "command" => s.command.clone(),
            _ => String::new(),
        },
        (ListEntry::Connection(c), CellKind::Mono) => match field.key {
            "localAddress" => c.local_address.clone(),
            "remoteAddress" => c.remote_address.clone().unwrap_or_default(),
            _ => String::new(),
        },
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
                (None, _) => return None,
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
            label(startup_place::source_label(s.location)?)
        }
        (ListEntry::Startup(s), CellKind::StartupUser) => {
            label(startup_place::user_label(s.location)?)
        }
        (ListEntry::Startup(s), CellKind::StartupTrigger) => s
            .triggers
            .iter()
            .map(|trigger| label(&format!("startup.trigger.{trigger}")))
            .collect::<Vec<_>>()
            .join(" · "),
        (ListEntry::Connection(c), CellKind::Protocol) => c.protocol.to_uppercase(),
        (ListEntry::Connection(c), CellKind::Port) => match field.key {
            "localPort" => c.local_port.to_string(),
            "remotePort" => c.remote_port.map(|v| v.to_string()).unwrap_or_default(),
            _ => String::new(),
        },
        (ListEntry::Connection(c), CellKind::ConnectionState) => match c.state {
            Some(state) if !state.is_empty() => label(&format!("connections.state.{state}")),
            _ => String::new(),
        },
        _ => String::new(),
    })
}

/// What copying `row`'s cell in `field` gives: its text, with what the cell
/// draws apart from the text, such as an IPv6 connection's "v6" tag.
pub(super) fn copied_cell(row: &Row, field: &Field, bits: bool) -> String {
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
    cell_value(row, field, bits).unwrap_or_else(|| label("format.missing"))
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
