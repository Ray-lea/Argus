//! The presets of the system's history (`argus_view_logic::history_presets`)
//! on the page: the tabs over the chart, what their menus do, and how every
//! change to the lanes is kept with the preset on screen.
//!
//! The tabs stay on one line. Where they do not all fit, they first leave
//! their values to the lanes' titles; what still does not fit scrolls
//! between an arrow at either end, and a list beside them names every one.
use super::lanes::slot_width;
use super::state::Drag;
use super::*;
use crate::frontend::mirror::PlacedAt;
use crate::frontend::reorder::{Flow, Reorder};
use crate::frontend::shift::shifted;
use crate::frontend::widgets::{ButtonExt, Handler, ToastKind, Tone};
use argus_view_logic::history_presets::{
    BuiltIn, Kind, Layout, MAX_OWN, Machine, Order, Presets, Tab, built_in, same_lanes,
};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::gpui::is_right_to_left_interface;

/// The preference that keeps them.
const PREF: &str = "history.presets";
/// The lanes on screen, as versions without presets read them.
const LANES_PREF: &str = "history.lanes";
/// The table's order, as every table keeps its own.
const SORT_PREF: &str = "tableSort.history";
/// The box a preset is named in (`overlay.inputs`).
pub(super) const NAME: &str = "historyPresetName";

/// The tabs as a list arranged by dragging, in two parts: the built-in ones
/// and one's own each keep to themselves.
const LIST: &str = "history-presets";
const SHIPPED: &str = "shipped";
const OWN: &str = "own";

const HEIGHT: f32 = 34.;
const GAP: f32 = 2.;
/// A tab's padding and border on both sides, and the gap between its parts.
const TAB_SIDES: f32 = 2. * (10. + 1.);
const TAB_GAP: f32 = 7.;
/// The line between the two kinds, with its margins.
const DIVIDER: f32 = 13.;
/// A layout's colours on a tab: how many, each so wide, and apart.
const STRIPES: usize = 4;
const STRIPE: f32 = 5.;
const STRIPE_GAP: f32 = 2.;
/// The narrowest bar that still spells out its buttons.
const WIDE: f32 = 860.;
/// Beyond so long a window the other presets' readings are not read along.
const AHEAD: i64 = 6 * HOUR;
/// How many readings are asked for at once for presets not on screen.
const AHEAD_KEYS: usize = 64;

/// What the tabs and their menus do.
#[derive(Clone, Debug)]
pub(in crate::frontend) enum PresetCommand {
    Pick(String),
    /// A new preset of what this one shows, named in its tab.
    Create(String),
    /// The default layout back.
    Restore(String),
    /// The layout on screen becomes the default.
    MakeDefault(String),
    Rename(String),
    /// Deletes one of one's own, takes a built-in one's tab away.
    Drop(String),
    /// Shows or hides a built-in one from an open menu: that of the tab
    /// `menu`, or the list of them all.
    Toggle {
        id: String,
        menu: Option<String>,
    },
    RestoreBuiltIn,
    /// The list of every preset.
    List,
}

/// A name being typed in its tab.
pub(super) struct Naming {
    id: String,
    /// Just made, of `source`: as the presets were before, for Esc.
    fresh: Option<(Presets, String)>,
}

/// The tabs as drawn: dragging, scrolling and what is to be brought into view.
#[derive(Default)]
pub(super) struct Strip {
    pub(super) order: Reorder,
    scroll: ScrollHandle,
    /// The tab on screen is to be brought into view once it is laid out.
    reveal: Cell<bool>,
    /// The strip's width when that was last done.
    width: Cell<Pixels>,
    /// Scrolling from one offset to another, since when.
    glide: Cell<Option<(f32, f32, Instant)>>,
    /// The offset and the part's left edge when a tab was taken: its places
    /// are as drawn then, wherever the strip has scrolled to since.
    taken: Cell<Option<(Pixels, Pixels)>>,
}

impl Strip {
    /// Scrolls to `x`, gliding there with `motion`.
    fn scroll_to(&self, x: f32, motion: bool) {
        let max = f32::from(self.scroll.max_offset().x);
        let x = x.clamp(-max.max(0.), 0.);
        let from = f32::from(self.scroll.offset().x);
        if motion {
            self.glide.set(Some((from, x, Instant::now())));
        } else {
            self.glide.set(None);
            self.scroll.set_offset(point(px(x), self.scroll.offset().y));
        }
    }

    /// Scrolls most of the strip's width towards its start or its end.
    fn turn(&self, on: bool, motion: bool) {
        let by = f32::from(self.scroll.bounds().size.width) * 0.8;
        let from = self
            .glide
            .get()
            .map_or(f32::from(self.scroll.offset().x), |(_, to, _)| to);
        self.scroll_to(if on { from - by } else { from + by }, motion);
    }

    /// Moves a running glide on; whether it runs further.
    fn step(&self, now: Instant) -> bool {
        let Some((from, to, started)) = self.glide.get() else {
            return false;
        };
        let t = now.saturating_duration_since(started).as_secs_f32() / state::SLOW.as_secs_f32();
        let x = from + (to - from) * theme::ease_out(t.clamp(0., 1.));
        self.scroll.set_offset(point(px(x), self.scroll.offset().y));
        if t >= 1. {
            self.glide.set(None);
        }
        t < 1.
    }

    /// With the tabs laid out, brings `id` into view where it was asked for
    /// or the strip's width changed.
    fn settle(&self, part: &str, id: &str, motion: bool, window: &mut Window) {
        let view = self.scroll.bounds();
        if self.width.replace(view.size.width) != view.size.width {
            self.reveal.set(true);
        }
        if !self.reveal.take() || view.size.width <= px(0.) {
            return;
        }
        let Some(tab) = self.order.bounds(LIST, part, id) else {
            return;
        };
        let by = if tab.left() < view.left() || tab.size.width > view.size.width {
            view.left() - tab.left()
        } else if tab.right() > view.right() {
            view.right() - tab.right()
        } else {
            return;
        };
        // Mirrored, the offset moves the tabs the other way.
        let by = if self.scroll.is_mirrored() { -by } else { by };
        self.scroll_to(f32::from(self.scroll.offset().x + by), motion);
        window.request_animation_frame();
    }

