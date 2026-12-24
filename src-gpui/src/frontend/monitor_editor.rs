//! The monitors' editor: what the desktop or the taskbar monitor shows, how
//! it looks and where it is, on a window of its own beside the main one.
//!
//! A stage shows the monitor as it is set (`stage`) and keeps its size and
//! place whatever changes beside or under it: the devices and their readings
//! (`content`), the look of the desktop's (`look`) or the taskbar's (`bar`),
//! and where it is. The window draws what the desktop holds and is told of
//! every sample; the answers to its commands come through the main window
//! (`Desktop::request`), which is there to take them however soon this one
//! closes.
use super::monitors::{Monitor, MonitorPatch};
use super::widgets::Tone;
use super::*;
use crate::app_command::{AppCommand, UiCommand};
use crate::settings::{
    DeskLayout, DesktopMonitorPatch, Metric, Reading, TaskbarMonitorPatch, TaskbarStyle,
};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::slider::SliderState;

mod bar;
mod color_picker;
mod content;
mod font;
mod look;
mod names;
mod offset;
mod parts;
mod stage;
mod value_format;

pub(in crate::frontend) use stage::backdrop;

/// The window's size at first, for the desktop's monitor and for the
/// taskbar's, and the least it can be made.
const SIZE: Size<f32> = Size {
    width: 980.,
    height: 700.,
};
const BAR_HEIGHT: f32 = 620.;
const LEAST: Size<f32> = Size {
    width: 860.,
    height: 480.,
};
/// The width of the settings beside the stage, and of the room around them.
const SETTINGS: f32 = 560.;
const AROUND: f32 = 20.;
/// Under the stage they stand in two columns from this width on.
const TWO_COLUMNS: f32 = 780.;

/// A group of a monitor's settings.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::frontend) enum Tab {
    #[default]
    Content,
    Look,
    /// How the desktop's window behaves; where on the taskbar the other is.
    Place,
}

impl Tab {
    pub const ALL: [Self; 3] = [Self::Content, Self::Look, Self::Place];

