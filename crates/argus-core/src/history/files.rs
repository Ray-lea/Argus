//! Where the day files are: their names, the days a folder holds, opening
//! and reading them within bounds, and clearing them.
use super::*;
use std::time::{Duration, Instant};

pub(super) fn day_path(dir: &Path, day: i64) -> PathBuf {
    dir.join(format!("{}.hist", day_name(day)))
}

/// `YYYY-MM-DD` of a day number (days since the Unix epoch), proleptic Gregorian.
fn day_name(day: i64) -> String {
    // Howard Hinnant's civil_from_days.
    let z = day + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

/// Day number of a `YYYY-MM-DD` name (the inverse of `day_name`).
/// The day a file in the history folder holds, if it is a day file.
pub(super) fn day_of(file_name: &OsStr) -> Option<i64> {
    day_number(file_name.to_str()?.strip_suffix(".hist")?)
}

pub(super) const TAIL_EXTS: [&str; 2] = ["tail", "tail1"];
pub(super) const BAD_TAIL_EXTS: [&str; 2] = ["tail.bad", "tail1.bad"];

pub(super) fn tail_path_gen(hist_path: &Path, generation: usize) -> PathBuf {
    hist_path.with_extension(TAIL_EXTS[generation & 1])
}

pub(super) fn bad_tail_path_gen(hist_path: &Path, generation: usize) -> PathBuf {
    hist_path.with_extension(BAD_TAIL_EXTS[generation & 1])
}

pub(super) fn owned_day(name: &OsStr) -> Option<i64> {
    let text = name.to_str()?;
    day_of(name).or_else(|| {
        day_number(
            text.strip_suffix(".proc")
                .or_else(|| text.strip_suffix(".roll"))
                .or_else(|| text.strip_suffix(".idx"))
                .or_else(|| text.strip_suffix(".tail"))
                .or_else(|| text.strip_suffix(".tail1"))
                .or_else(|| text.strip_suffix(".tail.bad"))
                .or_else(|| text.strip_suffix(".tail1.bad"))
                .or_else(|| text.strip_suffix(".measure"))
                .or_else(|| text.strip_suffix(".traffic"))
                .or_else(|| text.strip_suffix(".traffic-tmp"))
                .or_else(|| text.strip_suffix(".merge-tmp"))?,
        )
    })
}

pub(super) fn day_number(name: &str) -> Option<i64> {
    if name.len() != 10
        || name.as_bytes()[4] != b'-'
        || name.as_bytes()[7] != b'-'
        || !name
            .bytes()
            .enumerate()
            .all(|(i, b)| matches!(i, 4 | 7) || b.is_ascii_digit())
    {
        return None;
    }
    let mut it = name.split('-');
    let (y, m, d): (i64, i64, i64) = (
        it.next()?.parse().ok()?,
        it.next()?.parse().ok()?,
        it.next()?.parse().ok()?,
    );
    if it.next().is_some() || !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    // Howard Hinnant's days_from_civil.
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = if m > 2 { m - 3 } else { m + 9 };
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let day = era * 146_097 + doe - 719_468;
    (day_name(day) == name).then_some(day)
}

static PENDING_CLOSES: LazyLock<Mutex<HashMap<PathBuf, Vec<std::sync::mpsc::Receiver<()>>>>> =
    LazyLock::new(Default::default);

/// Registers an abandoned background worker's handle-drop signal so a subsequent
/// `clear(dir)` waits until all open `.hist`/`.proc`/`.roll` handles are closed.
pub(super) fn register_pending_close(dir: &Path, rx: std::sync::mpsc::Receiver<()>) {
    let mut map = PENDING_CLOSES.lock().unwrap_or_else(|e| e.into_inner());
    map.retain(|_, list| {
        list.retain(|r| matches!(r.try_recv(), Err(std::sync::mpsc::TryRecvError::Empty)));
        !list.is_empty()
    });
    map.entry(dir.to_path_buf()).or_default().push(rx);
}

/// How long `clear` waits for background writers that still hold files in the folder.
const CLEAR_WAIT: Duration = Duration::from_secs(5);

#[cfg(test)]
thread_local! {
    static TEST_CLEAR_WAIT: std::cell::Cell<Option<Duration>> = const { std::cell::Cell::new(None) };
}

/// Shortens the wait of `clear` on this thread (tests whose worker is held on purpose).
#[cfg(test)]
pub(super) fn set_clear_wait_for_test(wait: Option<Duration>) {
    TEST_CLEAR_WAIT.with(|w| w.set(wait));
}

fn clear_wait() -> Duration {
    #[cfg(test)]
    if let Some(wait) = TEST_CLEAR_WAIT.with(std::cell::Cell::get) {
        return wait;
    }
    CLEAR_WAIT
}

/// Waits, at most `budget` in total, until every background worker registered for `dir` has
/// closed its files. Workers still busy after that stay registered for the next attempt.
pub(super) fn await_pending_closes(dir: &Path, budget: Duration) -> io::Result<()> {
    let pending = PENDING_CLOSES
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(dir);
    let Some(list) = pending else {
        return Ok(());
    };
    let deadline = Instant::now() + budget;
    let mut busy = Vec::new();
    for rx in list {
        let left = deadline.saturating_duration_since(Instant::now());
        if let Err(std::sync::mpsc::RecvTimeoutError::Timeout) = rx.recv_timeout(left) {
            busy.push(rx);
        }
    }
    if busy.is_empty() {
        return Ok(());
    }
    PENDING_CLOSES
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .entry(dir.to_path_buf())
        .or_default()
        .extend(busy);
    Err(io::Error::new(
        io::ErrorKind::TimedOut,
        "history files are still being written in the background",
    ))
}

/// Deletes every day file in the folder. Nothing may be recording into it
/// (`HistoryRecorder::clear` closes its file first). Fails with `TimedOut`, deleting nothing,
/// when a background writer of the folder is still busy after a few seconds (a stalled disk).
pub fn clear(dir: &Path) -> io::Result<()> {
    await_pending_closes(dir, clear_wait())?;
    forget(dir);
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    let _lease = maintenance::directory_lease(dir)?;
    for entry in entries {
        let entry = entry?;
        if owned_day(&entry.file_name()).is_some() {
            fs::remove_file(entry.path())?;
        }
    }
    Ok(())
}

fn tail_gen_of(file_name: &OsStr) -> Option<(i64, usize)> {
    let text = file_name.to_str()?;
    if let Some(stem) = text.strip_suffix(".tail") {
        day_number(stem).map(|d| (d, 0))
    } else if let Some(stem) = text.strip_suffix(".tail1") {
        day_number(stem).map(|d| (d, 1))
    } else {
        None
    }
}

pub(super) fn stat_tails(hist_path: &Path) -> [(u64, Option<SystemTime>); 2] {
    std::array::from_fn(|g| match metadata(tail_path_gen(hist_path, g)) {
        Ok(tm) => (tm.len(), tm.modified().ok()),
        Err(_) => (0, None),
    })
}

#[derive(Clone)]
pub(super) struct DayEntry {
    pub(super) day: i64,
    pub(super) path: PathBuf,
    pub(super) len: u64,
    pub(super) modified: Option<SystemTime>,
    pub(super) created: Option<SystemTime>,
    pub(super) tails: [(u64, Option<SystemTime>); 2],
}

/// Lists day files in `[min_day..=max_day]` oldest-first along with their file
/// and `.tail` / `.tail1` metadata taken directly from `DirEntry::metadata()`.
pub(super) fn day_entries_in(dir: &Path, min_day: i64, max_day: i64) -> Vec<DayEntry> {
    if min_day > max_day {
        return Vec::new();
    }
    #[cfg(test)]
    if let Some(day) = test_files::day(dir) {
        if !(min_day..=max_day).contains(&day) {
            return Vec::new();
        }
        let path = day_path(dir, day);
        let Some(meta) = history_read(&path, metadata(&path)) else {
            return Vec::new();
        };
        let tails = stat_tails(&path);
        return vec![DayEntry {
            day,
            path,
            len: meta.len(),
            modified: meta.modified().ok(),
            created: meta.created().ok(),
            tails,
        }];
    }
    let mut entries = Vec::new();
    let mut tails: quant::FastMap<i64, [(u64, Option<SystemTime>); 2]> = quant::FastMap::default();
    if let Ok(rd) = fs::read_dir(dir) {
        for e in rd.flatten() {
            let fname = e.file_name();
            if let Some(day) = day_of(&fname) {
                if !(min_day..=max_day).contains(&day) {
                    continue;
                }
                let path = e.path();
                let Some(meta) = history_read(&path, e.metadata()) else {
                    continue;
                };
                entries.push(DayEntry {
                    day,
                    path,
                    len: meta.len(),
                    modified: meta.modified().ok(),
                    created: meta.created().ok(),
                    tails: [(0, None); 2],
                });
            } else if let Some((day, g)) = tail_gen_of(&fname)
                && (min_day..=max_day).contains(&day)
                && let Ok(tm) = e.metadata()
            {
                tails.entry(day).or_insert([(0, None); 2])[g] = (tm.len(), tm.modified().ok());
            }
        }
    }
    for entry in &mut entries {
        if let Some(&tpair) = tails.get(&entry.day) {
            entry.tails = tpair;
        }
    }
    entries.sort_unstable_by_key(|e| e.day);
    // On NTFS, `DirEntry::metadata()` gives the directory entry's size, which lags while a
    // writer still has the file open. The open day and the newest one (with their `.tail`
    // files) are read again from the file itself.
    let active_day = live(dir).open_day;
    let last_idx = entries.len().checked_sub(1);
    for (i, entry) in entries.iter_mut().enumerate() {
        if Some(entry.day) == active_day || Some(i) == last_idx {
            if let Some(fresh) = history_read(&entry.path, metadata(&entry.path)) {
                entry.len = fresh.len();
                entry.modified = fresh.modified().ok();
                entry.created = fresh.created().ok();
            }
            entry.tails = stat_tails(&entry.path);
        }
    }
    entries
}

/// Day files in the folder, oldest first.
pub(super) fn days(dir: &Path) -> Vec<i64> {
    #[cfg(test)]
    if let Some(day) = test_files::day(dir) {
        return vec![day];
    }
    let mut days: Vec<i64> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| day_of(&e.file_name()))
        .collect();
    days.sort_unstable();
    days
}

