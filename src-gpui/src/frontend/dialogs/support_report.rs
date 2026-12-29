//! The hardware support report (`ModalKind::HardwareSupport`): what is
//! missing, everything the report says, and the ways to pass it on. Argus
//! sends nothing itself.
use super::super::*;
use super::Modal;
use crate::app_command::{AppCommand, RequestMeta};
use crate::frontend::hardware_support::{SupportScope, gap_text};
use crate::frontend::layout::anchor_probe;
use argus_core::hardware::{SensorState, SmuSampleState, SupportGap};
use argus_view_logic::hardware_report::feedback::Reading;
use gpui_kit::component::dialog::Dialog;
use widgets::{ButtonExt, Tone};

/// The preview's height: some lines to check, with the buttons still in view.
const PREVIEW_HEIGHT: f32 = 280.;

/// The line under the preview once a sample ended as `state`.
fn sample_text(samples: &argus_view_logic::hardware_report::Samples) -> Option<&'static str> {
    let state = samples.last()?;
    let groups = samples.taken().len();
    if samples.bus_busy() {
        return Some("settings.hardwareSupport.busBusy");
    }
    match samples.failure() {
        Some(SensorState::DriverUnavailable) => return Some("settings.sensors.driverUnavailable"),
        Some(SensorState::ModuleRejected) => return Some("settings.sensors.moduleRejected"),
        Some(SensorState::ServiceUnavailable) => {
            return Some("performance.cpu.sensorState.serviceUnavailable");
        }
        _ => {}
    }
    Some(match state {
        SmuSampleState::Sampled if groups >= 2 => return None,
        SmuSampleState::Sampled => "settings.hardwareSupport.load",
        SmuSampleState::Busy => "settings.hardwareSupport.sampleBusy",
        SmuSampleState::SizeUnknown => "settings.hardwareSupport.sizeUnknown",
        SmuSampleState::Unavailable if groups > 0 => "settings.hardwareSupport.retryFailed",
        SmuSampleState::Unavailable => "settings.hardwareSupport.readFailed",
        SmuSampleState::ServiceUnavailable => "performance.cpu.sensorState.serviceUnavailable",
        SmuSampleState::ServiceOutdated => "settings.hardwareSupport.updateService",
        SmuSampleState::NotNeeded => "settings.hardwareSupport.sampleMissing",
    })
}

/// The number the Performance page gives the core of a per-core metric. The
/// metric itself counts from zero, as the report does.
fn core_number(metric: &str) -> Option<u32> {
    let (core, _) = metric.strip_prefix("core")?.split_once('.')?;
    core.parse::<u32>().ok()?.checked_add(1)
}

fn reading_name(r: &Reading) -> String {
    let mut name = label(&r.label_key);
    if let Some(disk) = r.disk_index {
        name = format!("{} · {name}", tr!("performance.disk.title", index = disk));
    } else if let Some(index) = r.metric.strip_prefix("fan") {
        name = tr!("performance.cpu.fan", index = index);
    } else if let Some(index) = r
        .metric
        .strip_prefix("ccd")
        .and_then(|s| s.split_once('.'))
        .and_then(|(id, _)| id.parse::<u8>().ok())
    {
        name = tr!(
            "performance.cpu.ccdTemperature",
            index = u16::from(index) + 1
        );
    } else if let Some((index, _)) = r
        .metric
        .strip_prefix("socket")
        .and_then(|s| s.split_once('.'))
    {
        name = format!("{} {index} · {name}", label("performance.cpu.sockets"));
    } else if let Some(number) = core_number(&r.metric) {
        let core = tr!("performance.cpu.coreName", index = number);
        name = format!("{core} · {name}");
    } else if let Some(address) = r.metric.strip_prefix("temperature.") {
        name = format!("{} {address}", r.source);
    } else if r.metric.contains('.') {
        name = format!("{name} · {}", r.metric);
    }
    let value = if r.state == "notProvided" {
        label("settings.hardwareSupport.notProvided")
    } else if let Some(value) = &r.value {
        if r.unit == "B" {
            value.parse::<u128>().map_or_else(
                |_| "—".into(),
                |bytes| format!("{:.2} GiB", bytes as f64 / 1073741824.),
            )
        } else {
            format!("{value} {}", r.unit)
        }
    } else {
        "—".into()
    };
    format!("{name} · {value}")
}

