//! Shell and window image conversion. All Shell/GDI calls run on workers.
use super::{MetaStore, encode_png, extract_icon_png, hicon_to_rgba, read_icon_bitmaps};
use crate::artwork::{Artwork, Family, Image};
use std::sync::Arc;
use windows::Win32::Foundation::{ERROR_ACCESS_DENIED, GetLastError, SIZE};
use windows::Win32::Graphics::Gdi::DeleteObject;
use windows::Win32::Storage::FileSystem::{GetFileAttributesW, INVALID_FILE_ATTRIBUTES};
use windows::Win32::UI::Shell::{
    IShellItem, IShellItemImageFactory, SHGSI_ICON, SHGetStockIconInfo, SHSTOCKICONINFO,
    SIID_APPLICATION, SIIGBF_ICONBACKGROUND, SIIGBF_ICONONLY,
};
use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, HICON};
use windows::core::{Interface, PCWSTR};

pub(super) fn retryable(path: &str) -> bool {
    let path = crate::util::wide(path);
    unsafe {
        GetFileAttributesW(PCWSTR(path.as_ptr())) != INVALID_FILE_ATTRIBUTES
            || GetLastError() != ERROR_ACCESS_DENIED
    }
}

pub(super) fn service_host(path: &str, root: &str) -> bool {
    !root.is_empty()
        && path
            .get(..root.len())
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case(root))
        && [r"\system32\svchost.exe", r"\syswow64\svchost.exe"]
            .iter()
            .any(|suffix| path[root.len()..].eq_ignore_ascii_case(suffix))
}

pub(super) fn service(store: &MetaStore, root: &str) -> Arc<Artwork> {
    let app = extract_icon_png(&format!(r"{root}\System32\services.msc"))
        .and_then(|png| store.intern(png))
        .map(|normal| {
            Arc::new(Family {
                normal,
                normal_pixels: 32,
                small: None,
                large: None,
                light: None,
                dark: None,
            })
        });
    Arc::new(Artwork {
        app,
        service_host: true,
        ..Default::default()
    })
}

pub(crate) fn generic() -> Option<Vec<u8>> {
    let mut info = SHSTOCKICONINFO {
        cbSize: size_of::<SHSTOCKICONINFO>() as u32,
        ..Default::default()
    };
    unsafe { SHGetStockIconInfo(SIID_APPLICATION, SHGSI_ICON, &mut info) }.ok()?;
    let (w, h, rgba) = take_icon(info.hIcon)?;
    encode_png(w, h, &rgba)
}

/// Takes ownership of a caller-owned copy, never a borrowed window icon.
pub(crate) fn take_icon(icon: HICON) -> Option<(u32, u32, Vec<u8>)> {
    if icon.is_invalid() {
        return None;
    }
    let rgba = unsafe { hicon_to_rgba(icon) };
    unsafe {
        let _ = DestroyIcon(icon);
    }
    rgba
}

fn bitmap(factory: &IShellItemImageFactory, px: i32, plate: bool) -> Option<(u32, u32, Vec<u8>)> {
    let flags = if plate {
        SIIGBF_ICONONLY | SIIGBF_ICONBACKGROUND
    } else {
        SIIGBF_ICONONLY
    };
    let bitmap = unsafe { factory.GetImage(SIZE { cx: px, cy: px }, flags) }.ok()?;
    let result = unsafe { read_icon_bitmaps(bitmap, None) };
    unsafe {
        let _ = DeleteObject(bitmap.into());
    }
    result.filter(|(_, _, rgba)| rgba.as_chunks::<4>().0.iter().any(|p| p[3] > 0))
}

/// Shell's missing-asset marker is a thin monochrome square with both
/// diagonals and four empty wedges. Test the geometry, not a package ID.
fn missing_marker(w: u32, h: u32, rgba: &[u8]) -> bool {
    if w != 32 || h != 32 {
        return false;
    }
    let ink = |x: usize, y: usize| rgba[(y * 32 + x) * 4 + 3] > 48;
    (4..28).all(|i| {
        ink(i, i)
            && (ink(31 - i, i) || ink(32 - i, i))
            && ink(i, 3)
            && ink(3, i)
            && ink(29, i)
            && ink(i, 29)
    }) && (12..20).all(|i| !ink(7, i) && !ink(24, i) && !ink(i, 7) && !ink(i, 24))
        && monochrome(rgba).is_some()
}

/// Only adjust a transparent monochrome glyph. Coloured logos, multitone
/// artwork and logos with their own backgrounds retain the publisher's ink.
fn monochrome(rgba: &[u8]) -> Option<u8> {
    let mut min = 255u8;
    let mut max = 0u8;
    let mut empty = false;
    for p in rgba.as_chunks::<4>().0 {
        empty |= p[3] < 16;
        if p[3] < 208 {
            continue;
        }
        min = min.min(p[0]).min(p[1]).min(p[2]);
        max = max.max(p[0]).max(p[1]).max(p[2]);
    }
    (empty && max >= min && max - min < 50).then_some(max)
}

