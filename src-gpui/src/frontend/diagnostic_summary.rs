//! Issue-report text assembled on demand from already available UI data.
//! Keep the field allowlist explicit: settings and snapshots contain private data.
use super::held::Held;
use super::{Desktop, theme, theme::label, widgets};
use argus_app::config::BuildKind;
use argus_core::hardware::{SensorState, SupportGap};
use argus_view_logic::report_text::one_line as clean;
use gpui_kit::{App, Window};

struct ViewState {
    display: Option<(f32, f32)>,
    viewport: (f32, f32),
    scale: f32,
    ui_scale: u32,
    font_size: u32,
    /// The interface and monospaced families in use (`appearance::described_family`).
    fonts: [String; 2],
    interval: u64,
    paused: bool,
    gaps: Vec<SupportGap>,
}

impl Desktop {
    pub(in crate::frontend) fn diagnostic_summary(&self, window: &Window, cx: &App) -> String {
        let size = window.viewport_size();
        let view = ViewState {
            display: window.display(cx).map(|display| {
                let size = display.bounds().size;
                (size.width.into(), size.height.into())
            }),
            viewport: (size.width.into(), size.height.into()),
            scale: window.scale_factor(),
            ui_scale: self.nav.ui_scale,
            font_size: self.nav.font_size,
            fonts: argus_view_logic::fonts::FontRole::ALL.map(super::appearance::described_family),
            interval: self.interval,
            paused: self.paused,
            gaps: self.support_gaps(super::hardware_support::SupportScope::All),
        };
        summary(&self.held, self.snapshot.as_deref(), &view)
    }
}

fn unknown() -> String {
    label("settings.about.diagnostics.unknown")
}

fn string_opt(value: Option<&str>) -> String {
    value
        .map(clean)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(unknown)
}

fn switch(on: bool) -> String {
    label(if on {
        "common.enabled"
    } else {
        "common.disabled"
    })
}

fn dimension(size: (f32, f32), scale: f32) -> String {
    let (width, height) = (size.0 * scale, size.1 * scale);
    if width.is_finite() && height.is_finite() && width > 0. && height > 0. {
        format!("{width:.0} × {height:.0} px")
    } else {
        unknown()
    }
}

fn milliseconds(ms: u64) -> String {
    if ms > 0 {
        format!("{ms} ms")
    } else {
        unknown()
    }
}

