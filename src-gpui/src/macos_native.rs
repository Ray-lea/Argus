//! AppKit bindings for the parts of the macOS host GPUI does not expose:
//! the menu bar item, the window level, hiding and restoring the main
//! window, the window frame and the system's Reduce Motion setting.
//!
//! This is a leaf module: it knows nothing about the shell or the host, so
//! the shell, the platform and the runtime may all reach it without making a
//! module cycle. Everything here runs on the application's main thread; the
//! cached window state is atomic so the sampling thread and background
//! workers can read it as well.

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering};

use gpui_kit::gpui::Window;
use objc2::rc::Retained;
use objc2::{AllocAnyThread, DefinedClass, define_class, msg_send, sel};
use objc2_app_kit::{
    NSApplication, NSFloatingWindowLevel, NSNormalWindowLevel, NSStatusBar, NSStatusBarButton,
    NSStatusItem, NSView, NSWindow, NSWorkspace,
};
use objc2_foundation::{NSObject, NSObjectProtocol, NSPoint, NSRect, NSSize, NSString};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

thread_local! {
    /// The main window, kept for its level, hiding it and its frame. GPUI
    /// retains it for as long as the window exists; this handle only lives
    /// for the application's lifetime and never outlives it.
    static MAIN_WINDOW: RefCell<Option<Retained<NSWindow>>> = const { RefCell::new(None) };
    static STATUS_ITEM: RefCell<Option<StatusItem>> = const { RefCell::new(None) };
}

/// What the main window last reported, for readers that are not on the
/// application's main thread. `is_visible` and `is_minimized` ask AppKit
/// directly when they can.
static MAIN_VISIBLE: AtomicBool = AtomicBool::new(false);
static MAIN_MINIMIZED: AtomicBool = AtomicBool::new(false);

struct StatusItem {
    item: Retained<NSStatusItem>,
    // AppKit stores targets weakly; the item must not outlive its target.
    _target: Retained<StatusTarget>,
}

struct StatusTargetIvars {
    clicked: Box<dyn Fn()>,
}

define_class!(
    // SAFETY: `NSObject` has no subclassing requirements and `StatusTarget`
    // does not implement `Drop`.
    #[unsafe(super(NSObject))]
    #[ivars = StatusTargetIvars]
    struct StatusTarget;

    unsafe impl NSObjectProtocol for StatusTarget {}

    impl StatusTarget {
        #[unsafe(method(statusItemClicked:))]
        fn status_item_clicked(&self, _sender: &NSStatusBarButton) {
            (self.ivars().clicked)();
        }
    }
);

impl StatusTarget {
    fn new(clicked: Box<dyn Fn()>) -> Retained<Self> {
        let this = Self::alloc().set_ivars(StatusTargetIvars { clicked });
        // SAFETY: `NSObject`'s `init` is its designated initializer.
        unsafe { msg_send![super(this), init] }
    }
}

/// Remembers the main window so the shell can change its level, hide it or
/// read its frame without a GPUI window handle.
pub(crate) fn remember_main_window(window: &Window) {
    let Ok(handle) = HasWindowHandle::window_handle(window) else {
        return;
    };
    let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
        return;
    };
    // SAFETY: GPUI gives a live NSView whose window is the main window.
    let view = unsafe { &*handle.ns_view.as_ptr().cast::<NSView>() };
    if let Some(native) = view.window() {
        MAIN_VISIBLE.store(native.isVisible(), Ordering::Release);
        MAIN_MINIMIZED.store(native.isMiniaturized(), Ordering::Release);
        MAIN_WINDOW.with(|slot| *slot.borrow_mut() = Some(native));
    }
}

/// Reads the window's visibility and minimized state from AppKit when
/// called on the main thread; other threads see the last reported state.
pub(crate) fn main_window_state() -> (bool, bool) {
    refresh_main_window();
    (
        MAIN_VISIBLE.load(Ordering::Acquire),
        MAIN_MINIMIZED.load(Ordering::Acquire),
    )
}

/// Updates the cached state from the live window; a no-op off the main
/// thread.
pub(crate) fn refresh_main_window() {
    if objc2::MainThreadMarker::new().is_none() {
        return;
    }
    MAIN_WINDOW.with(|slot| {
        if let Some(window) = slot.borrow().as_ref() {
            MAIN_VISIBLE.store(window.isVisible(), Ordering::Release);
            MAIN_MINIMIZED.store(window.isMiniaturized(), Ordering::Release);
        }
    });
}

/// The main window's frame in Cocoa screen coordinates (`x`, `y`, width,
/// height; y grows upward), as saved between runs.
pub(crate) fn main_window_frame() -> Option<[f64; 4]> {
    if objc2::MainThreadMarker::new().is_none() {
        return None;
    }
    MAIN_WINDOW.with(|slot| {
        slot.borrow().as_ref().map(|window| {
            let frame = window.frame();
            [
                frame.origin.x,
                frame.origin.y,
                frame.size.width,
                frame.size.height,
            ]
        })
    })
}

