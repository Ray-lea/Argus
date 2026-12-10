use argus_app::ports::{DialogPromptPort, PromptKind};

#[cfg(windows)]
pub struct Win32DialogPrompt;

#[cfg(windows)]
impl DialogPromptPort for Win32DialogPrompt {
    fn confirm(&self, owner_window: usize, title: &str, message: &str, kind: PromptKind) -> bool {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::UI::WindowsAndMessaging::{
            IDRETRY, IDYES, MB_DEFBUTTON2, MB_ICONWARNING, MB_RETRYCANCEL, MB_YESNO, MessageBoxW,
        };
        use windows::core::PCWSTR;

        let owner = (owner_window != 0).then_some(HWND(owner_window as *mut _));
        let title: Vec<u16> = title.encode_utf16().chain(Some(0)).collect();
        let message: Vec<u16> = message.encode_utf16().chain(Some(0)).collect();
        let (flags, affirmative) = match kind {
            PromptKind::YesNoWarningDefaultNo => (MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2, IDYES),
            PromptKind::RetryCancelWarning => (MB_RETRYCANCEL | MB_ICONWARNING, IDRETRY),
        };
        unsafe {
            MessageBoxW(
                owner,
                PCWSTR(message.as_ptr()),
                PCWSTR(title.as_ptr()),
                flags,
            ) == affirmative
        }
    }
}

pub fn run_mode() -> Option<i32> {
    #[cfg(windows)]
    {
        argus_app::installer::run_mode(&Win32DialogPrompt)
    }
    #[cfg(not(windows))]
    {
        None
    }
}
