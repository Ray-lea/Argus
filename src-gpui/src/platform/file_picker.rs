//! Save/open dialogs for CSV and configuration transfers.
//! An elevated dialog must never disable the main HWND or link its thread's
//! input queue to the shell's modal loop. Keep normal ownership otherwise.
use gpui_kit::Window;
use raw_window_handle::{
    DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, Win32WindowHandle, WindowHandle,
};
use std::{num::NonZeroIsize, path::PathBuf};
use windows::{
    Win32::{Foundation::HWND, UI::WindowsAndMessaging::*},
    core::w,
};

/// An independent owner only for a pinned elevated window. It is created,
/// used and destroyed on the file dialog's own thread.
struct PinnedOwner(HWND);

impl PinnedOwner {
    fn new() -> windows::core::Result<Self> {
        // SAFETY: STATIC is a system class. The popup is never shown.
        unsafe {
            CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
                w!("STATIC"),
                None,
                WS_POPUP,
                0,
                0,
                1,
                1,
                None,
                None,
                None,
                None,
            )
            .map(Self)
        }
    }
}

impl Drop for PinnedOwner {
    fn drop(&mut self) {
        // SAFETY: The owner lives on this thread for the entire modal loop.
        unsafe {
            let _ = DestroyWindow(self.0);
        }
    }
}

impl HasWindowHandle for PinnedOwner {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        let h = NonZeroIsize::new(self.0.0 as isize).ok_or(HandleError::Unavailable)?;
        // SAFETY: The borrowed handle cannot outlive the owner.
        Ok(unsafe { WindowHandle::borrow_raw(Win32WindowHandle::new(h).into()) })
    }
}

impl HasDisplayHandle for PinnedOwner {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        Ok(DisplayHandle::windows())
    }
}

pub(crate) fn start(
    window: &Window,
    elevated: bool,
    pinned: bool,
    dialog: rfd::FileDialog,
    save: bool,
) -> std::io::Result<smol::channel::Receiver<Option<PathBuf>>> {
    let dialog = if elevated {
        dialog
    } else {
        dialog.set_parent(window)
    };
    let (tx, rx) = smol::channel::bounded(1);
    std::thread::Builder::new()
        .name("argus-file-picker".into())
        .spawn(move || {
            let owner = (elevated && pinned).then(PinnedOwner::new).transpose();
            let dialog = match &owner {
                Ok(Some(owner)) => dialog.set_parent(owner),
                Ok(None) => dialog,
                Err(err) => {
                    argus_core::diagnostics::warn(
                        "file dialog owner",
                        argus_core::diagnostics::code(err.code().0 as u32),
                    );
                    return;
                }
            };
            let path = if save {
                dialog.save_file()
            } else {
                dialog.pick_file()
            };
            let _ = tx.send_blocking(path);
        })?;
    Ok(rx)
}
