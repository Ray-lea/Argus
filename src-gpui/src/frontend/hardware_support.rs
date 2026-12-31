//! Hardware that Argus does not decode yet: what the pages say of it in
//! place, and the way to its support report (`dialogs::support_report`).
use super::*;
use argus_core::hardware::DiskStats;
use argus_core::hardware::disk_details::DiskDetails;
use argus_core::hardware::{
    SmuSampleState, SupportGap, UnsupportedCpu, UnsupportedSmuTable, disk_gap, support_gaps,
};
use argus_view_logic::hardware_report::{self, Report, feedback};
use layout::anchor_probe;
use pages::section_rail::SectionCard;
use widgets::Tone;

/// What is missing for `gap`, in the interface's language.
pub(in crate::frontend) fn gap_text(gap: &SupportGap) -> String {
    match gap {
        SupportGap::Processor { .. } if !gap.reportable() => {
            label("settings.hardwareSupport.module")
        }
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
        SupportGap::BoardChip { id, failure, .. } => {
            use argus_core::hardware::BoardProbeFailure;
            let reason = match failure {
                Some(BoardProbeFailure::Firmware) => "settings.hardwareSupport.firmwareMismatch",
                Some(BoardProbeFailure::NoInputs) => "settings.hardwareSupport.noInputs",
                Some(BoardProbeFailure::Read) => "settings.hardwareSupport.readFailed",
                None => {
                    return tr!(
                        "settings.hardwareSupport.boardChip",
                        id = format!("0x{id:04X}")
                    );
                }
            };
            format!("0x{id:04X} · {}", label(reason))
        }
        SupportGap::Memory { kind, .. } => {
            tr!("settings.hardwareSupport.memory", kind = kind)
        }
        SupportGap::Disk { model, .. } => {
            tr!("settings.hardwareSupport.disk", model = model)
        }
        SupportGap::UsbBridge { id, .. } => {
            tr!("settings.hardwareSupport.usbBridge", id = id)
        }
    }
}

/// The part of the computer that a page's hint and its report are about: one
/// issue collects the data of one kind of hardware.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::frontend) enum SupportScope {
    All,
    /// With the motherboard, whose readings the processor's page shows.
    Processor,
    Memory,
    /// By the disk's number.
    Disk(u32),
    /// A user-selected decoded value, independent of missing support.
    Reading(Option<u32>),
}

impl SupportScope {
    /// As the report's dialog keeps it.
    pub(in crate::frontend) fn args(self) -> Value {
        match self {
            Self::All => json!({}),
            Self::Processor => json!({"scope": "processor"}),
            Self::Memory => json!({"scope": "memory"}),
            Self::Disk(index) => json!({"scope": "disk", "disk": index}),
            Self::Reading(index) => json!({"scope":"reading","disk":index}),
        }
    }

    pub(in crate::frontend) fn of(args: &Value) -> Self {
        match args["scope"].as_str() {
            Some("processor") => Self::Processor,
            Some("memory") => Self::Memory,
            Some("reading") => {
                Self::Reading(args["disk"].as_u64().and_then(|i| u32::try_from(i).ok()))
            }
            Some("disk") => args["disk"]
                .as_u64()
                .and_then(|index| u32::try_from(index).ok())
                .map_or(Self::All, Self::Disk),
            _ => Self::All,
        }
    }

