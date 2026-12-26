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
    cell::{Cell, RefCell},
    sync::{
        Arc, Weak,
        atomic::{AtomicBool, AtomicU8, Ordering},
    },
    time::Duration,
};

use parking_lot::{Condvar, Mutex};
use windows::Win32::{
    Foundation::{HWND, WAIT_OBJECT_0, WAIT_TIMEOUT},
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

/// Whether the desktop itself cannot be seen: see [`set_desktop_unseen`].
static DESKTOP_UNSEEN: AtomicBool = AtomicBool::new(false);

/// The host found that nobody can see the desktop, such as while the session
/// is locked or the display is off, or that it can be seen again. No window
/// is presentable meanwhile: windows keep their demand, are reported hidden
/// and are drawn at the next vblank after the desktop returns. Windows leaves
/// them visible and uncloaked, and `Present` does not report occlusion every
/// time, so an animation would otherwise go on drawing at the refresh
/// rate. Call it on the thread that owns the windows; it wakes an idle clock.
pub fn set_desktop_unseen(unseen: bool) {
    if DESKTOP_UNSEEN.swap(unseen, Ordering::AcqRel) != unseen {
        wake_clock();
    }
}

/// Whether the host reported that nobody can see the desktop.
pub fn desktop_unseen() -> bool {
    DESKTOP_UNSEEN.load(Ordering::Acquire)
}

/// Wakes the clock of this thread's windows.
fn wake_clock() {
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

unsafe extern "system" fn cloaking_changed(
    _hook: HWINEVENTHOOK,
    _event: u32,
    _hwnd: HWND,
    object: i32,
    _child: i32,
    _thread: u32,
    _time: u32,
) {
    if object == OBJID_WINDOW.0 {
        wake_clock();
    }
}

/// What one window needs from the frame clock, shared by the window (UI
/// thread) and the clock thread.
pub(crate) struct FrameDemand {
    /// Remaining vblanks until the window should be invalidated (0 = none, 1 = next vblank).
    vblanks: AtomicU8,
    /// The window is inside `draw_window`.
    painting: AtomicBool,
    posted: AtomicBool,
    clock: Arc<FrameWake>,
}

impl FrameDemand {
    pub(crate) fn new(clock: Arc<FrameWake>) -> Self {
        Self {
            vblanks: AtomicU8::new(0),
            painting: AtomicBool::new(false),
            posted: AtomicBool::new(false),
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

    /// A posted frame must not accumulate behind another draw. While a draw
    /// is active, leave an ordinary invalid region for the next WM_PAINT.
    pub(crate) fn post_frame(&self, post: impl FnOnce() -> bool) -> bool {
        if self.painting.load(Ordering::Acquire) {
            return false;
        }
        if self.posted.swap(true, Ordering::AcqRel) || post() {
            return true;
        }
        self.posted.store(false, Ordering::Release);
        false
    }

    pub(crate) fn take_posted(&self) -> bool {
        self.posted.swap(false, Ordering::AcqRel)
    }

    /// Whether to draw the posted frame that just arrived. Not when another
    /// draw has taken it already, nor when the window stopped being
    /// presentable on the way: the clock has consumed the demand of that frame
    /// then, so it is put back and served once the window can be presented
    /// again.
    pub(crate) fn accept_posted(&self, presentable: impl FnOnce() -> bool) -> bool {
        if !self.take_posted() {
            return false;
        }
        let accepted = presentable();
        if !accepted {
            self.request();
        }
        accepted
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

/// Floor for `DCompositionWaitForCompositorClock`: exceeds two 60 Hz refreshes
/// (Dynamic Refresh Rate's low gear and common secondary monitors) and one
/// 30 Hz refresh so ordinary cadence changes do not time out.
const MIN_COMPOSITOR_TIMEOUT: Duration = Duration::from_millis(36);
const MAX_COMPOSITOR_TIMEOUT: Duration = Duration::from_millis(100);
/// Timeouts required before retiring the compositor clock to `DwmFlush`.
pub(crate) const RETIRE_AFTER_TIMEOUTS: u8 = 2;
/// Uninterrupted compositor ticks needed to forgive one transient timeout.
pub(crate) const DECAY_CLEAN_TICKS: u16 = 512;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ClockTick {
    /// A native compositor tick arrived.
    Native,
    /// The wait ended without a tick (timeout or occlusion); pace by the
    /// remaining local refresh interval.
    LocalSchedule,
}

/// Bounds `DCompositionWaitForCompositorClock` waits and retires the clock to
/// `DwmFlush` when it repeatedly times out while shown windows demand frames
/// (such as under windowed VRR when DWM suppresses ticks while idle).
pub(crate) struct CompositorClockGuard {
    timeout_ms: u32,
    timeouts: Cell<u8>,
    clean_ticks: Cell<u16>,
    retired: Cell<bool>,
}

impl CompositorClockGuard {
    pub(crate) fn new(interval: Duration) -> Self {
        let timeout_ms = Self::timeout_for(interval);
        Self {
            timeout_ms,
            timeouts: Cell::new(0),
            clean_ticks: Cell::new(0),
            retired: Cell::new(false),
        }
    }

    fn timeout_for(interval: Duration) -> u32 {
        interval
            .saturating_mul(2)
            .clamp(MIN_COMPOSITOR_TIMEOUT, MAX_COMPOSITOR_TIMEOUT)
            .as_millis() as u32
    }

    pub(crate) fn set_interval(&mut self, interval: Duration) {
        self.timeout_ms = Self::timeout_for(interval);
    }

    pub(crate) fn timeout_ms(&self) -> u32 {
        self.timeout_ms
    }

    pub(crate) fn is_retired(&self) -> bool {
        self.retired.get()
    }

    /// Classifies a `DCompositionWaitForCompositorClock` status (`count == 0`)
    /// and reports whether this wait retired the compositor clock.
    pub(crate) fn record_status(&self, status: u32) -> (ClockTick, bool) {
        if status == WAIT_OBJECT_0.0 {
            let clean = self.clean_ticks.get().saturating_add(1);
            if clean >= DECAY_CLEAN_TICKS {
                self.clean_ticks.set(0);
                self.timeouts.set(self.timeouts.get().saturating_sub(1));
            } else {
                self.clean_ticks.set(clean);
            }
            return (ClockTick::Native, false);
        }
        if status == WAIT_TIMEOUT.0 {
            self.clean_ticks.set(0);
            let timeouts = self.timeouts.get().saturating_add(1);
            self.timeouts.set(timeouts);
            let just_retired = !self.retired.get() && timeouts >= RETIRE_AFTER_TIMEOUTS;
            if just_retired {
                self.retired.set(true);
            }
            return (ClockTick::LocalSchedule, just_retired);
        }
        // Display sleep and desktop occlusion return immediately with their own
        // NTSTATUS values; pace locally while occluded without retiring the clock.
        (ClockTick::LocalSchedule, false)
    }
}

/// How much of `interval` remains to sleep after a failed or early wait. A
/// timed-out compositor wait has already spent more than `interval` blocking.
pub(crate) fn remaining_refresh_sleep(interval: Duration, elapsed: Duration) -> Option<Duration> {
    interval.checked_sub(elapsed).filter(|d| !d.is_zero())
}

pub(crate) fn note_compositor_clock_retired(timeout_ms: u32, diagnostics: bool) {
    log::info!(
        target: "argus::graphics",
        "Compositor clock timed out; switching frame clock to DwmFlush; timeout_ms={}; timeouts={}",
        timeout_ms,
        RETIRE_AFTER_TIMEOUTS,
    );
    if diagnostics {
        println!(
            "{{\"event\":\"gpu-frame-clock\",\"source\":\"dwm-flush\",\"reason\":\"compositor-timeout\"}}"
        );
    }
}

/// Without a compositor, windows drawn through DirectComposition count as
/// hidden and get no frames (`frames_reach_compositor` in the renderer).
pub(crate) fn note_compositor(running: bool) {
    if running {
        log::info!(target: "argus::graphics", "Desktop compositor is running again");
    } else {
        log::warn!(target: "argus::graphics", "Desktop compositor is not running; windows shown through it pause drawing");
    }
}

/// Debug builds of isolated test instances (`--test`) only: with
/// `ARGUS_GPUI_TEST_STALL_COMPOSITOR_CLOCK=1`, simulates a compositor clock
/// that stalls until its timeout on every wait (Argus issue 269).
pub(crate) fn stalled_compositor_clock_injected() -> bool {
    #[cfg(debug_assertions)]
    {
        static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *ENABLED.get_or_init(|| {
            std::env::var_os("ARGUS_GPUI_TEST_STALL_COMPOSITOR_CLOCK").is_some()
                && std::env::args().any(|arg| arg == "--test")
        })
    }
    #[cfg(not(debug_assertions))]
    {
        false
    }
}

/// Runs the compositor clock or `DwmFlush` wait and falls back to `DwmFlush`
/// once the compositor clock retires after repeated timeouts.
pub(crate) struct ClockDriver {
    interval: Duration,
    compositor: Option<(Box<dyn Fn(u32) -> u32>, CompositorClockGuard)>,
    dwm_flush: Box<dyn Fn() -> bool>,
    diagnostics: bool,
}

impl ClockDriver {
    pub(crate) fn new(
        interval: Duration,
        compositor_wait: Option<Box<dyn Fn(u32) -> u32>>,
        dwm_flush: Box<dyn Fn() -> bool>,
        diagnostics: bool,
    ) -> Self {
        let compositor = compositor_wait.map(|wait| (wait, CompositorClockGuard::new(interval)));
        if diagnostics {
            println!(
                "{{\"event\":\"gpu-frame-clock\",\"source\":\"{}\"}}",
                if compositor.is_some() {
                    "compositor"
                } else {
                    "dwm-flush"
                }
            );
        }
        Self {
            interval,
            compositor,
            dwm_flush,
            diagnostics,
        }
    }

    pub(crate) fn set_interval(&mut self, interval: Duration) {
        self.interval = interval;
        if let Some((_, guard)) = &mut self.compositor {
            guard.set_interval(interval);
        }
    }

    pub(crate) fn wait(&self, flush_threshold: Duration) -> (ClockTick, Duration) {
        let start = std::time::Instant::now();
        if let Some((wait, guard)) = &self.compositor
            && !guard.is_retired()
        {
            let status = wait(guard.timeout_ms());
            let elapsed = start.elapsed();
            let (tick, retired) = guard.record_status(status);
            if retired {
                note_compositor_clock_retired(guard.timeout_ms(), self.diagnostics);
            }
            if tick == ClockTick::LocalSchedule {
                log::trace!("VSyncProvider is using the local refresh interval");
                if let Some(remaining) = remaining_refresh_sleep(self.interval, elapsed) {
                    std::thread::sleep(remaining);
                }
            }
            return (tick, elapsed);
        }
        let succeeded = (self.dwm_flush)();
        let elapsed = start.elapsed();
        if !succeeded || elapsed < flush_threshold {
            log::trace!("VSyncProvider is using the local refresh interval");
            if let Some(remaining) = remaining_refresh_sleep(self.interval, elapsed) {
                std::thread::sleep(remaining);
            }
            (ClockTick::LocalSchedule, elapsed)
        } else {
            (ClockTick::Native, elapsed)
        }
    }
}
