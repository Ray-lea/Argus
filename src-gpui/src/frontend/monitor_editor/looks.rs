//! Looks of one's own, on the first page of the editor: once the style
//! chosen was changed in any way, the way back to it as it comes and one to
//! keep what was made of it; and those kept, each as the monitor looks in it,
//! to use, name and take away. Using one changes how the monitor looks, not what it shows, and leaves
//! what single readings and groups have of their own.
use super::shots::{Frame, View, beside_each_other};
use super::*;
use crate::frontend::widgets::ButtonExt;
use crate::settings::{
    DesktopLook, DesktopMonitor, MAX_LOOKS, SavedLook, TaskbarLook, TaskbarMonitor, look_name,
};
use gpui_kit::EntityInputHandler as _;

const NAME: &str = "look-name";
/// How high the desktop's monitor shows in a look, and the room beside the
/// name under it for the way to let go of it.
const SHOWN: f32 = 112.;
const DROP: f32 = 20.;

/// What is changed of the looks kept.
#[derive(Clone, Debug, PartialEq)]
enum Change {
    /// The monitor's look is kept under this name.
    Keep(String),
    /// One is used, called something else, or let go of.
    Use(usize),
    Name(usize, String),
    Drop(usize),
}

/// The looks `monitor` keeps, by name, and which of them it has now.
trait Kept: Clone {
    type Look: Clone + PartialEq;

    fn looks(&self) -> &[SavedLook<Self::Look>];
    /// How it looks: `Self::Look` without what does not show.
    fn seen(&self) -> Self::Look;
    fn as_seen(look: &Self::Look) -> Self::Look;
    fn wearing(&self, look: Self::Look) -> MonitorPatch;
    fn keeping(looks: Vec<SavedLook<Self::Look>>) -> MonitorPatch;

    /// The looks as the page shows them, `adjusted` or not.
    fn listed(&self, adjusted: bool) -> Looks {
        let worn = |kept: &SavedLook<Self::Look>| self.wearing(kept.look.clone());
        Looks {
            adjusted,
            names: self.looks().iter().map(|kept| kept.name.clone()).collect(),
            worn: self.looks().iter().map(worn).collect(),
            chosen: self.chosen(),
        }
    }

    fn chosen(&self) -> Option<usize> {
        let now = self.seen();
        let mut looks = self.looks().iter();
        looks.position(|kept| Self::as_seen(&kept.look) == now)
    }

    /// What makes `change`; none where there is nothing to change: no such
    /// look, a name that is another's, or no room for one more.
    fn changing(&self, change: Change) -> Option<MonitorPatch> {
        let mut looks = self.looks().to_vec();
        let free = |name: &str, but: Option<usize>| {
            !name.is_empty()
                && self
                    .looks()
                    .iter()
                    .enumerate()
                    .all(|(at, kept)| Some(at) == but || kept.name != name)
        };
        match change {
            Change::Use(at) => return Some(self.wearing(looks.get(at)?.look.clone())),
            Change::Keep(name) => {
                if looks.len() >= MAX_LOOKS || !free(&name, None) {
                    return None;
                }
                looks.push(SavedLook {
                    name,
                    look: self.seen(),
                });
            }
            Change::Name(at, typed) => {
                let name = look_name(&typed);
                let kept = looks.get_mut(at)?;
                if kept.name == name || !free(&name, Some(at)) {
                    return None;
                }
                kept.name = name;
            }
            Change::Drop(at) => {
                if at >= looks.len() {
                    return None;
                }
                looks.remove(at);
            }
        }
        Some(Self::keeping(looks))
    }
}

macro_rules! kept {
    ($monitor:ident, $look:ident, $patch:ident, $of:ident) => {
        impl Kept for $monitor {
            type Look = $look;

            fn looks(&self) -> &[SavedLook<$look>] {
                &self.looks
            }

            fn seen(&self) -> $look {
                $look::from(self).seen()
            }

            fn as_seen(look: &$look) -> $look {
                look.clone().seen()
            }

            fn wearing(&self, look: $look) -> MonitorPatch {
                let mut then = self.clone();
                look.put(&mut then);
                MonitorPatch::$of($patch::restoring(self, &then))
            }

            fn keeping(looks: Vec<SavedLook<$look>>) -> MonitorPatch {
                MonitorPatch::$of($patch {
                    looks: Some(looks),
                    ..Default::default()
                })
            }
        }
    };
}

kept!(DesktopMonitor, DesktopLook, DesktopMonitorPatch, Desktop);
kept!(TaskbarMonitor, TaskbarLook, TaskbarMonitorPatch, Taskbar);

