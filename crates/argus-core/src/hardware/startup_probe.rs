//! Development probes for separating Windows GPU queries from vendor SDKs.
//! Each entry uses the ordinary collector implementation and no GUI or service.
use crate::diagnostics::startup_phase;

/// Enumerate/sample Windows GPU data without loading NVML, ADL or IGCL.
pub fn windows_gpu() -> usize {
    let npus = startup_phase("probe.windows-npu.construct", super::npu::NpuTracker::new);
    let excluded = npus.luids();
    let mut tracker = startup_phase("probe.windows-gpu.construct", || {
        super::gpu::GpuTracker::new_with_vendor(
            false,
            super::gpu::DirectXTiming::OnEnumeration,
            &excluded,
        )
    });
    let count = startup_phase("probe.windows-gpu.sample", || {
        tracker.sample(super::BusyGpuSet(&[])).len()
    });
    startup_phase("probe.windows-gpu.close", || drop(tracker));
    count
}

/// Load and sample NVML without D3DKMT enumeration, PDH or window creation.
pub fn nvidia() -> Option<usize> {
    startup_phase("probe.nvml", super::nvml::Nvml::probe_once)
}

/// Keep the diagnostic example on the same NVML implementation as the collector.
pub fn nvidia_utilization() -> Option<impl Fn(u32, u32, u32) -> Option<f32>> {
    let nvml = super::nvml::Nvml::load()?;
    Some(move |bus, device, function| nvml.utilization(bus, device, function))
}
