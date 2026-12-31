//! The monitors' editor: what the desktop or the taskbar monitor shows, how
//! it looks and where it is, on a window of its own beside the main one.
//!
//! A stage shows the monitor as it is set (`stage`) and keeps its size and
//! place whatever changes beside or under it. What it shows is changed where
//! it shows: a click on a reading or a group opens a card beside it
//! (`card`), both are dragged to other places (`arrange`), and the gaps
//! between groups are dragged apart. Beside or under the stage are the pages
//! of settings under their tabs (`tabs`): what is changed most (`home`), the
//! shape and the colours of the desktop's (`look`) or the taskbar's (`bar`),
//! the gaps (`spacing`), its groups (`board`), and where it is. Each is as it
//! was left when one comes back to it. Every change can be taken back
//! (`history`).
//!
//! The window draws what the desktop holds and is told of every sample; the
//! answers to its commands come through the main window (`Desktop::request`),
//! which is there to take them however soon this one closes.
use super::monitors::{Monitor, MonitorPatch};
use super::tool_window::ToolWindow;
use super::widgets::Tone;
use super::*;
use crate::app_command::{AppCommand, UiCommand};
use crate::settings::{
    DeskLayout, DesktopMonitorPatch, Metric, Reading, TaskbarMonitorPatch, TaskbarStyle,
};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::slider::SliderState;

mod arrange;
mod bar;
mod board;
mod card;
mod color_picker;
mod content;
mod dress;
mod font;
mod glide;
mod history;
mod home;
mod lift;
mod look;
mod looks;
mod names;
mod offset;
mod parts;
mod restage;
mod shots;
mod spacing;
mod stage;
mod tabs;
mod tour;
mod value_format;

pub(in crate::frontend) use stage::backdrop;

/// The window's size at first and the least it can be made: at first the
/// first page of either monitor shows whole.
const SIZE: Size<f32> = Size {
    width: 1040.,
    height: 740.,
};
const LEAST: Size<f32> = Size {
    width: 860.,
    height: 480.,
};
/// The height of the title, with the monitors to choose from in it.
const TITLE: f32 = 48.;
/// The width of the settings beside the stage, and of the room around them.
const SETTINGS: f32 = 570.;
const AROUND: f32 = 20.;
/// Under the stage they stand in two columns from this width on.
const TWO_COLUMNS: f32 = 780.;
/// How much wider the first is than the second, but on the first page.
const FIRST_PART: f32 = 1.35;

/// A page of a monitor's settings.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(in crate::frontend) enum Sheet {
    /// What is changed most: the style, the density and what it shows.
    #[default]
    Home,
    /// How its readings are laid out.
    Shape,
    Spacing,
    /// The font, the number format and the colours.
    Text,
    /// Its groups and their readings in turn.
    Order,
    /// How the desktop's window behaves; where on the taskbar the other is.
    Place,
}

impl Sheet {
    pub const ALL: [Self; 6] = [
        Self::Home,
        Self::Shape,
        Self::Spacing,
        Self::Text,
        Self::Order,
        Self::Place,
    ];

    /// What tests know it by.
    pub fn key(self) -> &'static str {
        match self {
            Self::Home => "home",
            Self::Shape => "shape",
            Self::Spacing => "spacing",
            Self::Text => "text",
            Self::Order => "order",
            Self::Place => "place",
        }
    }

    pub fn name(self, monitor: Monitor) -> String {
        label(match (self, monitor) {
            (Self::Home, _) => "components.editor.sheet.home",
            (Self::Shape, _) => "components.editor.sheet.shape",
            (Self::Spacing, _) => "components.spacing.title",
            (Self::Text, _) => "components.editor.sheet.text",
            (Self::Order, _) => "components.editor.sheet.order",
            (Self::Place, Monitor::Desktop) => "components.editor.sheet.window",
            (Self::Place, Monitor::Taskbar) => "components.editor.sheet.place",
        })
    }
}

