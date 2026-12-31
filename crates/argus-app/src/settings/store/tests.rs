//! Saves made off the interface thread: order, saves from older copies, and
//! what is still unsaved as the process ends.

use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};
use std::time::Duration;

use super::super::{Settings, Theme};
use super::SettingsStore;

fn scratch() -> PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let directory = std::env::temp_dir().join(format!(
        "argus-settings-store-{}-{id}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    ));
    std::fs::create_dir(&directory).unwrap();
    directory
}

fn on_disk(path: &Path) -> Settings {
    SettingsStore::load(path.to_path_buf()).get()
}

/// An `update` that stops after copying the settings, until released:
/// stands for a save that takes long to reach the disk.
fn held_update(
    store: &Arc<SettingsStore>,
    f: impl FnOnce(&mut Settings) + Send + 'static,
) -> (
    mpsc::Sender<()>,
    std::thread::JoinHandle<std::io::Result<Settings>>,
) {
    let (entered, has_entered) = mpsc::channel();
    let (release, gate) = mpsc::channel::<()>();
    let saver = std::thread::spawn({
        let store = store.clone();
        move || {
            store.update(|settings| {
                f(settings);
                entered.send(()).unwrap();
                gate.recv().unwrap();
            })
        }
    });
    has_entered.recv_timeout(Duration::from_secs(5)).unwrap();
    (release, saver)
}

/// The portable cleanup removes the data folder while the interface still
/// runs: neither a save in progress nor a later one brings it back.
#[test]
fn a_retired_store_waits_for_the_save_in_progress_and_writes_no_more() {
    let directory = scratch();
    let path = directory.join("data").join("settings.json");
    let store = Arc::new(SettingsStore::load(path.clone()));
    let (release, saver) = held_update(&store, |s| s.theme = Theme::Dark);
    let (retired, has_retired) = mpsc::channel();
    let cleanup = std::thread::spawn({
        let store = store.clone();
        move || {
            store.retire();
            retired.send(()).unwrap();
        }
    });
    assert!(
        has_retired
            .recv_timeout(Duration::from_millis(200))
            .is_err(),
        "the save in progress still writes"
    );
    release.send(()).unwrap();
    saver.join().unwrap().unwrap();
    cleanup.join().unwrap();
    std::fs::remove_dir_all(path.parent().unwrap()).unwrap();

    let change = store.change(|s| s.theme = Theme::Light);
    store.save(&change).unwrap();
    store.update(|s| s.tray_card = !s.tray_card).unwrap();
    store.flush().unwrap();
    assert!(!path.parent().unwrap().exists());
    assert_eq!(store.get().theme, Theme::Light, "it holds for this run");
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn a_change_shows_at_once_and_reaches_the_file_when_saved() {
    let directory = scratch();
    let path = directory.join("settings.json");
    let store = SettingsStore::load(path.clone());
    let unsaved = store.change(|s| s.theme = Theme::Light);
    assert_eq!(store.get().theme, Theme::Light);
    assert!(!path.exists());
    store.save(&unsaved).unwrap();
    assert_eq!(on_disk(&path).theme, Theme::Light);
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn saves_run_in_any_order_end_with_the_later_change() {
    let directory = scratch();
    let path = directory.join("settings.json");
    let store = SettingsStore::load(path.clone());
    let first = store.change(|s| s.theme = Theme::Light);
    let second = store.change(|s| s.theme = Theme::Dark);
    // The later save runs first and writes both changes; the earlier one
    // then finds the file holding it and writes nothing older.
    store.save(&second).unwrap();
    std::fs::remove_file(&path).unwrap();
    store.save(&first).unwrap();
    assert!(!path.exists());
    store.save(&second).unwrap();
    assert!(!path.exists());
    // In order, the last write holds the last change too.
    let third = store.change(|s| s.theme = Theme::Light);
    let fourth = store.change(|s| s.onboarding = 3);
    store.save(&third).unwrap();
    store.save(&fourth).unwrap();
    let saved = on_disk(&path);
    assert_eq!((saved.theme, saved.onboarding), (Theme::Light, 3));
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn a_save_from_an_older_copy_keeps_changes_made_meanwhile() {
    let directory = scratch();
    let path = directory.join("settings.json");
    let store = Arc::new(SettingsStore::load(path.clone()));
    // A background command's save copies the settings, then the interface
    // changes another one, and the same one, before that save is done.
    let (release, saver) = held_update(&store, |s| {
        s.close_to_tray = false;
        s.onboarding = 1;
    });
    let theme = store.change(|s| s.theme = Theme::Light);
    let onboarding = store.change(|s| s.onboarding = 2);
    release.send(()).unwrap();
    let returned = saver.join().unwrap().unwrap();
    let now = store.get();
    assert_eq!(
        (now.theme, now.onboarding, now.close_to_tray),
        (Theme::Light, 2, false)
    );
    assert_eq!(returned.theme, Theme::Light);
    // The file got the older copy; the changes' own saves follow it.
    assert_eq!(on_disk(&path).theme, Theme::System);
    store.save(&theme).unwrap();
    store.save(&onboarding).unwrap();
    let saved = on_disk(&path);
    assert_eq!(
        (saved.theme, saved.onboarding, saved.close_to_tray),
        (Theme::Light, 2, false)
    );
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn changes_do_not_wait_for_a_save_in_progress() {
    let directory = scratch();
    let store = Arc::new(SettingsStore::load(directory.join("settings.json")));
    let (release, saver) = held_update(&store, |s| s.onboarding = 1);
    let (done, finished) = mpsc::channel();
    std::thread::spawn({
        let store = store.clone();
        move || {
            let _unsaved = store.change(|s| s.theme = Theme::Dark);
            store.amend(|s| s.whats_new = false);
            done.send(store.get()).unwrap();
        }
    });
    let seen = finished.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!((seen.theme, seen.whats_new), (Theme::Dark, false));
    release.send(()).unwrap();
    saver.join().unwrap().unwrap();
    let now = store.get();
    assert_eq!(
        (now.theme, now.whats_new, now.onboarding),
        (Theme::Dark, false, 1)
    );
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn a_failed_save_keeps_the_change_for_the_next_save() {
    let directory = scratch();
    // A folder where the file should be: every write fails.
    let blocked = directory.join("blocked");
    std::fs::create_dir(&blocked).unwrap();
    let store = SettingsStore::holding(blocked.clone(), Settings::default());
    let unsaved = store.change(|s| s.theme = Theme::Light);
    assert!(store.save(&unsaved).is_err());
    assert_eq!(store.get().theme, Theme::Light);
    assert!(store.flush().is_err());
    // Once the file can be written, the next save takes the change along.
    std::fs::remove_dir(&blocked).unwrap();
    store.update(|s| s.onboarding = 1).unwrap();
    let saved = on_disk(&blocked);
    assert_eq!((saved.theme, saved.onboarding), (Theme::Light, 1));
    assert!(store.save(&unsaved).is_ok());
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn flushing_at_exit_writes_what_is_unsaved_after_a_save_in_progress() {
    let directory = scratch();
    let path = directory.join("settings.json");
    let store = Arc::new(SettingsStore::load(path.clone()));
    // Nothing changed: nothing written.
    store.flush().unwrap();
    assert!(!path.exists());
    // A save in progress and a change whose own save never ran (the
    // process ends first): the flush waits for the one and writes the other.
    let (release, saver) = held_update(&store, |s| s.onboarding = 1);
    let _never_saved = store.change(|s| s.theme = Theme::Light);
    let flusher = std::thread::spawn({
        let store = store.clone();
        move || store.flush()
    });
    std::thread::sleep(Duration::from_millis(50));
    assert!(!flusher.is_finished());
    release.send(()).unwrap();
    saver.join().unwrap().unwrap();
    flusher.join().unwrap().unwrap();
    let saved = on_disk(&path);
    assert_eq!((saved.theme, saved.onboarding), (Theme::Light, 1));
    std::fs::remove_dir_all(directory).unwrap();
}

/// Opens `path` the way a backup or sync program may hold it: shared with
/// no one, so that it can be neither read nor replaced until closed.
#[cfg(windows)]
fn held_open(path: &Path) -> std::fs::File {
    use std::os::windows::fs::OpenOptionsExt;
    std::fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(path)
        .unwrap()
}

/// Another program holds the file through the whole start: the settings are
/// the defaults, and no save of this run writes over the file, not even once
/// it is free. Each fails with the error the start met; a change made in
/// memory stays there for the run.
#[cfg(windows)]
#[test]
fn a_file_unread_at_start_is_not_written_in_that_run() {
    const ERROR_SHARING_VIOLATION: i32 = 32;
    let directory = scratch();
    let path = directory.join("settings.json");
    let before = br#"{"history":false,"closeToTray":false,"theme":"light"}"#;
    std::fs::write(&path, before).unwrap();
    let held = held_open(&path);
    let store = SettingsStore::load_waiting(path.clone(), Duration::ZERO);
    assert!(store.unread() && store.start_failure().is_some());
    let started = store.get();
    assert!(started.history && started.close_to_tray);
    assert_eq!(started.theme, Settings::default().theme);
    let refused = |result: std::io::Result<()>| {
        assert_eq!(
            result.unwrap_err().raw_os_error(),
            Some(ERROR_SHARING_VIOLATION)
        );
    };
    refused(store.flush());
    let theme = store.change(|s| s.theme = Theme::Dark);
    store.amend(|s| s.whats_new = false);
    assert!(store.current.lock().unwrap().since_copy.is_empty());
    for held in [Some(held), None] {
        refused(store.update(|s| s.onboarding = 1).map(drop));
        refused(store.save(&theme));
        // As the process ends.
        refused(store.flush());
        drop(held);
    }
    let now = store.get();
    assert_eq!((now.onboarding, now.theme), (0, Theme::Dark));
    assert!(!now.whats_new);
    assert_eq!(std::fs::read(&path).unwrap(), before);
    // No temporary file is left behind.
    assert_eq!(std::fs::read_dir(&directory).unwrap().count(), 1);
    std::fs::remove_dir_all(directory).unwrap();
}

/// An in-place writer allows reads but not renames. What it finishes
/// writing after startup must survive the next save.
#[cfg(windows)]
#[test]
fn a_failed_backup_protects_settings_still_being_written() {
    use std::io::Write;
    use std::os::windows::fs::OpenOptionsExt;
    use windows::Win32::Storage::FileSystem::FILE_SHARE_READ;

    let directory = scratch();
    let path = directory.join("settings.json");
    let mut writer = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .share_mode(FILE_SHARE_READ.0)
        .open(&path)
        .unwrap();
    writer.write_all(br#"{"history":false,"#).unwrap();
    let store = SettingsStore::load(path.clone());
    assert!(!path.with_extension("json.bad").exists());
    writer.write_all(br#""closeToTray":false}"#).unwrap();
    drop(writer);

    let before = std::fs::read_to_string(&path).unwrap();
    let result = store.update(|s| s.onboarding = 1);
    let after = std::fs::read_to_string(&path).unwrap();
    let restored = on_disk(&path);
    std::fs::remove_dir_all(directory).unwrap();
    assert_eq!(after, before);
    assert!(store.unread() && result.is_err());
    assert!(!restored.history && !restored.close_to_tray);
}

/// A file held for a moment at start is read once it is free: the settings
/// are the saved ones, and saves write as always.
#[cfg(windows)]
#[test]
fn a_file_held_for_a_moment_at_start_is_read() {
    let directory = scratch();
    let path = directory.join("settings.json");
    std::fs::write(&path, br#"{"closeToTray":false}"#).unwrap();
    let held = held_open(&path);
    let release = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        drop(held);
    });
    let store = SettingsStore::load_waiting(path.clone(), Duration::from_secs(10));
    release.join().unwrap();
    assert!(!store.unread() && !store.get().close_to_tray);
    store.update(|s| s.onboarding = 1).unwrap();
    let saved = on_disk(&path);
    assert!(!saved.close_to_tray && saved.onboarding == 1);
    std::fs::remove_dir_all(directory).unwrap();
}

/// How long the start tries the file again, by a clock that does not wait:
/// a file another program holds for ten seconds is read by a start without
/// a window (`--hidden`), and given up by one that shows its window, each
/// after its own patience. A file that is not there is not waited for.
#[test]
fn a_start_without_a_window_waits_longer_for_a_held_file() {
    let path = std::env::temp_dir().join("argus-settings-never-written.json");
    let read = |patience: Duration, held_for: Duration| {
        let passed = std::cell::Cell::new(Duration::ZERO);
        let read = super::read(
            &path,
            patience,
            || {
                if passed.get() < held_for {
                    Err(std::io::Error::from_raw_os_error(32))
                } else {
                    Ok(br#"{"closeToTray":false}"#.to_vec())
                }
            },
            |pause| {
                passed.set(passed.get() + pause);
                passed.get()
            },
        );
        (
            read.map(|saved| saved.map(|s| s.close_to_tray)),
            passed.get(),
        )
    };
    let hidden = SettingsStore::read_patience(true);
    let shown = SettingsStore::read_patience(false);
    let (seconds, never) = (Duration::from_secs, Duration::MAX);
    assert!(hidden > shown);
    let (saved, waited) = read(hidden, seconds(10));
    assert_eq!((saved.unwrap(), waited), (Some(false), seconds(10)));
    let (saved, waited) = read(shown, seconds(10));
    assert!(saved.is_err() && waited == shown);
    let (saved, waited) = read(shown, seconds(1));
    assert_eq!((saved.unwrap(), waited), (Some(false), seconds(1)));
    let (saved, waited) = read(hidden, never);
    assert!(saved.is_err() && waited == hidden);

    let missing = super::read(
        &path,
        hidden,
        || Err(std::io::ErrorKind::NotFound.into()),
        |_| unreachable!("a file that is not there is not waited for"),
    );
    assert!(missing.unwrap().is_none());
}

/// A file that is not there, or one that does not read as settings (kept
/// aside as `settings.json.bad`), holds nothing to keep: saves write over it
/// at once.
#[test]
fn only_a_file_that_cannot_be_read_is_left_unwritten() {
    let directory = scratch();
    let path = directory.join("settings.json");
    assert!(!SettingsStore::load(path.clone()).unread());
    std::fs::write(&path, b"{\"onboarding\": 1, \"lang").unwrap();
    let store = SettingsStore::load(path.clone());
    assert!(!store.unread() && path.with_extension("json.bad").exists());
    store.update(|s| s.onboarding = 2).unwrap();
    assert_eq!(on_disk(&path).onboarding, 2);
    std::fs::remove_dir_all(directory).unwrap();
}
