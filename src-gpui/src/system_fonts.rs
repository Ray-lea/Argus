//! The font families installed on the system, for the font choice: read
//! with DirectWrite, the way the interface's text system finds them (the
//! system collection's weight-width-slope families).
use argus_view_logic::fonts::{self, Family};
use windows::Win32::Graphics::DirectWrite::*;
use windows::core::{BOOL, HSTRING, Interface};

/// The installed families that can show interface text (`usable`), with
/// their names in `language` (a tag as `fr-FR`), and whether they have the
/// characters of `sample`. Reads every family's first regular face: some
/// hundred milliseconds on a system with many fonts, so not on the
/// interface's thread. Empty when DirectWrite fails.
pub(crate) fn installed_families(language: &str, sample: &str) -> Vec<Family> {
    let Some(collection) = system_collection(true) else {
        return Vec::new();
    };
    let locale = HSTRING::from(language);
    let english = HSTRING::from("en-us");
    let count = unsafe { collection.GetFontFamilyCount() };
    let mut families = Vec::with_capacity(count as usize);
    for index in 0..count {
        let Ok(family) = (unsafe { collection.GetFontFamily(index) }) else {
            continue;
        };
        let Some((name, shown)) = family_names(&family, &english, &locale) else {
            continue;
        };
        let Some(font) = regular(&family) else {
            continue;
        };
        if !usable(&font) {
            continue;
        }
        families.push(Family {
            shown,
            name,
            monospaced: monospaced(&font),
            covers: has_all(&font, sample),
        });
    }
    families
}

/// Resolve just the saved choice before the user opens the full list.
pub(crate) fn shown_family(name: &str, language: &str) -> Option<String> {
    let (_, family) = lookup(&system_collection(false)?, name)?;
    let (_, shown) = family_names(&family, &HSTRING::from("en-us"), &HSTRING::from(language))?;
    Some(shown)
}

/// The saved and displayed names follow the same fallback order in the
/// picker and on the button that opens it.
fn family_names(
    family: &IDWriteFontFamily1,
    english: &HSTRING,
    locale: &HSTRING,
) -> Option<(String, String)> {
    let names = unsafe { family.GetFamilyNames() }.ok()?;
    let name = name_in(&names, english).or_else(|| name_at(&names, 0))?;
    let shown = name_in(&names, locale).unwrap_or_else(|| name.clone());
    Some((name, shown))
}

/// Whether the installed family `name` (in any of its names) can show
/// interface text, or `None` when the system does not list it.
pub(crate) fn family_usable(name: &str) -> Option<bool> {
    find_family(&system_collection(false)?, name).map(|(_, usable)| usable)
}

/// Where the family `name` (in any of its names) is in `collection`, and
/// whether it can show interface text; `None` when it is not there.
pub(crate) fn find_family(collection: &IDWriteFontCollection1, name: &str) -> Option<(u32, bool)> {
    let (index, family) = lookup(collection, name)?;
    Some((index, regular(&family).is_some_and(|font| usable(&font))))
}

fn lookup(collection: &IDWriteFontCollection1, name: &str) -> Option<(u32, IDWriteFontFamily1)> {
    let (mut index, mut exists) = (0, BOOL(0));
    unsafe { collection.FindFamilyName(&HSTRING::from(name), &mut index, &mut exists) }.ok()?;
    if !exists.as_bool() {
        return None;
    }
    let family = unsafe { collection.GetFontFamily(index) }.ok()?;
    Some((index, family))
}

/// The system font collection; `fresh` looks again for fonts installed
/// since it was last read.
fn system_collection(fresh: bool) -> Option<IDWriteFontCollection1> {
    let read = || -> windows::core::Result<Option<IDWriteFontCollection1>> {
        unsafe {
            let factory: IDWriteFactory3 = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let mut collection = None;
            factory.GetSystemFontCollection(false, &mut collection, fresh)?;
            Ok(collection)
        }
    };
    match read() {
        Ok(collection) => collection,
        Err(error) => {
            argus_core::diagnostics::warn(
                "font families",
                format!("code={:#010x}", error.code().0),
            );
            None
        }
    }
}

fn regular(family: &IDWriteFontFamily1) -> Option<IDWriteFont> {
    unsafe {
        family.GetFirstMatchingFont(
            DWRITE_FONT_WEIGHT_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            DWRITE_FONT_STYLE_NORMAL,
        )
    }
    .ok()
}

