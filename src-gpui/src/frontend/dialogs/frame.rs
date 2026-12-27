//! Modal frame layout, animated sizing, stacking, focus, and part measurement.
use super::super::*;
use super::presence;
use gpui_kit::base::ElementExt;
use gpui_kit::component::WindowExt;
use gpui_kit::component::dialog::{Dialog, DialogEntrance};
use widgets::{Handler, Tone};

/// How much taller than its room a dialog's content may be and still be
/// drawn without a scrollbar: less than any body's bottom padding.
const OVERFLOW_TOLERANCE: f32 = 4.;

/// The room the component's dialog keeps for focus rings around its body
/// (`FOCUS_RING_WIDTH` in `gpui-component`, not exported): a negative margin
/// on the body's box, taken back by the same padding on its scroll content.
const FOCUS_RING_ROOM: f32 = 3.;

/// Kind of modal dialog currently open or queued.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::frontend) enum ModalKind {
    Confirm,
    End,
    EndTree,
    Priority,
    Suspend,
    RestartExplorer,
    Debug,
    SignOut,
    CloseConnection,
    DeleteService,
    DeleteStartup,
    Task,
    TaskDanger,
    FileLock,
    Inspector,
    CloseHandle,
    HandleRules,
    HandleRule,
    Columns,
    Visibility,
    Featured,
    Note,
    Update,
    License,
    Notices,
    Shortcuts,
    HistoryRange,
    Onboarding,
    WhatsNew,
    Fonts,
    HideTray,
    PortableCleanup,
    HardwareSupport,
    CloseQuit,
    CorePicker,
}

impl ModalKind {
    /// Parses a wire/test-control dialog kind string into a `ModalKind`.
    pub(in crate::frontend) fn parse(kind: &str) -> Option<Self> {
        match kind {
            "confirm" => Some(Self::Confirm),
            "end" => Some(Self::End),
            "endTree" => Some(Self::EndTree),
            "priority" => Some(Self::Priority),
            "suspend" => Some(Self::Suspend),
            "restartExplorer" => Some(Self::RestartExplorer),
            "debug" => Some(Self::Debug),
            "signOut" => Some(Self::SignOut),
            "closeConnection" => Some(Self::CloseConnection),
            "deleteService" => Some(Self::DeleteService),
            "deleteStartup" => Some(Self::DeleteStartup),
            "task" => Some(Self::Task),
            "taskDanger" => Some(Self::TaskDanger),
            "filelock" => Some(Self::FileLock),
            "inspector" => Some(Self::Inspector),
            "closeHandle" => Some(Self::CloseHandle),
            "handleRules" => Some(Self::HandleRules),
            "handleRule" => Some(Self::HandleRule),
            "columns" => Some(Self::Columns),
            "visibility" => Some(Self::Visibility),
            "featured" => Some(Self::Featured),
            "note" => Some(Self::Note),
            "update" => Some(Self::Update),
            "license" => Some(Self::License),
            "notices" => Some(Self::Notices),
            "shortcuts" => Some(Self::Shortcuts),
            "historyRange" => Some(Self::HistoryRange),
            "onboarding" => Some(Self::Onboarding),
            "whatsnew" => Some(Self::WhatsNew),
            "fonts" => Some(Self::Fonts),
            "hideTray" => Some(Self::HideTray),
            "portableCleanup" => Some(Self::PortableCleanup),
            "hardwareSupport" => Some(Self::HardwareSupport),
            "closeQuit" => Some(Self::CloseQuit),
            "corePicker" => Some(Self::CorePicker),
            _ => None,
        }
    }

    /// Wire / protocol name of this modal kind.
    pub(in crate::frontend) const fn as_str(self) -> &'static str {
        match self {
            Self::Confirm => "confirm",
            Self::End => "end",
            Self::EndTree => "endTree",
            Self::Priority => "priority",
            Self::Suspend => "suspend",
            Self::RestartExplorer => "restartExplorer",
            Self::Debug => "debug",
            Self::SignOut => "signOut",
            Self::CloseConnection => "closeConnection",
            Self::DeleteService => "deleteService",
            Self::DeleteStartup => "deleteStartup",
            Self::Task => "task",
            Self::TaskDanger => "taskDanger",
            Self::FileLock => "filelock",
            Self::Inspector => "inspector",
            Self::CloseHandle => "closeHandle",
            Self::HandleRules => "handleRules",
            Self::HandleRule => "handleRule",
            Self::Columns => "columns",
            Self::Visibility => "visibility",
            Self::Featured => "featured",
            Self::Note => "note",
            Self::Update => "update",
            Self::License => "license",
            Self::Notices => "notices",
            Self::Shortcuts => "shortcuts",
            Self::HistoryRange => "historyRange",
            Self::Onboarding => "onboarding",
            Self::WhatsNew => "whatsnew",
            Self::Fonts => "fonts",
            Self::HideTray => "hideTray",
            Self::PortableCleanup => "portableCleanup",
            Self::HardwareSupport => "hardwareSupport",
            Self::CloseQuit => "closeQuit",
            Self::CorePicker => "corePicker",
        }
    }

    /// Dialogs that open over whatever is already open rather than replacing it.
    pub(super) const fn stacks(self) -> bool {
        matches!(
            self,
            Self::Confirm
                | Self::CloseHandle
                | Self::HandleRules
                | Self::HandleRule
                | Self::End
                | Self::EndTree
                | Self::RestartExplorer
                | Self::SignOut
                | Self::CloseConnection
                | Self::DeleteService
                | Self::DeleteStartup
                | Self::Priority
                | Self::TaskDanger
                // Closing the window asks over whatever was in progress,
                // which cancelling returns to.
                | Self::CloseQuit
        )
    }
}

