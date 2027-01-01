//! The core picker: the processor drawn core by core with its live load,
//! chosen by clicking and painting, by the parts it has or by number, and the
//! means that keep a process to the choice. It is a dialog of its own for
//! running processes (`ModalKind::CorePicker`), and a part of the rules window
//! for the cores of a rule.
use super::super::*;
use super::{Modal, ModalKind};
use crate::frontend::cores::{self, choice_name, part_name, threads};
use crate::frontend::layout::anchor_probe;
use crate::frontend::rules::CoreSlot;
use argus_core::actions::CoreLimits;
use argus_view_logic::cores::{
    Extent, Layout, Means, NARROWEST, Part, Picker, Preset, RangeError, Step, ranges, shared,
};
use gpui_kit::component::dialog::Dialog;
use widgets::{ButtonExt, Tone};

/// The text box with the chosen numbers.
const NUMBERS: &str = "coreNumbers";
/// The height of a thread's cell, and where there are too many to number.
const CELL: f32 = 40.;
const DENSE_CELL: f32 = 20.;
/// How wide the dialog's map is, for what its headings have room for.
const MAP_WIDTH: f32 = 712.;

/// Where a picker is open; each place has its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::frontend) enum CoreHost {
    /// The dialog, for running processes.
    Dialog,
    /// The rules window, for the cores of a rule.
    Rules(CoreSlot),
}

/// A cache, if there is one, and the blocks over it, each with how many of
/// its cores go in a line.
type Stand = (Option<usize>, Vec<(usize, usize)>);

/// What is known of where the processes run now.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Known {
    Shared,
    /// They are kept to different cores.
    Differ,
    /// It can't be read of one of them.
    Unread,
}

pub(in crate::frontend) struct CorePicker {
    host: CoreHost,
    pub(in crate::frontend) picker: Picker,
    presets: Vec<Preset>,
    known: Known,
    /// Whether the press under way adds cores or removes them, and the thread
    /// it was last on.
    painting: Option<(bool, usize)>,
    /// The thread under the pointer.
    pointed: Option<usize>,
    /// The core the keys are on.
    cursor: usize,
    /// The map takes the keys as one control.
    map: FocusHandle,
    /// The text box with the chosen numbers.
    numbers: Entity<InputState>,
    /// Why the numbers as typed can't be chosen.
    refused: Option<RangeError>,
    /// About how wide the map is.
    pub(in crate::frontend) width: f32,
    _typed: Subscription,
}

impl CorePicker {
    fn paint(&mut self, thread: usize, alone: bool) {
        let Some((on, last)) = &mut self.painting else {
            return;
        };
        *last = thread;
        if alone {
            self.picker.paint_thread(thread, *on);
        } else {
            self.picker
                .paint_core(self.picker.layout.core_of(thread), *on);
        }
    }

    /// Moves the keys' core; false for a key that does not.
    fn step(&mut self, key: &str) -> bool {
        let step = match key {
            "left" => Step::Back,
            "right" => Step::Forward,
            "up" => Step::Up,
            "down" => Step::Down,
            "home" => Step::First,
            "end" => Step::Last,
            _ => return false,
        };
        self.cursor = self.picker.layout.step(self.cursor, step);
        true
    }

    /// What the numbers as typed are refused for, as the note tells it.
    pub(in crate::frontend) fn refusal(&self) -> Option<String> {
        self.refused.map(|error| match error {
            RangeError::Unreadable => label("processes.cores.error.unreadable"),
            RangeError::Beyond(most) => tr!("processes.cores.error.beyond", most = most),
            RangeError::Groups => label("processes.cores.error.groups"),
        })
    }

    /// The parts of the processor to choose at once.
    pub(in crate::frontend) fn presets(&self) -> &[Preset] {
        &self.presets
    }

    /// Where tests take hold of a control of this picker.
    fn anchor(&self, name: &str) -> SharedString {
        match self.host {
            CoreHost::Dialog => name.to_owned().into(),
            CoreHost::Rules(CoreSlot::Base) => format!("rules-{name}").into(),
            CoreHost::Rules(CoreSlot::Launch) => format!("rules-launch-{name}").into(),
        }
    }

    fn can_apply(&self) -> bool {
        self.refused.is_none() && self.picker.changes()
    }

