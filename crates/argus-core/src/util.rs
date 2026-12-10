use windows::Win32::Foundation::{CloseHandle, FILETIME, HANDLE};

/// Closes the wrapped handle on drop.
pub(crate) struct OwnedHandle(pub HANDLE);

// Kernel handles are valid process-wide, so moving one between threads is fine.
unsafe impl Send for OwnedHandle {}

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

/// A new instance of a Windows Runtime class, activated in the calling
/// thread's apartment. The projections' constructors (`XmlDocument::new`)
/// cache the class factory for the whole process; once the apartment that
/// created it ends (a worker thread exits), COM may unload the factory's DLL,
/// and the next thread to construct one through the cache crashes. Here every
/// call asks the apartment it runs in.
pub(crate) fn activate<T: windows::core::Interface + windows::core::RuntimeName>()
-> windows::core::Result<T> {
    use windows::core::Interface as _;
    unsafe {
        windows::Win32::System::WinRT::RoActivateInstance(&windows::core::HSTRING::from(T::NAME))
    }?
    .cast()
}

/// Null-terminated UTF-16 copy of `s`.
pub(crate) fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Lossy UTF-16 to `String`, stopping at the first NUL.
pub(crate) fn from_wide(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

pub(crate) fn filetime_ticks(ft: FILETIME) -> i64 {
    (((ft.dwHighDateTime as u64) << 32) | ft.dwLowDateTime as u64) as i64
}

/// A heap buffer with 8-byte alignment, suitable for NT structures.
pub(crate) struct AlignedBuf {
    data: Vec<u64>,
    window_peak: usize,
    window_reads: u8,
}

impl AlignedBuf {
    pub fn with_capacity(bytes: usize) -> Self {
        Self {
            data: vec![0; bytes.div_ceil(8)],
            window_peak: 0,
            window_reads: 0,
        }
    }

    pub fn try_with_capacity(bytes: usize) -> Option<Self> {
        let words = bytes.div_ceil(8);
        let mut data = Vec::new();
        data.try_reserve_exact(words).ok()?;
        data.resize(words, 0);
        Some(Self {
            data,
            window_peak: 0,
            window_reads: 0,
        })
    }

    pub fn len(&self) -> usize {
        self.data.len() * 8
    }

    pub fn grow_to(&mut self, bytes: usize) {
        if bytes > self.len() {
            self.data.resize(bytes.div_ceil(8), 0);
        }
    }

    pub fn try_grow_to(&mut self, bytes: usize) -> bool {
        if bytes <= self.len() {
            return true;
        }
        let words = bytes.div_ceil(8);
        let extra = words.saturating_sub(self.data.len());
        if self.data.try_reserve(extra).is_err() && self.data.try_reserve_exact(extra).is_err() {
            return false;
        }
        self.data.resize(words, 0);
        true
    }

    pub fn reset_to(&mut self, bytes: usize) {
        let words = bytes.div_ceil(8);
        self.data.clear();
        self.data.shrink_to(words);
        self.data.resize(words, 0);
        self.window_peak = 0;
        self.window_reads = 0;
    }

    /// Fallible variant of `fit_windowed`: returns `None` if growing fails
    /// under memory pressure instead of aborting.
    pub fn try_fit_windowed(&mut self, needed: usize, floor: usize, window: u8) -> Option<bool> {
        if self.len() < needed {
            if !self.try_grow_to(needed) {
                return None;
            }
            self.window_peak = needed;
            self.window_reads = 0;
            return Some(true);
        }
        self.window_peak = self.window_peak.max(needed);
        self.window_reads = self.window_reads.saturating_add(1);
        if self.window_reads < window.max(1) {
            return Some(false);
        }
        let peak = self.window_peak;
        self.window_peak = 0;
        self.window_reads = 0;
        if self.len() > peak.saturating_mul(4).max(floor) {
            let target = peak.saturating_mul(2).max(floor);
            if let Some(shrunk) = Self::try_with_capacity(target) {
                self.data = shrunk.data;
                return Some(true);
            }
        }
        Some(false)
    }

    pub fn as_mut_ptr(&mut self) -> *mut core::ffi::c_void {
        self.data.as_mut_ptr().cast()
    }

    pub fn as_ptr(&self) -> *const u8 {
        self.data.as_ptr().cast()
    }
}
