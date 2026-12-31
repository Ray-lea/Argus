//! Startup status is both an interactive cell and a sort key. Keep confirmed
//! values live while the user works through the list, then reorder once.
use super::*;
use argus_view_logic::held_order::keep_places;

const SWITCH: Duration = Duration::from_millis(200);
const EXIT: Duration = Duration::from_millis(80);
const TOUCH: Duration = Duration::from_millis(850);
const GLIDE: Duration = Duration::from_millis(155);

#[derive(Default, PartialEq, Eq)]
enum Input {
    #[default]
    Pointer,
    Keyboard,
    Touch,
    Finished,
}

#[derive(Default)]
pub(in crate::frontend) struct StartupOrder {
    // The list request must have started after the last successful write.
    read_after: u64,
    written: HashSet<String>,
    input: Input,
    pressed: bool,
    until: Option<Instant>,
    timer: Option<Task<()>>,
    changed: HashSet<String>,
    motion: Option<Motion>,
}

struct Motion {
    start: Instant,
    // A small displacement for neighbours, a fade at destination for targets.
    offsets: HashMap<usize, f32>,
}

impl StartupOrder {
    pub(in crate::frontend) fn written(&mut self, id: &str, last_request: u64) {
        self.written.insert(id.to_owned());
        self.read_after = last_request;
    }

    pub(in crate::frontend) fn accept_read(&mut self, request: u64) -> bool {
        if request <= self.read_after {
            return false;
        }
        self.written.clear();
        true
    }

    // Keep write tracking across tabs, but never carry an old display order
    // over a search, filter, explicit sort or page change.
    pub(in crate::frontend) fn reset(&mut self) {
        self.input = Input::Pointer;
        self.pressed = false;
        self.until = None;
        self.timer = None;
        self.changed.clear();
        self.motion = None;
    }

    fn hold(&mut self, previous: &[Row], rows: &mut [Row], animate: bool) -> bool {
        let states: HashMap<_, _> = previous
            .iter()
            .filter_map(|r| Some((r.key.as_str(), r.startup_info()?.enabled)))
            .collect();
        let mut toggled = false;
        for row in rows.iter() {
            if let Some(old) = states.get(row.key.as_str())
                && row.startup_info().is_some_and(|item| *old != item.enabled)
            {
                toggled = true;
                if !self.changed.remove(&row.key) {
                    self.changed.insert(row.key.clone());
                }
            }
        }
        if toggled {
            self.motion = None;
            let duration = if self.input == Input::Touch {
                TOUCH
            } else if animate {
                SWITCH
            } else {
                Duration::ZERO
            };
            self.until = Some(Instant::now() + duration);
        }
        if self.changed.is_empty() {
            return false;
        }
        let order: Vec<_> = previous.iter().map(|row| row.key.clone()).collect();
        keep_places(rows, &order, |row| row.key.clone())
    }

    pub(super) fn draw(
        &self,
        row: Stateful<Div>,
        index: usize,
        window: &Window,
        cx: &App,
    ) -> Stateful<Div> {
        let Some(motion) = &self.motion else {
            return row;
        };
        let elapsed = motion.start.elapsed();
        if elapsed >= GLIDE || cx.reduce_motion() {
            return row;
        }
        let Some(offset) = motion.offsets.get(&index) else {
            return row;
        };
        let t = elapsed.as_secs_f32() / GLIDE.as_secs_f32();
        window.request_isolated_animation_frame();
        if *offset == 0. {
            // Let the row that occupied the destination clear it first.
            row.opacity(((t - 0.45) / 0.55).clamp(0., 1.))
        } else {
            row.top(px(offset * (1. - theme::ease_out(t))))
        }
    }
}

impl Desktop {
    pub(in crate::frontend) fn begin_startup_toggle(
        &mut self,
        id: &str,
        enabled: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.nav.page != Page::Startup
            || self.table_chrome.startup_order.written.contains(id)
            || self
                .pending
                .values()
                .any(|p| p.meta.startup_id.as_deref() == Some(id))
            || !self.process.rows.iter().any(|row| {
                row.key == id
                    && row
                        .startup_info()
                        .is_some_and(|item| item.blocked.is_none() && item.enabled != enabled)
            })
        {
            return false;
        }
        if self
            .process
            .selected
            .get(&Page::Startup)
            .is_none_or(|key| key != id)
        {
            self.process.selected.insert(Page::Startup, id.to_owned());
            self.sync_table_selection(cx);
        }
        let order = &mut self.table_chrome.startup_order;
        order.input = if window.last_input_was_touch() {
            Input::Touch
        } else if window.last_input_was_keyboard() {
            Input::Keyboard
        } else {
            Input::Pointer
        };
        self.schedule_startup_order(Duration::ZERO, cx);
        true
    }

    pub(super) fn startup_rows(&mut self, rows: &mut [Row], cx: &mut Context<Self>) {
        let order = &mut self.table_chrome.startup_order;
        let held = order.hold(&self.process.rows, rows, !cx.reduce_motion());
        self.table_chrome.held_order = held;
        if !held {
            order.timer = None;
            order.changed.clear();
            if order.until.take().is_some() {
                order.input = Input::Pointer;
            }
            return;
        }
        self.schedule_startup_order(Duration::ZERO, cx);
    }