pub(super) fn open_writable(path: &Path) -> io::Result<File> {
    #[cfg(test)]
    if let Some(file) = test_files::open(path, true) {
        return file;
    }
    let mut opts = OpenOptions::new();
    opts.create(true).read(true).write(true).truncate(false);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // One writer per file. Readers remain available throughout recording.
        opts.share_mode(1);
    }
    let file = opts.open(path)?;
    #[cfg(test)]
    let file = File::Disk(file);
    Ok(file)
}

pub(super) fn open_writable_create_new(path: &Path) -> io::Result<File> {
    #[cfg(test)]
    if let Some(file) = test_files::create_new(path) {
        return file;
    }
    let mut opts = OpenOptions::new();
    opts.create_new(true).read(true).write(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        opts.share_mode(1);
    }
    let file = opts.open(path)?;
    #[cfg(test)]
    let file = File::Disk(file);
    Ok(file)
}

pub(super) fn history_read<T>(path: &Path, result: io::Result<T>) -> Option<T> {
    result
        .inspect_err(|error| {
            if !matches!(
                error.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::UnexpectedEof
            ) {
                crate::diagnostics::file_failure("history read", path, error);
            }
        })
        .ok()
}

pub(super) fn read_bounded(file: &mut File) -> io::Result<Vec<u8>> {
    read_bounded_with(file, MAX_FILE_BYTES)
}

