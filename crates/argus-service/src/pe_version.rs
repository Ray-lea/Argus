//! Shared PE version-resource reader for driver and taskmgr verification.

use std::path::Path;

use windows::Win32::Foundation::{GetLastError, SetLastError, WIN32_ERROR};
use windows::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VS_FIXEDFILEINFO, VerQueryValueW,
};
use windows::core::{PCWSTR, w};

use crate::util::{wide, win};

pub(crate) struct VersionResource {
    pub version: (u32, u32, u32, u32),
    pub size: u32,
    data: Vec<u64>,
}

pub(crate) struct VersionError {
    pub stage: &'static str,
    pub size: Option<u32>,
    pub native_error: Option<u32>,
    pub os_error: Option<u32>,
}

impl VersionResource {
    pub(crate) fn translations(&self) -> Vec<u32> {
        let mut translation = std::ptr::null_mut();
        let mut translation_bytes = 0;
        let start = self.data.as_ptr() as usize;
        if unsafe {
            VerQueryValueW(
                self.data.as_ptr().cast(),
                w!(r"\VarFileInfo\Translation"),
                &mut translation,
                &mut translation_bytes,
            )
        }
        .as_bool()
            && !translation.is_null()
            && translation_bytes <= 64
            && translation_bytes % 4 == 0
            && (translation as usize) >= start
            && (translation as usize)
                .checked_add(translation_bytes as usize)
                .is_some_and(|end| end <= start + self.size as usize)
        {
            (0..translation_bytes as usize / 4)
                .map(|index| {
                    let pair =
                        unsafe { std::ptr::read_unaligned(translation.cast::<u32>().add(index)) };
                    pair.rotate_left(16)
                })
                .collect()
        } else {
            Vec::new()
        }
    }

    pub(crate) fn original_filename(&self) -> Option<String> {
        let mut original = std::ptr::null_mut();
        let mut characters = 0;
        let start = self.data.as_ptr() as usize;
        if !unsafe {
            VerQueryValueW(
                self.data.as_ptr().cast(),
                w!(r"\StringFileInfo\040904b0\OriginalFilename"),
                &mut original,
                &mut characters,
            )
        }
        .as_bool()
            || !(1..=256).contains(&characters)
            || original.is_null()
            || (original as usize) < start
            || (original as usize)
                .checked_add(characters as usize * 2)
                .is_none_or(|end| end > start + self.size as usize)
        {
            return None;
        }
        let slice =
            unsafe { std::slice::from_raw_parts(original.cast::<u16>(), characters as usize) };
        Some(
            String::from_utf16_lossy(slice)
                .trim_end_matches('\0')
                .to_owned(),
        )
    }
}

pub(crate) fn read(path: &Path) -> Result<VersionResource, VersionError> {
    let path = wide(&path.to_string_lossy());
    let size = unsafe {
        SetLastError(WIN32_ERROR(0));
        GetFileVersionInfoSizeW(PCWSTR(path.as_ptr()), None)
    };
    let native_error = (size == 0).then(|| unsafe { GetLastError() }.0);
    if !(52..=1024 * 1024).contains(&size) {
        return Err(VersionError {
            stage: "GetFileVersionInfoSizeW",
            size: Some(size),
            native_error,
            os_error: None,
        });
    }
    let mut data = vec![0u64; (size as usize).div_ceil(8)];
    if let Err(error) =
        unsafe { GetFileVersionInfoW(PCWSTR(path.as_ptr()), None, size, data.as_mut_ptr().cast()) }
    {
        return Err(VersionError {
            stage: "GetFileVersionInfoW",
            size: Some(size),
            native_error: None,
            os_error: Some(win(error)),
        });
    }
    let mut pointer = std::ptr::null_mut();
    let mut len = 0;
    let start = data.as_ptr() as usize;
    if !unsafe { VerQueryValueW(data.as_ptr().cast(), w!(r"\"), &mut pointer, &mut len) }.as_bool()
        || (len as usize) < size_of::<VS_FIXEDFILEINFO>()
        || pointer.is_null()
        || (pointer as usize) < start
        || (pointer as usize)
            .checked_add(size_of::<VS_FIXEDFILEINFO>())
            .is_none_or(|end| end > start + size as usize)
    {
        return Err(VersionError {
            stage: "VerQueryValueW fixed version block",
            size: Some(size),
            native_error: None,
            os_error: None,
        });
    }
    let info = unsafe { std::ptr::read_unaligned(pointer.cast::<VS_FIXEDFILEINFO>()) };
    if info.dwSignature != 0xfeef04bd {
        return Err(VersionError {
            stage: "VerQueryValueW fixed version block",
            size: Some(size),
            native_error: None,
            os_error: None,
        });
    }
    Ok(VersionResource {
        version: (
            info.dwFileVersionMS >> 16,
            info.dwFileVersionMS & 0xffff,
            info.dwFileVersionLS >> 16,
            info.dwFileVersionLS & 0xffff,
        ),
        size,
        data,
    })
}

pub(crate) fn major_minor_patch(path: &Path) -> Option<(u32, u32, u32)> {
    let resource = read(path).ok()?;
    Some((resource.version.0, resource.version.1, resource.version.2))
}
