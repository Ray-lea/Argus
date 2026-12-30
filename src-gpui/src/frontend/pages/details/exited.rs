//! The pane keeps one read-only sheet, only when its process leaves the sample.
use super::*;

pub(in crate::frontend) struct ExitedDetails {
    key: String,
    timestamp: i64,
    pub(super) exited_at_sequence: u64,
    process: argus_core::ProcessRow,
    info: Option<argus_core::details::ProcessDetails>,
    sample: sheet::Sample,
    hosted: Vec<String>,
    disk_bytes: &'static str,
    disk_requests: &'static str,
    network_rate: fn(f64) -> String,
}

impl ExitedDetails {
    fn sampled(&self) -> String {
        tr!(
            "details.exited.lastSample",
            time = date_time(self.timestamp as f64)
        )
    }

    /// Format at display and copy time. All readings, including those
    /// learned from the parent and services, belong to the old instance.
    fn formatted(&self) -> ([String; 2], sheet::ExtraSections, sheet::Sheet) {
        let picked = Picked::single(&self.process);
        let (head, extra) = Desktop::details_labels(&self.process, &picked, self.hosted.clone());
        let mut sheet = sheet::Formatter {
            sample: &self.sample,
            disk_hint: &|requests| {
                disk_hint(if requests {
                    self.disk_requests
                } else {
                    self.disk_bytes
                })
            },
            network_rate: self.network_rate,
        }
        .sheet(&picked, self.info.as_ref(), None, || false);
        sheet.freeze(&self.process);
        (head, extra, sheet)
    }

    pub(super) fn text(&self) -> String {
        let ([title, subtitle], extra, sheet) = self.formatted();
        let head = [
            title,
            subtitle,
            label("details.exited.title"),
            self.sampled(),
        ];
        sheet.text(&head, extra)
    }
}

impl<'a> Picked<'a> {
    fn single(process: &'a argus_core::ProcessRow) -> Self {
        Self {
            process: Some(process),
            members: vec![process],
            group: false,
        }
    }
}

impl Desktop {
    /// The two first-seen maps cover the complete process lists. A row
    /// filtered or folded away has not exited. Neither a group nor a
    /// multi-selection stands for one instance.
    pub(in crate::frontend) fn retain_exited_details(&mut self, previous: &HashMap<Arc<str>, u64>) {
        let Some(key) = self
            .process_focus()
            .filter(|_| self.details_shown() && !self.picking())
        else {
            self.process.exited_details = None;
            return;
        };
        if self.process.first_seen.contains_key(key) {
            self.process.exited_details = None;
            return;
        }
        if !previous.contains_key(key) {
            return;
        }
        let Some(snapshot) = self.snapshot.as_deref() else {
            return;
        };
        let Some(process) = snapshot.processes.iter().find(|row| {
            row.instance_key
                .as_deref()
                .map_or_else(|| model::identity(row) == key, |id| id == key)
        }) else {
            return;
        };
        let picked = Picked::single(process);
        let mut row = process.clone();
        if row.signature.is_none() {
            row.signature = self.held.signatures.get(key).cloned().map(Arc::new);
        }
        self.process.exited_details = Some(Rc::new(ExitedDetails {
            key: key.to_owned(),
            timestamp: snapshot.timestamp,
            exited_at_sequence: self.sequence,
            process: row,
            info: self.held.details.get(key).cloned(),
            sample: self.sheet_sample(&picked),
            hosted: self.hosted_labels(&picked),
            disk_bytes: self.missing_disk_reason(false),
            disk_requests: self.missing_disk_reason(true),
            network_rate: self.network_rate_formatter(),
        }));
    }

    pub(in crate::frontend) fn exited_details(&self, key: &str) -> Option<&Rc<ExitedDetails>> {
        self.process.exited_details.as_ref().filter(|last| {
            last.key == key
                && self.process_focus() == Some(key)
                && self.details_shown()
                && !self.picking()
        })
    }

    /// Outside the scroll area so the last readings cannot look live when
    /// the user is reading a long command line further down the pane.
    pub(super) fn exited_header(&self, last: &ExitedDetails, cx: &mut Context<Self>) -> AnyElement {
        let p = self.nav.palette;
        div()
            .flex_shrink_0()
            .flex()
            .items_start()
            .gap(px(8.))
            .px(px(16.))
            .py(px(12.))
            .border_b_1()
            .border_color(p.stroke)
            .child(div().mt(px(3.)).child(icon("InfoIcon", p.muted)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        div()
                            .font_weight(theme::LABEL_WEIGHT)
                            .child(label("details.exited.title")),
                    )
                    .child(
                        div()
                            .text_color(p.muted)
                            .text_size(theme::font(12.))
                            .child(last.sampled()),
                    ),
            )
            .child(
                self.details_icon_button(
                    "copy-process-details",
                    "CopyIcon",
                    label("details.copy.action"),
                    FrontendAction::CopyDetails(last.key.clone()),
                    px(14.),
                    cx,
                )
                .child(layout::anchor_probe(
                    "copy-exited",
                    self.nav.anchors.clone(),
                )),
            )
            .child(
                self.details_icon_button(
                    "deselect-exited",
                    "DismissIcon",
                    label("common.close"),
                    FrontendAction::Select(String::new()),
                    px(14.),
                    cx,
                )
                .child(layout::anchor_probe(
                    "dismiss-exited",
                    self.nav.anchors.clone(),
                )),
            )
            .into_any_element()
    }

    pub(super) fn exited_body(
        &self,
        last: &ExitedDetails,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ([title, subtitle], extra, sheet) = last.formatted();
        let mut body = div().flex().flex_col().child(details_head_text(
            selectable_ordered("details-title", &title, 1),
            Some(details_process_subtitle(
                subtitle,
                None,
                self.nav.palette.muted,
            )),
        ));
        for (name, items) in extra {
            body = body.child(self.details_section_title(name)).children(items);
        }
        self.details_sections(
            body,
            sheet,
            None,
            last.info.as_ref().is_some_and(|info| !info.accessible),
            window,
            cx,
        )
    }
}