    pub(in crate::frontend) fn test_state(&self) -> Value {
        json!({
            "affinity": self.picker.means() == Means::Affinity,
            "numbers": self.picker.text(),
            "single": self.picker.single(),
            "canApply": self.can_apply(),
            "change": self.picker.change(),
        })
    }
}

/// A core's kind and numbers, as the performance page tells them.
fn thread_text(layout: &Layout, thread: usize, part: Part) -> String {
    let core = layout.core_of(thread);
    match part {
        Part::Performance => tr!("performance.cpu.coreTipP", index = thread, core = core),
        Part::Efficient => tr!("performance.cpu.coreTipE", index = thread, core = core),
        Part::LowPower => tr!("performance.cpu.coreTipLp", index = thread, core = core),
        _ => tr!("performance.cpu.coreTip", index = thread, core = core),
    }
}

/// A part of the processor as the picker's choices name it.
pub(in crate::frontend) fn chip_name(preset: &Preset) -> String {
    match preset.part {
        None => label("performance.cpu.filterAll"),
        Some(part @ (Part::Performance | Part::Efficient | Part::LowPower)) => part_name(part),
        Some(_) => choice_name(preset),
    }
}

fn counts(cores: usize, count: usize) -> String {
    format!(
        "{} {}",
        tr!("details.overview.cores", count = cores),
        threads(count)
    )
}

fn toggled(extent: Extent) -> Toggled {
    match extent {
        Extent::None => Toggled::False,
        Extent::Some => Toggled::Mixed,
        Extent::All => Toggled::True,
    }
}

impl Desktop {
    /// Prepares the picker for the processes of `args`; false where the
    /// processor is not known.
    pub(super) fn init_core_picker(
        &mut self,
        args: &Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(layout) = self.processor_layout() else {
            return false;
        };
        let limits: Vec<Option<&CoreLimits>> = values(&args["members"])
            .iter()
            .map(|member| {
                self.core_limits(
                    member["pid"].as_u64().unwrap_or(0) as u32,
                    member["createTime"].as_i64().unwrap_or(0),
                )
            })
            .collect();
        let shared = shared(limits.iter().copied()).cloned();
        let known = match &shared {
            Some(_) => Known::Shared,
            None if limits.iter().all(Option::is_some) => Known::Differ,
            None => Known::Unread,
        };
        let picker = Picker::new(Layout::clone(&layout), shared);
        self.form(NUMBERS, &picker.text(), window, cx);
        let numbers = self.overlay.forms[NUMBERS].clone();
        let mut open = self.new_core_picker(CoreHost::Dialog, picker, numbers, window, cx);
        open.known = known;
        self.overlay.core_picker = Some(open);
        true
    }