pub(super) fn read_tail_bounded(file: &mut File) -> io::Result<Vec<u8>> {
    read_bounded_with(file, lz::MAX_TAIL_FILE_BYTES)
}

fn read_bounded_with(file: &mut File, limit: usize) -> io::Result<Vec<u8>> {
    let len = file.metadata()?.len();
    if len > limit as u64 {
        return Err(invalid());
    }
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(len as usize)
        .map_err(|_| io::Error::from(io::ErrorKind::OutOfMemory))?;
    bytes.resize(len as usize, 0);
    file.read_exact(&mut bytes)?;
    Ok(bytes)
}
pub(super) fn read_slice(path: &Path, offset: u64, len: usize) -> Option<Vec<u8>> {
    if len > MAX_FILE_BYTES {
        return None;
    }
    let mut f = history_read(path, File::open(path))?;
    read_slice_from_open(&mut f, path, offset, len)
}

pub(super) fn read_slice_from_open(
    f: &mut File,
    path: &Path,
    offset: u64,
    len: usize,
) -> Option<Vec<u8>> {
    if len > MAX_FILE_BYTES {
        return None;
    }
    if offset.checked_add(len as u64)? > f.metadata().ok()?.len() {
        return None;
    }
    f.seek(SeekFrom::Start(offset)).ok()?;
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(len).ok()?;
    bytes.resize(len, 0);
    history_read(path, f.read_exact(&mut bytes))?;
    Some(bytes)
}