    /// The pointer in the places as they were when the tab was taken.
    fn pointer(&self, at: Point<Pixels>) -> Point<Pixels> {
        let Some((offset, _)) = self.taken.get() else {
            return at;
        };
        let moved = self.scroll.offset().x - offset;
        let moved = if self.scroll.is_mirrored() {
            -moved
        } else {
            moved
        };
        point(at.x - moved, at.y)
    }

    /// Near an end of the strip, a dragged tab scrolls it that way a little.
    fn scroll_toward(&self, at: Point<Pixels>) {
        let (view, max) = (self.scroll.bounds(), self.scroll.max_offset().x);
        let edge = px(28.);
        let step = if at.x < view.left() + edge {
            px(10.)
        } else if at.x > view.right() - edge {
            px(-10.)
        } else {
            return;
        };
        let step = if self.scroll.is_mirrored() {
            -step
        } else {
            step
        };
        let offset = self.scroll.offset();
        self.scroll
            .set_offset(point((offset.x + step).clamp(-max, px(0.)), offset.y));
    }
}

#[derive(Default)]
pub(super) struct PresetState {
    pub(super) kept: Presets,
    /// The built-in ones on this machine, as `history_build_presets` made them.
    pub(super) built: Vec<BuiltIn>,
    /// The one the lanes are of; empty before they are read.
    pub(super) shown: String,
    pub(super) naming: Option<Naming>,
    pub(super) strip: Rc<Strip>,
    /// The notice about the last change, which alone can be taken back.
    notice: Option<u64>,
    /// Whether the tabs do not all fit, as last drawn.
    overflow: bool,
}

impl PresetState {
    fn layout(&self, id: &str) -> Option<Layout> {
        self.kept.layout(&self.built, id)
    }

    fn part(&self, id: &str) -> &'static str {
        if self.kept.is_own(id) { OWN } else { SHIPPED }
    }
}

impl Desktop {
    /// The presets from the preferences, once; a layout from before there
    /// were any becomes one.
    pub(super) fn history_restore_presets(&mut self) {
        let get = |key: &str| self.prefs.get::<Value>(key, Value::Null);
        self.perf.history.presets.kept = Presets::load(
            &get(PREF),
            &get(LANES_PREF),
            &get(SORT_PREF),
            &label("history.preset.mine"),
        );
    }

    /// The disk with Windows on it, and whether there is a battery, as the
    /// sample has them; none before the first one.
    pub(super) fn history_preset_devices(&self) -> Option<(bool, Option<String>)> {
        let hardware = &self.snapshot.as_ref()?.hardware;
        let disk = argus_core::history::system_disk(hardware);
        Some((!hardware.batteries.is_empty(), disk))
    }

