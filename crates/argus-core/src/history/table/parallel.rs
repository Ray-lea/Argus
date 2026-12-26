//! A multi-day table query with helper threads: they load and fold the
//! days ahead, at most `WINDOW_CAP` days past the one the query is adding,
//! so that only a few days' indexes and folded tables are held at once.
use super::prepared::{MAX_PREPARED_TABLE_BYTES, PreparedDayTable, prepare_day_table};
use super::*;
use std::sync::Condvar;
use std::sync::atomic::{AtomicUsize, Ordering};

const WINDOW_CAP: usize = 6;

type Loaded = Option<(i64, PathBuf, Arc<Index>, Option<PreparedDayTable>)>;
/// (days added, days loaded, a thread panicked)
type Progress = (Mutex<(usize, Vec<bool>, bool)>, Condvar);

/// Every thread holds one: a panic wakes and stops the others, so it
/// reaches the caller through `thread::scope` instead of leaving them
/// waiting on `progress` for a day that never comes.
struct StopOthersOnPanic<'a> {
    progress: &'a Progress,
    next: &'a AtomicUsize,
    n: usize,
}

impl Drop for StopOthersOnPanic<'_> {
    fn drop(&mut self) {
        if std::thread::panicking() {
            self.next.store(self.n, Ordering::Relaxed);
            let (lock, cv) = self.progress;
            lock.lock().unwrap_or_else(|err| err.into_inner()).2 = true;
            cv.notify_all();
        }
    }
}

/// Adds the days `entries` to `q`; `false` when `q` ran out of room.
pub(super) fn fold_days(q: &mut TableQuery<'_>, entries: &[DayEntry]) -> bool {
    let (binning, keys, only) = (q.binning(), q.trend_keys, q.only);
    let n = entries.len();
    let budget = AtomicUsize::new(0);
    let next = AtomicUsize::new(0);
    let progress: Progress = (Mutex::new((0usize, vec![false; n], false)), Condvar::new());
    let results: Vec<Mutex<Loaded>> = (0..n).map(|_| Mutex::new(None)).collect();
    let helpers = n.min(4).saturating_sub(1).max(1);
    // Stops the helpers once the query gives up.
    let stop = || {
        next.store(n, Ordering::Relaxed);
        let (lock, cv) = &progress;
        lock.lock().unwrap_or_else(|err| err.into_inner()).0 = n;
        cv.notify_all();
    };

    let worker = || {
        let _stop = StopOthersOnPanic {
            progress: &progress,
            next: &next,
            n,
        };
        loop {
            let k = next.fetch_add(1, Ordering::Relaxed);
            let Some(e) = entries.get(k) else {
                break;
            };
            {
                let (lock, cv) = &progress;
                let mut st = lock.lock().unwrap_or_else(|err| err.into_inner());
                while k >= st.0 + WINDOW_CAP && !st.2 {
                    #[cfg(test)]
                    note_test_window_wait(&e.path);
                    st = cv.wait(st).unwrap_or_else(|err| err.into_inner());
                }
                if st.2 {
                    break;
                }
            }
            #[cfg(test)]
            panic_if_test_hooked(&e.path, false);
            let loaded = index_entry(e).map(|idx| {
                let prep = (budget.load(Ordering::Relaxed) < MAX_PREPARED_TABLE_BYTES)
                    .then(|| prepare_day_table(binning, keys, only, &e.path, e.day, &idx, &budget))
                    .flatten();
                (e.day, e.path.clone(), idx, prep)
            });
            *results[k].lock().unwrap_or_else(|err| err.into_inner()) = loaded;
            let (lock, cv) = &progress;
            let mut st = lock.lock().unwrap_or_else(|err| err.into_inner());
            st.1[k] = true;
            cv.notify_all();
        }
    };

    std::thread::scope(|s| -> bool {
        for _ in 0..helpers {
            s.spawn(worker);
        }
        let _stop = StopOthersOnPanic {
            progress: &progress,
            next: &next,
            n,
        };
        for k in 0..n {
            {
                let (lock, cv) = &progress;
                let mut st = lock.lock().unwrap_or_else(|err| err.into_inner());
                while !st.1[k] && !st.2 {
                    st = cv.wait(st).unwrap_or_else(|err| err.into_inner());
                }
                if st.2 {
                    // A helper panicked; `thread::scope` raises it again
                    // once the others have stopped.
                    return false;
                }
            }
            #[cfg(test)]
            panic_if_test_hooked(&entries[k].path, true);
            let item = results[k]
                .lock()
                .unwrap_or_else(|err| err.into_inner())
                .take();
            if let Some((day, path, idx, prepared)) = item {
                if let Some(p) = prepared {
                    let bytes = p.budget_bytes();
                    if !q.add_prepared(&idx, p) {
                        stop();
                        return false;
                    }
                    budget.fetch_sub(bytes, Ordering::Relaxed);
                } else {
                    q.day(&path, day, idx);
                    if q.exhausted {
                        stop();
                        return false;
                    }
                }
            }
            let (lock, cv) = &progress;
            let mut st = lock.lock().unwrap_or_else(|err| err.into_inner());
            st.0 = k + 1;
            cv.notify_all();
        }
        true
    })
}

/// Day files whose turn in a parallel table query panics (`true`: in the
/// thread that merges the days, `false`: in a helper that loads them).
#[cfg(test)]
static TEST_TABLE_PANICS: Mutex<Vec<(PathBuf, bool)>> = Mutex::new(Vec::new());

#[cfg(test)]
pub(in crate::history) struct TestTablePanic(PathBuf);

/// Makes parallel table queries panic at `day_path` until the guard drops.
#[cfg(test)]
pub(in crate::history) fn set_test_table_panic(
    day_path: PathBuf,
    in_consumer: bool,
) -> TestTablePanic {
    TEST_TABLE_PANICS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push((day_path.clone(), in_consumer));
    TestTablePanic(day_path)
}

#[cfg(test)]
impl Drop for TestTablePanic {
    fn drop(&mut self) {
        TEST_TABLE_PANICS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .retain(|(p, _)| *p != self.0);
    }
}

/// Directories in which a helper of a parallel table query has waited for the
/// merging thread to catch up.
#[cfg(test)]
static TEST_WINDOW_WAITS: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

#[cfg(test)]
fn note_test_window_wait(day_path: &Path) {
    let Some(dir) = day_path.parent() else {
        return;
    };
    let mut waits = TEST_WINDOW_WAITS.lock().unwrap_or_else(|e| e.into_inner());
    if !waits.iter().any(|d| d == dir) {
        waits.push(dir.to_path_buf());
    }
}

/// A hooked panic in the merging thread waits until a helper waits for it,
/// so the panic always has a helper to stop.
#[cfg(test)]
fn panic_if_test_hooked(day_path: &Path, in_consumer: bool) {
    let hooked = TEST_TABLE_PANICS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .any(|(p, c)| p == day_path && *c == in_consumer);
    if !hooked {
        return;
    }
    if in_consumer && let Some(dir) = day_path.parent() {
        while !TEST_WINDOW_WAITS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .any(|d| d == dir)
        {
            std::thread::yield_now();
        }
    }
    panic!("injected table panic");
}
