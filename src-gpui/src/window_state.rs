//! Remember normal placement rather than minimized/maximized screen bounds.
//! A hidden start stays hidden; maximization is applied at its first showing.
//! The placement lives in `preferences.json` (`argus_app::preferences`).

use argus_app::preferences::WindowPlacement;
use std::{
    path::PathBuf,
    sync::{
        Mutex, OnceLock, PoisonError,
        atomic::{AtomicBool, AtomicIsize, Ordering},
    },
};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, RECT, TRUE, WPARAM},
        Graphics::Gdi::{
            EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITOR_DEFAULTTONEAREST,
            MONITORINFO, MonitorFromRect,
        },
        UI::{
            HiDpi::{GetDpiForMonitor, GetDpiForWindow, MDT_EFFECTIVE_DPI},
            Shell::{DefSubclassProc, SetWindowSubclass},
            WindowsAndMessaging::*,
        },
    },
    core::BOOL,
};

const SUBCLASS: usize = 0x5753_5441;
const TIMER: usize = 0xA673;
const MIN_VISIBLE_WIDTH: i32 = 100;
const MIN_VISIBLE_HEIGHT: i32 = 64;
const TOP_OVERHANG_TOLERANCE: i32 = 8;
static WINDOW: AtomicIsize = AtomicIsize::new(0);
static MAXIMIZE_ON_SHOW: AtomicBool = AtomicBool::new(false);
static CHECK_ON_RESTORE: AtomicBool = AtomicBool::new(false);
static SUPPRESSED: AtomicBool = AtomicBool::new(false);
static FILE: OnceLock<PathBuf> = OnceLock::new();
/// The normal frame as last seen with the window on the screen, or as read
/// from the file before its first showing. Nobody moves a hidden window: a
/// frame it takes meanwhile is Windows clipping it to a display that fell
/// back to a small mode, and it must neither replace the saved one nor stay
/// once the display is back (issue 644).
static CHOSEN: Mutex<Option<Chosen>> = Mutex::new(None);

#[derive(Clone, Copy)]
struct Chosen {
    rect: RECT,
    /// The DPI of the display it was on.
    dpi: u32,
}

impl Chosen {
    /// The frame for a display now at `dpi`: as large to the eye as it was
    /// when the scale changed while the window was hidden.
    fn at(self, dpi: u32) -> RECT {
        if dpi == self.dpi || dpi == 0 || self.dpi == 0 {
            return self.rect;
        }
        let scale = |px: i32| (f64::from(px) * f64::from(dpi) / f64::from(self.dpi)).round() as i32;
        let RECT {
            left,
            top,
            right,
            bottom,
        } = self.rect;
        RECT {
            left,
            top,
            right: left + scale(right - left),
            bottom: top + scale(bottom - top),
        }
    }
}

fn chosen() -> Option<Chosen> {
    *CHOSEN.lock().unwrap_or_else(PoisonError::into_inner)
}

fn choose(rect: RECT) {
    let chosen = Chosen {
        rect,
        dpi: display_dpi(rect),
    };
    *CHOSEN.lock().unwrap_or_else(PoisonError::into_inner) = Some(chosen);
}

/// The DPI of the display `rect` is on or nearest to.
fn display_dpi(rect: RECT) -> u32 {
    let (mut x, mut y) = (0, 0);
    unsafe {
        let monitor = MonitorFromRect(&rect, MONITOR_DEFAULTTONEAREST);
        let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y);
    }
    x
}

/// Stops persisting window placement (used when portable cleanup removes app
/// data right before exit).
pub fn suppress() {
    SUPPRESSED.store(true, Ordering::Release);
}

fn placement(hwnd: HWND) -> Option<WINDOWPLACEMENT> {
    let mut placement = WINDOWPLACEMENT {
        length: size_of::<WINDOWPLACEMENT>() as u32,
        ..Default::default()
    };
    unsafe { GetWindowPlacement(hwnd, &mut placement) }.ok()?;
    Some(placement)
}

#[derive(Clone, Copy)]
enum Coordinates {
    Placement,
    Screen,
}

