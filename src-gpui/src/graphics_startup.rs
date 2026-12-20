//! A native presentation provider can terminate the process inside DirectX
//! before the renderer gets an error to recover from. Leave a one-shot hint
//! for the next run. It never changes the saved adapter or acceleration.
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

#[cfg(windows)]
pub(crate) mod presentation;

static START: OnceLock<Startup> = OnceLock::new();

#[derive(Default)]
struct Startup {
    marker: Mutex<Option<PathBuf>>,
    software: bool,
}

fn marker_path(dir: &Path) -> PathBuf {
    dir.join(concat!(
        "graphics-start-",
        env!("CARGO_PKG_VERSION"),
        ".pending"
    ))
}

impl Startup {
    fn begin(dir: &Path) -> Self {
        let marker = marker_path(dir);
        // Never open an existing file for writing, or follow a final symlink.
        match fs::File::create_new(&marker) {
            Ok(_) => Self {
                marker: Mutex::new(Some(marker)),
                software: false,
            },
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                let software = remove_marker(&marker);
                Self {
                    software,
                    ..Self::default()
                }
            }
            Err(_) => Self::default(),
        }
    }

    fn finish(&self) {
        if let Some(path) = self.marker.lock().unwrap().take() {
            remove_marker(&path);
        }
    }
}

fn remove_marker(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| m.is_file() && m.len() == 0)
        && fs::remove_file(path).is_ok()
}

pub(crate) fn begin(dir: &Path) -> bool {
    START.get_or_init(|| Startup::begin(dir)).software
}

pub(crate) fn recovering() -> bool {
    START.get().is_some_and(|start| start.software)
}

pub(crate) fn finish() {
    if let Some(start) = START.get() {
        start.finish();
    }
}

#[cfg(test)]
mod tests {
    use super::Startup;
    use std::fs;

    #[test]
    fn only_an_interrupted_graphics_start_requests_software_once() {
        let dir = std::env::temp_dir().join(format!("argus-graphics-start-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let clean = Startup::begin(&dir);
        assert!(!clean.software);
        clean.finish();
        let interrupted = Startup::begin(&dir);
        assert!(!interrupted.software);
        let marker = interrupted.marker.lock().unwrap().clone().unwrap();
        drop(interrupted);
        let recovery = Startup::begin(&dir);
        assert!(recovery.software);
        recovery.finish();
        let retry = Startup::begin(&dir);
        assert!(!retry.software);
        retry.finish();
        assert!(!marker.exists());
        fs::write(&marker, b"unrelated").unwrap();
        assert!(!Startup::begin(&dir).software);
        assert_eq!(fs::read(&marker).unwrap(), b"unrelated");
        fs::remove_file(marker).unwrap();
        fs::remove_dir(dir).unwrap();
    }
}
