//! Windows NLS collation provider (`LCMapStringEx`), registered with
//! `argus_view_logic::collation`. Matches Windows Task Manager and File
//! Explorer ordering: numeric sequences by value, Latin letters before CJK
//! ideographs, and Chinese ideographs in Pinyin order under `zh-CN`.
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

/// `language` as Windows takes a locale's name, with its terminating zero.
fn locale_name(language: &str) -> [u16; 36] {
    let mut name = [0; 36];
    // The last unit stays zero; tags are ASCII and at most 35 long.
    for (slot, unit) in name[..35].iter_mut().zip(language.encode_utf16()) {
        *slot = unit;
    }
    name
}

/// Stateless Win32 NLS collation provider backed by `kernel32!LCMapStringEx`.
pub(crate) struct Win32CollationProvider;

impl CollationProvider for Win32CollationProvider {
    fn sort_key(&self, language: &str, text: &str) -> Option<Arc<[u8]>> {
        if text.is_empty() {
            return Some(Arc::default());
        }
        // Windows orders by no language's rules where it does not know one.
        sort_key_in(PCWSTR(locale_name(language).as_ptr()), text)
            .or_else(|| sort_key_in(w!(""), text))
    }
}

fn sort_key_in(name: PCWSTR, text: &str) -> Option<Arc<[u8]>> {
    {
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
    use super::Win32CollationProvider;
    use argus_core::i18n::Locale;
    use argus_view_logic::collation::key_with;

    /// Sorts `names` in `locale` without touching the process-wide locale.
    fn sorted(locale: Locale, names: &[&str]) -> Vec<String> {
        let provider = Win32CollationProvider;
        let mut names: Vec<_> = names
            .iter()
            .map(|name| (key_with(&provider, locale.tag(), name), name.to_string()))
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
            key_with(&provider, Locale::EnUs.tag(), ""),
            key_with(&provider, Locale::ZhCn.tag(), "")
        );
        // One Windows has no rules for is ordered by no language's.
        let others = ["nl-NL", "sr-Latn-RS", "tlh"];
        for language in Locale::ALL.map(Locale::tag).into_iter().chain(others) {
            for (a, b) in [("Résumé", "RESUME"), ("Zeta", "zeta"), ("ärger", "Arger")] {
                assert_eq!(
                    key_with(&provider, language, a),
                    key_with(&provider, language, b),
                    "{a} {b}"
                );
            }
            assert!(
                key_with(&provider, language, "item09") < key_with(&provider, language, "item10")
            );
            assert!(key_with(&provider, language, "a2b") < key_with(&provider, language, "a10b"));
        }
        let long_a = format!("{}9", "东方财富终端".repeat(40));
        let long_b = format!("{}10", "东方财富终端".repeat(40));
        assert!(
            key_with(&provider, Locale::ZhCn.tag(), &long_a)
                < key_with(&provider, Locale::ZhCn.tag(), &long_b)
        );
    }
}