fn work_area(whole: RECT, work: RECT, coordinates: Coordinates) -> RECT {
    match coordinates {
        // WINDOWPLACEMENT excludes the top and left insets of the window's
        // own display. Other monitors can have different taskbar positions.
        Coordinates::Placement => RECT {
            left: whole.left,
            top: whole.top,
            right: whole.left + (work.right - work.left),
            bottom: whole.top + (work.bottom - work.top),
        },
        Coordinates::Screen => work,
    }
}

fn work_areas(coordinates: Coordinates) -> Vec<RECT> {
    unsafe extern "system" fn gather(
        monitor: HMONITOR,
        _: HDC,
        _: *mut RECT,
        data: LPARAM,
    ) -> BOOL {
        let list = unsafe { &mut *(data.0 as *mut Vec<MONITORINFO>) };
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if unsafe { GetMonitorInfoW(monitor, &mut info) }.as_bool() {
            list.push(info);
        }
        TRUE
    }

    let mut monitors: Vec<MONITORINFO> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(
            None,
            None,
            Some(gather),
            LPARAM((&raw mut monitors) as isize),
        );
    }
    monitors.sort_by_key(|m| m.dwFlags & MONITORINFOF_PRIMARY == 0);
    monitors
        .into_iter()
        .filter(|m| m.rcWork.right > m.rcWork.left && m.rcWork.bottom > m.rcWork.top)
        .map(|m| work_area(m.rcMonitor, m.rcWork, coordinates))
        .collect()
}

/// Whether enough of `rect`'s title-bar region lies inside `work` for the user
/// to see and drag the window. Tolerates standard invisible frame overhangs on
/// snapped windows while rejecting rects that barely graze an edge.
fn reachable(rect: RECT, work: RECT) -> bool {
    let width = rect.right - rect.left;
    let height = rect.bottom - rect.top;
    if width <= 0 || height <= 0 {
        return false;
    }
    let min_w = MIN_VISIBLE_WIDTH.min(width);
    let min_h = MIN_VISIBLE_HEIGHT.min(height);
    let overlap_x = rect.right.min(work.right) - rect.left.max(work.left);
    let overlap_y = rect.bottom.min(work.bottom) - rect.top.max(work.top);
    overlap_x >= min_w
        && overlap_y >= min_h
        && rect.top >= work.top - TOP_OVERHANG_TOLERANCE
        && rect.top <= work.bottom - min_h
}

// Prefer the closest edges. Use the center only to break equal-distance
// ties: a screen with a sliver of overlap must beat a disjoint one.
fn rect_distance_sq(a: RECT, b: RECT) -> (i128, i128) {
    let gap = |a: i32, b: i32| i128::from(a) - i128::from(b);
    let dx = gap(a.left, b.right).max(gap(b.left, a.right)).max(0);
    let dy = gap(a.top, b.bottom).max(gap(b.top, a.bottom)).max(0);
    let cx = i128::from(a.left) + i128::from(a.right);
    let cy = i128::from(a.top) + i128::from(a.bottom);
    let bx = cx.clamp(i128::from(b.left) * 2, i128::from(b.right) * 2);
    let by = cy.clamp(i128::from(b.top) * 2, i128::from(b.bottom) * 2);
    let dcx = cx - bx;
    let dcy = cy - by;
    (dx * dx + dy * dy, dcx * dcx + dcy * dcy)
}

fn clamp_into(rect: RECT, work: RECT) -> RECT {
    let work_w = work.right - work.left;
    let work_h = work.bottom - work.top;
    let width = (rect.right - rect.left).clamp(1, work_w);
    let height = (rect.bottom - rect.top).clamp(1, work_h);
    let left = rect.left.clamp(work.left, work.right - width);
    let top = rect.top.clamp(work.top, work.bottom - height);
    RECT {
        left,
        top,
        right: left + width,
        bottom: top + height,
    }
}

