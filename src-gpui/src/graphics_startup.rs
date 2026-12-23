//! A native presentation provider can terminate the process inside DirectX
//! before the renderer gets an error to recover from. Leave a one-shot hint
//! for the next run. It never changes the saved adapter or acceleration.
//!
//! The marker stands while graphics are starting: from launch until the main
//! window has drawn its first snapshot, then, until a window has completed a
//! rendering turn, while a window is created or draws its first frame. A
//! window that is not shown gets no frames, so a start to the tray must not
//! keep the marker until the window first shows: any crash of the machine
//! meanwhile would be taken for an interrupted graphics start.
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use gpui_kit::gpui::Window;

#[cfg(windows)]
pub(crate) mod presentation;

static START: OnceLock<Startup> = OnceLock::new();

#[derive(Default)]
struct Startup {
    marker: Mutex<Marker>,
    software: bool,
}

/// The marker file stands while `holds` is not zero.
#[derive(Default)]
struct Marker {
    /// None when this run keeps no marker: hardware acceleration is off, the
    /// run recovers from an interrupted start, the file could not be created,
    /// or the process is exiting normally.
    path: Option<PathBuf>,
    holds: usize,
    /// The launch's own hold has been given up.
    launched: bool,
    /// A window has completed a rendering turn: nothing is held any more.
    started: bool,
}

fn marker_path(dir: &Path) -> PathBuf {
    dir.join(concat!(
        "graphics-start-",
        env!("CARGO_PKG_VERSION"),
        ".pending"
    ))
}

impl Marker {
    fn release(&mut self, rendered: bool) {
        self.started |= rendered;
        self.holds = self.holds.saturating_sub(1);
        if self.holds == 0
            && let Some(path) = &self.path
        {
            remove_marker(path);
        }
    }
}

