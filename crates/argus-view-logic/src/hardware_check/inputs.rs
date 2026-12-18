//! The plain inputs the self-check rules read. The interface maps the live
//! snapshot, the device list and the optimization scans into these values;
//! nothing here refers to GPUI or the Windows API.

/// Free space of one mounted volume.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct VolumeSpace {
    /// The drive letter with its colon, as `C:`.
    pub letter: String,
    pub total_bytes: u64,
    pub free_bytes: u64,
}

impl VolumeSpace {
    pub fn free_ratio(&self) -> Option<f32> {
        (self.total_bytes > 0)
            .then(|| (self.free_bytes as f32 / self.total_bytes as f32).clamp(0., 1.))
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CpuCheckInput {
    pub name: String,
    pub load_percent: Option<f32>,
    pub temperature_c: Option<f32>,
    pub base_mhz: Option<u32>,
    pub current_mhz: Option<u32>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MemoryCheckInput {
    pub total_bytes: u64,
    pub used_bytes: u64,
    pub slots_used: u32,
    pub slots_total: u32,
}

impl MemoryCheckInput {
    pub fn used_ratio(&self) -> Option<f32> {
        (self.total_bytes > 0)
            .then(|| (self.used_bytes as f32 / self.total_bytes as f32).clamp(0., 1.))
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct DiskCheckInput {
    pub model: String,
    pub bus: String,
    pub active_percent: Option<f32>,
    pub temperature_c: Option<f32>,
    pub temperature_warning_c: Option<f32>,
    pub response_ms: Option<f32>,
    pub volumes: Vec<VolumeSpace>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct GpuCheckInput {
    pub name: String,
    pub util_percent: Option<f32>,
    pub temperature_c: Option<f32>,
    pub driver_version: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct NicCheckInput {
    pub name: String,
    pub link_speed_bps: u64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SensorCheckInput {
    pub ready: bool,
    pub package_celsius: Option<f32>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ServiceCheckInput {
    /// False until the service state has been read; the check is skipped.
    pub known: bool,
    pub installed: bool,
    pub connected: bool,
}

/// One plug-and-play device as the device tree reports it. `class` is the
/// device class key (`USB`, `Display`, `Audio`, `Bluetooth`, `Net`, `Disk`, …);
/// `problem_code` is zero when the device is working.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DeviceCheckInput {
    pub name: String,
    pub class: String,
    pub problem_code: u32,
    pub disabled: bool,
    pub present: bool,
}

/// The facts one startup entry contributes to the check, kept free of the
/// collection crate's types.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StartupEntryFacts {
    pub enabled: bool,
    pub exists: bool,
    pub has_publisher: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct StartupCheckInput {
    pub entries: usize,
    pub high_impact: usize,
    /// False until the startup entries have been read; the check is skipped.
    pub scanned: bool,
}

impl StartupCheckInput {
    /// Summarizes startup entries. An enabled entry whose program still
    /// exists and has no publisher counts as high impact, because its origin
    /// cannot be attributed.
    pub fn from_entries(entries: &[StartupEntryFacts]) -> StartupCheckInput {
        StartupCheckInput {
            entries: entries.len(),
            high_impact: entries
                .iter()
                .filter(|entry| entry.enabled && entry.exists && !entry.has_publisher)
                .count(),
            scanned: true,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CleanupCheckInput {
    pub reclaimable_bytes: u64,
    pub categories: usize,
    /// False until the cleanup scan has run; the check is skipped.
    pub scanned: bool,
}

/// Everything the rules read. All fields default so a partial scan (only
/// the hardware snapshot, no device tree yet) still yields a report with
/// the missing checks marked as skipped.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CheckInputs {
    pub cpu: CpuCheckInput,
    pub memory: MemoryCheckInput,
    pub disks: Vec<DiskCheckInput>,
    pub gpus: Vec<GpuCheckInput>,
    pub nics: Vec<NicCheckInput>,
    pub sensors: SensorCheckInput,
    pub service: ServiceCheckInput,
    pub devices: Vec<DeviceCheckInput>,
    pub startup: StartupCheckInput,
    pub cleanup: CleanupCheckInput,
    pub installed_apps: Option<usize>,
    pub finished_at_ms: i64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_summary_counts_only_enabled_anonymous_entries_as_high_impact() {
        let summary = StartupCheckInput::from_entries(&[
            StartupEntryFacts {
                enabled: true,
                exists: true,
                has_publisher: false,
            },
            StartupEntryFacts {
                enabled: true,
                exists: false,
                has_publisher: false,
            },
            StartupEntryFacts {
                enabled: false,
                exists: true,
                has_publisher: false,
            },
            StartupEntryFacts {
                enabled: true,
                exists: true,
                has_publisher: true,
            },
        ]);
        assert_eq!(
            summary,
            StartupCheckInput {
                entries: 4,
                high_impact: 1,
                scanned: true,
            }
        );
        let empty = StartupCheckInput::from_entries(&[]);
        assert_eq!(empty.entries, 0);
        assert!(empty.scanned);
    }
}
