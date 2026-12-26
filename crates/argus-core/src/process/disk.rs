//! A process row's disk columns: the counts read by the tracker or by the
//! privileged service (`disk_process`), written into the rows.

use std::collections::HashMap;

use windows::Win32::System::SystemInformation::{GetSystemTimePreciseAsFileTime, GetTickCount64};

use super::ProcessRow;
use crate::disk_process::{DiskCounts, DiskSnapshot, MAX_INTERVAL_MS};
use crate::identity::{ProcessBirthMs, ticks_to_unix_ms};
use crate::util::filetime_ticks;

/// A process's disk columns: over a valid interval its rates, and while the
/// row carries the optional columns' counters, its cumulative counts.
pub fn fill(process: &mut ProcessRow, totals: Option<DiskCounts>, rates: Option<DiskCounts>) {
    process.disk_read = rates.map(|r| r.read);
    process.disk_write = rates.map(|r| r.written);
    let Some(extra) = process.extra.as_mut() else {
        return;
    };
    let requests = rates.and_then(|r| r.operations);
    extra.disk_read_ops = requests.map(|r| r.0);
    extra.disk_write_ops = requests.map(|r| r.1);
    extra.disk_read_total = totals.map(|t| t.read);
    extra.disk_write_total = totals.map(|t| t.written);
    let requests = totals.and_then(|t| t.operations);
    extra.disk_read_ops_total = requests.map(|r| r.0);
    extra.disk_write_ops_total = requests.map(|r| r.1);
}

#[derive(Default)]
pub struct DiskRates {
    previous: Option<DiskSnapshot>,
    /// Each process instance's counts in the latest snapshot and, over a
    /// valid interval, its rates.
    values: HashMap<(u32, ProcessBirthMs), (DiskCounts, Option<DiskCounts>)>,
}

impl DiskRates {
    pub fn apply(&mut self, frame: &DiskSnapshot, processes: &mut [ProcessRow]) {
        // The tick count is system-wide, so the offset maps a snapshot's
        // clock onto the wall clock that creation times use.
        let wall_ms = ticks_to_unix_ms(filetime_ticks(unsafe { GetSystemTimePreciseAsFileTime() }));
        let offset = wall_ms - unsafe { GetTickCount64() } as i64;
        self.apply_with(frame, processes, offset);
    }

