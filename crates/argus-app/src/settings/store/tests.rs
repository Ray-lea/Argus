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
