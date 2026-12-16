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
    /// Display the previous values during idle gating, without extending the curves.
    #[serde(skip)]
    pub power_held: bool,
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
