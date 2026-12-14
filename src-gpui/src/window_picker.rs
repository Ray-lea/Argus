//! System Informer–style crosshair window picker: captures the pointer from
//! the toolbar button, lowers the main window behind other windows once a drag
//! begins, highlights the window under the crosshair with a click-through
//! layered frame, and reports the picked process instance on release.
use std::cell::RefCell;
use std::sync::OnceLock;

use argus_core::app_windows::{PickedWindow, pick_at};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION,
    CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC,
    MONITOR_DEFAULTTONEAREST, MonitorFromRect, ReleaseDC, SelectObject,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetCapture, SetCapture, VK_ESCAPE, VK_LBUTTON, VK_RBUTTON,
};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GWL_EXSTYLE, GetCursorPos, GetForegroundWindow,
    GetSystemMetrics, GetWindowLongPtrW, HTTRANSPARENT, HWND_BOTTOM, HWND_TOP, HWND_TOPMOST,
    IDC_ARROW, IDC_CROSS, IsWindow, LoadCursorW, MA_NOACTIVATE, PostMessageW, RegisterClassExW,
    SM_CXDRAG, SM_CXVIRTUALSCREEN, SM_CYDRAG, SM_CYVIRTUALSCREEN, SM_SWAPBUTTON, SM_XVIRTUALSCREEN,
    SM_YVIRTUALSCREEN, SW_HIDE, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
    SetCursor, SetWindowPos, ShowWindow, ULW_ALPHA, UpdateLayeredWindow, WM_APP, WM_CAPTURECHANGED,
    WM_ERASEBKGND, WM_KEYDOWN, WM_KILLFOCUS, WM_LBUTTONDBLCLK, WM_LBUTTONUP, WM_MOUSEACTIVATE,
    WM_MOUSEMOVE, WM_NCDESTROY, WM_NCHITTEST, WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SETCURSOR,
    WM_SYSKEYDOWN, WNDCLASSEXW, WS_DISABLED, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::w;

use crate::native_runtime::{Host, HostEvent, WindowPickOutcome};

const SUBCLASS: usize = 0x4152_5750;
const WM_PICKER_START: u32 = WM_APP + 0x4D;
const WM_PICKER_CANCEL: u32 = WM_APP + 0x4E;
const OUT_OF_BOUNDS_LPARAM: LPARAM =
    LPARAM(((-1i16 as u16 as isize) & 0xffff) | (((-1i16 as u16 as isize) & 0xffff) << 16));

const fn premul_bgra(r: u8, g: u8, b: u8, a: u8) -> u32 {
    let pr = ((r as u32 * a as u32 + 127) / 255) as u8;
    let pg = ((g as u32 * a as u32 + 127) / 255) as u8;
    let pb = ((b as u32 * a as u32 + 127) / 255) as u8;
    u32::from_le_bytes([pb, pg, pr, a])
}

const OUTER_STROKE: u32 = premul_bgra(12, 24, 38, 150);
const ACCENT_BORDER: u32 = premul_bgra(56, 189, 248, 238);
const INNER_TINT: u32 = premul_bgra(56, 189, 248, 24);

struct PickerState {
    host: Host,
    session: RefCell<Option<Session>>,
}

struct Session {
    origin: POINT,
    keep_topmost: bool,
    lowered: bool,
    dragged: bool,
    target: Option<PickedWindow>,
    overlay: Overlay,
}

fn with_taken_session(slot: &RefCell<Option<Session>>, finish: impl FnOnce(Session)) {
    // Releasing capture or destroying the overlay can call the window procedure again.
    let taken = slot.take();
    if let Some(session) = taken {
        finish(session);
    }
}

fn state(hwnd: HWND) -> Option<*const PickerState> {
    crate::subclass::data(hwnd, Some(procedure), SUBCLASS).map(|value| value as *const PickerState)
}

pub(crate) fn install(host: &Host, hwnd: HWND) {
    if state(hwnd).is_some() {
        return;
    }
    let data = Box::into_raw(Box::new(PickerState {
        host: host.clone(),
        session: RefCell::new(None),
    }));
    if !unsafe { SetWindowSubclass(hwnd, Some(procedure), SUBCLASS, data as usize) }.as_bool() {
        unsafe {
            drop(Box::from_raw(data));
        }
        argus_core::diagnostics::windows_failure(
            "window picker subclass",
            &windows::core::Error::from_thread(),
        );
    }
}