fn can_retry(state: Option<SmuSampleState>) -> bool {
    !matches!(
        state,
        Some(SmuSampleState::SizeUnknown | SmuSampleState::NotNeeded)
    )
}

impl Desktop {
    /// Opens the report, and reads the power table for it where one is not
    /// decoded: only ever after a click that asked for the report.
    pub(in crate::frontend) fn open_support_report(
        &mut self,
        scope: SupportScope,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_dialog("hardwareSupport", scope.args(), window, cx);
        let gaps = self.reportable_gaps(scope);
        if self
            .held
            .smu_samples
            .for_gaps(&gaps)
            .is_none_or(|s| s.taken().is_empty())
        {
            self.sample_smu_table(scope, window, cx);
        }
    }

    fn sample_smu_table(
        &mut self,
        scope: SupportScope,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let gaps = self.reportable_gaps(scope);
        let table = gaps
            .iter()
            .any(|gap| matches!(gap, SupportGap::SmuTable { .. }));
        if !table || self.support_update_first(&gaps).is_some() || self.awaits(&Answer::SmuSample) {
            return;
        }
        if self.held.smu_samples.for_gaps(&gaps).is_none() {
            self.held.smu_samples.clear();
        }
        if !can_retry(self.held.smu_samples.last()) {
            return;
        }
        self.held.smu_samples.begin();
        self.request(
            AppCommand::SmuTableSample,
            Some(Answer::SmuSample),
            RequestMeta {
                generation: Some(u64::from(self.held.smu_samples.asked())),
                ..Default::default()
            },
            window,
            cx,
        );
        cx.notify();
    }

    fn open_support_issue(
        &mut self,
        issue: &(String, String),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (title, code) = issue.clone();
        self.request(
            AppCommand::OpenHardwareIssue { title, code },
            None,
            RequestMeta::default(),
            window,
            cx,
        );
    }

