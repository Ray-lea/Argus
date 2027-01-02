//! The rules window: the programs that get their priorities, efficiency mode
//! and CPU cores as they start, on a window of its own beside the main one.
//!
//! It lists the rules (`list`), edits the one shown (`editor`) and offers the
//! programs to make one for (`programs`). The window draws what the desktop
//! holds and is told of every sample; its commands go out with the main
//! window (`in_main`), which is there to take their answers however soon this
//! one closes.
use super::dialogs::{CoreHost, CorePicker};
use super::tool_window::ToolWindow;
use super::*;
use crate::frontend::backend::settings_edit::{self, SettingsEdit};
use argus_core::rules::{ProcessRule, RuleCores, RulePower, Unfit};
use argus_view_logic::cores::{Layout, Picker};
use argus_view_logic::rules as logic;
use gpui_kit::component::ActiveTheme as _;

mod editor;
mod list;
mod programs;
mod verification;

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::frontend) enum CoreSlot {
    #[default]
    Base,
    Launch,
}

impl CoreSlot {
    fn get(self, rule: &ProcessRule) -> &Option<RuleCores> {
        match self {
            Self::Base => &rule.cores,
            Self::Launch => &rule.schedule.launch,
        }
    }
    fn save(self, rule: &mut ProcessRule, value: Option<RuleCores>) {
        match self {
            Self::Base => rule.cores = value,
            Self::Launch => rule.schedule.launch = value,
        }
    }
}

/// The window's size at first, and the least it can be made.
const SIZE: Size<f32> = Size {
    width: 980.,
    height: 700.,
};
const LEAST: Size<f32> = Size {
    width: 720.,
    height: 460.,
};
/// How long cores chosen one after another are gathered before they are saved.
const SAVE_AFTER: Duration = Duration::from_millis(400);
/// How long a rule just deleted can be brought back.
const UNDO_FOR: Duration = Duration::from_secs(8);
/// How often what the rules have done is read.
const POLL: Duration = Duration::from_secs(1);

/// What to show as the window opens or comes to the front.
pub(in crate::frontend) enum Show {
    /// The rules as they were last shown.
    Rules,
    Power(RulePower),
    /// A rule, by its id.
    Rule(String),
}

/// The window, while it is open.
struct Open {
    handle: AnyWindowHandle,
    view: WeakEntity<RulesWindow>,
    /// The box that narrows the list of rules.
    filter: Entity<InputState>,
    /// The box that names the program to add.
    program: Entity<InputState>,
}

/// A rule just deleted, and where it was.
struct Removed {
    rule: ProcessRule,
    at: usize,
    when: Instant,
}

/// Each core row owns its picker and any edits still being saved.
#[derive(Default)]
pub(in crate::frontend) struct CoreEdit {
    /// The cores of the rule shown as they are being chosen.
    pub(in crate::frontend) cores: Option<CorePicker>,
    /// The cores chosen for it: ahead of the rule until they are saved.
    chosen: Option<RuleCores>,
    /// The rule `chosen` was taken from, and the cores that had.
    chosen_from: Option<(String, Option<RuleCores>)>,
    /// Why the cores it asks for can't be had on this processor.
    unfit: Option<Unfit>,
    /// The map of the cores is open though the rule keeps to none.
    map: bool,
    saving: Option<Task<()>>,
}

impl std::ops::Index<CoreSlot> for Rules {
    type Output = CoreEdit;
    fn index(&self, slot: CoreSlot) -> &CoreEdit {
        match slot {
            CoreSlot::Base => &self.base,
            CoreSlot::Launch => &self.launch,
        }
    }
}

impl std::ops::IndexMut<CoreSlot> for Rules {
    fn index_mut(&mut self, slot: CoreSlot) -> &mut CoreEdit {
        match slot {
            CoreSlot::Base => &mut self.base,
            CoreSlot::Launch => &mut self.launch,
        }
    }
}

