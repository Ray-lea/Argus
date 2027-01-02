//! Argus: a driver filter that starts to change presented frames late.
//!
//! NVIDIA's RTX Dynamic Vibrance runs inside the presenting process and
//! rewrites the swap chain's buffer in place, so that retained pixels drift
//! to orange (#819). `flip_check` finds such a change after the first frames
//! and then stops looking. The driver loads the filter's module by itself,
//! and nothing tells when its work begins: while the module is there, the
//! check is repeated.
use super::*;
use std::time::{Duration, Instant};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::core::w;

const NVIDIA: u32 = 0x10de;
const LOOK_EVERY: Duration = Duration::from_secs(1);

#[derive(Default)]
pub(super) struct DriverFilter {
    looked: Option<Instant>,
}

impl DriverFilter {
    /// Whether a completed check of the returned buffers should start over.
    pub(super) fn check_again(&mut self, now: Instant, adapter: &IDXGIAdapter1) -> bool {
        self.due(now) && loaded(adapter)
    }

    fn due(&mut self, now: Instant) -> bool {
        let due = self
            .looked
            .is_none_or(|at| now.saturating_duration_since(at) >= LOOK_EVERY);
        if due {
            self.looked = Some(now);
        }
        due
    }
}

/// The module stays loaded when the windows move to another adapter, whose
/// frames do not pass through it.
fn loaded(adapter: &IDXGIAdapter1) -> bool {
    unsafe {
        GetModuleHandleW(w!("nvAIDVCx.dll")).is_ok()
            && adapter.GetDesc1().is_ok_and(|desc| desc.VendorId == NVIDIA)
    }
}

#[cfg(test)]
mod tests {
    use super::{DriverFilter, LOOK_EVERY};
    use std::time::Instant;

    #[test]
    fn the_filter_is_looked_for_at_once_and_then_once_a_second() {
        let start = Instant::now();
        let mut filter = DriverFilter::default();
        assert!(filter.due(start));
        assert!(!filter.due(start + LOOK_EVERY / 2));
        assert!(filter.due(start + LOOK_EVERY));
        assert!(!filter.due(start + LOOK_EVERY));
    }
}