    pub(in crate::frontend) fn leave_startup_keyboard(&mut self, cx: &mut Context<Self>) {
        if self.table_chrome.startup_order.input == Input::Keyboard {
            self.finish_startup_input(cx);
        }
    }

    pub(in crate::frontend) fn finish_startup_input(&mut self, cx: &mut Context<Self>) {
        self.table_chrome.startup_order.input = Input::Finished;
        self.schedule_startup_order(Duration::ZERO, cx);
    }

    pub(in crate::frontend) fn startup_pointer_left(&mut self, cx: &mut Context<Self>) {
        self.schedule_startup_order(EXIT, cx);
    }

    pub(in crate::frontend) fn schedule_startup_order(
        &mut self,
        grace: Duration,
        cx: &mut Context<Self>,
    ) {
        if self.nav.page != Page::Startup || !self.table_chrome.held_order {
            return;
        }
        let over = self.table_chrome.pointer_in_table && self.hover_holds_order();
        let order = &mut self.table_chrome.startup_order;
        order.timer = None;
        if order.pressed
            || self.overlay.popup.is_some()
            || self.overlay.modal.is_some()
            || order.input == Input::Keyboard
            || (order.input == Input::Pointer && over)
        {
            return;
        }
        let remaining = order
            .until
            .map(|end| end.saturating_duration_since(Instant::now()))
            .unwrap_or_default();
        // Replacing this task cancels an earlier leave or a touch timeout.
        order.timer = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(remaining.max(grace)).await;
            let _ = this.update(cx, |this, cx| {
                if this.nav.page != Page::Startup || !this.table_chrome.held_order {
                    return;
                }
                let previous = this.process.rows.clone();
                let changed = std::mem::take(&mut this.table_chrome.startup_order.changed);
                this.rebuild_rows(false, cx);
                if !cx.reduce_motion() {
                    let old: HashMap<_, _> = previous
                        .iter()
                        .enumerate()
                        .map(|(i, r)| (r.key.as_str(), i))
                        .collect();
                    let offsets = this
                        .process
                        .rows
                        .iter()
                        .enumerate()
                        .filter_map(|(i, row)| {
                            let from = *old.get(row.key.as_str())?;
                            if from == i {
                                return None;
                            }
                            let by = if changed.contains(&row.key) || from.abs_diff(i) > 2 {
                                0.
                            } else {
                                (from as f32 - i as f32) * ROW_HEIGHT
                            };
                            Some((i, by))
                        })
                        .collect();
                    this.table_chrome.startup_order.motion = Some(Motion {
                        start: Instant::now(),
                        offsets,
                    });
                }
                cx.notify();
            });
        }));
    }

    pub(super) fn startup_press(&mut self, pressed: bool, cx: &mut Context<Self>) {
        if self.nav.page == Page::Startup && self.table_chrome.startup_order.pressed != pressed {
            self.table_chrome.startup_order.pressed = pressed;
            self.schedule_startup_order(Duration::ZERO, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Row, StartupOrder};
    use argus_core::startup::StartupItem;
    use std::sync::Arc;

    fn row(key: &str, enabled: bool) -> Row {
        Row::startup(
            Arc::new(StartupItem {
                id: key.into(),
                enabled,
                ..Default::default()
            }),
            key.into(),
            "Contoso".into(),
        )
    }

    #[test]
    fn same_title_switches_keep_their_own_values_and_reverse_in_place() {
        let mut order = StartupOrder::default();
        let initial = [row("a", true), row("b", true), row("c", false)];
        let mut off = [row("b", true), row("a", false), row("c", false)];
        assert!(order.hold(&initial, &mut off, true));
        assert_eq!(off[0].key, "a");
        assert!(!off[0].startup_info().unwrap().enabled);
        assert!(off[1].startup_info().unwrap().enabled);
        let mut both = [row("b", true), row("c", true), row("a", false)];
        assert!(order.hold(&off, &mut both, true));
        assert_eq!(both.each_ref().map(|r| r.key.as_str()), ["a", "b", "c"]);
        assert!(both[2].startup_info().unwrap().enabled);
        let mut restored = [row("a", true), row("b", true), row("c", false)];
        assert!(!order.hold(&both, &mut restored, true));
        assert!(order.changed.is_empty());
    }

    #[test]
    fn no_badge_without_a_move_or_when_the_changed_entry_disappears() {
        let mut order = StartupOrder::default();
        let initial = [row("a", true), row("b", false)];
        let mut next = [row("a", false), row("b", false)];
        assert!(!order.hold(&initial, &mut next, false));
        let mut remaining = [row("b", false)];
        assert!(!order.hold(&next, &mut remaining, false));
        assert_eq!(remaining[0].key, "b");
    }

    #[test]
    fn a_read_must_follow_both_writes_even_across_page_changes() {
        let mut order = StartupOrder::default();
        order.written("a", 4);
        order.written("b", 7);
        order.reset();
        assert!(!order.accept_read(6));
        assert!(!order.accept_read(7));
        assert_eq!(order.written.len(), 2);
        assert!(order.accept_read(8));
        assert!(order.written.is_empty());
    }
}