fn summary(held: &Held, snapshot: Option<&argus_core::Snapshot>, view: &ViewState) -> String {
    let info = &held.info;
    let settings = &held.settings;
    let hardware = snapshot.map(|s| &s.hardware);
    let mut lines = Vec::new();
    let mut row = |key: &str, value: String| {
        lines.push(argus_core::tr!(
            "settings.about.diagnostics.row",
            name = label(key),
            value = clean(&value)
        ));
    };
    // The version shown, or the release's when that is blank.
    let build = if info.build.trim().is_empty() {
        string_opt(Some(&info.version))
    } else {
        clean(&info.build)
    };
    row("settings.about.diagnostics.version", build);
    row(
        "settings.about.diagnostics.windows",
        string_opt(info.windows.as_deref()),
    );
    row(
        "settings.about.diagnostics.build",
        label(info.build_kind.label_key()),
    );
    row(
        "settings.about.diagnostics.installation",
        label(match info.build_kind {
            BuildKind::Development => "settings.about.diagnostics.source",
            BuildKind::Test | BuildKind::Stable if info.portable => {
                "settings.about.diagnostics.portable"
            }
            BuildKind::Test | BuildKind::Stable => "settings.about.diagnostics.installed",
        }),
    );
    row(
        "settings.about.diagnostics.permission",
        label(if info.elevated {
            "settings.about.diagnostics.administrator"
        } else {
            "settings.about.diagnostics.standard"
        }),
    );
    row(
        "common.privilegedService",
        widgets::service_state(held.privilege.get()),
    );
    row(
        "settings.taskManager.title",
        match held.taskmgr.get() {
            Some(status) => label(&format!("settings.taskManager.state.{}", status.state)),
            None => unknown(),
        },
    );
    if info.kernel_sensors_supported {
        row("settings.sensors.title", switch(settings.kernel_sensors));
        row(
            "settings.about.diagnostics.sensorReadings",
            match hardware
                .and_then(|h| h.cpu_sensors.as_ref())
                .map(|s| s.state.as_str())
            {
                Some(
                    state @ ("pending" | "serviceUnavailable" | "driverUnavailable"
                    | "moduleRejected" | "unsupported" | "noData" | "ready"),
                ) => label(&format!("performance.cpu.sensorState.{state}")),
                _ => unknown(),
            },
        );
        let codes: Vec<_> = view.gaps.iter().map(SupportGap::code).collect();
        row(
            "settings.hardwareSupport.title",
            if !codes.is_empty() {
                codes.join(" / ")
            } else if hardware
                .and_then(|h| h.cpu_sensors.as_ref())
                .is_some_and(|s| s.state == SensorState::Ready)
            {
                label("settings.hardwareSupport.none")
            } else {
                // Only sensors that read can tell.
                unknown()
            },
        );
    }
    let timestamp = snapshot
        .map(|s| s.timestamp)
        .filter(|&t| t > 0)
        .and_then(|ms| {
            time::OffsetDateTime::from_unix_timestamp_nanos(i128::from(ms) * 1_000_000).ok()
        })
        .map(|t| t.to_string())
        .unwrap_or_else(unknown);
    row("settings.about.diagnostics.sampleTime", timestamp);
    row(
        "common.resource.cpu",
        string_opt(hardware.map(|h| h.cpu.name.as_str())),
    );
    row(
        "settings.about.diagnostics.cpuCores",
        match hardware.map(|h| (h.cpu.cores, h.cpu.logical)) {
            Some((cores, logical)) if cores > 0 && logical > 0 => {
                format!("{cores} / {logical}")
            }
            _ => unknown(),
        },
    );
    row(
        "performance.cpu.identity",
        match hardware.map(|h| &h.cpu) {
            Some(cpu) if cpu.family > 0 => {
                format!("0x{:X} / 0x{:X} / {}", cpu.family, cpu.model, cpu.stepping)
            }
            _ => unknown(),
        },
    );
    // The model and the firmware's version only: no serial number or UUID.
    let board: Vec<_> = [
        &info.board.manufacturer,
        &info.board.product,
        &info.board.bios,
    ]
    .into_iter()
    .filter_map(|value| value.as_deref().map(clean))
    .filter(|value| !value.is_empty())
    .collect();
    row(
        "settings.about.diagnostics.board",
        if board.is_empty() {
            unknown()
        } else {
            board.join(" / ")
        },
    );
    let memory = hardware
        .map(|h| h.memory.installed)
        .filter(|&n| n > 0)
        .or_else(|| snapshot.map(|s| s.system.mem_total).filter(|&n| n > 0));
    row(
        "common.resource.memory",
        memory
            .map(|n| theme::bytes(n as f64, false))
            .unwrap_or_else(unknown),
    );
    let gpus = hardware.map_or(&[][..], |h| &h.gpus);
    if gpus.is_empty() {
        row("common.resource.gpu", unknown());
    }
    for gpu in gpus.iter().take(32) {
        row("common.resource.gpu", string_opt(Some(&gpu.info.name)));
        row(
            "performance.gpu.driverVersion",
            string_opt(gpu.info.driver_version.as_deref()),
        );
    }
    for npu in hardware.map_or(&[][..], |h| &h.npus).iter().take(32) {
        row("common.resource.npu", string_opt(Some(&npu.name)));
    }
    for disk in hardware.map_or(&[][..], |h| &h.disks).iter().take(32) {
        // Disk model, bus and storage driver are useful for compatibility
        // reports: the driver decides what the disk is asked. Omit serials,
        // volume labels, drive letters and device paths.
        let driver = disk.info.driver.as_deref();
        row(
            "common.resource.disk",
            format!(
                "{} ({}{})",
                string_opt(Some(&disk.info.model)),
                string_opt(Some(disk.info.bus)),
                driver.map_or_else(String::new, |driver| format!(", {driver}"))
            ),
        );
    }
    // Window scale includes Argus's content zoom; monitor bounds do not.
    let system_scale = view.scale / (view.ui_scale as f32 / 100.);
    row(
        "settings.about.diagnostics.display",
        view.display
            .map(|size| dimension(size, system_scale))
            .unwrap_or_else(unknown),
    );
    row(
        "settings.about.diagnostics.window",
        dimension(view.viewport, view.scale),
    );
    row(
        "settings.about.diagnostics.systemScale",
        if system_scale.is_finite() && system_scale > 0. {
            format!("{:.0}%", system_scale * 100.)
        } else {
            unknown()
        },
    );
    row(
        "settings.appearance.scaleTitle",
        format!("{}%", view.ui_scale),
    );
    row(
        "settings.about.diagnostics.fontSize",
        format!("{} px", view.font_size),
    );
    // The families in use, which reports about text need.
    row("settings.appearance.familyTitle", view.fonts[0].clone());
    row("settings.appearance.monoTitle", view.fonts[1].clone());
    row(
        "settings.about.diagnostics.language",
        argus_core::i18n::locale().tag().into(),
    );
    row(
        "settings.about.diagnostics.refresh",
        format!("{} ms", view.interval),
    );
    row(
        "settings.data.minimized.title",
        milliseconds(settings.minimized_interval),
    );
    row(
        "settings.data.tray.title",
        milliseconds(settings.tray_interval),
    );
    row("settings.about.diagnostics.paused", switch(view.paused));
    format!(
        "{}\n\n```text\n{}\n```",
        label("settings.about.diagnostics.title"),
        lines.join("\n")
    )
}