/// What `monitor` is called.
pub(in crate::frontend) fn monitor_name(monitor: Monitor) -> String {
    label(match monitor {
        Monitor::Desktop => "components.desktop.title",
        Monitor::Taskbar => "components.taskbar.title",
    })
}

/// The title of the window: the monitor's own has its name already.
fn window_title(monitor: Monitor) -> String {
    label(match monitor {
        Monitor::Desktop => "components.editor.title.desktop",
        Monitor::Taskbar => "components.editor.title.taskbar",
    })
}

/// The window, while it is open.
struct Open {
    handle: AnyWindowHandle,
    view: WeakEntity<EditorWindow>,
}

/// The editor's window and what it shows.
#[derive(Default)]
pub(in crate::frontend) struct Editor {
    open: Option<Open>,
    opening: bool,
    subject: Monitor,
    sheet: Sheet,
    /// How far each page was scrolled when it was left.
    left_at: HashMap<(Monitor, Sheet), Point<Pixels>>,
    /// The devices the first page lists even with no reading left on, so
    /// that the last can be put back where it was taken off (`home`).
    listed: Vec<String>,
    /// The card over what was clicked on the stage (`card`).
    card: Option<card::Card>,
    /// The cards show what is done less often as well: from one to the next.
    card_more: bool,
    /// The text boxes of the names in the card (`names`).
    names: names::Fields,
    /// What was done last, said on the stage with the way back.
    said: Option<String>,
    history: history::History,
    /// The hint shown of those on how the editor is used (`tour`).
    tour: Option<tour::Hint>,
    /// What is behind the monitor on the stage; as the theme is until one
    /// is chosen.
    backdrop: Option<stage::Backdrop>,
    /// The width being dragged on the stage, or the gap between devices.
    stretching: Option<stage::Stretching>,
    spreading: Option<stage::Spreading>,
    /// A reading or a group pressed, and dragged once the pointer has moved
    /// (`arrange`).
    lifting: Option<lift::Lifting>,
    /// One was let go just now: the click that ends with it is no click.
    dropped: bool,
    /// The size the strip took when it was last laid out.
    strip: Rc<Cell<Option<(f32, f32)>>>,
    /// Where the groups and the values on the stage were when it was last
    /// laid out, from the monitor's top left corner.
    spots: Rc<RefCell<stage::Spots>>,
    values: Rc<RefCell<stage::Spots>>,
    /// The taskbar's monitor as drawn on the stage, and the choices as they
    /// would have either monitor look.
    bar: monitors::BarImage,
    shots: shots::Shots,
    /// What moves on the stage and on the page of groups as the monitor is
    /// arranged anew.
    glides: Rc<glide::Glides>,
    board_glides: Rc<glide::Glides>,
    /// The gap whose row the pointer is on: marked on the stage.
    pointed: Option<crate::settings::Gap>,
    /// The items of a number format of one's own are shown.
    format_open: bool,
    /// The families the monitor's text can be set in are listed.
    fonts: font::Chooser,
    /// What glides as the window draws: the main window steps its own.
    motions: shift::LiveMotions,
    sliders: HashMap<look::Slide, Entity<SliderState>>,
    offset: Option<Entity<SliderState>>,
    /// Its text boxes by name, made once each and kept while it is open.
    inputs: HashMap<&'static str, Entity<InputState>>,
    /// What listens to them and to the sliders.
    subscriptions: Vec<Subscription>,
    scroll: ScrollHandle,
    stage_scroll: ScrollHandle,
    /// The main window showed while this one was open: this one goes with it
    /// when it hides in the tray. Opened from a monitor's menu with no main
    /// window there, it stays by itself.
    main_shown: bool,
}

impl Editor {
    pub fn window(&self) -> Option<AnyWindowHandle> {
        self.open.as_ref().map(|open| open.handle)
    }