fn toned(store: &MetaStore, w: u32, h: u32, bytes: &[u8], ink: u8) -> Option<Image> {
    let mut rgba = bytes.to_vec();
    for p in rgba.as_chunks_mut::<4>().0 {
        p[..3].fill(ink);
    }
    store.intern(encode_png(w, h, &rgba)?)
}

pub(crate) fn family(
    store: &MetaStore,
    item: &IShellItem,
    generic: Option<&[u8]>,
) -> Option<Arc<Family>> {
    let factory: IShellItemImageFactory = item.cast().ok()?;
    let (w, h, rgba) = bitmap(&factory, 32, false)?;
    if missing_marker(w, h, &rgba) {
        return None;
    }
    let png = encode_png(w, h, &rgba)?;
    if generic == Some(&png) {
        return None;
    }
    let normal = store.intern(png)?;
    let variant = |size, plate| {
        let (w, h, rgba) = bitmap(&factory, size, plate)?;
        let bytes = encode_png(w, h, &rgba)?;
        (generic != Some(&bytes))
            .then(|| store.intern(bytes))
            .flatten()
            .filter(|image| image.id != normal.id)
    };
    let (light, dark) = theme_variants(store, w, h, &rgba, || variant(32, true));
    Some(Arc::new(Family {
        small: variant(20, false),
        large: variant(48, false),
        normal,
        normal_pixels: w,
        light,
        dark,
    }))
}

pub(super) fn application(
    store: &MetaStore,
    item: &IShellItem,
    generic: Option<&[u8]>,
) -> Option<Arc<Artwork>> {
    Some(Arc::new(Artwork {
        app: Some(family(store, item, generic)?),
        ..Default::default()
    }))
}

fn theme_variants(
    store: &MetaStore,
    w: u32,
    h: u32,
    rgba: &[u8],
    plate: impl FnOnce() -> Option<Image>,
) -> (Option<Image>, Option<Image>) {
    let Some(ink) = monochrome(rgba) else {
        return (None, None);
    };
    // Thin mid-grey strokes lose contrast when resampled on either background.
    let light = match ink {
        190.. => plate().or_else(|| toned(store, w, h, rgba, 55)),
        112.. => toned(store, w, h, rgba, 72),
        _ => None,
    };
    let dark = (ink <= 142)
        .then(|| toned(store, w, h, rgba, 216))
        .flatten();
    (light, dark)
}

pub(crate) fn usable(w: u32, h: u32, rgba: &[u8]) -> bool {
    !missing_marker(w, h, rgba) && rgba.as_chunks::<4>().0.iter().any(|p| p[3] != 0)
}

#[cfg(test)]
pub(crate) fn window(store: &MetaStore, w: u32, h: u32, rgba: &[u8]) -> Option<Arc<Family>> {
    window_with_detail(store, w, h, rgba, None)
}

pub(crate) fn window_with_detail(
    store: &MetaStore,
    w: u32,
    h: u32,
    rgba: &[u8],
    detail: Option<(u32, Vec<u8>)>,
) -> Option<Arc<Family>> {
    if !usable(w, h, rgba) {
        return None;
    }
    // Some applications return a 256px master for ICON_SMALL2.
    let reduced;
    let (w, h, rgba, large) = if w == h && w > 64 {
        let detail = reduce(rgba, w, 64);
        reduced = reduce(&detail, 64, 32);
        (
            32,
            32,
            reduced.as_slice(),
            store.intern(encode_png(64, 64, &detail)?),
        )
    } else {
        let large = detail
            .filter(|(side, pixels)| {
                w == h
                    && *side > w
                    && usable(*side, *side, pixels)
                    && same_design(w, rgba, *side, pixels)
            })
            .and_then(|(side, pixels)| {
                let (side, pixels) = if side > 64 {
                    (64, reduce(&pixels, side, 64))
                } else {
                    (side, pixels)
                };
                store.intern(encode_png(side, side, &pixels)?)
            });
        (w, h, rgba, large)
    };
    let normal = store.intern(encode_png(w, h, rgba)?)?;
    let (light, dark) = theme_variants(store, w, h, rgba, || None);
    Some(Arc::new(Family {
        normal,
        normal_pixels: w,
        small: None,
        large,
        light,
        dark,
    }))
}

// A class icon can belong to a different app than a window's small icon.
// Compare a coarse premultiplied thumbnail, discounting transparent margins.
fn same_design(w: u32, small: &[u8], side: u32, big: &[u8]) -> bool {
    const GRID: u32 = 6;
    if w < GRID || side < GRID {
        return false;
    }
    let a = reduce(small, w, GRID);
    let b = reduce(big, side, GRID);
    let mut difference = 0u32;
    let mut coverage = 0u32;
    for (a, b) in a.as_chunks::<4>().0.iter().zip(b.as_chunks::<4>().0) {
        let (aa, ba) = (u32::from(a[3]), u32::from(b[3]));
        coverage += aa.max(ba);
        difference += aa.abs_diff(ba) * 255;
        for c in 0..3 {
            difference += (u32::from(a[c]) * aa).abs_diff(u32::from(b[c]) * ba);
        }
    }
    // Limit both absolute change and error relative to the visible area.
    difference <= GRID * GRID * 4 * 255 * 24 && difference <= coverage * 4 * 80
}

