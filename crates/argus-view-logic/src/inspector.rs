//! Text projection shared by virtualized inspection rows and clipboard output.
use argus_core::inspector::{Entry, Kind};

pub mod search;

pub fn headings(kind: Kind) -> &'static [&'static str] {
    match kind {
        Kind::Handles => &[
            "details.inspector.value",
            "details.inspector.type",
            "details.inspector.name",
            "details.inspector.access",
        ],
        Kind::Files => &[
            "details.inspector.path",
            "details.inspector.value",
            "details.inspector.access",
        ],
        Kind::Modules => &[
            "details.inspector.address",
            "details.inspector.size",
            "details.inspector.path",
        ],
        Kind::Threads => &[
            "details.inspector.tid",
            "details.inspector.address",
            "details.inspector.priority",
            "details.inspector.state",
            "details.inspector.wait",
            "details.inspector.cpu",
            "details.inspector.switches",
        ],
    }
}

pub fn cells(entry: &Entry) -> Vec<String> {
    let missing = || "—".to_owned();
    match entry {
        Entry::File {
            value,
            path,
            access,
        } => vec![
            path.clone().unwrap_or_else(missing),
            format!("0x{value:X}"),
            access.map(|v| format!("0x{v:X}")).unwrap_or_else(missing),
        ],
        Entry::Handle {
            value,
            object_type,
            name,
            access,
        } => vec![
            format!("0x{value:X}"),
            object_type.clone().unwrap_or_else(missing),
            name.clone().unwrap_or_else(missing),
            format!("0x{access:X}"),
        ],
        Entry::Module { base, size, path } => vec![
            format!("0x{base:X}"),
            size.map(|n| n.to_string()).unwrap_or_else(missing),
            path.clone().unwrap_or_else(missing),
        ],
        Entry::Thread {
            tid,
            start,
            priority,
            state,
            wait_reason,
            cpu_ms,
            switches,
        } => vec![
            tid.to_string(),
            format!("0x{start:X}"),
            priority.to_string(),
            state.to_string(),
            wait_reason.to_string(),
            cpu_ms.to_string(),
            switches.to_string(),
        ],
    }
}

/// A single JSON metadata line makes empty, partial and failed inventories
/// distinguishable. Control-bearing cells use JSON string escaping, so object
/// names cannot introduce extra rows or columns into the TSV body.
pub fn export_text(report: &argus_core::inspector::Report, headers: &[String]) -> String {
    #[derive(serde::Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Metadata<'a> {
        request: &'a argus_core::inspector::Request,
        complete: bool,
        incomplete: bool,
        error: &'a Option<argus_core::actions::ActionError>,
    }
    let metadata = Metadata {
        request: &report.request,
        complete: !report.incomplete && report.error.is_none(),
        incomplete: report.incomplete,
        error: &report.error,
    };
    let field = |text: String| {
        if text.chars().any(char::is_control) || text.starts_with('"') {
            serde_json::to_string(&text).expect("serializable inspection field")
        } else {
            text
        }
    };
    std::iter::once(serde_json::to_string(&metadata).expect("serializable inspection metadata"))
        .chain(std::iter::once(
            headers
                .iter()
                .cloned()
                .map(field)
                .collect::<Vec<_>>()
                .join("\t"),
        ))
        .chain(report.entries.iter().map(|entry| {
            cells(entry)
                .into_iter()
                .map(field)
                .collect::<Vec<_>>()
                .join("\t")
        }))
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::export_text;
    use argus_core::{
        actions::ActionError,
        inspector::{Entry, Report},
    };

    #[test]
    fn copy_distinguishes_complete_partial_and_failed_empty_results() {
        let complete = export_text(&Report::default(), &[]);
        let partial = export_text(
            &Report {
                incomplete: true,
                ..Default::default()
            },
            &[],
        );
        let failed = export_text(
            &Report {
                error: Some(ActionError::AccessDenied),
                ..Default::default()
            },
            &[],
        );
        let metadata = |text: &str| {
            serde_json::from_str::<serde_json::Value>(text.lines().next().unwrap()).unwrap()
        };
        assert_eq!(metadata(&complete)["complete"], true);
        assert_eq!(metadata(&partial)["complete"], false);
        assert_eq!(metadata(&failed)["complete"], false);
        assert!(!metadata(&failed)["error"].is_null());
    }

    #[test]
    fn object_names_cannot_change_exported_rows_or_columns() {
        let name = "first\tcolumn\r\nsecond\u{0001}";
        let report = Report {
            entries: vec![Entry::Handle {
                value: 1,
                object_type: Some("Event".into()),
                name: Some(name.into()),
                access: 2,
            }],
            ..Default::default()
        };
        let text = export_text(
            &report,
            &[
                "value".into(),
                "type".into(),
                "name".into(),
                "access".into(),
            ],
        );
        let rows = text.split('\n').collect::<Vec<_>>();
        assert_eq!(rows.len(), 3);
        let fields = rows[2].split('\t').collect::<Vec<_>>();
        assert_eq!(fields.len(), 4);
        assert_eq!(serde_json::from_str::<String>(fields[2]).unwrap(), name);
    }
}