    pub(super) fn support_report_dialog(
        &self,
        dialog: Dialog,
        modal: &Modal,
        cx: &mut Context<Self>,
    ) -> Dialog {
        let p = self.nav.palette;
        let id = modal.id;
        let scope = SupportScope::of(&modal.args);
        let report = self.support_preview(id, scope);
        let gaps = &report.gaps;
        let feedback = matches!(scope, SupportScope::Reading(_));
        let choice = (!report.readings.is_empty() || gaps.len() > 1).then(|| {
            let (title, options) = if feedback {
                (
                    label("settings.hardwareSupport.metric"),
                    report.readings.iter().map(reading_name).collect(),
                )
            } else {
                (
                    label("settings.hardwareSupport.primary"),
                    gaps.iter().map(|g| g.code().to_owned()).collect(),
                )
            };
            let picker = self.select(
                "support-choice",
                title.clone(),
                options,
                Some(report.selected),
                false,
                move |this, index, _, cx| {
                    let preview = this.support_preview(id, scope);
                    let choice = preview
                        .readings
                        .get(index)
                        .map(|r| (r.code.as_str(), r.disk_index))
                        .or_else(|| preview.gaps.get(index).map(|gap| (gap.code(), None)));
                    if let Some((code, disk)) = choice
                        && let Some(m) = this.overlay.modal.as_mut().filter(|m| m.id == id)
                    {
                        m.args["selected"] = json!(code);
                        m.args["selectedDisk"] = json!(disk);
                        cx.notify();
                    }
                },
                cx,
            );
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .text_size(theme::font(13.))
                .child(div().flex_shrink_0().child(title))
                .child(div().flex_1().min_w_0().child(picker))
        });
        let primary = gaps.get(report.selected).or_else(|| gaps.first());
        let extra = match primary {
            Some(SupportGap::BoardChip {
                id: 0x5570 | 0x5571,
                ..
            }) => Some("settings.hardwareSupport.ec"),
            Some(SupportGap::Disk { .. } | SupportGap::UsbBridge { .. }) => {
                Some("settings.hardwareSupport.diskCompare")
            }
            Some(SupportGap::Memory { code, .. })
                if code.starts_with("memory:GenuineIntel:06-3F:") =>
            {
                Some("settings.hardwareSupport.x99")
            }
            _ if feedback
                && report
                    .readings
                    .get(report.selected)
                    .is_some_and(|r| r.disk_index.is_some()) =>
            {
                Some("settings.hardwareSupport.diskCompare")
            }
            _ => None,
        };
        let table = gaps
            .iter()
            .any(|gap| matches!(gap, SupportGap::SmuTable { .. }));
        let wait = self.support_update_first(gaps);
        let sampling = table && self.awaits(&Answer::SmuSample);
        let samples = self.held.smu_samples.for_gaps(gaps);
        let taken = samples.map(|s| s.taken()).unwrap_or_default();
        let empty = report.issue.is_none();
        let recopy = report.recopy && !report.copied.get();
        // Keep the footer in place as the sample count and copy notice appear.
        let reserved =
            (usize::from(!taken.is_empty()) + usize::from(recopy && !empty)) as f32 * 30.;
        let scroll = scrollbar::fresh_handle("support-report", id);
        let preview = div()
            .id(("support-report-text", id))
            .track_scroll(&scroll)
            .max_h(px(PREVIEW_HEIGHT - reserved))
            .overflow_y_scroll()
            .p(px(12.))
            // Always reserve `scrollbar::SIZE` on the right.
            .pr(px(12. + scrollbar::SIZE))
            .border_1()
            .border_color(p.stroke)
            .rounded(px(6.))
            .bg(p.layer)
            .font_family(theme::mono_font())
            .text_size(theme::font(12.))
            .line_height(relative(1.5))
            .text_color(p.muted)
            .child(if empty {
                label("settings.hardwareSupport.none").into()
            } else {
                report.text.clone()
            })
            .child(scrollbar::scrollbar("support-report-scrollbar", &scroll, p.dark).border(1.));
        let note = |glyph: AnyElement, text: String| {
            div()
                .flex()
                .items_start()
                .gap(px(8.))
                .text_size(theme::font(12.))
                .text_color(p.muted)
                .child(div().flex_shrink_0().mt(px(2.)).child(glyph))
                .child(div().flex_1().min_w_0().child(text))
        };
        let status = if let Some(wait) = wait {
            Some(note(
                icon("WarningIcon", p.heat).size(px(14.)).into_any_element(),
                label(wait.text()),
            ))
        } else if sampling {
            Some(note(
                self.spinner(12., p.accent).into_any_element(),
                label("settings.hardwareSupport.sampling"),
            ))
        } else {
            samples.and_then(sample_text).map(|key| {
                note(
                    icon("InfoIcon", p.muted).size(px(14.)).into_any_element(),
                    label(key),
                )
            })
        };
        let anchored = |name: &'static str, button: AnyElement| {
            div()
                .relative()
                .child(button)
                .child(anchor_probe(name, self.nav.anchors.clone()))
        };
        let resample =
            (table && wait.is_none() && can_retry(samples.and_then(|s| s.last()))).then(|| {
                anchored(
                    "support-resample",
                    self.btn(
                        format!("modal-{id}-resample"),
                        label("settings.hardwareSupport.resample"),
                        Some("RefreshIcon"),
                        Tone::Plain,
                    )
                    .inert_dimmed(sampling)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.sample_smu_table(scope, window, cx);
                    }))
                    .into_any_element(),
                )
            });
        let clear = (!taken.is_empty()).then(|| {
            anchored(
                "support-clear",
                self.btn(
                    format!("modal-{id}-clear"),
                    label("settings.hardwareSupport.clear"),
                    None,
                    Tone::Plain,
                )
                .inert_dimmed(sampling)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.held.smu_samples.clear();
                    cx.notify();
                }))
                .into_any_element(),
            )
        });
        let shown = report.clone();
        let copy = anchored(
            "support-copy",
            self.btn(
                format!("modal-{id}-copy"),
                label("settings.hardwareSupport.copy"),
                Some("CopyIcon"),
                Tone::Plain,
            )
            // Not a report that its sample is about to complete.
            .inert_dimmed(sampling || empty)
            .on_click(cx.listener(move |this, _, _, cx| {
                if !Rc::ptr_eq(&shown, &this.support_preview(id, scope)) {
                    cx.notify();
                    return;
                }
                this.copy_text(
                    shown.text.to_string(),
                    label("settings.hardwareSupport.report"),
                    cx,
                );
                shown.copied.set(true);
                cx.notify();
            }))
            .into_any_element(),
        );
        let shown = report.clone();
        let copy_open = anchored(
            "support-copy-open",
            self.btn(
                format!("modal-{id}-copy-open"),
                label("settings.hardwareSupport.copyOpen"),
                Some("ExternalIcon"),
                Tone::Accent,
            )
            .track_focus(&self.primary_focus(id, cx))
            .inert_dimmed(sampling || wait.is_some() || empty)
            .on_click(cx.listener(move |this, _, window, cx| {
                if Rc::ptr_eq(&shown, &this.support_preview(id, scope))
                    && let Some(issue) = &shown.issue
                    && this.support_update_first(&shown.gaps).is_none()
                    && !(table && this.awaits(&Answer::SmuSample))
                {
                    this.copy_text(
                        shown.text.to_string(),
                        label("settings.hardwareSupport.report"),
                        cx,
                    );
                    shown.copied.set(true);
                    this.open_support_issue(issue, window, cx);
                } else {
                    cx.notify();
                }
            }))
            .into_any_element(),
        );
        let shown = report.clone();
        let open = anchored(
            "support-open",
            self.btn(
                format!("modal-{id}-open"),
                label("settings.hardwareSupport.open"),
                None,
                Tone::Plain,
            )
            .inert_dimmed(sampling || wait.is_some() || empty || recopy)
            .on_click(cx.listener(move |this, _, window, cx| {
                if Rc::ptr_eq(&shown, &this.support_preview(id, scope))
                    && let Some(issue) = &shown.issue
                    && this.support_update_first(&shown.gaps).is_none()
                    && !(table && this.awaits(&Answer::SmuSample))
                {
                    this.open_support_issue(issue, window, cx);
                } else {
                    cx.notify();
                }
            }))
            .into_any_element(),
        );
        dialog
            .child(
                self.dialog_body(id).child(
                    div()
                        .pt(px(22.))
                        .px(px(24.))
                        .pb(px(20.))
                        .flex()
                        .flex_col()
                        .gap(px(12.))
                        .child(self.dialog_title(if feedback {
                            label("settings.hardwareSupport.feedback")
                        } else {
                            modal.title.clone()
                        }))
                        .children(choice)
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(6.))
                                .text_size(theme::font(13.))
                                .line_height(relative(1.5))
                                .children(primary.map(|gap| div().child(gap_text(gap))))
                                .children(extra.map(|key| div().child(label(key))))
                                .children((!empty).then(|| {
                                    div().text_color(p.muted).child(label(if feedback {
                                        "settings.hardwareSupport.pasteReading"
                                    } else {
                                        "settings.hardwareSupport.paste"
                                    }))
                                })),
                        )
                        .child(preview)
                        .when(!taken.is_empty(), |el| {
                            el.child(note(
                                icon("InfoIcon", p.muted).size(px(14.)).into_any_element(),
                                tr!(
                                    "settings.hardwareSupport.quality",
                                    groups = taken.len().to_string(),
                                    frames = taken
                                        .iter()
                                        .map(|s| s.frames.len())
                                        .sum::<usize>()
                                        .to_string(),
                                    usable =
                                        samples.map_or(0, |s| s.comparable_power()).to_string()
                                ),
                            ))
                        })
                        .when(recopy && !empty && !sampling, |el| {
                            el.child(note(
                                icon("WarningIcon", p.heat).size(px(14.)).into_any_element(),
                                label("settings.hardwareSupport.recopy"),
                            ))
                        })
                        .children(status),
                ),
            )
            .footer(
                self.measure(id, 1).child(
                    self.dialog_footer()
                        .flex_wrap()
                        .children(clear)
                        .children(resample)
                        .child(copy)
                        .child(open)
                        .child(copy_open),
                ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::core_number;

    #[test]
    fn a_core_is_numbered_as_on_the_performance_page() {
        assert_eq!(core_number("core0.temperature"), Some(1));
        assert_eq!(core_number("core15.clock"), Some(16));
        assert_eq!(core_number("coreVoltage"), None);
        assert_eq!(core_number("ccd0.temperature"), None);
    }
}
