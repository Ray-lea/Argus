//! Keep the password on the command worker, confined to the Windows prompt
//! and the one session connection it authorizes.

use argus_core::actions::ActionError;
use argus_core::sessions::{self, LogonSession};
use windows::Win32::Foundation::HWND;
use windows::Win32::Security::Credentials::{
    CREDUI_FLAGS_ALWAYS_SHOW_UI, CREDUI_FLAGS_DO_NOT_PERSIST, CREDUI_FLAGS_GENERIC_CREDENTIALS,
    CREDUI_FLAGS_KEEP_USERNAME, CREDUI_INFOW, CREDUI_MAX_USERNAME_LENGTH,
    CredUIPromptForCredentialsW,
};
use windows::core::{HSTRING, PCWSTR};
use zeroize::Zeroizing;

pub(super) fn connect(owner: usize, session: &LogonSession) -> Result<(), ActionError> {
    if !sessions::requires_password(session)? {
        return sessions::connect(session, &mut [0]);
    }

    let account = if session.domain.is_empty() {
        session.user.to_string()
    } else {
        format!("{}\\{}", session.domain, session.user)
    };
    let mut username = [0u16; CREDUI_MAX_USERNAME_LENGTH as usize + 1];
    let len = account.encode_utf16().count();
    if len >= username.len() || account.contains('\0') {
        return Err(ActionError::Refused);
    }
    for (slot, ch) in username.iter_mut().zip(account.encode_utf16()) {
        *slot = ch;
    }
    let caption = HSTRING::from(crate::config::product_name());
    let message = HSTRING::from(argus_core::tr!(
        "app.sessionPassword",
        user = session.user,
        session = session.id
    ));
    let info = CREDUI_INFOW {
        cbSize: size_of::<CREDUI_INFOW>() as u32,
        hwndParent: HWND(owner as *mut _),
        pszCaptionText: PCWSTR(caption.as_ptr()),
        pszMessageText: PCWSTR(message.as_ptr()),
        ..Default::default()
    };
    // WTS takes a password for a specific account. A generic, fixed-user
    // prompt excludes other credential types and any offer to remember it.
    let mut password = Zeroizing::new([0u16; 257]);
    let result = unsafe {
        CredUIPromptForCredentialsW(
            Some(&info),
            PCWSTR(caption.as_ptr()),
            None,
            0,
            &mut username,
            password.as_mut_slice(),
            None,
            CREDUI_FLAGS_GENERIC_CREDENTIALS
                | CREDUI_FLAGS_ALWAYS_SHOW_UI
                | CREDUI_FLAGS_KEEP_USERNAME
                | CREDUI_FLAGS_DO_NOT_PERSIST,
        )
    };
    if result.is_err() {
        return Err(ActionError::win32(result.0));
    }
    sessions::connect(session, password.as_mut_slice())
}
