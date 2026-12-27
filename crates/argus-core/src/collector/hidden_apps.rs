//! Hidden windows are weak evidence of a separate application. Keep them
//! subordinate to process identity, package and helper relationships.

use crate::ProcessRow;

pub(super) fn independent(child: &ProcessRow, parent: &ProcessRow) -> bool {
    if child.stale
        || parent.stale
        || child.counters_pending
        || parent.counters_pending
        || child.session_id != parent.session_id
        || !child.create_time.is_known()
        || !parent.create_time.is_known()
        // Use the same ordering as the process tree across wall-clock changes.
        || parent.sequence_number.zip(child.sequence_number).map_or(
            parent.create_time > child.create_time,
            |(parent, child)| parent > child,
        )
        || child.is_non_aggregatable()
        || parent.is_non_aggregatable()
        || child.windows_process
        || child.package.is_some()
        || child.app_id.is_some()
        || child.name.eq_ignore_ascii_case(&parent.name)
        || child.web_view.is_some()
        // Protect the runtime even before its host information arrives.
        || child.name.eq_ignore_ascii_case("msedgewebview2.exe")
        || child.subprocess.as_ref().is_some_and(|s| !s.is_empty() && !s.is_browser_host())
    {
        return false;
    }

    // Wait for file metadata before splitting. A launcher stub with neither
    // a description nor a vendor can itself own a fully styled hidden window.
    if [child, parent]
        .iter()
        .any(|p| p.description.is_none() && p.company.is_none())
    {
        return false;
    }
    // A helper can have a settings window. Keep a shared vendor or
    // installation directory together even when the executable names differ.
    if let (Some(a), Some(b)) = (&child.company, &parent.company)
        && !a.trim().is_empty()
        && a.trim().eq_ignore_ascii_case(b.trim())
    {
        return false;
    }
    let (Some(a), Some(b)) = (directory(child), directory(parent)) else {
        return false;
    };
    !contains_directory(a, b) && !contains_directory(b, a)
}

fn directory(process: &ProcessRow) -> Option<&str> {
    let (dir, _) = process.path.as_deref()?.rsplit_once(['/', '\\'])?;
    (!dir.is_empty()).then_some(dir)
}

fn contains_directory(base: &str, path: &str) -> bool {
    let mut parts = path.split(['/', '\\']);
    base.split(['/', '\\']).all(|part| {
        parts
            .next()
            .is_some_and(|other| part.eq_ignore_ascii_case(other))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ProcessBirthMs, SubprocessInfo, SubprocessRole};

    #[test]
    fn a_hidden_window_does_not_split_helpers_or_uncertain_instances() {
        let parent = ProcessRow {
            pid: 10,
            name: "Launcher.exe".into(),
            path: Some(r"C:\Contoso\Launcher.exe".into()),
            company: Some("Contoso".into()),
            create_time: ProcessBirthMs(1),
            ..Default::default()
        };
        let app = ProcessRow {
            pid: 20,
            ppid: 10,
            name: "Editor.exe".into(),
            path: Some(r"C:\ContosoTools\Editor.exe".into()),
            company: Some("Fabrikam".into()),
            create_time: ProcessBirthMs(2),
            ..Default::default()
        };
        assert!(independent(&app, &parent));
        let older = ProcessRow {
            sequence_number: Some(1),
            create_time: ProcessBirthMs(3),
            ..parent.clone()
        };
        let later = ProcessRow {
            sequence_number: Some(2),
            ..app.clone()
        };
        assert!(independent(&later, &older));
        assert!(!independent(&app, &older));
        assert!(!independent(&older, &later));
        for child in [
            ProcessRow {
                path: Some("c:/CONTOSO/Helper.exe".into()),
                ..app.clone()
            },
            ProcessRow {
                path: Some("C:/Contoso/engine/helper.exe".into()),
                ..app.clone()
            },
            ProcessRow {
                company: Some("contoso".into()),
                ..app.clone()
            },
            ProcessRow {
                name: "MSedgeWebView2.exe".into(),
                ..app.clone()
            },
            ProcessRow {
                name: "launcher.exe".into(),
                ..app.clone()
            },
            ProcessRow {
                web_view: Some(Default::default()),
                ..app.clone()
            },
            ProcessRow {
                package: Some("Contoso.Editor_1".into()),
                ..app.clone()
            },
            ProcessRow {
                path: None,
                ..app.clone()
            },
            ProcessRow {
                company: None,
                description: None,
                ..app.clone()
            },
            ProcessRow {
                counters_pending: true,
                ..app.clone()
            },
            ProcessRow {
                stale: true,
                ..app.clone()
            },
            ProcessRow {
                session_id: 1,
                ..app.clone()
            },
            ProcessRow {
                create_time: ProcessBirthMs::PENDING,
                ..app.clone()
            },
        ] {
            assert!(!independent(&child, &parent));
        }
        for role in [
            SubprocessRole::Gpu,
            SubprocessRole::Renderer,
            SubprocessRole::Utility,
            SubprocessRole::Crashpad,
            SubprocessRole::Network,
        ] {
            let child = ProcessRow {
                subprocess: Some(
                    SubprocessInfo {
                        work_units: vec![],
                        role: Some(role),
                    }
                    .into(),
                ),
                ..app.clone()
            };
            assert!(!independent(&child, &parent));
        }
    }
}
