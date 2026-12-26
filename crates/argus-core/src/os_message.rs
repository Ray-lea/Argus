//! Windows's own words for an error code, in the interface language when
//! Windows has a message table for it.
//!
//! `std::io::Error` and `windows::core::Error` print the system message in
//! the Windows display language (`FormatMessageW` with language 0), which is
//! not the language Argus's interface may be set to. Text for the interface
//! is looked up here instead, from the code, in this order:
//!
//! 1. the interface language and the regional variants that share its
//!    catalog ([`languages`]), each only if its language pack is installed;
//! 2. Windows's own order (language 0: the thread's and the user's display
//!    language, then the system's, then English);
//! 3. nothing: callers show the code alone ([`hresult_text`], [`io_error`]).
//!
//! The text is for the interface only. Diagnostic logs keep codes, never
//! these messages (`diagnostics::failure`).

use crate::i18n::{self, Locale};

/// The language id that leaves the choice to Windows.
const WINDOWS_ORDER: u16 = 0;

/// Windows language ids to ask for first, for one interface language: its
/// own, then the regional variants [`Locale::from_langid`] maps to the same
/// catalog. Windows keeps a message table per installed language pack only,
/// and a neutral sublanguage (`0x0004`) finds none of them.
pub fn languages(locale: Locale) -> &'static [u16] {
    match locale {
        Locale::ZhCn => &[0x0804, 0x1004],
        Locale::ZhTw => &[0x0404, 0x0c04, 0x1404],
        Locale::EnUs => &[0x0409, 0x0809],
        Locale::EsEs => &[0x0c0a, 0x080a, 0x040a],
        Locale::DeDe => &[0x0407],
        Locale::JaJp => &[0x0411],
        Locale::KoKr => &[0x0412],
        Locale::FrFr => &[0x040c, 0x0c0c],
        Locale::RuRu => &[0x0419],
        Locale::TrTr => &[0x041f],
        Locale::PtBr => &[0x0416, 0x0816],
        Locale::ItIt => &[0x0410, 0x0810],
        Locale::HeIl => &[0x040d],
        Locale::UkUa => &[0x0422],
        Locale::ArSa => &[0x0401],
        Locale::ViVn => &[0x042a],
    }
}

/// Every language id tried for `locale`, in order.
fn candidates(locale: Locale) -> impl Iterator<Item = u16> {
    languages(locale)
        .iter()
        .copied()
        .chain(std::iter::once(WINDOWS_ORDER))
}

/// The first non-empty message `lookup` gives for `code` in the order above.
fn find(
    code: u32,
    locale: Locale,
    mut lookup: impl FnMut(u32, u16) -> Option<String>,
) -> Option<String> {
    candidates(locale).find_map(|language| {
        lookup(code, language)
            .map(|text| text.trim().to_owned())
            .filter(|text| !text.is_empty())
    })
}

/// Windows's message for an HRESULT (a Win32 code converted with
/// [`win32_to_hresult`], or an NTSTATUS with `FACILITY_NT_BIT`) in `locale`,
/// or `None` where Windows has none in any language.
pub fn message_in(code: u32, locale: Locale) -> Option<String> {
    find(code, locale, system::format)
}

/// [`message_in`] in the current interface language.
pub fn message(code: u32) -> Option<String> {
    message_in(code, i18n::locale())
}

/// `HRESULT_FROM_WIN32`; codes that are already HRESULTs pass unchanged.
pub const fn win32_to_hresult(code: u32) -> u32 {
    if code as i32 <= 0 {
        code
    } else {
        (code & 0xFFFF) | 0x8007_0000
    }
}

/// Windows's message for an HRESULT with the code after it, joined as the
/// interface language writes it (`app.osError`); the code alone, named as
/// one (`app.osCode`), where Windows has no message.
///
/// Every code is shown as an HRESULT in hexadecimal ("0x80070005"), Win32
/// codes converted with [`win32_to_hresult`]: one form whatever the source,
/// the form Windows's own dialogs show, and one that
/// `diagnostics::failure` reads back in any language.
pub fn hresult_text(code: u32) -> String {
    hresult_text_with(code, message(code), i18n::locale())
}

fn hresult_text_with(code: u32, message: Option<String>, locale: Locale) -> String {
    let code = format!("{code:#010X}");
    match message {
        Some(message) => i18n::format_in(
            locale,
            "app.osError",
            &[("error", &message), ("code", &code)],
        ),
        None => i18n::format_in(locale, "app.osCode", &[("code", &code)]),
    }
}

/// [`hresult_text`] for a Win32 error code.
pub fn win32_text(code: u32) -> String {
    hresult_text(win32_to_hresult(code))
}