/// The first of the names `numbered` makes that none of `taken` is.
fn free_name(taken: &[String], numbered: impl Fn(usize) -> String) -> String {
    (1..=taken.len() + 1)
        .map(|number| look_name(&numbered(number)))
        .find(|name| !taken.contains(name))
        .unwrap_or_default()
}

/// The looks a monitor keeps as the page shows them.
struct Looks {
    /// The style is not as it comes.
    adjusted: bool,
    names: Vec<String>,
    /// What gives the monitor each of them.
    worn: Vec<MonitorPatch>,
    /// Which of them the monitor has.
    chosen: Option<usize>,
}

impl Desktop {
    fn looks(&self, monitor: Monitor) -> Looks {
        let settings = &self.held.settings;
        match monitor {
            Monitor::Desktop => {
                let of = &settings.desktop_monitor;
                of.listed(of.adjusted())
            }
            Monitor::Taskbar => {
                let of = &settings.taskbar_monitor;
                of.listed(of.adjusted())
            }
        }
    }

    pub(super) fn looks_test_state(&self, monitor: Monitor) -> Value {
        let looks = self.looks(monitor);
        json!({
            "adjusted": looks.adjusted,
            "chosen": looks.chosen.map(|at| looks.names[at].clone()),
            "saved": looks.names,
        })
    }

    /// Changes the looks kept of the monitor edited, and whether that did
    /// anything.
    fn change_looks(
        &mut self,
        change: Change,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let settings = &self.held.settings;
        let patch = match self.editor.subject {
            Monitor::Desktop => settings.desktop_monitor.changing(change),
            Monitor::Taskbar => settings.taskbar_monitor.changing(change),
        };
        let changes = patch.is_some();
        if let Some(patch) = patch {
            self.change_monitor(patch, window, cx);
        }
        changes
    }

