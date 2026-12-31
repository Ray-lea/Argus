//! Several process rows picked together (`argus_view_logic::selection`):
//! Ctrl or Shift with a click or an arrow key, and Ctrl+A. What acts on the
//! selected row acts on all of them then: the row menu, Delete, the copies
//! and the details pane.
use super::*;

/// How a click or a key picks process rows besides the selected one.
#[derive(Clone, Debug)]
pub(super) enum Pick {
    /// Ctrl and a click: the row in, or out.
    Toggle(String),
    /// Shift and a click or an arrow key: the rows from the anchor to this
    /// one; with Ctrl as well (true), besides the rows picked.
    Range(String, bool),
    /// Ctrl+A: every row the list shows.
    All,
}

/// How many picked rows a confirmation names before "and N more".
const NAMED: usize = 3;

fn column_lines<'a>(values: impl Iterator<Item = &'a str>, missing: &str) -> Option<String> {
    let values: Vec<_> = values.collect();
    values
        .iter()
        .any(|value| !value.is_empty() && *value != missing)
        .then(|| values.join("\n"))
}

/// The keys of the rows a pick can take: the list's rows less its headings
/// and windows, which stand for no process.
fn pickable(rows: &[Row]) -> Vec<&str> {
    rows.iter()
        .filter(|row| row.section.is_none() && row.window().is_none())
        .map(|row| row.key.as_str())
        .collect()
}

/// Every process of `rows`, once each: an app's row picked with one of its
/// processes acts on that process once.
pub(super) fn picked_members<'a>(rows: &[&'a Row]) -> Vec<&'a argus_core::ProcessRow> {
    let mut seen = HashSet::new();
    rows.iter()
        .flat_map(|row| row.members())
        .filter(|member| seen.insert((member.pid, member.create_time)))
        .collect()
}

/// The targets' names as a confirmation lists them: the first few, then
/// how many there are in all.
pub(super) fn named<'a>(names: impl ExactSizeIterator<Item = &'a str>) -> String {
    let count = names.len();
    let names = names
        .take(NAMED)
        .collect::<Vec<_>>()
        .join(&label("common.listSeparator"));
    if count > NAMED {
        tr!("processes.selection.names", names = names, count = count)
    } else {
        names
    }
}

impl Desktop {
    /// The process page's selected row.
    pub(super) fn process_focus(&self) -> Option<&str> {
        self.process
            .selected
            .get(&Page::Processes)
            .map(String::as_str)
            .filter(|key| !key.is_empty())
    }

    /// Whether two or more process rows are picked together. Never in the
    /// distribution view (`ProcessView::picks_together`): there what acts on
    /// the picks (Delete, the details pane, the copies) acts on the selected
    /// row alone, should any picks be left.
    pub(super) fn picking(&self) -> bool {
        self.process.view.picks_together() && self.process.picks.holds(self.process_focus())
    }

    /// Whether the row `key` is one of several picked together.
    pub(super) fn is_picked(&self, key: &str) -> bool {
        self.picking() && self.process.picks.contains(key)
    }

    /// The rows picked together, with their places in the list, in its
    /// order; none unless two or more are.
    fn picked_places(&self) -> impl Iterator<Item = (usize, &Row)> {
        self.places_of(self.picked_keys())
    }

    /// The keys of the rows picked together; none unless two or more are.
    pub(super) fn picked_keys(&self) -> &[String] {
        if self.nav.page == Page::Processes && self.picking() {
            self.process.picks.keys()
        } else {
            &[]
        }
    }