/// Starts a crosshair targeting session from a press on the toolbar button.
/// Posted asynchronously so capture and Z-order changes run outside GPUI's
/// input borrow. Never runs in `--test` instances.
pub(crate) fn start(host: &Host) {
    if gpui_kit::gpui::windows_system_pointer_ignored() {
        return;
    }
    if let Some(hwnd) = host.get_window("main").and_then(|w| w.hwnd().ok())
        && state(hwnd).is_some()
    {
        unsafe {
            let _ = PostMessageW(Some(hwnd), WM_PICKER_START, WPARAM(0), LPARAM(0));
        }
    }
}

/// Cancels an active targeting session, if one is running.
pub(crate) fn cancel(host: &Host) {
    if gpui_kit::gpui::windows_system_pointer_ignored() {
        return;
    }
    if let Some(hwnd) = host.get_window("main").and_then(|w| w.hwnd().ok())
        && state(hwnd).is_some()
    {
        unsafe {
            let _ = PostMessageW(Some(hwnd), WM_PICKER_CANCEL, WPARAM(0), LPARAM(0));
        }
    }
}

fn cursor() -> POINT {
    let mut point = POINT::default();
    let _ = unsafe { GetCursorPos(&mut point) };
    point
}

fn drag_threshold() -> (i32, i32) {
    unsafe {
        (
            GetSystemMetrics(SM_CXDRAG).max(2),
            GetSystemMetrics(SM_CYDRAG).max(2),
        )
    }
}

/// Whether the physical button mapped to logical Left is currently down.
pub(crate) fn primary_mouse_button_is_down() -> bool {
    let vk = if unsafe { GetSystemMetrics(SM_SWAPBUTTON) } != 0 {
        VK_RBUTTON.0 as i32
    } else {
        VK_LBUTTON.0 as i32
    };
    (unsafe { GetAsyncKeyState(vk) } as u16 & 0x8000) != 0
}

fn set_crosshair_cursor() {
    if let Ok(cross) = unsafe { LoadCursorW(None, IDC_CROSS) } {
        unsafe {
            let _ = SetCursor(Some(cross));
        }
    }
}

fn restore_arrow_cursor() {
    if let Ok(arrow) = unsafe { LoadCursorW(None, IDC_ARROW) } {
        unsafe {
            let _ = SetCursor(Some(arrow));
        }
    }
}