/// [`hresult_text`] for an I/O error's OS code. One without (settings that
/// do not serialize, a write cut short) is told by its kind in the interface
/// language: Rust's own text for it is English and may quote what it read.
pub fn io_error(error: &std::io::Error) -> String {
    match error.raw_os_error() {
        Some(code) => win32_text(code as u32),
        None => i18n::text(io_kind_text(error.kind())),
    }
}

/// The text for an I/O error of `kind` that carries no OS code; kinds with
/// no text of their own say the operation failed for a reason unknown.
fn io_kind_text(kind: std::io::ErrorKind) -> &'static str {
    use std::io::ErrorKind;
    match kind {
        ErrorKind::NotFound => "app.io.notFound",
        ErrorKind::PermissionDenied => "app.io.permissionDenied",
        ErrorKind::InvalidData => "app.io.invalidData",
        ErrorKind::UnexpectedEof => "app.io.unexpectedEof",
        ErrorKind::TimedOut => "app.io.timedOut",
        _ => "app.failed",
    }
}

#[cfg(windows)]
mod system {
    use std::sync::Mutex;

    use windows::Win32::Foundation::{
        ERROR_MUI_FILE_NOT_FOUND, ERROR_MUI_FILE_NOT_LOADED, ERROR_RESOURCE_LANG_NOT_FOUND,
        GetLastError,
    };
    use windows::Win32::System::Diagnostics::Debug::{
        FORMAT_MESSAGE_FROM_HMODULE, FORMAT_MESSAGE_FROM_SYSTEM, FORMAT_MESSAGE_IGNORE_INSERTS,
        FormatMessageW,
    };
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::core::{PWSTR, w};

    /// NTSTATUS values carried in an HRESULT; their messages are in ntdll.
    const FACILITY_NT_BIT: u32 = 0x1000_0000;

    /// Languages whose message table is not installed, per table (system or
    /// ntdll). Asking for one costs a search for its `.mui` file each time
    /// (about 0.4 ms against 10 µs for one that is installed), and error
    /// texts can be formatted while a page draws.
    static MISSING: Mutex<Vec<(bool, u16)>> = Mutex::new(Vec::new());

    pub(super) fn format(code: u32, language: u16) -> Option<String> {
        let nt = code & FACILITY_NT_BIT != 0;
        let key = (nt, language);
        if language != 0 && MISSING.lock().is_ok_and(|missing| missing.contains(&key)) {
            return None;
        }
        let mut flags = FORMAT_MESSAGE_FROM_SYSTEM | FORMAT_MESSAGE_IGNORE_INSERTS;
        let mut source = None;
        let mut id = code;
        if nt {
            id ^= FACILITY_NT_BIT;
            flags |= FORMAT_MESSAGE_FROM_HMODULE;
            // ntdll is loaded in every process; the handle needs no release.
            let module = unsafe { GetModuleHandleW(w!("ntdll.dll")) }.ok()?;
            source = Some(module.0 as *const core::ffi::c_void);
        }
        // System messages are a few hundred characters at most.
        let mut buffer = [0u16; 2048];
        let written = unsafe {
            FormatMessageW(
                flags,
                source,
                id,
                u32::from(language),
                PWSTR(buffer.as_mut_ptr()),
                buffer.len() as u32,
                None,
            )
        };
        if written == 0 {
            let error = unsafe { GetLastError() };
            if language != 0
                && [
                    ERROR_RESOURCE_LANG_NOT_FOUND,
                    ERROR_MUI_FILE_NOT_FOUND,
                    ERROR_MUI_FILE_NOT_LOADED,
                ]
                .contains(&error)
                && let Ok(mut missing) = MISSING.lock()
                && !missing.contains(&key)
            {
                missing.push(key);
            }
            return None;
        }
        let length = (written as usize).min(buffer.len());
        Some(String::from_utf16_lossy(&buffer[..length]))
    }
}

#[cfg(not(windows))]
mod system {
    pub(super) fn format(_code: u32, _language: u16) -> Option<String> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ACCESS_DENIED: u32 = 0x8007_0005;

    #[test]
    fn every_language_asked_for_belongs_to_the_interface_language() {
        for locale in Locale::ALL {
            let ids = languages(locale);
            assert!(!ids.is_empty(), "{locale:?}");
            for &id in ids {
                assert_eq!(Locale::from_langid(id), Some(locale), "{id:#06x}");
            }
        }
    }

    #[test]
    fn the_interface_language_is_asked_for_first_then_its_variants_then_windows() {
        for locale in Locale::ALL {
            let mut asked = Vec::new();
            let found = find(ACCESS_DENIED, locale, |code, language| {
                assert_eq!(code, ACCESS_DENIED);
                asked.push(language);
                None
            });
            assert_eq!(found, None);
            let mut expected = languages(locale).to_vec();
            expected.push(WINDOWS_ORDER);
            assert_eq!(asked, expected, "{locale:?}");
        }
    }

