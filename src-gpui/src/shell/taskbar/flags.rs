//! The shell's taskbar settings the monitor's place depends on: whether the
//! buttons are centred (`TaskbarAl`) and whether the widgets button shows.
//!
//! They are kept between refreshes until a value under Explorer's settings
//! key changes (`RegNotifyChangeKeyValue`). `WM_SETTINGCHANGE` alone does not
//! tell: the key can change without the message being broadcast.

use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
use windows::core::{PCWSTR, w};

const ADVANCED: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced");

/// `(centred, widgets)` as last read, while the values they come from stay
/// as they were. Watched from the thread that first asks: the notification
/// ends with that thread.
pub(super) struct ShellFlags {
    /// The key of the shell's settings, under the user's hive.
    path: PCWSTR,
    kept: Option<(bool, bool)>,
    watch: Option<Watch>,
    /// The key could not be watched: read on every refresh.
    unwatched: bool,
}

impl Default for ShellFlags {
    fn default() -> Self {
        Self::watching(ADVANCED)
    }
}

impl ShellFlags {
    fn watching(path: PCWSTR) -> Self {
        Self {
            path,
            kept: None,
            watch: None,
            unwatched: false,
        }
    }

    pub(super) fn get(&mut self) -> (bool, bool) {
        let fresh = self.watch.as_ref().is_none_or(Watch::fired);
        if fresh {
            self.kept = None;
            // Armed again before reading, so a change while reading fires it.
            let armed = match &self.watch {
                Some(watch) => watch.arm(),
                None if self.unwatched => false,
                None => {
                    self.watch = Watch::new(HKEY_CURRENT_USER, self.path);
                    self.watch.is_some()
                }
            };
            if !armed {
                self.watch = None;
                self.unwatched = true;
            }
        }
        let path = self.path;
        let read = || (buttons_centred(path), widgets_shown(path));
        if self.watch.is_some() {
            *self.kept.get_or_insert_with(read)
        } else {
            read()
        }
    }

    /// Reads them again at the next refresh: the system's settings changed,
    /// the widgets policy (a key of its own) perhaps among them.
    pub(super) fn forget(&mut self) {
        self.kept = None;
    }
}

/// Notice of a change to the values of a registry key, asked for again
/// after each (`arm`).
pub(super) struct Watch {
    key: HKEY,
    event: HANDLE,
}

impl Watch {
    pub(super) fn new(root: HKEY, path: PCWSTR) -> Option<Self> {
        let mut key = HKEY::default();
        unsafe { RegOpenKeyExW(root, path, None, KEY_NOTIFY, &mut key) }
            .ok()
            .ok()?;
        let Ok(event) = (unsafe { CreateEventW(None, false, false, PCWSTR::null()) }) else {
            unsafe {
                let _ = RegCloseKey(key);
            }
            return None;
        };
        let watch = Self { key, event };
        watch.arm().then_some(watch)
    }

    /// Asks to hear of the next change; false when the system refuses.
    pub(super) fn arm(&self) -> bool {
        unsafe {
            RegNotifyChangeKeyValue(
                self.key,
                false,
                REG_NOTIFY_CHANGE_LAST_SET,
                Some(self.event),
                true,
            )
        }
        .is_ok()
    }

    /// A value changed since the watch was last armed.
    pub(super) fn fired(&self) -> bool {
        self.fired_within(0)
    }

    /// A value changed since the watch was last armed, or does within
    /// `wait` milliseconds.
    fn fired_within(&self, wait: u32) -> bool {
        (unsafe { WaitForSingleObject(self.event, wait) }) == WAIT_OBJECT_0
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        unsafe {
            let _ = RegCloseKey(self.key);
            let _ = CloseHandle(self.event);
        }
    }
}

/// A DWORD value; none when unset.
fn registry_dword(hive: HKEY, key: PCWSTR, name: PCWSTR) -> Option<u32> {
    let mut value = 0u32;
    let mut bytes = 4;
    unsafe {
        RegGetValueW(
            hive,
            key,
            name,
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut value).cast()),
            Some(&mut bytes),
        )
        .ok()
        .ok()?;
    }
    Some(value)
}

/// A DWORD of the shell's taskbar settings (the user's key at `path`), as a
/// flag; none when unset.
fn explorer_flag(path: PCWSTR, name: PCWSTR) -> Option<bool> {
    registry_dword(HKEY_CURRENT_USER, path, name).map(|value| value != 0)
}

/// Whether the shell centres the taskbar's buttons, as `ShellFlags` reads it.
pub(super) fn centred() -> bool {
    buttons_centred(ADVANCED)
}

fn buttons_centred(path: PCWSTR) -> bool {
    explorer_flag(path, w!("TaskbarAl")).unwrap_or(true)
}

