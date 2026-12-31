//! What the monitor's pixels go through on their way to its layered window.
use windows::Win32::Foundation::{COLORREF, HWND, POINT, SIZE};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::{ULW_ALPHA, UpdateLayeredWindow};

/// Reusable memory DC and 32-bit DIB section for `UpdateLayeredWindow`,
/// released immediately when the monitor detaches or shuts down.
pub(super) struct LayeredSurface {
    dc: HDC,
    bitmap: HBITMAP,
    old: HGDIOBJ,
    bits: *mut u8,
    width: i32,
    height: i32,
}

impl Default for LayeredSurface {
    fn default() -> Self {
        Self {
            dc: HDC::default(),
            bitmap: HBITMAP::default(),
            old: HGDIOBJ::default(),
            bits: std::ptr::null_mut(),
            width: 0,
            height: 0,
        }
    }
}

impl Drop for LayeredSurface {
    fn drop(&mut self) {
        self.release();
    }
}

impl LayeredSurface {
    pub(super) fn release(&mut self) {
        unsafe {
            if !self.dc.is_invalid() {
                if !self.bitmap.is_invalid() {
                    SelectObject(self.dc, self.old);
                    let _ = DeleteObject(self.bitmap.into());
                }
                let _ = DeleteDC(self.dc);
            }
        }
        self.dc = HDC::default();
        self.bitmap = HBITMAP::default();
        self.old = HGDIOBJ::default();
        self.bits = std::ptr::null_mut();
        self.width = 0;
        self.height = 0;
    }

    /// Gives a layered window `image` (premultiplied BGRA) at its size.
    /// Shows `image` in `window`, moved to `at` with it: for this child
    /// window, its taskbar's pixels, as for `SetWindowPos`.
    pub(super) fn present(
        &mut self,
        window: HWND,
        image: &[u8],
        width: i32,
        height: i32,
        at: Option<POINT>,
    ) -> bool {
        if width <= 0 || height <= 0 || image.len() != (width * height * 4) as usize {
            return false;
        }
        unsafe {
            if self.dc.is_invalid()
                || self.bits.is_null()
                || self.width != width
                || self.height != height
            {
                self.release();
                let memory = CreateCompatibleDC(None);
                if memory.is_invalid() {
                    return false;
                }
                let info = BITMAPINFO {
                    bmiHeader: BITMAPINFOHEADER {
                        biSize: size_of::<BITMAPINFOHEADER>() as u32,
                        biWidth: width,
                        biHeight: -height,
                        biPlanes: 1,
                        biBitCount: 32,
                        biCompression: BI_RGB.0,
                        ..Default::default()
                    },
                    ..Default::default()
                };
                let mut bits = std::ptr::null_mut();
                let Ok(bitmap) =
                    CreateDIBSection(Some(memory), &info, DIB_RGB_COLORS, &mut bits, None, 0)
                else {
                    let _ = DeleteDC(memory);
                    return false;
                };
                if bits.is_null() {
                    let _ = DeleteObject(bitmap.into());
                    let _ = DeleteDC(memory);
                    return false;
                };
                let old = SelectObject(memory, bitmap.into());
                self.dc = memory;
                self.bitmap = bitmap;
                self.old = old;
                self.bits = bits.cast::<u8>();
                self.width = width;
                self.height = height;
            }
            std::ptr::copy_nonoverlapping(image.as_ptr(), self.bits, image.len());
            let size = SIZE {
                cx: width,
                cy: height,
            };
            let origin = POINT::default();
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            let screen = GetDC(None);
            let shown = UpdateLayeredWindow(
                window,
                Some(screen),
                at.as_ref().map(std::ptr::from_ref),
                Some(&size),
                Some(self.dc),
                Some(&origin),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            )
            .is_ok();
            ReleaseDC(None, screen);
            shown
        }
    }
}