/// Neither a symbol font (Wingdings, Marlett) nor one without Basic Latin
/// letters and digits (icon fonts that map private-use characters, fonts for
/// a single other script): the interface writes figures and units in them in
/// every language.
fn usable(font: &IDWriteFont) -> bool {
    !unsafe { font.IsSymbolFont() }.as_bool() && has_all(font, fonts::LATIN_SAMPLE)
}

fn has_all(font: &IDWriteFont, text: &str) -> bool {
    text.chars()
        .all(|c| unsafe { font.HasCharacter(c as u32) }.is_ok_and(|has| has.as_bool()))
}

/// Declared fixed-pitch, or its narrow and wide Latin letters and a digit
/// have one advance: fonts that pair Latin with double-width CJK characters
/// are not declared fixed-pitch, yet set code in columns.
fn monospaced(font: &IDWriteFont) -> bool {
    if font
        .cast::<IDWriteFont1>()
        .is_ok_and(|font| unsafe { font.IsMonospacedFont() }.as_bool())
    {
        return true;
    }
    let Ok(face) = (unsafe { font.CreateFontFace() }) else {
        return false;
    };
    let codepoints = ['i', 'M', '0', 'W'].map(|c| c as u32);
    let mut glyphs = [0u16; 4];
    let mut metrics = [DWRITE_GLYPH_METRICS::default(); 4];
    unsafe {
        face.GetGlyphIndices(codepoints.as_ptr(), 4, glyphs.as_mut_ptr())
            .and_then(|()| {
                face.GetDesignGlyphMetrics(glyphs.as_ptr(), 4, metrics.as_mut_ptr(), false)
            })
    }
    .is_ok()
        && glyphs.iter().all(|glyph| *glyph != 0)
        && metrics[0].advanceWidth != 0
        && metrics
            .iter()
            .all(|m| m.advanceWidth == metrics[0].advanceWidth)
}

/// The family's name in `locale`, if it has one.
fn name_in(names: &IDWriteLocalizedStrings, locale: &HSTRING) -> Option<String> {
    let (mut index, mut exists) = (0, BOOL(0));
    unsafe { names.FindLocaleName(locale, &mut index, &mut exists) }.ok()?;
    exists.as_bool().then(|| name_at(names, index)).flatten()
}

fn name_at(names: &IDWriteLocalizedStrings, index: u32) -> Option<String> {
    let length = unsafe { names.GetStringLength(index) }.ok()? as usize;
    let mut buffer = vec![0u16; length + 1];
    unsafe { names.GetString(index, &mut buffer) }.ok()?;
    let name = String::from_utf16_lossy(&buffer[..length]);
    (!name.trim().is_empty()).then_some(name)
}

#[cfg(test)]
mod tests {
    use super::{family_usable, installed_families, shown_family};

    #[test]
    fn saved_family_uses_the_same_display_name_as_the_picker() {
        for language in ["zh-CN", "en-US"] {
            let families = installed_families(language, "");
            assert!(!families.is_empty());
            // The available localized families depend on the Windows image.
            for family in families
                .iter()
                .filter(|f| f.name != f.shown || f.name == "Segoe UI")
            {
                assert_eq!(
                    shown_family(&family.name, language).as_ref(),
                    Some(&family.shown)
                );
            }
            assert_eq!(shown_family("Contoso Sans", language), None);
        }
    }

    /// Families every supported Windows has: Segoe UI and Consolas are listed
    /// in English, Consolas as monospaced; symbol fonts are left out.
    #[test]
    fn system_families_are_listed_by_their_english_names() {
        let families = installed_families("en-US", "");
        let find = |name: &str| families.iter().find(|family| family.name == name);
        let segoe = find("Segoe UI").expect("Segoe UI is installed");
        assert!(!segoe.monospaced);
        assert!(segoe.covers);
        assert!(find("Consolas").expect("Consolas is installed").monospaced);
        for symbols in ["Wingdings", "Marlett", "Segoe MDL2 Assets"] {
            assert!(find(symbols).is_none(), "{symbols} is offered");
            assert_ne!(family_usable(symbols), Some(true), "{symbols} is usable");
        }
        assert_eq!(family_usable("Segoe UI"), Some(true));
        assert_eq!(family_usable("segoe ui"), Some(true));
        assert_eq!(family_usable("Contoso Sans"), None);
    }
}
