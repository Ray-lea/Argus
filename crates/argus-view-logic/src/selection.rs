//! Picking several rows of a list: Ctrl and a click adds or removes a row,
//! Shift and a click (or an arrow key) takes the rows from the anchor to it,
//! Ctrl+A takes them all.
//!
//! The list keeps its own selected row (the one the keyboard moves from and
//! the details pane shows); `Picks` holds the rows picked with it, and hands
//! back the row to select after each pick. A plain click or move picks one
//! row again and ends the others.

/// The rows picked together, by key, and where a range starts.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Picks {
    /// Two or more rows in the order they were picked, or none while at most
    /// one row is selected.
    keys: Vec<String>,
    /// Where a range picked with Shift starts: the row last picked without
    /// Shift.
    anchor: Option<String>,
}

impl Picks {
    /// The rows picked, two or more, or none.
    pub fn keys(&self) -> &[String] {
        &self.keys
    }

    /// Whether at most one row is selected.
    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    pub fn len(&self) -> usize {
        self.keys.len()
    }

    pub fn contains(&self, key: &str) -> bool {
        self.keys.iter().any(|picked| picked == key)
    }

    /// Whether `focus`, the list's selected row, is among the picks: a pick
    /// made elsewhere (another page revealing a process) leaves them stale.
    pub fn holds(&self, focus: Option<&str>) -> bool {
        focus.is_some_and(|focus| self.contains(focus))
    }

    /// A plain selection of `key`, or of nothing: the other rows drop, and
    /// the next range starts there.
    pub fn select(&mut self, key: Option<&str>) {
        self.keys.clear();
        self.anchor = key.map(str::to_owned);
    }

    /// What is selected now: the picks, else the selected row `focus`.
    fn current(&self, focus: Option<&str>) -> Vec<String> {
        if self.holds(focus) {
            self.keys.clone()
        } else {
            focus.map(str::to_owned).into_iter().collect()
        }
    }

    /// Keeps `rows` as the picks when there are two or more, and returns the
    /// row to select: `key` while it is picked, else the last one picked.
    fn keep(&mut self, rows: Vec<String>, key: &str) -> Option<String> {
        let focus = if rows.iter().any(|row| row == key) {
            Some(key.to_owned())
        } else {
            rows.last().cloned()
        };
        self.keys = if rows.len() >= 2 { rows } else { Vec::new() };
        focus
    }

    /// Ctrl and a click on `key`: picked if it was not, dropped if it was.
    /// `focus` is the row selected now; returns the row selected after, none
    /// when the last one was dropped.
    pub fn toggle(&mut self, focus: Option<&str>, key: &str) -> Option<String> {
        let mut rows = self.current(focus);
        match rows.iter().position(|row| row == key) {
            Some(at) => {
                rows.remove(at);
            }
            None => rows.push(key.to_owned()),
        }
        self.anchor = Some(key.to_owned());
        self.keep(rows, key)
    }

    /// Shift and a click on `key`, or Shift and an arrow key to it: the rows
    /// of `order` (the list's pickable rows, top to bottom) from the anchor
    /// to `key`, in place of the picks or, with `add` (Ctrl too), besides
    /// them. Without an anchor in the list the range starts at `key`.
    pub fn range(
        &mut self,
        focus: Option<&str>,
        order: &[&str],
        key: &str,
        add: bool,
    ) -> Option<String> {
        let at = |wanted: &str| order.iter().position(|row| *row == wanted);
        let Some(end) = at(key) else {
            return focus.map(str::to_owned);
        };
        let anchor = self
            .anchor
            .clone()
            .or_else(|| focus.map(str::to_owned))
            .filter(|anchor| at(anchor).is_some())
            .unwrap_or_else(|| key.to_owned());
        let start = at(&anchor).unwrap_or(end);
        let span = order[start.min(end)..=start.max(end)].iter().copied();
        let rows = if add {
            let mut rows = self.current(focus);
            let mut seen: std::collections::HashSet<&str> =
                rows.iter().map(String::as_str).collect();
            let additions: Vec<_> = span
                .filter(|key| seen.insert(key))
                .map(str::to_owned)
                .collect();
            rows.extend(additions);
            rows
        } else {
            span.map(str::to_owned).collect()
        };
        self.anchor = Some(anchor);
        self.keep(rows, key)
    }

