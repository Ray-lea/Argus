//! The pane keeps one read-only sheet, only when its process leaves the sample.
use super::*;

pub(in crate::frontend) struct ExitedDetails {
    key: String,
    timestamp: i64,
    pub(super) exited_at_sequence: u64,
    head: [String; 2],
    sheet: sheet::Sheet,
    extra: sheet::ExtraSections,
    inaccessible: bool,
}

impl ExitedDetails {
    fn sampled(&self) -> String {
        tr!(
            "details.exited.lastSample",
            time = date_time(self.timestamp as f64)
        )
    }

    pub(super) fn text(&self) -> String {
        let head = [
            self.head[0].clone(),
            self.head[1].clone(),
            label("details.exited.title"),
            self.sampled(),
        ];
        self.sheet.clone().text(&head, self.extra.clone())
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
        let picked = Picked {
            process: Some(process),
            members: vec![process],
            group: false,
        };
        let info = self.held.details.get(key);
        let mut sheet = self.details_sheet(key, &picked, info);
        sheet.freeze(process);
        let (head, extra) = self.details_labels(process, &picked);
        self.process.exited_details = Some(Rc::new(ExitedDetails {
            key: key.to_owned(),
            timestamp: snapshot.timestamp,
            exited_at_sequence: self.sequence,
            head,
            sheet,
            extra,
            inaccessible: info.is_some_and(|info| !info.accessible),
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
        let mut body = div().flex().flex_col().child(details_head_text(
            selectable_ordered("details-title", &last.head[0], 1),
            Some(details_process_subtitle(
                last.head[1].clone(),
                None,
                self.nav.palette.muted,
            )),
        ));
        for (name, items) in &last.extra {
            body = body
                .child(self.details_section_title(name.clone()))
                .children(items.iter().cloned());
        }
        self.details_sections(
            body,
            last.sheet.clone(),
            None,
            last.inaccessible,
            window,
            cx,
        )
    }
}
