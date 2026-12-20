//! Interactive hardware self-tests, run on the caller's worker thread with
//! ordinary user privileges; the measurements live in `argus_core`.

use argus_core::hardware_test::{self, HardwareTestKind, HardwareTestResult};

/// Runs one hardware test to completion and returns its measurements.
pub fn run_hardware_test(kind: HardwareTestKind) -> HardwareTestResult {
    hardware_test::run(kind)
}