fn restore_z_order(hwnd: HWND, session: &Session, raise_normal: bool) {
    if !session.lowered {
        return;
    }
    unsafe {
        if session.keep_topmost {
            let _ = SetWindowPos(
                hwnd,
                Some(HWND_TOPMOST),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        } else if raise_normal {
            let _ = SetWindowPos(
                hwnd,
                Some(HWND_TOP),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
            crate::activation::refresh_obstruction(hwnd);
        }
    }
}

fn finish_session(
    hwnd: HWND,
    picker: &PickerState,
    mut session: Session,
    outcome: WindowPickOutcome,
    release_via_gpui: bool,
    raise_normal: bool,
) {
    session.overlay.destroy();
    restore_z_order(hwnd, &session, raise_normal);
    restore_arrow_cursor();
    if release_via_gpui && unsafe { GetCapture() } == hwnd {
        // Forwarding an out-of-bounds WM_LBUTTONUP lets GPUI release capture once
        // without logging an error and clears the pressed state on the button.
        unsafe {
            let _ = DefSubclassProc(hwnd, WM_LBUTTONUP, WPARAM(0), OUT_OF_BOUNDS_LPARAM);
        }
    }
    picker.host.emit(HostEvent::WindowPicked(outcome));
}

unsafe extern "system" fn procedure(
    hwnd: HWND,
    message: u32,
    w: WPARAM,
    l: LPARAM,
    id: usize,
    data: usize,
) -> LRESULT {
    if crate::shell::ignores_pointer(message) {
        return unsafe { DefSubclassProc(hwnd, message, w, l) };
    }
    let picker = unsafe { &*(data as *const PickerState) };

    match message {
        WM_PICKER_START => {
            if picker.session.borrow().is_some() {
                return LRESULT(0);
            }
            if !primary_mouse_button_is_down() {
                picker
                    .host
                    .emit(HostEvent::WindowPicked(WindowPickOutcome::Clicked));
                return LRESULT(0);
            }
            let keep_topmost =
                (unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) } as u32 & WS_EX_TOPMOST.0 != 0)
                    && !crate::activation::temporarily_raised(hwnd);
            unsafe {
                SetCapture(hwnd);
            }
            set_crosshair_cursor();
            picker.session.replace(Some(Session {
                origin: cursor(),
                keep_topmost,
                lowered: false,
                dragged: false,
                target: None,
                overlay: Overlay::default(),
            }));
            return LRESULT(0);
        }
        WM_PICKER_CANCEL => {
            with_taken_session(&picker.session, |session| {
                let active = unsafe { GetForegroundWindow() } == hwnd;
                finish_session(
                    hwnd,
                    picker,
                    session,
                    WindowPickOutcome::Cancelled,
                    true,
                    active,
                );
            });
            return LRESULT(0);
        }
        WM_SETCURSOR if picker.session.borrow().is_some() => {
            set_crosshair_cursor();
            return LRESULT(1);
        }
        WM_MOUSEMOVE if picker.session.borrow().is_some() => {
            let Some(mut session) = picker.session.take() else {
                return LRESULT(0);
            };
            set_crosshair_cursor();
            let now = cursor();
            if !session.dragged {
                let (tx, ty) = drag_threshold();
                if (now.x - session.origin.x).abs() >= tx || (now.y - session.origin.y).abs() >= ty
                {
                    session.dragged = true;
                    crate::activation::clear_temporary(hwnd);
                    if unsafe {
                        SetWindowPos(
                            hwnd,
                            Some(HWND_BOTTOM),
                            0,
                            0,
                            0,
                            0,
                            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                        )
                    }
                    .is_ok()
                    {
                        session.lowered = true;
                    }
                }
            }
            if session.dragged {
                let picked = pick_at(now.x, now.y, Some(std::process::id()));
                session.target = picked;
                match picked {
                    Some(target) => session.overlay.show(target.bounds),
                    None => session.overlay.hide(),
                }
            }
            if unsafe { GetCapture() } == hwnd && picker.session.borrow().is_none() {
                picker.session.replace(Some(session));
            } else {
                session.overlay.destroy();
            }
            return LRESULT(0);
        }
        WM_LBUTTONUP if picker.session.borrow().is_some() => {
            let Some(mut session) = picker.session.take() else {
                return LRESULT(0);
            };
            let outcome = if !session.dragged {
                WindowPickOutcome::Clicked
            } else {
                let now = cursor();
                let picked =
                    pick_at(now.x, now.y, Some(std::process::id())).or(session.target.take());
                match picked {
                    Some(target) => WindowPickOutcome::Picked {
                        pid: u64::from(target.pid),
                        create_time: target.create_time.map(Into::into),
                    },
                    None => WindowPickOutcome::Cancelled,
                }
            };
            finish_session(hwnd, picker, session, outcome, true, true);
            return LRESULT(0);
        }
        WM_RBUTTONDOWN | WM_RBUTTONUP | WM_LBUTTONDBLCLK if picker.session.borrow().is_some() => {
            if message == WM_RBUTTONDOWN {
                with_taken_session(&picker.session, |session| {
                    finish_session(
                        hwnd,
                        picker,
                        session,
                        WindowPickOutcome::Cancelled,
                        true,
                        true,
                    );
                });
            }
            return LRESULT(0);
        }
        WM_KEYDOWN | WM_SYSKEYDOWN
            if w.0 == VK_ESCAPE.0 as usize && picker.session.borrow().is_some() =>
        {
            with_taken_session(&picker.session, |session| {
                finish_session(
                    hwnd,
                    picker,
                    session,
                    WindowPickOutcome::Cancelled,
                    true,
                    true,
                );
            });
            return LRESULT(0);
        }
        WM_CAPTURECHANGED | WM_KILLFOCUS if picker.session.borrow().is_some() => {
            with_taken_session(&picker.session, |session| {
                let active = unsafe { GetForegroundWindow() } == hwnd;
                finish_session(
                    hwnd,
                    picker,
                    session,
                    WindowPickOutcome::Cancelled,
                    message == WM_KILLFOCUS,
                    active,
                );
            });
        }
        WM_NCDESTROY => unsafe {
            with_taken_session(&picker.session, |mut session| {
                session.overlay.destroy();
            });
            let _ = RemoveWindowSubclass(hwnd, Some(procedure), id);
            let result = DefSubclassProc(hwnd, message, w, l);
            drop(Box::from_raw(data as *mut PickerState));
            return result;
        },
        _ => {}
    }
    unsafe { DefSubclassProc(hwnd, message, w, l) }
}