    /// Puts the style chosen back to how it comes.
    fn put_style_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let settings = &self.held.settings;
        let patch = match self.editor.subject {
            Monitor::Desktop => {
                MonitorPatch::Desktop(DesktopMonitorPatch::plain(&settings.desktop_monitor))
            }
            Monitor::Taskbar => {
                MonitorPatch::Taskbar(TaskbarMonitorPatch::plain(&settings.taskbar_monitor))
            }
        };
        self.change_monitor(patch, window, cx);
        self.say(label("components.editor.said.plain"), cx);
    }

    fn keep_look(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let names = self.looks(self.editor.subject).names;
        let name = free_name(&names, |number| {
            tr!("components.editor.own.name", number = number)
        });
        if self.change_looks(Change::Keep(name.clone()), window, cx) {
            self.say(tr!("components.editor.said.kept", name = name), cx);
        }
    }

    /// The looks kept of `monitor` and what was made of its style, in a
    /// column `room` wide; none while there is neither.
    pub(super) fn looks_card(
        &mut self,
        monitor: Monitor,
        room: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let looks = self.looks(monitor);
        if !looks.adjusted && looks.names.is_empty() {
            return None;
        }
        let p = self.nav.palette;
        let full = looks.names.len() >= MAX_LOOKS;
        let made = looks.adjusted.then(|| {
            let back = self
                .btn_small(
                    "editor-look-plain",
                    label("components.editor.own.plain"),
                    None,
                    Tone::Plain,
                )
                .children(self.editor_anchor("editor-look-plain"))
                .on_click(cx.listener(|this, _, window, cx| this.put_style_back(window, cx)));
            let keep = looks.chosen.is_none().then(|| {
                self.btn_small(
                    "editor-look-keep",
                    label("components.editor.own.keep"),
                    None,
                    Tone::Plain,
                )
                .inert_dimmed(full)
                .children(self.editor_anchor("editor-look-keep"))
                .on_click(cx.listener(|this, _, window, cx| this.keep_look(window, cx)))
            });
            div()
                .min_h(px(40.))
                .px(px(12.))
                .py(px(6.))
                .flex()
                .flex_wrap()
                .items_center()
                .gap_x(px(6.))
                .gap_y(px(6.))
                .rounded(px(7.))
                .border_1()
                .border_color(p.stroke)
                .bg(p.layer)
                .child(
                    div()
                        .flex_grow(1.)
                        .flex_basis(px(150.))
                        .min_w_0()
                        .text_color(p.muted)
                        .child(label("components.editor.own.made")),
                )
                .child(back)
                .children(keep)
        });
        let kept = (!looks.names.is_empty()).then(|| {
            let note = full.then(|| {
                div()
                    .text_size(theme::font(12.))
                    .text_color(p.muted)
                    .child(tr!("components.editor.own.full", most = MAX_LOOKS))
                    .into_any_element()
            });
            let pictures = self.look_pictures(monitor, &looks, room, window, cx);
            let name = looks
                .chosen
                .map(|at| self.look_name_field(&looks.names[at], window, cx));
            let body = div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(pictures)
                .children(name)
                .into_any_element();
            self.headed(
                label("components.editor.own.title"),
                note.into_iter().collect(),
                body,
            )
        });
        Some(
            div()
                .flex()
                .flex_col()
                .gap(px(14.))
                .children(made)
                .children(kept)
                .into_any_element(),
        )
    }

    /// Each look kept, as the monitor's first groups are in it: a click uses
    /// it, its × lets go of it.
    fn look_pictures(
        &mut self,
        monitor: Monitor,
        looks: &Looks,
        room: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        // As large as the styles are, also where there are fewer.
        let (frame, beside) = match monitor {
            Monitor::Desktop => (
                Frame {
                    least: 230.,
                    ..Frame::new(room, SHOWN)
                },
                2,
            ),
            Monitor::Taskbar => (Frame::new(room, Frame::BAR), 3),
        };
        let (columns, room) = frame.pictures(looks.names.len().max(beside));
        let view = View::First(2, 2);
        let mut choices = Vec::with_capacity(looks.names.len());
        for (at, (name, patch)) in looks.names.iter().zip(&looks.worn).enumerate() {
            let on = looks.chosen == Some(at);
            let key = format!("look-{at}");
            let picture = self.shot(&key, patch, &view, (room, frame.whole), window, cx);
            let caption = div()
                .px(px(DROP + 6.))
                .text_center()
                .truncate()
                .child(name.clone());
            let shown = name.clone();
            let wear = self
                .pictured(key.into(), (name.clone(), on), picture, caption)
                .w_full()
                .on_click(cx.listener(move |this, _, window, cx| {
                    if !on && this.change_looks(Change::Use(at), window, cx) {
                        this.say(tr!("components.editor.said.look", name = shown), cx);
                    }
                }));
            let id = SharedString::from(format!("look-{at}-drop"));
            let tip = tr!("components.editor.own.drop", name = name);
            let gone = name.clone();
            let drop = Button::new(id.clone())
                .absolute()
                .right(px(4.))
                .bottom(px(4.))
                .size(px(DROP))
                .rounded(px(4.))
                .hover(move |cross| cross.bg(p.control_hover))
                .active(move |cross| cross.bg(p.press))
                .accessibility_label(tip.clone())
                .tooltip(move |window, cx| widgets::tooltip(tip.clone(), window, cx))
                .child(icon("DismissIcon", p.muted).size(px(10.)))
                .children(self.editor_anchor(id))
                .on_click(cx.listener(move |this, _, window, cx| {
                    if this.change_looks(Change::Drop(at), window, cx) {
                        this.say(tr!("components.editor.said.dropped", name = gone), cx);
                    }
                }));
            choices.push(div().relative().min_w_0().child(wear).child(drop));
        }
        beside_each_other(columns, choices)
    }

    /// The box with the name of the look the monitor has, called `name`.
    fn look_name_field(
        &mut self,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let input = self.look_name_input(window, cx);
        let state = input.read(cx);
        let typing = state.focus_handle(cx).is_focused(window);
        if !typing && state.value() != name {
            let name = name.to_owned();
            input.update(cx, |state, cx| state.set_value(name, window, cx));
        }
        let caption = label("components.editor.card.name");
        let field = self.text_field(
            &input,
            widgets::input(&input),
            caption.clone().into(),
            true,
            window,
            cx,
        );
        div()
            .relative()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(
                div()
                    .flex_none()
                    .text_size(theme::font(12.))
                    .text_color(p.muted)
                    .child(caption),
            )
            .child(div().flex_1().min_w_0().max_w(px(220.)).child(field))
            .children(self.editor_anchor(NAME))
            .into_any_element()
    }

    /// The box, made once while the editor is open: what is typed is the
    /// name at once, unless it is another's or none.
    fn look_name_input(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<InputState> {
        if let Some(input) = self.editor.inputs.get(NAME) {
            return input.clone();
        }
        let input = cx.new(|cx| InputState::new(window, cx));
        self.editor.subscriptions.push(cx.subscribe_in(
            &input,
            window,
            |this, input, event, window, cx| match event {
                InputEvent::Change => {
                    // Not what an input method is still composing.
                    let composing = input.update(cx, |state, cx| {
                        state.marked_text_range(window, cx).is_some()
                    });
                    let chosen = this.looks(this.editor.subject).chosen;
                    if let Some(at) = chosen.filter(|_| !composing) {
                        let typed = input.read(cx).value().to_string();
                        this.change_looks(Change::Name(at, typed), window, cx);
                    }
                    this.notify_editor(cx);
                }
                // Left, it shows the name as it was kept.
                InputEvent::Blur => this.notify_editor(cx),
                _ => {}
            },
        ));
        self.editor.inputs.insert(NAME, input.clone());
        input
    }
}

