use std::sync::atomic::Ordering;

use windows::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::LibraryLoader::GetModuleHandleW,
        UI::{Shell::*, WindowsAndMessaging::*},
    },
    core::{GUID, PCWSTR},
};

use super::{
    RUNTIME, TRAY_MESSAGE, TaskbarTarget, fill_wide, notify_icon, taskbar_draw, tray, tray_icon,
    wide,
};
use crate::settings::TrayIcon;
pub(crate) use taskbar_draw::{Group as TaskbarGroup, Look as TaskbarLook};

const BADGE_COLOR: [u8; 4] = [0x38, 0xBD, 0xF8, 0xFF];

pub fn draw_badge(rgba: &mut [u8], size: u32, color: [u8; 4]) {
    if size < 12 || rgba.len() < (size * size * 4) as usize {
        return;
    }
    let s = size as f32;
    let cx = s * 0.76;
    let cy = s * 0.76;
    let r_inner = (s * 0.19).max(2.0);
    let r_outer = r_inner + (s * 0.06).max(1.0);
    for y in 0..size {
        for x in 0..size {
            let dx = x as f32 + 0.5 - cx;
            let dy = y as f32 + 0.5 - cy;
            let dist = (dx * dx + dy * dy).sqrt();
            if dist > r_outer + 0.5 {
                continue;
            }
            let outer_cov = (r_outer + 0.5 - dist).clamp(0.0, 1.0);
            let inner_cov = (r_inner + 0.5 - dist).clamp(0.0, 1.0);
            let ring_cov = (outer_cov - inner_cov).clamp(0.0, 1.0);
            let src_r = (color[0] as f32 * inner_cov + 15.0 * ring_cov) / outer_cov.max(1e-5);
            let src_g = (color[1] as f32 * inner_cov + 23.0 * ring_cov) / outer_cov.max(1e-5);
            let src_b = (color[2] as f32 * inner_cov + 42.0 * ring_cov) / outer_cov.max(1e-5);
            let src_a = (color[3] as f32 / 255.0) * outer_cov;
            let idx = ((y * size + x) * 4) as usize;
            let dst_a = rgba[idx + 3] as f32 / 255.0;
            let out_a = src_a + dst_a * (1.0 - src_a);
            if out_a > 0.0 {
                rgba[idx] = ((src_r * src_a + rgba[idx] as f32 * dst_a * (1.0 - src_a)) / out_a)
                    .round() as u8;
                rgba[idx + 1] = ((src_g * src_a + rgba[idx + 1] as f32 * dst_a * (1.0 - src_a))
                    / out_a)
                    .round() as u8;
                rgba[idx + 2] = ((src_b * src_a + rgba[idx + 2] as f32 * dst_a * (1.0 - src_a))
                    / out_a)
                    .round() as u8;
                rgba[idx + 3] = (out_a * 255.0).round() as u8;
            }
        }
    }
}

/// The app icon at the notification area's size. LoadIcon would give the
/// large size, which the shell and `create_badged_icon` shrink until the dots
/// run together; at this size Windows picks the icon's pixel master for it.
/// Shared, so the repeated loads on every update return the same handle.
unsafe fn base_tray_icon() -> windows::core::Result<HICON> {
    unsafe {
        let size = GetSystemMetrics(SM_CXSMICON).max(16);
        LoadImageW(
            Some(GetModuleHandleW(None)?.into()),
            PCWSTR(1usize as _),
            IMAGE_ICON,
            size,
            size,
            LR_SHARED,
        )
        .map(|icon| HICON(icon.0))
        .or_else(|_| LoadIconW(None, IDI_APPLICATION))
    }
}

unsafe fn create_badged_icon(base: HICON) -> Option<HICON> {
    unsafe {
        let size = GetSystemMetrics(SM_CXSMICON).max(16) as u32;
        let dc = CreateCompatibleDC(None);
        if dc.is_invalid() {
            return None;
        }
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: size as i32,
                biHeight: -(size as i32),
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        let Ok(color_bmp) = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0)
        else {
            let _ = DeleteDC(dc);
            return None;
        };
        if bits.is_null() {
            let _ = DeleteObject(color_bmp.into());
            let _ = DeleteDC(dc);
            return None;
        }
        let old = SelectObject(dc, color_bmp.into());
        let _ = DrawIconEx(dc, 0, 0, base, size as i32, size as i32, 0, None, DI_NORMAL);
        let slice = std::slice::from_raw_parts_mut(bits.cast::<u8>(), (size * size * 4) as usize);
        for px in slice.as_chunks_mut::<4>().0 {
            px.swap(0, 2);
        }
        draw_badge(slice, size, BADGE_COLOR);
        for px in slice.as_chunks_mut::<4>().0 {
            px.swap(0, 2);
        }
        let _ = SelectObject(dc, old);
        let _ = DeleteDC(dc);
        let mask_bmp = CreateBitmap(size as i32, size as i32, 1, 1, None);
        let icon_info = ICONINFO {
            fIcon: windows::core::BOOL(1),
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: mask_bmp,
            hbmColor: color_bmp,
        };
        let icon = CreateIconIndirect(&icon_info).ok();
        let _ = DeleteObject(mask_bmp.into());
        let _ = DeleteObject(color_bmp.into());
        icon
    }
}