#[derive(Default)]
struct Overlay {
    hwnd: Option<HWND>,
    shown: bool,
    last_bounds: Option<[i32; 4]>,
}

impl Overlay {
    fn ensure_window(&mut self) -> Option<HWND> {
        if let Some(hwnd) = self.hwnd
            && unsafe { IsWindow(Some(hwnd)) }.as_bool()
        {
            return Some(hwnd);
        }
        static CLASS: OnceLock<bool> = OnceLock::new();
        let hinstance = unsafe { GetModuleHandleW(None) }.ok()?;
        let registered = *CLASS.get_or_init(|| {
            let wc = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(overlay_proc),
                hInstance: hinstance.into(),
                lpszClassName: w!("ArgusWindowPickerOverlay"),
                ..Default::default()
            };
            unsafe { RegisterClassExW(&wc) != 0 }
        });
        if !registered {
            return None;
        }
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_LAYERED
                    | WS_EX_TRANSPARENT
                    | WS_EX_TOOLWINDOW
                    | WS_EX_TOPMOST
                    | WS_EX_NOACTIVATE,
                w!("ArgusWindowPickerOverlay"),
                w!(""),
                WS_POPUP | WS_DISABLED,
                0,
                0,
                1,
                1,
                None,
                None,
                Some(hinstance.into()),
                None,
            )
        }
        .ok()?;
        self.hwnd = Some(hwnd);
        self.shown = false;
        self.last_bounds = None;
        Some(hwnd)
    }

    fn show(&mut self, raw_bounds: [i32; 4]) {
        let Some(bounds) = clamp_bounds(raw_bounds) else {
            self.hide();
            return;
        };
        if self.shown && self.last_bounds == Some(bounds) {
            return;
        }
        let Some(hwnd) = self.ensure_window() else {
            return;
        };
        let width = (bounds[2] - bounds[0]) as usize;
        let height = (bounds[3] - bounds[1]) as usize;
        let border = dpi_border(bounds);

        if !update_layered_frame(hwnd, bounds, width, height, border) {
            return;
        }
        self.last_bounds = Some(bounds);
        if !self.shown {
            self.shown = true;
            unsafe {
                let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                let _ = SetWindowPos(
                    hwnd,
                    Some(HWND_TOPMOST),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                );
            }
        }
    }

    fn hide(&mut self) {
        if self.shown
            && let Some(hwnd) = self.hwnd
            && unsafe { IsWindow(Some(hwnd)) }.as_bool()
        {
            unsafe {
                let _ = ShowWindow(hwnd, SW_HIDE);
            }
        }
        self.shown = false;
        self.last_bounds = None;
    }

    fn destroy(&mut self) {
        self.shown = false;
        self.last_bounds = None;
        if let Some(hwnd) = self.hwnd.take()
            && unsafe { IsWindow(Some(hwnd)) }.as_bool()
        {
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
        }
    }
}

impl Drop for Overlay {
    fn drop(&mut self) {
        self.destroy();
    }
}

unsafe extern "system" fn overlay_proc(hwnd: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match message {
        WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_ERASEBKGND => LRESULT(1),
        _ => unsafe { DefWindowProcW(hwnd, message, w, l) },
    }
}

fn clamp_bounds(bounds: [i32; 4]) -> Option<[i32; 4]> {
    let [mut left, mut top, mut right, mut bottom] = bounds;
    let vw = unsafe { GetSystemMetrics(SM_CXVIRTUALSCREEN) };
    let vh = unsafe { GetSystemMetrics(SM_CYVIRTUALSCREEN) };
    if vw > 0 && vh > 0 {
        let vx = unsafe { GetSystemMetrics(SM_XVIRTUALSCREEN) };
        let vy = unsafe { GetSystemMetrics(SM_YVIRTUALSCREEN) };
        left = left.max(vx);
        top = top.max(vy);
        right = right.min(vx + vw);
        bottom = bottom.min(vy + vh);
    }
    let width = right.saturating_sub(left);
    let height = bottom.saturating_sub(top);
    (width > 0 && height > 0 && width <= 16_384 && height <= 16_384)
        .then_some([left, top, right, bottom])
}

