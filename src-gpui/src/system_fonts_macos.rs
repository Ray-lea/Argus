//! The font families installed on the system, for the font choice: read
//! with CoreText, the way the interface's text system finds them.
//!
//! DirectWrite and CoreText both name families and their traits; the macOS
//! build asks CoreText for the family list, the monospace trait and whether
//! the family covers the interface's sample text.
use std::ffi::c_void;

use argus_core::i18n::Locale;
use argus_view_logic::fonts::{self, Family};

type CFTypeRef = *const c_void;
type CFArrayRef = *const c_void;
type CFStringRef = *const c_void;
type CFIndex = isize;
type UniChar = u16;
type CGGlyph = u16;
type CTFontRef = *const c_void;

const UTF8: u32 = 0x0800_0100;
const MONOSPACE: u32 = 1 << 10;

#[repr(C)]
struct CFRange {
    location: CFIndex,
    length: CFIndex,
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFArrayGetCount(array: CFArrayRef) -> CFIndex;
    fn CFArrayGetValueAtIndex(array: CFArrayRef, index: CFIndex) -> CFTypeRef;
    fn CFStringGetLength(string: CFStringRef) -> CFIndex;
    fn CFStringGetCharacters(string: CFStringRef, range: CFRange, buffer: *mut UniChar);
    fn CFStringCreateWithBytes(
        allocator: CFTypeRef,
        bytes: *const u8,
        length: CFIndex,
        encoding: u32,
        external: u8,
    ) -> CFStringRef;
    fn CFStringGetCString(string: CFStringRef, buffer: *mut u8, size: CFIndex, encoding: u32)
    -> u8;
    fn CFRelease(value: CFTypeRef);
}

#[link(name = "CoreText", kind = "framework")]
unsafe extern "C" {
    fn CTFontManagerCopyAvailableFontFamilyNames() -> CFArrayRef;
    fn CTFontCreateWithName(name: CFStringRef, size: f64, matrix: CFTypeRef) -> CTFontRef;
    fn CTFontCopyFamilyName(font: CTFontRef) -> CFStringRef;
    fn CTFontGetSymbolicTraits(font: CTFontRef) -> u32;
    fn CTFontGetGlyphsForCharacters(
        font: CTFontRef,
        characters: *const UniChar,
        glyphs: *mut CGGlyph,
        count: CFIndex,
    ) -> u8;
}

/// A family's name as a Rust string, from the array's `CFString`.
fn name_of(string: CFStringRef) -> Option<String> {
    let length = unsafe { CFStringGetLength(string) };
    let mut buffer = vec![0u8; (length as usize).saturating_mul(4) + 1];
    let ok =
        unsafe { CFStringGetCString(string, buffer.as_mut_ptr(), buffer.len() as CFIndex, UTF8) };
    if ok == 0 {
        return None;
    }
    let end = buffer.iter().position(|b| *b == 0).unwrap_or(buffer.len());
    String::from_utf8(buffer[..end].to_vec()).ok()
}

fn font_for(name: &str) -> Option<CTFontRef> {
    let string = unsafe {
        CFStringCreateWithBytes(
            std::ptr::null(),
            name.as_ptr(),
            name.len() as CFIndex,
            UTF8,
            0,
        )
    };
    if string.is_null() {
        return None;
    }
    let font = unsafe { CTFontCreateWithName(string, 13.0, std::ptr::null()) };
    unsafe { CFRelease(string) };
    (!font.is_null()).then_some(font)
}

/// Whether the family covers every character of `text`.
fn covers(font: CTFontRef, text: &str) -> bool {
    let units: Vec<UniChar> = text.encode_utf16().collect();
    if units.is_empty() {
        return true;
    }
    let mut glyphs = vec![0 as CGGlyph; units.len()];
    let ok = unsafe {
        CTFontGetGlyphsForCharacters(
            font,
            units.as_ptr(),
            glyphs.as_mut_ptr(),
            units.len() as CFIndex,
        )
    };
    ok != 0 && glyphs.iter().all(|glyph| *glyph != 0)
}

fn monospaced(font: CTFontRef) -> bool {
    unsafe { CTFontGetSymbolicTraits(font) & MONOSPACE != 0 }
}

/// The installed families that can show interface text, with their names in
/// `locale` (CoreText lists one name per family; the interface shows it as
/// the system does). Empty when CoreText fails.
pub(crate) fn installed_families(locale: Locale) -> Vec<Family> {
    let sample = fonts::script_sample(locale);
    let array = unsafe { CTFontManagerCopyAvailableFontFamilyNames() };
    if array.is_null() {
        return Vec::new();
    }
    let count = unsafe { CFArrayGetCount(array) };
    let mut families = Vec::with_capacity(count.max(0) as usize);
    for index in 0..count {
        let string = unsafe { CFArrayGetValueAtIndex(array, index) } as CFStringRef;
        let Some(name) = name_of(string) else {
            continue;
        };
        let Some(font) = font_for(&name) else {
            continue;
        };
        families.push(Family {
            shown: name.clone(),
            name,
            monospaced: monospaced(font),
            covers: covers(font, sample),
        });
        unsafe { CFRelease(font) };
    }
    unsafe { CFRelease(array) };
    families
}

/// Whether the installed family `name` can show interface text, or `None`
/// when the system does not list it.
pub(crate) fn family_usable(name: &str) -> Option<bool> {
    let font = font_for(name)?;
    // CoreText substitutes a font for a name it does not know; the family the
    // font reports tells the two apart.
    let family = unsafe { CTFontCopyFamilyName(font) };
    let installed =
        (!family.is_null()) && name_of(family).is_some_and(|own| own.eq_ignore_ascii_case(name));
    if !family.is_null() {
        unsafe { CFRelease(family) };
    }
    let characters = ['A' as UniChar];
    let mut glyphs = [0 as CGGlyph];
    let usable =
        unsafe { CTFontGetGlyphsForCharacters(font, characters.as_ptr(), glyphs.as_mut_ptr(), 1) }
            != 0;
    unsafe { CFRelease(font) };
    installed.then_some(usable)
}