/// An icon from straight RGBA pixels, `size` square.
fn icon_from_rgba(rgba: &[u8], size: u32) -> Option<HICON> {
    unsafe {
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: size as i32,
                biHeight: -(size as i32),
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        let color = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
        if bits.is_null() || rgba.len() != (size * size * 4) as usize {
            let _ = DeleteObject(color.into());
            return None;
        }
        let pixels = std::slice::from_raw_parts_mut(bits.cast::<u8>(), rgba.len());
        for (to, from) in pixels
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(rgba.as_chunks::<4>().0)
        {
            *to = [from[2], from[1], from[0], from[3]];
        }
        let mask = CreateBitmap(size as i32, size as i32, 1, 1, None);
        let icon = CreateIconIndirect(&ICONINFO {
            fIcon: windows::core::BOOL(1),
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: mask,
            hbmColor: color,
        })
        .ok();
        let _ = DeleteObject(mask.into());
        let _ = DeleteObject(color.into());
        icon
    }
}

/// Reusable GDI surface and font for `Look::Number` coverage rendering,
/// avoiding `CreateCompatibleDC` / `CreateDIBSection` / `CreateFontIndirectW`
/// churn on every CPU percentage change.
pub(super) struct TextScratch {
    dc: HDC,
    bitmap: HBITMAP,
    old_bitmap: HGDIOBJ,
    bits: *mut u8,
    size: u32,
    font_height: i32,
    font: HFONT,
    old_font: HGDIOBJ,
}

// `NativeTray` owns `TextScratch` exclusively on the single `argus-tray` thread.
unsafe impl Send for TextScratch {}

impl TextScratch {
    fn render(
        &mut self,
        text: &str,
        size: u32,
        rect: tray_icon::Rect,
        font: f32,
    ) -> Option<Vec<u8>> {
        let height = -(font.round() as i32).max(1);
        unsafe {
            if self.size != size || self.dc.is_invalid() || self.bits.is_null() {
                self.release();
                let dc = CreateCompatibleDC(None);
                if dc.is_invalid() {
                    return None;
                }
                let info = BITMAPINFO {
                    bmiHeader: BITMAPINFOHEADER {
                        biSize: size_of::<BITMAPINFOHEADER>() as u32,
                        biWidth: size as i32,
                        biHeight: -(size as i32),
                        biPlanes: 1,
                        biBitCount: 32,
                        biCompression: BI_RGB.0,
                        ..Default::default()
                    },
                    ..Default::default()
                };
                let mut bits = std::ptr::null_mut();
                let Ok(bitmap) =
                    CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0)
                else {
                    let _ = DeleteDC(dc);
                    return None;
                };
                if bits.is_null() {
                    let _ = DeleteObject(bitmap.into());
                    let _ = DeleteDC(dc);
                    return None;
                }
                let old_bitmap = SelectObject(dc, bitmap.into());
                SetBkMode(dc, TRANSPARENT);
                SetTextColor(dc, COLORREF(0x00ff_ffff));
                self.dc = dc;
                self.bitmap = bitmap;
                self.old_bitmap = old_bitmap;
                self.bits = bits.cast::<u8>();
                self.size = size;
            }
            if self.font_height != height || self.font.is_invalid() {
                if !self.font.is_invalid() {
                    SelectObject(self.dc, self.old_font);
                    let _ = DeleteObject(self.font.into());
                    self.font = HFONT::default();
                }
                let face = wide("Segoe UI");
                let mut name = [0u16; 32];
                name[..face.len()].copy_from_slice(&face);
                let created = CreateFontIndirectW(&LOGFONTW {
                    lfHeight: height,
                    lfWeight: FW_BOLD.0 as i32,
                    lfQuality: ANTIALIASED_QUALITY,
                    lfFaceName: name,
                    ..Default::default()
                });
                if created.is_invalid() {
                    return None;
                }
                self.old_font = SelectObject(self.dc, created.into());
                self.font = created;
                self.font_height = height;
            }
            let byte_len = (size * size * 4) as usize;
            std::ptr::write_bytes(self.bits, 0, byte_len);
            let mut area = RECT {
                left: rect[0].round() as i32,
                top: rect[1].round() as i32,
                right: rect[2].round() as i32,
                bottom: rect[3].round() as i32,
            };
            let mut units: [u16; 8] = [0; 8];
            let mut count = 0;
            for u in text.encode_utf16() {
                if count < units.len() {
                    units[count] = u;
                    count += 1;
                }
            }
            DrawTextW(
                self.dc,
                &mut units[..count],
                &mut area,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );
            let _ = GdiFlush();
            Some(
                std::slice::from_raw_parts(self.bits, byte_len)
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|pixel| pixel[1])
                    .collect(),
            )
        }
    }

    fn release(&mut self) {
        unsafe {
            if !self.dc.is_invalid() {
                if !self.font.is_invalid() {
                    SelectObject(self.dc, self.old_font);
                    let _ = DeleteObject(self.font.into());
                }
                if !self.bitmap.is_invalid() {
                    SelectObject(self.dc, self.old_bitmap);
                    let _ = DeleteObject(self.bitmap.into());
                }
                let _ = DeleteDC(self.dc);
            }
        }
        self.dc = HDC::default();
        self.bitmap = HBITMAP::default();
        self.old_bitmap = HGDIOBJ::default();
        self.bits = std::ptr::null_mut();
        self.size = 0;
        self.font_height = 0;
        self.font = HFONT::default();
        self.old_font = HGDIOBJ::default();
    }
}

