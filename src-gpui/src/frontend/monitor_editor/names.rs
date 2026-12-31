//! Names of one's own on the monitors: a text box each for the desktop
//! monitor's devices and their values, and for the readings the taskbar's
//! shows, in the settings of the device open in the list. A box holds the
//! name as the monitor shows it, the usual one until another is typed. What
//! is typed shows on the monitor and on the stage at once, and an empty box
//! hides the name; the button after it gives back the usual one, which
//! follows the language.
use super::*;
use crate::settings::taskbar_name;
use gpui_kit::EntityInputHandler as _;
use std::collections::BTreeMap;

/// The room of the button that gives back a usual name.
const RESTORE: f32 = 32.;

/// What a name of one's own is given to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Named {
    /// A reading on the taskbar, by `Reading::text`.
    Taskbar,
    /// A device in the desktop monitor's tiles or matrix, by `Block::key`.
    DeskDevice,
    /// A value of one, by `desk_name_of`.
    DeskValue,
}

/// A name that can be given.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Name {
    pub of: Named,
    /// What it is kept under.
    pub key: String,
    /// What it names, before the box.
    pub caption: String,
    /// What that goes by without a name of its own.
    pub usual: String,
}

struct Field {
    of: Named,
    key: String,
    usual: String,
    input: Entity<InputState>,
    _listening: Subscription,
}

/// The text boxes of the names of the device whose settings are open.
#[derive(Default)]
pub(super) struct Fields(Vec<Field>);

impl Fields {
    fn find(&self, of: Named, key: &str) -> Option<&Field> {
        self.0
            .iter()
            .find(|field| field.of == of && field.key == key)
    }

    /// `name-<key>`, a device's `name-<key>-device`: as tests know the box.
    pub fn text_box(&self, name: &str) -> Option<Entity<InputState>> {
        self.0
            .iter()
            .find(|field| box_id(field.of, &field.key) == name)
            .map(|field| field.input.clone())
    }

    pub fn test_state(&self, cx: &App) -> Value {
        let typed = self.0.iter().map(|field| {
            (
                box_id(field.of, &field.key),
                json!(field.input.read(cx).value().to_string()),
            )
        });
        Value::Object(typed.collect())
    }
}

fn box_id(of: Named, key: &str) -> String {
    match of {
        Named::DeskDevice => format!("name-{key}-device"),
        Named::DeskValue | Named::Taskbar => format!("name-{key}"),
    }
}

/// What saves `typed` as the name `of` has under `key`, over `names`, the
/// names shown: nothing when it is that name already, or the `usual` one
/// where there is none of its own.
fn rename(
    of: Named,
    names: &BTreeMap<String, String>,
    key: &str,
    usual: &str,
    typed: &str,
) -> Option<MonitorPatch> {
    let own = names.get(key);
    let name = taskbar_name(typed);
    // Nothing hides a name there is not.
    let name = (!name.is_empty() || !usual.is_empty()).then_some(name);
    let same = own == name.as_ref() || (own.is_none() && typed.trim() == usual.trim());
    (!same).then(|| named(of, key, name))
}

/// What gives `of` under `key` the name `name`, or its usual one for none.
/// It carries that name alone, so that another changed just before and not
/// saved (its save failed) is not saved with it.
fn named(of: Named, key: &str, name: Option<String>) -> MonitorPatch {
    let change = Some([(key.to_owned(), name)].into());
    match of {
        Named::Taskbar => MonitorPatch::Taskbar(TaskbarMonitorPatch {
            rename: change,
            ..Default::default()
        }),
        Named::DeskDevice => MonitorPatch::Desktop(DesktopMonitorPatch {
            retitle: change,
            ..Default::default()
        }),
        Named::DeskValue => MonitorPatch::Desktop(DesktopMonitorPatch {
            rename: change,
            ..Default::default()
        }),
    }
}

impl Desktop {
    /// The own names of what `of` says, by key.
    fn own_names(&self, of: Named) -> &BTreeMap<String, String> {
        let settings = &self.held.settings;
        match of {
            Named::Taskbar => &settings.taskbar_monitor.names,
            Named::DeskDevice => &settings.desktop_monitor.titles,
            Named::DeskValue => &settings.desktop_monitor.names,
        }
    }