    /// Goes to `sheet` of `monitor`, as far down as it was left.
    fn go(&mut self, monitor: Monitor, sheet: Sheet) {
        if (self.subject, self.sheet) == (monitor, sheet) {
            return;
        }
        let left = (self.subject, self.sheet);
        self.left_at.insert(left, self.scroll.offset());
        (self.subject, self.sheet) = (monitor, sheet);
        let at = self.left_at.get(&(monitor, sheet)).copied();
        self.scroll.set_offset(at.unwrap_or_default());
    }

    /// Scrolls the settings until what is at `bounds` is in the middle of
    /// them, as far as they go.
    pub fn scroll_to(&self, bounds: Bounds<Pixels>) {
        let handle = &self.scroll;
        let wanted = handle.offset().y - (bounds.center().y - handle.bounds().center().y);
        let offset = wanted.max(-handle.max_offset().y).min(px(0.));
        handle.set_offset(point(px(0.), offset));
    }

    /// A text box of the window by the name tests know it by.
    pub fn text_box(&self, name: &str) -> Option<Entity<InputState>> {
        self.inputs
            .get(name)
            .cloned()
            .or_else(|| self.names.text_box(name))
    }
}

/// The window's view: it draws the desktop's monitors' settings.
pub(in crate::frontend) struct EditorWindow {
    desktop: WeakEntity<Desktop>,
    focus: FocusHandle,
}

impl Render for EditorWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focus = self.focus.clone();
        self.desktop
            .update(cx, |desktop, cx| desktop.editor_view(&focus, window, cx))
            .unwrap_or_else(|_| div().into_any_element())
    }
}

impl Desktop {
    /// Opens the editor of `monitor` at `sheet` (the one it was left at
    /// without one), or brings it to the front: one window serves both monitors.
    pub(in crate::frontend) fn open_editor(
        &mut self,
        monitor: Monitor,
        sheet: Option<Sheet>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        self.show_in_editor(monitor, sheet, cx);
        if let Some(handle) = self.editor.window() {
            // A test instance's windows stay beneath the desktop's.
            let front = !self.options.test;
            cx.defer(move |cx| {
                let _ = handle.update(cx, |_, window, _| {
                    window.set_window_title(&window_title(monitor));
                    if front {
                        window.activate_window();
                    }
                });
            });
            return;
        }
        if self.editor.opening {
            return;
        }
        self.open_tool_window(
            ToolWindow {
                size: SIZE,
                least: LEAST,
                beside: self.main_visible(),
                creation: "monitor editor creation",
            },
            |this| &mut this.editor.opening,
            |desktop, focus| EditorWindow { desktop, focus },
            Self::editor_opened,
            window,
            cx,
        );
    }

    /// Turns the editor to `monitor`, at the start of `sheet` if one is
    /// given; else the page stays what it is, of the other monitor too.
    fn show_in_editor(&mut self, monitor: Monitor, sheet: Option<Sheet>, cx: &mut Context<Self>) {
        let editor = &mut self.editor;
        let another = editor.subject != monitor;
        if another {
            editor.glides.clear();
            editor.board_glides.clear();
            editor.go(monitor, editor.sheet);
            editor.card = None;
            editor.listed.clear();
            editor.fonts.close();
            editor.said = None;
            editor.tour = None;
            editor.lifting = None;
            editor.format_open = false;
            editor.spots.borrow_mut().clear();
            editor.values.borrow_mut().clear();
            editor.stage_scroll.set_offset(Point::default());
        }
        if let Some(sheet) = sheet {
            self.turn_sheet(sheet, cx);
            self.editor.scroll.set_offset(Point::default());
        }
        self.notify_editor(cx);
    }

    /// Turns the open window to `monitor` from its title.
    pub(in crate::frontend) fn turn_editor(
        &mut self,
        monitor: Monitor,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_in_editor(monitor, None, cx);
        window.set_window_title(&window_title(monitor));
    }

    /// Turns to `sheet` of the monitor there is.
    fn turn_sheet(&mut self, sheet: Sheet, cx: &mut Context<Self>) {
        let editor = &mut self.editor;
        editor.go(editor.subject, sheet);
        editor.card = None;
        self.notify_editor(cx);
    }