    #[test]
    fn the_first_language_with_a_message_wins() {
        let mut asked = Vec::new();
        let found = find(ACCESS_DENIED, Locale::ZhTw, |_, language| {
            asked.push(language);
            (language == 0x0c04).then(|| "  found\r\n".to_owned())
        });
        assert_eq!(found.as_deref(), Some("found"));
        assert_eq!(asked, [0x0404, 0x0c04]);
    }

    #[test]
    fn a_missing_language_falls_back_to_the_windows_order() {
        let found = find(ACCESS_DENIED, Locale::JaJp, |_, language| {
            (language == WINDOWS_ORDER).then(|| "display language".to_owned())
        });
        assert_eq!(found.as_deref(), Some("display language"));
    }

    #[test]
    fn a_blank_message_counts_as_none() {
        let mut asked = 0;
        let found = find(ACCESS_DENIED, Locale::DeDe, |_, language| {
            asked += 1;
            Some(
                if language == WINDOWS_ORDER {
                    "x"
                } else {
                    " \r\n"
                }
                .to_owned(),
            )
        });
        assert_eq!(found.as_deref(), Some("x"));
        assert_eq!(asked, 2);
    }

    /// Each language joins the message and the code in its own words; the
    /// wording is not checked, only that both are there, that the code alone
    /// still shows, and that the log reads the same code back from any of
    /// them.
    #[test]
    fn the_message_and_the_code_are_shown_in_every_language() {
        for locale in Locale::ALL {
            let with = hresult_text_with(ACCESS_DENIED, Some("Contoso message.".into()), locale);
            assert!(with.contains("Contoso message."), "{locale:?}: {with}");
            assert!(with.contains("0x80070005"), "{locale:?}: {with}");
            assert!(!with.contains("app.osError"), "{locale:?}: {with}");
            let alone = hresult_text_with(ACCESS_DENIED, None, locale);
            assert!(alone.contains("0x80070005"), "{locale:?}: {alone}");
            assert!(!alone.contains("app.osCode"), "{locale:?}: {alone}");
            for text in [with, alone] {
                assert_eq!(
                    crate::diagnostics::failure(&text),
                    "access denied (os error 5)",
                    "{locale:?}"
                );
            }
        }
    }

    #[test]
    fn win32_codes_become_hresults_once() {
        assert_eq!(win32_to_hresult(5), ACCESS_DENIED);
        assert_eq!(win32_to_hresult(ACCESS_DENIED), ACCESS_DENIED);
        assert_eq!(win32_to_hresult(0), 0);
    }

    /// An I/O error without an OS code is told by its kind, in every
    /// language, and never in Rust's words, which may quote data.
    #[test]
    fn non_os_io_errors_are_told_by_their_kind() {
        use std::io::ErrorKind;
        let own = [
            ErrorKind::NotFound,
            ErrorKind::PermissionDenied,
            ErrorKind::InvalidData,
            ErrorKind::UnexpectedEof,
            ErrorKind::TimedOut,
        ]
        .map(io_kind_text);
        for (i, key) in own.iter().enumerate() {
            assert!(!own[..i].contains(key), "{key} twice");
        }
        assert!(!own.contains(&"app.failed"));
        assert_eq!(io_kind_text(ErrorKind::Other), "app.failed");
        assert_eq!(io_kind_text(ErrorKind::WriteZero), "app.failed");
        for locale in Locale::ALL {
            for key in own.into_iter().chain(["app.failed"]) {
                assert_ne!(i18n::text_in(locale, key), key, "{key} in {locale:?}");
            }
        }
        let error = std::io::Error::new(ErrorKind::InvalidData, "Contoso secret");
        assert!(!io_error(&error).contains("Contoso"));
        let error = std::io::Error::other("Contoso secret");
        assert!(!io_error(&error).contains("Contoso"));
    }

    /// Every interface language ends with Windows's own order, which always
    /// has a message for a common code, so no language gives an empty text
    /// whatever packs are installed. The wording is not checked.
    #[cfg(windows)]
    #[test]
    fn windows_has_a_message_in_every_interface_language() {
        for locale in Locale::ALL {
            for code in [
                ACCESS_DENIED,
                win32_to_hresult(2),
                0xC000_0022 | 0x1000_0000,
            ] {
                let text = message_in(code, locale);
                assert!(text.as_deref().is_some_and(|t| !t.trim().is_empty()));
            }
        }
        assert_eq!(message_in(0x8007_FFFF, Locale::EnUs), None);
    }
}
