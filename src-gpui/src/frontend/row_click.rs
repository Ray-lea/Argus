//! Remember a possible double click independently of the pane's visibility.
use super::*;

// Without animation a close cannot reverse in flight. Coalesce a fast
// pair before snapping the pane shut, even on a long system interval.
const SNAP_GRACE: Duration = Duration::from_millis(100);

pub(super) struct DetailsHold {
    key: String,
    origin: Point<Pixels>,
    distance: Size<Pixels>,
    defer_snap: bool,
    timer: Task<()>,
}

impl DetailsHold {
    fn contains(&self, position: Point<Pixels>) -> bool {
        let delta = position - self.origin;
        delta.x.abs() <= self.distance.width && delta.y.abs() <= self.distance.height
    }
}

impl Desktop {
    pub(super) fn details_focus(&self) -> Option<&str> {
        self.process
            .selected
            .get(&self.nav.page)
            .map(String::as_str)
            .filter(|key| !key.is_empty())
    }

    /// An animated pane starts closing as soon as the selection is gone.
    pub(super) fn details_visible_key(&self) -> Option<&str> {
        self.details_focus()
            .or_else(|| {
                self.process
                    .details_hold
                    .as_ref()
                    .filter(|hold| hold.defer_snap)
                    .map(|hold| hold.key.as_str())
            })
            .filter(|key| self.nav.page != Page::Events || self.event_for_key(key).is_some())
    }

    /// Presentation only. Selection, shortcuts and batch commands always
    /// use the actual selection, even while the previous pane is visible.
    pub(super) fn details_target(&self) -> Option<&str> {
        self.details_focus().or_else(|| {
            self.process
                .details_hold
                .as_ref()
                .map(|hold| hold.key.as_str())
        })
    }

    pub(super) fn click_selected(
        &mut self,
        row: &Row,
        event: &ClickEvent,
        pressed: Option<Instant>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        // The table folds a process or opens an event on the second click. Its click
        // count already accounts for both timing and pointer position.
        if event.click_count().is_multiple_of(2) {
            return;
        }
        let shown = self.details_shown();
        let keep_pane =
            (row.expandable || self.nav.page == Page::Events) && shown && !event.is_keyboard();
        if shown && self.details_panel().mode != DetailsMode::Open {
            // Keep the outgoing row on screen through the slide, even
            // after the pointer leaves the double-click area.
            self.process.closing_details = Some(row.key.clone());
        }
        self.process.selected.remove(&self.nav.page);
        if self.nav.page == Page::Processes {
            self.end_picks(None);
        }
        if keep_pane {
            let (origin, elapsed) = match event {
                ClickEvent::Mouse(mouse) => (
                    mouse.down.position,
                    pressed.map_or(Duration::ZERO, |at| at.elapsed()),
                ),
                _ => (event.position(), Duration::ZERO),
            };
            let remaining = crate::platform::double_click_time().saturating_sub(elapsed);
            let (x, y) = crate::platform::double_click_distance();
            let scale = window.scale_factor();
            let distance = size(px(x as f32 / scale), px(y as f32 / scale));
            if !remaining.is_zero() {
                let defer_snap =
                    cx.reduce_motion() && self.details_panel().mode != DetailsMode::Open;
                let until = Instant::now() + remaining;
                let timer = cx.spawn(async move |this, cx| {
                    if defer_snap && remaining > SNAP_GRACE {
                        cx.background_executor().timer(SNAP_GRACE).await;
                        let _ = this.update(cx, |this, cx| {
                            if let Some(hold) = &mut this.process.details_hold {
                                hold.defer_snap = false;
                                this.sync_extra_counters(false);
                                cx.notify();
                            }
                        });
                    }
                    cx.background_executor()
                        .timer(until.saturating_duration_since(Instant::now()))
                        .await;
                    let _ = this.update(cx, |this, cx| {
                        if let Some(hold) = this.process.details_hold.take() {
                            hold.timer.detach();
                            this.sync_extra_counters(false);
                            cx.notify();
                        }
                    });
                });
                self.process.details_hold = Some(DetailsHold {
                    key: row.key.clone(),
                    origin,
                    distance,
                    defer_snap,
                    timer,
                });
                self.details_pointer_moved(event.position(), cx);
            }
        }
        self.sync_extra_counters(false);
        cx.notify();
    }

    pub(super) fn details_pointer_moved(
        &mut self,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        if self
            .process
            .details_hold
            .as_ref()
            .is_some_and(|hold| !hold.contains(position))
        {
            self.release_details(cx);
        }
    }

    pub(super) fn release_details(&mut self, cx: &mut Context<Self>) {
        if self.process.details_hold.take().is_some() {
            self.sync_extra_counters(false);
            cx.notify();
        }
    }

    /// Windows counts presses, not releases. A held second press must
    /// prevent the timer from closing the pane before the fold on release.
    pub(super) fn details_second_press(&mut self, event: &MouseDownEvent, cx: &mut Context<Self>) {
        let Some(hold) = self.process.details_hold.take() else {
            return;
        };
        if event.button == MouseButton::Left
            && event.click_count.is_multiple_of(2)
            && !event.modifiers.control
            && !event.modifiers.shift
            && hold.contains(event.position)
            && let Some(index) = self.process.rows.iter().position(|row| row.key == hold.key)
            && self
                .row_bounds(index, cx)
                .is_some_and(|bounds| bounds.contains(&event.position))
        {
            if self.nav.page == Page::Processes {
                self.end_picks(Some(&hold.key));
            }
            self.process.selected.insert(self.nav.page, hold.key);
        }
        self.sync_extra_counters(false);
        cx.notify();
    }
}