/// Moves and resizes the main window to a saved frame; returns whether
/// there was a window to place.
pub(crate) fn set_main_window_frame(frame: [f64; 4]) -> bool {
    if objc2::MainThreadMarker::new().is_none() {
        return false;
    }
    MAIN_WINDOW.with(|slot| {
        let slot = slot.borrow();
        let Some(window) = slot.as_ref() else {
            return false;
        };
        let [x, y, width, height] = frame;
        window.setFrame_display(
            NSRect::new(NSPoint::new(x, y), NSSize::new(width, height)),
            true,
        );
        true
    })
}

/// Whether the main window is zoomed (the green button's maximized state).
pub(crate) fn main_window_zoomed() -> bool {
    if objc2::MainThreadMarker::new().is_none() {
        return false;
    }
    MAIN_WINDOW.with(|slot| slot.borrow().as_ref().is_some_and(|w| w.isZoomed()))
}

/// Zooms the main window, as the green button does; only from a window that
/// is not zoomed yet.
pub(crate) fn zoom_main_window() {
    if objc2::MainThreadMarker::new().is_none() {
        return;
    }
    MAIN_WINDOW.with(|slot| {
        if let Some(window) = slot.borrow().as_ref()
            && !window.isZoomed()
        {
            window.zoom(None);
        }
    });
}

/// Sets the main window above other windows, or back to the normal level.
pub(crate) fn set_keep_on_top(on: bool) {
    MAIN_WINDOW.with(|slot| {
        if let Some(window) = slot.borrow().as_ref() {
            window.setLevel(if on {
                NSFloatingWindowLevel
            } else {
                NSNormalWindowLevel
            });
        }
    });
}

/// Orders the main window out without closing it; shown again through the
/// menu bar item or the Dock icon.
pub(crate) fn hide_main_window() {
    MAIN_WINDOW.with(|slot| {
        if let Some(window) = slot.borrow().as_ref() {
            window.orderOut(None);
            MAIN_VISIBLE.store(false, Ordering::Release);
        }
    });
}

/// Unhides the application, restores the main window from the Dock and
/// brings it to the front. GPUI's `activate_window` covers the ordinary
/// case; this also handles a hidden application and a miniaturized window.
pub(crate) fn show_main_window() {
    let Some(marker) = objc2::MainThreadMarker::new() else {
        return;
    };
    let app = NSApplication::sharedApplication(marker);
    app.unhide(None);
    MAIN_WINDOW.with(|slot| {
        if let Some(window) = slot.borrow().as_ref() {
            if window.isMiniaturized() {
                window.deminiaturize(None);
            }
            window.makeKeyAndOrderFront(None);
        }
    });
    MAIN_VISIBLE.store(true, Ordering::Release);
    MAIN_MINIMIZED.store(false, Ordering::Release);
}

/// Whether this application is the active one.
pub(crate) fn app_active() -> bool {
    objc2::MainThreadMarker::new()
        .is_some_and(|marker| NSApplication::sharedApplication(marker).isActive())
}

/// Creates the menu bar item. `clicked` runs on the main thread.
pub(crate) fn install_status_item(
    clicked: Box<dyn Fn()>,
    title: &str,
    tooltip: &str,
) -> anyhow::Result<()> {
    if STATUS_ITEM.with(|slot| slot.borrow().is_some()) {
        return Ok(());
    }
    anyhow::ensure!(
        objc2::MainThreadMarker::new().is_some(),
        "the menu bar item is created on the main thread"
    );
    let marker = objc2::MainThreadMarker::new().expect("checked above");
    let bar = NSStatusBar::systemStatusBar();
    let item = bar.statusItemWithLength(-1.0);
    let button = item
        .button(marker)
        .ok_or_else(|| anyhow::anyhow!("the menu bar item has no button"))?;
    button.setTitle(&NSString::from_str(title));
    button.setToolTip(Some(&NSString::from_str(tooltip)));
    let target = StatusTarget::new(clicked);
    // The class's superclass chain ends at `AnyObject`; AppKit stores the
    // target weakly and the item keeps it alive beside this.
    let target_object = target.clone().into_super().into_super();
    // SAFETY: AppKit's target and action are the documented way to receive
    // the button's clicks; the item keeps the target alive (below).
    unsafe {
        button.setTarget(Some(&target_object));
        button.setAction(Some(sel!(statusItemClicked:)));
    }
    STATUS_ITEM.with(|slot| {
        *slot.borrow_mut() = Some(StatusItem {
            item,
            _target: target,
        })
    });
    Ok(())
}

/// Replaces the menu bar item's text and tooltip; called on the main thread.
pub(crate) fn update_status_item(title: &str, tooltip: &str) {
    let Some(marker) = objc2::MainThreadMarker::new() else {
        return;
    };
    STATUS_ITEM.with(|slot| {
        if let Some(status) = slot.borrow().as_ref()
            && let Some(button) = status.item.button(marker)
        {
            button.setTitle(&NSString::from_str(title));
            button.setToolTip(Some(&NSString::from_str(tooltip)));
        }
    });
}

/// Removes the menu bar item when the application quits.
pub(crate) fn remove_status_item() {
    if objc2::MainThreadMarker::new().is_none() {
        return;
    }
    STATUS_ITEM.with(|slot| {
        if let Some(status) = slot.borrow_mut().take() {
            NSStatusBar::systemStatusBar().removeStatusItem(&status.item);
        }
    });
}

/// Whether the system asks applications to reduce motion.
pub(crate) fn reduce_motion() -> bool {
    NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion()
}
