//! The self-check rules: pure functions from `CheckInputs` to one
//! `CheckItem` per catalog entry. Thresholds are constants so the tests can
//! state their boundaries.
use super::catalog::{CheckGroup, def};
use super::inputs::{CheckInputs, DeviceCheckInput, NicCheckInput, VolumeSpace};
use super::report::{CheckItem, CheckReport, CheckStatus};
use crate::hardware_scene::PartId;
use crate::units::ByteUnitExt as _;

pub const CPU_WARN_TEMP_C: f32 = 85.;
pub const CPU_FAULT_TEMP_C: f32 = 95.;
pub const CPU_BUSY_LOAD: f32 = 70.;
pub const CPU_HEAVY_LOAD: f32 = 95.;
pub const MEMORY_WARN_RATIO: f32 = 0.80;
pub const MEMORY_FAULT_RATIO: f32 = 0.95;
pub const DISK_WARN_TEMP_C: f32 = 60.;
pub const DISK_FAULT_TEMP_MARGIN_C: f32 = 5.;
pub const DISK_WARN_RESPONSE_MS: f32 = 20.;
pub const DISK_WARN_FREE_RATIO: f32 = 0.10;
pub const DISK_FAULT_FREE_RATIO: f32 = 0.05;
pub const GPU_WARN_TEMP_C: f32 = 85.;
pub const GPU_FAULT_TEMP_C: f32 = 95.;
pub const GPU_BUSY_UTIL: f32 = 90.;
pub const FREQUENCY_RATIO_WARN: f32 = 0.7;
pub const STARTUP_HIGH_IMPACT_WARN: usize = 1;
pub const CLEANUP_WARN_BYTES: u64 = 1 << 30;
pub const APPS_WARN_COUNT: usize = 100;