    /// Says on the stage what was just done, with the way back, until
    /// something else changes.
    fn say(&mut self, said: String, cx: &mut Context<Self>) {
        self.note_monitors();
        self.editor.said = Some(said);
        self.notify_editor(cx);
    }

    /// Whether the main window is there to see: not hidden in the tray.
    fn main_visible(&self) -> bool {
        self.host
            .get_window("main")
            .is_some_and(|main| main.is_visible().unwrap_or(false))
    }

    /// Takes up the window before its first frame.
    fn editor_opened(
        &mut self,
        view: &Entity<EditorWindow>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.observe_release(view, |this, _, cx| this.editor_closed(cx))
            .detach();
        self.editor.open = Some(Open {
            handle: window.window_handle(),
            view: view.downgrade(),
        });
        self.editor.main_shown = self.main_visible();
        self.show_first_hints();
        self.style_editor(window, cx);
        view.update(cx, |view, cx| {
            view.focus.focus(window, cx);
            // Much of what is clicked goes with the click: the window takes
            // the focus then, for its keys.
            cx.on_focus_lost(window, |view, window, cx| view.focus.focus(window, cx))
                .detach();
        });
    }

    /// The window is gone, and with it its text boxes and what it drew.
    fn editor_closed(&mut self, cx: &mut Context<Self>) {
        self.editor = Editor::default();
        self.overlay.color_picker = None;
        cx.notify();
    }

    /// Gives the window the scale, the title and the frame of the main one.
    fn style_editor(&self, window: &mut Window, cx: &mut Context<Self>) {
        appearance::apply_scale(self.nav.ui_scale, window, cx);
        window.set_window_title(&window_title(self.editor.subject));
        crate::platform::dark_frame(window, self.nav.palette.dark);
        window.refresh();
    }

    /// The theme, the language or the scale changed.
    pub(in crate::frontend) fn restyle_editor(&self, cx: &mut Context<Self>) {
        let Some(handle) = self.editor.window() else {
            return;
        };
        let owner = cx.weak_entity();
        cx.defer(move |cx| {
            let _ = handle.update(cx, |_, window, cx| {
                let _ = owner.update(cx, |this, cx| this.style_editor(window, cx));
            });
        });
    }

    /// Draws the window again, and nothing of the main one.
    pub(in crate::frontend) fn notify_editor(&self, cx: &mut Context<Self>) {
        if let Some(open) = &self.editor.open {
            let _ = open.view.update(cx, |_, cx| cx.notify());
        }
    }

    /// Follows the main window: hidden in the tray, it takes this one along.
    pub(in crate::frontend) fn tick_editor(&mut self, cx: &mut Context<Self>) {
        let Some(handle) = self.editor.window() else {
            return;
        };
        if self.main_visible() {
            self.editor.main_shown = true;
        } else if self.editor.main_shown {
            cx.defer(move |cx| {
                let _ = handle.update(cx, |_, window, _| window.remove_window());
            });
        }
    }

    // ---- The view ----------------------------------------------------------