    fn places_of<'a>(&'a self, keys: &'a [String]) -> impl Iterator<Item = (usize, &'a Row)> {
        let keys: HashSet<&str> = keys.iter().map(String::as_str).collect();
        self.process
            .rows
            .iter()
            .enumerate()
            .filter(move |(_, row)| row.section.is_none() && keys.contains(row.key.as_str()))
    }

    /// The listed rows among `keys`, in the list's order.
    pub(super) fn rows_of<'a>(&'a self, keys: &'a [String]) -> Vec<&'a Row> {
        self.places_of(keys).map(|(_, row)| row).collect()
    }

    /// The rows picked together, in the list's order; none unless two or
    /// more are.
    pub(super) fn picked_rows(&self) -> Vec<&Row> {
        self.picked_places().map(|(_, row)| row).collect()
    }

    /// Where the rows picked together are in the list, for the table to
    /// draw them selected.
    pub(super) fn picked_indices(&self) -> HashSet<usize> {
        self.picked_places().map(|(index, _)| index).collect()
    }

    /// A plain selection of the process row `key`, or of none: what is
    /// picked with it drops, and the next range starts there.
    pub(super) fn end_picks(&mut self, key: Option<&str>) {
        if key.is_none() || key != self.process_focus() {
            self.process.exited_details = None;
        }
        self.process.picks.select(key);
    }

    /// Picks process rows as `pick` says, and selects the row it leaves
    /// selected. The distribution view picks nothing together: its rows
    /// include programs it draws no block for.
    pub(super) fn pick(&mut self, pick: Pick, window: &mut Window, cx: &mut Context<Self>) {
        if self.nav.page != Page::Processes || !self.process.view.picks_together() {
            return;
        }
        let order = pickable(&self.process.rows);
        // A window is never picked: a pick from one starts afresh.
        if let Pick::Toggle(key) | Pick::Range(key, _) = &pick
            && !order.contains(&key.as_str())
        {
            return;
        }
        let focus = self
            .process_focus()
            .filter(|key| order.contains(key))
            .map(str::to_owned);
        let next = match &pick {
            Pick::Toggle(key) => self.process.picks.toggle(focus.as_deref(), key),
            Pick::Range(key, add) => self
                .process
                .picks
                .range(focus.as_deref(), &order, key, *add),
            Pick::All => self.process.picks.all(focus.as_deref(), &order),
        };
        self.process.details_hold = None;
        self.process.exited_details = None;
        match &next {
            Some(key) => {
                self.process.selected.insert(Page::Processes, key.clone());
            }
            None => {
                self.process.selected.remove(&Page::Processes);
            }
        }
        if let Some(key) = next.filter(|key| Some(key) != focus.as_ref()) {
            self.details_track(&key, window, cx);
        }
    }

    /// Keeps the picks among the rows the list shows now: a search, a fold
    /// or a process that exited takes rows out of the picks, so that what
    /// acts on them acts on what shows picked.
    pub(super) fn follow_picks(&mut self) {
        if self.nav.page != Page::Processes || !self.picking() {
            return;
        }
        let shown: HashSet<&str> = pickable(&self.process.rows).into_iter().collect();
        let focus = self.process_focus().map(str::to_owned);
        if let Some(key) = self
            .process
            .picks
            .retain(focus.as_deref(), |key| shown.contains(key))
            .filter(|key| Some(key) != focus.as_ref())
        {
            self.process.selected.insert(Page::Processes, key);
        }
    }

    /// What a batch over `rows` takes: their processes, how many rows were
    /// picked (which makes its texts speak of the selection) and their names
    /// as a confirmation lists them.
    pub(super) fn selection_args(rows: &[&Row]) -> Value {
        json!({
            "members": picked_members(rows),
            "picked": rows.len(),
            "name": named(rows.iter().map(|row| row.title.as_str())),
        })
    }

    /// The rows' text, one row a line, as `text` gives it; none that has
    /// none.
    fn picked_lines(rows: &[&Row], text: impl Fn(&Row) -> Option<String>) -> String {
        rows.iter()
            .filter_map(|row| text(row))
            .filter(|line| !line.is_empty())
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// The picked rows' details as the pane lists each, a blank line apart.
    fn picked_details(&self, rows: &[&Row]) -> String {
        rows.iter()
            .filter_map(|row| self.row_details_text(row))
            .collect::<Vec<_>>()
            .join("\n\n")
    }

    /// Ctrl+C and Ctrl+Shift+C over the picked rows: their names, a line
    /// each, or their details.
    pub(super) fn copy_picked(
        &mut self,
        details: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let rows = self.picked_rows();
        let text = if !rows.is_empty() {
            if details {
                self.picked_details(&rows)
            } else {
                Self::picked_lines(&rows, |row| Some(row.title.clone()))
            }
        } else if details {
            // The menu or the pane that offered this stays open while the
            // picks follow the list: a picked process that exits leaves one
            // row selected, whose details copy as Ctrl+Shift+C copies them,
            // or none (`follow_picks`). The last single selection can itself
            // have exited. A live row folded into an app still doesn't count.
            self.process_focus()
                .filter(|key| {
                    self.exited_details(key).is_some()
                        || self.process.rows.iter().any(|row| row.key == *key)
                })
                .and_then(|key| self.details_text(key))
                .unwrap_or_default()
        } else {
            String::new()
        };
        if text.is_empty() {
            // Nothing left to copy: the clipboard keeps what it holds.
            self.notify_toast(widgets::ToastKind::Error, label("actions.staleProcess"));
            return;
        }
        let action = if details {
            FrontendAction::CopyAs(text, label("actions.copyWhat.details"))
        } else {
            FrontendAction::Copy(text, "actions.copyWhat.name")
        };
        self.act(action, window, cx);
    }

    /// The menu of the rows picked together: what acts on all of them, and
    /// their copies. `column` is the column the right press was over.
    pub(super) fn selection_menu(&self, column: Option<&'static str>, cx: &App) -> Vec<MenuItem> {
        let rows = self.picked_rows();
        let members = picked_members(&rows);
        let args = Self::selection_args(&rows);
        let identity_ready = members.iter().all(|member| member.create_time.0 >= 0);
        let mut items = vec![
            MenuItem::new(
                tr!("processes.selection.end", count = members.len()),
                FrontendAction::Dialog("end".into(), args.clone()),
            )
            .icon("EndIcon")
            .hint("Del")
            .disabled(!identity_ready)
            .danger(),
            MenuItem::separator(),
        ];
        let cores = self.processor_layout();
        items.extend(Self::batch_items(
            &members,
            &args,
            identity_ready,
            cores.as_ref(),
        ));
        items.push(MenuItem::separator());
        let lines = |text: &dyn Fn(&Row) -> Option<String>| Self::picked_lines(&rows, text);
        let copy = |name: &str, value: String, what: &'static str| {
            let empty = value.is_empty();
            MenuItem::new(label(name), FrontendAction::Copy(value, what)).disabled(empty)
        };
        let pids = members
            .iter()
            .map(|member| member.pid.to_string())
            .collect::<Vec<_>>()
            .join("\n");
        let mut copies = vec![
            copy(
                "processes.column.name.label",
                lines(&|row| Some(row.title.clone())),
                "actions.copyWhat.name",
            )
            .hint("Ctrl+C"),
            copy(
                "processes.column.imageName.label",
                lines(&|row| row.primary_process().map(|p| p.name.to_string())),
                "actions.copyWhat.imageName",
            ),
            copy(
                "processes.column.pid.label",
                pids,
                "processes.menu.copyPidWhat",
            ),
            copy(
                "processes.column.path.label",
                lines(&|row| {
                    row.primary_process()
                        .and_then(|p| p.path.as_deref())
                        .map(str::to_owned)
                }),
                "actions.copyWhat.path",
            ),
        ];
        // The column the right press was over, a picked row a line.
        if let Some(key) = column
            && let Some(cells) = rows
                .iter()
                .map(|row| self.cell_copy(row, key, cx))
                .collect::<Option<Vec<_>>>()
            && let Some((name, _)) = cells.first()
        {
            let value = column_lines(
                cells.iter().map(|(_, value)| value.as_str()),
                &label("format.missing"),
            );
            let disabled = value.is_none();
            list_copy::add_column(&mut copies, name, value.unwrap_or_default(), disabled);
        }
        copies.push(MenuItem::separator());
        // Each row's details are put together only if this is chosen.
        copies.push(
            MenuItem::new(
                label("processes.menu.details"),
                FrontendAction::CopyPicked(true),
            )
            .hint("Ctrl+Shift+C"),
        );
        items.push(
            MenuItem::new(label("common.edit.copy"), FrontendAction::CloseOverlay)
                .icon("CopyIcon")
                .submenu(copies),
        );
        items
    }
}

