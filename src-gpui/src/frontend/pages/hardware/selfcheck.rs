//! The self-check panel: group toggles, run/re-run, the summary counts and
//! the per-item list with expandable details. Runs the pure rules over the
//! current snapshot and writes the resulting part overrides back to the 3D
//! scene.
use super::*;
use argus_core::tr;
use argus_view_logic::hardware_check::{
    CheckGroup, CheckInputs, CheckReport, CheckStatus, CleanupCheckInput, CpuCheckInput,
    DeviceCheckInput, DiskCheckInput, GpuCheckInput, MemoryCheckInput, NicCheckInput,
    SensorCheckInput, ServiceCheckInput, StartupCheckInput, StartupEntryFacts, VolumeSpace,
};
use argus_view_logic::hardware_scene::{PartId, PartStatus};

/// The self-check panel's state: whether it is open, which groups are
/// enabled, the last report, and which item's detail is expanded.
pub(super) struct SelfCheckState {
    pub open: bool,
    pub enabled: [bool; 4],
    pub report: Option<CheckReport>,
    pub expanded: Option<&'static str>,
}

impl Default for SelfCheckState {
    fn default() -> SelfCheckState {
        SelfCheckState {
            open: false,
            enabled: [true; 4],
            report: None,
            expanded: None,
        }
    }
}

impl SelfCheckState {
    /// Runs the enabled groups over `inputs`, stores the report and returns
    /// the part statuses the scene should apply.
    pub(super) fn run(&mut self, inputs: &CheckInputs) -> Vec<(PartId, PartStatus)> {
        let groups: Vec<CheckGroup> = CheckGroup::ALL
            .into_iter()
            .zip(self.enabled)
            .filter_map(|(group, enabled)| enabled.then_some(group))
            .collect();
        if groups.is_empty() {
            self.report = Some(CheckReport::default());
            self.expanded = None;
            return Vec::new();
        }
        let report = argus_view_logic::hardware_check::run(inputs, &groups);
        let overrides = report.part_overrides();
        self.report = Some(report);
        self.expanded = None;
        overrides
    }
}

/// The check inputs from the live snapshot, the service state and the
/// cleanup and installed-app data the interface holds.
pub(super) fn inputs_from_desktop(desktop: &Desktop) -> CheckInputs {
    let mut inputs = CheckInputs {
        finished_at_ms: std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|elapsed| elapsed.as_millis() as i64)
            .unwrap_or(0),
        ..CheckInputs::default()
    };
    fill_service(desktop, &mut inputs);
    fill_devices(desktop, &mut inputs);
    fill_startup(desktop, &mut inputs);
    fill_cleanup(desktop, &mut inputs);
    fill_apps(desktop, &mut inputs);
    let Some(snapshot) = desktop.snapshot.as_deref() else {
        return inputs;
    };
    let hardware = &snapshot.hardware;
    inputs.cpu = CpuCheckInput {
        name: hardware.cpu.name.clone(),
        load_percent: Some(snapshot.system.cpu),
        temperature_c: hardware
            .cpu_sensors
            .as_ref()
            .and_then(|sensors| sensors.package_celsius)
            .filter(|value| value.is_finite()),
        base_mhz: (hardware.cpu.base_mhz > 0).then_some(hardware.cpu.base_mhz),
        current_mhz: hardware.cpu_mhz.filter(|mhz| *mhz > 0),
    };
    inputs.memory = MemoryCheckInput {
        total_bytes: snapshot.system.mem_total,
        used_bytes: snapshot.system.mem_used,
        slots_used: hardware.memory.slots_used,
        slots_total: hardware.memory.slots_total,
    };
    let volumes = desktop.held.volumes.get();
    inputs.disks = hardware
        .disks
        .iter()
        .map(|disk| DiskCheckInput {
            model: disk.info.model.clone(),
            bus: disk.info.bus.to_owned(),
            active_percent: disk.active,
            temperature_c: disk.temperature,
            temperature_warning_c: disk.temperature_warning,
            response_ms: disk.response_ms,
            volumes: disk
                .info
                .volumes
                .iter()
                .filter_map(|letter| {
                    volumes
                        .and_then(|list| list.iter().find(|volume| &volume.letter == letter))
                        .map(|volume| VolumeSpace {
                            letter: volume.letter.clone(),
                            total_bytes: volume.total_bytes,
                            free_bytes: volume.free_bytes,
                        })
                })
                .collect(),
        })
        .collect();
    inputs.gpus = hardware
        .gpus
        .iter()
        .map(|gpu| GpuCheckInput {
            name: gpu.info.name.clone(),
            util_percent: Some(gpu.util),
            temperature_c: gpu.temperature,
            driver_version: gpu.info.driver_version.clone().unwrap_or_default(),
        })
        .collect();
    inputs.nics = hardware
        .nics
        .iter()
        .filter(|nic| nic.info.kind != "virtual")
        .map(|nic| NicCheckInput {
            name: nic.info.name.clone(),
            link_speed_bps: nic.info.link_speed,
        })
        .collect();
    inputs.sensors = SensorCheckInput {
        ready: hardware
            .cpu_sensors
            .as_ref()
            .is_some_and(|sensors| sensors.state == argus_core::hardware::SensorState::Ready),
        package_celsius: hardware
            .cpu_sensors
            .as_ref()
            .and_then(|sensors| sensors.package_celsius),
    };
    inputs
}

