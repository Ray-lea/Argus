//! Bookkeeping of the frame clock, the `VSyncProvider` thread started by
//! `WindowsPlatform::begin_vsync_thread`: when it waits for a vblank and which
//! windows it invalidates then.
//!
//! The clock runs only while a shown window wants a frame. GPUI asks for one
//! through the window's frame waker and `schedule_frame` whenever it has
//! something to draw or present: a dirty view, a next-frame callback such as
//! an animation step, a scene not yet presented. The clock invalidates that
//! window at the next vblank. Without demand it waits on [`FrameWake`], and an
//! idle window receives no `WM_PAINT`.
//!
//! A window that is painting also keeps the clock running, and a vblank that
//! passes during its paint invalidates it again, as the clock did when it
//! invalidated every shown window on every vblank: a frame that overruns its
//! vblank is followed by the next one as soon as it ends, not a vblank later.
//! After a vblank that invalidated a window the clock waits for the next one
//! as well, so that during an animation it wakes once per vblank, as it did
//! then, rather than also sleeping between each invalidation and its paint.

use std::{
    cell::RefCell,
    sync::{
        Arc, Weak,
        atomic::{AtomicBool, AtomicU8, Ordering},
    },
    time::Duration,
};

use parking_lot::{Condvar, Mutex};
use windows::Win32::{
    Foundation::HWND,
    System::Threading::GetCurrentProcessId,
    UI::{
        Accessibility::{HWINEVENTHOOK, SetWinEventHook},
        WindowsAndMessaging::{
            EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED, OBJID_WINDOW, WINEVENT_OUTOFCONTEXT,
        },
    },
};

#[cfg(test)]
mod tests;

pub(crate) fn device_needs_recovery(
    invalidated: &AtomicBool,
    is_lost: impl FnOnce() -> bool,
) -> bool {
    // A resize and the health check can report the same loss. Consume the
    // pending signal first so later notifications survive for the next tick.
    let was_invalidated = invalidated.swap(false, Ordering::Acquire);
    is_lost() || was_invalidated
}

/// Wakes an idle frame clock: a frame request, a paint, a window opened or
/// shown, shutdown. An epoch preserves a wake delivered between checking the
/// windows and entering the wait.
#[derive(Default)]
pub(crate) struct FrameWake {
    epoch: Mutex<u64>,
    changed: Condvar,
}

impl FrameWake {
    pub(crate) fn epoch(&self) -> u64 {
        *self.epoch.lock()
    }

    pub(crate) fn wake(&self) {
        let mut epoch = self.epoch.lock();
        *epoch = epoch.wrapping_add(1);
        self.changed.notify_all();
    }

    /// Waits until a wake after `epoch` or `stop`; false when `timeout` ran out.
    pub(crate) fn wait_since(&self, epoch: u64, stop: &AtomicBool, timeout: Duration) -> bool {
        let mut current = self.epoch.lock();
        !self
            .changed
            .wait_while_for(
                &mut current,
                |current| *current == epoch && !stop.load(Ordering::Acquire),
                timeout,
            )
            .timed_out()
    }
}

thread_local! {
    static CLOAK_WAKE: RefCell<Option<Weak<FrameWake>>> = const { RefCell::new(None) };
}

/// Makes DWM cloaking or uncloaking a window of this process wake `wake`.
/// Switching virtual desktops cloaks the windows left behind and sends them
/// no message; the clock reads cloaking as hidden, and an idle clock would
/// otherwise see the window shown again only at its one-second timeout,
/// leaving the frame drawn before it was hidden, without its chart layers, on
/// screen until then. The hook is out of context: the thread that calls this,
/// the one that owns the windows, runs it from its message loop. Later calls
/// only change the clock it wakes.
pub(crate) fn wake_on_cloaking(wake: &Arc<FrameWake>) {
    CLOAK_WAKE.with(|slot| {
        let mut slot = slot.borrow_mut();
        let installed = slot.is_some();
        *slot = Some(Arc::downgrade(wake));
        if installed {
            return;
        }
        let hook = unsafe {
            SetWinEventHook(
                EVENT_OBJECT_CLOAKED,
                EVENT_OBJECT_UNCLOAKED,
                None,
                Some(cloaking_changed),
                GetCurrentProcessId(),
                0,
                WINEVENT_OUTOFCONTEXT,
            )
        };
        if hook.is_invalid() {
            log::warn!("cannot watch window cloaking; uncloaked windows wait for the idle timeout");
        }
    });
}