    /// Makes the built-in presets anew from the readings recorded and the
    /// devices there are, and shows what has come of the one on screen.
    pub(super) fn history_build_presets(&mut self) {
        let devices = self.history_preset_devices();
        self.perf.history.catalogue_devices.clone_from(&devices);
        let (battery, system) = devices.unzip();
        let history = &self.perf.history;
        let readings = &history.readings;
        let device = |id: &'_ str, kind: &str, part: &str| -> Option<String> {
            let id = id.strip_prefix(kind)?.strip_suffix(part)?;
            (!id.is_empty()).then(|| id.to_owned())
        };
        let of = |kind: &str, part: &str| {
            let ids = readings.iter().filter(|r| r.recorded);
            ids.filter_map(|r| device(&r.id, kind, part))
                .collect::<Vec<_>>()
        };
        let (gpus, npus) = (of("gpu.", ".util"), of("npu.", ".util"));
        // The disk with Windows on it, or the first recorded while that is
        // not known.
        let disks = of("disk.", ".active");
        let system = system
            .flatten()
            .filter(|id| disks.contains(id))
            .or_else(|| disks.first().cloned());
        let machine = Machine {
            recorded: readings
                .iter()
                .filter(|r| r.recorded)
                .map(|r| r.id.as_str())
                .collect(),
            gpus: gpus.iter().map(String::as_str).collect(),
            npus: npus.iter().map(String::as_str).collect(),
            npu: readings.iter().any(|r| r.id == "npu"),
            system_disk: system.as_deref(),
            // Before the first sample: as it was when last used.
            battery: battery.unwrap_or(history.presets.kept.chosen() == Some("battery")),
        };
        self.perf.history.presets.built = built_in(&machine);
        self.history_follow_preset(false);
    }

    /// Shows the preset chosen as it is now: another one's lanes at once, or
    /// what has changed of the one on screen, easing there with `motion`.
    fn history_follow_preset(&mut self, motion: bool) {
        // The lanes stay under a drag; what it leaves is looked at again.
        if self.perf.history.drag.is_some() {
            return;
        }
        let presets = &mut self.perf.history.presets;
        let id = presets.kept.current(&presets.built);
        let Some(layout) = presets.layout(&id) else {
            return;
        };
        if presets.shown != id {
            presets.shown = id;
            presets.strip.reveal.set(true);
            self.perf.history.replace_lanes(&layout.lanes);
            self.perf.history.arriving = true;
            let top = point(px(0.), px(0.));
            self.perf.history.lanes_scroll.set_offset(top);
        } else if !same_lanes(&self.perf.history.layout_lanes(), &layout.lanes) {
            self.perf.history.adjust_lanes(&layout.lanes, motion);
        }
        self.history_show_order(&layout.sort);
    }

    /// The table in the preset's order, kept where every table keeps its own.
    fn history_show_order(&mut self, order: &Order) {
        let value = json!({"id": order.id, "desc": order.desc});
        let first = json!({"id": "cpu", "desc": true});
        let saved = self.prefs.get::<Value>(SORT_PREF, Value::Null);
        if saved != value && !(saved.is_null() && value == first) {
            self.prefs.set(SORT_PREF, value);
        }
    }

    /// The table was ordered another way by its heading.
    pub(super) fn history_keep_order(&mut self, id: &str, descending: bool) {
        let order = Order {
            id: id.to_owned(),
            desc: descending,
        };
        let presets = &mut self.perf.history.presets;
        let shown = presets.shown.clone();
        if presets.kept.keep_sort(&presets.built, &shown, &order) {
            self.history_save_presets();
        }
    }

    /// Writes the presets, and the lanes on screen for earlier versions.
    fn history_save_presets(&mut self) {
        for (key, value) in [
            (PREF, self.perf.history.presets.kept.saved()),
            (LANES_PREF, self.perf.history.saved_lanes()),
        ] {
            if self.prefs.get::<Value>(key, Value::Null) != value {
                self.prefs.set(key, value);
            }
        }
    }

    /// The lanes were arranged another way: kept with the preset at once.
    /// What was taken away (`removed` says what) can be brought back from
    /// its notice; the first change of all says that changes are kept.
    pub(super) fn history_keep_lanes(&mut self, removed: Option<String>) {
        if self.perf.history.source != Source::System {
            self.history_save_lanes();
            return;
        }
        let lanes = self.perf.history.layout_lanes();
        let presets = &mut self.perf.history.presets;
        let mut before = presets.kept.clone();
        let shown = presets.shown.clone();
        if !presets.kept.keep_lanes(&presets.built, &shown, &lanes) {
            return;
        }
        let text = removed.or_else(|| {
            let first = !std::mem::replace(&mut self.perf.history.presets.kept.told, true);
            first.then(|| {
                tr!(
                    "history.preset.told",
                    name = self.history_preset_name(&shown)
                )
            })
        });
        before.told = self.perf.history.presets.kept.told;
        self.history_save_presets();
        self.history_drop_notice();
        if let Some(text) = text {
            self.history_tell(text, Some(before), None);
        }
    }

    /// Another change: the one before can no longer be taken back alone.
    fn history_drop_notice(&mut self) {
        if let Some(id) = self.perf.history.presets.notice.take() {
            self.dismiss_toast(id);
        }
    }

    /// Says what was done, with a button that takes it back (`before`) and
    /// another one (`more`) ahead of it.
    fn history_tell(
        &mut self,
        text: String,
        before: Option<Presets>,
        more: Option<(String, Handler)>,
    ) {
        self.history_drop_notice();
        let undo = before.map(|before| {
            let undo: Handler = Rc::new(move |this, window, cx| {
                this.perf.history.presets.kept = before.clone();
                this.history_presets_changed(window, cx);
            });
            (label("processes.leak.undo"), undo)
        });
        let actions = more.into_iter().chain(undo).collect::<Vec<_>>();
        let id = self.toast_with(ToastKind::Info, text, 8000, actions);
        self.perf.history.presets.notice = Some(id);
    }

    /// Shows and saves the presets as they are now.
    fn history_presets_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.history_drop_notice();
        self.perf.history.drag = None;
        let motion = self.history_motion(cx);
        self.history_follow_preset(motion);
        self.history_save_presets();
        self.load_history(window, cx);
        cx.notify();
    }

    /// What a preset is called: its own name, or the built-in one's.
    pub(super) fn history_preset_name(&self, id: &str) -> String {
        let presets = &self.perf.history.presets;
        if let Some(name) = presets.kept.own_name(id) {
            return name.to_owned();
        }
        let built = presets.built.iter().find(|preset| preset.id == id);
        built.map_or_else(String::new, |preset| {
            self.history_built_in_name(preset.kind, preset.lead.as_deref())
        })
    }

    fn history_built_in_name(&self, kind: Kind, lead: Option<&str>) -> String {
        match lead.and_then(|lead| self.history_reading(lead)) {
            Some(reading) if kind != Kind::Overview => reading.name.clone(),
            _ => label("history.preset.overview"),
        }
    }

    /// The readings the tabs show and, in a short window, those of every
    /// preset with a tab: read along, a preset shows its curves at once.
    pub(super) fn history_preset_readings(&self, span: i64) -> Vec<String> {
        let presets = &self.perf.history.presets;
        let shown = presets.kept.shown(&presets.built);
        let mut ids: Vec<String> = shown.iter().filter_map(|tab| tab.lead.clone()).collect();
        if span <= AHEAD {
            for layout in shown.iter().filter_map(|tab| presets.layout(&tab.id)) {
                for lane in layout.lanes {
                    ids.push(lane.reading);
                    ids.extend(lane.overlay);
                }
                if ids.len() >= AHEAD_KEYS {
                    break;
                }
            }
        }
        ids
    }

    pub(super) fn history_preset_command(
        &mut self,
        command: PresetCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Another tab's name is kept as typed.
        if !matches!(command, PresetCommand::List) {
            self.history_named(true, window, cx);
        }
        let presets = &mut self.perf.history.presets;
        let before = presets.kept.clone();
        match command {
            PresetCommand::Pick(id) => {
                presets.strip.reveal.set(true);
                if presets.shown == id {
                    return cx.notify();
                }
                presets.kept.pick(&id);
                self.history_presets_changed(window, cx);
            }
            PresetCommand::Create(source) => self.history_create_preset(&source, window, cx),
            PresetCommand::Restore(id) => {
                presets.kept.restore(&id);
                self.history_presets_changed(window, cx);
                let name = self.history_preset_name(&id);
                let text = tr!("history.preset.restored", name = name);
                self.history_tell(text, Some(before), None);
            }
            PresetCommand::MakeDefault(id) => {
                presets.kept.make_default(&id);
                self.history_presets_changed(window, cx);
                let name = self.history_preset_name(&id);
                let text = tr!("history.preset.madeDefault", name = name);
                self.history_tell(text, Some(before), None);
            }
            PresetCommand::Rename(id) => {
                if presets.kept.is_own(&id) {
                    presets.kept.pick(&id);
                    self.history_presets_changed(window, cx);
                    self.history_name_preset(id, None, window, cx);
                }
            }
            PresetCommand::Drop(id) => {
                let name = self.history_preset_name(&id);
                let presets = &mut self.perf.history.presets;
                let text = if presets.kept.is_own(&id) {
                    tr!("history.preset.deleted", name = name)
                } else {
                    tr!("history.preset.hidden", name = name)
                };
                if presets.kept.drop_tab(&presets.built, &id) {
                    self.history_presets_changed(window, cx);
                    self.history_tell(text, Some(before), None);
                }
            }
            PresetCommand::Toggle { id, menu } => {
                let tabs = presets.kept.all(&presets.built);
                let hidden = tabs.iter().any(|tab| tab.id == id && tab.hidden);
                if hidden {
                    presets.kept.show(&id);
                } else {
                    presets.kept.drop_tab(&presets.built, &id);
                }
                self.history_presets_changed(window, cx);
                let items = match &menu {
                    Some(id) => self.history_preset_menu(id),
                    None => self.history_preset_list(),
                };
                self.update_popup(items);
            }
            PresetCommand::RestoreBuiltIn => {
                presets.kept.restore_built_in();
                self.history_presets_changed(window, cx);
                let text = label("history.preset.restoredAll");
                self.history_tell(text, Some(before), None);
            }
            PresetCommand::List => {
                let items = self.history_preset_list();
                let anchor = "history-preset-list";
                self.open_anchored(items, anchor, layout::Side::Below, window, cx);
            }
        }
    }

    /// A new preset of what `source` shows, on screen with its name ready to
    /// be typed over.
    fn history_create_preset(&mut self, source: &str, window: &mut Window, cx: &mut Context<Self>) {
        let presets = &mut self.perf.history.presets;
        if presets.kept.full() {
            let text = tr!("history.preset.full", limit = MAX_OWN);
            self.notify_toast(ToastKind::Info, text);
            return cx.notify();
        }
        let before = presets.kept.clone();
        let Some(layout) = presets.layout(source) else {
            return;
        };
        let name = presets
            .kept
            .free_name(|n| tr!("history.preset.numbered", number = n));
        let Some(id) = presets.kept.create(layout, &name) else {
            return;
        };
        // The lanes on screen are its own already: they go on as they are.
        if presets.shown == source {
            presets.shown.clone_from(&id);
            presets.strip.reveal.set(true);
        }
        self.history_presets_changed(window, cx);
        self.history_name_preset(id, Some((before, source.to_owned())), window, cx);
    }

    /// Puts a box in the tab of `id`, its name selected in it.
    fn history_name_preset(
        &mut self,
        id: String,
        fresh: Option<(Presets, String)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = self.history_preset_name(&id);
        let input = match self.overlay.inputs.get(NAME).cloned() {
            Some(input) => input,
            None => {
                let input = cx.new(|cx| InputState::new(window, cx));
                self.subscriptions.push(cx.subscribe_in(
                    &input,
                    window,
                    |this, _, event, window, cx| match event {
                        InputEvent::Change => this.history_redraw(window, cx),
                        // Left by a click elsewhere, the name is kept too.
                        InputEvent::PressEnter { .. } | InputEvent::Blur => {
                            this.history_named(true, window, cx)
                        }
                        _ => {}
                    },
                ));
                self.overlay.inputs.insert(NAME.into(), input.clone());
                input
            }
        };
        input.update(cx, |state, cx| state.set_value(name, window, cx));
        self.perf.history.presets.naming = Some(Naming { id, fresh });
        self.perf.history.presets.strip.reveal.set(true);
        Self::focus_search_input(&input, window, cx);
        cx.notify();
    }

    /// The box is done with: its name kept, or with Esc (`keep` false) left
    /// as it was, and a preset just made taken back.
    pub(super) fn history_named(
        &mut self,
        keep: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(naming) = self.perf.history.presets.naming.take() else {
            return;
        };
        let typed = self.overlay.inputs.get(NAME).map(|input| {
            let state = input.read(cx);
            (
                state.value().to_string(),
                state.focus_handle(cx).is_focused(window),
            )
        });
        let (typed, focused) = typed.unwrap_or_default();
        if focused {
            self.nav.focus.focus(window, cx);
        }
        if !keep {
            if let Some((before, _)) = naming.fresh {
                let presets = &mut self.perf.history.presets;
                presets.kept = before;
                // Back on what it was made of, whose lanes these are.
                presets.shown = presets.kept.current(&presets.built);
            }
            return self.history_presets_changed(window, cx);
        }
        self.perf.history.presets.kept.rename(&naming.id, &typed);
        self.history_save_presets();
        cx.notify();
        let Some((_, source)) = naming.fresh else {
            return;
        };
        let name = self.history_preset_name(&naming.id);
        let presets = &self.perf.history.presets;
        if !presets.kept.changed(&presets.built, &source) {
            let text = tr!("history.preset.created", name = name);
            return self.history_tell(text, None, None);
        }
        // What the new preset was made of was arranged for it, as like as
        // not: its own layout is one click away.
        let of = self.history_preset_name(&source);
        let text = tr!("history.preset.createdFrom", name = name, source = of);
        let restore: Handler = Rc::new(move |this, window, cx| {
            let command = PresetCommand::Restore(source.clone());
            this.history_preset_command(command, window, cx);
        });
        let button = tr!("history.preset.restoreOf", name = of);
        self.history_tell(text, None, Some((button, restore)));
    }

    /// The menu of a preset's tab.
    fn history_preset_menu(&self, id: &str) -> Vec<MenuItem> {
        let presets = &self.perf.history.presets;
        let own = presets.kept.is_own(id);
        let item = |key: &str, command: PresetCommand| {
            MenuItem::new(
                label(key),
                FrontendAction::History(Command::Preset(command)),
            )
        };
        let (id, name) = (id.to_owned(), self.history_preset_name(id));
        let can_drop = presets.kept.can_drop(&presets.built, &id);
        let mut items = vec![
            item(
                "history.preset.restoreLayout",
                PresetCommand::Restore(id.clone()),
            )
            .icon("ResetIcon")
            .disabled(!presets.kept.restorable(&id)),
        ];
        if own {
            items.push(
                item(
                    "history.preset.makeDefault",
                    PresetCommand::MakeDefault(id.clone()),
                )
                .icon("SaveIcon")
                .disabled(!presets.kept.restorable(&id)),
            );
        }
        items.push(
            item("history.preset.saveAs", PresetCommand::Create(id.clone()))
                .icon("CopyPlusIcon")
                .disabled(presets.kept.full()),
        );
        items.push(MenuItem::separator());
        if own {
            items.push(
                item("history.preset.rename", PresetCommand::Rename(id.clone()))
                    .icon("PenIcon")
                    .hint("F2"),
            );
            items.push(
                item("history.preset.delete", PresetCommand::Drop(id.clone()))
                    .icon("TrashIcon")
                    .disabled(!can_drop),
            );
        } else {
            let hide = FrontendAction::History(Command::Preset(PresetCommand::Drop(id.clone())));
            items.push(
                MenuItem::new(tr!("history.preset.hide", name = name), hide)
                    .icon("EyeOffIcon")
                    .disabled(!can_drop),
            );
        }
        items.push(self.history_shown_presets(Some(id)));
        items
    }

    /// Every built-in preset there is here, checked while it has a tab.
    fn history_shown_presets(&self, menu: Option<String>) -> MenuItem {
        let presets = &self.perf.history.presets;
        let tabs = presets.kept.all(&presets.built);
        let choices = tabs
            .iter()
            .filter(|tab| tab.kind.is_some())
            .map(|tab| {
                let toggle = PresetCommand::Toggle {
                    id: tab.id.clone(),
                    menu: menu.clone(),
                };
                MenuItem::new(
                    self.history_preset_name(&tab.id),
                    FrontendAction::History(Command::Preset(toggle)),
                )
                .checked(!tab.hidden)
                // The last one with a tab stays.
                .disabled(!tab.hidden && !presets.kept.can_drop(&presets.built, &tab.id))
                .stay()
            })
            .collect();
        MenuItem::new(label("history.preset.shown"), FrontendAction::CloseOverlay)
            .icon("ListIcon")
            .submenu(choices)
    }

    /// Every preset with a tab, to go to: the tabs that do not fit too.
    fn history_preset_list(&self) -> Vec<MenuItem> {
        let presets = &self.perf.history.presets;
        let tabs = presets.kept.shown(&presets.built);
        let mut items = tabs
            .iter()
            .map(|tab| {
                let pick = PresetCommand::Pick(tab.id.clone());
                MenuItem::new(
                    self.history_preset_name(&tab.id),
                    FrontendAction::History(Command::Preset(pick)),
                )
                .checked(tab.id == presets.shown)
            })
            .collect::<Vec<_>>();
        // One's own after a line.
        if let Some(at) = tabs.iter().position(|tab| tab.kind.is_none())
            && at > 0
        {
            items.insert(at, MenuItem::separator());
        }
        items.push(MenuItem::separator());
        items.push(self.history_shown_presets(None));
        items
    }

    /// What the "More" menu offers of the presets.
    pub(super) fn history_preset_more(&self) -> MenuItem {
        MenuItem::new(
            label("history.preset.restoreAll"),
            FrontendAction::History(Command::Preset(PresetCommand::RestoreBuiltIn)),
        )
        .icon("ResetIcon")
        .disabled(!self.perf.history.presets.kept.built_in_touched())
    }

    /// F2 names one of one's own, Esc leaves the box. Whether the key was
    /// taken; None while no name is typed.
    pub(super) fn history_preset_key(
        &mut self,
        key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<bool> {
        if self.perf.history.presets.naming.is_some() {
            if key == "escape" {
                self.history_named(false, window, cx);
            }
            return Some(key == "escape");
        }
        let shown = self.perf.history.presets.shown.clone();
        if key == "f2"
            && self.perf.history.source == Source::System
            && self.perf.history.presets.kept.is_own(&shown)
        {
            self.history_preset_command(PresetCommand::Rename(shown), window, cx);
            return Some(true);
        }
        None
    }

    /// The presets for the test controls (`inspectLayout.history.presets`).
    pub(super) fn history_presets_inspect(&self) -> Value {
        let presets = &self.perf.history.presets;
        let tabs = presets.kept.all(&presets.built);
        let (scroll, strip) = (&presets.strip.scroll, &presets.strip);
        let view = scroll.bounds();
        let shown = strip
            .order
            .bounds(LIST, presets.part(&presets.shown), &presets.shown);
        json!({
            "current": presets.shown,
            "tabs": tabs.iter().filter(|tab| !tab.hidden).map(|tab| json!({
                "id": tab.id,
                "name": self.history_preset_name(&tab.id),
                "changed": tab.changed,
            })).collect::<Vec<_>>(),
            "hidden": tabs.iter().filter(|tab| tab.hidden).map(|tab| &tab.id).collect::<Vec<_>>(),
            "naming": presets.naming.as_ref().map(|naming| &naming.id),
            "overflow": presets.overflow,
            "scroll": [f32::from(scroll.offset().x).abs(), f32::from(scroll.max_offset().x)],
            // Whether the tab on screen is wholly in view.
            "inView": shown.is_some_and(|tab| {
                tab.left() >= view.left() - px(1.) && tab.right() <= view.right() + px(1.)
            }),
        })
    }

    /// Takes a dragged tab along; whether `moved` has come true.
    pub(super) fn history_preset_drag(
        &mut self,
        id: &str,
        start: Point<Pixels>,
        moved: bool,
        at: Point<Pixels>,
        cx: &App,
    ) -> bool {
        let presets = &self.perf.history.presets;
        let strip = &presets.strip;
        if !moved && (at - start).magnitude() <= 6. {
            return false;
        }
        if !moved {
            let part = presets.part(id);
            let order = presets
                .kept
                .shown(&presets.built)
                .into_iter()
                .map(|tab| tab.id)
                .filter(|id| presets.part(id) == part)
                .collect();
            let left = strip.order.bounds(LIST, part, "").map(|part| part.left());
            strip
                .taken
                .set(left.map(|left| (strip.scroll.offset().x, left)));
            strip.glide.set(None);
            let flow = Flow::Lines {
                gap: GAP,
                line_gap: GAP,
            };
            strip.order.press(start);
            strip.order.take(LIST, part, id, flow, order, at);
        }
        strip.scroll_toward(at);
        // The places of a flowing list are counted from the left.
        let glide = self.history_motion(cx) && !is_right_to_left_interface();
        strip.order.follow(strip.pointer(at), glide, Instant::now());
        true
    }

    /// Lets a dragged tab go where it is, or shows the one clicked.
    pub(super) fn history_preset_drop(
        &mut self,
        id: String,
        moved: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let motion = self.history_motion(cx) && !is_right_to_left_interface();
        let presets = &mut self.perf.history.presets;
        if !moved {
            self.history_preset_command(PresetCommand::Pick(id), window, cx);
            return;
        }
        let scrolled = presets
            .strip
            .taken
            .take()
            .is_some_and(|(offset, _)| offset != presets.strip.scroll.offset().x);
        let lift = presets
            .strip
            .order
            .release(motion && !scrolled, Instant::now());
        if let Some(order) = lift.as_ref().and_then(|lift| lift.moved()) {
            presets.kept.arrange(&presets.built, order);
            self.history_save_presets();
        }
    }

    /// The presets' tabs, what makes another and, while the one on screen is
    /// not as it was made, what gives its default back.
    pub(super) fn history_preset_bar(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let now = Instant::now();
        let bits = self.history_bits();
        let font = theme::font(13.);
        let presets = &self.perf.history.presets;
        let strip = presets.strip.clone();
        let mut tabs = presets.kept.shown(&presets.built);
        let lift = strip.order.lifted(LIST);
        if let Some(lift) = &lift {
            let turn = |tab: &Tab| lift.order.iter().position(|id| *id == tab.id);
            let mut dragged: Vec<Tab> = Vec::new();
            tabs.retain(|tab| {
                let of = turn(tab).is_some();
                if of {
                    dragged.push(tab.clone());
                }
                !of
            });
            dragged.sort_by_key(turn);
            if lift.part == SHIPPED {
                dragged.append(&mut tabs);
                tabs = dragged;
            } else {
                tabs.append(&mut dragged);
            }
        }
        let faces = tabs
            .iter()
            .map(|tab| self.history_preset_face(tab, bits, font, window, cx))
            .collect::<Vec<_>>();

        // The bar's room, and what stands beside the tabs: with the button
        // that gives a default back counted in whether or not it shows, so
        // that the tabs do not change as it comes.
        let content = f32::from(self.perf.history.geometry.borrow().content.size.width);
        let room = content - 24. - scrollbar::SIZE;
        let wide = content <= 0. || room >= WIDE;
        let words = |key: &str| f32::from(theme::text_width(&label(key), font, window, cx));
        let restore_width = if wide {
            words("history.preset.restore") + 14. + 6. + 18.
        } else {
            32.
        };
        let beside = restore_width + words("history.add.button") + 14. + 6. + 26. + 32. + 4. * 4.;
        let between = |values: bool| {
            let widths = faces.iter().map(|face| face.width(values)).sum::<f32>();
            let split = faces.iter().any(|face| face.own) && faces.iter().any(|face| !face.own);
            widths
                + GAP * faces.len().saturating_sub(1) as f32
                + if split { DIVIDER - GAP } else { 0. }
        };
        let values = content <= 0. || between(true) <= room - beside;
        let overflow = content > 0. && between(false) > room - beside;
        self.perf.history.presets.overflow = overflow;
        if strip.step(now) || strip.order.moving(now) {
            window.request_animation_frame();
        }

        let shown = self.perf.history.presets.shown.clone();
        let naming = self
            .perf
            .history
            .presets
            .naming
            .as_ref()
            .map(|naming| naming.id.clone());
        let mut lifted = None;
        let mut parts = [(SHIPPED, Vec::new()), (OWN, Vec::new())];
        for face in faces {
            let part = usize::from(face.own);
            let list = parts[part].0;
            let id = face.id.clone();
            let at = || {
                canvas(strip.order.recorder(LIST, list, &id), |_, _, _, _| {})
                    .absolute()
                    .inset_0()
            };
            let on = shown == id;
            let element = if naming.as_ref() == Some(&id) {
                self.history_preset_box(&face, window, cx)
                    .child(at())
                    .into_any_element()
            } else if let Some(lift) = lift.as_ref().filter(|lift| lift.key == id) {
                lifted = Some((
                    part,
                    lift.clone(),
                    self.history_preset_tab(&face, on, values, cx)
                        .into_any_element(),
                ));
                // Its place, to drop it into.
                div()
                    .relative()
                    .flex_none()
                    .w(lift.start.size.width)
                    .h(px(HEIGHT))
                    .rounded(px(6.))
                    .border_1()
                    .border_dashed()
                    .border_color(p.accent.opacity(0.5))
                    .bg(p.accent.opacity(0.06))
                    .child(at())
                    .into_any_element()
            } else {
                let offset = strip.order.offset(LIST, list, &id, now);
                let tab = self
                    .history_preset_tab(&face, on, values, cx)
                    .child(at())
                    .child(layout::anchor_probe(
                        format!("history-preset-{id}"),
                        self.nav.anchors.clone(),
                    ));
                shifted(tab, offset, 1.).into_any_element()
            };
            parts[part].1.push(element);
        }
        let split = parts.iter().all(|(_, tabs)| !tabs.is_empty());
        let mut row = div()
            .id("history-preset-tabs")
            .min_w_0()
            .flex_shrink(1.)
            .flex()
            .items_center()
            .track_scroll(&strip.scroll)
            .overflow_x_scroll()
            .role(Role::TabList)
            .aria_label(label("history.preset.all"))
            .on_scroll(cx.listener({
                let strip = strip.clone();
                move |this, event: &ScrollEvent, window, cx| {
                    // An upright wheel moves the tabs along.
                    let max = strip.scroll.max_offset().x;
                    let width = strip.scroll.bounds().size.width;
                    let delta = event.pixel_delta_in(
                        window.line_height(),
                        size(width, width),
                        window.scale_factor(),
                    );
                    if max <= px(0.) || delta.y == px(0.) || delta.x != px(0.) {
                        return;
                    }
                    strip.glide.set(None);
                    let offset = strip.scroll.offset();
                    let x = (offset.x + delta.y).clamp(-max, px(0.));
                    if x != offset.x {
                        strip.scroll.set_offset(point(x, offset.y));
                        cx.stop_propagation();
                        this.history_redraw(window, cx);
                    }
                }
            }));
        for (index, (list, tabs)) in parts.into_iter().enumerate() {
            if tabs.is_empty() {
                continue;
            }
            if index == 1 && split {
                row = row.child(
                    div()
                        .flex_none()
                        .w(px(1.))
                        .h(px(18.))
                        .mx(px((DIVIDER - 1.) / 2.))
                        .bg(p.stroke_strong),
                );
            }
            let mut group = div()
                .relative()
                .flex_none()
                .flex()
                .items_center()
                .gap(px(GAP))
                .child(
                    canvas(strip.order.recorder(LIST, list, ""), |_, _, _, _| {})
                        .absolute()
                        .inset_0(),
                )
                .children(tabs);
            if let Some((_, lift, element)) = lifted.take_if(|(part, ..)| *part == index)
                && let Some(part) = strip.order.bounds(LIST, list, "")
            {
                // Along the strip only, between its part's ends.
                let left = strip.taken.get().map_or(part.left(), |(_, left)| left);
                let room = (part.size.width - lift.start.size.width).max(px(0.));
                let x = (lift.origin().x - left).clamp(px(0.), room);
                group = group.child(
                    div()
                        .absolute()
                        .left_at(x)
                        .top_0()
                        .rounded(px(6.))
                        .bg(p.layer)
                        .border_1()
                        .border_color(p.accent.opacity(0.6))
                        .cursor_grabbing()
                        .child(element),
                );
            }
            row = row.child(group);
        }
        let motion = self.history_motion(cx);
        let part = self.perf.history.presets.part(&shown);
        let settle = canvas(
            {
                let (strip, shown) = (strip.clone(), shown.clone());
                move |_, window, _| strip.settle(part, &shown, motion, window)
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_0();
        let (offset, max) = (strip.scroll.offset().x, strip.scroll.max_offset().x);
        let arrow = |this: &Self, on: bool, cx: &mut Context<Self>| {
            let (id, glyph, key, there) = if on {
                (
                    "history-presets-on",
                    "ChevronRight",
                    "history.preset.forward",
                    offset > -max + px(0.5),
                )
            } else {
                (
                    "history-presets-back",
                    "ChevronLeft",
                    "history.preset.back",
                    offset < px(-0.5),
                )
            };
            let strip = strip.clone();
            this.btn_small(id, "", Some(glyph), Tone::Ghost)
                .relative()
                .inert_dimmed(!there)
                .accessibility_label(label(key))
                .tooltip(move |window, cx| widgets::tooltip(label(key), window, cx))
                .child(layout::anchor_probe(id, this.nav.anchors.clone()))
                .on_click(cx.listener(move |this, _, window, cx| {
                    strip.turn(on, this.history_motion(cx));
                    this.history_redraw(window, cx);
                }))
        };
        let changed = {
            let presets = &self.perf.history.presets;
            presets.kept.changed(&presets.built, &shown)
        };
        let act = |command: PresetCommand| {
            cx.listener(move |this, _: &ClickEvent, window, cx| {
                this.history_preset_command(command.clone(), window, cx);
            })
        };
        let (create, restore, list) = (
            act(PresetCommand::Create(shown.clone())),
            act(PresetCommand::Restore(shown.clone())),
            act(PresetCommand::List),
        );
        let back = overflow.then(|| arrow(self, false, cx));
        let on = overflow.then(|| arrow(self, true, cx));
        let tip = tr!(
            "history.preset.restoreTitle",
            name = self.history_preset_name(&shown)
        );
        div()
            .flex_none()
            .h(px(HEIGHT))
            .flex()
            .items_center()
            .gap(px(4.))
            .children(back)
            .child(row)
            .child(settle)
            .children(on)
            .when(overflow, |bar| {
                bar.child(
                    self.btn_small("history-preset-list", "", Some("ListIcon"), Tone::Ghost)
                        .relative()
                        .accessibility_label(label("history.preset.all"))
                        .tooltip(|window, cx| {
                            widgets::tooltip(label("history.preset.all"), window, cx)
                        })
                        .child(layout::anchor_probe(
                            "history-preset-list",
                            self.nav.anchors.clone(),
                        ))
                        .on_click(list),
                )
            })
            .child(
                self.btn_small("history-preset-new", "", Some("PlusIcon"), Tone::Ghost)
                    .relative()
                    .accessibility_label(label("history.preset.new"))
                    .tooltip(|window, cx| widgets::tooltip(label("history.preset.new"), window, cx))
                    .child(layout::anchor_probe(
                        "history-preset-new",
                        self.nav.anchors.clone(),
                    ))
                    .on_click(create),
            )
            .child(div().flex_1())
            .when(changed, |bar| {
                let text = if wide {
                    label("history.preset.restore")
                } else {
                    String::new()
                };
                bar.child(
                    self.btn_small(
                        "history-preset-restore",
                        text,
                        Some("ResetIcon"),
                        Tone::Ghost,
                    )
                    .relative()
                    .text_color(p.muted)
                    .accessibility_label(tip.clone())
                    .tooltip(move |window, cx| widgets::tooltip(tip.clone(), window, cx))
                    .child(layout::anchor_probe(
                        "history-preset-restore",
                        self.nav.anchors.clone(),
                    ))
                    .on_click(restore),
                )
            })
            .child(self.history_add_lane(cx))
            .into_any_element()
    }

    fn history_preset_face(
        &self,
        tab: &Tab,
        bits: bool,
        size: Pixels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Face {
        let name = self.history_preset_name(&tab.id);
        let layout = self.perf.history.presets.layout(&tab.id);
        let lanes = layout.map_or_else(Vec::new, |layout| layout.lanes);
        let long = |id: &str| {
            self.history_reading(id)
                .map_or_else(|| id.to_owned(), |reading| reading.long.clone())
        };
        let mut tip = lanes
            .iter()
            .map(|lane| match &lane.overlay {
                Some(overlay) => format!("{} + {}", long(&lane.reading), long(overlay)),
                None => long(&lane.reading),
            })
            .collect::<Vec<_>>();
        if tab.changed {
            tip.push(label("history.preset.changed"));
        }
        let lead = tab.lead.as_deref().and_then(|id| self.history_reading(id));
        let (colors, value) = match lead {
            Some(reading) => {
                let value = self
                    .perf
                    .history
                    .points
                    .as_ref()
                    .zip(self.history_read_index())
                    .and_then(|(points, index)| reading.value(points, index))
                    .map_or_else(
                        || label("format.missing"),
                        |value| reading.format(value, bits),
                    );
                let samples = reading.widest_samples(bits);
                let slot = slot_width(&samples, size, FontWeight::SEMIBOLD, window, cx);
                (vec![reading.color], Some((value, slot, reading.recorded)))
            }
            None => {
                let colors = lanes.iter().take(STRIPES).map(|lane| {
                    self.history_reading(&lane.reading)
                        .map_or(self.nav.palette.faint, |reading| reading.color)
                });
                (colors.collect(), None)
            }
        };
        Face {
            id: tab.id.clone(),
            own: tab.kind.is_none(),
            text: theme::text_width(&name, size, window, cx),
            name,
            led: lead.is_some(),
            colors,
            value,
            changed: tab.changed,
            tip: tip.join("\n"),
        }
    }

    /// A preset's tab: its colours, its name, its reading's value now, and a
    /// dot while it is not as it was made.
    fn history_preset_tab(
        &self,
        face: &Face,
        on: bool,
        values: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let p = self.nav.palette;
        let (press, menu) = (face.id.clone(), face.id.clone());
        let (own, tip) = (face.own, SharedString::from(face.tip.clone()));
        let spoken = match &face.value {
            Some((value, ..)) => format!("{}, {value}", face.name),
            None => face.name.clone(),
        };
        div()
            .id(SharedString::from(format!("history-preset-{}", face.id)))
            .relative()
            .flex_none()
            .h(px(HEIGHT))
            .px(px(10.))
            .flex()
            .items_center()
            .gap(px(TAB_GAP))
            .rounded(px(6.))
            .border_1()
            .border_color(if on {
                p.stroke
            } else {
                gpui_kit::gpui::transparent_black()
            })
            .text_size(theme::font(13.))
            .text_color(if on { p.ink } else { p.muted })
            .whitespace_nowrap()
            .cursor_pointer()
            .when(on, |tab| tab.bg(p.control_face))
            // The one on screen has it too, for the pointer leaving it to be
            // told: it would come back hovered once another is.
            .hover(move |tab| {
                if on {
                    tab
                } else {
                    tab.bg(p.hover_strong).text_color(p.ink)
                }
            })
            .role(Role::Tab)
            .aria_selected(on)
            .aria_label(spoken)
            .child(face.swatch())
            .child(div().child(face.name.clone()))
            .when_some(
                face.value.as_ref().filter(|_| values),
                |tab, (value, slot, recorded)| {
                    tab.child(
                        div()
                            .min_w(*slot)
                            .text_right()
                            .text_color(if *recorded { p.ink } else { p.faint })
                            .when(*recorded, |value| value.font_weight(FontWeight::SEMIBOLD))
                            .font_features(theme::tabular())
                            .child(value.clone()),
                    )
                },
            )
            .when(face.changed, |tab| {
                tab.child(
                    div()
                        .absolute()
                        .top(px(4.))
                        .right(px(4.))
                        .size(px(5.))
                        .rounded_full()
                        .bg(p.accent),
                )
            })
            .when(on, |tab| {
                tab.child(
                    div()
                        .absolute()
                        .bottom_0()
                        .left_0()
                        .right_0()
                        .flex()
                        .justify_center()
                        .child(div().w(px(16.)).h(px(3.)).rounded(px(1.5)).bg(p.accent)),
                )
            })
            .tooltip(move |window, cx| widgets::tooltip(tip.clone(), window, cx))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    if own && event.click_count == 2 {
                        this.perf.history.drag = None;
                        let command = PresetCommand::Rename(press.clone());
                        this.history_preset_command(command, window, cx);
                        // The box keeps the focus the press would take.
                        cx.stop_propagation();
                        window.prevent_default();
                        return;
                    }
                    this.perf.history.drag = Some(Drag::Preset {
                        id: press.clone(),
                        start: event.position,
                        moved: false,
                    });
                    cx.notify();
                }),
            )
            .on_click(cx.listener(|this, _, window, cx| this.history_press_over(window, cx)))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                    let items = this.history_preset_menu(&menu);
                    this.open_popup(items, window, cx);
                    cx.stop_propagation();
                }),
            )
    }

    /// The tab of a preset being named: a box for its name.
    fn history_preset_box(&self, face: &Face, window: &Window, cx: &App) -> Div {
        let tab = div()
            .relative()
            .flex_none()
            .h(px(HEIGHT))
            .px(px(8.))
            .flex()
            .items_center()
            .gap(px(TAB_GAP))
            .child(face.swatch());
        let Some(input) = self.overlay.inputs.get(NAME) else {
            return tab;
        };
        let typed = theme::text_width(&input.read(cx).value(), theme::font(13.), window, cx);
        let width = (f32::from(typed) + 36.).clamp(120., 260.);
        tab.child(div().w(px(width)).child(self.text_field(
            input,
            widgets::input(input),
            label("history.preset.name").into(),
            true,
            window,
            cx,
        )))
    }
}