impl Default for TextScratch {
    fn default() -> Self {
        Self {
            dc: HDC::default(),
            bitmap: HBITMAP::default(),
            old_bitmap: HGDIOBJ::default(),
            bits: std::ptr::null_mut(),
            size: 0,
            font_height: 0,
            font: HFONT::default(),
            old_font: HGDIOBJ::default(),
        }
    }
}

impl Drop for TextScratch {
    fn drop(&mut self) {
        self.release();
    }
}

std::thread_local! {
    /// The painters of the latest previews, the newest last: the components
    /// page draws its previews in the saved family, the font dialog in the
    /// one picked, sizes apart.
    static PREVIEW_PAINTERS: std::cell::RefCell<Vec<taskbar_draw::Painter>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// How many painters `PREVIEW_PAINTERS` keeps.
const PREVIEW_PAINTERS_KEPT: usize = 3;

pub(crate) fn clear_preview_painter() {
    PREVIEW_PAINTERS.with_borrow_mut(Vec::clear);
}

/// A taskbar's colour, as `0x00bbggrr`: the test stand-in's, and the
/// ground of the monitor's previews.
pub fn taskbar_color(light: bool) -> u32 {
    if light { 0x00f3_f3f3 } else { 0x0020_2020 }
}

/// The taskbar monitor drawn for a preview.
pub struct TaskbarPreview {
    /// Its width and height in pixels.
    pub width: u32,
    pub height: u32,
    /// An opaque image on the taskbar's colour, straight BGRA.
    pub pixels: Vec<u8>,
    /// Where each value lies in it, by its reading's key: left, top, right
    /// and bottom. The two rates of a pair come one by one where each has a
    /// line or a column of its own.
    pub values: Vec<(String, [i32; 4])>,
    /// The gaps between two groups.
    pub seams: Vec<[i32; 4]>,
}

/// How high a picture of the taskbar's monitor is laid out at `scale`, and
/// how much of that is left out over and under it: laid out as on Windows
/// 11's 48 px taskbar, then cut to the middle band where every style's
/// readings lie (44 px at Large so its 44 px curve tiles and two rows stay
/// whole, 40 px otherwise).
fn preview_band(look: TaskbarLook, scale: f32) -> (i32, i32) {
    let height = (48. * scale).round() as i32;
    let trim = if look.size == crate::settings::TaskbarSize::Large {
        2.
    } else {
        4.
    };
    let cut = ((trim * scale).round() as i32).clamp(0, height / 2 - 1);
    (height, cut)
}

/// `rect` of the layout in the picture, which leaves `cut` of it out over it
/// and under it and is `shown` high.
fn within_band([left, top, right, bottom]: [i32; 4], cut: i32, shown: i32) -> [i32; 4] {
    let down = |y: i32| (y - cut).clamp(0, shown);
    [left, down(top), right, down(bottom)]
}

/// Calls `f` with a painter kept for pictures of `look` in `family`.
fn with_preview_painter<R>(
    look: TaskbarLook,
    family: &str,
    scale: f32,
    f: impl FnOnce(&taskbar_draw::Painter) -> Option<R>,
) -> Option<R> {
    let font = taskbar_draw::font_size(scale * look.size.factor());
    let locale = argus_core::i18n::shown_tag();
    let chosen = argus_core::monitors::font_family(family).unwrap_or_default();
    PREVIEW_PAINTERS.with_borrow_mut(|painters| {
        painters.retain(|painter| painter.locale_tag == locale);
        let found = painters.iter().position(|painter| {
            painter.font == font
                && painter.chosen == chosen
                && painter.font_weight == look.font_weight
        });
        let painter = match found {
            Some(index) => painters.remove(index),
            None => taskbar_draw::Painter::new(font, &chosen, look.font_weight)?,
        };
        painters.push(painter);
        if painters.len() > PREVIEW_PAINTERS_KEPT {
            painters.remove(0);
        }
        f(painters.last()?)
    })
}

/// Where `gap` is in the picture `taskbar_preview` makes of the same: left,
/// top, right and bottom, pixels.
pub fn taskbar_gaps(
    groups: &[TaskbarGroup],
    look: TaskbarLook,
    family: &str,
    scale: f32,
    gap: crate::settings::Gap,
) -> Vec<[i32; 4]> {
    let (height, cut) = preview_band(look, scale);
    let places = with_preview_painter(look, family, scale, |painter| {
        use argus_view_logic::taskbar_layout::gap_places;
        Some(gap_places(groups, height, scale, look, gap, painter))
    });
    let places = places.unwrap_or_default().into_iter();
    places
        .map(|rect| within_band(rect, cut, height - 2 * cut))
        .collect()
}

/// The taskbar monitor's look in `look` with `groups`, its text in `family`
/// (`TaskbarMonitor::font`), as it would show on the taskbar at `scale`
/// (light or dark, `light`).
pub fn taskbar_preview(
    groups: &[TaskbarGroup],
    look: TaskbarLook,
    family: &str,
    light: bool,
    scale: f32,
) -> Option<TaskbarPreview> {
    with_preview_painter(look, family, scale, |painter| {
        let (height, cut) = preview_band(look, scale);
        let layout = taskbar_draw::lay_out(groups, height, scale, look, painter, None);
        let pixels = painter.paint(&layout, light, None, scale)?;
        let row = layout.width as usize * 4;
        let mut pixels = pixels[cut as usize * row..(height - cut) as usize * row].to_vec();
        let [red, green, blue, _] = taskbar_color(light).to_le_bytes();
        for pixel in pixels.as_chunks_mut::<4>().0 {
            let clear = 1. - f32::from(pixel[3]) / 255.;
            for (channel, ground) in pixel.iter_mut().zip([blue, green, red]) {
                *channel = (f32::from(*channel) + f32::from(ground) * clear).round() as u8;
            }
            pixel[3] = 255;
        }
        let shown = height - 2 * cut;
        let within = |rect| within_band(rect, cut, shown);
        let values = layout.lit.iter().filter_map(|lit| match &lit.reading {
            TaskbarTarget::Reading(key) => Some((key.clone(), within(lit.rect))),
            TaskbarTarget::More => None,
        });
        Some(TaskbarPreview {
            width: layout.width as u32,
            height: shown as u32,
            pixels,
            values: values.collect(),
            seams: layout.seams.iter().copied().map(within).collect(),
        })
    })
}

/// The icon a tray update shows.
enum Live {
    /// The app's icon (with its badge).
    Logo,
    /// An icon already held by `NativeTray`.
    Same(HICON),
    /// A newly drawn live icon, its visual key, and its pixels.
    New(tray_icon::VisualKey, HICON, Vec<u8>),
    /// A newly drawn runner frame (`key`, `slot`, `icon`).
    Runner((u32, bool, u8, bool), usize, HICON),
}

/// The runner's five frames as `HICON`s for one `(size, light, tier, badge)`
/// state, so cycling frames at up to 40 Hz reuses handles without resampling
/// or GDI allocation on every tick.
pub(super) struct RunnerIcons {
    key: (u32, bool, u8, bool),
    frames: [Option<isize>; tray_icon::FRAMES],
}

pub(super) struct NativeTray {
    pub(super) hwnd: isize,
    pub(super) guid: GUID,
    /// Cached shared `LR_SHARED` base icon `(size, HICON)`.
    pub(super) base: Option<(i32, isize)>,
    /// Cached badged logo `(size, HICON)` owned by `NativeTray`.
    pub(super) badge: Option<(i32, isize)>,
    pub(super) generation: Option<u64>,
    /// The live icon shown, its visual key, and the pixels it was made from.
    pub(super) live: Option<(tray_icon::VisualKey, isize, Vec<u8>)>,
    /// Cached `HICON` handles for the five runner frames.
    pub(super) runner: Option<RunnerIcons>,
    /// Reusable GDI surface/font for `Look::Number`.
    pub(super) text_scratch: TextScratch,
    /// The number of the last notification the shell took (`tray::Notification`).
    pub(super) notified: u64,
}

impl NativeTray {
    pub(super) fn new(hwnd: isize, guid: GUID) -> Self {
        Self {
            hwnd,
            guid,
            base: None,
            badge: None,
            generation: None,
            live: None,
            runner: None,
            text_scratch: TextScratch::default(),
            notified: 0,
        }
    }

    fn data(&self) -> NOTIFYICONDATAW {
        NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: HWND(self.hwnd as _),
            uID: 1,
            uFlags: NIF_GUID,
            guidItem: self.guid,
            ..Default::default()
        }
    }

    pub(super) fn write(&mut self, update: tray::Update) -> bool {
        self.write_with(update, notify_icon)
    }

    fn write_with(
        &mut self,
        update: tray::Update,
        mut notify: impl FnMut(NOTIFY_ICON_MESSAGE, &NOTIFYICONDATAW) -> bool,
    ) -> bool {
        let mut data = self.data();
        if update.closed {
            let _ = notify(NIM_DELETE, &data);
            return true;
        }
        if update.hidden {
            // Off the tray (false when it was not there): it is added anew
            // when it shows again, and its icons are made then.
            let _ = notify(NIM_DELETE, &data);
            self.generation = None;
            self.set_live(None);
            self.clear_runner();
            self.clear_badge();
            self.text_scratch.release();
            // A notification the shell never took is not shown later.
            if let Some(notification) = &update.notification {
                self.notified = notification.number;
            }
            return true;
        }
        if update.look != TrayIcon::Number {
            self.text_scratch.release();
        }
        // A new live icon replaces the one shown only after the shell took it.
        let mut replaced_live = None;
        let mut replaced_runner = None;
        data.hIcon = match self.live_icon(&update) {
            Live::New(key, icon, pixels) => {
                replaced_live = Some((key, icon, pixels));
                icon
            }
            Live::Runner(key, slot, icon) => {
                replaced_runner = Some((key, slot, icon));
                icon
            }
            Live::Same(icon) => icon,
            Live::Logo => {
                let size = unsafe { GetSystemMetrics(SM_CXSMICON) }.max(16);
                let base = match self.base.filter(|(s, _)| *s == size) {
                    Some((_, handle)) => HICON(handle as _),
                    None => {
                        let Ok(loaded) = (unsafe { base_tray_icon() }) else {
                            return false;
                        };
                        self.base = Some((size, loaded.0 as isize));
                        loaded
                    }
                };
                if update.badge && self.badge.is_none_or(|(s, _)| s != size) {
                    self.clear_badge();
                    self.badge =
                        unsafe { create_badged_icon(base) }.map(|icon| (size, icon.0 as isize));
                }
                if update.badge {
                    self.badge.map(|(_, icon)| HICON(icon as _)).unwrap_or(base)
                } else {
                    base
                }
            }
        };
        data.uFlags |= NIF_MESSAGE | NIF_ICON | NIF_TIP;
        if update.tip {
            data.uFlags |= NIF_SHOWTIP;
        }
        data.uCallbackMessage = TRAY_MESSAGE;
        let title = wide(&update.title);
        let length = title.len().saturating_sub(1).min(data.szTip.len() - 1);
        data.szTip[..length].copy_from_slice(&title[..length]);
        // A notification the shell has not taken yet goes with this write.
        let notification = update
            .notification
            .as_ref()
            .filter(|notification| notification.number != self.notified);
        if let Some(notification) = notification {
            data.uFlags |= NIF_INFO;
            // No icon in the body: the notification's header shows the
            // program's own. Quiet time (a new account's first hour) holds it.
            data.dwInfoFlags = NIIF_NONE | NIIF_RESPECT_QUIET_TIME;
            fill_wide(&mut data.szInfoTitle, &notification.title);
            fill_wide(&mut data.szInfo, &notification.text);
        }
        let known = self.generation == Some(update.generation);
        let (first, retry) = if known {
            (NIM_MODIFY, NIM_ADD)
        } else {
            (NIM_ADD, NIM_MODIFY)
        };
        let added = if notify(first, &data) {
            Some(!known)
        } else if notify(retry, &data) {
            Some(known)
        } else {
            None
        };
        match replaced_live {
            Some((key, icon, pixels)) if added.is_some() => {
                self.clear_runner();
                self.set_live(Some((key, icon.0 as isize, pixels)));
            }
            Some((_, icon, _)) => unsafe {
                let _ = DestroyIcon(icon);
            },
            // Switched away from a single-image live icon: release it.
            None if added.is_some()
                && !matches!(
                    update.look,
                    TrayIcon::Load | TrayIcon::Share | TrayIcon::Number
                ) =>
            {
                self.set_live(None);
            }
            None => {}
        }
        match replaced_runner {
            Some((key, slot, icon)) if added.is_some() => {
                self.set_live(None);
                if self.runner.as_ref().is_none_or(|cached| cached.key != key) {
                    self.clear_runner();
                    self.runner = Some(RunnerIcons {
                        key,
                        frames: [None; tray_icon::FRAMES],
                    });
                }
                if let Some(previous) =
                    self.runner.as_mut().unwrap().frames[slot].replace(icon.0 as isize)
                {
                    unsafe {
                        let _ = DestroyIcon(HICON(previous as _));
                    }
                }
            }
            Some((_, _, icon)) => unsafe {
                let _ = DestroyIcon(icon);
            },
            None if added.is_some() && update.look != TrayIcon::Runner => self.clear_runner(),
            None => {}
        }
        match added {
            Some(added) => {
                if added {
                    // Version 4: the hover card, and the anchor point with each click.
                    let mut version = self.data();
                    version.Anonymous.uVersion = NOTIFYICON_VERSION_4;
                    RUNTIME
                        .version_4
                        .store(notify(NIM_SETVERSION, &version), Ordering::Relaxed);
                }
                self.generation = Some(update.generation);
                if let Some(notification) = notification {
                    self.notified = notification.number;
                }
                true
            }
            None => {
                self.generation = None;
                argus_core::diagnostics::warn("tray update", "Shell_NotifyIconW returned false");
                false
            }
        }
    }

    /// The live icon for `update`: a new one when its pixels changed, the
    /// one shown when they did not.
    fn live_icon(&mut self, update: &tray::Update) -> Live {
        let look = match update.look {
            TrayIcon::Logo => return Live::Logo,
            TrayIcon::Load => tray_icon::Look::Load,
            TrayIcon::Share => tray_icon::Look::Share,
            TrayIcon::Number => tray_icon::Look::Number,
            TrayIcon::Runner => tray_icon::Look::Runner,
        };
        let size = unsafe { GetSystemMetrics(SM_CXSMICON) }.max(16) as u32;
        if look == tray_icon::Look::Runner {
            let key = (
                size,
                update.light,
                tray_icon::memory_tier(update.memory),
                update.badge,
            );
            let slot = usize::from(update.frame) % tray_icon::FRAMES;
            if let Some(cached) = &self.runner
                && cached.key == key
                && let Some(icon) = cached.frames[slot]
            {
                return Live::Same(HICON(icon as _));
            }
            let spec = tray_icon::Spec {
                look,
                load: update.load,
                recent: update.recent,
                level: update.level,
                memory: update.memory,
                frame: slot as u8,
                light: update.light,
                badge: update.badge,
            };
            let pixels = tray_icon::render(spec, size, &|_, _, _| None);
            return match icon_from_rgba(&pixels, size) {
                Some(icon) => Live::Runner(key, slot, icon),
                None => Live::Logo,
            };
        }
        let spec = tray_icon::Spec {
            look,
            load: update.load,
            recent: update.recent,
            level: update.level,
            memory: update.memory,
            frame: update.frame,
            light: update.light,
            badge: update.badge,
        };
        let key = tray_icon::visual_key(spec, size);
        if let Some((cached_key, icon, _)) = &self.live
            && *cached_key == key
        {
            return Live::Same(HICON(*icon as _));
        }
        let scratch = &mut self.text_scratch;
        let pixels = {
            let scratch = std::cell::RefCell::new(scratch);
            tray_icon::render(spec, size, &|text, rect, font| {
                scratch.borrow_mut().render(text, size, rect, font)
            })
        };
        if let Some((cached_key, icon, shown)) = &mut self.live
            && *shown == pixels
        {
            *cached_key = key;
            return Live::Same(HICON(*icon as _));
        }
        match icon_from_rgba(&pixels, size) {
            Some(icon) => Live::New(key, icon, pixels),
            // Without a drawn icon the app's stands in.
            None => Live::Logo,
        }
    }

    fn set_live(&mut self, live: Option<(tray_icon::VisualKey, isize, Vec<u8>)>) {
        if let Some((_, icon, _)) = std::mem::replace(&mut self.live, live) {
            unsafe {
                let _ = DestroyIcon(HICON(icon as _));
            }
        }
    }

    fn clear_badge(&mut self) {
        if let Some((_, icon)) = self.badge.take() {
            unsafe {
                let _ = DestroyIcon(HICON(icon as _));
            }
        }
    }

    fn clear_runner(&mut self) {
        if let Some(cached) = self.runner.take() {
            for icon in cached.frames.into_iter().flatten() {
                unsafe {
                    let _ = DestroyIcon(HICON(icon as _));
                }
            }
        }
    }
}