/// Whether the taskbar's setting (`TaskbarDa`, none when never changed)
/// and the "Allow widgets" group policy (`AllowNewsAndInterests`, none when
/// not configured) leave the widgets button showing. The policy disabled
/// hides the button but leaves the setting as it was, and greys it out in
/// Settings; enabled, it lets the setting decide.
pub(super) fn widgets_allowed(setting: Option<bool>, policy: Option<u32>) -> bool {
    setting != Some(false) && policy != Some(0)
}

/// Whether the taskbar shows the widgets button: allowed by the setting and
/// the group policy, with the widgets installed. Whether they are installed
/// is looked up once.
fn widgets_shown(path: PCWSTR) -> bool {
    static INSTALLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let policy = registry_dword(
        HKEY_LOCAL_MACHINE,
        w!(r"SOFTWARE\Policies\Microsoft\Dsh"),
        w!("AllowNewsAndInterests"),
    );
    widgets_allowed(explorer_flag(path, w!("TaskbarDa")), policy)
        && *INSTALLED.get_or_init(|| {
            std::env::var_os("LOCALAPPDATA").is_some_and(|local| {
                std::path::Path::new(&local)
                    .join("Packages")
                    .read_dir()
                    .is_ok_and(|mut packages| {
                        packages.any(|entry| {
                            entry.is_ok_and(|entry| {
                                entry
                                    .file_name()
                                    .to_string_lossy()
                                    .starts_with("MicrosoftWindows.Client.WebExperience")
                            })
                        })
                    })
            })
        })
}

#[cfg(test)]
mod tests {
    use super::{ShellFlags, Watch};
    use std::time::{Duration, Instant};
    use windows::Win32::System::Registry::*;
    use windows::core::{HSTRING, PCWSTR, w};

    /// A volatile key of its own under the user's hive, removed when
    /// dropped.
    struct TestKey(HSTRING);

    impl TestKey {
        fn new(name: &str) -> Self {
            let path = HSTRING::from(format!(
                r"Software\ArgusTests\{name}-{}",
                std::process::id()
            ));
            let mut key = HKEY::default();
            unsafe {
                RegCreateKeyExW(
                    HKEY_CURRENT_USER,
                    &path,
                    None,
                    PCWSTR::null(),
                    REG_OPTION_VOLATILE,
                    KEY_ALL_ACCESS,
                    None,
                    &mut key,
                    None,
                )
                .ok()
                .unwrap();
                let _ = RegCloseKey(key);
            }
            Self(path)
        }

        fn path(&self) -> PCWSTR {
            PCWSTR(self.0.as_ptr())
        }

        fn set(&self, name: PCWSTR, value: u32) {
            unsafe {
                RegSetKeyValueW(
                    HKEY_CURRENT_USER,
                    &self.0,
                    name,
                    REG_DWORD.0,
                    Some((&raw const value).cast()),
                    4,
                )
                .ok()
                .unwrap();
            }
        }
    }

    impl Drop for TestKey {
        fn drop(&mut self) {
            unsafe {
                let _ = RegDeleteTreeW(HKEY_CURRENT_USER, &self.0);
                // Fails while another test's key is still there.
                let _ = RegDeleteKeyW(HKEY_CURRENT_USER, w!(r"Software\ArgusTests"));
            }
        }
    }

    #[test]
    fn a_watch_fires_once_per_change_and_loses_none_until_armed_again() {
        let key = TestKey::new("taskbar-watch");
        let value = w!("Value");
        let watch = Watch::new(HKEY_CURRENT_USER, key.path()).unwrap();
        assert!(!watch.fired_within(100));
        key.set(value, 1);
        assert!(watch.fired_within(2000));
        // Heard: quiet, armed again or not, while nothing changes.
        assert!(!watch.fired_within(100));
        assert!(watch.arm());
        assert!(!watch.fired_within(100));
        key.set(value, 0);
        assert!(watch.fired_within(2000));
        // A change before it is armed again fires as it is armed.
        key.set(value, 2);
        assert!(!watch.fired_within(100));
        assert!(watch.arm());
        assert!(watch.fired_within(2000));
    }

    #[test]
    fn the_flags_kept_follow_the_buttons_moved_to_the_centre_and_back() {
        let key = TestKey::new("taskbar-flags");
        let centred = w!("TaskbarAl");
        key.set(centred, 0);
        let mut flags = ShellFlags::watching(key.path());
        assert!(!flags.get().0);
        // The notice comes apart from the change, soon after it.
        let follows = |flags: &mut ShellFlags, wanted: bool| {
            let deadline = Instant::now() + Duration::from_secs(2);
            while flags.get().0 != wanted {
                assert!(Instant::now() < deadline);
                std::thread::sleep(Duration::from_millis(10));
            }
        };
        key.set(centred, 1);
        follows(&mut flags, true);
        key.set(centred, 0);
        follows(&mut flags, false);
        assert!(flags.watch.is_some());
    }
}