fn dpi_border(bounds: [i32; 4]) -> usize {
    let rect = RECT {
        left: bounds[0],
        top: bounds[1],
        right: bounds[2],
        bottom: bounds[3],
    };
    let monitor = unsafe { MonitorFromRect(&rect, MONITOR_DEFAULTTONEAREST) };
    let mut dpi_x = 96u32;
    let mut dpi_y = 96u32;
    if !monitor.is_invalid() {
        let _ = unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) };
    }
    ((3 * dpi_x + 48) / 96).clamp(2, 8) as usize
}

fn paint_frame(pixels: &mut [u32], width: usize, height: usize, border: usize) {
    debug_assert_eq!(pixels.len(), width * height);
    if width == 0 || height == 0 {
        return;
    }
    if width <= 2 || height <= 2 {
        pixels.fill(ACCENT_BORDER);
        return;
    }
    pixels.fill(INNER_TINT);

    // 1 px outer contrast ring so the frame stays legible over white or cyan surfaces.
    pixels[..width].fill(OUTER_STROKE);
    pixels[(height - 1) * width..].fill(OUTER_STROKE);
    for y in 1..height - 1 {
        let row = &mut pixels[y * width..(y + 1) * width];
        row[0] = OUTER_STROKE;
        row[width - 1] = OUTER_STROKE;
    }

    // Premultiplied sky-blue accent border inside the outer ring.
    let inner_end_x = (1 + border).min(width / 2);
    let inner_end_y = (1 + border).min(height / 2);
    for y in 1..inner_end_y {
        pixels[y * width + 1..(y + 1) * width - 1].fill(ACCENT_BORDER);
        let bottom = height - 1 - y;
        pixels[bottom * width + 1..(bottom + 1) * width - 1].fill(ACCENT_BORDER);
    }
    for y in inner_end_y..height.saturating_sub(inner_end_y) {
        let row = &mut pixels[y * width..(y + 1) * width];
        row[1..inner_end_x].fill(ACCENT_BORDER);
        row[width - inner_end_x..width - 1].fill(ACCENT_BORDER);
    }
}