/// Keeps `rect` untouched when it is already reachable on any display's work
/// area; otherwise clamps its size and position into the nearest work area.
fn fit_to_work_areas(rect: RECT, works: &[RECT]) -> RECT {
    if works.is_empty() || works.iter().any(|&work| reachable(rect, work)) {
        return rect;
    }
    let Some(target) = works
        .iter()
        .copied()
        .min_by_key(|&work| rect_distance_sq(rect, work))
    else {
        return rect;
    };
    clamp_into(rect, target)
}

/// A move across DPIs can synchronously send WM_DPICHANGED. GPUI adopts
/// the new DPI and, for a normal window, applies the suggested scaled
/// rectangle. Our saved frame is already in physical pixels. Apply it once
/// more at the destination DPI without changing coordinate systems.
fn restore<T>(saved: &T, dpi: impl Fn() -> u32, mut apply: impl FnMut(&T) -> bool) -> bool {
    let before = dpi();
    if !apply(saved) {
        return false;
    }
    let after = dpi();
    if before != 0 && after != 0 && before != after {
        // Even if the correction fails, the original show state was applied.
        apply(saved);
    }
    true
}

/// Restores the saved placement and saves it again as the window moves.
/// `file` is the preferences file.
pub fn install(hwnd: HWND, file: PathBuf) {
    if let Some(saved) = argus_app::preferences::window(&file) {
        let [left, top, right, bottom] = saved.rect;
        let frame = RECT {
            left,
            top,
            right,
            bottom,
        };
        choose(frame);
        let rect = fit_to_work_areas(frame, &work_areas(Coordinates::Placement));
        let visible = unsafe { IsWindowVisible(hwnd).as_bool() };
        let restored = WINDOWPLACEMENT {
            length: size_of::<WINDOWPLACEMENT>() as u32,
            // A window already shown takes the placement now; a hidden one
            // stays hidden and maximizes when it is first shown.
            showCmd: match (visible, saved.maximized) {
                (false, _) => SW_HIDE.0 as u32,
                (true, true) => SW_SHOWMAXIMIZED.0 as u32,
                (true, false) => SW_SHOWNORMAL.0 as u32,
            },
            rcNormalPosition: rect,
            ..Default::default()
        };
        if restore(
            &restored,
            || unsafe { GetDpiForWindow(hwnd) },
            |p| unsafe { SetWindowPlacement(hwnd, p) }.is_ok(),
        ) {
            MAXIMIZE_ON_SHOW.store(saved.maximized && !visible, Ordering::Relaxed);
        }
    }
    let _ = FILE.set(file);
    WINDOW.store(hwnd.0 as isize, Ordering::Relaxed);
    unsafe {
        let _ = SetWindowSubclass(hwnd, Some(window_proc), SUBCLASS, 0);
    }
}

// Keep the shell's minimized and maximized placements intact. Re-evaluate
// the normal frame once Windows has actually restored it.
fn defer_until_normal(visible: bool, iconic: bool, zoomed: bool) -> bool {
    visible && (iconic || zoomed)
}

/// Moves an unreachable window back inside an active work area without
/// showing or activating it.
fn ensure_on_screen(hwnd: HWND) {
    let visible = unsafe { IsWindowVisible(hwnd).as_bool() };
    let defer = defer_until_normal(visible, unsafe { IsIconic(hwnd).as_bool() }, unsafe {
        IsZoomed(hwnd).as_bool()
    });
    CHECK_ON_RESTORE.store(defer, Ordering::Relaxed);
    if defer {
        return;
    }
    let dpi = || unsafe { GetDpiForWindow(hwnd) };
    if !visible {
        let Some(mut saved) = placement(hwnd) else {
            return;
        };
        let wanted = chosen().map_or(saved.rcNormalPosition, |c| c.at(display_dpi(c.rect)));
        let fitted = fit_to_work_areas(wanted, &work_areas(Coordinates::Placement));
        if fitted != saved.rcNormalPosition {
            saved.rcNormalPosition = fitted;
            saved.showCmd = SW_HIDE.0 as u32;
            restore(&saved, dpi, |p| {
                unsafe { SetWindowPlacement(hwnd, p) }.is_ok()
            });
        }
        return;
    }
    // A snapped window's restore rectangle can differ from its actual frame.
    let mut frame = RECT::default();
    if unsafe { GetWindowRect(hwnd, &mut frame) }.is_err() {
        return;
    }
    let fitted = fit_to_work_areas(frame, &work_areas(Coordinates::Screen));
    if fitted != frame {
        restore(&fitted, dpi, |r| {
            unsafe {
                SetWindowPos(
                    hwnd,
                    None,
                    r.left,
                    r.top,
                    r.right - r.left,
                    r.bottom - r.top,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                )
            }
            .is_ok()
        });
    }
}

