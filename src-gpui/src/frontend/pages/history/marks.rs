//! The marks after a program's name on the history page: what its running
//! instances are, or what a program of the name was when Argus last saw one.
use super::*;
use argus_view_logic::name_marks;

/// The marks after a program's name, as the process list shows them
/// (`tables::cells`): an outlined tag for an alert, a quiet chip for what
/// the program is.
pub(super) fn mark_elements(
    marks: &MarkHints,
    name: &str,
    p: Palette,
) -> Vec<gpui_kit::gpui::Stateful<Div>> {
    let mark = |key: &str, hint: &SharedString| {
        let hint = hint.clone();
        div()
            .id(SharedString::from(format!("history-{key}-{name}")))
            .flex_shrink_0()
            .text_size(theme::font(11.))
            .child(label(&format!("processes.marks.{key}")))
            .tooltip(move |window, cx| widgets::tooltip(hint.clone(), window, cx))
    };
    let chip = |key: &str, hint: &SharedString| {
        mark(key, hint)
            .px(px(5.))
            .rounded(px(4.))
            .bg(p.hover_strong)
            .line_height(px(18.))
            .text_color(p.muted)
    };
    let invalid = marks.invalid.as_ref().map(|hint| {
        mark("invalid", hint)
            .px(px(6.))
            .border_1()
            .border_color(p.io.opacity(0.55))
            .rounded_full()
            .line_height(px(16.))
            .text_color(p.io)
    });
    invalid
        .into_iter()
        .chain(marks.x86.as_ref().map(|hint| chip("x86", hint)))
        .chain(marks.unsigned.as_ref().map(|hint| chip("unsigned", hint)))
        .collect()
}

/// The hints of the marks after a name, for what its program is now or was
/// when last seen (`Kinds::marked`); None without the mark.
#[derive(Clone, Default)]
pub(super) struct MarkHints {
    invalid: Option<SharedString>,
    x86: Option<SharedString>,
    unsigned: Option<SharedString>,
}

impl MarkHints {
    /// The marks of the instances running now.
    pub(super) fn live<'a>(
        processes: impl Iterator<Item = &'a argus_core::ProcessRow>,
        shown: name_marks::Shown,
    ) -> Self {
        let mut hints = Self::default();
        for process in processes {
            if shown.x86 && name_marks::x86(process) && hints.x86.is_none() {
                hints.x86 = Some(label("processes.marks.x86Hint").into());
            }
            if !shown.signature {
                continue;
            }
            if hints.unsigned.is_none() && name_marks::unsigned(process) {
                hints.unsigned = Some(label("processes.marks.unsignedHint").into());
            }
            if hints.invalid.is_none()
                && let Some(reason) = process
                    .signature
                    .as_deref()
                    .and_then(|s| argus_view_logic::signatures::reason(s.state))
            {
                hints.invalid = Some(tr!("processes.marks.invalidReason", reason = reason).into());
            }
        }
        hints
    }

    /// The marks of a name as last seen, which their hints say.
    pub(super) fn last_seen(marked: super::state::Marked, shown: name_marks::Shown) -> Self {
        let hint = |on: bool, mark: &str| {
            on.then(|| tr!("history.table.lastSeen", mark = label(mark)).into())
        };
        Self {
            invalid: hint(
                shown.signature && marked.invalid,
                "processes.marks.invalidHint",
            ),
            x86: hint(shown.x86 && marked.x86, "processes.marks.x86Hint"),
            unsigned: hint(
                shown.signature && marked.unsigned,
                "processes.marks.unsignedHint",
            ),
        }
    }
}

/// Whether `process` runs the program at `path`, however the two are cased.
fn runs(process: &argus_core::ProcessRow, path: &str) -> bool {
    process.path.as_deref().is_some_and(|own| {
        own.eq_ignore_ascii_case(path)
            || (!path.is_ascii() && own.to_lowercase() == path.to_lowercase())
    })
}

impl Desktop {
    /// The marks after the name of the observed program: of its instances
    /// running now, which are told by their path and not mistaken for others
    /// of the name; without one, of the name as last seen.
    pub(in crate::frontend::pages) fn watched_marks(
        &self,
        watch: &argus_core::watch::WatchView,
    ) -> Vec<gpui_kit::gpui::Stateful<Div>> {
        let shown = name_marks::Shown::load(&self.prefs);
        let program = watch.program.as_ref().map(|p| p.display_path.as_str());
        let mut running = self
            .snapshot
            .iter()
            .flat_map(|snapshot| &snapshot.processes)
            .filter(|process| match program {
                Some(program) => runs(process, program),
                None => process.pid == watch.pid && process.create_time == watch.create_time,
            })
            .peekable();
        let hints = if running.peek().is_some() {
            MarkHints::live(running, shown)
        } else {
            MarkHints::last_seen(self.perf.history.kinds.marked(&watch.name), shown)
        };
        mark_elements(&hints, &watch.name, self.nav.palette)
    }
}

#[cfg(test)]
mod tests {
    use super::runs;
    use argus_core::ProcessRow;

    #[test]
    fn a_program_is_told_by_its_path_not_its_name() {
        let process = |path: Option<&str>| ProcessRow {
            name: "app.exe".into(),
            path: path.map(Into::into),
            ..Default::default()
        };
        let program = r"C:\Contoso\App.exe";
        assert!(runs(&process(Some(r"c:\contoso\app.exe")), program));
        assert!(!runs(&process(Some(r"C:\Fabrikam\App.exe")), program));
        assert!(!runs(&process(None), program));
        assert!(runs(&process(Some(r"C:\ÉTÉ\app.exe")), r"C:\été\app.exe"));
    }
}
