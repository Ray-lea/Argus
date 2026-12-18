//! Copying from the service, startup, connection and event lists as the
//! process list does: Ctrl+C the selection's name, Ctrl+Shift+C its details,
//! and a right press on a cell offers that column's text.
//!
//! These lists have no details pane: their details are the columns the
//! table shows, read through the table so they keep its units and language.
use super::*;

/// Whether `page` copies its details from the table's cells: the lists
/// (`Page::is_list`) but for the process list, which copies its own details
/// (`Desktop::details_text`) and shares only the column copy.
pub(super) fn copies_cells(page: Page) -> bool {
    page.is_list() && page != Page::Processes
}

/// The cells worth copying: text a reader can use, without empty cells or
/// the placeholder for a missing reading.
pub(super) fn cell_lines(cells: Vec<(String, String)>, missing: &str) -> Vec<(String, String)> {
    cells
        .into_iter()
        .filter(|(_, value)| !value.trim().is_empty() && value != missing)
        .collect()
}

/// `lines` as text, each through `field` ("Name: value"), one per line as
/// the process details are.
pub(super) fn lines_text(
    lines: &[(String, String)],
    field: impl Fn(&str, &str) -> String,
) -> String {
    lines
        .iter()
        .map(|(name, value)| field(name, value))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Prefer the existing field when it already copies the displayed cell.
/// A column can differ from the corresponding field on groups and selections.
pub(super) fn add_column(items: &mut Vec<MenuItem>, name: &str, value: String, disabled: bool) {
    // Process rows already have a copy submenu. Window rows have a single
    // title action. Batch menus pass their copy list as it is built.
    let copies = match items
        .iter()
        .position(|item| item.children.iter().any(is_copy))
    {
        Some(index) => &mut items[index].children,
        None => items,
    };
    if copies.iter().any(|item| {
        item.label == name
            && matches!(&item.action, FrontendAction::Copy(text, _) if *text == value)
    }) {
        return;
    }
    let at = copies
        .iter()
        .rposition(is_copy)
        .map_or(copies.len(), |index| index + 1);
    copies.insert(
        at,
        MenuItem::new(
            tr!("processes.menu.copyColumn", column = name),
            FrontendAction::CopyAs(value, tr!("processes.menu.columnWhat", column = name)),
        )
        .disabled(disabled),
    );
}

/// Whether a menu item copies text.
fn is_copy(item: &MenuItem) -> bool {
    matches!(
        item.action,
        FrontendAction::Copy(..) | FrontendAction::CopyAs(..)
    )
}

/// `items` with their copy items and `more` in one "Copy" submenu (`title`),
/// as the process list's menu has it: where the first copy item was, else
/// at the end. A long menu then keeps its height in a short window.
pub(super) fn gather_copies(
    items: Vec<MenuItem>,
    more: Vec<MenuItem>,
    title: String,
) -> Vec<MenuItem> {
    let at = items.iter().position(is_copy);
    let (mut copies, mut rest): (Vec<_>, Vec<_>) = items.into_iter().partition(is_copy);
    for copy in &mut copies {
        // Submenu entries go without the icon the menu gives the submenu.
        copy.icon = None;
    }
    copies.extend(more);
    let at = at.unwrap_or(rest.len());
    rest.insert(
        at,
        MenuItem::new(title, FrontendAction::CloseOverlay)
            .icon("CopyIcon")
            .submenu(copies),
    );
    rest
}

impl Desktop {
    /// The details of `row` on a list that copies its cells: every column
    /// the table shows. None when there is nothing to copy.
    pub(in crate::frontend) fn cells_text(&self, row: &Row, cx: &App) -> Option<String> {
        if !copies_cells(self.nav.page) || row.section.is_some() {
            return None;
        }
        let lines = cell_lines(self.row_cells(row, cx), &label("format.missing"));
        (!lines.is_empty()).then(|| {
            lines_text(&lines, |name, value| {
                tr!("details.copy.field", name = name, value = value)
            })
        })
    }
}

#[cfg(test)]
mod tests {
    // Named imports keep the glob-imported GPUI `test` macro out of scope.
    use super::{
        FrontendAction, MenuItem, Page, add_column, cell_lines, copies_cells, gather_copies,
        lines_text,
    };

    #[test]
    fn copies_gather_in_one_submenu_where_the_first_was() {
        let item = |label: &str, action| MenuItem::new(label, action);
        let copy = |label: &str| {
            item(
                label,
                FrontendAction::Copy("x".into(), "actions.copyWhat.name"),
            )
            .icon("CopyIcon")
        };
        let menu = vec![
            item("start", FrontendAction::CloseOverlay),
            item("open", FrontendAction::CloseOverlay),
            copy("service name"),
            MenuItem::separator(),
            item("delete", FrontendAction::CloseOverlay),
            copy("late copy"),
        ];
        let more = vec![
            item(
                "display name",
                FrontendAction::CopyAs("y".into(), "name".into()),
            ),
            MenuItem::separator(),
            item(
                "details",
                FrontendAction::CopyAs("z".into(), "details".into()),
            ),
        ];
        let menu = gather_copies(menu, more, "Copy".into());
        let labels: Vec<_> = menu.iter().map(|item| item.label.as_str()).collect();
        assert_eq!(labels, ["start", "open", "Copy", "", "delete"]);
        let submenu = &menu[2];
        assert_eq!(submenu.icon, Some("CopyIcon"));
        let children: Vec<_> = submenu
            .children
            .iter()
            .map(|item| item.label.as_str())
            .collect();
        assert_eq!(
            children,
            ["service name", "late copy", "display name", "", "details"]
        );
        assert!(submenu.children.iter().all(|child| child.icon.is_none()));
        // A menu without copies takes the submenu at its end.
        let plain = gather_copies(
            vec![item("a", FrontendAction::CloseOverlay)],
            Vec::new(),
            "Copy".into(),
        );
        assert_eq!(plain.last().map(|item| item.label.as_str()), Some("Copy"));
    }

    fn cell(name: &str, value: &str) -> (String, String) {
        (name.into(), value.into())
    }

    #[test]
    fn only_the_other_lists_copy_their_cells() {
        for page in [Page::Services, Page::Startup, Page::Network, Page::Events] {
            assert!(copies_cells(page));
        }
        for page in [Page::Processes, Page::Performance, Page::History] {
            assert!(!copies_cells(page));
        }
    }

    #[test]
    fn details_leave_out_empty_and_missing_cells() {
        let cells = vec![
            cell("Name", "Dnscache"),
            cell("PID", ""),
            cell("Description", "  "),
            cell("Publisher", "—"),
            cell("Status", "Running"),
        ];
        let lines = cell_lines(cells, "—");
        assert_eq!(lines, [cell("Name", "Dnscache"), cell("Status", "Running")]);
        assert_eq!(
            lines_text(&lines, |name, value| format!("{name}={value}")),
            "Name=Dnscache\nStatus=Running"
        );
        assert_eq!(lines_text(&[], |name, _| name.into()), "");
    }

    #[test]
    fn copy_items_join_the_menu_after_its_last_copy() {
        let item = |action| MenuItem::new("item", action);
        let copy = || item(FrontendAction::Copy("x".into(), "actions.copyWhat.name"));
        let mut menu = vec![
            item(FrontendAction::CloseOverlay),
            copy(),
            item(FrontendAction::CloseOverlay),
            copy(),
            MenuItem::separator(),
            item(FrontendAction::CloseOverlay),
        ];
        add_column(&mut menu, "column", "value".into(), false);
        assert!(matches!(menu[4].action, FrontendAction::CopyAs(..)));
        let mut submenu = vec![
            item(FrontendAction::CloseOverlay),
            item(FrontendAction::CloseOverlay)
                .icon("CopyIcon")
                .submenu(vec![copy()]),
            MenuItem::separator(),
        ];
        add_column(&mut submenu, "column", "value".into(), false);
        assert_eq!(submenu.len(), 3);
        assert!(matches!(
            submenu[1].children[1].action,
            FrontendAction::CopyAs(..)
        ));
    }

    #[test]
    fn matching_column_copies_share_one_action_but_different_values_survive() {
        let mut copies = vec![
            MenuItem::new(
                "field",
                FrontendAction::Copy("a".into(), "actions.copyWhat.name"),
            ),
            MenuItem::separator(),
        ];
        super::add_column(&mut copies, "field", "a".into(), false);
        assert_eq!(copies.len(), 2);
        super::add_column(&mut copies, "field", "b".into(), false);
        super::add_column(&mut copies, "other", "a".into(), false);
        assert_eq!(copies.len(), 4);
        assert!(copies[3].separator);
        assert!(matches!(&copies[1].action, FrontendAction::CopyAs(value, _) if value == "b"));
    }
}