#[cfg(test)]
mod tests {
    use super::{ViewState, clean, dimension, summary, switch, unknown};
    use crate::frontend::held::{Heard, Held};
    use crate::settings::SettingsView;
    use argus_app::commands::AppInfo;
    use argus_app::config::BuildKind;
    use argus_service::taskmgr::{TaskmgrDetail, TaskmgrState};
    use serde_json::json;

    /// What is held when a test build starts: fresh settings, and no answer
    /// yet of the privileged service or the task manager replacement.
    fn held() -> Held {
        Held::new(
            SettingsView::default(),
            AppInfo {
                version: "0.5.0".into(),
                build: "0.5.0+800.g123abcd".into(),
                build_kind: BuildKind::Test,
                windows: Some("Windows 11 24H2 (26100.4061)".into()),
                elevated: false,
                updated: false,
                task_manager: false,
                portable: false,
                kernel_sensors_supported: true,
                board: argus_core::hardware::BoardIdentity {
                    manufacturer: Some("Contoso".into()),
                    product: Some("Example Board".into()),
                    bios: Some("1.23".into()),
                },
            },
        )
    }

    fn view() -> ViewState {
        ViewState {
            display: Some((1920., 1080.)),
            viewport: (800., 600.),
            scale: 1.875,
            ui_scale: 150,
            font_size: 13,
            fonts: ["Segoe UI Variable Text".into(), "Cascadia Mono".into()],
            interval: 500,
            paused: false,
            gaps: Vec::new(),
        }
    }

