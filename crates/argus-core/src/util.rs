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

    pub fn len(&self) -> usize {
        self.data.len() * 8
    }

    pub fn grow_to(&mut self, bytes: usize) {
        if bytes > self.len() {
            self.data.resize(bytes.div_ceil(8), 0);
        }
    }

    pub fn reset_to(&mut self, bytes: usize) {
        let words = bytes.div_ceil(8);
        self.data.clear();
        self.data.shrink_to(words);
        self.data.resize(words, 0);
        self.window_peak = 0;
        self.window_reads = 0;
    }

    /// Ensures at least `needed` bytes, shrinking only after `window` consecutive
    /// non-growing calls whose peak `needed` stayed below a quarter of the current
    /// length (and above `floor`). Prevents thrashing when large and small queries
    /// share one buffer within each sampling tick. Returns `true` if resized.
    pub fn fit_windowed(&mut self, needed: usize, floor: usize, window: u8) -> bool {
        if self.len() < needed {
            self.grow_to(needed);
            self.window_peak = needed;
            self.window_reads = 0;
            return true;
        }
        self.window_peak = self.window_peak.max(needed);
        self.window_reads = self.window_reads.saturating_add(1);
        if self.window_reads < window.max(1) {
            return false;
        }
        let peak = self.window_peak;
        self.window_peak = 0;
        self.window_reads = 0;
        if self.len() > peak.saturating_mul(4).max(floor) {
            self.reset_to(peak.saturating_mul(2).max(floor));
            return true;
        }
        false
    }

    pub fn as_mut_ptr(&mut self) -> *mut core::ffi::c_void {
        self.data.as_mut_ptr().cast()
    }

    pub fn as_ptr(&self) -> *const u8 {
        self.data.as_ptr().cast()
    }
}