    /// Keeps a text box for each of `names`, and none besides. One not being
    /// typed in shows the name there is, however that came about.
    pub(super) fn sync_names(
        &mut self,
        names: &[Name],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.editor.names.0.retain(|field| {
            names
                .iter()
                .any(|name| name.of == field.of && name.key == field.key)
        });
        for name in names {
            let own = self.own_names(name.of).get(&name.key);
            let shown = own.unwrap_or(&name.usual).clone();
            let field = self
                .editor
                .names
                .0
                .iter_mut()
                .find(|field| field.of == name.of && field.key == name.key);
            if let Some(field) = field {
                field.usual.clone_from(&name.usual);
                let input = field.input.clone();
                let state = input.read(cx);
                let typing = state.focus_handle(cx).is_focused(window);
                if !typing && state.value() != shown {
                    input.update(cx, |state, cx| state.set_value(shown, window, cx));
                }
                continue;
            }
            let input = cx.new(|cx| {
                let mut state = InputState::new(window, cx);
                state.set_value(shown, window, cx);
                state
            });
            let (of, key) = (name.of, name.key.clone());
            let listening =
                cx.subscribe_in(&input, window, move |this, input, event, window, cx| {
                    match event {
                        InputEvent::Change => {
                            // Not what an input method is still composing.
                            let composing = input.update(cx, |state, cx| {
                                state.marked_text_range(window, cx).is_some()
                            });
                            if !composing {
                                let typed = input.read(cx).value().to_string();
                                let usual = this
                                    .editor
                                    .names
                                    .find(of, &key)
                                    .map_or("", |field| field.usual.as_str());
                                let patch = rename(of, this.own_names(of), &key, usual, &typed);
                                if let Some(patch) = patch {
                                    this.change_monitor(patch, window, cx);
                                }
                            }
                            this.notify_editor(cx);
                        }
                        // Left, it shows the name as it was kept.
                        InputEvent::Blur => this.notify_editor(cx),
                        _ => {}
                    }
                });
            self.editor.names.0.push(Field {
                of: name.of,
                key: name.key.clone(),
                usual: name.usual.clone(),
                input,
                _listening: listening,
            });
        }
    }

    /// Gives back the usual name of what `of` says under `key`.
    fn restore_name(&mut self, of: Named, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.change_monitor(named(of, key, None), window, cx);
        // The box may still hold the focus, and what was typed with it.
        if let Some(field) = self.editor.names.find(of, key) {
            let (input, usual) = (field.input.clone(), field.usual.clone());
            input.update(cx, |state, cx| state.set_value(usual, window, cx));
        }
        self.notify_editor(cx);
    }

    /// The text boxes of `names`, those that `sync_names` has made. What each
    /// names takes the room of the longest, so that the boxes line up.
    pub(super) fn name_fields(
        &self,
        names: &[Name],
        window: &Window,
        cx: &Context<Self>,
    ) -> Vec<AnyElement> {
        let captions = names
            .iter()
            .map(|name| theme::text_width(&name.caption, theme::font(12.), window, cx))
            .fold(px(0.), Pixels::max)
            .ceil();
        names
            .iter()
            .filter_map(|name| self.name_field(name, captions, window, cx))
            .collect()
    }