impl Drop for NativeTray {
    fn drop(&mut self) {
        self.set_live(None);
        self.clear_runner();
        self.clear_badge();
        self.text_scratch.release();
    }
}

#[cfg(test)]
mod tray_tests {
    use super::super::{tray, tray_identity};
    use super::NativeTray;
    use crate::settings::TrayIcon;
    use std::path::Path;
    use windows::Win32::UI::Shell::{
        NIF_GUID, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIIF_RESPECT_QUIET_TIME,
        NIM_ADD, NIM_DELETE, NIM_MODIFY, NIM_SETVERSION,
    };

    #[test]
    fn a_notification_goes_with_writes_until_the_shell_takes_it_and_then_never_again() {
        let mut icon = NativeTray::new(
            1,
            tray_identity::guid(
                "dev.argus.taskmanager.test.tray",
                Path::new(r"C:\Argus\argus.exe"),
            ),
        );
        let update = tray::Update {
            title: "Argus".into(),
            look: TrayIcon::Logo,
            notification: Some(tray::Notification {
                number: 1,
                title: "Argus 1.2.0 已准备就绪".into(),
                text: "更".repeat(300),
            }),
            ..Default::default()
        };
        let mut carried = Vec::new();
        for shell_answers in [false, true, true] {
            icon.write_with(update.clone(), |message, data| {
                if message == NIM_ADD || message == NIM_MODIFY {
                    let info = data.uFlags.contains(NIF_INFO);
                    carried.push(info);
                    if info {
                        let title = data.szInfoTitle.split(|unit| *unit == 0).next().unwrap();
                        assert_eq!(String::from_utf16_lossy(title), "Argus 1.2.0 已准备就绪");
                        // Cut to the field, with room for the terminating null.
                        assert_eq!(data.szInfo.iter().position(|unit| *unit == 0), Some(255));
                        assert!(data.dwInfoFlags.contains(NIIF_RESPECT_QUIET_TIME));
                    }
                }
                shell_answers
            });
        }
        // Refused (both attempts carried it), taken, then not sent again.
        assert_eq!(carried, [true, true, true, false]);
    }