/// A tab as it will be drawn.
struct Face {
    id: String,
    own: bool,
    name: String,
    /// The name's width.
    text: Pixels,
    /// Shows one reading, rather than a layout of several.
    led: bool,
    colors: Vec<Hsla>,
    /// The reading's value, the room kept for it, and whether it is recorded.
    value: Option<(String, Pixels, bool)>,
    changed: bool,
    tip: String,
}

impl Face {
    fn swatch(&self) -> Div {
        if self.led {
            let color = self.colors.first().copied().unwrap_or_default();
            return div().size(px(8.)).flex_none().rounded(px(2.)).bg(color);
        }
        div().flex_none().flex().gap(px(STRIPE_GAP)).children(
            self.colors
                .iter()
                .map(|color| div().w(px(STRIPE)).h(px(12.)).rounded(px(1.)).bg(*color)),
        )
    }

    fn width(&self, values: bool) -> f32 {
        let swatch = if self.led {
            8.
        } else {
            let count = self.colors.len() as f32;
            count * STRIPE + (count - 1.).max(0.) * STRIPE_GAP
        };
        let value = self.value.as_ref().filter(|_| values);
        TAB_SIDES
            + swatch
            + TAB_GAP
            + f32::from(self.text)
            + value.map_or(0., |(_, slot, _)| f32::from(*slot) + TAB_GAP)
    }
}
