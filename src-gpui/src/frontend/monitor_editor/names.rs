//! Names of one's own on the monitors: a text box each for the desktop
//! monitor's devices and their values, and for the readings the taskbar's
//! shows, in the settings of the device open in the list. What is typed shows
//! on the monitor and on the stage at once; an empty box gives back the usual
//! name, which it shows meanwhile and which follows the language.
use super::*;
use crate::settings::taskbar_name;
use gpui_kit::EntityInputHandler as _;
use std::collections::BTreeMap;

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
    /// What it names, before the box's text; empty where the usual name says
    /// it.
    pub caption: String,
    /// What that goes by without a name of its own.
    pub usual: String,
}

struct Field {
    of: Named,
    key: String,
    input: Entity<InputState>,
    _listening: Subscription,
}

/// The text boxes of the names of the device whose settings are open.
#[derive(Default)]
pub(super) struct Fields(Vec<Field>);

impl Fields {
    fn find(&self, of: Named, key: &str) -> Option<&Entity<InputState>> {
        self.0
            .iter()
            .find(|field| field.of == of && field.key == key)
            .map(|field| &field.input)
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
/// names shown: nothing when it is that name already. It carries that name
/// alone, so that another changed just before and not saved (its save
/// failed) is not saved with it.
fn rename(
    of: Named,
    names: &BTreeMap<String, String>,
    key: &str,
    typed: &str,
) -> Option<MonitorPatch> {
    let name = taskbar_name(typed);
    if names.get(key) == name.as_ref() {
        return None;
    }
    let change = Some([(key.to_owned(), name)].into());
    Some(match of {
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
    })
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
            let own = self
                .own_names(name.of)
                .get(&name.key)
                .cloned()
                .unwrap_or_default();
            if let Some(input) = self.editor.names.find(name.of, &name.key).cloned() {
                let state = input.read(cx);
                let typing = state.focus_handle(cx).is_focused(window);
                if !typing && state.value() != own {
                    input.update(cx, |state, cx| state.set_value(own, window, cx));
                }
                continue;
            }
            let input = cx.new(|cx| {
                let mut state = InputState::new(window, cx);
                state.set_value(own, window, cx);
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
                                if let Some(patch) = rename(of, this.own_names(of), &key, &typed) {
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
                input,
                _listening: listening,
            });
        }
    }

    /// The text box of `name`, once `sync_names` has made it.
    pub(super) fn name_field(
        &self,
        name: &Name,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let p = self.nav.palette;
        let input = self.editor.names.find(name.of, &name.key)?;
        let id = SharedString::from(box_id(name.of, &name.key));
        let field = self.text_field(
            input,
            widgets::input(input),
            name.usual.clone().into(),
            true,
            window,
            cx,
        );
        Some(
            div()
                .id(id.clone())
                .relative()
                .flex()
                .flex_none()
                .items_center()
                .gap(px(6.))
                .children((!name.caption.is_empty()).then(|| {
                    div()
                        .flex_none()
                        .text_size(theme::font(12.))
                        .text_color(p.muted)
                        .child(name.caption.clone())
                }))
                .child(div().w(px(116.)).child(field))
                .children(self.editor_anchor(id))
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::{Named, rename};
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
            let next = rename(of, &shown, "memory", " RAM ").unwrap();
            assert_eq!(applied(next, of, &BTreeMap::new()), ["memory", "RAM"]);
            // A name typed as it is shown saves nothing; an empty one gives
            // back the usual name.
            assert!(rename(of, &shown, "cpu", "Processor ").is_none());
            let usual = rename(of, &shown, "cpu", "").unwrap();
            assert!(applied(usual, of, &shown).is_empty());
        }
    }
}
