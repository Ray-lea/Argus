//! Inspection row filters and text shared by virtualized rows and clipboard output.
use argus_core::inspector::{Entry, Kind};
use std::collections::BTreeSet;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HandleFilter {
    pub object_type: Option<String>,
    pub hide_unnamed: bool,
    pub hide_etw: bool,
}

impl HandleFilter {
    /// Use the full report so a filter never removes other choices. Keep a
    /// selected type even if its last handle disappeared during a refresh.
    pub fn types(&self, entries: &[Entry]) -> Vec<String> {
        entries
            .iter()
            .filter_map(|entry| match entry {
                Entry::Handle { object_type, .. } => object_type.as_deref(),
                _ => None,
            })
            .filter(|name| !name.is_empty())
            .chain(self.object_type.as_deref())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .map(str::to_owned)
            .collect()
    }

    /// None is the unfiltered identity mapping. Never clone the handle names
    /// or mutate the report used for copying and completeness diagnostics.
    pub fn indices(&self, entries: &[Entry]) -> Option<Vec<usize>> {
        if self == &Self::default() {
            return None;
        }
        Some(
            entries
                .iter()
                .enumerate()
                .filter_map(|(index, entry)| {
                    let Entry::Handle {
                        object_type, name, ..
                    } = entry
                    else {
                        return None;
                    };
                    // An unreadable name (None) is not a known unnamed object.
                    if self.hide_unnamed && name.as_deref() == Some("") {
                        return None;
                    }
                    if self.object_type.is_some() && self.object_type != *object_type {
                        return None;
                    }
                    // Match the NT type (EtwRegistration, EtwConsumer, ...),
                    // never a file path or a named event containing "ETW".
                    if self.hide_etw
                        && object_type
                            .as_deref()
                            .and_then(|kind| kind.get(..3))
                            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("etw"))
                    {
                        return None;
                    }
                    Some(index)
                })
                .collect(),
        )
    }
}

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
    export_rows(report, headers, None)
}

/// Use the table's current row mapping. An empty selection must not fall back
/// to exporting hidden objects. Completeness still describes the OS query.
pub fn export_rows(
    report: &argus_core::inspector::Report,
    headers: &[String],
    visible: Option<&[usize]>,
) -> String {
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
        .chain(
            (0..visible.map_or(report.entries.len(), <[usize]>::len)).filter_map(|row| {
                let entry = report.entries.get(visible.map_or(row, |rows| rows[row]))?;
                Some(
                    cells(entry)
                        .into_iter()
                        .map(field)
                        .collect::<Vec<_>>()
                        .join("\t"),
                )
            }),
        )
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::{HandleFilter, export_text};
    use argus_core::{
        actions::ActionError,
        inspector::{Entry, Report},
    };

    fn handle(kind: Option<&str>, name: Option<&str>) -> Entry {
        Entry::Handle {
            value: 1,
            object_type: kind.map(str::to_owned),
            name: name.map(str::to_owned),
            access: 2,
        }
    }

    #[test]
    fn noise_filters_preserve_unknown_names_and_match_etw_types_only() {
        let entries = [
            handle(Some("Event"), Some("")),
            handle(Some("EtwRegistration"), None),
            handle(Some("ETWConsumer"), Some("session")),
            handle(Some("Event"), None),
            handle(Some("File"), Some(r"C:\Contoso\etw.log")),
            handle(None, None),
            handle(Some("Key"), Some("ETW")),
        ];
        let mut filter = HandleFilter::default();
        assert_eq!(filter.indices(&entries), None);
        filter.hide_unnamed = true;
        assert_eq!(filter.indices(&entries).unwrap(), [1, 2, 3, 4, 5, 6]);
        filter.hide_etw = true;
        assert_eq!(filter.indices(&entries).unwrap(), [3, 4, 5, 6]);
        filter.object_type = Some("Event".into());
        assert_eq!(filter.indices(&entries).unwrap(), [3]);
        filter.hide_unnamed = false;
        assert_eq!(filter.indices(&entries).unwrap(), [0, 3]);
    }

    #[test]
    fn choices_are_unique_and_a_missing_selected_type_stays_selected() {
        let filter = HandleFilter {
            object_type: Some("Key".into()),
            ..Default::default()
        };
        let entries = [
            handle(Some("Mutant"), None),
            handle(Some("File"), None),
            handle(Some("File"), Some("")),
            handle(None, None),
        ];
        assert_eq!(filter.types(&entries), ["File", "Key", "Mutant"]);
        assert!(filter.indices(&entries).unwrap().is_empty());
        assert_eq!(filter.types(&[]), ["Key"]);
        assert_eq!(filter.indices(&[handle(Some("Key"), None)]).unwrap(), [0]);
    }

    #[test]
    fn filtered_export_excludes_hidden_handles_even_when_none_match() {
        let report = Report {
            entries: vec![
                handle(Some("Event"), Some("AliceEvent")),
                handle(Some("File"), Some("HiddenFile")),
            ],
            ..Default::default()
        };
        let filtered = super::export_rows(&report, &[], Some(&[0]));
        assert!(filtered.contains("AliceEvent") && !filtered.contains("HiddenFile"));
        assert!(!super::export_rows(&report, &[], Some(&[])).contains("AliceEvent"));
        assert!(export_text(&report, &[]).contains("HiddenFile"));
    }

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