impl serde::Serialize for ModalKind {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

/// What confirming a generic confirmation does.
#[derive(Clone)]
pub(in crate::frontend) struct Ask {
    pub label: String,
    pub danger: bool,
    pub then: Handler,
    /// Optional secondary action shown at the leading side of the footer
    /// (for example, opening the installer download page from a portable warning).
    pub alt: Option<(String, Handler)>,
}

#[derive(Clone)]
pub(in crate::frontend) struct Modal {
    pub id: u64,
    pub kind: ModalKind,
    pub args: Value,
    pub title: String,
    pub body: String,
    pub error: Option<String>,
    pub ask: Option<Ask>,
    /// The dialog's own focus target, focused when it opens.
    pub shell: Option<FocusHandle>,
}

/// Where a shown dialog sits and how tall it is drawn (`Desktop::surface`).
/// Reader dialogs stay centred as content arrives. Forms keep their initial
/// top edge while easing to the new height. Their bodies scroll at the limit.
#[derive(Clone)]
pub(in crate::frontend) struct DialogFrame {
    /// The top edge in the window.
    top: Pixels,
    /// The viewport height `top` was centred in: a resized window centres it again.
    viewport: Pixels,
    /// The drawn height eases from `from` to `to`, starting at `since`.
    from: Pixels,
    to: Pixels,
    since: Instant,
    /// How long the height eased as last drawn: none under reduced motion,
    /// nor while a release folds (`dialog_follow`).
    length: Duration,
    /// What the body is held to so that it cannot scroll: the room the drawn
    /// height leaves it. `None` once its content is taller than the dialog
    /// can grow and the height has settled; then the body scrolls.
    clip: Option<Pixels>,
    scroll: ScrollHandle,
}

#[derive(Clone, Copy)]
struct DialogLayout {
    viewport: Pixels,
    edge: Pixels,
    limit: Pixels,
    centered: bool,
}

impl DialogFrame {
    /// The drawn height at `now`, easing over `length` on the Fluent move curve.
    fn height(&self, now: Instant, length: Duration) -> Pixels {
        let t = now.saturating_duration_since(self.since).as_secs_f32() / length.as_secs_f32();
        if t >= 1. || length.is_zero() {
            self.to
        } else {
            self.from + (self.to - self.from) * theme::ease_move(t)
        }
    }

    /// Whether the height has come to `to`, easing as it was last drawn: at
    /// once under reduced motion (test only, `dialog.settled`).
    fn settled(&self, now: Instant) -> bool {
        self.height(now, self.length) == self.to
    }