    #[test]
    fn tray_requests_keep_identity_through_changes_recreation_retry_and_deletion() {
        let guid = tray_identity::guid(
            "dev.argus.taskmanager.test.tray",
            Path::new(r"C:\Argus\argus.exe"),
        );
        let mut icon = NativeTray::new(1, guid);
        let mut calls = Vec::new();
        let mut icons = Vec::new();
        let mut adds = 0;
        for (title, badge, generation, closed, look, tip) in [
            ("initial", false, 0, false, TrayIcon::Load, false),
            ("changed tooltip", true, 0, false, TrayIcon::Load, false),
            ("Explorer restarted", false, 1, false, TrayIcon::Load, false),
            ("same pixels", false, 1, false, TrayIcon::Load, true),
            ("app icon", false, 1, false, TrayIcon::Logo, true),
            ("", false, 1, true, TrayIcon::Logo, true),
        ] {
            icon.write_with(
                tray::Update {
                    title: title.into(),
                    badge,
                    generation,
                    closed,
                    look,
                    load: Some(35),
                    tip,
                    ..Default::default()
                },
                |message, data| {
                    assert_eq!(data.guidItem, guid);
                    assert!(data.uFlags.contains(NIF_GUID));
                    if message == NIM_ADD || message == NIM_MODIFY {
                        assert!(data.uFlags.contains(NIF_ICON | NIF_MESSAGE | NIF_TIP));
                        assert_eq!(data.uFlags.contains(NIF_SHOWTIP), tip);
                        icons.push(data.hIcon.0 as isize);
                    }
                    calls.push(message);
                    // Exercise the NIM_ADD -> NIM_MODIFY retry after recreation.
                    if message == NIM_ADD {
                        adds += 1;
                        return adds != 2;
                    }
                    true
                },
            );
        }
        assert_eq!(
            calls,
            [
                NIM_ADD,
                NIM_SETVERSION,
                NIM_MODIFY,
                NIM_ADD,
                NIM_MODIFY,
                NIM_MODIFY,
                NIM_MODIFY,
                NIM_DELETE
            ]
        );
        // The badge drew new pixels; the same pixels keep the icon shown.
        assert_ne!(icons[0], icons[1]);
        assert_eq!(icons[3], icons[4]);
        assert!(icon.live.is_none(), "the app's icon replaced the live one");
        let restarted = NativeTray::new(2, guid);
        assert_eq!(restarted.data().guidItem, icon.data().guidItem);
        assert_ne!(restarted.data().hWnd, icon.data().hWnd);
    }

