//! Keep cross-adapter buffer replacement out of synchronous window placement.
use super::*;
use std::time::{Duration, Instant};

pub(super) fn outputless(adapter: &IDXGIAdapter1) -> bool {
    if std::env::var_os("ARGUS_GPUI_TEST_OUTPUTLESS_RESIZE").is_some()
        && std::env::args_os().any(|arg| arg == "--test")
    {
        return true;
    }
    // A software adapter also has no outputs. Query once per renderer device.
    unsafe {
        adapter
            .GetDesc1()
            .is_ok_and(|d| d.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 == 0)
            && adapter
                .EnumOutputs(0)
                .is_err_and(|e| e.code() == DXGI_ERROR_NOT_FOUND)
    }
}

fn large_change(old: (u32, u32), new: (u32, u32), maximize_changed: bool) -> bool {
    let area = |(w, h): (u32, u32)| u64::from(w) * u64::from(h);
    let (a, b) = (area(old), area(new));
    old != new && (maximize_changed || a.min(b) <= a.max(b) / 2)
}

impl DirectXRenderer {
    pub(crate) fn defer_resize(&self, size: Size<DevicePixels>, maximize_changed: bool) -> bool {
        self.devices.as_ref().is_some_and(|d| d.outputless)
            && large_change(
                (self.width, self.height),
                (size.width.0.max(1) as u32, size.height.0.max(1) as u32),
                maximize_changed,
            )
    }
}

pub(super) struct Resize(Instant);

impl Resize {
    pub(super) fn begin(width: u32, height: u32) -> Self {
        crate::frame_trace::record(18, u64::from(width) << 16 | u64::from(height));
        Self(Instant::now())
    }

    pub(super) fn buffers(&self) -> Duration {
        crate::frame_trace::record(19, 0);
        self.0.elapsed()
    }

    pub(super) fn views(&self) -> Duration {
        crate::frame_trace::record(20, 0);
        self.0.elapsed()
    }

    pub(super) fn finish(self, buffers: Duration, views: Duration, outputless: bool) {
        let elapsed = self.0.elapsed();
        crate::frame_trace::record(21, u64::from(outputless));
        if elapsed >= Duration::from_millis(100) {
            static LAST: std::sync::Mutex<Option<Instant>> = std::sync::Mutex::new(None);
            if let Ok(mut last) = LAST.try_lock()
                && last.is_none_or(|at| at.elapsed() >= Duration::from_secs(60))
            {
                *last = Some(Instant::now());
                log::warn!(target: "argus::graphics",
                    "DirectX slow resize; outputless={outputless}; release_ms={}; buffers_ms={}; views_ms={}",
                    buffers.as_millis(), (views - buffers).as_millis(), (elapsed - views).as_millis());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn defer_jumps_but_not_live_edge_drags_or_unchanged_sizes() {
        let full = (2560, 1440);
        let normal = (1240, 800);
        assert!(super::large_change(full, normal, false));
        assert!(super::large_change(normal, full, false));
        assert!(super::large_change(full, (2400, 1400), true));
        assert!(!super::large_change(full, (2559, 1440), false));
        assert!(!super::large_change(full, full, true));
    }
}