fn make_item(
    id: &'static str,
    status: CheckStatus,
    detail_key: &'static str,
    params: Vec<(&'static str, String)>,
) -> CheckItem {
    let def = def(id);
    CheckItem {
        id: def.id,
        group: def.group,
        title_key: def.title_key,
        status,
        detail_key,
        params,
        related_part: None,
        related_device: None,
    }
}

fn with_part(mut item: CheckItem, part: PartId) -> CheckItem {
    item.related_part = Some(part);
    item
}

fn with_device(mut item: CheckItem, device: &str) -> CheckItem {
    item.related_device = Some(device.to_owned());
    item
}

fn temp(value: f32) -> String {
    format!("{value:.0} °C")
}

fn percent(value: f32) -> String {
    format!("{value:.0}%")
}

fn gigahertz(mhz: u32) -> String {
    format!("{:.2} GHz", mhz as f32 / 1000.)
}

fn bytes(value: u64) -> String {
    crate::units::ByteUnit::current().size(value as f64)
}

/// The scene part that shows the disk at `index` (M.2 bays first, then SATA
/// trays).
pub fn disk_part(index: usize) -> PartId {
    match index {
        0 => PartId::M2(0),
        1 => PartId::M2(1),
        2 => PartId::Sata(0),
        _ => PartId::Sata(1),
    }
}

fn severity(status: CheckStatus) -> u8 {
    match status {
        CheckStatus::Skipped => 0,
        CheckStatus::Pending => 1,
        CheckStatus::Running => 2,
        CheckStatus::Pass => 3,
        CheckStatus::Warn => 4,
        CheckStatus::Fail => 5,
    }
}

/// Runs every check in catalog order.
pub fn evaluate(inputs: &CheckInputs) -> CheckReport {
    CheckReport {
        items: vec![
            cpu_temperature(inputs),
            memory_usage(inputs),
            disk_health(inputs),
            disk_response(inputs),
            sensors_available(inputs),
            service_connection(inputs),
            device_problems(inputs),
            cpu_load(inputs),
            cpu_frequency(inputs),
            gpu_load(inputs),
            network_link(inputs),
            peripheral(inputs, "peripherals.usb", "usb"),
            peripheral(inputs, "peripherals.display", "display"),
            peripheral(inputs, "peripherals.audio", "audio"),
            peripheral(inputs, "peripherals.bluetooth", "bluetooth"),
            startup(inputs),
            disk_space(inputs),
            cleanup(inputs),
            apps(inputs),
        ],
        finished_at_ms: inputs.finished_at_ms,
    }
}

/// Runs the checks of the enabled groups (all groups when `enabled` is empty).
pub fn run(inputs: &CheckInputs, enabled: &[CheckGroup]) -> CheckReport {
    let mut report = evaluate(inputs);
    if !enabled.is_empty() {
        report.items.retain(|item| enabled.contains(&item.group));
    }
    report
}

fn cpu_temperature(inputs: &CheckInputs) -> CheckItem {
    let Some(value) = inputs.cpu.temperature_c.filter(|value| value.is_finite()) else {
        return make_item(
            "cpu.temperature",
            CheckStatus::Skipped,
            "hardware.check.detail.notAvailable",
            Vec::new(),
        );
    };
    let (status, key) = if value >= CPU_FAULT_TEMP_C {
        (CheckStatus::Fail, "hardware.check.detail.tempCritical")
    } else if value >= CPU_WARN_TEMP_C {
        (CheckStatus::Warn, "hardware.check.detail.tempHigh")
    } else {
        (CheckStatus::Pass, "hardware.check.detail.tempNormal")
    };
    let params = if status == CheckStatus::Pass {
        vec![("value", temp(value))]
    } else {
        vec![("value", temp(value)), ("limit", temp(CPU_WARN_TEMP_C))]
    };
    with_part(
        make_item("cpu.temperature", status, key, params),
        PartId::Cpu(0),
    )
}

fn memory_usage(inputs: &CheckInputs) -> CheckItem {
    let Some(ratio) = inputs.memory.used_ratio() else {
        return make_item(
            "memory.usage",
            CheckStatus::Skipped,
            "hardware.check.detail.notAvailable",
            Vec::new(),
        );
    };
    let (status, key) = if ratio >= MEMORY_FAULT_RATIO {
        (CheckStatus::Fail, "hardware.check.detail.memoryHigh")
    } else if ratio >= MEMORY_WARN_RATIO {
        (CheckStatus::Warn, "hardware.check.detail.memoryHigh")
    } else {
        (CheckStatus::Pass, "hardware.check.detail.memoryNormal")
    };
    let params = vec![("value", percent(ratio * 100.))];
    let item = make_item("memory.usage", status, key, params);
    if inputs.memory.slots_used > 0 {
        with_part(item, PartId::Ram(0))
    } else {
        item
    }
}

fn disk_health(inputs: &CheckInputs) -> CheckItem {
    if inputs.disks.is_empty() {
        return make_item(
            "disk.health",
            CheckStatus::Skipped,
            "hardware.check.detail.noDisks",
            Vec::new(),
        );
    }
    let mut chosen: Option<(usize, CheckStatus, f32, f32)> = None;
    for (index, disk) in inputs.disks.iter().enumerate() {
        let Some(value) = disk.temperature_c.filter(|value| value.is_finite()) else {
            continue;
        };
        let warn = disk
            .temperature_warning_c
            .filter(|limit| *limit > 0.)
            .unwrap_or(DISK_WARN_TEMP_C);
        let status = if value >= warn + DISK_FAULT_TEMP_MARGIN_C {
            CheckStatus::Fail
        } else if value >= warn {
            CheckStatus::Warn
        } else {
            CheckStatus::Pass
        };
        let better = match chosen {
            None => true,
            Some((_, current, current_temp, _)) => {
                severity(status) > severity(current)
                    || (severity(status) == severity(current) && value > current_temp)
            }
        };
        if better {
            chosen = Some((index, status, value, warn));
        }
    }
    let Some((index, status, value, warn)) = chosen else {
        return make_item(
            "disk.health",
            CheckStatus::Skipped,
            "hardware.check.detail.notAvailable",
            Vec::new(),
        );
    };
    let (key, params) = match status {
        CheckStatus::Pass => (
            "hardware.check.detail.tempNormal",
            vec![("value", temp(value))],
        ),
        CheckStatus::Warn => (
            "hardware.check.detail.tempHigh",
            vec![("value", temp(value)), ("limit", temp(warn))],
        ),
        _ => (
            "hardware.check.detail.tempCritical",
            vec![("value", temp(value)), ("limit", temp(warn))],
        ),
    };
    with_part(
        make_item("disk.health", status, key, params),
        disk_part(index),
    )
}

fn disk_response(inputs: &CheckInputs) -> CheckItem {
    let mut chosen: Option<(usize, f32)> = None;
    for (index, disk) in inputs.disks.iter().enumerate() {
        let Some(value) = disk.response_ms.filter(|value| value.is_finite()) else {
            continue;
        };
        if chosen.is_none_or(|(_, current)| value > current) {
            chosen = Some((index, value));
        }
    }
    let Some((index, value)) = chosen else {
        return make_item(
            "disk.response",
            CheckStatus::Skipped,
            "hardware.check.detail.notAvailable",
            Vec::new(),
        );
    };
    let (status, key, params) = if value >= DISK_WARN_RESPONSE_MS {
        (
            CheckStatus::Warn,
            "hardware.check.detail.diskResponseSlow",
            vec![
                ("value", format!("{value:.1} ms")),
                ("limit", format!("{DISK_WARN_RESPONSE_MS:.0} ms")),
            ],
        )
    } else {
        (
            CheckStatus::Pass,
            "hardware.check.detail.diskResponseNormal",
            vec![("value", format!("{value:.1} ms"))],
        )
    };
    with_part(
        make_item("disk.response", status, key, params),
        disk_part(index),
    )
}

fn sensors_available(inputs: &CheckInputs) -> CheckItem {
    if inputs.sensors.ready {
        make_item(
            "sensors.available",
            CheckStatus::Pass,
            "hardware.check.detail.sensorsReady",
            Vec::new(),
        )
    } else {
        make_item(
            "sensors.available",
            CheckStatus::Skipped,
            "hardware.check.detail.sensorsMissing",
            Vec::new(),
        )
    }
}

fn service_connection(inputs: &CheckInputs) -> CheckItem {
    if !inputs.service.known {
        return make_item(
            "service.connection",
            CheckStatus::Skipped,
            "hardware.check.detail.notAvailable",
            Vec::new(),
        );
    }
    if !inputs.service.installed {
        make_item(
            "service.connection",
            CheckStatus::Warn,
            "hardware.check.detail.serviceMissing",
            Vec::new(),
        )
    } else if !inputs.service.connected {
        make_item(
            "service.connection",
            CheckStatus::Warn,
            "hardware.check.detail.serviceDisconnected",
            Vec::new(),
        )
    } else {
        make_item(
            "service.connection",
            CheckStatus::Pass,
            "hardware.check.detail.serviceConnected",
            Vec::new(),
        )
    }
}

fn device_problems(inputs: &CheckInputs) -> CheckItem {
    if inputs.devices.is_empty() {
        return make_item(
            "devices.problems",
            CheckStatus::Skipped,
            "hardware.check.detail.noDevices",
            Vec::new(),
        );
    }
    let problems: Vec<&DeviceCheckInput> = inputs
        .devices
        .iter()
        .filter(|device| device.present && (device.problem_code != 0 || device.disabled))
        .collect();
    if problems.is_empty() {
        return make_item(
            "devices.problems",
            CheckStatus::Pass,
            "hardware.check.detail.devicesOk",
            vec![("count", inputs.devices.len().to_string())],
        );
    }
    let severe = problems
        .iter()
        .any(|device| device.problem_code != 0 && !device.disabled);
    let status = if severe {
        CheckStatus::Fail
    } else {
        CheckStatus::Warn
    };
    let params = vec![
        ("count", problems.len().to_string()),
        ("total", inputs.devices.len().to_string()),
    ];
    let item = make_item(
        "devices.problems",
        status,
        "hardware.check.detail.devicesProblem",
        params,
    );
    match problems.first() {
        Some(device) => with_device(item, &device.name),
        None => item,
    }
}

fn cpu_load(inputs: &CheckInputs) -> CheckItem {
    let Some(value) = inputs.cpu.load_percent.filter(|value| value.is_finite()) else {
        return make_item(
            "cpu.load",
            CheckStatus::Skipped,
            "hardware.check.detail.notAvailable",
            Vec::new(),
        );
    };
    let value = value.clamp(0., 100.);
    let (status, key) = if value >= CPU_HEAVY_LOAD {
        (CheckStatus::Fail, "hardware.check.detail.cpuLoadHigh")
    } else if value >= CPU_BUSY_LOAD {
        (CheckStatus::Warn, "hardware.check.detail.cpuLoadHigh")
    } else {
        (CheckStatus::Pass, "hardware.check.detail.cpuLoadNormal")
    };
    let params = vec![("value", percent(value))];
    with_part(make_item("cpu.load", status, key, params), PartId::Cpu(0))
}

fn cpu_frequency(inputs: &CheckInputs) -> CheckItem {
    let (Some(base), Some(current)) = (
        inputs.cpu.base_mhz.filter(|value| *value > 0),
        inputs.cpu.current_mhz.filter(|value| *value > 0),
    ) else {
        return make_item(
            "cpu.frequency",
            CheckStatus::Skipped,
            "hardware.check.detail.notAvailable",
            Vec::new(),
        );
    };
    let ratio = current as f32 / base as f32;
    let load = inputs.cpu.load_percent.unwrap_or(0.);
    let throttled = load >= CPU_BUSY_LOAD && ratio < FREQUENCY_RATIO_WARN;
    let (status, key) = if throttled {
        (CheckStatus::Warn, "hardware.check.detail.frequencyLow")
    } else {
        (CheckStatus::Pass, "hardware.check.detail.frequencyNormal")
    };
    let params = vec![("current", gigahertz(current)), ("base", gigahertz(base))];
    with_part(
        make_item("cpu.frequency", status, key, params),
        PartId::Cpu(0),
    )
}

fn gpu_load(inputs: &CheckInputs) -> CheckItem {
    if inputs.gpus.is_empty() {
        return make_item(
            "gpu.load",
            CheckStatus::Skipped,
            "hardware.check.detail.noGpus",
            Vec::new(),
        );
    }
    type ChosenGpu = (
        usize,
        CheckStatus,
        &'static str,
        Vec<(&'static str, String)>,
    );
    let mut chosen: Option<ChosenGpu> = None;
    for (index, gpu) in inputs.gpus.iter().enumerate() {
        let temperature = gpu.temperature_c.filter(|value| value.is_finite());
        let util = gpu
            .util_percent
            .filter(|value| value.is_finite())
            .map(|value| value.clamp(0., 100.));
        let (status, key, params) = if temperature.is_some_and(|value| value >= GPU_FAULT_TEMP_C) {
            (
                CheckStatus::Fail,
                "hardware.check.detail.tempCritical",
                vec![
                    ("value", temp(temperature.unwrap_or_default())),
                    ("limit", temp(GPU_WARN_TEMP_C)),
                ],
            )
        } else if temperature.is_some_and(|value| value >= GPU_WARN_TEMP_C) {
            (
                CheckStatus::Warn,
                "hardware.check.detail.tempHigh",
                vec![
                    ("value", temp(temperature.unwrap_or_default())),
                    ("limit", temp(GPU_WARN_TEMP_C)),
                ],
            )
        } else if util.is_some_and(|value| value >= GPU_BUSY_UTIL) {
            (
                CheckStatus::Warn,
                "hardware.check.detail.gpuLoadHigh",
                vec![("value", percent(util.unwrap_or_default()))],
            )
        } else if temperature.is_none() && util.is_none() {
            (
                CheckStatus::Skipped,
                "hardware.check.detail.notAvailable",
                Vec::new(),
            )
        } else {
            (
                CheckStatus::Pass,
                "hardware.check.detail.gpuLoadNormal",
                vec![("value", percent(util.unwrap_or(0.)))],
            )
        };
        let better = match &chosen {
            None => true,
            Some((_, current, _, _)) => severity(status) > severity(*current),
        };
        if better {
            chosen = Some((index, status, key, params));
        }
    }
    let Some((index, status, key, params)) = chosen else {
        return make_item(
            "gpu.load",
            CheckStatus::Skipped,
            "hardware.check.detail.noGpus",
            Vec::new(),
        );
    };
    with_part(
        make_item("gpu.load", status, key, params),
        PartId::Gpu(index as u8),
    )
}

fn network_link(inputs: &CheckInputs) -> CheckItem {
    if inputs.nics.is_empty() {
        return make_item(
            "network.link",
            CheckStatus::Skipped,
            "hardware.check.detail.noNics",
            Vec::new(),
        );
    }
    let online: Vec<&NicCheckInput> = inputs
        .nics
        .iter()
        .filter(|nic| nic.link_speed_bps > 0)
        .collect();
    if online.is_empty() {
        return with_part(
            make_item(
                "network.link",
                CheckStatus::Warn,
                "hardware.check.detail.networkOffline",
                Vec::new(),
            ),
            PartId::Nic(0),
        );
    }
    let best = online
        .iter()
        .map(|nic| nic.link_speed_bps)
        .max()
        .unwrap_or(0);
    let params = vec![
        ("count", online.len().to_string()),
        ("speed", format!("{:.1} Gbps", best as f64 / 1e9)),
    ];
    with_part(
        make_item(
            "network.link",
            CheckStatus::Pass,
            "hardware.check.detail.networkOnline",
            params,
        ),
        PartId::Nic(0),
    )
}

fn peripheral(inputs: &CheckInputs, id: &'static str, keyword: &str) -> CheckItem {
    if inputs.devices.is_empty() {
        return make_item(
            id,
            CheckStatus::Skipped,
            "hardware.check.detail.noDevices",
            Vec::new(),
        );
    }
    let matched: Vec<&DeviceCheckInput> = inputs
        .devices
        .iter()
        .filter(|device| device.present && device.class.to_ascii_lowercase().contains(keyword))
        .collect();
    if matched.is_empty() {
        return make_item(
            id,
            CheckStatus::Skipped,
            "hardware.check.detail.peripheralAbsent",
            Vec::new(),
        );
    }
    let problems: Vec<&&DeviceCheckInput> = matched
        .iter()
        .filter(|device| device.problem_code != 0 || device.disabled)
        .collect();
    if problems.is_empty() {
        return make_item(
            id,
            CheckStatus::Pass,
            "hardware.check.detail.devicesOk",
            vec![("count", matched.len().to_string())],
        );
    }
    let params = vec![
        ("count", problems.len().to_string()),
        ("total", matched.len().to_string()),
    ];
    let item = make_item(
        id,
        CheckStatus::Warn,
        "hardware.check.detail.devicesProblem",
        params,
    );
    match problems.first() {
        Some(device) => with_device(item, &device.name),
        None => item,
    }
}

fn startup(inputs: &CheckInputs) -> CheckItem {
    if !inputs.startup.scanned {
        return make_item(
            "optimization.startup",
            CheckStatus::Skipped,
            "hardware.check.detail.notAvailable",
            Vec::new(),
        );
    }
    let entries = inputs.startup.entries.to_string();
    if inputs.startup.entries == 0 {
        return make_item(
            "optimization.startup",
            CheckStatus::Pass,
            "hardware.check.detail.startupOk",
            vec![("count", entries)],
        );
    }
    if inputs.startup.high_impact >= STARTUP_HIGH_IMPACT_WARN {
        let params = vec![
            ("count", entries),
            ("highImpact", inputs.startup.high_impact.to_string()),
        ];
        make_item(
            "optimization.startup",
            CheckStatus::Warn,
            "hardware.check.detail.startupHighImpact",
            params,
        )
    } else {
        make_item(
            "optimization.startup",
            CheckStatus::Pass,
            "hardware.check.detail.startupOk",
            vec![("count", entries)],
        )
    }
}

fn disk_space(inputs: &CheckInputs) -> CheckItem {
    let mut chosen: Option<(usize, &VolumeSpace, f32)> = None;
    for (index, disk) in inputs.disks.iter().enumerate() {
        for volume in &disk.volumes {
            let Some(ratio) = volume.free_ratio() else {
                continue;
            };
            if chosen.is_none_or(|(_, _, current)| ratio < current) {
                chosen = Some((index, volume, ratio));
            }
        }
    }
    let Some((index, volume, ratio)) = chosen else {
        return make_item(
            "optimization.diskSpace",
            CheckStatus::Skipped,
            "hardware.check.detail.noVolumes",
            Vec::new(),
        );
    };
    let (status, key) = if ratio < DISK_FAULT_FREE_RATIO {
        (CheckStatus::Fail, "hardware.check.detail.diskSpaceLow")
    } else if ratio < DISK_WARN_FREE_RATIO {
        (CheckStatus::Warn, "hardware.check.detail.diskSpaceLow")
    } else {
        (CheckStatus::Pass, "hardware.check.detail.diskSpaceOk")
    };
    let params = vec![
        ("volume", volume.letter.clone()),
        ("value", percent(ratio * 100.)),
        ("free", bytes(volume.free_bytes)),
    ];
    with_part(
        make_item("optimization.diskSpace", status, key, params),
        disk_part(index),
    )
}

fn cleanup(inputs: &CheckInputs) -> CheckItem {
    if !inputs.cleanup.scanned {
        return make_item(
            "optimization.cleanup",
            CheckStatus::Skipped,
            "hardware.check.detail.notAvailable",
            Vec::new(),
        );
    }
    let size = bytes(inputs.cleanup.reclaimable_bytes);
    if inputs.cleanup.reclaimable_bytes >= CLEANUP_WARN_BYTES {
        let params = vec![
            ("value", size),
            ("count", inputs.cleanup.categories.to_string()),
        ];
        make_item(
            "optimization.cleanup",
            CheckStatus::Warn,
            "hardware.check.detail.cleanupAvailable",
            params,
        )
    } else {
        make_item(
            "optimization.cleanup",
            CheckStatus::Pass,
            "hardware.check.detail.cleanupMinimal",
            vec![("value", size)],
        )
    }
}

fn apps(inputs: &CheckInputs) -> CheckItem {
    match inputs.installed_apps {
        None => make_item(
            "optimization.apps",
            CheckStatus::Skipped,
            "hardware.check.detail.notAvailable",
            Vec::new(),
        ),
        Some(count) if count > APPS_WARN_COUNT => make_item(
            "optimization.apps",
            CheckStatus::Warn,
            "hardware.check.detail.appsMany",
            vec![("count", count.to_string())],
        ),
        Some(count) => make_item(
            "optimization.apps",
            CheckStatus::Pass,
            "hardware.check.detail.appsOk",
            vec![("count", count.to_string())],
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hardware_check::inputs::{
        CleanupCheckInput, CpuCheckInput, DiskCheckInput, GpuCheckInput, MemoryCheckInput,
        NicCheckInput, SensorCheckInput, ServiceCheckInput, StartupCheckInput, VolumeSpace,
    };
    use crate::hardware_scene::PartStatus;

    fn healthy_inputs() -> CheckInputs {
        CheckInputs {
            cpu: CpuCheckInput {
                name: "Contoso CPU".into(),
                load_percent: Some(25.),
                temperature_c: Some(55.),
                base_mhz: Some(3600),
                current_mhz: Some(4200),
            },
            memory: MemoryCheckInput {
                total_bytes: 32 << 30,
                used_bytes: 8 << 30,
                slots_used: 2,
                slots_total: 4,
            },
            disks: vec![DiskCheckInput {
                model: "Contoso NVMe".into(),
                bus: "nvme".into(),
                active_percent: Some(10.),
                temperature_c: Some(42.),
                temperature_warning_c: Some(80.),
                response_ms: Some(1.5),
                volumes: vec![VolumeSpace {
                    letter: "C:".into(),
                    total_bytes: 1000 << 30,
                    free_bytes: 500 << 30,
                }],
            }],
            gpus: vec![GpuCheckInput {
                name: "Contoso GPU".into(),
                util_percent: Some(10.),
                temperature_c: Some(50.),
                driver_version: "1.2.3".into(),
            }],
            nics: vec![NicCheckInput {
                name: "Contoso NIC".into(),
                link_speed_bps: 1_000_000_000,
            }],
            sensors: SensorCheckInput {
                ready: true,
                package_celsius: Some(55.),
            },
            service: ServiceCheckInput {
                known: true,
                installed: true,
                connected: true,
            },
            devices: vec![
                DeviceCheckInput {
                    name: "Contoso USB Hub".into(),
                    class: "USB".into(),
                    problem_code: 0,
                    disabled: false,
                    present: true,
                },
                DeviceCheckInput {
                    name: "Contoso Display".into(),
                    class: "Display".into(),
                    problem_code: 0,
                    disabled: false,
                    present: true,
                },
            ],
            startup: StartupCheckInput {
                entries: 3,
                high_impact: 0,
                scanned: true,
            },
            cleanup: CleanupCheckInput {
                reclaimable_bytes: 100 << 20,
                categories: 1,
                scanned: true,
            },
            installed_apps: Some(20),
            finished_at_ms: 42,
        }
    }

    fn status_of(report: &CheckReport, id: &str) -> CheckStatus {
        report
            .items
            .iter()
            .find(|item| item.id == id)
            .unwrap_or_else(|| panic!("missing check {id}"))
            .status
    }

    #[test]
    fn a_healthy_machine_passes_every_applicable_check() {
        let report = evaluate(&healthy_inputs());
        assert_eq!(report.items.len(), crate::hardware_check::CHECK_DEFS.len());
        assert_eq!(status_of(&report, "cpu.temperature"), CheckStatus::Pass);
        assert_eq!(status_of(&report, "memory.usage"), CheckStatus::Pass);
        assert_eq!(status_of(&report, "disk.health"), CheckStatus::Pass);
        assert_eq!(status_of(&report, "disk.response"), CheckStatus::Pass);
        assert_eq!(status_of(&report, "sensors.available"), CheckStatus::Pass);
        assert_eq!(status_of(&report, "service.connection"), CheckStatus::Pass);
        assert_eq!(status_of(&report, "devices.problems"), CheckStatus::Pass);
        assert_eq!(status_of(&report, "cpu.load"), CheckStatus::Pass);
        assert_eq!(status_of(&report, "cpu.frequency"), CheckStatus::Pass);
        assert_eq!(status_of(&report, "gpu.load"), CheckStatus::Pass);
        assert_eq!(status_of(&report, "network.link"), CheckStatus::Pass);
        assert_eq!(status_of(&report, "peripherals.usb"), CheckStatus::Pass);
        assert_eq!(status_of(&report, "peripherals.display"), CheckStatus::Pass);
        assert_eq!(
            status_of(&report, "optimization.startup"),
            CheckStatus::Pass
        );
        assert_eq!(
            status_of(&report, "optimization.diskSpace"),
            CheckStatus::Pass
        );
        assert_eq!(
            status_of(&report, "optimization.cleanup"),
            CheckStatus::Pass
        );
        assert_eq!(status_of(&report, "optimization.apps"), CheckStatus::Pass);
        // No audio or Bluetooth device is present, so those checks are skipped.
        assert_eq!(
            status_of(&report, "peripherals.audio"),
            CheckStatus::Skipped
        );
        assert_eq!(
            status_of(&report, "peripherals.bluetooth"),
            CheckStatus::Skipped
        );
        let counts = report.counts();
        assert_eq!(counts.total, report.items.len());
        assert_eq!(counts.fail + counts.warn, 0);
        assert_eq!(report.worst(), CheckStatus::Pass);
        assert!(report.part_overrides().is_empty());
    }

    #[test]
    fn temperature_thresholds_split_pass_warn_and_fail() {
        let mut inputs = healthy_inputs();
        inputs.cpu.temperature_c = Some(CPU_WARN_TEMP_C);
        let report = evaluate(&inputs);
        assert_eq!(status_of(&report, "cpu.temperature"), CheckStatus::Warn);
        assert_eq!(
            report.part_overrides(),
            vec![(PartId::Cpu(0), PartStatus::Warn)]
        );
        inputs.cpu.temperature_c = Some(CPU_FAULT_TEMP_C);
        let report = evaluate(&inputs);
        assert_eq!(status_of(&report, "cpu.temperature"), CheckStatus::Fail);
        assert_eq!(
            report.part_overrides(),
            vec![(PartId::Cpu(0), PartStatus::Fault)]
        );
        assert_eq!(report.worst(), CheckStatus::Fail);
    }

    #[test]
    fn memory_usage_boundaries_warn_and_fail() {
        let mut inputs = healthy_inputs();
        inputs.memory.used_bytes = ((32.0 * MEMORY_WARN_RATIO).ceil() as u64) << 30;
        let report = evaluate(&inputs);
        assert_eq!(status_of(&report, "memory.usage"), CheckStatus::Warn);
        inputs.memory.used_bytes = ((32.0 * MEMORY_FAULT_RATIO).ceil() as u64) << 30;
        let report = evaluate(&inputs);
        assert_eq!(status_of(&report, "memory.usage"), CheckStatus::Fail);
    }

    #[test]
    fn disk_health_and_space_use_each_disks_own_warning_temperature() {
        let mut inputs = healthy_inputs();
        inputs.disks[0].temperature_c = Some(80.);
        inputs.disks[0].temperature_warning_c = Some(80.);
        let report = evaluate(&inputs);
        assert_eq!(status_of(&report, "disk.health"), CheckStatus::Warn);
        assert_eq!(
            report.part_overrides(),
            vec![(PartId::M2(0), PartStatus::Warn)]
        );
        inputs.disks[0].temperature_c = Some(85.);
        let report = evaluate(&inputs);
        assert_eq!(status_of(&report, "disk.health"), CheckStatus::Fail);
        inputs.disks[0].temperature_c = None;
        let report = evaluate(&inputs);
        assert_eq!(status_of(&report, "disk.health"), CheckStatus::Skipped);

        inputs.disks[0].volumes[0].free_bytes = 40 << 30; // 4% of 1000 GiB
        let report = evaluate(&inputs);
        assert_eq!(
            status_of(&report, "optimization.diskSpace"),
            CheckStatus::Fail
        );
        inputs.disks[0].volumes[0].free_bytes = 80 << 30; // 8%
        let report = evaluate(&inputs);
        assert_eq!(
            status_of(&report, "optimization.diskSpace"),
            CheckStatus::Warn
        );
    }

    #[test]
    fn cpu_load_and_throttling_warn_when_high() {
        let mut inputs = healthy_inputs();
        inputs.cpu.load_percent = Some(CPU_BUSY_LOAD);
        let report = evaluate(&inputs);
        assert_eq!(status_of(&report, "cpu.load"), CheckStatus::Warn);
        assert_eq!(status_of(&report, "cpu.frequency"), CheckStatus::Pass);
        inputs.cpu.current_mhz = Some(2000);
        let report = evaluate(&inputs);
        assert_eq!(status_of(&report, "cpu.frequency"), CheckStatus::Warn);
        inputs.cpu.load_percent = Some(CPU_HEAVY_LOAD);
        let report = evaluate(&inputs);
        assert_eq!(status_of(&report, "cpu.load"), CheckStatus::Fail);
    }

    #[test]
    fn gpu_and_network_problems_are_reported() {
        let mut inputs = healthy_inputs();
        inputs.gpus[0].temperature_c = Some(GPU_WARN_TEMP_C);
        let report = evaluate(&inputs);
        assert_eq!(status_of(&report, "gpu.load"), CheckStatus::Warn);
        assert_eq!(
            report.part_overrides(),
            vec![(PartId::Gpu(0), PartStatus::Warn)]
        );
        inputs.gpus[0].temperature_c = Some(GPU_FAULT_TEMP_C);
        let report = evaluate(&inputs);
        assert_eq!(status_of(&report, "gpu.load"), CheckStatus::Fail);
        inputs.nics[0].link_speed_bps = 0;
        let report = evaluate(&inputs);
        assert_eq!(status_of(&report, "network.link"), CheckStatus::Warn);
    }

    #[test]
    fn device_problems_and_peripheral_checks_follow_the_device_tree() {
        let mut inputs = healthy_inputs();
        inputs.devices.push(DeviceCheckInput {
            name: "Contoso USB Serial Adapter".into(),
            class: "USB".into(),
            problem_code: 10,
            disabled: false,
            present: true,
        });
        let report = evaluate(&inputs);
        assert_eq!(status_of(&report, "devices.problems"), CheckStatus::Fail);
        assert_eq!(status_of(&report, "peripherals.usb"), CheckStatus::Warn);
        let device_item = report
            .items
            .iter()
            .find(|item| item.id == "devices.problems")
            .unwrap();
        assert_eq!(
            device_item.related_device.as_deref(),
            Some("Contoso USB Serial Adapter")
        );
        assert_eq!(device_item.params[0], ("count", "1".into()));

        inputs.devices[2].problem_code = 0;
        inputs.devices[2].disabled = true;
        let report = evaluate(&inputs);
        assert_eq!(status_of(&report, "devices.problems"), CheckStatus::Warn);
        assert_eq!(status_of(&report, "peripherals.usb"), CheckStatus::Warn);
    }

    #[test]
    fn missing_sources_are_skipped_instead_of_failing() {
        let report = evaluate(&CheckInputs::default());
        for item in &report.items {
            assert_eq!(
                item.status,
                CheckStatus::Skipped,
                "{} should be skipped without inputs",
                item.id
            );
        }
        assert_eq!(report.worst(), CheckStatus::Skipped);
        assert!(report.part_overrides().is_empty());
    }

    #[test]
    fn optimization_checks_warn_on_actionable_findings() {
        let mut inputs = healthy_inputs();
        inputs.startup.high_impact = 2;
        inputs.cleanup.reclaimable_bytes = CLEANUP_WARN_BYTES;
        inputs.installed_apps = Some(APPS_WARN_COUNT + 1);
        let report = evaluate(&inputs);
        assert_eq!(
            status_of(&report, "optimization.startup"),
            CheckStatus::Warn
        );
        assert_eq!(
            status_of(&report, "optimization.cleanup"),
            CheckStatus::Warn
        );
        assert_eq!(status_of(&report, "optimization.apps"), CheckStatus::Warn);
        inputs.startup.scanned = false;
        inputs.cleanup.scanned = false;
        inputs.installed_apps = None;
        let report = evaluate(&inputs);
        assert_eq!(
            status_of(&report, "optimization.startup"),
            CheckStatus::Skipped
        );
        assert_eq!(
            status_of(&report, "optimization.cleanup"),
            CheckStatus::Skipped
        );
        assert_eq!(
            status_of(&report, "optimization.apps"),
            CheckStatus::Skipped
        );
    }

    #[test]
    fn group_filter_keeps_only_the_enabled_groups() {
        let inputs = healthy_inputs();
        let report = run(&inputs, &[CheckGroup::Optimization]);
        assert!(!report.items.is_empty());
        assert!(
            report
                .items
                .iter()
                .all(|item| item.group == CheckGroup::Optimization)
        );
        let all = run(&inputs, &[]);
        assert_eq!(all.items.len(), evaluate(&inputs).items.len());
    }

    #[test]
    fn reports_do_not_leak_device_names_or_account_paths() {
        let mut inputs = healthy_inputs();
        inputs.devices.push(DeviceCheckInput {
            name: r"C:\Users\PrivateAccount\SecretDevice".into(),
            class: "USB".into(),
            problem_code: 28,
            disabled: false,
            present: true,
        });
        let report = evaluate(&inputs);
        let json = report.to_json().to_string();
        assert!(!json.contains("PrivateAccount"), "{json}");
        assert!(!json.contains("SecretDevice"), "{json}");
        let text = report.to_text();
        assert!(!text.contains("PrivateAccount"), "{text}");
        assert!(!text.contains("SecretDevice"), "{text}");
        assert!(json.contains("\"cpu.temperature\""));
        assert_eq!(report.finished_at_ms, 42);
    }
}
