//! Hardware that Argus does not decode yet: what the pages say of it in
//! place, and the way to its support report (`dialogs::support_report`).
use super::*;
use argus_core::hardware::{
    SmuSampleState, SupportGap, UnsupportedCpu, UnsupportedSmuTable, support_gaps,
};
use argus_view_logic::hardware_report::{self, Report};
use layout::anchor_probe;
use pages::section_rail::SectionCard;
use widgets::Tone;

/// What is missing for `gap`, in the interface's language.
pub(in crate::frontend) fn gap_text(gap: &SupportGap) -> String {
    match gap {
        SupportGap::Processor { reason, .. } => label(match reason {
            UnsupportedCpu::Vendor => "settings.hardwareSupport.vendor",
            UnsupportedCpu::Family => "settings.hardwareSupport.family",
            UnsupportedCpu::Sockets => "settings.hardwareSupport.sockets",
        }),
        SupportGap::SmuTable {
            reason, version, ..
        } => {
            let version = format!("0x{version:08X}");
            match reason {
                UnsupportedSmuTable::Version => {
                    tr!("settings.hardwareSupport.table", version = version)
                }
                UnsupportedSmuTable::Processor => {
                    tr!("settings.hardwareSupport.tableModel", version = version)
                }
            }
        }
        SupportGap::BoardChip { id, .. } => {
            tr!(
                "settings.hardwareSupport.boardChip",
                id = format!("0x{id:04X}")
            )
        }
    }
}

/// What to do before a report is worth sending: the hardware may be decoded
/// by what is not installed yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::frontend) enum UpdateFirst {
    Argus,
    Service,
}

impl UpdateFirst {
    pub(in crate::frontend) const fn text(self) -> &'static str {
        match self {
            Self::Argus => "settings.hardwareSupport.updateArgus",
            Self::Service => "settings.hardwareSupport.updateService",
        }
    }
}

/// `service` is the version a running service tells, None while unknown.
fn update_first(
    app: &str,
    service: Option<&str>,
    newer: bool,
    sampled: Option<SmuSampleState>,
) -> Option<UpdateFirst> {
    if newer {
        Some(UpdateFirst::Argus)
    } else if service.is_some_and(|version| version != app)
        || sampled == Some(SmuSampleState::ServiceOutdated)
    {
        Some(UpdateFirst::Service)
    } else {
        None
    }
}

impl Desktop {
    pub(in crate::frontend) fn support_gaps(&self) -> Vec<SupportGap> {
        self.snapshot
            .as_deref()
            .map(|snapshot| support_gaps(&snapshot.hardware))
            .unwrap_or_default()
    }

    fn service_version(&self) -> Option<&str> {
        self.held
            .privilege
            .get()
            .filter(|service| service.state == argus_service::ServiceState::Running)
            .and_then(|service| service.version.as_deref())
    }

    pub(in crate::frontend) fn support_update_first(&self) -> Option<UpdateFirst> {
        use crate::update_state::UpdatePhase;
        let newer = self.held.updates.get().is_some_and(|status| {
            matches!(
                status.state,
                UpdatePhase::Available
                    | UpdatePhase::Downloading
                    | UpdatePhase::Ready
                    | UpdatePhase::Installing
            )
        });
        update_first(
            &self.held.info.version,
            self.service_version(),
            newer,
            self.held.smu_samples.last(),
        )
    }

    /// The report as it stands, None without a sample of the hardware.
    pub(in crate::frontend) fn support_report(&self) -> Option<String> {
        let info = &self.held.info;
        let argus = if info.build.trim().is_empty() {
            &info.version
        } else {
            &info.build
        };
        Some(
            Report {
                argus,
                service: self.service_version(),
                windows: info.windows.as_deref(),
                board: &info.board,
                hardware: &self.snapshot.as_deref()?.hardware,
                samples: &self.held.smu_samples,
            }
            .markdown(),
        )
    }