#[cfg(test)]
mod tests {
    use super::{Change, Kept, free_name};
    use crate::frontend::monitors::MonitorPatch;
    use crate::settings::{
        DeskGraph, DeskStyle, DesktopMonitor, MAX_LOOKS, TaskbarMonitor, TaskbarStyle,
    };

    fn applied(monitor: &DesktopMonitor, change: Change) -> Option<DesktopMonitor> {
        let Some(MonitorPatch::Desktop(patch)) = monitor.changing(change) else {
            return None;
        };
        let mut then = monitor.clone();
        patch.apply(&mut then);
        Some(then)
    }

    fn keep(name: &str) -> Change {
        Change::Keep(name.into())
    }

    #[test]
    fn a_look_kept_is_the_monitors_until_that_changes() {
        let own = DesktopMonitor {
            style: DeskStyle::Tiles,
            graph: DeskGraph::Ring,
            zoom: 120,
            ..Default::default()
        };
        assert_eq!(own.chosen(), None);
        let mut monitor = applied(&own, keep("Mine")).unwrap();
        assert_eq!(monitor.chosen(), Some(0));
        // What it shows is no part of it, nor is a colour that does not show.
        monitor.metrics.pop();
        monitor.value_color = "#123456".into();
        monitor.tones = [("cpu".to_owned(), "#112233".to_owned())].into();
        assert_eq!(monitor.chosen(), Some(0));
        monitor.zoom = 100;
        monitor.style = DeskStyle::List;
        assert_eq!(monitor.chosen(), None);
        // Used, it brings back the look and leaves the rest.
        let shown = monitor.metrics.clone();
        let again = applied(&monitor, Change::Use(0)).unwrap();
        assert_eq!(
            (again.style, again.graph, again.zoom),
            (DeskStyle::Tiles, DeskGraph::Ring, 120)
        );
        assert_eq!(again.chosen(), Some(0));
        assert_eq!((again.metrics, again.tones), (shown, monitor.tones.clone()));
        assert!(applied(&monitor, Change::Drop(0)).unwrap().looks.is_empty());
    }

    #[test]
    fn looks_have_names_of_their_own_and_are_only_so_many() {
        let mut monitor = DesktopMonitor::default();
        monitor = applied(&monitor, keep("A")).unwrap();
        assert!(applied(&monitor, keep("A")).is_none());
        monitor = applied(&monitor, keep("B")).unwrap();
        for typed in ["A", "", "  ", "B"] {
            assert!(applied(&monitor, Change::Name(1, typed.into())).is_none());
        }
        monitor = applied(&monitor, Change::Name(1, " C ".into())).unwrap();
        assert_eq!(monitor.looks[1].name, "C");
        for missing in [Change::Use(2), Change::Name(2, "D".into()), Change::Drop(2)] {
            assert!(applied(&monitor, missing).is_none());
        }
        while monitor.looks.len() < MAX_LOOKS {
            let name = format!("Look {}", monitor.looks.len());
            monitor = applied(&monitor, Change::Keep(name)).unwrap();
        }
        assert!(applied(&monitor, keep("One more")).is_none());
    }

    #[test]
    fn a_new_look_is_numbered_by_the_first_number_free() {
        let numbered = |number| format!("Mine {number}");
        let taken = ["Mine 1", "Mine 3", "Work"].map(str::to_owned);
        assert_eq!(free_name(&taken, numbered), "Mine 2");
        assert_eq!(free_name(&[], numbered), "Mine 1");
    }

    #[test]
    fn a_taskbar_look_is_put_back_as_it_was() {
        let own = TaskbarMonitor {
            style: TaskbarStyle::Capsules,
            rows: 1,
            loose_layout: true,
            ..Default::default()
        };
        let Some(MonitorPatch::Taskbar(patch)) = own.changing(keep("Mine")) else {
            panic!("kept");
        };
        let mut monitor = own.clone();
        patch.apply(&mut monitor);
        monitor.style = TaskbarStyle::Labels;
        monitor.loose_layout = false;
        let Some(MonitorPatch::Taskbar(patch)) = monitor.changing(Change::Use(0)) else {
            panic!("used");
        };
        patch.apply(&mut monitor);
        assert_eq!(monitor.seen(), own.seen());
    }
}
