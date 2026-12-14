//! Readings' own names on the taskbar. Beside each reading the taskbar
//! monitor shows, the components page offers "⋯" while the pointer is on
//! it: it opens a box under it to name the reading on the taskbar, with the
//! reading drawn as the taskbar shows it under the name typed so far. Enter
//! or a click outside keeps the name, Esc leaves the one there was; an
//! empty name, or "Restore default", gives the reading back its usual name,
//! which follows the language.
use super::*;
use crate::frontend::layout::anchor_probe;
use crate::frontend::monitors::{MonitorPatch, Naming, taskbar_ground};
use crate::frontend::widgets::ButtonExt;
use crate::settings::{MAX_TASKBAR_NAME, TaskbarMonitorPatch, taskbar_name};
use gpui_kit::component::input::{InputEvent, InputState};

/// The name box, made once and kept between openings.
pub(in crate::frontend) const NAME_BOX: &str = "taskbarName";
/// The box's width, and its least distance from the window's edges.
const WIDTH: f32 = 300.;
const MARGIN: f32 = 8.;
/// About the box's height: it opens over its control where there is not
/// that much room under it.
const HEIGHT: f32 = 240.;
/// The band the reading is drawn on, as on the taskbar.
const BAND: f32 = 40.;
/// "⋯", a small button's height square.
pub(super) const MORE: f32 = 24.;

/// A text of the names' (`components.taskbar.name.*`).
fn wording(key: &str) -> String {
    label(&format!("components.taskbar.name.{key}"))
}

/// `metric` of `row` as `chosen` saves it, the key of its name: the main
/// GPU's readings may name the GPU or not.
pub(super) fn chosen_text(chosen: &[Reading], row: &OptionRow, metric: Metric) -> String {
    let reading = Reading {
        metric,
        device: row.device.clone(),
    };
    row.alias
        .as_ref()
        .map(|device| Reading {
            metric,
            device: Some(device.clone()),
        })
        .filter(|alias| !chosen.contains(&reading) && chosen.contains(alias))
        .unwrap_or(reading)
        .text()
}

/// What saves `typed` as the name of the reading `key` (as saved), over
/// `names`, the names shown: nothing when it is that name already. It
/// carries that name alone, so that another changed just before and not
/// saved (its save failed) is not saved with it.
fn rename(
    names: &std::collections::BTreeMap<String, String>,
    key: &str,
    typed: &str,
) -> Option<TaskbarMonitorPatch> {
    let name = taskbar_name(typed);
    (names.get(key) != name.as_ref()).then(|| TaskbarMonitorPatch {
        rename: Some([(key.to_owned(), name)].into()),
        ..Default::default()
    })
}