unsafe extern "system" fn cloaking_changed(
    _hook: HWINEVENTHOOK,
    _event: u32,
    _hwnd: HWND,
    object: i32,
    _child: i32,
    _thread: u32,
    _time: u32,
) {
    if object != OBJID_WINDOW.0 {
        return;
    }
    // `try_with`: the thread's locals may be gone while it exits.
    let wake = CLOAK_WAKE.try_with(|slot| {
        slot.try_borrow()
            .ok()
            .and_then(|slot| slot.as_ref().and_then(Weak::upgrade))
    });
    if let Ok(Some(wake)) = wake {
        wake.wake();
    }
}

/// What one window needs from the frame clock, shared by the window (UI
/// thread) and the clock thread.
pub(crate) struct FrameDemand {
    /// Remaining vblanks until the window should be invalidated (0 = none, 1 = next vblank).
    vblanks: AtomicU8,
    /// The window is inside `draw_window`.
    painting: AtomicBool,
    clock: Arc<FrameWake>,
}

impl FrameDemand {
    pub(crate) fn new(clock: Arc<FrameWake>) -> Self {
        Self {
            vblanks: AtomicU8::new(0),
            painting: AtomicBool::new(false),
            clock,
        }
    }

    /// Asks for an invalidation at the next vblank. Only a new request wakes
    /// the clock, and any multi-vblank wait is upgraded to the next vblank.
    pub(crate) fn request(&self) {
        if self.vblanks.swap(1, Ordering::AcqRel) == 0 {
            self.clock.wake();
        }
    }

    /// Asks for an invalidation `count` vblanks from now without delaying an
    /// earlier pending request.
    pub(crate) fn request_after_vblanks(&self, count: u8) {
        let target = count.max(1);
        let mut woke = false;
        let _ = self
            .vblanks
            .try_update(Ordering::AcqRel, Ordering::Acquire, |cur| {
                if cur == 0 {
                    woke = true;
                    Some(target)
                } else if cur > target {
                    Some(target)
                } else {
                    None
                }
            });
        if woke {
            self.clock.wake();
        }
    }

    /// Marks the window as painting until the guard drops. The clock wakes to
    /// watch the vblanks during the paint: the window may be invalidated by a
    /// vblank before the paint started and leave the clock idle meanwhile.
    pub(crate) fn paint(&self) -> Painting<'_> {
        self.painting.store(true, Ordering::Release);
        self.clock.wake();
        Painting(self)
    }

    /// Clock thread: whether this window needs the frame clock to keep ticking.
    pub(crate) fn is_pending(&self) -> bool {
        self.vblanks.load(Ordering::Acquire) > 0 || self.painting.load(Ordering::Acquire)
    }

    /// Clock thread, at a vblank: whether to invalidate the window now. Counts
    /// down multi-vblank requests; a window still painting is invalidated
    /// whether or not it asked, and its next `WM_PAINT` follows its paint at once.
    pub(crate) fn take_at_vblank(&self) -> bool {
        let mut invalidate = false;
        let _ = self
            .vblanks
            .try_update(Ordering::AcqRel, Ordering::Acquire, |cur| match cur {
                0 => None,
                1 => {
                    invalidate = true;
                    Some(0)
                }
                n => {
                    invalidate = false;
                    Some(n - 1)
                }
            });
        invalidate || self.painting.load(Ordering::Acquire)
    }
}

pub(crate) struct Painting<'a>(&'a FrameDemand);

impl Drop for Painting<'_> {
    fn drop(&mut self) {
        self.0.painting.store(false, Ordering::Release);
    }
}