    #[test]
    fn hiding_deletes_the_icon_and_its_handles_and_showing_adds_it_anew_without_old_notices() {
        let guid = tray_identity::guid(
            "dev.argus.taskmanager.test.hidden",
            Path::new(r"C:\Argus\argus.exe"),
        );
        let mut tray = NativeTray::new(1, guid);
        let update = |hidden: bool, notification: Option<u64>| tray::Update {
            title: "Argus".into(),
            look: TrayIcon::Load,
            load: Some(40),
            hidden,
            notification: notification.map(|number| tray::Notification {
                number,
                title: "update".into(),
                text: "text".into(),
            }),
            ..Default::default()
        };
        let write = |tray: &mut NativeTray, update: tray::Update| {
            let mut calls = Vec::new();
            let mut info = false;
            assert!(tray.write_with(update, |message, data| {
                calls.push(message);
                info |= data.uFlags.contains(NIF_INFO);
                true
            }));
            (calls, info)
        };
        assert_eq!(
            write(&mut tray, update(false, None)).0,
            [NIM_ADD, NIM_SETVERSION]
        );
        assert!(tray.live.is_some());
        // Hidden with a notification the shell never took.
        assert_eq!(write(&mut tray, update(true, Some(1))).0, [NIM_DELETE]);
        assert!(tray.live.is_none() && tray.runner.is_none() && tray.badge.is_none());
        // Shown again: added anew, the old notification left out.
        let (calls, info) = write(&mut tray, update(false, Some(1)));
        assert_eq!(calls, [NIM_ADD, NIM_SETVERSION]);
        assert!(!info);
    }