fn fill_service(desktop: &Desktop, inputs: &mut CheckInputs) {
    inputs.service = ServiceCheckInput {
        known: desktop.held.privilege.came(),
        installed: desktop
            .held
            .privilege
            .get()
            .is_some_and(|status| status.state != argus_service::ServiceState::NotInstalled),
        connected: desktop
            .held
            .privilege
            .get()
            .is_some_and(crate::frontend::widgets::service_connected),
    };
}

fn fill_apps(desktop: &Desktop, inputs: &mut CheckInputs) {
    inputs.installed_apps = desktop.held.installed_apps.get().map(|apps| apps.len());
}

fn fill_cleanup(desktop: &Desktop, inputs: &mut CheckInputs) {
    let Some(categories) = desktop.held.cleanup_scan.get() else {
        inputs.cleanup = CleanupCheckInput::default();
        return;
    };
    inputs.cleanup = CleanupCheckInput {
        reclaimable_bytes: categories.iter().map(|category| category.bytes).sum(),
        categories: categories
            .iter()
            .filter(|category| category.bytes > 0)
            .count(),
        scanned: true,
    };
}

fn fill_devices(desktop: &Desktop, inputs: &mut CheckInputs) {
    let Some(tree) = desktop.held.devices.get() else {
        return;
    };
    inputs.devices = tree
        .devices
        .iter()
        .map(|node| DeviceCheckInput {
            name: node.name.clone(),
            class: node.class_key.clone(),
            problem_code: node.problem_code,
            disabled: node.status == argus_core::devices::DeviceState::Disabled,
            present: node.present,
        })
        .collect();
}

fn fill_startup(desktop: &Desktop, inputs: &mut CheckInputs) {
    let Some(items) = desktop.net_lists.startup.as_ref() else {
        return;
    };
    let facts: Vec<StartupEntryFacts> = items
        .iter()
        .map(|item| StartupEntryFacts {
            enabled: item.enabled,
            exists: item.exists,
            has_publisher: item
                .publisher
                .as_deref()
                .is_some_and(|name| !name.trim().is_empty()),
        })
        .collect();
    inputs.startup = StartupCheckInput::from_entries(&facts);
}

fn check_tint(status: CheckStatus, palette: &Palette) -> Hsla {
    match status {
        CheckStatus::Pass => palette.network,
        CheckStatus::Warn => palette.io,
        CheckStatus::Fail => palette.danger,
        CheckStatus::Pending | CheckStatus::Running | CheckStatus::Skipped => palette.faint,
    }
}

fn check_glyph(status: CheckStatus) -> &'static str {
    match status {
        CheckStatus::Pass => "CheckIcon",
        CheckStatus::Warn => "WarningIcon",
        CheckStatus::Fail => "CloseIcon",
        CheckStatus::Pending | CheckStatus::Running | CheckStatus::Skipped => "MinusIcon",
    }
}

