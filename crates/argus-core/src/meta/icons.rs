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
        && path[root.len()..].eq_ignore_ascii_case(r"\system32\svchost.exe")
}

pub(super) fn service(store: &MetaStore, root: &str) -> Arc<Artwork> {
    let app = extract_icon_png(&format!(r"{root}\System32\services.msc"))
        .and_then(|png| store.intern(png))
        .map(|normal| {
            Arc::new(Family {
                normal,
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
    let mut light = None;
    let mut dark = None;
    match monochrome(&rgba) {
        Some(190..) => light = variant(32, true).or_else(|| toned(store, w, h, &rgba, 55)),
        Some(0..=142) => dark = toned(store, w, h, &rgba, 216),
        _ => {}
    }
    Some(Arc::new(Family {
        small: variant(20, false),
        large: variant(48, false),
        normal,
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

pub(crate) fn window(store: &MetaStore, w: u32, h: u32, rgba: &[u8]) -> Option<Arc<Family>> {
    if missing_marker(w, h, rgba) || rgba.as_chunks::<4>().0.iter().all(|p| p[3] == 0) {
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
        (w, h, rgba, None)
    };
    let normal = store.intern(encode_png(w, h, rgba)?)?;
    let ink = monochrome(rgba);
    let light = if matches!(ink, Some(190..)) {
        toned(store, w, h, rgba, 55)
    } else {
        None
    };
    let dark = if matches!(ink, Some(0..=142)) {
        toned(store, w, h, rgba, 216)
    } else {
        None
    };
    Some(Arc::new(Family {
        normal,
        small: None,
        large,
        light,
        dark,
    }))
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