fn apply_maximize_on_show(hwnd: HWND) {
    if !MAXIMIZE_ON_SHOW.swap(false, Ordering::Relaxed) {
        return;
    }
    if let Some(mut saved) = placement(hwnd) {
        // Restore a maximized placement without activating the user's desktop.
        saved.flags = WPF_RESTORETOMAXIMIZED;
        saved.showCmd = SW_SHOWMINNOACTIVE.0 as u32;
        unsafe {
            let _ = SetWindowPlacement(hwnd, &saved);
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        }
    }
}

/// Before the window is shown: keeps its normal placement on-screen and
/// applies a maximized placement saved while it was hidden.
pub fn prepare_show(hwnd: HWND) {
    ensure_on_screen(hwnd);
    apply_maximize_on_show(hwnd);
}

/// Saves the current placement (also before the process exits).
pub fn flush() {
    if SUPPRESSED.load(Ordering::Acquire) {
        return;
    }
    let hwnd = HWND(WINDOW.load(Ordering::Relaxed) as *mut _);
    if hwnd.0.is_null() || crate::window_motion::changing_visibility() {
        return;
    }
    let Some(file) = FILE.get() else {
        return;
    };
    if let Some(p) = placement(hwnd) {
        let hidden = !unsafe { IsWindowVisible(hwnd).as_bool() };
        let r = chosen()
            .filter(|_| hidden)
            .map_or(p.rcNormalPosition, |c| c.rect);
        let maximized = MAXIMIZE_ON_SHOW.load(Ordering::Relaxed)
            || unsafe { IsZoomed(hwnd).as_bool() }
            || (unsafe { IsIconic(hwnd).as_bool() } && p.flags.contains(WPF_RESTORETOMAXIMIZED));
        let saved = WindowPlacement {
            rect: [r.left, r.top, r.right, r.bottom],
            maximized,
        };
        if let Err(error) = argus_app::preferences::save_window(file, saved) {
            argus_core::diagnostics::warn(
                "save window placement",
                argus_core::diagnostics::io(&error),
            );
        }
    }
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    if matches!(msg, WM_CLOSE | WM_QUERYENDSESSION | WM_EXITSIZEMOVE) {
        flush();
    }
    let result = unsafe { DefSubclassProc(hwnd, msg, wp, lp) };
    if msg == WM_DISPLAYCHANGE {
        ensure_on_screen(hwnd);
    }
    if msg == WM_SIZE
        && wp.0 == SIZE_RESTORED as usize
        && CHECK_ON_RESTORE.swap(false, Ordering::Relaxed)
    {
        ensure_on_screen(hwnd);
    }
    if msg == WM_WINDOWPOSCHANGED && !crate::window_motion::changing_visibility() {
        if unsafe { IsWindowVisible(hwnd).as_bool() } {
            apply_maximize_on_show(hwnd);
            if let Some(p) = placement(hwnd) {
                choose(p.rcNormalPosition);
            }
        }
        unsafe {
            SetTimer(Some(hwnd), TIMER, 500, Some(settled));
        }
    }
    result
}

unsafe extern "system" fn settled(hwnd: HWND, _: u32, id: usize, _: u32) {
    unsafe {
        let _ = KillTimer(Some(hwnd), id);
    }
    flush();
}