impl Desktop {
    /// What follows an option of the taskbar monitor's readings, one it
    /// shows (`key`, as saved): a name of its own, in quotes, then `swap`
    /// for a pair of rates (`swap_control`), then "⋯" to name it, showing
    /// while the pointer is on the option (`group`) or its box is open.
    /// `anchor` names "⋯", where the box opens. They take the room the
    /// option's own name leaves, the quoted name cut first; the option's
    /// name gives way only to keep the buttons in.
    pub(super) fn name_controls(
        &self,
        key: String,
        anchor: String,
        group: SharedString,
        swap: Option<AnyElement>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let own = self.held.settings.taskbar_monitor.names.get(&key).cloned();
        let open = self
            .monitors
            .naming
            .as_ref()
            .is_some_and(|naming| naming.key == key);
        let tip = wording("open");
        let more = self
            .btn_small(anchor.clone(), "", Some("MoreIcon"), Tone::Ghost)
            .flex_none()
            .accessibility_label(tip.clone())
            .tooltip(move |window, cx| widgets::tooltip(tip.clone(), window, cx))
            .when(open, |more| more.bg(p.press))
            // Clear rather than hidden: a hidden box takes no presses and
            // leaves assistive technology nothing to find.
            .when(!open, |more| {
                more.opacity(0.)
                    .group_hover(group, |style| style.opacity(1.))
            })
            // Where the box opens.
            .child(anchor_probe(anchor.clone(), self.nav.anchors.clone()))
            // Not a press on the option: it neither checks nor drags it.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, _, window, cx| {
                this.open_naming(key.clone(), anchor.clone(), window, cx);
            }));
        let shown = own.map(|name| {
            div()
                .min_w_0()
                .truncate()
                .text_size(theme::font(12.))
                .text_color(p.muted)
                .child(tr!("components.taskbar.name.shown", name = name))
        });
        let least = if swap.is_some() {
            MORE + 8. + super::swap::SWAP
        } else {
            MORE
        };
        div()
            .flex_1()
            .min_w(px(least))
            .flex()
            .items_center()
            .gap(px(8.))
            .children(shown)
            .children(swap)
            .child(more)
            .into_any_element()
    }

    /// Opens the box for the reading `key` (as saved) beside `anchor`, its
    /// own name in it.
    fn open_naming(
        &mut self,
        key: String,
        anchor: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(reading) = Reading::parse(&key) else {
            return;
        };
        let title = self
            .preview_gauges(std::slice::from_ref(&reading))
            .first()
            .map(|gauge| gauge.name.clone())
            .unwrap_or_default();
        let own = self
            .held
            .settings
            .taskbar_monitor
            .names
            .get(&key)
            .cloned()
            .unwrap_or_default();
        let input = self.name_box(window, cx);
        input.update(cx, |state, cx| {
            state.set_value(own, window, cx);
            state.focus(window, cx);
        });
        self.monitors.naming = Some(Naming { key, title, anchor });
        cx.notify();
    }

    /// The name box, made once: what is typed shows in the preview at
    /// once, Enter keeps it.
    fn name_box(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Entity<InputState> {
        if let Some(input) = self.overlay.inputs.get(NAME_BOX).cloned() {
            return input;
        }
        let input = cx.new(|cx| InputState::new(window, cx));
        self.subscriptions.push(
            cx.subscribe_in(&input, window, |this, _, event, window, cx| match event {
                InputEvent::Change => cx.notify(),
                InputEvent::PressEnter { .. } => this.close_naming(true, window, cx),
                _ => {}
            }),
        );
        self.overlay.inputs.insert(NAME_BOX.into(), input.clone());
        input
    }

    /// Closes the box, keeping the name typed or leaving the one there was.
    pub(in crate::frontend) fn close_naming(
        &mut self,
        keep: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(naming) = self.monitors.naming.take() else {
            return;
        };
        if keep {
            let typed = self.typed_name(cx);
            self.save_name(&naming.key, &typed, window, cx);
        }
        cx.notify();
    }

    fn typed_name(&self, cx: &App) -> String {
        self.overlay
            .inputs
            .get(NAME_BOX)
            .map(|input| input.read(cx).value().to_string())
            .unwrap_or_default()
    }

    /// Keeps `typed` as the name of the reading `key` (as saved) on the
    /// taskbar: nothing typed gives it back its usual name.
    fn save_name(&mut self, key: &str, typed: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(patch) = rename(&self.held.settings.taskbar_monitor.names, key, typed) {
            self.change_monitor(MonitorPatch::Taskbar(patch), window, cx);
        }
    }

    /// Gives the reading in the box back its usual name, at once; the box
    /// stays, empty.
    fn reset_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(key) = self
            .monitors
            .naming
            .as_ref()
            .map(|naming| naming.key.clone())
        else {
            return;
        };
        if let Some(input) = self.overlay.inputs.get(NAME_BOX).cloned() {
            input.update(cx, |state, cx| {
                state.set_value("", window, cx);
                state.focus(window, cx);
            });
        }
        self.save_name(&key, "", window, cx);
        cx.notify();
    }

    /// The box, over the page while open: under its "⋯", or over it where
    /// there is no room below.
    pub(super) fn naming_layer(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let naming = self.monitors.naming.as_ref()?;
        let (key, title, anchor) = (
            naming.key.clone(),
            naming.title.clone(),
            naming.anchor.clone(),
        );
        let input = self.overlay.inputs.get(NAME_BOX).cloned()?;
        let p = self.nav.palette;
        let typed = self.typed_name(cx);
        let own = self.held.settings.taskbar_monitor.names.contains_key(&key);
        let usual = self.usual_name(&key);
        let scale = window.scale_factor();
        let image = self.name_preview(&key, &typed, scale);
        let light = crate::shell::taskbar_light();
        let viewport = window.viewport_size();
        let at = self
            .nav
            .anchors
            .borrow()
            .get(anchor.as_str())
            .copied()
            .unwrap_or_default();
        let width = px(WIDTH).min(viewport.width - px(2. * MARGIN));
        let left = (at.left() - px(12.))
            .min(viewport.width - width - px(MARGIN))
            .max(px(MARGIN));
        // Under "⋯" where there is room, over it where there is room there,
        // else as high as the window lets it.
        let (top, bottom) = if at.bottom() + px(4. + HEIGHT + MARGIN) <= viewport.height {
            (Some(at.bottom() + px(4.)), None)
        } else if at.top() >= px(4. + HEIGHT + MARGIN) {
            (None, Some(viewport.height - at.top() + px(4.)))
        } else {
            (Some(px(MARGIN)), None)
        };
        let field = self.text_field(
            &input,
            widgets::input(&input),
            widgets::Field::Boxed,
            usual.into(),
            true,
            window,
            cx,
        );
        // The reading at the size the taskbar draws it, smaller only where
        // it does not fit.
        let preview = image.map(|image| {
            let size = image.size(0);
            div()
                .min_w_0()
                .w(px(u32::from(size.width) as f32 / scale))
                .h(px(u32::from(size.height) as f32 / scale).min(px(BAND)))
                .child(preview_image(image, None))
        });
        let note = if light {
            hsla(0., 0., 0., 0.5)
        } else {
            hsla(0., 0., 1., 0.5)
        };
        let band = div()
            .mt(px(10.))
            .h(px(BAND))
            .pl(px(6.))
            .pr(px(12.))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .rounded(px(4.))
            .bg(taskbar_ground(light))
            .child(div().min_w_0().flex().items_center().children(preview))
            .child(
                div()
                    .flex_none()
                    .text_size(theme::font(12.))
                    .text_color(note)
                    .child(wording("preview")),
            );
        let head = div()
            .px(px(16.))
            .pt(px(14.))
            .pb(px(12.))
            .flex()
            .flex_col()
            .child(
                div()
                    .truncate()
                    .text_size(theme::font(14.))
                    .font_weight(theme::LABEL_WEIGHT)
                    .child(title),
            )
            .child(
                div()
                    .mt(px(10.))
                    .text_size(theme::font(12.))
                    .text_color(p.muted)
                    .child(wording("label")),
            )
            .child(div().mt(px(4.)).child(field))
            .child(
                div()
                    .mt(px(4.))
                    .text_size(theme::font(12.))
                    .text_color(p.muted)
                    .child(tr!("components.taskbar.name.hint", max = MAX_TASKBAR_NAME)),
            )
            .child(band);
        let reset = self
            .btn_small(
                "taskbarName-reset",
                wording("reset"),
                Some("ResetIcon"),
                Tone::Ghost,
            )
            .inert_dimmed(!own && typed.trim().is_empty())
            .child(anchor_probe("taskbarName-reset", self.nav.anchors.clone()))
            .on_click(cx.listener(|this, _, window, cx| this.reset_name(window, cx)));
        let foot = div()
            .px(px(8.))
            .pt(px(6.))
            .pb(px(8.))
            .flex()
            .items_center()
            .border_t_1()
            .border_color(p.stroke)
            .child(reset);
        let panel = div()
            .id("taskbar-name")
            .absolute()
            .left_at(left)
            .when_some(top, |d, top| d.top(top))
            .when_some(bottom, |d, bottom| d.bottom(bottom))
            .w(width)
            .flex()
            .flex_col()
            .border_1()
            .border_color(p.stroke_strong)
            .rounded(px(8.))
            .bg(widgets::solid(p.flyout))
            .text_size(theme::font(13.))
            .text_color(p.ink)
            .line_height(relative(1.4))
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .on_scroll(|_, _, cx| cx.stop_propagation())
            // Esc leaves the name as it was, wherever the keys are in the box.
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    this.close_naming(false, window, cx);
                    cx.stop_propagation();
                }
            }))
            .child(head)
            .child(foot);
        Some(
            deferred(
                anchored().position(point(px(0.), px(0.))).child(
                    div()
                        .id("taskbar-name-layer")
                        .w(viewport.width)
                        .h(viewport.height)
                        .occlude()
                        // A press anywhere else keeps the name and closes it.
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, window, cx| this.close_naming(true, window, cx)),
                        )
                        .on_mouse_down(
                            MouseButton::Right,
                            cx.listener(|this, _, window, cx| this.close_naming(true, window, cx)),
                        )
                        .on_scroll(|_, _, cx| cx.stop_propagation())
                        .child(panel),
                ),
            )
            .with_priority(gpui_kit::base::POPUP_PRIORITY - 1)
            .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::rename;
    use crate::settings::TaskbarMonitor;

    /// The CPU renamed, then the memory before that was saved: the first
    /// save fails, the second does not. The names shown hold both, as
    /// the page shows a name at once; only the memory's is saved.
    #[test]
    fn a_name_that_failed_to_save_is_not_saved_with_the_next() {
        let shown: BTreeMap<String, String> = [("cpu".to_owned(), "Processor".to_owned())].into();
        let next = rename(&shown, "memory", " RAM ").unwrap();
        let mut saved = TaskbarMonitor::default();
        next.apply(&mut saved);
        assert_eq!(
            saved.names,
            [("memory".to_owned(), "RAM".to_owned())].into()
        );
        // A name typed as it is shown saves nothing; an empty one gives the
        // reading its usual name back.
        assert!(rename(&shown, "cpu", "Processor ").is_none());
        let usual = rename(&shown, "cpu", "").unwrap();
        let mut renamed = TaskbarMonitor {
            names: shown.clone(),
            ..TaskbarMonitor::default()
        };
        usual.apply(&mut renamed);
        assert!(renamed.names.is_empty());
    }
}