    /// A picker on what `picker` has chosen, with its text box `numbers`.
    pub(in crate::frontend) fn new_core_picker(
        &self,
        host: CoreHost,
        picker: Picker,
        numbers: Entity<InputState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> CorePicker {
        let typed = cx.subscribe_in(&numbers, window, move |this, input, event, window, cx| {
            match event {
                InputEvent::Change => {
                    let text = input.read(cx).value().to_string();
                    let Some(open) = this.core_picker(host) else {
                        return;
                    };
                    // What a choice wrote here itself reads as that choice.
                    open.refused = open.picker.set_text(&text).err();
                    if let CoreHost::Rules(slot) = host
                        && open.refused.is_none()
                    {
                        this.rule_cores_changed(slot, cx);
                    }
                    this.core_picker_drawn(host, window, cx);
                }
                InputEvent::PressEnter { .. } if host == CoreHost::Dialog => {
                    this.apply_core_picker(window, cx)
                }
                _ => {}
            }
        });
        CorePicker {
            host,
            presets: picker.layout.presets(),
            cursor: picker
                .layout
                .blocks
                .first()
                .map_or(0, |block| block.cores[0]),
            picker,
            known: Known::Shared,
            painting: None,
            pointed: None,
            map: cx.focus_handle().tab_stop(true),
            numbers,
            refused: None,
            width: MAP_WIDTH,
            _typed: typed,
        }
    }

    fn core_picker(&mut self, host: CoreHost) -> Option<&mut CorePicker> {
        match host {
            CoreHost::Dialog => self.overlay.core_picker.as_mut(),
            CoreHost::Rules(slot) => self.rules[slot].cores.as_mut(),
        }
    }

    /// Changes the choice and writes its numbers.
    pub(in crate::frontend) fn choose_cores(
        &mut self,
        host: CoreHost,
        change: impl FnOnce(&mut CorePicker),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(open) = self.core_picker(host) else {
            return;
        };
        change(open);
        open.refused = None;
        let text = open.picker.text();
        let input = open.numbers.clone();
        if input.read(cx).value() != text.as_str() {
            input.update(cx, |state, cx| state.set_value(text, window, cx));
        }
        if let CoreHost::Rules(slot) = host {
            self.rule_cores_changed(slot, cx);
        }
        self.core_picker_drawn(host, window, cx);
    }

    /// The picker shows something else now: its window draws again, and only
    /// that one.
    fn core_picker_drawn(&self, host: CoreHost, window: &mut Window, cx: &mut Context<Self>) {
        window.refresh();
        if host == CoreHost::Dialog {
            cx.notify();
        }
    }

    fn press_core(
        &mut self,
        host: CoreHost,
        thread: usize,
        alone: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.choose_cores(
            host,
            |open| {
                let core = open.picker.layout.core_of(thread);
                let on = if alone {
                    !open.picker.chosen(thread)
                } else if open.picker.single() {
                    open.picker.core_extent(core) == Extent::None
                } else {
                    open.picker.core_extent(core) != Extent::All
                };
                open.painting = Some((on, thread));
                open.cursor = core;
                open.paint(thread, alone);
            },
            window,
            cx,
        );
        if let Some(open) = self.core_picker(host) {
            let map = open.map.clone();
            map.focus(window, cx);
        }
    }

    /// The pointer moves over a thread: with the button held it paints.
    fn pass_core(
        &mut self,
        host: CoreHost,
        thread: usize,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(open) = self.core_picker(host) else {
            return;
        };
        if event.pressed_button != Some(MouseButton::Left) {
            open.painting = None;
        }
        let entered = open.pointed != Some(thread);
        open.pointed = Some(thread);
        if open.painting.is_some_and(|(_, last)| last != thread) {
            let alone = event.modifiers.alt;
            self.choose_cores(host, |open| open.paint(thread, alone), window, cx);
        } else if entered {
            self.core_picker_drawn(host, window, cx);
        }
    }

    fn apply_core_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Applied already: the dialog is on its way out.
        if self.overlay.dialog_leaving.is_some() {
            return;
        }
        let Some(change) = self
            .overlay
            .core_picker
            .as_ref()
            .filter(|open| open.can_apply())
            .and_then(|open| open.picker.change())
        else {
            return;
        };
        let Some(mut args) = self
            .overlay
            .modal
            .as_ref()
            .filter(|modal| modal.kind == ModalKind::CorePicker)
            .map(|modal| modal.args.clone())
        else {
            return;
        };
        args["change"] = json!(change);
        self.close_overlay(window, cx);
        self.set_cores(&args, window, cx);
    }

