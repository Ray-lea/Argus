//! Windows NLS collation provider (`LCMapStringEx`), registered with
//! `argus_view_logic::collation`. Matches Windows Task Manager and File
//! Explorer ordering: numeric sequences by value, Latin letters before CJK
//! ideographs, and Chinese ideographs in Pinyin order under `zh-CN`.
use argus_core::i18n::Locale;
use argus_view_logic::collation::CollationProvider;
use std::sync::Arc;
use windows::core::{PCWSTR, w};

#[link(name = "kernel32")]
unsafe extern "system" {
    fn LCMapStringEx(
        locale_name: PCWSTR,
        map_flags: u32,
        src_str: PCWSTR,
        cch_src: i32,
        dest_str: *mut u8,
        cch_dest: i32,
        version_information: *const core::ffi::c_void,
        reserved: *const core::ffi::c_void,
        sort_handle: isize,
    ) -> i32;
}

const LCMAP_SORTKEY: u32 = 0x0000_0400;
const NORM_IGNORESONSPACE: u32 = 0x0000_0002;
const LINGUISTIC_IGNORECASE: u32 = 0x0000_0010;
const NORM_LINGUISTIC_CASING: u32 = 0x0800_0000;
const SORT_DIGITSASNUMBERS: u32 = 0x0000_0008;

const SORT_FLAGS: u32 = LCMAP_SORTKEY
    | NORM_IGNORESONSPACE
    | LINGUISTIC_IGNORECASE
    | NORM_LINGUISTIC_CASING
    | SORT_DIGITSASNUMBERS;

fn locale_name(locale: Locale) -> PCWSTR {
    match locale {
        Locale::ZhCn => w!("zh-CN"),
        Locale::ZhTw => w!("zh-TW"),
        Locale::EnUs => w!("en-US"),
        Locale::EsEs => w!("es-ES"),
        Locale::DeDe => w!("de-DE"),
        Locale::JaJp => w!("ja-JP"),
        Locale::KoKr => w!("ko-KR"),
        Locale::FrFr => w!("fr-FR"),
        Locale::RuRu => w!("ru-RU"),
        Locale::TrTr => w!("tr-TR"),
        Locale::PtBr => w!("pt-BR"),
        Locale::HeIl => w!("he-IL"),
        Locale::UkUa => w!("uk-UA"),
        Locale::ArSa => w!("ar-SA"),
        Locale::ViVn => w!("vi-VN"),
    }
}

/// Stateless Win32 NLS collation provider backed by `kernel32!LCMapStringEx`.
pub(crate) struct Win32CollationProvider;

impl CollationProvider for Win32CollationProvider {
    fn sort_key(&self, locale: &Locale, text: &str) -> Option<Arc<[u8]>> {
        if text.is_empty() {
            return Some(Arc::default());
        }
        let name = locale_name(*locale);
        let mut stack_utf16 = [0u16; 128];
        let mut heap_utf16 = Vec::new();
        let utf16: &[u16] = {
            let mut len = 0usize;
            let mut overflow = false;
            for unit in text.encode_utf16() {
                if let Some(slot) = stack_utf16.get_mut(len) {
                    *slot = unit;
                    len += 1;
                } else {
                    overflow = true;
                    break;
                }
            }
            if overflow {
                heap_utf16.extend(text.encode_utf16());
                &heap_utf16
            } else {
                &stack_utf16[..len]
            }
        };
        let src_len = i32::try_from(utf16.len()).ok()?;

        let mut stack_out = [0u8; 512];
        let written = unsafe {
            LCMapStringEx(
                name,
                SORT_FLAGS,
                PCWSTR(utf16.as_ptr()),
                src_len,
                stack_out.as_mut_ptr(),
                stack_out.len() as i32,
                std::ptr::null(),
                std::ptr::null(),
                0,
            )
        };
        if let Ok(written) = usize::try_from(written)
            && written > 0
        {
            // The key ends with a terminating zero byte, which orders nothing.
            return Some(stack_out[..written - 1].into());
        }

        let needed = unsafe {
            LCMapStringEx(
                name,
                SORT_FLAGS,
                PCWSTR(utf16.as_ptr()),
                src_len,
                std::ptr::null_mut(),
                0,
                std::ptr::null(),
                std::ptr::null(),
                0,
            )
        };
        let needed_len = usize::try_from(needed).ok().filter(|&n| n > 0)?;
        let mut heap_out = vec![0u8; needed_len];
        let written = unsafe {
            LCMapStringEx(
                name,
                SORT_FLAGS,
                PCWSTR(utf16.as_ptr()),
                src_len,
                heap_out.as_mut_ptr(),
                needed,
                std::ptr::null(),
                std::ptr::null(),
                0,
            )
        };
        let written = usize::try_from(written).ok().filter(|&n| n > 0)?;
        heap_out.truncate(written - 1);
        Some(heap_out.into())
    }
}

