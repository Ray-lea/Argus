//! Report admission changes separately from per-frame diagnostics.
use super::*;

pub(super) fn enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED
        .get_or_init(|| diagnostics() || std::env::var_os("ARGUS_GPUI_CHART_DECISIONS").is_some())
}

impl ChartComposition {
    pub(in super::super) fn admission(&mut self, reason: &'static str, value: u64, limit: u64) {
        if !enabled() || self.last_admission == reason {
            return;
        }
        self.last_admission = reason;
        match reason {
            "incompatible-image" if f32::from_bits(value as u32).is_finite() => println!(
                "{{\"event\":\"gpu-chart-admission\",\"reason\":\"{reason}\",\"displayHeight\":{},\"textureHeight\":{limit}}}",
                f32::from_bits(value as u32)
            ),
            "incompatible-image" => {
                println!("{{\"event\":\"gpu-chart-admission\",\"reason\":\"{reason}\"}}")
            }
            "strip-limit" | "foreground-budget" => println!(
                "{{\"event\":\"gpu-chart-admission\",\"reason\":\"{reason}\",\"availableBytes\":{value},\"budgetBytes\":{limit}}}"
            ),
            _ if limit != 0 => println!(
                "{{\"event\":\"gpu-chart-admission\",\"reason\":\"{reason}\",\"estimatedBytes\":{value},\"budgetBytes\":{limit}}}"
            ),
            _ => println!("{{\"event\":\"gpu-chart-admission\",\"reason\":\"{reason}\"}}"),
        }
    }

    pub(super) fn charge(&self, stage: &str) {
        let Some(adapter) = &self.trace_adapter else {
            return;
        };
        let mut local = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
        let mut non_local = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
        if unsafe { adapter.QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, &mut local) }
            .is_ok()
            && unsafe {
                adapter.QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_NON_LOCAL, &mut non_local)
            }
            .is_ok()
        {
            println!(
                "{{\"event\":\"gpu-chart-charge\",\"stage\":\"{stage}\",\"local\":{},\"nonLocal\":{}}}",
                local.CurrentUsage, non_local.CurrentUsage
            );
        }
    }
}