#[cfg(test)]
mod tests {
    use super::{
        Coordinates, RECT, SW_HIDE, SW_SHOWNORMAL, WINDOWPLACEMENT, fit_to_work_areas, restore,
        work_area,
    };
    use std::cell::Cell;

    fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT {
            left,
            top,
            right,
            bottom,
        }
    }

    #[test]
    fn screen_changes_wait_for_the_normal_frame_and_refit_at_the_new_dpi() {
        assert!(super::defer_until_normal(true, true, false));
        assert!(super::defer_until_normal(true, false, true));
        assert!(!super::defer_until_normal(false, false, true));
        assert!(!super::defer_until_normal(true, false, false));
        let laptop = rect(0, 0, 2560, 1368);
        let fitted = fit_to_work_areas(rect(98, 1366, 2676, 2196), &[laptop]);
        let placement = WINDOWPLACEMENT {
            rcNormalPosition: fitted,
            ..Default::default()
        };
        let dpi = Cell::new(96);
        let mut calls = Vec::new();
        assert!(restore(
            &placement,
            || dpi.get(),
            |p| {
                dpi.set(144);
                calls.push(p.rcNormalPosition);
                true
            }
        ));
        assert_eq!(calls, vec![rect(0, 538, 2560, 1368); 2]);
    }

    #[test]
    fn a_frame_kept_while_hidden_follows_a_changed_scale() {
        let kept = super::Chosen {
            rect: rect(608, 208, 1952, 1191),
            dpi: 96,
        };
        assert_eq!(kept.at(96), kept.rect);
        assert_eq!(kept.at(144), rect(608, 208, 608 + 2016, 208 + 1475));
        assert_eq!(kept.at(0), kept.rect, "unread");
    }

    #[test]
    fn a_thin_overlap_still_prefers_its_own_work_area() {
        let primary = rect(0, 0, 1920, 1040);
        let right = rect(1920, 0, 3840, 1040);
        let lost = rect(1100, 1030, 1900, 1830);
        assert_eq!(
            fit_to_work_areas(lost, &[primary, right]),
            rect(1100, 240, 1900, 1040)
        );
        let left = rect(-1920, 0, 0, 1040);
        assert_eq!(
            fit_to_work_areas(rect(-1900, 1030, -1100, 1830), &[primary, left]),
            rect(-1900, 240, -1100, 1040)
        );
    }

    #[test]
    fn repeated_restores_keep_the_saved_physical_frame() {
        for (from, to, left, width, height, scaled) in [
            (168, 96, 2700, 1421, 1003, (812, 573)),
            (144, 96, 3900, 1445, 1036, (963, 691)),
            (144, 96, 2700, 907, 804, (605, 536)),
            (96, 144, -1800, 1001, 701, (1502, 1052)),
            (144, 144, 300, 1445, 1036, (1445, 1036)),
        ] {
            let original = RECT {
                left,
                top: 16,
                right: left + width,
                bottom: 16 + height,
            };
            let mut frame = original;
            for show in [SW_SHOWNORMAL, SW_HIDE] {
                let saved = WINDOWPLACEMENT {
                    rcNormalPosition: frame,
                    showCmd: show.0 as u32,
                    ..Default::default()
                };
                let dpi = Cell::new(from);
                let mut passes = Vec::new();
                assert!(restore(
                    &saved,
                    || dpi.get(),
                    |p| {
                        assert_eq!(p.showCmd, saved.showCmd);
                        // Model GPUI accepting the system's suggested frame on a
                        // DPI change. The next launch reads back the final frame.
                        let old = dpi.replace(to) as i32;
                        let scale = |px: i32| (px * to as i32 + old / 2) / old;
                        frame = p.rcNormalPosition;
                        frame.right = frame.left + scale(frame.right - frame.left);
                        frame.bottom = frame.top + scale(frame.bottom - frame.top);
                        passes.push((frame.right - frame.left, frame.bottom - frame.top));
                        true
                    }
                ));
                assert_eq!(passes[0], scaled);
                assert_eq!(passes.len(), if from == to { 1 } else { 2 });
                assert_eq!(frame, original);
            }
        }
    }

    #[test]
    fn off_screen_and_barely_overlapping_rects_are_clamped_into_nearest_work_area() {
        let laptop = rect(0, 0, 2560, 1368);
        // Saved on a disconnected monitor below the laptop: only 2 px intersect
        // the bottom of the work area and the width exceeds the remaining display.
        assert_eq!(
            fit_to_work_areas(rect(98, 1366, 2676, 2196), &[laptop]),
            rect(0, 538, 2560, 1368)
        );
        // Completely off-screen to the right, left, and above.
        assert_eq!(
            fit_to_work_areas(rect(2700, 100, 3900, 900), &[laptop]),
            rect(1360, 100, 2560, 900)
        );
        assert_eq!(
            fit_to_work_areas(rect(-1600, 80, -400, 880), &[laptop]),
            rect(0, 80, 1200, 880)
        );
        assert_eq!(
            fit_to_work_areas(rect(200, -100, 1400, 700), &[laptop]),
            rect(200, 0, 1400, 800)
        );
        // Only a 20 px sliver peeking in from the right edge is unreachable.
        assert_eq!(
            fit_to_work_areas(rect(2540, 100, 3740, 900), &[laptop]),
            rect(1360, 100, 2560, 900)
        );
        // With two displays remaining, an unplugged third display far to the
        // right clamps onto the nearer secondary display.
        let primary = rect(0, 0, 1920, 1040);
        let right = rect(1920, 0, 3840, 1040);
        assert_eq!(
            fit_to_work_areas(rect(4000, 100, 5200, 900), &[primary, right]),
            rect(2640, 100, 3840, 900)
        );
        // No known work areas leaves the saved rect untouched.
        assert_eq!(
            fit_to_work_areas(rect(98, 1366, 2676, 2196), &[]),
            rect(98, 1366, 2676, 2196)
        );
    }

    #[test]
    fn reachable_single_and_multi_monitor_rects_are_preserved() {
        let primary = rect(0, 0, 2560, 1368);
        let left = rect(-1920, 0, 0, 1040);
        let above = rect(0, -1440, 2560, 0);

        for saved in [
            // Normal window inside the primary display.
            rect(200, 100, 1400, 900),
            // Aero-snapped left half with Windows' invisible 7 px shadow border.
            rect(-7, 0, 1287, 1375),
            // Window placed on a connected monitor to the left.
            rect(-1500, 40, -200, 850),
            // Window spanning two vertically stacked displays with its title bar
            // reachable on the upper display.
            rect(100, -100, 1300, 700),
        ] {
            assert_eq!(fit_to_work_areas(saved, &[primary, left, above]), saved);
        }
    }

    #[test]
    fn placements_exclude_each_monitors_own_taskbar_insets() {
        let primary = rect(0, 0, 1920, 1080);
        let right = rect(1920, 0, 3840, 1080);
        let works = [
            work_area(primary, rect(0, 48, 1920, 1080), Coordinates::Placement),
            work_area(right, right, Coordinates::Placement),
        ];
        assert_eq!(works, [rect(0, 0, 1920, 1032), right]);
        assert_eq!(
            fit_to_work_areas(rect(4000, -100, 5200, 700), &works),
            rect(2640, 0, 3840, 800)
        );
        let left = rect(-2560, 0, 0, 1440);
        assert_eq!(
            work_area(left, rect(-2500, 48, 0, 1440), Coordinates::Placement),
            rect(-2560, 0, -60, 1392)
        );
    }

    #[test]
    fn visible_frames_use_screen_coordinates_including_the_taskbar() {
        let whole = rect(-2560, 0, 0, 1440);
        let work = rect(-2560, 48, 0, 1368);
        let screen = work_area(whole, work, Coordinates::Screen);
        let snapped = rect(-2567, 48, -1273, 1375);
        assert_eq!(fit_to_work_areas(snapped, &[screen]), snapped);
        assert_eq!(
            fit_to_work_areas(rect(-2000, 0, -600, 900), &[screen]),
            rect(-2000, 48, -600, 948)
        );
    }
}