    /// Ctrl+A: every row of `order`. The selected row stays selected when it
    /// is one of them, else the first one is.
    pub fn all(&mut self, focus: Option<&str>, order: &[&str]) -> Option<String> {
        let key = focus
            .filter(|focus| order.contains(focus))
            .or_else(|| order.first().copied())?;
        if self.anchor.is_none() {
            self.anchor = Some(key.to_owned());
        }
        let rows = order.iter().map(|row| (*row).to_owned()).collect();
        self.keep(rows, key)
    }

    /// Keeps the picks the list still shows (`shown`), after a search, a fold
    /// or a process that exited, and returns the row to select. A single
    /// selection is left to the list, which keeps a selected row it hides.
    pub fn retain(&mut self, focus: Option<&str>, shown: impl Fn(&str) -> bool) -> Option<String> {
        if !self.holds(focus) {
            return focus.map(str::to_owned);
        }
        let rows: Vec<String> = self.keys.iter().filter(|row| shown(row)).cloned().collect();
        if rows.is_empty() {
            // Nothing picked shows: the selected row stays, hidden as a single one.
            self.keys.clear();
            return focus.map(str::to_owned);
        }
        let focus = focus.unwrap_or_default().to_owned();
        self.keep(rows, &focus)
    }
}

#[cfg(test)]
mod tests {
    use super::Picks;

    const ORDER: [&str; 5] = ["a", "b", "c", "d", "e"];

    fn picked(picks: &Picks) -> Vec<&str> {
        picks.keys().iter().map(String::as_str).collect()
    }

    #[test]
    fn ctrl_clicks_add_and_drop_rows() {
        let mut picks = Picks::default();
        picks.select(Some("b"));
        let focus = picks.toggle(Some("b"), "d");
        assert_eq!(focus.as_deref(), Some("d"));
        assert_eq!(picked(&picks), ["b", "d"]);
        let focus = picks.toggle(focus.as_deref(), "a");
        assert_eq!(picked(&picks), ["b", "d", "a"]);
        // Dropping the selected row selects the last one picked.
        let focus = picks.toggle(focus.as_deref(), "a");
        assert_eq!(focus.as_deref(), Some("d"));
        assert_eq!(picked(&picks), ["b", "d"]);
        // Down to one row, it is a single selection again.
        let focus = picks.toggle(focus.as_deref(), "b");
        assert_eq!(focus.as_deref(), Some("d"));
        assert!(picks.is_empty());
        // And dropping that leaves nothing selected.
        assert_eq!(picks.toggle(focus.as_deref(), "d"), None);
        assert!(picks.is_empty());
    }

    #[test]
    fn a_ctrl_click_without_a_selection_picks_one_row() {
        let mut picks = Picks::default();
        assert_eq!(picks.toggle(None, "c").as_deref(), Some("c"));
        assert!(picks.is_empty());
    }

    #[test]
    fn shift_clicks_take_the_rows_from_the_anchor() {
        let mut picks = Picks::default();
        picks.select(Some("b"));
        let focus = picks.range(Some("b"), &ORDER, "d", false);
        assert_eq!(focus.as_deref(), Some("d"));
        assert_eq!(picked(&picks), ["b", "c", "d"]);
        // The anchor stays: a second range replaces the first, upwards too.
        let focus = picks.range(focus.as_deref(), &ORDER, "a", false);
        assert_eq!(focus.as_deref(), Some("a"));
        assert_eq!(picked(&picks), ["a", "b"]);
        // Back to the anchor itself: one row.
        let focus = picks.range(focus.as_deref(), &ORDER, "b", false);
        assert_eq!(focus.as_deref(), Some("b"));
        assert!(picks.is_empty());
    }

    #[test]
    fn ctrl_shift_adds_a_range_to_the_picks() {
        let mut picks = Picks::default();
        picks.select(Some("a"));
        let focus = picks.toggle(Some("a"), "e");
        // The anchor moved to the row Ctrl picked.
        let focus = picks.range(focus.as_deref(), &ORDER, "c", true);
        assert_eq!(focus.as_deref(), Some("c"));
        assert_eq!(picked(&picks), ["a", "e", "c", "d"]);
    }

