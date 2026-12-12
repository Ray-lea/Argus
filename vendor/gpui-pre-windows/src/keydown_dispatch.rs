//! Routes accelerator key-down messages through the window's subclass chain
//! before handling them in GPUI so native window subclasses observe the
//! message context during `WM_KEYDOWN` / `WM_SYSKEYDOWN` just as they do
//! during `WM_KEYUP` / `WM_SYSKEYUP`.
use std::cell::Cell;
use windows::Win32::{
    Foundation::{HWND, LRESULT},
    UI::WindowsAndMessaging::{MSG, SendMessageW},
};

thread_local! {
    static TRANSLATING: Cell<Option<HWND>> = const { Cell::new(None) };
}

struct Restore(Option<HWND>);
impl Drop for Restore {
    fn drop(&mut self) {
        TRANSLATING.set(self.0);
    }
}

/// Dispatches `msg` through `msg.hwnd`'s window procedure (and subclasses)
/// while marking it as an accelerator pass, returning `true` when handled.
pub(crate) fn dispatch_keydown(msg: &MSG) -> bool {
    let _restore = Restore(TRANSLATING.replace(Some(msg.hwnd)));
    let result = unsafe { SendMessageW(msg.hwnd, msg.message, Some(msg.wParam), Some(msg.lParam)) };
    result == LRESULT(0)
}

/// Consumes the accelerator mark for `hwnd` so `WindowsWindowInner::handle_msg`
/// handles the key-down once and leaves subsequent `DispatchMessageW` passes
/// (when unhandled) to `DefWindowProcW`.
pub(super) fn take_translating(hwnd: HWND) -> bool {
    if TRANSLATING.get() == Some(hwnd) {
        TRANSLATING.set(None);
        true
    } else {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::{TRANSLATING, dispatch_keydown, take_translating};
    use std::cell::RefCell;
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, MSG, RegisterClassW, SendMessageW,
        UnregisterClassW, WM_KEYDOWN, WM_SYSKEYDOWN, WNDCLASSW, WS_POPUP,
    };
    use windows::core::w;

    thread_local! {
        static SUBCLASS_VK: std::cell::Cell<Option<u16>> = const { std::cell::Cell::new(None) };
        static OBSERVED: RefCell<Vec<(u32, Option<u16>, bool)>> = const { RefCell::new(Vec::new()) };
        static HANDLE_RESULT: std::cell::Cell<isize> = const { std::cell::Cell::new(0) };
    }

    struct RestoreVk(Option<u16>);
    impl Drop for RestoreVk {
        fn drop(&mut self) {
            SUBCLASS_VK.set(self.0);
        }
    }

    unsafe extern "system" fn subclass_proc(
        hwnd: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
        _: usize,
        _: usize,
    ) -> LRESULT {
        let vk = matches!(message, WM_KEYDOWN | WM_SYSKEYDOWN).then_some(wparam.0 as u16);
        let _restore = RestoreVk(SUBCLASS_VK.replace(vk));
        unsafe { DefSubclassProc(hwnd, message, wparam, lparam) }
    }

    unsafe extern "system" fn window_proc(
        hwnd: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if matches!(message, WM_KEYDOWN | WM_SYSKEYDOWN) {
            let translating = take_translating(hwnd);
            OBSERVED.with_borrow_mut(|events| {
                events.push((message, SUBCLASS_VK.get(), translating));
            });
            if translating {
                return LRESULT(HANDLE_RESULT.get());
            }
        }
        unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
    }

    #[test]
    fn accelerator_keydown_passes_through_subclass_once() {
        let instance = unsafe { GetModuleHandleW(None) }.unwrap();
        let class = WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            hInstance: instance.into(),
            lpszClassName: w!("GpuiKeydownDispatchTest"),
            ..Default::default()
        };
        assert_ne!(unsafe { RegisterClassW(&class) }, 0);
        let hwnd = unsafe {
            CreateWindowExW(
                Default::default(),
                class.lpszClassName,
                w!(""),
                WS_POPUP,
                0,
                0,
                1,
                1,
                None,
                None,
                Some(instance.into()),
                None,
            )
        }
        .unwrap();
        assert!(unsafe { SetWindowSubclass(hwnd, Some(subclass_proc), 1, 0) }.as_bool());
        OBSERVED.with_borrow_mut(Vec::clear);

        // Handled keydown (e.g. VK_NUMPAD0 = 0x60) reaches the subclass and returns true.
        HANDLE_RESULT.set(0);
        let handled = dispatch_keydown(&MSG {
            hwnd,
            message: WM_KEYDOWN,
            wParam: WPARAM(0x60),
            lParam: LPARAM(1),
            ..Default::default()
        });
        assert!(handled);
        assert!(TRANSLATING.get().is_none());

        // Unhandled syskeydown returns false, and a subsequent DispatchMessageW pass
        // does not trigger accelerator handling a second time.
        HANDLE_RESULT.set(1);
        let unhandled = dispatch_keydown(&MSG {
            hwnd,
            message: WM_SYSKEYDOWN,
            wParam: WPARAM(0x30),
            lParam: LPARAM(1),
            ..Default::default()
        });
        assert!(!unhandled);
        assert!(TRANSLATING.get().is_none());
        unsafe {
            SendMessageW(hwnd, WM_SYSKEYDOWN, Some(WPARAM(0x30)), Some(LPARAM(1)));
        }

        let events = OBSERVED.take();
        unsafe {
            DestroyWindow(hwnd).unwrap();
            UnregisterClassW(class.lpszClassName, Some(instance.into())).unwrap();
        }

        assert_eq!(
            events,
            vec![
                (WM_KEYDOWN, Some(0x60), true),
                (WM_SYSKEYDOWN, Some(0x30), true),
                (WM_SYSKEYDOWN, Some(0x30), false),
            ]
        );
    }
}