    /// What tests know it by.
    pub fn key(self) -> &'static str {
        match self {
            Self::Content => "content",
            Self::Look => "look",
            Self::Place => "place",
        }
    }

    pub fn name(self, monitor: Monitor) -> String {
        label(match (self, monitor) {
            (Self::Content, _) => "components.editor.tab.content",
            (Self::Look, _) => "components.editor.tab.look",
            (Self::Place, Monitor::Desktop) => "components.editor.tab.window",
            (Self::Place, Monitor::Taskbar) => "components.editor.tab.place",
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
    tab: Tab,
    /// The device whose settings are open in the list (`content`).
    device: Option<String>,
    /// It was opened from elsewhere and is to be scrolled into view.
    reveal: Rc<Cell<bool>>,
    /// The text boxes of its names (`names`).
    names: names::Fields,
    /// What is behind the monitor on the stage; as the theme is until one
    /// is chosen.
    backdrop: Option<stage::Backdrop>,
    /// The width being dragged on the stage.
    stretching: Option<stage::Stretching>,
    /// The size the strip took when it was last laid out.
    strip: Rc<Cell<Option<(f32, f32)>>>,
    /// The taskbar's monitor as drawn on the stage.
    bar: monitors::BarImage,
    /// The items of a number format of one's own are shown.
    format_open: bool,
    /// The families the taskbar's text can be set in are listed.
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
    /// Opens the editor of `monitor` at `tab` (where it was left without
    /// one), or brings it to the front: one window serves both monitors.
    pub(in crate::frontend) fn open_editor(
        &mut self,
        monitor: Monitor,
        tab: Option<Tab>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        self.show_in_editor(monitor, tab, cx);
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
        let scale = self.nav.ui_scale as f32 / 100.;
        // Hidden in the tray, the main window is nowhere to open beside.
        let beside = self.main_visible();
        let screen = beside
            .then(|| window.display(cx))
            .flatten()
            .or_else(|| cx.primary_display())
            .map(|display| display.visible_bounds());
        let within = |wanted: Size<f32>| {
            let wanted = size(px(wanted.width * scale), px(wanted.height * scale));
            screen.map_or(wanted, |screen| wanted.min(&screen.size))
        };
        let wanted = match monitor {
            Monitor::Desktop => SIZE,
            Monitor::Taskbar => Size {
                height: BAR_HEIGHT,
                ..SIZE
            },
        };
        let middle = match screen {
            Some(screen) if !beside => screen.center(),
            _ => window.bounds().center(),
        };
        let mut bounds = Bounds::centered_at(middle, within(wanted));
        if let Some(screen) = screen {
            let last = screen.bottom_right() - point(bounds.size.width, bounds.size.height);
            bounds.origin = bounds.origin.min(&last).max(&screen.origin);
        }
        let test = self.options.test;
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            focus: !test,
            show: !test,
            app_id: Some(self.options.identifier.clone()),
            window_min_size: Some(within(LEAST)),
            window_background: if crate::platform::supports_backdrop() {
                WindowBackgroundAppearance::MicaBackdrop
            } else {
                WindowBackgroundAppearance::Opaque
            },
            ..TitleBar::window_options()
        };
        let owner = cx.weak_entity();
        let creating = crate::graphics_startup::hold();
        let opened = gpui_kit::open_window(options, cx, move |window, cx| {
            crate::graphics_startup::opened(creating, window);
            let view = cx.new(|cx| EditorWindow {
                desktop: owner.clone(),
                focus: cx.focus_handle(),
            });
            let _ = owner.update(cx, |this, cx| this.editor_opened(&view, window, cx));
            if test {
                crate::platform::show_beneath(window, bounds);
                window.bounds_changed(cx);
                window.refresh();
            }
            view
        });
        self.editor.opening = true;
        cx.spawn(async move |this, cx| {
            let opened = opened.await;
            let _ = this.update(cx, |this, _| {
                this.editor.opening = false;
                if let Err(error) = opened {
                    argus_core::diagnostics::warn(
                        "monitor editor creation",
                        argus_core::diagnostics::error_chain(error.as_ref()),
                    );
                }
            });
        })
        .detach();
    }

    /// Turns the editor to `monitor`, at `tab` if one is given; the other
    /// monitor's starts afresh.
    fn show_in_editor(&mut self, monitor: Monitor, tab: Option<Tab>, cx: &mut Context<Self>) {
        let editor = &mut self.editor;
        if editor.subject != monitor {
            editor.subject = monitor;
            editor.device = None;
            editor.fonts.close();
            editor.stage_scroll.set_offset(Point::default());
            if tab.is_none() {
                editor.tab = Tab::Content;
            }
            editor.scroll.set_offset(Point::default());
        }
        if let Some(tab) = tab {
            self.show_editor_tab(tab, cx);
        }
        self.notify_editor(cx);
    }

    fn show_editor_tab(&mut self, tab: Tab, cx: &mut Context<Self>) {
        let editor = &mut self.editor;
        if editor.tab != tab {
            editor.tab = tab;
            editor.fonts.close();
            editor.scroll.set_offset(Point::default());
        }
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
        self.style_editor(window, cx);
        view.read(cx).focus.clone().focus(window, cx);
    }

    /// The window is gone, and with it its text boxes and what it drew.
    fn editor_closed(&mut self, cx: &mut Context<Self>) {
        self.editor = Editor::default();
        self.overlay.color_picker = None;
        self.perf.readings_order.drop_lift();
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
        let p = self.nav.palette;
        let monitor = self.editor.subject;
        let width = f32::from(window.viewport_size().width);
        let beside = monitor == Monitor::Desktop
            && self.held.settings.desktop_monitor.layout == DeskLayout::Panel;
        let stage = match monitor {
            Monitor::Desktop => self.desk_stage(window, cx),
            Monitor::Taskbar => self.bar_stage(window),
        };
        let settings = self.editor_settings(!beside && width >= TWO_COLUMNS, window, cx);
        // Wider, the window gives the stage more room, never the settings.
        let body = if beside {
            let settings_width = SETTINGS.min(width * 0.58);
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
        let title = self.editor_title(window, cx).into_any_element();
        let toolbar = self.editor_toolbar(window, cx);
        if self.editor.motions.active() {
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
            .child(toolbar)
            .child(body.flex_1().min_h_0())
            .children(self.color_picker_layer(window, cx))
            .children(self.select_overlay(window, cx))
            .when(self.editor_dragging(), |view| {
                view.child(self.editor_drag_capture(cx))
            })
            .into_any_element()
    }

    /// The window's title and its buttons.
    fn editor_title(&self, window: &Window, cx: &Context<Self>) -> impl IntoElement {
        let p = self.nav.palette;
        let monitor = self.editor.subject;
        let glyph = match monitor {
            Monitor::Desktop => "ComputerIcon",
            Monitor::Taskbar => "GaugeIcon",
        };
        let title = div()
            .h_full()
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(10.))
            .px(px(16.))
            .window_control_area(WindowControlArea::Drag)
            .child(icon(glyph, p.accent).size(px(16.)).flex_shrink_0())
            .child(
                div()
                    .truncate()
                    .text_size(theme::font(12.))
                    .child(window_title(monitor)),
            );
        caption::drags_window(div().id("monitor-editor-title"))
            .h(px(40.))
            .flex_shrink_0()
            .flex()
            .child(title)
            .children(caption::window_buttons(window, cx))
    }

    /// The groups of settings, how the desktop's monitor is laid out, and
    /// whether the monitor shows.
    fn editor_toolbar(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let p = self.nav.palette;
        let monitor = self.editor.subject;
        let tabs = Tab::ALL.map(|tab| {
            let selected = tab == self.editor.tab;
            let id = SharedString::from(format!("editor-tab-{}", tab.key()));
            Button::new(id.clone())
                .relative()
                .h_full()
                .px(px(12.))
                .flex()
                .items_center()
                .rounded(px(4.))
                .text_size(theme::font(14.))
                .line_height(theme::line_height())
                .whitespace_nowrap()
                .text_color(if selected { p.ink } else { p.muted })
                .hover(move |tab| tab.text_color(p.ink))
                .role(Role::Tab)
                .aria_selected(selected)
                .accessibility_label(tab.name(monitor))
                .child(tab.name(monitor))
                .when(selected, |button| {
                    button.child(
                        div()
                            .absolute()
                            .left(px(17.))
                            .right(px(17.))
                            .bottom(px(5.))
                            .h(px(3.))
                            .rounded(px(1.5))
                            .bg(p.accent),
                    )
                })
                .when(self.options.test, |button| {
                    button.child(layout::anchor_probe(id, self.nav.anchors.clone()))
                })
                .on_click(cx.listener(move |this, _, _, cx| this.show_editor_tab(tab, cx)))
        });
        let layouts = (monitor == Monitor::Desktop).then(|| {
            let now = self.held.settings.desktop_monitor.layout;
            self.monitor_segments(
                "editor-layout",
                [("panel", DeskLayout::Panel), ("strip", DeskLayout::Strip)]
                    .into_iter()
                    .map(|(name, layout)| {
                        (
                            label(&format!("components.desktop.layout.{name}")),
                            MonitorPatch::Desktop(DesktopMonitorPatch {
                                layout: Some(layout),
                                ..Default::default()
                            }),
                            now == layout,
                        )
                    })
                    .collect(),
                cx,
            )
        });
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
        div()
            .h(px(47.))
            .flex_shrink_0()
            .px(px(AROUND - 8.))
            .flex()
            .items_center()
            .gap(px(20.))
            .border_b_1()
            .border_color(p.stroke)
            .child(div().h_full().flex_1().min_w_0().flex().children(tabs))
            .children(layouts)
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(8.))
                    .pr(px(8.))
                    .child(
                        div()
                            .text_color(p.muted)
                            .child(label("components.editor.show")),
                    )
                    .child(shown),
            )
    }

    /// The settings of the group chosen, in one column or two.
    fn editor_settings(
        &mut self,
        two: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let monitor = self.editor.subject;
        if self.editor.fonts.open {
            return self.font_chooser(window, cx);
        }
        let (first, second) = match (self.editor.tab, monitor) {
            (Tab::Content, Monitor::Desktop) => self.device_list(monitor, two, window, cx),
            (Tab::Content, Monitor::Taskbar) => {
                let (devices, _) = self.device_list(monitor, false, window, cx);
                let mut second = self.format_cards(cx);
                second.push(self.bar_card_card(window, cx));
                (devices, second)
            }
            (Tab::Look, Monitor::Desktop) => self.desk_look_cards(window, cx),
            (Tab::Look, Monitor::Taskbar) => self.bar_look_cards(window, cx),
            (Tab::Place, Monitor::Desktop) => (self.desk_window_cards(window, cx), Vec::new()),
            (Tab::Place, Monitor::Taskbar) => self.bar_place_cards(window, cx),
        };
        let column = |cards: Vec<AnyElement>| {
            div()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(18.))
                .children(cards)
        };
        let cards = if two {
            // The second stands empty where there is but one: rows as wide as
            // the window leave a title far from its control.
            div()
                .flex()
                .items_start()
                .gap(px(AROUND))
                .child(column(first).flex_basis(px(0.)).flex_grow(1.35))
                .child(column(second).flex_basis(px(0.)).flex_grow(1.))
        } else {
            column(first.into_iter().chain(second).collect())
        };
        let scroll = self.editor.scroll.clone();
        div()
            .id("editor-settings-frame")
            .relative()
            .size_full()
            .child(
                div()
                    .id("editor-settings")
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&scroll)
                    .child(cards.px(px(AROUND)).pt(px(18.)).pb(px(24.))),
            )
            .child(scrollbar::scrollbar(
                "editor-settings-scrollbar",
                &scroll,
                self.nav.palette.dark,
            ))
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
        if key != "escape" || event.keystroke.modifiers.modified() {
            return;
        }
        if self.overlay.color_picker.is_some() {
            self.close_color_picker(false, window, cx);
        } else if self.editor.fonts.open {
            self.editor.fonts.close();
        } else if self.editor.device.is_some() {
            self.editor.device = None;
        } else {
            return;
        }
        self.notify_editor(cx);
        cx.stop_propagation();
    }

    /// Something is dragged that follows the pointer wherever it goes.
    fn editor_dragging(&self) -> bool {
        self.editor.stretching.is_some() || self.overlay.color_picker.is_some()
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
        if self.editor.stretching.take().is_some() {
            cx.notify();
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
            "tab": editor.tab.key(),
            "device": editor.device,
            "fonts": editor.fonts.open,
            "names": editor.names.test_state(cx),
            "devices": self.device_test_state(monitor),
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