/// The rules window and what it shows.
#[derive(Default)]
pub(in crate::frontend) struct Rules {
    open: Option<Open>,
    opening: bool,
    /// The rule shown, by its id.
    shown: Option<String>,
    /// Whether the programs to add are shown in its place.
    adding: bool,
    /// The program picked with the arrow keys, by its name.
    picked: Option<String>,
    base: CoreEdit,
    launch: CoreEdit,
    power: RulePower,
    duration: Option<(String, Entity<InputState>)>,
    removed: Option<Removed>,
    /// Why the rules could not be saved.
    error: Option<String>,
    polled: Option<Instant>,
    game_help: bool,
    detail: Option<String>,
    warned: std::collections::HashSet<(String, u32, i64)>,
    list_scroll: ScrollHandle,
    editor_scroll: ScrollHandle,
    programs_scroll: UniformListScrollHandle,
}

impl Rules {
    /// Whether cores chosen wait to be saved.
    pub fn unsaved(&self) -> bool {
        self.base.saving.is_some() || self.launch.saving.is_some()
    }

    pub fn window(&self) -> Option<AnyWindowHandle> {
        self.open.as_ref().map(|open| open.handle)
    }

    /// A text box of the window by the name tests know it by.
    pub fn text_box(&self, name: &str) -> Option<Entity<InputState>> {
        let open = self.open.as_ref()?;
        match name {
            "ruleSeconds" => self.duration.as_ref().map(|(_, input)| input.clone()),
            "ruleFilter" => Some(open.filter.clone()),
            "ruleProgram" => Some(open.program.clone()),
            _ => None,
        }
    }
}

/// The window's view: it draws the desktop's rules.
pub(in crate::frontend) struct RulesWindow {
    desktop: WeakEntity<Desktop>,
    focus: FocusHandle,
}

impl Render for RulesWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focus = self.focus.clone();
        self.desktop
            .update(cx, |desktop, cx| desktop.rules_view(&focus, window, cx))
            .unwrap_or_else(|_| div().into_any_element())
    }
}