fn update_layered_frame(
    hwnd: HWND,
    bounds: [i32; 4],
    width: usize,
    height: usize,
    border: usize,
) -> bool {
    let screen_dc = unsafe { GetDC(None) };
    if screen_dc.is_invalid() {
        return false;
    }
    let mem_dc = unsafe { CreateCompatibleDC(Some(screen_dc)) };
    if mem_dc.is_invalid() {
        unsafe {
            let _ = ReleaseDC(None, screen_dc);
        }
        return false;
    }
    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width as i32,
            // Top-down DIB so row 0 is the top edge.
            biHeight: -(height as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
    let Ok(dib) =
        (unsafe { CreateDIBSection(Some(screen_dc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0) })
    else {
        unsafe {
            let _ = DeleteDC(mem_dc);
            let _ = ReleaseDC(None, screen_dc);
        }
        return false;
    };
    if bits.is_null() {
        unsafe {
            let _ = DeleteObject(dib.into());
            let _ = DeleteDC(mem_dc);
            let _ = ReleaseDC(None, screen_dc);
        }
        return false;
    }

    // SAFETY: `CreateDIBSection` allocated `width * height` 32-bit pixels at `bits`.
    let pixels = unsafe { std::slice::from_raw_parts_mut(bits.cast::<u32>(), width * height) };
    paint_frame(pixels, width, height, border);

    let old = unsafe { SelectObject(mem_dc, dib.into()) };
    let pos = POINT {
        x: bounds[0],
        y: bounds[1],
    };
    let size = SIZE {
        cx: width as i32,
        cy: height as i32,
    };
    let src = POINT { x: 0, y: 0 };
    let blend = BLENDFUNCTION {
        BlendOp: AC_SRC_OVER as u8,
        BlendFlags: 0,
        SourceConstantAlpha: 255,
        AlphaFormat: AC_SRC_ALPHA as u8,
    };
    let ok = unsafe {
        UpdateLayeredWindow(
            hwnd,
            Some(screen_dc),
            Some(&pos),
            Some(&size),
            Some(mem_dc),
            Some(&src),
            COLORREF(0),
            Some(&blend),
            ULW_ALPHA,
        )
    }
    .is_ok();

    unsafe {
        let _ = SelectObject(mem_dc, old);
        let _ = DeleteObject(dib.into());
        let _ = DeleteDC(mem_dc);
        let _ = ReleaseDC(None, screen_dc);
    }
    ok
}

#[cfg(test)]
mod tests {
    use super::{
        ACCENT_BORDER, INNER_TINT, OUTER_STROKE, Overlay, Session, paint_frame, with_taken_session,
    };
    use std::cell::RefCell;
    use windows::Win32::System::StationsAndDesktops::{
        CreateDesktopW, DESKTOP_CREATEWINDOW, DESKTOP_ENUMERATE, DESKTOP_READOBJECTS,
        DESKTOP_WRITEOBJECTS, SetThreadDesktop,
    };
    use windows::Win32::System::Threading::GetCurrentThreadId;
    use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
    use windows::core::PCWSTR;

    #[test]
    fn finishing_picker_allows_synchronous_capture_change() {
        let slot = RefCell::new(Some(Session {
            origin: Default::default(),
            keep_topmost: false,
            lowered: false,
            dragged: true,
            target: None,
            overlay: Overlay::default(),
        }));
        let mut finished = 0;
        with_taken_session(&slot, |_| {
            finished += 1;
            assert!(slot.borrow().is_none());
            with_taken_session(&slot, |_| finished += 1);
        });
        assert_eq!(finished, 1);
    }

    #[test]
    fn highlight_frame_draws_outer_ring_accent_border_and_translucent_interior() {
        let (w, h, border) = (20, 16, 3);
        let mut pixels = vec![0u32; w * h];
        paint_frame(&mut pixels, w, h, border);

        // Outer 1 px contrast ring.
        assert_eq!(pixels[0], OUTER_STROKE);
        assert_eq!(pixels[w - 1], OUTER_STROKE);
        assert_eq!(pixels[(h - 1) * w], OUTER_STROKE);
        assert_eq!(pixels[5 * w], OUTER_STROKE);
        assert_eq!(pixels[5 * w + w - 1], OUTER_STROKE);

        // 3 px accent border at indices 1..=3 from each edge.
        assert_eq!(pixels[w + 5], ACCENT_BORDER);
        assert_eq!(pixels[3 * w + 5], ACCENT_BORDER);
        assert_eq!(pixels[(h - 2) * w + 5], ACCENT_BORDER);
        assert_eq!(pixels[6 * w + 1], ACCENT_BORDER);
        assert_eq!(pixels[6 * w + 3], ACCENT_BORDER);
        assert_eq!(pixels[6 * w + (w - 2)], ACCENT_BORDER);

        // Interior tint inside the border.
        assert_eq!(pixels[4 * w + 4], INNER_TINT);
        assert_eq!(pixels[8 * w + 10], INNER_TINT);
        assert_eq!(pixels[(h - 5) * w + (w - 5)], INNER_TINT);
    }

    #[test]
    fn overlay_window_lifecycle_stays_click_through_and_never_takes_foreground() {
        let handle = std::thread::spawn(|| unsafe {
            let name: Vec<u16> = format!(
                "ArgusPickerOverlay-{}-{}",
                std::process::id(),
                GetCurrentThreadId()
            )
            .encode_utf16()
            .chain(Some(0))
            .collect();
            let desktop = CreateDesktopW(
                PCWSTR(name.as_ptr()),
                PCWSTR::null(),
                None,
                Default::default(),
                DESKTOP_CREATEWINDOW.0
                    | DESKTOP_ENUMERATE.0
                    | DESKTOP_READOBJECTS.0
                    | DESKTOP_WRITEOBJECTS.0,
                None,
            )
            .expect("create isolated desktop");
            SetThreadDesktop(desktop).expect("bind thread to isolated desktop");

            let mut overlay = Overlay::default();
            overlay.show([80, 90, 320, 240]);
            assert!(overlay.shown);
            assert_eq!(overlay.last_bounds, Some([80, 90, 320, 240]));

            // While shown on screen, `pick_at` skips the click-through overlay itself.
            assert_eq!(argus_core::app_windows::pick_at(150, 150, None), None);

            let mut fg_pid = 0;
            GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut fg_pid));
            assert_ne!(fg_pid, std::process::id());

            overlay.hide();
            assert!(!overlay.shown);
            overlay.destroy();
            assert!(overlay.hwnd.is_none());
        });
        handle.join().unwrap();
    }
}