    /// Whether a gap that the snapshot tells belongs here.
    fn holds(self, gap: &SupportGap) -> bool {
        match self {
            Self::All => true,
            Self::Processor => matches!(
                gap,
                SupportGap::Processor { .. }
                    | SupportGap::SmuTable { .. }
                    | SupportGap::BoardChip { .. }
            ),
            Self::Memory => matches!(gap, SupportGap::Memory { .. }),
            Self::Disk(_) | Self::Reading(_) => false,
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

/// Every user action refers to exactly the contents shown in this preview.
pub(in crate::frontend) struct SupportPreview {
    pub id: u64,
    revision: (u32, u64),
    service: Option<String>,
    pub gaps: Vec<SupportGap>,
    pub text: SharedString,
    pub issue: Option<(String, String)>,
    pub copied: std::cell::Cell<bool>,
    pub recopy: bool,
    pub selected: usize,
    pub readings: Rc<Vec<feedback::Reading>>,
}

/// A notebook without a detected battery can still have a known EC.
/// Match the board as well as the chip: mini PCs can use the same IDs.
fn notebook_ec(board: &argus_core::hardware::BoardIdentity, chip: u16) -> bool {
    let (vendor, model) = match chip {
        0x5570 => ("Notebook", "N960Kx"),               // #1072
        0x8987 => ("ASUSTeK COMPUTER INC.", "FA706IU"), // #1283
        _ => return false,
    };
    let matches = |s: &Option<String>, expected: &str| {
        s.as_deref()
            .is_some_and(|v| v.trim().eq_ignore_ascii_case(expected))
    };
    matches(&board.manufacturer, vendor) && matches(&board.product, model)
}

fn same_disk(previous: &[DiskStats], current: &[DiskStats], index: u64) -> bool {
    let at = |disk: &&DiskStats| u64::from(disk.info.index) == index;
    previous
        .iter()
        .find(at)
        .zip(current.iter().find(at))
        .is_some_and(|(old, new)| {
            std::sync::Arc::ptr_eq(&old.info, &new.info) || old.info.same_device(&new.info)
        })
}

impl Desktop {
    /// Drop a pending request along with its cached answer. Completion uses
    /// the request ID, so a late reply cannot fill a replacement disk's slot.
    pub(in crate::frontend) fn reconcile_disks(&mut self, current: &[DiskStats]) {
        let Some(previous) = self.snapshot.as_deref() else {
            return;
        };
        let previous = &previous.hardware.disks;
        let keep = |index| same_disk(previous, current, index);
        let count = self.held.disk_details.len();
        self.held.disk_details.retain(|&index, _| keep(index));
        if self.held.disk_details.len() != count {
            self.held.disk_revision = self.held.disk_revision.wrapping_add(1);
        }
        self.pending.retain(|_, request| match request.cache {
            Some(Answer::DiskDetails(index)) => keep(index),
            _ => true,
        });
        if self
            .perf
            .disk_details_open
            .is_some_and(|open| !keep(open.disk))
        {
            self.perf.disk_details_open = None;
        }
    }

    pub(in crate::frontend) fn support_gaps(&self, scope: SupportScope) -> Vec<SupportGap> {
        let mut gaps: Vec<_> = self
            .snapshot
            .as_deref()
            .map(|snapshot| support_gaps(&snapshot.hardware))
            .unwrap_or_default();
        gaps.retain(|gap| {
            scope.holds(gap)
                && !matches!(gap, SupportGap::BoardChip { id, .. } if notebook_ec(&self.held.info.board, *id))
        });
        for gap in self
            .unsupported_disks(scope)
            .into_iter()
            .filter_map(disk_gap)
        {
            // Two disks of one model are one gap.
            if !gaps.contains(&gap) {
                gaps.push(gap);
            }
        }
        gaps
    }

    /// Those that a report can help with: what the way to the project offers.
    pub(in crate::frontend) fn reportable_gaps(&self, scope: SupportScope) -> Vec<SupportGap> {
        let mut gaps = self.support_gaps(scope);
        gaps.retain(SupportGap::reportable);
        gaps
    }

    /// The present disks that a gap is known of, by their number: those whose
    /// details page has been opened. Nothing else reads them.
    fn unsupported_disks(&self, scope: SupportScope) -> Vec<&DiskDetails> {
        let Some(snapshot) = self.snapshot.as_deref() else {
            return Vec::new();
        };
        let mut disks: Vec<_> = snapshot
            .hardware
            .disks
            .iter()
            .map(|disk| disk.info.index)
            .filter(|index| match scope {
                SupportScope::All => true,
                SupportScope::Disk(shown) => shown == *index,
                SupportScope::Processor | SupportScope::Memory | SupportScope::Reading(_) => false,
            })
            .filter_map(|index| self.held.disk_details.get(&u64::from(index)))
            .filter(|details| disk_gap(details).is_some())
            .collect();
        disks.sort_by_key(|details| details.index);
        disks
    }

    fn service_version(&self) -> Option<&str> {
        self.held
            .privilege
            .get()
            .filter(|service| service.state == argus_service::ServiceState::Running)
            .and_then(|service| service.version.as_deref())
    }

    pub(in crate::frontend) fn support_update_first(
        &self,
        gaps: &[SupportGap],
    ) -> Option<UpdateFirst> {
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
            if self.held.privilege.get().is_some_and(|s| s.incompatible) {
                Some(SmuSampleState::ServiceOutdated)
            } else {
                self.held.smu_samples.for_gaps(gaps).and_then(|s| s.last())
            },
        )
    }

    pub(in crate::frontend) fn support_preview(
        &self,
        id: u64,
        scope: SupportScope,
    ) -> Rc<SupportPreview> {
        let gaps = self.reportable_gaps(scope);
        let selection = self
            .overlay
            .modal
            .as_ref()
            .filter(|m| m.id == id)
            .and_then(|m| {
                m.args["selected"]
                    .as_str()
                    .map(|code| (code, m.args["selectedDisk"].as_u64()))
            });
        let revision = (
            self.held
                .smu_samples
                .for_gaps(&gaps)
                .map_or(0, |s| s.asked()),
            if matches!(
                scope,
                SupportScope::All | SupportScope::Disk(_) | SupportScope::Reading(_)
            ) {
                self.held.disk_revision
            } else {
                0
            },
        );
        let service = self.service_version();
        let mut held = self.overlay.support_preview.borrow_mut();
        let info = &self.held.info;
        let argus = if info.build.trim().is_empty() {
            &info.version
        } else {
            &info.build
        };
        let hardware = self.snapshot.as_deref().map(|s| &s.hardware);
        let previous = held.as_ref().filter(|old| old.id == id);
        // Freeze all choices together. A later selection refers to the same
        // snapshot, and replacing a disk always invalidates its readings.
        let readings = if let (Some(hw), SupportScope::Reading(disk)) = (hardware, scope) {
            if let Some(old) =
                previous.filter(|p| p.revision == revision && p.service.as_deref() == service)
            {
                old.readings.clone()
            } else {
                let disks: Vec<_> = hw
                    .disks
                    .iter()
                    .filter(|d| disk.is_none_or(|index| d.info.index == index))
                    .filter_map(|d| self.held.disk_details.get(&u64::from(d.info.index)))
                    .collect();
                let mut entries = feedback::choices(hw, &disks);
                if let Some(index) = disk {
                    entries.retain(|r| r.disk_index == Some(index));
                }
                Rc::new(entries)
            }
        } else {
            Rc::new(Vec::new())
        };
        // An item can disappear while the report is open. A list index
        // would silently select its neighbour on the next refresh.
        let selected = selection
            .and_then(|(code, disk)| {
                if matches!(scope, SupportScope::Reading(_)) {
                    readings.iter().position(|item| {
                        item.code == code && item.disk_index.map(u64::from) == disk
                    })
                } else {
                    gaps.iter().position(|gap| gap.code() == code)
                }
            })
            .unwrap_or(0);
        if let Some(old) = previous
            && old.revision == revision
            && old.selected == selected
            && old.gaps == gaps
            && old.service.as_deref() == service
        {
            return old.clone();
        }
        let reading = readings.get(selected);
        let mut ordered = gaps.clone();
        if selected < ordered.len() {
            let primary = ordered.remove(selected);
            ordered.insert(0, primary);
        }
        let issue = reading
            .map(feedback::Reading::issue)
            .or_else(|| hardware.and_then(|hw| hardware_report::issue(hw, &ordered)));
        let text = if let Some(hardware) = hardware.filter(|_| issue.is_some()) {
            let report = Report {
                argus,
                service,
                windows: info.windows.as_deref(),
                board: &info.board,
                hardware,
                gaps: &ordered,
                disks: &self.unsupported_disks(scope),
                samples: &self.held.smu_samples,
            };
            reading.map_or_else(|| report.markdown(), |r| report.reading(r))
        } else {
            String::new()
        };
        let copied = previous.is_some_and(|old| old.copied.get() && old.text.as_ref() == text);
        let recopy = previous.is_some_and(|old| old.recopy || old.copied.get());
        let preview = Rc::new(SupportPreview {
            id,
            readings,
            selected,
            revision,
            service: service.map(str::to_owned),
            gaps,
            text: text.into(),
            issue,
            copied: std::cell::Cell::new(copied),
            recopy,
        });
        *held = Some(preview.clone());
        preview
    }

    /// The lines on a page that say which readings are missing and why, with
    /// the way to the report under them where one can help. None where
    /// nothing is missing.
    pub(in crate::frontend) fn support_hint(
        &self,
        scope: SupportScope,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let gaps = self.support_gaps(scope);
        if gaps.is_empty() {
            if let SupportScope::Disk(index) = scope
                && self
                    .held
                    .disk_details
                    .get(&u64::from(index))
                    .is_some_and(|d| d.ata_health.is_some())
            {
                return Some(self.reading_button(Some(index), cx));
            }
            return None;
        }
        let link = gaps.iter().any(SupportGap::reportable).then(|| {
            self.btn_small(
                "support-report",
                label("settings.hardwareSupport.submit"),
                Some("DocumentIcon"),
                Tone::Ghost,
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                this.open_support_report(scope, window, cx);
            }))
        });
        Some(
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .text_size(theme::font(12.))
                .text_color(self.nav.palette.muted)
                .children(gaps.iter().map(|gap| div().child(gap_text(gap))))
                .children(link.map(|link| {
                    // Pulled left by its padding, so that its icon starts
                    // where the text above it does.
                    div().flex().ml(px(-8.)).child(
                        div()
                            .relative()
                            .child(link)
                            .child(anchor_probe("support-report", self.nav.anchors.clone())),
                    )
                }))
                .into_any_element(),
        )
    }