/// Reads up to `want_len` bytes starting at `offset`, clamping to EOF so a
/// truncated `.proc` sidecar still yields intact earlier frames in the chunk.
pub(super) fn read_slice_clamped(path: &Path, offset: u64, want_len: usize) -> Option<Vec<u8>> {
    let mut f = history_read(path, File::open(path))?;
    read_slice_clamped_from_open(&mut f, path, offset, want_len)
}

pub(super) fn read_slice_clamped_from_open(
    f: &mut File,
    path: &Path,
    offset: u64,
    want_len: usize,
) -> Option<Vec<u8>> {
    let file_len = f.metadata().ok()?.len();
    if offset >= file_len {
        return None;
    }
    let avail = usize::try_from((file_len - offset).min(want_len as u64)).ok()?;
    if avail == 0 || avail > MAX_FILE_BYTES {
        return None;
    }
    f.seek(SeekFrom::Start(offset)).ok()?;
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(avail).ok()?;
    bytes.resize(avail, 0);
    history_read(path, f.read_exact(&mut bytes))?;
    Some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::tests::{proc, snapshot, temp_dir};

    #[test]
    fn day_names_round_trip() {
        for day in [0, 19_000, 20_737, -1, 11_016] {
            assert_eq!(day_number(&day_name(day)), Some(day));
        }
        assert_eq!(day_name(20_737), "2026-10-11");
    }

    #[test]
    fn clears_and_records_afresh() {
        let dir = temp_dir("clear");
        let base = 20_737 * DAY_MS;
        let mut rec = HistoryRecorder::new(dir.clone());
        for i in 0..11 {
            rec.record(&snapshot(
                base + i * 1000,
                5.0,
                vec![proc(1, "a.exe", 1.0, 1 << 20)],
            ));
        }
        assert!(usage(&dir).bytes > 0);
        rec.clear().unwrap();
        assert!(days(&dir).is_empty());
        let cleared = usage(&dir);
        assert_eq!((cleared.days, cleared.bytes, cleared.first), (0, 0, None));
        assert!(cleared.estimate.bytes_per_day > 0);
        for i in 20..31 {
            rec.record(&snapshot(
                base + i * 1000,
                6.0,
                vec![proc(2, "b.exe", 1.0, 1 << 20)],
            ));
        }
        drop(rec);
        // A new file with its own name table.
        let m = frame(&dir, base + 20_000).unwrap();
        assert_eq!(m.processes[0].name, "b.exe");
        assert_eq!(usage(&dir).first, Some(base + 20_000));
        clear(&dir).unwrap();
        assert!(days(&dir).is_empty());
        let _ = fs::remove_dir_all(&dir);
    }
}
