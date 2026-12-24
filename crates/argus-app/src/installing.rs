//! Whether the installer is replacing a program file. While the installer's
//! helper (`installer::run_mode`) replaces it, it holds a named mutex for the
//! file (`hold`). The bridge an AI client starts from the same file
//! (`argus --mcp`) checks for it (`underway`) and exits at once: a client
//! that reconnects as soon as the installer ends its bridge would otherwise
//! start another one from the file being replaced, which keeps the installer
//! from replacing it (GitHub issue 699).
use std::path::Path;

/// The mutex's name for the program file at `path`. It is the file's own, so
/// that another copy of Argus (a portable one) is not taken for it: the
/// file's canonical path in lower case, hashed with FNV-1a, which stays the
/// same across builds, as the helper is the new version and the bridge the
/// old one.
pub fn mutex_name(path: &Path) -> String {
    let path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    format!(
        "Local\\Argus installing {:016x}",
        fnv1a(&path.to_string_lossy().to_lowercase())
    )
}

fn fnv1a(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

#[cfg(windows)]
mod native {
    use std::path::Path;
    use windows::Win32::Foundation::{CloseHandle, ERROR_ACCESS_DENIED, HANDLE};
    use windows::Win32::System::Threading::{
        CreateMutexW, OpenMutexW, SYNCHRONIZATION_SYNCHRONIZE,
    };
    use windows::core::HSTRING;

    /// The mutex, held until dropped.
    pub struct Hold(HANDLE);

    impl Drop for Hold {
        fn drop(&mut self) {
            // SAFETY: The handle came from CreateMutexW and is closed once.
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }

    /// Marks the program file at `path` as being replaced until the result
    /// is dropped; none when the mutex could not be made, which only leaves
    /// bridges free to start.
    pub fn hold(path: &Path) -> Option<Hold> {
        let name = HSTRING::from(super::mutex_name(path));
        // SAFETY: The name is a valid wide string; the mutex is not owned.
        unsafe { CreateMutexW(None, false, &name) }.ok().map(Hold)
    }

    /// Whether the installer is replacing the program file at `path`. The
    /// mutex of an elevated installer cannot be opened by a standard user,
    /// and that refusal tells as much as an opened mutex.
    pub fn underway(path: &Path) -> bool {
        let name = HSTRING::from(super::mutex_name(path));
        // SAFETY: The name is a valid wide string; the handle is closed here.
        match unsafe { OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, &name) } {
            Ok(handle) => {
                unsafe {
                    let _ = CloseHandle(handle);
                }
                true
            }
            Err(error) => error.code() == ERROR_ACCESS_DENIED.to_hresult(),
        }
    }
}

#[cfg(windows)]
pub use native::{Hold, hold, underway};

#[cfg(test)]
mod tests {
    use super::{fnv1a, mutex_name};
    use std::path::Path;

    #[test]
    fn the_name_is_the_file_s_own_whatever_its_case_and_stays_across_builds() {
        // The published FNV-1a 64 test vectors: the name must not change
        // between the version that holds it and the one that checks it.
        assert_eq!(fnv1a(""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv1a("a"), 0xaf63_dc4c_8601_ec8c);
        let installed = mutex_name(Path::new("Z:\\Missing\\Argus\\argus.exe"));
        assert_eq!(
            installed,
            mutex_name(Path::new("z:\\missing\\ARGUS\\Argus.exe"))
        );
        assert_ne!(
            installed,
            mutex_name(Path::new("Z:\\Missing\\Portable\\argus.exe"))
        );
        assert!(installed.starts_with("Local\\") && !installed[6..].contains('\\'));
    }

    #[cfg(windows)]
    #[test]
    fn a_held_file_is_being_replaced_and_others_are_not() {
        let file =
            std::env::temp_dir().join(format!("argus-installing-{}.exe", std::process::id()));
        std::fs::write(&file, b"").unwrap();
        let other = std::env::temp_dir().join("argus-installing-other.exe");
        assert!(!super::underway(&file));
        let hold = super::hold(&file).expect("mutex");
        assert!(super::underway(&file) && !super::underway(&other));
        drop(hold);
        assert!(!super::underway(&file));
        let _ = std::fs::remove_file(&file);
    }
}