    #[test]
    fn large_ranges_preserve_anchor_focus_and_insertion_order() {
        let keys: Vec<_> = (0..5000).map(|i| format!("row-{i}")).collect();
        let order: Vec<_> = keys.iter().map(String::as_str).collect();
        let mut picks = Picks::default();
        picks.select(Some(order[4999]));
        let focus = picks.range(Some(order[4999]), &order, order[0], false);
        assert_eq!(focus.as_deref(), Some(order[0]));
        assert_eq!(picked(&picks), order);
        let focus = picks.range(focus.as_deref(), &order, order[2500], false);
        assert_eq!(picked(&picks), order[2500..]);
        assert_eq!(
            picks
                .range(focus.as_deref(), &order, order[0], true)
                .as_deref(),
            Some(order[0])
        );
        assert_eq!(picked(&picks), [&order[2500..], &order[..2500]].concat());
        assert_eq!(picks.anchor.as_deref(), Some(order[4999]));
    }

    #[test]
    fn a_range_without_an_anchor_in_the_list_starts_at_the_row() {
        let mut picks = Picks::default();
        picks.select(Some("gone"));
        assert_eq!(
            picks.range(Some("gone"), &ORDER, "c", false).as_deref(),
            Some("c")
        );
        assert!(picks.is_empty());
        // A row the list does not have changes nothing.
        assert_eq!(
            picks.range(Some("c"), &ORDER, "missing", false).as_deref(),
            Some("c")
        );
    }

    #[test]
    fn select_all_keeps_the_selected_row() {
        let mut picks = Picks::default();
        assert_eq!(picks.all(Some("c"), &ORDER).as_deref(), Some("c"));
        assert_eq!(picked(&picks), ORDER);
        let mut picks = Picks::default();
        assert_eq!(picks.all(None, &ORDER).as_deref(), Some("a"));
        assert_eq!(picks.all(None, &[]), None);
        // One row is no multiple selection.
        let mut picks = Picks::default();
        assert_eq!(picks.all(None, &["a"]).as_deref(), Some("a"));
        assert!(picks.is_empty());
    }

    #[test]
    fn a_plain_selection_ends_the_picks() {
        let mut picks = Picks::default();
        picks.all(Some("a"), &ORDER);
        picks.select(Some("d"));
        assert!(picks.is_empty());
        // The next range starts at the row selected.
        picks.range(Some("d"), &ORDER, "e", false);
        assert_eq!(picked(&picks), ["d", "e"]);
    }

    #[test]
    fn picks_follow_the_rows_the_list_shows() {
        let mut picks = Picks::default();
        let focus = picks.all(Some("c"), &ORDER);
        let shown = |row: &str| row != "c" && row != "e";
        // The selected row went: the last one picked still shown is selected.
        let focus = picks.retain(focus.as_deref(), shown);
        assert_eq!(focus.as_deref(), Some("d"));
        assert_eq!(picked(&picks), ["a", "b", "d"]);
        let focus = picks.retain(focus.as_deref(), |row| row == "b");
        assert_eq!(focus.as_deref(), Some("b"));
        assert!(picks.is_empty());
        // A single selection the list hides stays selected.
        assert_eq!(picks.retain(Some("b"), |_| false).as_deref(), Some("b"));
    }

    #[test]
    fn picks_no_row_shows_leave_the_selected_row() {
        let mut picks = Picks::default();
        let focus = picks.all(Some("b"), &ORDER);
        assert_eq!(
            picks.retain(focus.as_deref(), |_| false).as_deref(),
            Some("b")
        );
        assert!(picks.is_empty());
    }

    #[test]
    fn stale_picks_do_not_count() {
        let mut picks = Picks::default();
        picks.all(Some("a"), &ORDER);
        // Another page selected a row that is not picked.
        assert!(!picks.holds(Some("z")));
        assert_eq!(picks.toggle(Some("z"), "a").as_deref(), Some("a"));
        assert_eq!(picked(&picks), ["z", "a"]);
    }
}
