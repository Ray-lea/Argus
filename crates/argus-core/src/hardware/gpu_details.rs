//! Optional per-adapter telemetry. Distinct measurement domains stay separate.
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct GpuDetails {
    pub hotspot_c: Option<f32>,
    pub memory_c: Option<f32>,
    pub core_vr_c: Option<f32>,
    pub memory_vr_c: Option<f32>,
    pub soc_vr_c: Option<f32>,
    pub fan_percent: Option<f32>,
    pub memory_activity: Option<f32>,
    pub effective_mhz: Option<f32>,
    pub memory_mv: Option<f32>,
    /// Decimal gigabytes per second, per direction.
    pub read_gbps: Option<f32>,
    pub write_gbps: Option<f32>,
    pub policy: Option<GpuPolicy>,
    pub generation: Option<u32>,
    pub lanes: Option<u32>,
    /// Driver-reported KB/s in a short observation window, from the GPU.
    pub tx_kbps: Option<u32>,
    pub rx_kbps: Option<u32>,
    pub replays: Option<u32>,
    /// Explicit 1 s NVML average, distinct from the generic power API on older GPUs.
    pub average_watts: Option<f32>,
    pub instant_watts: Option<f32>,
    /// Degrees left before the driver starts slowing the GPU for heat.
    pub thermal_margin_c: Option<f32>,
    pub slowdown: Option<GpuSlowdown>,
    /// Display the previous values during idle gating, without extending the curves.
    #[serde(skip)]
    pub power_held: bool,
}

/// Seconds the driver held the clocks down for each reason since Argus began
/// sampling the GPU; none where the driver keeps no count. Counting that the
/// driver's current reasons contradict for a sustained period is left out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct GpuSlowdown {
    pub power_cap: Option<f32>,
    pub software_thermal: Option<f32>,
    pub hardware_thermal: Option<f32>,
    pub power_brake: Option<f32>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GpuPolicy {
    /// Reasons seen in the last ADL metrics period.
    Adl(u32),
    /// Instantaneous power, thermal, current, voltage and utilization flags.
    Igcl(u8),
    /// Current NVML clocks event reason mask.
    Nvml(u64),
}