    /// The text box of `name` after `captions` for what it names, and what
    /// gives back its usual one.
    fn name_field(
        &self,
        name: &Name,
        captions: Pixels,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let p = self.nav.palette;
        let input = &self.editor.names.find(name.of, &name.key)?.input;
        let id = SharedString::from(box_id(name.of, &name.key));
        let field = self.labelled_text_field(
            input,
            widgets::input(input),
            label("components.editor.device.hidden").into(),
            name.caption.clone().into(),
            true,
            window,
            cx,
        );
        let restore = self.own_names(name.of).contains_key(&name.key).then(|| {
            let tip = label("components.taskbar.offset.reset");
            let anchor = SharedString::from(format!("{id}-reset"));
            let (of, key) = (name.of, name.key.clone());
            self.btn_small(anchor.clone(), "", Some("ResetIcon"), Tone::Ghost)
                .relative()
                .accessibility_label(format!("{}: {tip}", name.caption))
                .tooltip(move |window, cx| widgets::tooltip(tip.clone(), window, cx))
                .children(self.editor_anchor(anchor))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.restore_name(of, &key, window, cx);
                }))
        });
        Some(
            div()
                .id(id.clone())
                .relative()
                .flex()
                .flex_none()
                .items_center()
                .gap(px(6.))
                .children((captions > px(0.)).then(|| {
                    div()
                        .flex_none()
                        .w(captions)
                        .text_size(theme::font(12.))
                        .text_color(p.muted)
                        .child(name.caption.clone())
                }))
                .child(div().w(px(116.)).child(field))
                // Its place is kept, so that the boxes after it stay put.
                .child(div().flex_none().w(px(RESTORE)).children(restore))
                .children(self.editor_anchor(id))
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::{Named, named, rename};
    use crate::frontend::monitors::MonitorPatch;
    use crate::settings::{DesktopMonitor, TaskbarMonitor};

    /// The names `patch` leaves of `names`, of what `of` says.
    fn applied(patch: MonitorPatch, of: Named, names: &BTreeMap<String, String>) -> Vec<String> {
        let kept = match patch {
            MonitorPatch::Taskbar(patch) => {
                assert_eq!(of, Named::Taskbar);
                let mut monitor = TaskbarMonitor {
                    names: names.clone(),
                    ..TaskbarMonitor::default()
                };
                patch.apply(&mut monitor);
                monitor.names
            }
            MonitorPatch::Desktop(patch) => {
                let mut monitor = DesktopMonitor::default();
                match of {
                    Named::DeskDevice => monitor.titles = names.clone(),
                    _ => monitor.names = names.clone(),
                }
                patch.apply(&mut monitor);
                match of {
                    Named::DeskDevice => monitor.titles,
                    _ => monitor.names,
                }
            }
            _ => panic!("a name changes a monitor"),
        };
        kept.into_iter()
            .flat_map(|(key, name)| [key, name])
            .collect()
    }

    /// The CPU renamed, then the memory before that was saved: the first
    /// save fails, the second does not. The names shown hold both, as
    /// the editor shows a name at once; only the memory's is saved.
    #[test]
    fn a_name_that_failed_to_save_is_not_saved_with_the_next() {
        let shown: BTreeMap<String, String> = [("cpu".to_owned(), "Processor".to_owned())].into();
        for of in [Named::Taskbar, Named::DeskDevice, Named::DeskValue] {
            let next = rename(of, &shown, "memory", "Memory", " RAM ").unwrap();
            assert_eq!(applied(next, of, &BTreeMap::new()), ["memory", "RAM"]);
            // A name typed as it is shown saves nothing.
            assert!(rename(of, &shown, "cpu", "CPU", "Processor ").is_none());
        }
    }

    #[test]
    fn an_emptied_box_hides_the_name_and_the_usual_one_is_given_back_apart() {
        let shown: BTreeMap<String, String> = [("cpu".to_owned(), "Processor".to_owned())].into();
        let none = BTreeMap::new();
        for of in [Named::Taskbar, Named::DeskDevice, Named::DeskValue] {
            let hidden = rename(of, &shown, "cpu", "CPU", " ").unwrap();
            let hidden = applied(hidden, of, &shown);
            assert_eq!(hidden, ["cpu", ""]);
            let hidden = BTreeMap::from([(hidden[0].clone(), hidden[1].clone())]);
            assert!(rename(of, &hidden, "cpu", "CPU", "").is_none());
            // Given back, no name is saved, and the box that then shows the
            // usual one saves none either, however long it is.
            assert!(applied(named(of, "cpu", None), of, &hidden).is_empty());
            assert!(rename(of, &none, "cpu", "CPU", "CPU").is_none());
            let long = "Local Area Connection 2";
            assert!(rename(of, &none, "network", long, long).is_none());
            // The same name typed over another is one's own.
            let typed = rename(of, &shown, "cpu", "CPU", "CPU").unwrap();
            assert_eq!(applied(typed, of, &shown), ["cpu", "CPU"]);
            // What shows no name of itself has none to hide.
            assert!(rename(of, &none, "network", "", "").is_none());
            let cleared = rename(of, &shown, "cpu", "", "").unwrap();
            assert!(applied(cleared, of, &shown).is_empty());
        }
    }
}