#[cfg(test)]
mod tests {
    use super::{Locale, Win32CollationProvider};
    use argus_view_logic::collation::key_with;

    /// Sorts `names` in `locale` without touching the process-wide locale.
    fn sorted(locale: Locale, names: &[&str]) -> Vec<String> {
        let provider = Win32CollationProvider;
        let mut names: Vec<_> = names
            .iter()
            .map(|name| (key_with(&provider, &locale, name), name.to_string()))
            .collect();
        names.sort_by(|a, b| a.0.cmp(&b.0));
        names.into_iter().map(|(_, name)| name).collect()
    }

    // Expected orders are those of Windows NLS collation for each locale.
    const NAMES: [&str; 14] = [
        "Argus",
        "东方财富终端",
        "item 10",
        "ACCUserPS",
        "微信输入法",
        "item 9",
        "终端",
        "网易UU远程",
        "Windows 小组件",
        "中文123",
        "chrome.exe",
        "中文45",
        "10x",
        "9x",
    ];

    #[test]
    fn chinese_puts_latin_first_then_han_in_pinyin_order() {
        assert_eq!(
            sorted(Locale::ZhCn, &NAMES),
            [
                "9x",
                "10x",
                "ACCUserPS",
                "Argus",
                "chrome.exe",
                "item 9",
                "item 10",
                "Windows 小组件",
                "东方财富终端",
                "网易UU远程",
                "微信输入法",
                "中文45",
                "中文123",
                "终端",
            ]
        );
    }

    #[test]
    fn english_puts_latin_first_and_han_by_code_point() {
        assert_eq!(
            sorted(Locale::EnUs, &NAMES),
            [
                "9x",
                "10x",
                "ACCUserPS",
                "Argus",
                "chrome.exe",
                "item 9",
                "item 10",
                "Windows 小组件",
                "东方财富终端",
                "中文45",
                "中文123",
                "微信输入法",
                "终端",
                "网易UU远程",
            ]
        );
    }

    #[test]
    fn case_and_accents_do_not_order_names() {
        let provider = Win32CollationProvider;
        assert_eq!(
            key_with(&provider, &Locale::EnUs, ""),
            key_with(&provider, &Locale::ZhCn, "")
        );
        for locale in Locale::ALL {
            for (a, b) in [("Résumé", "RESUME"), ("Zeta", "zeta"), ("ärger", "Arger")] {
                assert_eq!(
                    key_with(&provider, &locale, a),
                    key_with(&provider, &locale, b),
                    "{a} {b}"
                );
            }
            assert!(
                key_with(&provider, &locale, "item09") < key_with(&provider, &locale, "item10")
            );
            assert!(key_with(&provider, &locale, "a2b") < key_with(&provider, &locale, "a10b"));
        }
        let long_a = format!("{}9", "东方财富终端".repeat(40));
        let long_b = format!("{}10", "东方财富终端".repeat(40));
        assert!(
            key_with(&provider, &Locale::ZhCn, &long_a)
                < key_with(&provider, &Locale::ZhCn, &long_b)
        );
    }
}
