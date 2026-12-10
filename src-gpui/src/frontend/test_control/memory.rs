//! Read the owners only on a test inspection, never on a sampler or rendering tick.
use super::*;

fn vector_bytes<T>(v: &Vec<T>) -> usize {
    v.capacity() * size_of::<T>()
}

fn snapshot_memory(
    displayed: Option<&Arc<argus_core::Snapshot>>,
    latest: Option<&Arc<argus_core::Snapshot>>,
) -> Value {
    let shared = displayed
        .zip(latest)
        .is_some_and(|(a, b)| Arc::ptr_eq(a, b));
    let mut snapshots = 0;
    let (mut rows, mut row_bytes, mut other_bytes) = (0, 0, 0);
    for snapshot in displayed.into_iter().chain(latest.filter(|_| !shared)) {
        snapshots += 1;
        rows += snapshot.processes.len();
        row_bytes += vector_bytes(&snapshot.processes);
        other_bytes += vector_bytes(&snapshot.leaks)
            + vector_bytes(&snapshot.sessions)
            + vector_bytes(&snapshot.system.cores)
            + vector_bytes(&snapshot.system.core_kernel)
            + snapshot
                .processes
                .iter()
                .map(|p| vector_bytes(&p.gpu_engines))
                .sum::<usize>();
        let hw = &snapshot.hardware;
        other_bytes += vector_bytes(&hw.core_mhz)
            + vector_bytes(&hw.cpu_idle)
            + vector_bytes(&hw.disks)
            + vector_bytes(&hw.nics)
            + vector_bytes(&hw.gpus)
            + vector_bytes(&hw.npus)
            + vector_bytes(&hw.batteries);
    }
    json!({"uniqueSnapshots":snapshots, "processRows":rows,
        "processRowCapacityBytes":row_bytes, "otherVectorCapacityBytes":other_bytes})
}

impl Desktop {
    pub(super) fn inspect_memory(&self, label: &str, cx: &App) {
        let latest = self.host.latest().0.read().unwrap().clone();
        let memory = json!({
            "event":"ui-memory", "label":label,
            "icons":self.process.icons.borrow().memory_snapshot(cx),
            "metadata":self.host.app().meta.icon_cache_memory(),
            "tables":self.table_memory(cx), "timeline":self.charts.timeline.memory_snapshot(),
            "recentHistory":argus_core::history::recent_memory(&self.host.history_dir().read()),
            "snapshots":snapshot_memory(self.snapshot.as_ref(), latest.as_ref())
        });
        println!("{memory}");
    }
}

#[cfg(test)]
mod tests {
    use super::snapshot_memory;
    use std::sync::Arc;

    #[::core::prelude::v1::test]
    fn duplicate_snapshot_owners_count_the_same_buffer_once() {
        let snapshot = Arc::new(argus_core::Snapshot {
            processes: Vec::with_capacity(15),
            ..Default::default()
        });
        let same = snapshot_memory(Some(&snapshot), Some(&snapshot));
        assert_eq!(same["uniqueSnapshots"], 1);
        assert_eq!(
            same["processRowCapacityBytes"],
            15 * size_of::<argus_core::ProcessRow>()
        );
        let next = Arc::new(argus_core::Snapshot::default());
        assert_eq!(
            snapshot_memory(Some(&snapshot), Some(&next))["uniqueSnapshots"],
            2
        );
    }
}