    fn apply_with(&mut self, frame: &DiskSnapshot, processes: &mut [ProcessRow], wall_offset: i64) {
        if self
            .previous
            .as_ref()
            .is_none_or(|p| p.sampled_at_ms != frame.sampled_at_ms)
        {
            self.values.clear();
            let reserve = frame.counters.len() + 32;
            if self.values.capacity() > reserve * 2 {
                self.values.shrink_to(reserve);
            }
            let interval = self.previous.as_ref().and_then(|previous| {
                let elapsed = frame.sampled_at_ms.checked_sub(previous.sampled_at_ms)?;
                (1..=MAX_INTERVAL_MS).contains(&elapsed).then(|| {
                    let old: HashMap<_, _> = previous.counts().collect();
                    // The clock is read before each query: a process missing
                    // from the previous snapshot but created after that read
                    // did all of its I/O since. Coarse ticks can only defer
                    // one to the next.
                    let taken = previous.sampled_at_ms as i64 + wall_offset;
                    (old, taken, elapsed as f64)
                })
            });
            for (key, now) in frame.counts() {
                let rates = interval.as_ref().and_then(|(old, taken, elapsed)| {
                    let before = match old.get(&key) {
                        Some(&before) => before,
                        None if key.1.raw() > *taken => DiskCounts {
                            operations: now.operations.map(|_| (0, 0)),
                            ..DiskCounts::default()
                        },
                        None => return None,
                    };
                    now.per_second_since(before, *elapsed)
                });
                self.values.insert(key, (now, rates));
            }
            self.previous = Some(frame.clone());
        }
        for process in processes {
            let value = self.values.get(&(process.pid, process.create_time));
            fill(process, value.map(|v| v.0), value.and_then(|v| v.1));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn processes_get_totals_at_once_and_rates_after_an_interval() {
        let mut rates = DiskRates::default();
        let mut process = ProcessRow {
            pid: 17,
            create_time: ProcessBirthMs::from_raw(10),
            extra: Some(Box::default()),
            ..ProcessRow::default()
        };
        let extra = |process: &ProcessRow| process.extra.clone().unwrap();
        let frame = |ms, read, reads, operations: bool| DiskSnapshot {
            sampled_at_ms: ms,
            counters: vec![(17, ProcessBirthMs::from_raw(10), read, 0)],
            operations: if operations {
                vec![(reads, 0)]
            } else {
                Vec::new()
            },
        };
        rates.apply_with(
            &frame(1000, 4096, 1, true),
            std::slice::from_mut(&mut process),
            0,
        );
        assert_eq!(extra(&process).disk_read_total, Some(4096));
        assert_eq!(extra(&process).disk_read_ops_total, Some(1));
        assert_eq!(extra(&process).disk_write_ops_total, Some(0));
        assert_eq!(
            (process.disk_read, extra(&process).disk_read_ops),
            (None, None)
        );
        rates.apply_with(
            &frame(2000, 12288, 3, true),
            std::slice::from_mut(&mut process),
            0,
        );
        assert_eq!(process.disk_read, Some(8192));
        assert_eq!(extra(&process).disk_read_ops, Some(2));
        assert_eq!(extra(&process).disk_write_ops, Some(0));
        // Without a request count for every process: bytes as before,
        // requests unknown.
        rates.apply_with(
            &frame(3000, 16384, 0, false),
            std::slice::from_mut(&mut process),
            0,
        );
        assert_eq!(process.disk_read, Some(4096));
        assert_eq!(extra(&process).disk_read_total, Some(16384));
        assert_eq!(extra(&process).disk_read_ops, None);
        assert_eq!(extra(&process).disk_read_ops_total, None);
    }

    #[test]
    fn rates_use_source_time_and_reprime_on_pid_reuse_reset_and_gaps() {
        let mut rates = DiskRates::default();
        let mut apply = |ms, created, read, written| {
            let created = ProcessBirthMs::from_raw(created);
            rates.apply_with(
                &DiskSnapshot {
                    sampled_at_ms: ms,
                    counters: vec![(17, created, read, written)],
                    operations: Vec::new(),
                },
                &mut [],
                0,
            );
            rates
                .values
                .get(&(17, created))
                .and_then(|(_, rates)| *rates)
                .map(|rates| (rates.read, rates.written))
        };
        assert_eq!(apply(1000, 10, 5000, 7000), None);
        assert_eq!(apply(3000, 10, 9000, 8000), Some((2000, 500)));
        assert_eq!(apply(3000, 10, 9000, 8000), Some((2000, 500)));
        assert_eq!(apply(4000, 11, 100, 200), None);
        assert_eq!(apply(5000, 11, 100, 200), Some((0, 0)));
        assert_eq!(apply(6000, 11, 0, 0), None);
        assert_eq!(apply(100_000, 11, 8000, 9000), None);
        assert_eq!(apply(99_000, 11, 8000, 9000), None);
    }

    #[test]
    fn processes_started_after_the_previous_snapshot_count_from_zero() {
        let mut rates = DiskRates::default();
        let frame = |ms, counters| DiskSnapshot {
            sampled_at_ms: ms,
            counters,
            operations: Vec::new(),
        };
        let rate = |rates: &DiskRates, key| {
            rates
                .values
                .get(&key)
                .and_then(|(_, rates)| *rates)
                .map(|rates| (rates.read, rates.written))
        };
        let b = ProcessBirthMs::from_raw;
        // Snapshot clock 1000 ms is wall time 5000 ms.
        rates.apply_with(&frame(1000, vec![(17, b(4000), 100, 100)]), &mut [], 4000);
        rates.apply_with(
            &frame(
                3000,
                vec![
                    (17, b(4000), 2100, 100),
                    (18, b(5500), 4096, 0),
                    (19, b(4500), 4096, 0),
                ],
            ),
            &mut [],
            4000,
        );
        assert_eq!(rate(&rates, (17, b(4000))), Some((1000, 0)));
        // Created after the previous snapshot: all of its bytes are new.
        assert_eq!(rate(&rates, (18, b(5500))), Some((2048, 0)));
        // Created before it yet missing from it: no baseline to trust.
        assert_eq!(rate(&rates, (19, b(4500))), None);
    }
}
