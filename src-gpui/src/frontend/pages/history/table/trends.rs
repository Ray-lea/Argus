//! Index the source once and aggregate just the trend lines in the virtual
//! list's visible rows. Group order and instance identity follow the answer.
use super::{HistoryTable, Rc, TableProcess, finite};
use std::collections::HashMap;

pub(super) struct TrendLines {
    source: Rc<HistoryTable>,
    by_name: HashMap<String, Vec<usize>>,
}

impl TrendLines {
    pub(super) fn new(source: Rc<HistoryTable>) -> Self {
        let mut by_name = HashMap::<String, Vec<usize>>::new();
        for (index, process) in source.processes.iter().enumerate() {
            by_name
                .entry(process.name.to_lowercase())
                .or_default()
                .push(index);
        }
        Self { source, by_name }
    }

    pub(super) fn matches(&self, table: &Rc<HistoryTable>) -> bool {
        Rc::ptr_eq(&self.source, table)
    }

    pub(super) fn index_bytes(&self) -> usize {
        use argus_core::diagnostics::memory::Estimate;
        Estimate::map(&self.by_name).bytes
            + self
                .by_name
                .iter()
                .map(|(name, indices)| name.capacity() + Estimate::vector(indices).bytes)
                .sum::<usize>()
    }

    fn rows(&self, name: &str) -> Option<impl DoubleEndedIterator<Item = &TableProcess>> {
        let indices = self.by_name.get(&name.to_lowercase())?;
        Some(indices.iter().map(|&i| &self.source.processes[i]))
    }

    pub(super) fn group(&self, name: &str) -> Option<Vec<Option<f64>>> {
        let mut sum = Vec::new();
        for row in self.rows(name)? {
            if row.trend.len() > sum.len() {
                sum.resize(row.trend.len(), None);
            }
            for (total, value) in sum.iter_mut().zip(&row.trend) {
                if let Some(v) = value.and_then(finite) {
                    *total = Some(total.unwrap_or(0.) + v);
                }
            }
        }
        Some(sum)
    }

    pub(super) fn instance(
        &self,
        name: &str,
        identity: (u32, Option<i64>),
    ) -> Option<Vec<Option<f64>>> {
        let process = self
            .rows(name)?
            .rfind(|p| (p.pid, p.create_time) == identity)?;
        Some(process.trend.iter().map(|v| v.and_then(finite)).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::{HistoryTable, Rc, TableProcess, TrendLines};

    #[test]
    fn groups_keep_gaps_and_instances_do_not_follow_a_recycled_pid() {
        let row = |name: &str, created, trend| TableProcess {
            name: name.to_owned(),
            pid: 23,
            create_time: Some(created),
            trend,
            ..Default::default()
        };
        let table = Rc::new(HistoryTable {
            recorded: 1,
            processes: vec![
                row("App", 1, vec![Some(2.), None, Some(f64::NAN)]),
                row("APP", 2, vec![Some(1.), None, Some(4.), Some(0.)]),
                row("other", 2, vec![Some(42.)]),
            ],
        });
        let lines = TrendLines::new(table.clone());
        assert!(lines.matches(&table));
        assert!(!lines.matches(&Rc::new((*table).clone())));
        assert_eq!(
            lines.group("app").unwrap(),
            [Some(3.), None, Some(4.), Some(0.)]
        );
        assert_eq!(
            lines.instance("app", (23, Some(1))).unwrap(),
            [Some(2.), None, None]
        );
        assert!(lines.instance("app", (23, Some(3))).is_none());
        assert!(lines.group("missing").is_none());
    }
}