#[cfg(test)]
mod tests {
    // Named imports keep the glob-imported GPUI `test` macro out of scope.
    use super::{Row, picked_members};
    use argus_core::{ProcessBirthMs, ProcessRow, Snapshot};
    use std::sync::Arc;

    #[test]
    fn copied_column_preserves_missing_cells_and_empty_lines() {
        use super::column_lines;
        let missing = "na";
        assert_eq!(
            column_lines([missing, "9", "", "4", missing].into_iter(), missing).as_deref(),
            Some("na\n9\n\n4\nna")
        );
        assert_eq!(column_lines(["", missing].into_iter(), missing), None);
    }

    #[test]
    fn a_process_picked_with_its_app_acts_once() {
        let snap = Arc::new(Snapshot {
            processes: vec![
                ProcessRow {
                    pid: 1,
                    create_time: ProcessBirthMs(10),
                    name: Arc::from("app.exe"),
                    ..Default::default()
                },
                ProcessRow {
                    pid: 2,
                    create_time: ProcessBirthMs(20),
                    name: Arc::from("app.exe"),
                    ..Default::default()
                },
                ProcessRow {
                    pid: 3,
                    create_time: ProcessBirthMs(30),
                    name: Arc::from("app.exe"),
                    ..Default::default()
                },
            ],
            ..Default::default()
        });
        let app = Row::process_group(
            &snap,
            vec![0, 1],
            crate::frontend::model::GroupKind::App,
            "g:app".into(),
            "App".into(),
            String::new(),
        );
        let child = Row::process(&snap, 1, "2:20".into(), "App".into(), String::new());
        let other = Row::process(&snap, 2, "3:30".into(), "Other".into(), String::new());
        let members = picked_members(&[&app, &child, &other]);
        let pids: Vec<_> = members.iter().map(|m| m.pid).collect();
        assert_eq!(pids, [1, 2, 3]);
    }
}