    fn editor_view(
        &mut self,
        focus: &FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.editor.motions.tick(Instant::now(), cx);
        self.scroll_lift(window, cx);
        self.note_monitors();
        // What is dragged is drawn from the monitor as it is; the stage and
        // the page of groups show the monitor as it would be.
        let lift = self.lift_layer(window, cx);
        let board = self.editor.sheet == Sheet::Order;
        let mut kept = self.preview_lift();
        let p = self.nav.palette;
        let monitor = self.editor.subject;
        let width = f32::from(window.viewport_size().width);
        let beside = monitor == Monitor::Desktop
            && self.held.settings.desktop_monitor.layout == DeskLayout::Panel;
        let stage = match monitor {
            Monitor::Desktop => self.desk_stage(window, cx),
            Monitor::Taskbar => self.bar_stage(window, cx),
        };
        if !board {
            self.end_preview(kept.take());
            // They learn nothing until the page shows.
            self.editor.board_glides.clear();
        }
        // Wider, the window gives the stage more room, never the settings.
        let settings_width = if beside {
            SETTINGS.min(width * 0.58)
        } else {
            width
        };
        let two = !beside && width >= TWO_COLUMNS;
        let settings = self.editor_settings(two, settings_width - 2. * AROUND, window, cx);
        let body = if beside {
            div()
                .flex()
                .child(div().flex_1().min_w_0().h_full().child(stage))
                .child(
                    div()
                        .w(px(settings_width))
                        .flex_none()
                        .h_full()
                        .child(settings),
                )
        } else {
            div()
                .flex()
                .flex_col()
                .child(div().flex_none().w_full().child(stage))
                .child(div().flex_1().min_h_0().w_full().child(settings))
        };
        let title = self.editor_title(window, cx);
        let card = self.card_layer(window, cx);
        let hint = self.hint_layer(window, cx);
        self.end_preview(kept);
        self.editor.shots.tidy(window);
        let now = Instant::now();
        let glides = [&self.editor.glides, &self.editor.board_glides];
        // Armed, they may glide once this is laid out.
        let gliding = glides.map(|glides| glides.active(now) || glides.armed());
        if self.editor.motions.active() || gliding.contains(&true) {
            window.request_animation_frame();
        }
        div()
            .id("monitor-editor")
            .size_full()
            .flex()
            .flex_col()
            .bg(p.background)
            .text_color(p.ink)
            .font_family(cx.theme().font_family.clone())
            .text_size(theme::font(13.))
            .line_height(theme::line_height())
            .track_focus(focus)
            .on_key_down(cx.listener(Self::editor_key))
            .child(title)
            .child(body.flex_1().min_h_0())
            .children(card)
            .children(hint)
            .children(lift)
            .children(self.color_picker_layer(window, cx))
            .children(self.select_overlay(window, cx))
            .when(self.editor_dragging(), |view| {
                view.child(self.editor_drag_capture(cx))
            })
            .into_any_element()
    }

