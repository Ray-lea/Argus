//! The hardware support report (`ModalKind::HardwareSupport`): what is
//! missing, everything the report says, and the ways to pass it on. Argus
//! sends nothing itself.
use super::super::*;
use super::Modal;
use crate::app_command::{AppCommand, RequestMeta};
use crate::frontend::hardware_support::{SupportScope, gap_text};
use crate::frontend::layout::anchor_probe;
use argus_core::hardware::{SmuSampleState, SupportGap};
use gpui_kit::component::dialog::Dialog;
use widgets::{ButtonExt, Tone};

/// The preview's height: some lines to check, with the buttons still in view.
const PREVIEW_HEIGHT: f32 = 280.;

/// The line under the preview once a sample ended as `state`.
fn sample_text(state: SmuSampleState, groups: usize) -> Option<&'static str> {
    if groups > 0 && state != SmuSampleState::Sampled {
        return Some(if state == SmuSampleState::Busy {
            "settings.hardwareSupport.sampleBusy"
        } else {
            "settings.hardwareSupport.retryFailed"
        });
    }
    if groups >= 2 {
        return None;
    }
    Some(match state {
        SmuSampleState::Sampled => "settings.hardwareSupport.load",
        SmuSampleState::Busy => "settings.hardwareSupport.sampleBusy",
        SmuSampleState::SizeUnknown
        | SmuSampleState::NotNeeded
        | SmuSampleState::Unavailable
        | SmuSampleState::ServiceUnavailable
        | SmuSampleState::ServiceOutdated => "settings.hardwareSupport.sampleMissing",
    })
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
            samples
                .and_then(|s| s.last())
                .and_then(|state| sample_text(state, taken.len()))
                .map(|key| {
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
        let resample = (table && wait.is_none()).then(|| {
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
        let open = anchored(
            "support-open",
            self.btn(
                format!("modal-{id}-open"),
                label("settings.hardwareSupport.open"),
                Some("ExternalIcon"),
                Tone::Accent,
            )
            .track_focus(&self.primary_focus(id, cx))
            .inert_dimmed(sampling || wait.is_some() || empty || recopy)
            .on_click(cx.listener(move |this, _, window, cx| {
                if Rc::ptr_eq(&shown, &this.support_preview(id, scope))
                    && let Some(issue) = &shown.issue
                    && this.support_update_first(&shown.gaps).is_none()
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
                        .child(self.dialog_title(modal.title.clone()))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(6.))
                                .text_size(theme::font(13.))
                                .line_height(relative(1.5))
                                .children(gaps.iter().map(|gap| div().child(gap_text(gap))))
                                .children((!empty).then(|| {
                                    div()
                                        .text_color(p.muted)
                                        .child(label("settings.hardwareSupport.intro"))
                                })),
                        )
                        .child(preview)
                        .when(!taken.is_empty(), |el| {
                            el.child(note(
                                icon("InfoIcon", p.muted).size(px(14.)).into_any_element(),
                                tr!(
                                    "settings.hardwareSupport.kept",
                                    groups = taken.len().to_string(),
                                    frames = taken
                                        .iter()
                                        .map(|sample| sample.frames.len().to_string())
                                        .collect::<Vec<_>>()
                                        .join(" / ")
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
                        .child(open),
                ),
            )
    }
}