/// Area average in premultiplied space, returned as straight alpha.
fn reduce(src: &[u8], size: u32, target: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity((target * target * 4) as usize);
    for y in 0..target {
        let rows = y * size / target..(y + 1) * size / target;
        for x in 0..target {
            let cols = x * size / target..(x + 1) * size / target;
            let count = (rows.len() * cols.len()) as u32;
            let mut alpha = 0u32;
            let mut rgb = [0u32; 3];
            for row in rows.clone() {
                for col in cols.clone() {
                    let p = &src[((row * size + col) * 4) as usize..];
                    let a = u32::from(p[3]);
                    alpha += a;
                    for i in 0..3 {
                        rgb[i] += u32::from(p[i]) * a;
                    }
                }
            }
            out.extend(rgb.map(|v| ((v + alpha / 2) / alpha.max(1)) as u8));
            out.push(((alpha + count / 2) / count) as u8);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matching_window_detail_is_used_only_above_the_primary_size() {
        let store = MetaStore::inactive();
        let bitmap = |side: usize, red| [red, 70, 140, 255].repeat(side * side);
        let small = bitmap(20, 230);
        let pair = window_with_detail(&store, 20, 20, &small, Some((40, bitmap(40, 225)))).unwrap();
        let big = pair.large.as_ref().unwrap().id;
        assert_ne!(pair.normal.id, big);
        assert_eq!(pair.select(false, 20.), pair.normal.id);
        assert_eq!(pair.select(true, 24.), big);
        assert_eq!(pair.select(false, 40.), big);
        for (size, other) in [
            (16, bitmap(16, 230)),
            (40, bitmap(40, 0)),
            (40, vec![0; 40 * 40 * 4]),
        ] {
            let rejected = window_with_detail(&store, 20, 20, &small, Some((size, other))).unwrap();
            assert_eq!(rejected.select(true, 40.), pair.normal.id);
        }
    }

    #[test]
    fn transparent_neutral_strokes_get_two_themes_but_colour_is_preserved() {
        let store = MetaStore::inactive();
        let neutral = window(&store, 2, 1, &[134, 134, 134, 255, 0, 0, 0, 0]).unwrap();
        assert_ne!(neutral.select(true, 20.), neutral.normal.id);
        assert_ne!(neutral.select(false, 20.), neutral.normal.id);
        assert_ne!(neutral.select(false, 20.), neutral.select(true, 20.));
        for pixels in [
            [10, 128, 230, 255, 0, 0, 0, 0],
            [134, 134, 134, 255, 134, 134, 134, 255],
        ] {
            let logo = window(&store, 2, 1, &pixels).unwrap();
            assert!(logo.light.is_none() && logo.dark.is_none());
        }
    }

    #[test]
    fn transparent_colours_do_not_bleed_into_a_small_icon() {
        let px = [255, 0, 0, 255, 0, 255, 0, 0, 0, 0, 255, 0, 255, 255, 255, 0];
        assert_eq!(reduce(&px, 2, 1), [255, 0, 0, 64]);
    }

    #[test]
    fn service_identity_requires_the_system_path() {
        assert!(service_host(
            r"C:\Windows\SYSTEM32\svchost.exe",
            r"c:\windows"
        ));
        assert!(service_host(r"D:\WINNT\SysWOW64\svchost.exe", r"d:\winnt"));
        assert!(!service_host(
            r"D:\WINNT-copy\SysWOW64\svchost.exe",
            r"d:\winnt"
        ));
        assert!(!service_host(
            r"C:\Other\System32\svchost.exe",
            r"C:\Windows"
        ));
        assert!(!service_host(
            r"C:\Windows\tools\svchost.exe",
            r"C:\Windows"
        ));
    }

    #[test]
    fn blank_markers_and_custom_colours_are_distinct() {
        let mut rgba = vec![0u8; 32 * 32 * 4];
        assert!(!missing_marker(32, 32, &rgba));
        for y in 3usize..=29 {
            for x in 3usize..=29 {
                if x == 3 || x == 29 || y == 3 || y == 29 || x == y || x + y == 32 {
                    rgba[(y * 32 + x) * 4..][..4].copy_from_slice(&[160, 160, 160, 255]);
                }
            }
        }
        assert!(missing_marker(32, 32, &rgba));
        rgba[(16 * 32 + 7) * 4..][..4].copy_from_slice(&[0, 180, 25, 255]);
        assert!(!missing_marker(32, 32, &rgba));
        assert!(monochrome(&rgba).is_none());
    }
}