    fn reading_button(&self, disk: Option<u32>, cx: &Context<Self>) -> AnyElement {
        div()
            .relative()
            .child(
                self.btn(
                    "support-feedback",
                    label("settings.hardwareSupport.feedback"),
                    None,
                    Tone::Plain,
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.open_support_report(SupportScope::Reading(disk), window, cx);
                })),
            )
            .child(anchor_probe("support-feedback", self.nav.anchors.clone()))
            .into_any_element()
    }

    /// The About page's row: what is not supported yet, and the report.
    pub(in crate::frontend) fn support_card(&self, cx: &mut Context<Self>) -> SectionCard {
        let gaps = self.support_gaps(SupportScope::All);
        let state = self
            .snapshot
            .as_deref()
            .and_then(|snapshot| snapshot.hardware.cpu_sensors.as_ref())
            .filter(|_| self.held.settings.kernel_sensors)
            .map(|sensors| sensors.state);
        let desc = if !gaps.is_empty() {
            // "Not supported yet" is for what a report can change; the rest
            // says why instead.
            let (open, closed): (Vec<_>, Vec<_>) = gaps.iter().partition(|gap| gap.reportable());
            let codes: Vec<_> = open.iter().map(|gap| gap.code()).collect();
            let found = (!codes.is_empty())
                .then(|| tr!("settings.hardwareSupport.found", items = codes.join(" / ")));
            found
                .into_iter()
                .chain(closed.into_iter().map(gap_text))
                .collect()
        } else {
            use argus_core::hardware::SensorState;
            let status = match state {
                Some(SensorState::Ready) => label("settings.hardwareSupport.none"),
                Some(state) => format!(
                    "{} · {}",
                    label("settings.sensors.title"),
                    label(&format!("performance.cpu.sensorState.{}", state.as_str()))
                ),
                None => label("settings.hardwareSupport.idle"),
            };
            vec![status, label("settings.hardwareSupport.disks")]
        };
        let title = label("settings.hardwareSupport.title");
        let can_report = self.snapshot.as_ref().is_some_and(|s| {
            s.hardware.cpu_sensors.is_some()
                || s.hardware
                    .memory_sensors
                    .as_ref()
                    .is_some_and(|m| !m.timings.is_empty() || !m.temperatures.is_empty())
                || s.hardware.disks.iter().any(|d| {
                    self.held
                        .disk_details
                        .get(&u64::from(d.info.index))
                        .is_some_and(|details| {
                            details.ata_health.is_some() || details.nvme_health.is_some()
                        })
                })
        });
        let view = gaps.iter().any(SupportGap::reportable).then(|| {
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
                        this.open_support_report(SupportScope::All, window, cx);
                    })),
                )
                .child(anchor_probe("support-view", self.nav.anchors.clone()))
                .into_any_element()
        });
        let element = self.setting(
            "hardwareSupport",
            self.glyph("ChipIcon"),
            title.clone(),
            Some(
                div()
                    .children(desc.iter().map(|line| div().child(line.clone())))
                    .into_any_element(),
            ),
            None,
            view.into_iter()
                .chain(can_report.then(|| self.reading_button(None, cx)))
                .collect(),
        );
        SectionCard::new(element, [title, desc.join(" ")])
    }
}