/// A rule for the program `name` that asks for nothing yet.
pub(in crate::frontend) fn new_rule(name: impl Into<String>) -> ProcessRule {
    ProcessRule {
        id: format!(
            "native-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ),
        name: name.into(),
        enabled: true,
        ..Default::default()
    }
}

/// Has `rule` keep what its program's `process` was given: whatever is not
/// as Windows starts one.
pub(in crate::frontend) fn take_over(
    rule: &mut ProcessRule,
    process: &argus_core::ProcessRow,
    cpu: &argus_core::hardware::CpuInfo,
) {
    use argus_core::actions::{IoPriority, MemoryPriority};
    rule.priority = model::priority_class(process)
        .filter(|priority| *priority != "normal")
        .and_then(|priority| serde_json::from_value(json!(priority)).ok());
    rule.efficiency = process.efficiency.then_some(true);
    rule.io_priority = process
        .io_priority
        .filter(|priority| priority.settable() && *priority != IoPriority::Normal);
    rule.memory_priority = process
        .memory_priority
        .filter(|priority| *priority != MemoryPriority::Normal);
    rule.cores = process
        .core_limits
        .as_ref()
        .and_then(|limits| logic::taken_over(limits, cpu));
}

impl Desktop {
    /// Runs `act` with the main window once this update is over: what
    /// another window asks for must not be lost when that one closes, and
    /// pages, dialogs and notices are the main one's.
    pub(in crate::frontend) fn in_main(
        &self,
        act: impl FnOnce(&mut Desktop, &mut Window, &mut Context<Desktop>) + 'static,
        cx: &mut Context<Self>,
    ) {
        let main = self.main_window;
        let owner = cx.weak_entity();
        cx.defer(move |cx| {
            let _ = main.update(cx, |_, window, cx| {
                let _ = owner.update(cx, |this, cx| act(this, window, cx));
            });
        });
    }

    /// Opens the rules window, or brings it to the front.
    pub(in crate::frontend) fn open_rules(
        &mut self,
        show: Show,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if let Show::Power(power) = show {
            self.select_rule_list(power, cx)
        } else if let Show::Rule(id) = show {
            self.show_rule(id, cx);
        }
        if let Some(handle) = self.rules.window() {
            // A test instance's windows stay beneath the desktop's.
            if !self.options.test {
                cx.defer(move |cx| {
                    let _ = handle.update(cx, |_, window, _| window.activate_window());
                });
            }
            self.notify_rules(cx);
            return;
        }
        if self.rules.opening {
            return;
        }
        self.open_tool_window(
            ToolWindow {
                size: SIZE,
                least: LEAST,
                beside: true,
                creation: "rules window creation",
            },
            |this| &mut this.rules.opening,
            |desktop, focus| RulesWindow { desktop, focus },
            Self::rules_opened,
            window,
            cx,
        );
    }

    /// Takes up the window before its first frame.
    fn rules_opened(
        &mut self,
        view: &Entity<RulesWindow>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let filter = cx.new(|cx| InputState::new(window, cx));
        let program = cx.new(|cx| InputState::new(window, cx));
        cx.subscribe_in(&filter, window, |this, _, event, _, cx| {
            if matches!(event, InputEvent::Change) {
                this.notify_rules(cx);
            }
        })
        .detach();
        cx.subscribe_in(&program, window, |this, _, event, window, cx| match event {
            InputEvent::Change => {
                this.rules.picked = None;
                this.rules
                    .programs_scroll
                    .scroll_to_item(0, ScrollStrategy::Top);
                this.notify_rules(cx);
            }
            InputEvent::PressEnter { .. } => this.add_picked_program(window, cx),
            _ => {}
        })
        .detach();
        cx.observe_release(view, |this, _, cx| this.rules_closed(cx))
            .detach();
        self.rules.open = Some(Open {
            handle: window.window_handle(),
            view: view.downgrade(),
            filter,
            program,
        });
        self.rules.polled = None;
        self.style_rules(window, cx);
        if self.adding_rule() {
            self.add_program(window, cx);
        } else {
            view.read(cx).focus.clone().focus(window, cx);
        }
    }

    /// The window is gone: what waits is saved.
    fn rules_closed(&mut self, cx: &mut Context<Self>) {
        self.save_rule_cores(cx);
        self.rules = Rules {
            warned: std::mem::take(&mut self.rules.warned),
            ..Default::default()
        };
        cx.notify();
    }

    /// Gives the window the scale, the title and the frame of the main one.
    fn style_rules(&self, window: &mut Window, cx: &mut Context<Self>) {
        appearance::apply_scale(self.nav.ui_scale, window, cx);
        window.set_window_title(&label("settings.rules.window"));
        crate::platform::dark_frame(window, self.nav.palette.dark);
        window.refresh();
    }

    /// The theme, the language or the scale changed.
    pub(in crate::frontend) fn restyle_rules(&self, cx: &mut Context<Self>) {
        let Some(handle) = self.rules.window() else {
            return;
        };
        let owner = cx.weak_entity();
        cx.defer(move |cx| {
            let _ = handle.update(cx, |_, window, cx| {
                let _ = owner.update(cx, |this, cx| this.style_rules(window, cx));
            });
        });
    }

    /// Draws the window again, and nothing of the main one.
    pub(in crate::frontend) fn notify_rules(&self, cx: &mut Context<Self>) {
        if let Some(open) = &self.rules.open {
            let _ = open.view.update(cx, |_, cx| cx.notify());
        }
    }

    /// Follows the main window and the clock: what the rules have done, and
    /// how long the last one deleted can be brought back.
    pub(in crate::frontend) fn tick_rules(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.rules.polled.is_none_or(|at| at.elapsed() >= POLL)
            && (self.rules.window().is_some()
                || self.held.settings.rules.iter().any(ProcessRule::is_active))
            && !self.awaits(&Answer::RuleStats)
        {
            self.announce_rule_failures(window);
            self.rules.polled = Some(Instant::now());
            self.request(
                crate::app_command::AppCommand::RuleStats,
                Some(Answer::RuleStats),
                crate::app_command::RequestMeta::default(),
                window,
                cx,
            );
        }
        let Some(handle) = self.rules.window() else {
            return;
        };
        // Hidden in the tray, Argus leaves no window behind; the rules stay
        // open over a window that is only minimized.
        let main = self.host.get_window("main");
        if main.is_some_and(|main| !main.is_visible().unwrap_or(true)) {
            cx.defer(move |cx| {
                let _ = handle.update(cx, |_, window, _| window.remove_window());
            });
            return;
        }
        let removed = self.rules.removed.as_ref();
        if removed.is_some_and(|removed| removed.when.elapsed() >= UNDO_FOR) {
            self.rules.removed = None;
            self.notify_rules(cx);
        }
    }

    /// The rules could not be saved: the window shows them as they are.
    pub(in crate::frontend) fn rules_refused(&mut self, error: String, cx: &mut Context<Self>) {
        self.rules.error = Some(error);
        self.rules.removed = None;
        self.rules.base.chosen_from = None;
        self.rules.launch.chosen_from = None;
        self.notify_rules(cx);
    }

    // ---- Rules ------------------------------------------------------------

    /// Shows the rule `id`; the cores chosen for the one before are saved.
    pub(in crate::frontend) fn show_rule(&mut self, id: String, cx: &mut Context<Self>) {
        self.save_rule_cores(cx);
        self.rules.adding = false;
        if let Some(rule) = self.held.settings.rules.iter().find(|r| r.id == id) {
            self.rules.power = rule.schedule.power;
        }
        if self.rules.shown.as_ref() != Some(&id) {
            self.rules.base = CoreEdit::default();
            self.rules.launch = CoreEdit::default();
            self.rules.duration = None;
            self.rules.shown = Some(id);
            self.rules.editor_scroll.set_offset(Point::default());
        }
        self.notify_rules(cx);
    }

    /// Whether the programs to add are shown: asked for, or there being no
    /// rule to show, nor one on its way.
    fn adding_rule(&self) -> bool {
        let coming = self.rules.shown.is_some() && self.awaits(&Answer::Settings);
        self.rules.adding || (self.shown_rule().is_none() && !coming)
    }

    /// The rule shown: the first where the one asked for is gone.
    fn shown_rule(&self) -> Option<&ProcessRule> {
        let rules = &self.held.settings.rules;
        let asked = self.rules.shown.as_ref();
        let mut candidates = rules
            .iter()
            .filter(|r| r.schedule.power == self.rules.power);
        let found = candidates.clone().find(|rule| Some(&rule.id) == asked);
        // One just made shows once it is saved.
        found.or_else(|| {
            let awaited = asked.is_some() && self.awaits(&Answer::Settings);
            candidates.next().filter(|_| !awaited)
        })
    }

    fn edit_rules(&mut self, edit: SettingsEdit, cx: &mut Context<Self>) {
        self.rules.error = None;
        self.in_main(
            move |this, window, cx| this.edit_settings(edit, window, cx),
            cx,
        );
    }

    /// Adds `rule` and shows it, or the one its program has already.
    pub(in crate::frontend) fn add_rule(&mut self, rule: ProcessRule, cx: &mut Context<Self>) {
        self.rules.power = rule.schedule.power;
        self.show_rule(rule.id.clone(), cx);
        self.edit_rules(settings_edit::add_rule(rule), cx);
    }

    /// Saves the rules with `change` made to the rule `id`.
    fn change_rule(
        &mut self,
        id: &str,
        change: impl Fn(&mut ProcessRule) + 'static,
        cx: &mut Context<Self>,
    ) {
        let id = id.to_owned();
        let edit = settings_edit::rules(move |rules| {
            for rule in rules.iter_mut().filter(|rule| rule.id == id) {
                change(rule);
            }
        });
        self.edit_rules(edit, cx);
    }

    /// Deletes the rule `id`, which can be brought back for a while, and
    /// shows the one after it.
    fn remove_rule(&mut self, id: &str, cx: &mut Context<Self>) {
        // With the cores just chosen for it.
        self.save_rule_cores(cx);
        let rules = &self.held.settings.rules;
        let Some(at) = rules.iter().position(|rule| rule.id == id) else {
            return;
        };
        let next = rules[at + 1..]
            .iter()
            .chain(rules[..at].iter().rev())
            .find(|r| r.schedule.power == self.rules.power);
        let next = next.map(|rule| rule.id.clone());
        let mut rule = rules[at].clone();
        for slot in [CoreSlot::Base, CoreSlot::Launch] {
            let edit = &self.rules[slot];
            if edit
                .chosen_from
                .as_ref()
                .is_some_and(|(chosen, _)| chosen == id)
            {
                slot.save(&mut rule, edit.chosen.clone());
            }
        }
        self.rules.duration = None;
        self.rules.removed = Some(Removed {
            rule,
            at,
            when: Instant::now(),
        });
        if let Some(next) = next {
            self.show_rule(next, cx);
        }
        let id = id.to_owned();
        let edit = settings_edit::rules(move |rules| rules.retain(|rule| rule.id != id));
        self.edit_rules(edit, cx);
        self.notify_rules(cx);
    }

    /// Brings the rule last deleted back to its place.
    fn restore_rule(&mut self, cx: &mut Context<Self>) {
        let Some(Removed { rule, at, .. }) = self.rules.removed.take() else {
            return;
        };
        self.rules.power = rule.schedule.power;
        self.show_rule(rule.id.clone(), cx);
        let edit = settings_edit::rules(move |rules| {
            // Unless its program was given another meanwhile.
            if settings_edit::rule_in(rules, &rule.name, rule.schedule.power).is_none() {
                rules.insert(at.min(rules.len()), rule);
            }
        });
        self.edit_rules(edit, cx);
    }

    // ---- Cores ------------------------------------------------------------

    /// Makes the picker for the cores of the rule shown, and again where they
    /// changed without it.
    fn settle_rule_cores(&mut self, slot: CoreSlot, window: &mut Window, cx: &mut Context<Self>) {
        let layout = self.processor_layout();
        let rule = self.shown_rule();
        let Some((rule, layout)) = rule.zip(layout) else {
            self.rules[slot].cores = None;
            self.rules[slot].chosen = None;
            self.rules[slot].chosen_from = None;
            return;
        };
        let from = (rule.id.clone(), slot.get(rule).clone());
        if self.rules[slot].chosen_from.as_ref() == Some(&from) {
            return;
        }
        let same = self.rules[slot].chosen_from.as_ref();
        if same.is_some_and(|(id, _)| *id == from.0) {
            // The rule follows what is chosen here a moment later.
            if self.rules.unsaved()
                || self.awaits(&Answer::Settings)
                || self.settings_queue.waiting() > 0
            {
                return;
            }
            if self.rules[slot].chosen == from.1 {
                self.rules[slot].chosen_from = Some(from);
                return;
            }
        }
        let Some(cpu) = self.snapshot.as_deref().map(|s| &s.hardware.cpu) else {
            return;
        };
        let limits = from.1.as_ref().map(|cores| logic::limits(cores, cpu));
        self.rules[slot].unfit = match &limits {
            Some(Err(unfit)) => Some(*unfit),
            _ => None,
        };
        let picker = Picker::new(Layout::clone(&layout), limits.and_then(Result::ok));
        let text = picker.text();
        let numbers = cx.new(|cx| {
            let mut state = InputState::new(window, cx);
            state.set_value(text, window, cx);
            state
        });
        let open = self.new_core_picker(CoreHost::Rules(slot), picker, numbers, window, cx);
        self.rules[slot].cores = Some(open);
        self.rules[slot].chosen = from.1.clone();
        self.rules[slot].chosen_from = Some(from);
    }

    /// The picker's choice changed: the rule follows. With no core chosen it
    /// keeps the ones it had.
    pub(in crate::frontend) fn rule_cores_changed(
        &mut self,
        slot: CoreSlot,
        cx: &mut Context<Self>,
    ) {
        let chosen = self.rules[slot].cores.as_ref().and_then(|open| {
            let snapshot = self.snapshot.as_deref()?;
            logic::chosen(&open.picker, &snapshot.hardware.cpu)
        });
        if chosen.is_some() {
            self.choose_rule_cores(slot, chosen, cx);
        }
    }

    fn choose_rule_cores(
        &mut self,
        slot: CoreSlot,
        cores: Option<RuleCores>,
        cx: &mut Context<Self>,
    ) {
        self.rules[slot].unfit = None;
        if self.rules[slot].chosen == cores {
            return;
        }
        self.rules[slot].chosen = cores;
        // Painted core by core, the choice is saved once.
        self.rules[slot].saving = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SAVE_AFTER).await;
            let _ = this.update(cx, |this, cx| this.save_rule_cores(cx));
        }));
        self.notify_rules(cx);
    }

    /// Saves the cores chosen for the rule shown, if they wait for it.
    pub(in crate::frontend) fn save_rule_cores(&mut self, cx: &mut Context<Self>) {
        let mut edits = Vec::new();
        for slot in [CoreSlot::Base, CoreSlot::Launch] {
            let edit = &mut self.rules[slot];
            if edit.saving.take().is_some()
                && let Some((id, _)) = &edit.chosen_from
            {
                edits.push((id.clone(), slot, edit.chosen.clone()));
            }
        }
        if !edits.is_empty() {
            self.edit_rules(
                settings_edit::rules(move |rules| {
                    for (id, slot, cores) in edits {
                        if let Some(rule) = rules.iter_mut().find(|r| r.id == id) {
                            slot.save(rule, cores)
                        }
                    }
                }),
                cx,
            );
        }
    }

    // ---- View -------------------------------------------------------------

    fn rules_view(
        &mut self,
        focus: &FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.held.settings.uses_power_rules() != (self.rules.power != RulePower::Normal) {
            self.select_rule_list(self.current_rule_power(), cx);
        }
        self.settle_rule_cores(CoreSlot::Base, window, cx);
        if self
            .shown_rule()
            .is_some_and(|rule| rule.schedule.seconds > 0)
        {
            self.settle_rule_cores(CoreSlot::Launch, window, cx);
        }
        let p = self.nav.palette;
        let adding = self.adding_rule();
        let list = self.rule_list(window, cx);
        let shown = if adding {
            self.rule_programs(window, cx)
        } else {
            self.rule_editor(window, cx)
        };
        div()
            .id("rules-window")
            .size_full()
            .flex()
            .flex_col()
            .bg(p.background)
            .text_color(p.ink)
            .font_family(cx.theme().font_family.clone())
            .text_size(theme::font(13.))
            .line_height(theme::line_height())
            .track_focus(focus)
            .on_key_down(cx.listener(Self::rules_key))
            .child(self.rules_title(window, cx))
            .when(self.held.settings.uses_power_rules(), |view| {
                view.child(self.power_lists(cx))
            })
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .child(list)
                    .child(div().flex_1().min_w_0().h_full().child(shown)),
            )
            .into_any_element()
    }

    pub(in crate::frontend) fn current_rule_power(&self) -> RulePower {
        if !self.held.settings.uses_power_rules() {
            return RulePower::Normal;
        }
        if self.snapshot.as_deref().is_some_and(|s| {
            s.hardware
                .batteries
                .iter()
                .any(|b| b.state == "discharging")
        }) {
            RulePower::Battery
        } else {
            RulePower::PluggedIn
        }
    }

    fn select_rule_list(&mut self, power: RulePower, cx: &mut Context<Self>) {
        if self.rules.power == power {
            return;
        }
        self.save_rule_cores(cx);
        self.rules.power = power;
        self.rules.base = CoreEdit::default();
        self.rules.launch = CoreEdit::default();
        self.rules.duration = None;
        self.rules.shown = None;
        self.rules.adding = false;
        self.rules.picked = None;
        self.rules.editor_scroll.set_offset(Point::default());
        self.rules.list_scroll.set_offset(Point::default());
    }

    fn power_lists(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.nav.palette;
        let buttons = [
            (RulePower::PluggedIn, "ac", "performance.battery.state.idle"),
            (
                RulePower::Battery,
                "battery",
                "performance.battery.onBattery",
            ),
        ]
        .map(|(power, key, title)| {
            let selected = self.rules.power == power;
            let count = self
                .held
                .settings
                .rules
                .iter()
                .filter(|r| r.schedule.power == power)
                .count();
            self.btn(
                format!("power-rules-{key}"),
                format!("{}  ({count})", label(title)),
                None,
                widgets::Tone::Plain,
            )
            .when(selected, |button| {
                button.border_color(p.accent).bg(p.accent.opacity(0.14))
            })
            .aria_selected(selected)
            .on_click(cx.listener(move |this, _, window, cx| {
                this.select_rule_list(power, cx);
                if let Some(open) = &this.rules.open {
                    for input in [&open.filter, &open.program] {
                        input.update(cx, |state, cx| state.set_value("", window, cx));
                    }
                }
                this.notify_rules(cx)
            }))
        });
        div()
            .flex()
            .flex_wrap()
            .flex_shrink_0()
            .px(px(12.))
            .pb(px(10.))
            .gap(px(8.))
            .children(buttons)
            .into_any_element()
    }

    /// The window's title and its buttons.
    fn rules_title(&self, window: &Window, cx: &Context<Self>) -> impl IntoElement {
        let p = self.nav.palette;
        let title = div()
            .h_full()
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(10.))
            .px(px(16.))
            .window_control_area(WindowControlArea::Drag)
            .child(icon("RulesIcon", p.accent).size(px(16.)).flex_shrink_0())
            .child(
                div()
                    .truncate()
                    .text_size(theme::font(12.))
                    .child(label("settings.rules.window")),
            );
        caption::drags_window(div().id("rules-title"))
            .h(px(40.))
            .flex_shrink_0()
            .flex()
            .child(title)
            .children(caption::window_buttons(window, cx))
    }

    fn rules_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let control = event.keystroke.modifiers == Modifiers::control();
        match event.keystroke.key.as_str() {
            "escape" if self.rules.game_help || self.rules.detail.is_some() => {
                self.rules.game_help = false;
                self.rules.detail = None;
                self.notify_rules(cx);
            }
            "escape" if self.rules.adding => {
                self.rules.adding = false;
                self.notify_rules(cx);
            }
            "n" if control => self.add_program(window, cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    /// Where tests take hold of a control of the window.
    fn rules_anchor(&self, name: impl std::fmt::Display) -> Option<AnyElement> {
        self.options.test.then(|| {
            layout::anchor_probe(format!("rules-{name}"), self.nav.anchors.clone())
                .into_any_element()
        })
    }

    /// The window as tests check it.
    pub(in crate::frontend) fn rules_state(&self) -> Value {
        json!({
            "open": self.rules.open.is_some(),
            "adding": self.adding_rule(),
            "shown": self.shown_rule().map(|rule| rule.name.as_str()),
            "chosen": self.rules.base.chosen,
            "map": self.rules.base.map,
            "cores": self.rules.base.cores.as_ref().map(CorePicker::test_state),
            "launchCores": self.shown_rule().filter(|r|r.schedule.seconds>0).and(self.rules.launch.cores.as_ref()).map(CorePicker::test_state),
            "seconds": self.shown_rule().map(|r|r.schedule.seconds),
            "removed": self.rules.removed.as_ref().map(|removed| removed.rule.name.as_str()),
        })
    }
}