    /// What the project's form starts with.
    pub(in crate::frontend) fn support_issue(&self) -> Option<(String, String)> {
        hardware_report::issue(&self.snapshot.as_deref()?.hardware)
    }

    /// The lines on a page that say which readings are missing and why, with
    /// the way to the report under them. None where nothing is missing.
    pub(in crate::frontend) fn support_hint(
        &self,
        gaps: &[SupportGap],
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if gaps.is_empty() {
            return None;
        }
        let link = self
            .btn_small(
                "support-report",
                label("settings.hardwareSupport.submit"),
                Some("DocumentIcon"),
                Tone::Ghost,
            )
            .on_click(cx.listener(|this, _, window, cx| {
                this.open_support_report(window, cx);
            }));
        Some(
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .text_size(theme::font(12.))
                .text_color(self.nav.palette.muted)
                .children(gaps.iter().map(|gap| div().child(gap_text(gap))))
                .child(
                    // Pulled left by its padding, so that its icon starts
                    // where the text above it does.
                    div().flex().ml(px(-8.)).child(
                        div()
                            .relative()
                            .child(link)
                            .child(anchor_probe("support-report", self.nav.anchors.clone())),
                    ),
                )
                .into_any_element(),
        )
    }

    /// The About page's row: what is not supported yet, and the report.
    pub(in crate::frontend) fn support_card(&self, cx: &mut Context<Self>) -> SectionCard {
        let gaps = self.support_gaps();
        let connected = self.held.settings.kernel_sensors
            && self
                .snapshot
                .as_deref()
                .and_then(|snapshot| snapshot.hardware.cpu_sensors.as_ref())
                .is_some_and(|sensors| sensors.state == argus_core::hardware::SensorState::Ready);
        let desc = if !gaps.is_empty() {
            let codes: Vec<_> = gaps.iter().map(SupportGap::code).collect();
            tr!("settings.hardwareSupport.found", items = codes.join(" / "))
        } else {
            label(if connected {
                "settings.hardwareSupport.none"
            } else {
                "settings.hardwareSupport.idle"
            })
        };
        let title = label("settings.hardwareSupport.title");
        let view = (!gaps.is_empty()).then(|| {
            div()
                .relative()
                .child(
                    self.btn(
                        "support-view",
                        label("settings.hardwareSupport.view"),
                        None,
                        Tone::Plain,
                    )
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.open_support_report(window, cx);
                    })),
                )
                .child(anchor_probe("support-view", self.nav.anchors.clone()))
                .into_any_element()
        });
        let element = self.setting(
            "hardwareSupport",
            self.glyph("ChipIcon"),
            title.clone(),
            Some(desc.clone().into_any_element()),
            None,
            view.into_iter().collect(),
        );
        SectionCard::new(element, [title, desc])
    }
}

#[cfg(test)]
mod tests {
    use super::{UpdateFirst, update_first};
    use argus_core::hardware::SmuSampleState;

    #[test]
    fn a_report_waits_for_updates_that_may_bring_support() {
        let check = |service, newer, sampled| update_first("1.0.0", service, newer, sampled);
        assert_eq!(check(Some("1.0.0"), false, None), None);
        // Not told yet: no reason to hold a report back.
        assert_eq!(check(None, false, None), None);
        assert_eq!(check(Some("1.0.0"), true, None), Some(UpdateFirst::Argus));
        assert_eq!(check(Some("0.9.0"), true, None), Some(UpdateFirst::Argus));
        assert_eq!(
            check(Some("0.9.0"), false, None),
            Some(UpdateFirst::Service)
        );
        assert_eq!(
            check(None, false, Some(SmuSampleState::ServiceOutdated)),
            Some(UpdateFirst::Service)
        );
        assert_eq!(
            check(Some("1.0.0"), false, Some(SmuSampleState::Sampled)),
            None
        );
    }
}