#[cfg(test)]
mod tests {
    use super::{SupportScope, UpdateFirst, same_disk, update_first};
    use argus_core::hardware::SmuSampleState;
    use serde_json::json;

    #[test]
    fn a_notebook_ec_is_identified_by_board_and_chip_not_the_id_alone() {
        let board = |vendor: &str, model: &str| argus_core::hardware::BoardIdentity {
            manufacturer: Some(vendor.into()),
            product: Some(model.into()),
            ..Default::default()
        };
        let notebook = board("Notebook", " N960Kx ");
        assert!(super::notebook_ec(&notebook, 0x5570));
        assert!(!super::notebook_ec(&notebook, 0x8689));
        assert!(!super::notebook_ec(
            &board("MECHREVO", "IMINI Series-AKB32-STX"),
            0x5570
        ));
        assert!(!super::notebook_ec(&board("Other", "N960Kx"), 0x5570));
        let tuf = board("ASUSTeK COMPUTER INC.", "FA706IU");
        assert!(super::notebook_ec(&tuf, 0x8987));
        assert!(!super::notebook_ec(&tuf, 0x5570));
        assert!(!super::notebook_ec(&notebook, 0x8987));
        assert!(!super::notebook_ec(
            &board("ASUSTeK COMPUTER INC.", "FA706IV"),
            0x8987
        ));
        assert!(!super::notebook_ec(&Default::default(), 0x5570));
    }

    #[test]
    fn removed_or_replaced_drives_lose_their_details() {
        let disk = |model| {
            serde_json::from_value::<argus_core::hardware::DiskStats>(
                json!({"info":{"index":1,"model":model}}),
            )
            .unwrap()
        };
        let old = [disk("Contoso SSD")];
        assert!(same_disk(&old, &[disk("Contoso SSD")], 1));
        assert!(!same_disk(&old, &[], 1));
        assert!(!same_disk(&old, &[disk("Contoso HDD")], 1));
    }

    #[test]
    fn a_dialog_keeps_what_its_report_is_about() {
        for scope in [
            SupportScope::All,
            SupportScope::Processor,
            SupportScope::Memory,
            SupportScope::Disk(3),
        ] {
            assert_eq!(SupportScope::of(&scope.args()), scope);
        }
        assert_eq!(
            SupportScope::of(&json!({"scope": "disk"})),
            SupportScope::All
        );
    }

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