    /// The window's title: the monitors to choose from, the hints, the way
    /// back from the last changes, whether the monitor shows, and the
    /// window's buttons.
    fn editor_title(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.nav.palette;
        let monitor = self.editor.subject;
        let subjects = self.segments_moved_by(
            &self.editor.motions,
            "editor-subject",
            [Monitor::Desktop, Monitor::Taskbar]
                .into_iter()
                .map(|of| {
                    let action = FrontendAction::EditMonitor(of);
                    (monitor_name(of), None, action, of == monitor)
                })
                .collect(),
            cx,
        );
        let shown = match monitor {
            Monitor::Desktop => self.held.settings.desktop_monitor.enabled,
            Monitor::Taskbar => self.held.settings.taskbar_monitor.enabled,
        };
        let shown = self.switch(
            "editor-shown",
            monitor_name(monitor),
            shown,
            false,
            move |this, on, window, cx| {
                let patch = match monitor {
                    Monitor::Desktop => MonitorPatch::Desktop(DesktopMonitorPatch {
                        enabled: Some(on),
                        ..Default::default()
                    }),
                    Monitor::Taskbar => MonitorPatch::Taskbar(TaskbarMonitorPatch {
                        enabled: Some(on),
                        ..Default::default()
                    }),
                };
                this.change_monitor(patch, window, cx);
            },
            window,
            cx,
        );
        let hints = self
            .btn_small(
                "editor-hints",
                label("components.editor.hints.title"),
                Some("TipIcon"),
                Tone::Ghost,
            )
            .relative()
            .children(self.editor_anchor("editor-hints"))
            .on_click(cx.listener(|this, _, _, cx| this.show_hints(cx)));
        let bar = |id: &'static str| {
            div()
                .id(id)
                .h_full()
                .window_control_area(WindowControlArea::Drag)
        };
        caption::drags_window(div().id("monitor-editor-title"))
            .h(px(TITLE))
            .flex_shrink_0()
            .flex()
            .items_center()
            .border_b_1()
            .border_color(p.stroke)
            .child(
                bar("editor-title-lead")
                    .flex()
                    .flex_none()
                    .items_center()
                    .pl(px(16.))
                    .pr(px(12.))
                    .child(icon("PenIcon", p.accent).size(px(16.)).flex_shrink_0()),
            )
            .child(div().flex_none().child(subjects))
            .child(bar("editor-title-rest").flex_1().min_w(px(16.)))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(4.))
                    .child(hints)
                    .children(self.history_buttons(cx))
                    .child(
                        div()
                            .pl(px(10.))
                            .pr(px(4.))
                            .text_color(p.muted)
                            .child(label("components.editor.show")),
                    )
                    .child(shown),
            )
            .child(
                div()
                    .h_full()
                    .flex()
                    .flex_none()
                    .pl(px(14.))
                    .children(caption::window_buttons(window, cx)),
            )
            .into_any_element()
    }

    /// The settings of the page chosen, in one column or two, `room` wide.
    fn editor_settings(
        &mut self,
        two: bool,
        room: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let monitor = self.editor.subject;
        let sheet = self.editor.sheet;
        // As the columns below share the room.
        let shares = (room - AROUND) / (FIRST_PART + 1.);
        let (first_room, second_room) = if two {
            (shares * FIRST_PART, shares)
        } else {
            (room, room)
        };
        let (first, second) = match (sheet, monitor) {
            (Sheet::Home, _) => {
                let column = if two { (room - AROUND) / 2. } else { room };
                self.home_cards((two, column), window, cx)
            }
            (Sheet::Shape, Monitor::Desktop) => {
                (self.desk_shape_cards(first_room, window, cx), Vec::new())
            }
            (Sheet::Shape, Monitor::Taskbar) => {
                (self.bar_shape_cards(first_room, window, cx), Vec::new())
            }
            (Sheet::Spacing, _) => self.spacing_cards(two.then_some(second_room), room, window, cx),
            (Sheet::Text, Monitor::Desktop) => self.desk_text_cards(window, cx),
            (Sheet::Text, Monitor::Taskbar) => self.bar_text_cards(window, cx),
            (Sheet::Order, _) => (self.group_cards(monitor, room, cx), Vec::new()),
            (Sheet::Place, Monitor::Desktop) => (self.desk_window_cards(window, cx), Vec::new()),
            (Sheet::Place, Monitor::Taskbar) => self.bar_place_cards(window, cx),
        };
        let column = |cards: Vec<AnyElement>| {
            div()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(18.))
                .children(cards)
        };
        // The groups take all the room there is.
        let cards = if two && sheet != Sheet::Order {
            // The second stands empty where there is but one: rows as wide as
            // the window leave a title far from its control.
            let first_part = if sheet == Sheet::Home { 1. } else { FIRST_PART };
            div()
                .flex()
                .items_start()
                .gap(px(AROUND))
                .child(column(first).flex_basis(px(0.)).flex_grow(first_part))
                .child(column(second).flex_basis(px(0.)).flex_grow(1.))
        } else {
            column(first.into_iter().chain(second).collect())
        };
        let scroll = self.editor.scroll.clone();
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(self.sheet_tabs(room, cx))
            .child(
                div()
                    .id("editor-settings-frame")
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .id("editor-settings")
                            .size_full()
                            .overflow_y_scroll()
                            .track_scroll(&scroll)
                            .child(div().px(px(AROUND)).pt(px(16.)).pb(px(18.)).child(cards)),
                    )
                    .child(scrollbar::scrollbar(
                        "editor-settings-scrollbar",
                        &scroll,
                        self.nav.palette.dark,
                    )),
            )
            .into_any_element()
    }

    // ---- Input --------------------------------------------------------------

    fn editor_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = event.keystroke.key.as_str();
        // The list of a drop-down that does not hold the focus itself.
        if self.select_in(window) && self.select_key(key, window, cx) {
            cx.stop_propagation();
            return;
        }
        // A text box has steps of its own and keeps these to itself.
        let modifiers = event.keystroke.modifiers;
        if modifiers.control && !modifiers.alt && matches!(key, "z" | "y") {
            self.step_monitor(key == "z" && !modifiers.shift, window, cx);
            cx.stop_propagation();
            return;
        }
        if key != "escape" || modifiers.modified() {
            return;
        }
        if self.cancel_lift(cx) {
            // What is dragged goes back first.
        } else if self.overlay.color_picker.is_some() {
            self.close_color_picker(false, window, cx);
        } else if self.editor.tour.is_some() {
            self.end_hints();
        } else if self.editor.card.is_some() {
            self.close_card(window, cx);
        } else if self.editor.fonts.open && self.editor.sheet == Sheet::Text {
            self.editor.fonts.close();
        } else {
            return;
        }
        self.notify_editor(cx);
        cx.stop_propagation();
    }

    /// Something is dragged that follows the pointer wherever it goes.
    fn editor_dragging(&self) -> bool {
        self.editor.stretching.is_some()
            || self.editor.spreading.is_some()
            || self.editor.lifting.is_some()
            || self.overlay.color_picker.is_some()
    }

    /// While something is dragged: follows the pointer and ends the drag on
    /// release wherever they happen, as the main window's splitters do
    /// (`drag_capture`).
    fn editor_drag_capture(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let desktop = cx.entity().downgrade();
        canvas(
            |_, _, _| {},
            move |_, _, window, _| {
                let moving = desktop.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                    if phase == DispatchPhase::Capture {
                        let _ = moving.update(cx, |this, cx| {
                            // A move without the button: its release came
                            // before these listeners were there.
                            if event.pressed_button != Some(MouseButton::Left) {
                                this.end_editor_drag(window, cx);
                            } else {
                                this.follow_picker(event.position, window, cx);
                                this.follow_stretch(event.position, window, cx);
                                this.follow_spread(event.position, window, cx);
                                this.follow_lift(event.position, cx);
                            }
                        });
                    }
                });
                let ending = desktop.clone();
                window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                    if phase == DispatchPhase::Capture && event.button == MouseButton::Left {
                        let _ = ending.update(cx, |this, cx| this.end_editor_drag(window, cx));
                    }
                });
            },
        )
        .absolute()
        .size_0()
    }

    fn end_editor_drag(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_picker_drag(window, cx);
        let dropped = self.drop_lift(window, cx);
        let editor = &mut self.editor;
        let let_go = editor.stretching.take().is_some() | editor.spreading.take().is_some();
        if dropped || let_go {
            cx.notify();
            self.notify_editor(cx);
        }
    }

    // ---- Tests ---------------------------------------------------------------

    /// The window as tests check it.
    pub(in crate::frontend) fn editor_state(&self, cx: &App) -> Value {
        let editor = &self.editor;
        let monitor = editor.subject;
        json!({
            "open": editor.open.is_some(),
            "monitor": match monitor {
                Monitor::Desktop => "desktop",
                Monitor::Taskbar => "taskbar",
            },
            "sheet": editor.sheet.key(),
            "card": editor.card.as_ref().map(card::Card::test_state),
            "cardMore": editor.card_more,
            // Never the negative nought of a page at its top.
            "scrolled": f32::from(editor.scroll.offset().y).round().abs(),
            "said": editor.said,
            "hint": editor.tour.map(tour::Hint::key),
            "steps": editor.history.ways(monitor),
            "looks": self.looks_test_state(monitor),
            "fonts": editor.fonts.open,
            "settingsScrolls": editor.open.is_some()
                && editor.scroll.max_offset().y >= px(0.5),
            "names": editor.names.test_state(cx),
            "devices": self.device_test_state(monitor),
            "groups": self.groups_test_state(monitor),
            "drag": self.drag_test_state(),
            // Where the stage and the monitor on it are: neither moves while
            // a setting changes.
            "stage": self.nav.anchors.borrow().get("editor-stage").map(|stage| {
                [stage.left(), stage.top(), stage.size.width, stage.size.height]
                    .map(f32::from)
                    .map(f32::round)
            }),
        })
    }
}