    pub(super) fn core_picker_dialog(
        &mut self,
        dialog: Dialog,
        modal: &Modal,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Dialog {
        let id = modal.id;
        let Some(open) = &self.overlay.core_picker else {
            return dialog;
        };
        let can_apply = open.can_apply();
        let body = div()
            .pt(px(22.))
            .px(px(24.))
            .pb(px(18.))
            .flex()
            .flex_col()
            .gap(px(14.))
            .text_size(theme::font(13.))
            .line_height(theme::line_height())
            .child(self.core_picker_header(modal))
            .child(self.core_means(open, cx))
            .child(self.core_choices(open, window, cx))
            .child(self.core_map(open, window, cx))
            .child(self.core_summary(open, window, cx))
            .child(self.core_notes(open, cx));
        let footer = self
            .dialog_footer()
            .child(
                self.btn(
                    format!("modal-{id}-reset"),
                    label("processes.cores.reset"),
                    None,
                    Tone::Plain,
                )
                .on_click(cx.listener(|this, _, window, cx| {
                    this.choose_cores(CoreHost::Dialog, |open| open.picker.reset(), window, cx);
                })),
            )
            .child(div().flex_1())
            .child(
                self.btn(
                    format!("modal-{id}-apply"),
                    label("processes.cores.apply"),
                    None,
                    Tone::Accent,
                )
                .min_w(px(96.))
                .track_focus(&self.primary_focus(id, cx))
                .inert_dimmed(!can_apply)
                .children(self.core_anchor(open, "core-apply"))
                .on_click(cx.listener(|this, _, window, cx| this.apply_core_picker(window, cx))),
            )
            .child(
                self.btn(
                    format!("modal-{id}-cancel"),
                    label("common.cancel"),
                    None,
                    Tone::Plain,
                )
                .min_w(px(96.))
                .on_click(cx.listener(|this, _, window, cx| this.close_overlay(window, cx))),
            );
        dialog
            .child(self.dialog_body(id).child(body))
            .footer(self.measure(id, 1).child(footer))
    }

    /// Where tests take hold of a control of the picker.
    pub(in crate::frontend) fn core_anchor(
        &self,
        open: &CorePicker,
        name: impl AsRef<str>,
    ) -> Option<AnyElement> {
        self.options.test.then(|| {
            anchor_probe(open.anchor(name.as_ref()), self.nav.anchors.clone()).into_any_element()
        })
    }

    /// What it is for, and the processor.
    fn core_picker_header(&self, modal: &Modal) -> Div {
        let p = self.nav.palette;
        let processor = self
            .snapshot
            .as_deref()
            .map(|snapshot| snapshot.hardware.cpu.name.clone())
            .unwrap_or_default();
        div()
            .flex()
            .items_start()
            .gap(px(16.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(self.dialog_title(modal.title.clone()))
                    .child(
                        div()
                            .mt(px(2.))
                            .text_color(p.muted)
                            .truncate()
                            .child(modal.body.clone()),
                    ),
            )
            .child(
                div()
                    .max_w(relative(0.45))
                    .mt(px(4.))
                    .text_color(p.muted)
                    .truncate()
                    .child(processor),
            )
    }

    /// CPU Sets or the affinity, each with what it entails.
    fn core_means(&self, open: &CorePicker, cx: &Context<Self>) -> Div {
        let p = self.nav.palette;
        let card = |means: Means, key: &str| {
            let on = open.picker.means() == means;
            let name = label(&format!("processes.cores.{key}.name"));
            let dot = div()
                .size(px(18.))
                .flex_shrink_0()
                .mt(px(1.))
                .rounded_full()
                .border(px(if on { 5. } else { 1. }))
                .border_color(if on { p.accent } else { p.muted });
            Button::new(SharedString::from(format!("core-means-{key}")))
                .relative()
                .flex_1()
                .min_w_0()
                .flex()
                .items_start()
                .justify_start()
                .gap(px(10.))
                .p(px(12.))
                .rounded(px(7.))
                .border_1()
                .border_color(if on { p.accent } else { p.stroke_strong })
                .when(on, |card| card.bg(p.accent.opacity(0.08)))
                .hover(move |card| card.bg(if on { p.accent.opacity(0.12) } else { p.hover }))
                .active(move |card| card.bg(p.press))
                .text_size(theme::font(13.))
                .line_height(theme::line_height())
                .text_color(p.ink)
                .role(Role::RadioButton)
                .aria_toggled(if on { Toggled::True } else { Toggled::False })
                .accessibility_label(name.clone())
                .child(dot)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .child(div().font_weight(theme::LABEL_WEIGHT).child(name))
                                .when(means == Means::Sets, |line| {
                                    line.child(
                                        div()
                                            .px(px(6.))
                                            .rounded(px(4.))
                                            .bg(p.hover_strong)
                                            .text_size(theme::font(12.))
                                            .child(label("processes.cores.recommended")),
                                    )
                                }),
                        )
                        .child(
                            div()
                                .mt(px(2.))
                                .text_size(theme::font(12.))
                                .text_color(p.muted)
                                .child(label(&format!("processes.cores.{key}.desc"))),
                        ),
                )
                .children(self.core_anchor(open, format!("core-means-{key}")))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.choose_cores(
                        CoreHost::Dialog,
                        |open| open.picker.set_means(means),
                        window,
                        cx,
                    );
                }))
        };
        div()
            .flex()
            .gap(px(12.))
            .child(card(Means::Sets, "sets"))
            .child(card(Means::Affinity, "affinity"))
    }

    /// The parts of the processor to choose at once, the rest of a choice,
    /// and one thread a core.
    fn core_choices(&self, open: &CorePicker, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let p = self.nav.palette;
        let host = open.host;
        let chips = open.presets.iter().enumerate().map(|(index, preset)| {
            let on = open.picker.is_preset(preset);
            self.btn(
                format!("core-preset-{index}"),
                chip_name(preset),
                None,
                Tone::Plain,
            )
            .when(on, |chip| {
                chip.border_color(p.accent).bg(p.accent.opacity(0.12))
            })
            .aria_toggled(if on { Toggled::True } else { Toggled::False })
            .child(
                div()
                    .text_color(p.muted)
                    .font_features(theme::tabular())
                    .child(preset.threads.len().to_string()),
            )
            .children(self.core_anchor(open, format!("core-preset-{index}")))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.choose_cores(
                    host,
                    |open| {
                        if let Some(preset) = open.presets.get(index) {
                            open.picker.apply_preset(preset);
                        }
                    },
                    window,
                    cx,
                );
            }))
        });
        let chips = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_wrap()
            .gap(px(6.))
            .children(chips.collect::<Vec<_>>());
        div()
            .flex()
            .items_center()
            .gap(px(12.))
            .child(chips)
            .children(self.core_tools(open, window, cx))
    }

    /// The rest of a choice, and one thread a core where cores have several.
    pub(in crate::frontend) fn core_tools(
        &self,
        open: &CorePicker,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let host = open.host;
        let invert = self
            .btn(
                "core-invert",
                label("processes.cores.invert"),
                None,
                Tone::Ghost,
            )
            .children(self.core_anchor(open, "core-invert"))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.choose_cores(host, |open| open.picker.invert(), window, cx);
            }))
            .into_any_element();
        let single = open.picker.layout.threaded().then(|| {
            let name = label("processes.cores.single");
            div()
                .flex()
                .flex_shrink_0()
                .items_center()
                .gap(px(8.))
                .child(name.clone())
                .child(self.toggle(
                    "core-single",
                    name,
                    open.picker.single(),
                    false,
                    move |this, on, window, cx| {
                        this.choose_cores(host, |open| open.picker.set_single(on), window, cx);
                    },
                    window,
                    cx,
                ))
                .into_any_element()
        });
        std::iter::once(invert).chain(single).collect()
    }

    /// The processor, core by core.
    pub(in crate::frontend) fn core_map(
        &self,
        open: &CorePicker,
        window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let host = open.host;
        let layout = &open.picker.layout;
        let keys = open.map.is_focused(window) && window.last_input_was_keyboard();
        let gap = px(12.);
        let width = |(block, line): &(usize, usize)| {
            let threads = line * layout.block_threads_a_core(*block);
            if layout.blocks.len() > 1 {
                threads.max(NARROWEST)
            } else {
                threads
            }
        };
        let shelves = layout.shelves();
        let full: Vec<usize> = shelves.first().into_iter().flatten().map(width).collect();
        let unit = (open.width - f32::from(gap) * full.len().saturating_sub(1) as f32)
            / full.iter().sum::<usize>().max(1) as f32;
        let shelves = shelves.into_iter().map(|shelf| {
            // Where a row has fewer blocks, theirs stay as wide.
            let missing: Vec<usize> = full.iter().skip(shelf.len()).copied().collect();
            // Blocks behind one cache stand over its line; a block without
            // one stands by itself.
            let mut stands: Vec<Stand> = Vec::new();
            for (block, line) in shelf {
                let cache = layout
                    .caches
                    .iter()
                    .position(|cache| cache.blocks.contains(&block));
                match stands.last_mut() {
                    Some((last, blocks)) if cache.is_some() && *last == cache => {
                        blocks.push((block, line));
                    }
                    _ => stands.push((cache, vec![(block, line)])),
                }
            }
            div()
                .flex()
                .gap(gap)
                .children(stands.into_iter().map(|(cache, blocks)| {
                    div()
                        .flex()
                        .flex_col()
                        .flex_grow(blocks.iter().map(width).sum::<usize>() as f32)
                        .flex_basis(px(0.))
                        .min_w_0()
                        .gap(px(6.))
                        .child(div().flex().flex_1().gap(gap).children(blocks.iter().map(
                            |block| {
                                let width = width(block);
                                self.core_block(
                                    open,
                                    *block,
                                    (width, unit * width as f32),
                                    keys,
                                    window,
                                    cx,
                                )
                            },
                        )))
                        .children(match cache {
                            Some(cache) => Some(self.cache_line(layout, cache)),
                            // As high as its neighbours, which have one.
                            None => (!layout.caches.is_empty())
                                .then(|| self.cache_line(layout, 0).invisible()),
                        })
                }))
                .children(
                    missing
                        .into_iter()
                        .map(|width| div().flex_grow(width as f32).flex_basis(px(0.))),
                )
        });
        div()
            .id("core-map")
            .track_focus(&open.map)
            .role(Role::Group)
            .aria_label(label("processes.menu.cores"))
            .flex()
            .flex_col()
            .gap(gap)
            .children(shelves)
            .on_hover(cx.listener(move |this, over: &bool, window, cx| {
                if !*over && let Some(open) = this.core_picker(host) {
                    open.pointed = None;
                    this.core_picker_drawn(host, window, cx);
                }
            }))
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                let key = mirror::logical_key(&event.keystroke.key).to_owned();
                if key == "space" {
                    this.choose_cores(
                        host,
                        |open| {
                            let core = open.cursor;
                            let on = open.picker.core_extent(core) == Extent::None;
                            open.picker.paint_core(core, on);
                        },
                        window,
                        cx,
                    );
                } else if !this.core_picker(host).is_some_and(|open| open.step(&key)) {
                    return;
                }
                cx.stop_propagation();
                this.core_picker_drawn(host, window, cx);
            }))
            .into_any_element()
    }

    /// A level-3 cache under the blocks it serves: its line is as long as
    /// the cache is large beside the others.
    fn cache_line(&self, layout: &Layout, cache: usize) -> Div {
        let p = self.nav.palette;
        let cache = &layout.caches[cache];
        div()
            .flex()
            .items_center()
            .gap(px(10.))
            .text_size(theme::font(12.))
            .text_color(p.muted)
            .child(format!(
                "L3 {}",
                units::ByteUnit::current().cache(cache.bytes as f64)
            ))
            .child(
                div().flex_1().child(
                    div()
                        .h(px(3.))
                        .w(relative(cache.share))
                        .rounded(px(1.5))
                        .bg(p.faint),
                ),
            )
    }

    /// A block with the cores of it that go in a line: `width` is how many
    /// threads it has room for, and about how wide that is.
    fn core_block(
        &self,
        open: &CorePicker,
        (index, line): (usize, usize),
        (width, about): (usize, f32),
        keys: bool,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let p = self.nav.palette;
        let host = open.host;
        let layout = &open.picker.layout;
        let block = &layout.blocks[index];
        let extent = open.picker.block_extent(index);
        let name = part_name(block.part);
        let count: usize = block
            .cores
            .iter()
            .map(|core| layout.cores[*core].threads.len())
            .sum();
        let large = matches!(block.part, Part::Cache { large: true, .. });
        let mark = match extent {
            Extent::Some => self
                .check_box(false, false)
                .border_color(p.accent)
                .child(div().w(px(8.)).h(px(2.)).rounded(px(1.)).bg(p.accent)),
            extent => self.check_box(extent == Extent::All, false),
        };
        // The heading with its margins, box and tag, and some room to spare.
        let tag = large.then(|| label("processes.cores.large"));
        let taken = px(80.)
            + theme::text_width(&name, theme::font(13.), window, cx)
            + tag.as_ref().map_or(px(0.), |tag| {
                px(22.) + theme::text_width(tag, theme::font(12.), window, cx)
            });
        let heading = Button::new(SharedString::from(format!("core-block-{index}")))
            .relative()
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .justify_start()
            .gap(px(8.))
            .text_size(theme::font(13.))
            .line_height(theme::line_height())
            .text_color(p.ink)
            .role(Role::CheckBox)
            .aria_toggled(toggled(extent))
            .accessibility_label(name.clone())
            .child(mark)
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .font_weight(theme::LABEL_WEIGHT)
                    .child(name),
            )
            .children(tag.map(|tag| {
                div()
                    .flex_shrink_0()
                    .px(px(6.))
                    .rounded(px(4.))
                    .border_1()
                    .border_color(p.stroke_strong)
                    .text_size(theme::font(12.))
                    .child(tag)
            }))
            .children(self.core_anchor(open, format!("core-block-{index}")))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, _, window, cx| {
                this.choose_cores(host, |open| open.picker.toggle_block(index), window, cx);
            }));
        let dense = layout.dense();
        // How many there are, as far as the heading leaves room for it.
        let size = [counts(block.cores.len(), count), threads(count)]
            .into_iter()
            .find(|size| {
                theme::text_width(size, theme::font(12.), window, cx) <= px(about) - taken
            });
        // The cells are as wide as those beside it.
        let columns = line.max(width / layout.block_threads_a_core(index));
        div()
            .flex_grow(width as f32)
            .flex_basis(px(0.))
            .min_w_0()
            .p(px(if dense { 10. } else { 12. }))
            .rounded(px(7.))
            .border_1()
            .border_color(p.stroke)
            .bg(p.layer)
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(heading)
                    .children(size.map(|size| {
                        div()
                            .flex_shrink_0()
                            .text_size(theme::font(12.))
                            .text_color(p.muted)
                            .child(size)
                    })),
            )
            .child(
                div()
                    .grid()
                    .grid_cols(columns as u16)
                    .gap(px(if dense { 4. } else { 7. }))
                    .children(block.cores.iter().map(|core| {
                        let ringed = keys && open.cursor == *core;
                        div()
                            .relative()
                            .flex()
                            .gap(px(1.))
                            .children(
                                layout.cores[*core]
                                    .threads
                                    .iter()
                                    .map(|thread| self.core_cell(open, *thread, block.part, cx)),
                            )
                            .when(ringed, |core| {
                                core.child(
                                    div()
                                        .absolute()
                                        .inset(px(-3.))
                                        .rounded(px(5.))
                                        .border_2()
                                        .border_color(p.ink),
                                )
                            })
                    })),
            )
    }

    /// A thread: how busy it is as its fill, and whether it is chosen as its
    /// colour, its outline and the bar along its top.
    fn core_cell(
        &self,
        open: &CorePicker,
        thread: usize,
        part: Part,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let p = self.nav.palette;
        let host = open.host;
        let on = open.picker.chosen(thread);
        let dense = open.picker.layout.dense();
        let color = cores::color(part, p);
        let load = self.thread_load(thread).unwrap_or(0.) / 100.;
        let edge = if on { color } else { p.stroke_strong };
        let lit = if on { color } else { p.muted };
        div()
            .id(("core-cell", thread))
            .role(Role::CheckBox)
            .aria_label(thread_text(&open.picker.layout, thread, part))
            .aria_toggled(if on { Toggled::True } else { Toggled::False })
            .relative()
            .flex_1()
            .min_w_0()
            .h(px(if dense { DENSE_CELL } else { CELL }))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(3.))
            .border_1()
            .border_color(edge)
            .bg(if on {
                color.opacity(0.16)
            } else {
                p.control_face
            })
            .hover(move |cell| cell.border_color(lit))
            .child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .h(relative(load.clamp(0., 1.)))
                    .rounded_b(px(2.))
                    .bg(if on {
                        color.opacity(0.42)
                    } else {
                        p.ink.opacity(0.12)
                    }),
            )
            .when(on, |cell| {
                cell.child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .right_0()
                        .h(px(if dense { 2. } else { 3. }))
                        .bg(color),
                )
            })
            .when(!dense, |cell| {
                cell.child(
                    div()
                        .relative()
                        .text_size(theme::font(12.))
                        .font_features(theme::tabular())
                        .text_color(if on { p.ink } else { p.muted })
                        .when(on, |number| number.font_weight(theme::LABEL_WEIGHT))
                        .child(thread.to_string()),
                )
            })
            .children(self.core_anchor(open, format!("core-cell-{thread}")))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    this.press_core(host, thread, event.modifiers.alt, window, cx);
                }),
            )
            .on_mouse_move(
                cx.listener(move |this, event: &MouseMoveEvent, window, cx| {
                    this.pass_core(host, thread, event, window, cx);
                }),
            )
    }

    /// How busy a logical processor is, in percent.
    fn thread_load(&self, thread: usize) -> Option<f32> {
        self.snapshot
            .as_deref()?
            .system
            .cores
            .get(thread)
            .copied()
            .flatten()
    }

    /// How much is chosen, by number too, and what the pointer is on.
    pub(in crate::frontend) fn core_summary(
        &self,
        open: &CorePicker,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let p = self.nav.palette;
        let (cores, count) = open.picker.counts();
        let chosen = if open.picker.is_all() {
            label("processes.cores.all")
        } else if count == 0 {
            label("processes.cores.none")
        } else {
            tr!("processes.cores.chosen", cores = counts(cores, count))
        };
        let layout = &open.picker.layout;
        let told = match open.pointed {
            Some(thread) => {
                let part = layout
                    .blocks
                    .iter()
                    .find(|block| block.cores.contains(&layout.core_of(thread)))
                    .map_or(Part::Whole, |block| block.part);
                let text = thread_text(layout, thread, part);
                match self.thread_load(thread) {
                    Some(load) => format!(
                        "{text} · {}",
                        crate::regional::numeric(format!("{load:.0}%"))
                    ),
                    None => text,
                }
            }
            None if layout.threaded() => label("processes.cores.hint"),
            None => label("processes.cores.hintCores"),
        };
        let numbers = div()
            .relative()
            .w(px(176.))
            .child(self.text_field(
                &open.numbers,
                widgets::input(&open.numbers),
                label("processes.cores.numbers").into(),
                true,
                window,
                cx,
            ))
            .children(self.core_anchor(open, "core-numbers"));
        div()
            .flex()
            .items_center()
            .gap(px(12.))
            .child(
                div()
                    .flex_shrink_0()
                    .text_size(theme::font(14.))
                    .font_weight(theme::LABEL_WEIGHT)
                    .font_features(theme::tabular())
                    .child(chosen),
            )
            .child(numbers)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_right()
                    .text_size(theme::font(12.))
                    .text_color(p.muted)
                    .child(told),
            )
    }

    /// What the choice means, or why it can't be made, and the limit the
    /// other means has set.
    fn core_notes(&self, open: &CorePicker, cx: &Context<Self>) -> Div {
        let p = self.nav.palette;
        let picker = &open.picker;
        let affinity = picker.means() == Means::Affinity;
        let refused = open.refusal();
        let note = match &refused {
            Some(text) => text.clone(),
            None if picker.numbers().is_empty() => label("processes.cores.error.none"),
            None if picker.is_all() => label("processes.cores.note.all"),
            None if picker.one_group() => label("processes.cores.note.group"),
            None if affinity => label("processes.cores.note.affinity"),
            None => label("processes.cores.note.sets"),
        };
        let known = match open.known {
            Known::Shared => None,
            Known::Differ => Some(label("processes.cores.note.differ")),
            Known::Unread => Some(label("processes.cores.note.unread")),
        };
        let other = picker.other_limit().map(|other| {
            let key = match (affinity, picker.disjoint()) {
                (false, false) => "processes.cores.other.affinity",
                (false, true) => "processes.cores.other.affinityOnly",
                (true, false) => "processes.cores.other.sets",
                (true, true) => "processes.cores.other.setsIgnored",
            };
            let lift = picker.lift_other;
            let choice = Button::new("core-lift-other")
                .relative()
                .flex()
                .flex_shrink_0()
                .items_center()
                .gap(px(8.))
                .text_size(theme::font(13.))
                .line_height(theme::line_height())
                .text_color(p.ink)
                .role(Role::CheckBox)
                .aria_toggled(if lift { Toggled::True } else { Toggled::False })
                .child(self.check_box(lift, false))
                .child(label(if affinity {
                    "processes.cores.other.liftSets"
                } else {
                    "processes.cores.other.liftAffinity"
                }))
                .children(self.core_anchor(open, "core-lift-other"))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(|this, _, window, cx| {
                    this.choose_cores(
                        CoreHost::Dialog,
                        |open| open.picker.lift_other = !open.picker.lift_other,
                        window,
                        cx,
                    );
                }));
            div()
                .flex()
                .items_center()
                .gap(px(12.))
                .px(px(12.))
                .py(px(8.))
                .rounded(px(6.))
                .bg(p.hover)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(argus_core::i18n::format(key, &[("cores", &ranges(&other))])),
                )
                .child(choice)
        });
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .children(other)
            .children(known.map(|text| div().text_color(p.muted).child(text)))
            .child(
                div()
                    .id("core-note")
                    .role(Role::Status)
                    .text_color(if refused.is_some() { p.danger } else { p.muted })
                    .child(note),
            )
    }
}