    #[test]
    fn the_runner_reuses_each_frame_handle_and_replaces_them_when_tier_or_look_changes() {
        let guid = tray_identity::guid(
            "dev.argus.taskmanager.test.runner",
            Path::new(r"C:\Argus\argus.exe"),
        );
        let mut tray = NativeTray::new(1, guid);
        let mut write = |look: TrayIcon, frame: u8, memory: u8| {
            let mut shown = 0isize;
            tray.write_with(
                tray::Update {
                    title: "Argus".into(),
                    look,
                    frame,
                    load: Some(50),
                    memory: Some(memory),
                    ..Default::default()
                },
                |message, data| {
                    if message == NIM_ADD || message == NIM_MODIFY {
                        shown = data.hIcon.0 as isize;
                    }
                    true
                },
            );
            shown
        };
        let first_cycle: Vec<_> = (0..5).map(|f| write(TrayIcon::Runner, f, 45)).collect();
        // Subsequent cycles and readings in the same memory tier reuse the five handles.
        for f in 0..10 {
            assert_eq!(
                write(TrayIcon::Runner, f, 69),
                first_cycle[(f % 5) as usize]
            );
        }
        // Crossing into the amber memory tier draws a fresh set and retires the previous one.
        let amber_zero = write(TrayIcon::Runner, 0, 70);
        assert!(!first_cycle.contains(&amber_zero));
        assert_eq!(write(TrayIcon::Runner, 0, 89), amber_zero);
        // Switching back to another look releases the runner cache.
        let _ = write(TrayIcon::Logo, 0, 70);
        assert!(tray.runner.is_none());
    }