    fn place(
        &mut self,
        natural: Pixels,
        layout: DialogLayout,
        now: Instant,
        length: Duration,
    ) -> (Pixels, Pixels) {
        let DialogLayout {
            viewport,
            edge,
            limit,
            centered,
        } = layout;
        if self.viewport != viewport {
            let fits = natural.min((viewport - edge * 2.).max(px(0.))).min(limit);
            self.top = ((viewport - fits) / 2.).max(edge);
            self.viewport = viewport;
            self.from = fits;
            self.to = fits;
        }
        let cap = if centered {
            viewport - edge * 2.
        } else {
            viewport - self.top - edge
        }
        .min(limit)
        .max(px(0.));
        let target = natural.min(cap);
        if target != self.to {
            self.from = self.height(now, length);
            self.to = target;
            self.since = now;
        }
        self.length = length;
        let height = self.height(now, length);
        if centered {
            self.top = ((viewport - height) / 2.).max(edge);
        }
        (height, cap)
    }
}

impl Desktop {
    /// Puts a dialog on screen, over the ones open; returns its id.
    pub(super) fn present(
        &mut self,
        mut modal: Modal,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> u64 {
        // A dialog still fading out goes at once rather than end up under this one.
        if let Some((id, _, _)) = self.overlay.dialog_leaving {
            self.finish_leaving(id, window, cx);
        }
        self.overlay.modal_seq += 1;
        let id = self.overlay.modal_seq;
        modal.id = id;
        // The primary control takes the focus, as the interface's buttons did.
        let primary = self.focus_for(&format!("modal-{id}-primary"), cx);
        if let Some(top) = self.overlay.modal.take() {
            self.overlay.below.push(top);
        }
        let owner = cx.entity().downgrade();
        window.open_dialog(cx, move |dialog, window, cx| {
            if let Some(owner) = owner.upgrade() {
                owner.update(cx, |this, cx| this.dialog_view(id, dialog, window, cx))
            } else {
                dialog
            }
        });
        modal.shell = window.focused(cx);
        if !matches!(
            modal.kind,
            ModalKind::Task | ModalKind::Note | ModalKind::Featured
        ) {
            primary.focus(window, cx);
        }
        self.overlay.modal = Some(modal);
        window.refresh();
        id
    }

    /// Escape, a click outside, or a close button: the top layer goes.
    pub(in crate::frontend) fn close_overlay(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.overlay.popup.is_some() || self.select_in(window) {
            self.close_menu(window, cx);
            self.close_select();
            window.refresh();
            return;
        }
        if self
            .overlay
            .modal
            .as_ref()
            .is_some_and(|modal| modal.kind == ModalKind::CloseHandle && !self.may_close(modal.id))
        {
            return;
        }
        self.begin_leaving(false, window, cx);
    }

    /// The top dialog recedes and fades out (`presence`, with the scrim when
    /// it is the last one) and closes when that ends; at once under reduced motion.
    pub(super) fn begin_leaving(
        &mut self,
        cancelled: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(id) = self.overlay.modal.as_ref().map(|m| m.id) else {
            self.nav.focus.focus(window, cx);
            return;
        };
        if self.overlay.dialog_leaving.is_some() {
            return;
        }
        self.overlay.dialog_leaving = Some((id, Instant::now(), cancelled));
        let shown = self.overlay.dialog_shown.borrow().contains_key(&id);
        // A measuring (still transparent) dialog has no fade clock to finish.
        if cx.reduce_motion() || !shown {
            self.finish_leaving(id, window, cx);
            return;
        }
        if self.overlay.below.is_empty() {
            self.overlay.scrim.start_exit(Instant::now());
            self.notify_scrim(cx);
        }
        window.refresh();
        cx.notify();
    }

    /// Closes the dialog that was fading out.
    fn finish_leaving(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some((leaving, _, cancelled)) = self.overlay.dialog_leaving else {
            return;
        };
        if leaving != id {
            return;
        }
        self.overlay.dialog_leaving = None;
        self.forget_dialog(id);
        if let Some(closed) = self.overlay.modal.take() {
            window.close_dialog(cx);
            self.overlay.modal = self.overlay.below.pop();
            self.after_close(closed, cancelled, window, cx);
        }
        self.restore_after_last_dialog(window, cx);
        window.refresh();
        cx.notify();
    }

    fn restore_after_last_dialog(&self, window: &mut Window, cx: &mut Context<Self>) {
        if self.overlay.modal.is_none() {
            self.overlay
                .scrim
                .remove_panel(Instant::now(), cx.reduce_motion());
            self.notify_scrim(cx);
            self.nav.focus.focus(window, cx);
        }
    }

    fn notify_scrim(&self, cx: &mut Context<Self>) {
        if let Some(scrim) = &self.overlay.scrim_view {
            scrim.update(cx, |_, cx| cx.notify());
        }
    }

    pub(super) fn close_all_modals(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.overlay.modal.is_none() {
            return;
        }
        self.overlay.dialog_leaving = None;
        window.close_all_dialogs(cx);
        let closed = self
            .overlay
            .modal
            .take()
            .into_iter()
            .chain(self.overlay.below.drain(..));
        for modal in closed.collect::<Vec<_>>() {
            if modal.kind == ModalKind::CloseHandle {
                self.release_handle_close(&modal, window, cx);
            }
            if modal.kind == ModalKind::Inspector {
                self.release_inspection();
            }
            if modal.kind == ModalKind::HistoryRange {
                self.history_picker_closed();
            }
            if modal.kind == ModalKind::CorePicker {
                self.overlay.core_picker = None;
            }
            self.forget_dialog(modal.id);
        }
    }

    /// The dialog closed itself (Escape or a press outside it).
    fn modal_closed(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        if self
            .overlay
            .dialog_leaving
            .is_some_and(|(leaving, _, _)| leaving == id)
        {
            self.overlay.dialog_leaving = None;
        }
        self.forget_dialog(id);
        if self.overlay.modal.as_ref().is_some_and(|m| m.id == id) {
            let closed = self.overlay.modal.take();
            self.overlay.modal = self.overlay.below.pop();
            if let Some(closed) = closed {
                self.after_close(closed, true, window, cx);
            }
        } else {
            self.overlay.below.retain(|m| m.id != id);
        }
        self.restore_after_last_dialog(window, cx);
        cx.notify();
    }

    fn after_close(
        &mut self,
        closed: Modal,
        cancelled: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if closed.kind == ModalKind::CloseHandle {
            self.release_handle_close(&closed, window, cx);
        }
        if closed.kind == ModalKind::Onboarding && cancelled {
            self.request(
                crate::app_command::AppCommand::CompleteOnboarding {
                    version: welcome::configuration()["onboardingVersion"]
                        .as_u64()
                        .unwrap_or(0) as u32,
                },
                Some(Answer::Settings),
                crate::app_command::RequestMeta::default(),
                window,
                cx,
            );
        }
        if matches!(closed.kind, ModalKind::Task | ModalKind::Columns) {
            self.overlay.input_subscriptions.clear();
            if closed.kind == ModalKind::Task {
                self.overlay.forms.remove("taskPassword");
                self.overlay.forms.remove("taskUser");
            }
        }
        if closed.kind == ModalKind::CorePicker {
            self.overlay.core_picker = None;
        }
        if closed.kind == ModalKind::HistoryRange {
            self.history_picker_closed();
        }
        if closed.kind == ModalKind::Inspector {
            self.release_inspection();
        }
        if !self
            .overlay
            .modal
            .iter()
            .chain(&self.overlay.below)
            .any(|m| m.kind == ModalKind::Onboarding)
            && !self.overlay.queued.is_empty()
        {
            let queued = std::mem::take(&mut self.overlay.queued);
            let owner = cx.entity().downgrade();
            window.defer(cx, move |window, cx| {
                let _ = owner.update(cx, |this, cx| {
                    for (kind, args) in queued {
                        this.open_dialog(kind.as_str(), args, window, cx);
                    }
                });
            });
        }
        window.refresh();
    }

    pub(super) fn find_modal(&self, id: u64) -> Option<&Modal> {
        self.overlay
            .modal
            .iter()
            .chain(self.overlay.below.iter())
            .find(|m| m.id == id)
    }

    /// Whether the dialog may close now (not while it runs something).
    fn may_close(&self, id: u64) -> bool {
        let Some(modal) = self.find_modal(id) else {
            return true;
        };
        match modal.kind {
            ModalKind::CloseHandle => {
                !(boolean(&modal.args, "submitted") && self.awaits(&Answer::HandleClose))
            }
            ModalKind::Task => {
                !self.overlay.busy.contains("task") && !self.overlay.busy.contains("pick")
            }
            ModalKind::Update => {
                !self.overlay.busy.contains("install")
                    && !matches!(
                        self.held.updates.get().map(|status| status.state),
                        Some(crate::updater::UpdatePhase::Installing)
                    )
            }
            _ => true,
        }
    }

    /// Wraps a dialog's footer (slot 1) to measure it.
    pub(in crate::frontend) fn measure(&self, id: u64, slot: u8) -> Div {
        let parts = self.overlay.dialog_parts.clone();
        div()
            .flex()
            .flex_col()
            .on_prepaint(move |bounds, window, cx| {
                note_part(
                    &parts,
                    (id, slot),
                    bounds.top(),
                    bounds.size.height,
                    window,
                    cx,
                )
            })
    }

    /// A dialog's body (slot 0). Its content is laid out at its own height
    /// (block flow, so nothing in it shrinks) and measured, while the body is
    /// held to the room the dialog's drawn height leaves it
    /// (`DialogFrame::clip`): content that fits, or that the dialog is still
    /// easing toward, never makes it scroll.
    pub(in crate::frontend) fn dialog_body(&self, id: u64) -> Stateful<Div> {
        let parts = self.overlay.dialog_parts.clone();
        let (clip, scrollable, scroll) = self
            .overlay
            .dialog_frames
            .borrow()
            .get(&id)
            .map(|frame| (frame.clip, frame.clip.is_none(), frame.scroll.clone()))
            .unwrap_or_else(|| (None, false, ScrollHandle::new()));
        let measured_scroll = scroll.clone();
        div()
            .on_children_prepainted(move |_, window, cx| {
                // Tracked scrollers store child bounds on the handle instead
                // of passing them to this listener. Skip the scrollbar overlay.
                let children = (1..measured_scroll.children_count())
                    .filter_map(|index| measured_scroll.bounds_for_item(index))
                    .collect::<Vec<_>>();
                let top = children.iter().map(|c| c.top()).reduce(|a, b| a.min(b));
                let bottom = children.iter().map(|c| c.bottom()).reduce(|a, b| a.max(b));
                if let Some((top, bottom)) = top.zip(bottom) {
                    note_part(&parts, (id, 0), top, bottom - top, window, cx);
                }
            })
            .id(("dialog-body", id))
            .relative()
            .track_scroll(&scroll)
            .when_some(clip, |d, height| d.h(height))
            // Fill the actual space between the snapped border and footer.
            // An independently rounded height can overflow the component's
            // outer scroller by one device pixel, which captures the wheel.
            // Placed absolutely, the body is not moved by that content's
            // padding, so it gives up the focus-ring room itself; it would
            // otherwise reach that far past the border and the footer.
            .when(scrollable, |d| {
                d.absolute()
                    .left_0()
                    .right_0()
                    .top(px(FOCUS_RING_ROOM))
                    .bottom(px(FOCUS_RING_ROOM))
                    .overflow_y_scroll()
            })
            .when(!scrollable, |d| d.overflow_hidden())
            // The measurement above skips the first child in both cases.
            .child(if scrollable {
                scrollbar::scrollbar(
                    format!("dialog-{id}-scrollbar"),
                    &scroll,
                    self.nav.palette.dark,
                )
                .into_any_element()
            } else {
                div().absolute().size_0().into_any_element()
            })
    }

    /// Scrolls a dialog's body to its end on the next frame, when the body
    /// scrolls, so that a message the dialog shows last is in view. A body
    /// that fits, or that is still easing to a new height, is left as it is.
    pub(super) fn scroll_dialog_to_end(&self, id: u64) {
        if let Some(frame) = self.overlay.dialog_frames.borrow().get(&id)
            && frame.clip.is_none()
        {
            frame.scroll.scroll_to_bottom();
        }
    }

    /// Scrolls a dialog's body at once so that `bounds`, where an element of
    /// it was last drawn, is in its middle as far as it scrolls (test only,
    /// `reveal`). A body that fits is left as it is; false for a dialog with
    /// no body drawn.
    pub(in crate::frontend) fn reveal_in_dialog(&self, id: u64, bounds: Bounds<Pixels>) -> bool {
        let frames = self.overlay.dialog_frames.borrow();
        let Some(frame) = frames.get(&id) else {
            return false;
        };
        if frame.clip.is_none() {
            let handle = &frame.scroll;
            let target = (handle.offset().y - (bounds.center().y - handle.bounds().center().y))
                .max(-handle.max_offset().y)
                .min(px(0.));
            handle.set_offset(point(handle.offset().x, target));
        }
        true
    }

    /// Drops what was kept for a dialog that closed.
    pub(super) fn forget_dialog(&self, id: u64) {
        self.overlay
            .support_preview
            .borrow_mut()
            .take_if(|preview| preview.id == id);
        // A card the pointer was on as it closed is not lit when it reopens.
        self.overlay.release_hover.take();
        self.overlay.dialog_shown.borrow_mut().remove(&id);
        self.overlay.dialog_frames.borrow_mut().remove(&id);
        let mut parts = self.overlay.dialog_parts.borrow_mut();
        parts.remove(&(id, 0));
        parts.remove(&(id, 1));
        drop(parts);
        let prefix = format!("modal-{id}-");
        let mut focus = self.nav.widget_focus.borrow_mut();
        focus.retain(|key, _| !key.as_ref().starts_with(&prefix));
        let focus_len = focus.len();
        if focus.capacity() > focus_len.saturating_mul(2).max(32) {
            focus.shrink_to(focus_len.max(16));
        }
        drop(focus);
        let mut anchors = self.nav.anchors.borrow_mut();
        anchors.retain(|key, _| !key.as_ref().starts_with(&prefix));
        let anchors_len = anchors.len();
        if anchors.capacity() > anchors_len.saturating_mul(2).max(64) {
            anchors.shrink_to(anchors_len.max(32));
        }
    }

    pub(in crate::frontend) fn dialog_test_state(&self) -> Value {
        let Some(modal) = &self.overlay.modal else {
            return Value::Null;
        };
        let frames = self.overlay.dialog_frames.borrow();
        let frame = frames.get(&modal.id);
        // How far the onboarding's current step scrolls: it should fit.
        let step_scroll = (modal.kind == ModalKind::Onboarding).then(|| {
            let step = modal.args["step"].as_u64().unwrap_or(0);
            let scroll = scrollbar::fresh_handle("onboarding-step", (modal.id << 8) | step);
            f32::from(scroll.max_offset().y)
        });
        json!({"kind":modal.kind,"title":modal.title,"step":modal.args.get("step"),"stepScrollY":step_scroll,"ready":frame.is_some() && self.overlay.dialog_shown.borrow().contains_key(&modal.id),
            "hasError":modal.error.is_some(),
            "cores":self.overlay.core_picker.as_ref().map(|open| open.test_state()),
            "identity":modal.args.get("identity"),
            "allPrivileges":modal.args.get("allPrivileges"),
            "identitySummary":modal.args.get("identitySummary"),
            "failureKind":modal.args["failure"].get("kind"),
            "settled":frame.is_some_and(|frame| frame.settled(Instant::now())),
            "centered":frame.is_some_and(|frame| (f32::from(frame.top+frame.to/2.-frame.viewport/2.)).abs()<0.5),
            "top":frame.map(|frame|f32::from(frame.top)),"height":frame.map(|frame|f32::from(frame.to)),
            "scrollY":frame.map(|frame|f32::from(frame.scroll.offset().y).abs())})
    }

    /// The common dialog surface: width, colours, no close button, and its
    /// entrance and exit (`presence`). It opens centred in the window, as the interface's scrim centred
    /// it. Release readers retain their centre during height transitions;
    /// forms retain their top edge. Bodies scroll at the available-height limit.
    fn surface(
        &self,
        dialog: Dialog,
        id: u64,
        width: f32,
        edge: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Dialog {
        let p = self.nav.palette;
        let measured = {
            let parts = self.overlay.dialog_parts.borrow();
            parts
                .get(&(id, 0))
                .copied()
                .zip(parts.get(&(id, 1)).copied())
        };
        // The frame that first measures the dialog is not presented
        // (`note_part`), so it never shows at the default position and then
        // jumps.
        // The component moves each stacked dialog 16 px lower (undone here) and
        // keeps 16 px from the window's edges; stacked confirmations are
        // centered in the same way as other dialogs.
        let layer = self
            .overlay
            .below
            .iter()
            .position(|m| m.id == id)
            .unwrap_or(self.overlay.below.len());
        let shift = px(16. * layer as f32);
        let dialog = match measured {
            Some((body, footer)) => {
                let viewport = window.viewport_size().height;
                let edge = px(edge);
                // Body, footer and the 1 px border above and below.
                let natural = body + footer + px(2.);
                // The tallest the component draws a dialog at this layer.
                let limit = (viewport - px(32.) - shift).max(px(0.));
                let now = Instant::now();
                let following = self.overlay.dialog_follow.is_some_and(|until| now < until);
                let length = if cx.reduce_motion() || following {
                    Duration::ZERO
                } else {
                    theme::motion_duration()
                };
                let mut frames = self.overlay.dialog_frames.borrow_mut();
                let frame = frames.entry(id).or_insert(DialogFrame {
                    top: edge,
                    viewport: px(-1.),
                    from: natural,
                    to: natural,
                    since: now,
                    length,
                    clip: None,
                    scroll: ScrollHandle::new(),
                });
                let centered = self.find_modal(id).is_some_and(|modal| {
                    matches!(modal.kind, ModalKind::Update | ModalKind::WhatsNew)
                });
                let (height, cap) = frame.place(
                    natural,
                    DialogLayout {
                        viewport,
                        edge,
                        limit,
                        centered,
                    },
                    now,
                    length,
                );
                let target = frame.to;
                let easing = height != frame.to;
                if easing {
                    window.request_animation_frame();
                }
                // 1 px short of the body's room, so that rounding to device
                // pixels never leaves a fraction of a pixel to scroll. Content a
                // few pixels taller than the room fits too: what is cut off is
                // the body's empty bottom padding, not worth a scrollbar.
                frame.clip = (easing || natural <= cap + px(OVERFLOW_TOLERANCE))
                    .then(|| (height - footer - px(3.)).max(px(0.)));
                if let Some(ms) = scrollbar::trace_ms() {
                    println!(
                        "{}",
                        json!({"event":"dialog","ms":ms,"id":id,"top":f32::from(frame.top),
                        "height":f32::from(height),"target":f32::from(target),
                        "natural":f32::from(natural),"clip":frame.clip.map(f32::from)})
                    );
                }
                let top = frame.top;
                drop(frames);
                // The component sets the surface's opacity itself, after our
                // style; a transform in the style scales and fades all of it.
                let pose = self.dialog_pose(id, window, cx);
                dialog
                    .margin_top(top - shift)
                    .h(height)
                    .when_some(pose, |dialog, pose| dialog.paint_transform(pose))
            }
            // The component sets opacity on its surface after refining our
            // style. A paint transform also hides the deferred popup while
            // its first layout is being measured.
            None => dialog.paint_transform(LiveTransformValue::zoom(1., 0.)),
        };
        let owner = cx.entity().downgrade();
        let enter = owner.clone();
        let cancel = owner.clone();
        dialog
            .w(px(width))
            .p_0()
            .gap_0()
            // The interface's 13 px body text; the component's default is larger.
            .text_size(theme::font(13.))
            .bg(widgets::solid(p.flyout))
            .border_color(p.stroke_strong)
            .rounded(px(8.))
            .shadow(widgets::flyout_shadow(p.dark))
            .close_button(false)
            // The entrance, the exit and the scrim (`Scrim`, drawn over the chart
            // layer too) are drawn separately; the backdrop only takes the clicks.
            .entrance(DialogEntrance::None)
            .on_ok(move |_, window, cx| {
                let _ = enter.update(cx, |this, cx| this.dialog_enter(id, window, cx));
                false
            })
            .on_cancel(move |_, window, cx| {
                if let Some(this) = cancel.upgrade()
                    && this.read(cx).may_close(id)
                {
                    window.defer(cx, move |window, cx| {
                        this.update(cx, |this, cx| {
                            match this.overlay.modal.as_ref().filter(|m| m.id == id) {
                                // Escape counts as done, as the interface's close().
                                Some(m) if m.kind == ModalKind::Onboarding => {
                                    this.finish_onboarding(window, cx)
                                }
                                Some(_) => this.begin_leaving(true, window, cx),
                                None => {}
                            }
                        });
                    });
                }
                false
            })
            .on_close(move |_, window, cx| {
                let _ = owner.update(cx, |this, cx| this.modal_closed(id, window, cx));
            })
    }

    /// A shown dialog's pose (`presence::pose`): it grows in from its first
    /// visible frame and recedes while it leaves, closing once faded out.
    /// `None` at rest and under reduced motion: no transform, whole pixels.
    fn dialog_pose(
        &self,
        id: u64,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<LiveTransformValue> {
        let shown = *self
            .overlay
            .dialog_shown
            .borrow_mut()
            .entry(id)
            .or_insert_with(|| {
                let now = Instant::now();
                if self.overlay.scrim.show(now) {
                    self.notify_scrim(cx);
                }
                now
            });
        let now = Instant::now();
        let left = self
            .overlay
            .dialog_leaving
            .filter(|(leaving, ..)| *leaving == id)
            .map(|(_, started, _)| now.saturating_duration_since(started));
        let pose = presence::pose(now.saturating_duration_since(shown), left);
        if pose.gone || (left.is_some() && cx.reduce_motion()) {
            cx.defer_in(window, move |this, window, cx| {
                this.finish_leaving(id, window, cx)
            });
            return Some(LiveTransformValue::zoom(1., 0.));
        }
        if cx.reduce_motion() {
            return None;
        }
        if !pose.settled {
            window.request_animation_frame();
        }
        (!pose.settled).then_some(pose.value)
    }

    /// A dialog's title in `theme::display_font()`.
    pub(in crate::frontend) fn dialog_title(&self, title: impl Into<SharedString>) -> Div {
        div()
            .font_family(theme::display_font())
            .text_size(theme::font(20.))
            .font_weight(theme::LABEL_WEIGHT)
            .text_color(self.nav.palette.ink)
            .child(title.into())
    }

    /// The dialog footer strip: a top `Palette::stroke` border on `Palette::layer`.
    pub(in crate::frontend) fn dialog_footer(&self) -> Div {
        div()
            .flex()
            .items_center()
            .justify_end()
            .gap(px(8.))
            .px(px(24.))
            .py(px(16.))
            .border_t_1()
            .border_color(self.nav.palette.stroke)
            .bg(self.nav.palette.layer)
            .rounded_b(px(8.))
    }

    pub(in crate::frontend) fn primary_focus(&self, id: u64, cx: &App) -> FocusHandle {
        self.focus_for(&format!("modal-{id}-primary"), cx)
    }

    /// A close button for read-only dialogs (accent, focused).
    pub(super) fn close_button(&self, id: u64, cx: &mut Context<Self>) -> AnyElement {
        self.btn(
            format!("modal-{id}-close"),
            label("common.close"),
            None,
            Tone::Accent,
        )
        .min_w(px(96.))
        .track_focus(&self.primary_focus(id, cx))
        .on_click(cx.listener(|this, _, window, cx| this.close_overlay(window, cx)))
        .into_any_element()
    }

    pub(in crate::frontend) fn dialog_view(
        &mut self,
        id: u64,
        dialog: Dialog,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Dialog {
        let Some(modal) = self.find_modal(id).cloned() else {
            return dialog;
        };
        // How far each dialog stays from the window's top and bottom edges
        // (the interface's `max-height`/`height` margins; 16 px by default).
        match modal.kind {
            ModalKind::Onboarding => {
                // Only its own buttons and Escape close the onboarding.
                let dialog = self
                    .surface(dialog, id, 580., 16., window, cx)
                    .overlay_closable(false);
                self.onboarding_dialog(dialog, &modal, window, cx)
            }
            ModalKind::Shortcuts => {
                let dialog = self.surface(dialog, id, 780., 24., window, cx);
                self.shortcuts_dialog(dialog, id, cx)
            }
            ModalKind::Columns => {
                let dialog = self
                    .surface(dialog, id, 900., 16., window, cx)
                    .overlay_closable(false);
                self.process_columns_dialog(dialog, &modal, window, cx)
            }
            ModalKind::License | ModalKind::Notices => {
                let dialog = self.surface(dialog, id, 720., 16., window, cx);
                self.document_dialog(dialog, &modal, cx)
            }
            ModalKind::Task => {
                let dialog = self
                    .surface(dialog, id, 540., 20., window, cx)
                    .bg(widgets::solid(theme::token(
                        "window-bg",
                        self.nav.palette.dark,
                    )));
                self.task_dialog(dialog, &modal, window, cx)
            }
            ModalKind::TaskDanger => {
                let dialog = self.surface(dialog, id, 480., 20., window, cx);
                self.task_danger_dialog(dialog, &modal, cx)
            }
            ModalKind::FileLock => {
                let dialog = self.surface(dialog, id, 620., 16., window, cx);
                self.filelock_dialog(dialog, &modal, window, cx)
            }
            ModalKind::Inspector => {
                let dialog = self.surface(dialog, id, 960., 16., window, cx);
                self.inspector_dialog(dialog, &modal, window, cx)
            }
            ModalKind::CloseHandle => {
                // Overlay presses bypass on_cancel in the component. Keep this
                // destructive flow explicit, including while its body resizes.
                let dialog = self
                    .surface(dialog, id, 620., 16., window, cx)
                    .overlay_closable(false);
                self.handle_close_dialog(dialog, &modal, cx)
            }
            ModalKind::HandleRules => {
                let dialog = self
                    .surface(dialog, id, 760., 16., window, cx)
                    .overlay_closable(false);
                self.handle_rules_dialog(dialog, &modal, window, cx)
            }
            ModalKind::HandleRule => {
                let dialog = self
                    .surface(dialog, id, 700., 16., window, cx)
                    .overlay_closable(false);
                self.handle_rule_dialog(dialog, &modal, window, cx)
            }
            ModalKind::Update | ModalKind::WhatsNew => {
                let dialog = self.surface(dialog, id, 620., 32., window, cx);
                self.update_dialog(dialog, &modal, window, cx)
            }
            ModalKind::Note => {
                let dialog = self.surface(dialog, id, 420., 16., window, cx);
                self.note_dialog(dialog, &modal, window, cx)
            }
            ModalKind::HistoryRange => {
                let width = self.history_range_width();
                let dialog = self.surface(dialog, id, width, 16., window, cx);
                self.history_range_dialog(dialog, &modal, window, cx)
            }
            ModalKind::Visibility => {
                let dialog = self.surface(dialog, id, 580., 16., window, cx);
                self.visibility_dialog(dialog, &modal, window, cx)
            }
            ModalKind::Featured => {
                let dialog = self.surface(dialog, id, 640., 16., window, cx);
                self.featured_dialog(dialog, &modal, window, cx)
            }
            ModalKind::Fonts => {
                let dialog = self.surface(dialog, id, 640., 16., window, cx);
                self.font_dialog(dialog, &modal, window, cx)
            }
            ModalKind::HideTray => {
                let dialog = self.surface(dialog, id, 480., 16., window, cx);
                self.hide_tray_dialog(dialog, &modal, cx)
            }
            ModalKind::CloseQuit => {
                let dialog = self.surface(dialog, id, 480., 16., window, cx);
                self.close_quit_dialog(dialog, &modal, cx)
            }
            ModalKind::CorePicker => {
                let dialog = self.surface(dialog, id, 760., 16., window, cx);
                self.core_picker_dialog(dialog, &modal, window, cx)
            }
            ModalKind::PortableCleanup => {
                let dialog = self.surface(dialog, id, 520., 16., window, cx);
                self.portable_cleanup_dialog(dialog, &modal, window, cx)
            }
            ModalKind::HardwareSupport => {
                let dialog = self.surface(dialog, id, 640., 16., window, cx);
                self.support_report_dialog(dialog, &modal, cx)
            }
            _ => {
                let dialog = self.surface(dialog, id, 420., 16., window, cx);
                self.confirm_view(dialog, &modal, cx)
            }
        }
    }
}

/// Keeps a dialog part's measured height (`Desktop::surface` sizes the dialog
/// from it); a change draws the window again.
fn note_part(
    parts: &RefCell<HashMap<(u64, u8), Pixels>>,
    key: (u64, u8),
    top: Pixels,
    height: Pixels,
    window: &mut Window,
    cx: &mut App,
) {
    if let Some(ms) = scrollbar::trace_ms() {
        println!(
            "{}",
            json!({"event":"dialogPart","ms":ms,"id":key.0,"slot":key.1,
            "y":f32::from(top),"h":f32::from(height)})
        );
    }
    let previous = parts.borrow().get(&key).copied();
    if previous.is_none_or(|previous| part_height_changed(previous, height, window.scale_factor()))
    {
        // Keep the previous scene on screen while the transparent panel is
        // measured. The next layout paints its first positioned frame.
        if previous.is_none() {
            window.defer_presentation_until_layout();
        }
        parts.borrow_mut().insert(key, height);
        window.defer(cx, |window, _| window.refresh());
    }
}

fn part_height_changed(previous: Pixels, measured: Pixels, scale: f32) -> bool {
    crate::frontend::state::measurement_changed(previous, measured, scale)
}

#[cfg(test)]
mod frame_tests {
    use super::{DialogFrame, DialogLayout, part_height_changed};
    use gpui_kit::gpui::{ScrollHandle, px};
    use std::time::{Duration, Instant};

    fn frame(now: Instant) -> DialogFrame {
        DialogFrame {
            top: px(0.),
            viewport: px(-1.),
            from: px(0.),
            to: px(0.),
            since: now,
            length: Duration::ZERO,
            clip: None,
            scroll: ScrollHandle::new(),
        }
    }

    #[test]
    fn a_height_drawn_without_easing_is_settled_at_once() {
        let now = Instant::now();
        let motion = Duration::from_millis(167);
        let layout = DialogLayout {
            viewport: px(900.),
            edge: px(32.),
            limit: px(868.),
            centered: false,
        };
        let mut frame = frame(now);
        frame.place(px(240.), layout, now, Duration::ZERO);
        // Under reduced motion the new height is drawn at once.
        let (height, _) = frame.place(px(300.), layout, now, Duration::ZERO);
        assert_eq!(height, px(300.));
        assert!(frame.settled(now));
        // Eased, it settles once the easing has run.
        frame.place(px(360.), layout, now, motion);
        assert!(!frame.settled(now + Duration::from_millis(100)));
        assert!(frame.settled(now + motion));
    }

    #[test]
    fn fractional_scale_roundoff_does_not_restart_dialog_layout() {
        for scale in [1., 1.25, 1.5, 1.75, 2.25, 3.] {
            let before = px(435.7143);
            let after = px(f32::from(before) + 0.000_06);
            assert!(!part_height_changed(before, after, scale));
            assert!(!part_height_changed(after, before, scale));
            assert!(part_height_changed(
                before,
                before + px(0.25 / scale),
                scale
            ));
            assert!(part_height_changed(
                before,
                before - px(0.25 / scale),
                scale
            ));
        }
    }

    #[test]
    fn asynchronous_release_content_stays_centered_while_growing_and_shrinking() {
        let now = Instant::now();
        let motion = Duration::from_millis(200);
        let layout = DialogLayout {
            viewport: px(900.),
            edge: px(32.),
            limit: px(868.),
            centered: true,
        };
        let mut frame = frame(now);
        frame.place(px(240.), layout, now, motion);
        assert_eq!(frame.top, px(330.));
        frame.place(px(1800.), layout, now, motion);
        for ms in [0, 50, 100, 200] {
            let (height, _) =
                frame.place(px(1800.), layout, now + Duration::from_millis(ms), motion);
            assert!((f32::from(frame.top + height / 2.) - 450.).abs() < 0.01);
        }
        assert_eq!(frame.top, px(32.));
        assert_eq!(frame.to, px(836.));
        let (height, _) = frame.place(
            px(240.),
            layout,
            now + Duration::from_secs(1),
            Duration::ZERO,
        );
        assert_eq!(frame.top + height / 2., px(450.));
    }

    #[test]
    fn forms_keep_their_top_anchor_and_resize_recenters_them() {
        let now = Instant::now();
        let layout = DialogLayout {
            viewport: px(900.),
            edge: px(32.),
            limit: px(868.),
            centered: false,
        };
        let mut frame = frame(now);
        frame.place(px(240.), layout, now, Duration::ZERO);
        frame.place(px(1800.), layout, now, Duration::ZERO);
        assert_eq!(frame.top, px(330.));
        assert_eq!(frame.to, px(538.));
        frame.place(
            px(240.),
            DialogLayout {
                viewport: px(800.),
                ..layout
            },
            now,
            Duration::ZERO,
        );
        assert_eq!(frame.top, px(280.));
    }
}