impl Desktop {
    /// The self-check section's body: the idle line with its start button,
    /// or the open panel with group toggles, actions, summary and items.
    pub(super) fn hardware_selfcheck_body(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let anchors = self.nav.anchors.clone();
        let is_test = self.options.test;
        if !self.hardware.selfcheck.open {
            return div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.))
                .child(
                    div()
                        .text_size(theme::font(11.))
                        .text_color(p.faint)
                        .child(label("hardware.selfcheck.idle")),
                )
                .child(
                    self.btn_small(
                        "hardware-selfcheck-open",
                        label("hardware.selfcheck.start"),
                        Some("ShieldCheckIcon"),
                        Tone::Accent,
                    )
                    .when(is_test, |button| {
                        button.child(crate::frontend::layout::anchor_probe(
                            "hardware-selfcheck-open",
                            anchors.clone(),
                        ))
                    })
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.hardware.selfcheck.open = true;
                        cx.notify();
                    })),
                )
                .into_any_element();
        }
        let enabled_flags = self.hardware.selfcheck.enabled;
        let report = self.hardware.selfcheck.report.clone();
        let expanded = self.hardware.selfcheck.expanded;
        let mut controls = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(px(6.));
        for (index, group) in CheckGroup::ALL.into_iter().enumerate() {
            let anchor_key =
                SharedString::from(format!("hardware-selfcheck-group-{}", group.key()));
            controls = controls.child(
                self.btn_small(
                    SharedString::from(format!("hardware-selfcheck-group-{}", group.key())),
                    label(group.title_key()),
                    None,
                    if enabled_flags[index] {
                        Tone::Accent
                    } else {
                        Tone::Ghost
                    },
                )
                .when(is_test, |button| {
                    button.child(crate::frontend::layout::anchor_probe(
                        anchor_key.clone(),
                        anchors.clone(),
                    ))
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.hardware.selfcheck.enabled[index] =
                        !this.hardware.selfcheck.enabled[index];
                    cx.notify();
                })),
            );
        }
        let run_text = if report.is_some() {
            label("hardware.selfcheck.rerun")
        } else {
            label("hardware.selfcheck.start")
        };
        controls = controls
            .child(
                self.btn_small(
                    "hardware-selfcheck-run",
                    run_text,
                    Some("ShieldCheckIcon"),
                    Tone::Accent,
                )
                .when(is_test, |button| {
                    button.child(crate::frontend::layout::anchor_probe(
                        "hardware-selfcheck-run",
                        anchors.clone(),
                    ))
                })
                .on_click(cx.listener(|this, _, _, cx| {
                    let inputs = inputs_from_desktop(this);
                    let overrides = this.hardware.selfcheck.run(&inputs);
                    this.hardware.status_overrides = overrides;
                    cx.notify();
                })),
            )
            .when(report.is_some(), |row| {
                row.child(
                    self.btn_small(
                        "hardware-selfcheck-copy",
                        label("hardware.selfcheck.copy"),
                        Some("CopyIcon"),
                        Tone::Plain,
                    )
                    .when(is_test, |button| {
                        button.child(crate::frontend::layout::anchor_probe(
                            "hardware-selfcheck-copy",
                            anchors.clone(),
                        ))
                    })
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(report) = this.hardware.selfcheck.report.clone() {
                            this.copy_text(
                                report.to_text(),
                                label("hardware.selfcheck.reportName"),
                                cx,
                            );
                        }
                    })),
                )
            })
            .when(report.is_some(), |row| {
                row.child(
                    self.btn_small(
                        "hardware-selfcheck-locate",
                        label("hardware.selfcheck.locate"),
                        Some("SearchIcon"),
                        Tone::Plain,
                    )
                    .when(is_test, |button| {
                        button.child(crate::frontend::layout::anchor_probe(
                            "hardware-selfcheck-locate",
                            anchors.clone(),
                        ))
                    })
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.locate_problem_device(window, cx);
                        cx.notify();
                    })),
                )
            })
            .when(report.is_some(), |row| {
                row.child(
                    self.btn_small(
                        "hardware-selfcheck-manage-startup",
                        label("hardware.selfcheck.manageStartup"),
                        Some("ListIcon"),
                        Tone::Plain,
                    )
                    .when(is_test, |button| {
                        button.child(crate::frontend::layout::anchor_probe(
                            "hardware-selfcheck-manage-startup",
                            anchors.clone(),
                        ))
                    })
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.act(FrontendAction::Page(Page::Startup), window, cx);
                    })),
                )
            })
            .child(
                self.btn_small(
                    "hardware-selfcheck-close",
                    label("hardware.selfcheck.close"),
                    None,
                    Tone::Plain,
                )
                .when(is_test, |button| {
                    button.child(crate::frontend::layout::anchor_probe(
                        "hardware-selfcheck-close",
                        anchors.clone(),
                    ))
                })
                .on_click(cx.listener(|this, _, _, cx| {
                    this.hardware.selfcheck.open = false;
                    cx.notify();
                })),
            );

        let summary = report.as_ref().map(|report| {
            let counts = report.counts();
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(8.))
                .child(
                    div()
                        .text_size(theme::font(11.))
                        .text_color(p.muted)
                        .child(tr!(
                            "hardware.selfcheck.counts",
                            pass = counts.pass,
                            warn = counts.warn,
                            fail = counts.fail,
                            skipped = counts.skipped
                        )),
                )
        });

        let mut cleanup_panel = Some(self.cleanup_body(cx));
        let mut apps_panel = Some(self.apps_body(window, cx));
        let items = report.map(|report| {
            let mut rows: Vec<AnyElement> = Vec::new();
            for group in CheckGroup::ALL {
                let group_items: Vec<_> = report
                    .items
                    .iter()
                    .filter(|item| item.group == group)
                    .collect();
                if group_items.is_empty() {
                    continue;
                }
                rows.push(
                    div()
                        .mt(px(5.))
                        .text_size(theme::font(10.5))
                        .font_weight(theme::LABEL_WEIGHT)
                        .text_color(p.faint)
                        .child(label(group.title_key()))
                        .into_any_element(),
                );
                for item in group_items {
                    let id = item.id;
                    let status = item.status;
                    let tint = check_tint(status, &p);
                    let glyph = check_glyph(status);
                    let is_expanded = expanded == Some(id);
                    let detail = item.detail();
                    let cleanup = if is_expanded && id == "optimization.cleanup" {
                        cleanup_panel.take()
                    } else {
                        None
                    };
                    let apps = if is_expanded && id == "optimization.apps" {
                        apps_panel.take()
                    } else {
                        None
                    };
                    let header = div()
                        .id(SharedString::from(format!("hardware-check-{id}")))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.))
                        .px(px(6.))
                        .py(px(4.))
                        .rounded(px(4.))
                        .hover(|style| style.bg(p.hover))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                this.hardware.selfcheck.expanded =
                                    if this.hardware.selfcheck.expanded == Some(id) {
                                        None
                                    } else {
                                        Some(id)
                                    };
                                cx.notify();
                            }),
                        )
                        .child(icon(glyph, tint).size(px(12.)).flex_shrink_0())
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(theme::font(11.))
                                .text_color(p.ink)
                                .child(item.title()),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_size(theme::font(10.5))
                                .text_color(tint)
                                .child(label(status.key())),
                        )
                        .when(is_test, |header| {
                            header.child(crate::frontend::layout::anchor_probe(
                                SharedString::from(format!("hardware-check-{id}")),
                                anchors.clone(),
                            ))
                        });
                    rows.push(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(header)
                            .when(is_expanded, |row| {
                                row.child(
                                    div()
                                        .px(px(24.))
                                        .pb(px(3.))
                                        .text_size(theme::font(10.5))
                                        .text_color(p.muted)
                                        .child(detail),
                                )
                            })
                            .when_some(cleanup, |row, panel| row.child(panel))
                            .when_some(apps, |row, panel| row.child(panel))
                            .into_any_element(),
                    );
                }
            }
            rows
        });

        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(controls)
            .when_some(summary, |panel, summary| panel.child(summary))
            .when_some(items, |panel, rows| {
                panel.child(div().flex().flex_col().gap(px(1.)).children(rows))
            })
            .into_any_element()
    }
}