    #[test]
    fn number_look_reuses_text_gdi_scratch_and_releases_it_on_style_change() {
        let guid = tray_identity::guid(
            "dev.argus.taskmanager.test.number",
            Path::new(r"C:\Argus\argus.exe"),
        );
        let mut tray = NativeTray::new(1, guid);
        let write = |tray: &mut NativeTray, look: TrayIcon, load: u8| {
            let mut shown = 0isize;
            tray.write_with(
                tray::Update {
                    title: "Argus".into(),
                    look,
                    load: Some(load),
                    ..Default::default()
                },
                |message, data| {
                    if message == NIM_ADD || message == NIM_MODIFY {
                        shown = data.hIcon.0 as isize;
                    }
                    true
                },
            );
            shown
        };
        let first = write(&mut tray, TrayIcon::Number, 12);
        assert!(!tray.text_scratch.dc.is_invalid());
        let dc_before = tray.text_scratch.dc.0 as isize;
        // Identical load reuses the exact same HICON without redrawing.
        assert_eq!(write(&mut tray, TrayIcon::Number, 12), first);
        // Different load reuses the same GDI DC/DIB scratch and draws a new HICON.
        let second = write(&mut tray, TrayIcon::Number, 85);
        assert_ne!(first, second);
        assert_eq!(tray.text_scratch.dc.0 as isize, dc_before);
        // Leaving `Number` releases the GDI scratch immediately.
        let _ = write(&mut tray, TrayIcon::Logo, 85);
        assert!(tray.text_scratch.dc.is_invalid());
        assert!(tray.live.is_none());
    }
}