impl Startup {
    /// The launch holds the marker until `launched`.
    fn begin(dir: &Path) -> Self {
        let marker = marker_path(dir);
        // Never open an existing file for writing, or follow a final symlink.
        match fs::File::create_new(&marker) {
            Ok(_) => Self {
                marker: Mutex::new(Marker {
                    path: Some(marker),
                    holds: 1,
                    ..Marker::default()
                }),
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

    fn pending(&self) -> bool {
        let marker = self.marker.lock().unwrap();
        marker.path.is_some() && !marker.started
    }

    /// Takes a hold, creating the marker again if none stands. False once a
    /// window has completed a rendering turn, or when the run keeps no marker.
    fn hold(&self) -> bool {
        let mut marker = self.marker.lock().unwrap();
        let Some(path) = &marker.path else {
            return false;
        };
        if marker.started {
            return false;
        }
        if marker.holds == 0 {
            match fs::File::create_new(path) {
                Ok(_) => {}
                // One a release could not remove still marks the start.
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(_) => return false,
            }
        }
        marker.holds += 1;
        true
    }

    /// Gives up a hold; `rendered` when it covered a completed rendering turn.
    fn release(&self, rendered: bool) {
        self.marker.lock().unwrap().release(rendered);
    }

    /// Gives up the launch's own hold, once.
    fn launched(&self, rendered: bool) {
        let mut marker = self.marker.lock().unwrap();
        if !std::mem::replace(&mut marker.launched, true) {
            marker.release(rendered);
        }
    }

    /// A normal exit: no hold keeps the marker any more.
    fn finish(&self) {
        if let Some(path) = self.marker.lock().unwrap().path.take() {
            remove_marker(&path);
        }
    }
}

/// Removes an empty marker file; anything else of its name stays.
pub(crate) fn remove_marker(path: &Path) -> bool {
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

/// Keeps the marker standing while a window is created or draws its first
/// frame, until graphics have started. Dropping it may remove the file:
/// give it up through [`opened`] or off the interface thread.
pub(crate) struct Hold {
    start: &'static Startup,
    rendered: bool,
}

impl Drop for Hold {
    fn drop(&mut self) {
        self.start.release(self.rendered);
    }
}

/// Take it before the work it covers: the marker is created at once if none
/// stands.
pub(crate) fn hold() -> Option<Hold> {
    let start = START.get()?;
    start.hold().then_some(Hold {
        start,
        rendered: false,
    })
}

fn in_background(work: impl FnOnce() + Send + 'static) {
    smol::spawn(smol::unblock(work)).detach();
}

/// Holds the marker from the start of the window's next frame, before it is
/// drawn and presented, to the start of the frame after it. A window that is
/// not presented gets no frames: this waits until it shows.
fn guard_next_frame(window: &mut Window) {
    if !START.get().is_some_and(Startup::pending) {
        return;
    }
    window.on_next_frame(|window, _| {
        let Some(mut hold) = hold() else {
            return;
        };
        window.on_next_frame(move |_, _| {
            hold.rendered = true;
            in_background(move || drop(hold));
        });
    });
}

/// The main window has its first snapshot. Launching is over once it is
/// drawn; a window started hidden or minimized draws nothing until it shows,
/// which may be hours later, so its first frame holds the marker again.
pub(crate) fn first_snapshot(window: &mut Window) {
    let Some(start) = START.get() else {
        return;
    };
    if window.is_visible() {
        // Keep the crash marker through a full rendering turn. A failure
        // in a native presentation provider can bypass Rust unwinding.
        window.on_next_frame(move |window, _| {
            window.on_next_frame(move |_, _| in_background(move || start.launched(true)));
        });
    } else {
        in_background(move || start.launched(false));
        guard_next_frame(window);
    }
}

/// A window was created under `creating` (from [`hold`]): its first frame
/// holds the marker again.
pub(crate) fn opened(creating: Option<Hold>, window: &mut Window) {
    guard_next_frame(window);
    if let Some(hold) = creating {
        in_background(move || drop(hold));
    }
}

#[cfg(test)]
mod tests {
    use super::{Startup, marker_path};
    use std::fs;
    use std::path::PathBuf;

    fn directory(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "argus-graphics-start-{name}-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir(&dir).unwrap();
        dir
    }

    #[test]
    fn only_an_interrupted_graphics_start_requests_software_once() {
        let dir = directory("once");
        let clean = Startup::begin(&dir);
        assert!(!clean.software);
        clean.finish();
        let interrupted = Startup::begin(&dir);
        assert!(!interrupted.software);
        let marker = interrupted.marker.lock().unwrap().path.clone().unwrap();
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

    #[test]
    fn a_drawn_launch_ends_the_guard() {
        let dir = directory("drawn");
        let start = Startup::begin(&dir);
        assert!(marker_path(&dir).exists());
        start.launched(true);
        assert!(!marker_path(&dir).exists());
        // Windows opened later (tray flyouts, the desktop monitor) hold nothing.
        assert!(!start.pending());
        assert!(!start.hold());
        assert!(!marker_path(&dir).exists());
        assert!(!Startup::begin(&dir).software);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_hidden_launch_keeps_no_marker_while_nothing_is_drawn() {
        let dir = directory("hidden");
        let start = Startup::begin(&dir);
        start.launched(false);
        assert!(!marker_path(&dir).exists());
        // Hours in the tray, then the machine stops.
        drop(start);
        assert!(!Startup::begin(&dir).software);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_first_frame_after_a_hidden_launch_is_guarded() {
        let dir = directory("shown");
        let start = Startup::begin(&dir);
        start.launched(false);
        assert!(start.pending());
        // The window shows: its first frame holds the marker again.
        assert!(start.hold());
        assert!(marker_path(&dir).exists());
        // The process ends inside the frame.
        drop(start);
        let recovery = Startup::begin(&dir);
        assert!(recovery.software);
        // A recovering run uses software rendering and keeps no marker.
        assert!(!recovery.pending());
        assert!(!recovery.hold());
        assert!(!marker_path(&dir).exists());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_marker_stands_until_every_hold_is_given_up() {
        let dir = directory("holds");
        let start = Startup::begin(&dir);
        // A flyout is created during the launch.
        assert!(start.hold());
        start.launched(false);
        // Repeated calls give up the launch's hold only once.
        start.launched(false);
        assert!(marker_path(&dir).exists());
        start.release(false);
        assert!(!marker_path(&dir).exists());
        assert!(start.pending());
        // Two windows draw their first frames together.
        assert!(start.hold());
        assert!(start.hold());
        start.release(true);
        assert!(marker_path(&dir).exists());
        // Once one has rendered, no new hold is taken.
        assert!(!start.hold());
        start.release(true);
        assert!(!marker_path(&dir).exists());
        assert!(!start.pending());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_normal_exit_removes_the_marker_whatever_holds_it() {
        let dir = directory("exit");
        let start = Startup::begin(&dir);
        assert!(start.hold());
        start.finish();
        assert!(!marker_path(&dir).exists());
        start.release(false);
        start.launched(false);
        assert!(!start.hold());
        assert!(!marker_path(&dir).exists());
        assert!(!Startup::begin(&dir).software);
        fs::remove_dir_all(dir).unwrap();
    }
}