    #[test]
    fn report_uses_current_values_and_omits_private_snapshot_and_settings_fields() {
        crate::catalog::register();
        let mut held = held();
        let settings = &mut held.settings.settings;
        settings.minimized_interval = 10000;
        settings.tray_interval = 5000;
        settings.update_proxy = "private-proxy".into();
        settings.rules = vec![argus_core::rules::ProcessRule {
            id: "private-rule".into(),
            name: "private-rule.exe".into(),
            enabled: true,
            ..Default::default()
        }];
        let mut replacement = argus_service::taskmgr::Status::default();
        replacement.state = TaskmgrState::Conflict;
        replacement.detail = TaskmgrDetail::Text {
            message: "private-error".into(),
        };
        replacement.recovery_path = "private-path".into();
        held.taskmgr = Heard::Told(replacement);
        let snapshot: argus_core::Snapshot = serde_json::from_value(json!({
            "hardware": {
                "cpu": {"name": "Example CPU", "cores": 14, "logical": 20, "family": 25, "model": 116, "stepping": 1},
                "cpuSensors": {"state": "ready", "smuState": "unsupportedTable", "smuTableVersion": 4980743},
                "gpus": [{"info": {"name": "Example GPU", "driverVersion": "610.88", "id": "private-id"}}],
                "disks": [{"info": {"model": "Example SSD", "bus": "nvme", "driver": "secnvme", "serial": "private-serial", "volumes": ["private-volume"]}}],
                "nics": [{"name": "private-network"}]
            },
            "processes": [{"name": "private-process", "commandLine": "private-command"}],
            "sessions": [{"name": "private-account"}]
        }))
        .unwrap();
        let seen = ViewState {
            gaps: argus_core::hardware::support_gaps(&snapshot.hardware),
            ..view()
        };
        let first = summary(&held, Some(&snapshot), &seen);
        for expected in [
            "0.5.0+800.g123abcd",
            "26100.4061",
            "Example CPU",
            "Example GPU",
            "610.88",
            "Example SSD (nvme, secnvme)",
            "Contoso / Example Board / 1.23",
            "0x19 / 0x74 / 1",
            "amd-smu:004C0007",
            "14 / 20",
            "2400 × 1350 px",
            "1500 × 1125 px",
            "125%",
            "150%",
            "10000 ms",
        ] {
            assert!(first.contains(expected), "{expected}");
        }
        assert!(!first.contains("private-"));
        let mut updated = snapshot.clone();
        std::sync::Arc::make_mut(&mut updated.hardware.cpu).name = "Changed CPU".into();
        let second = summary(&held, Some(&updated), &view());
        assert!(second.contains("Changed CPU"));
        assert!(!second.contains("Example CPU"));
        held.info.kernel_sensors_supported = true;
        let x64_report = summary(&held, Some(&updated), &view());
        held.info.kernel_sensors_supported = false;
        let arm_report = summary(&held, Some(&updated), &view());
        assert_eq!(arm_report.lines().count() + 3, x64_report.lines().count());
    }

    #[test]
    fn missing_states_stay_unknown_instead_of_becoming_disabled_or_zero() {
        crate::catalog::register();
        assert_ne!(switch(false), unknown());
        assert_eq!(dimension((0., 100.), 1.), unknown());
        let mut held = held();
        let report = summary(&held, None, &view());
        assert!(report.contains(&unknown()));
        assert!(!report.contains("0 / 0"));
        assert!(!report.contains("0 B"));
        assert!(!report.contains("1970-"));
        // A status that could not be read says as little as one not asked
        // for yet, and neither reads as the state a status starts from.
        held.privilege = Heard::Nothing;
        assert_eq!(summary(&held, None, &view()), report);
        held.privilege = Heard::Told(argus_service::ServiceStatus::default());
        assert_ne!(summary(&held, None, &view()), report);
        held.privilege = Heard::NotYet;
        held.taskmgr = Heard::Told(argus_service::taskmgr::Status::default());
        assert_ne!(summary(&held, None, &view()), report);
    }

    #[test]
    fn metadata_cannot_inject_report_lines_or_markdown_fences() {
        crate::catalog::register();
        assert_eq!(clean("  CPU\n\r\t```\u{202e}X  "), "CPU   ''' X");
        assert_eq!(clean(&"x".repeat(512)).len(), 256);
        let mut snapshot = argus_core::Snapshot::default();
        std::sync::Arc::make_mut(&mut snapshot.hardware.cpu).name = "CPU\n```\nInjected".into();
        let report = summary(&held(), Some(&snapshot), &view());
        assert_eq!(report.matches("```").count(), 2);
        assert!(!report.contains("\nInjected"));
    }
}
