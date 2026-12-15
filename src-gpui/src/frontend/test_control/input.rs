//! Test controls for text and keys: a form's values, synthetic keys, a
//! select box's choice, and where the settings page stands.
use super::*;

impl Desktop {
    /// `formValues`: the text of a dialog's fields or of the page's own boxes.
    pub(super) fn control_forms(
        &mut self,
        control: &Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.options.fixture.is_some()
            && let Some(fields) = control["formValues"].as_object()
        {
            if let Some(form) = self
                .overlay
                .modal
                .as_ref()
                .and_then(|m| m.message_form.as_ref())
            {
                if let Some(value) = fields.get("messageTitle").and_then(Value::as_str) {
                    form.title
                        .update(cx, |state, cx| state.set_value(value, window, cx));
                }
                if let Some(value) = fields.get("messageBody").and_then(Value::as_str) {
                    form.body
                        .update(cx, |state, cx| state.set_value(value, window, cx));
                }
                return;
            }
            // A dialog's fields, or the page's own boxes (`historyReadingSearch`).
            for (key, value) in fields {
                let input = self
                    .overlay
                    .forms
                    .get(key)
                    .or_else(|| self.overlay.inputs.get(key))
                    .cloned();
                if let (Some(input), Some(value)) = (input, value.as_str()) {
                    input.update(cx, |state, cx| state.set_value(value, window, cx));
                }
            }
        }
    }

    /// `keys`, `clickSelect`, `settingsSection` and `locate`.
    pub(super) fn control_keys(
        &mut self,
        control: &Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.options.fixture.is_some()
            && let Some(keys) = control["keys"].as_array()
        {
            // Synthetic keys through the normal dispatch path, for dialogs and the recorder.
            let strokes = keys
                .iter()
                .filter_map(Value::as_str)
                .filter_map(|k| Keystroke::parse_with_os(k, OperatingSystem::Windows).ok())
                .collect::<Vec<_>>();
            window.defer(cx, move |window, cx| {
                for stroke in strokes {
                    let modifiers = |modifiers| {
                        PlatformInput::ModifiersChanged(ModifiersChangedEvent {
                            modifiers,
                            capslock: Default::default(),
                        })
                    };
                    window.dispatch_event(modifiers(stroke.modifiers), cx);
                    window.dispatch_event(
                        PlatformInput::KeyDown(KeyDownEvent {
                            keystroke: stroke.clone(),
                            is_held: false,
                            prefer_character_input: false,
                        }),
                        cx,
                    );
                    window
                        .dispatch_event(PlatformInput::KeyUp(KeyUpEvent { keystroke: stroke }), cx);
                    window.dispatch_event(modifiers(Modifiers::default()), cx);
                }
            });
        }
        if self.options.fixture.is_some()
            && let Some(id) = control["clickSelect"].as_str()
            && let Some(bounds) = self.nav.anchors.borrow().get(id).copied()
        {
            let position = bounds.center();
            window.defer(cx, move |window, cx| {
                for event in [
                    PlatformInput::MouseMove(MouseMoveEvent {
                        position,
                        ..Default::default()
                    }),
                    PlatformInput::MouseDown(MouseDownEvent {
                        position,
                        button: MouseButton::Left,
                        click_count: 1,
                        ..Default::default()
                    }),
                    PlatformInput::MouseUp(MouseUpEvent {
                        position,
                        button: MouseButton::Left,
                        click_count: 1,
                        ..Default::default()
                    }),
                ] {
                    window.dispatch_event(event, cx);
                }
            });
        }
        if let Some(section) = control["settingsSection"].as_str() {
            self.set_settings_section(section, window, cx);
        }
        // Also where the page is too narrow for the list of its sections.
        if let Some(section) = control["componentsSection"].as_str() {
            self.open_components(section, window, cx);
        }
        // An element of the settings' or the components' page in view,
        // wherever its section begins; or of the dialog that is open, in
        // its body.
        if let Some(anchor) = control["reveal"].as_str() {
            let bounds = self.nav.anchors.borrow().get(anchor).copied();
            let bounds = bounds.unwrap_or_else(|| panic!("reveal: no anchor {anchor}"));
            if let Some(modal) = &self.overlay.modal {
                assert!(
                    self.reveal_in_dialog(modal.id, bounds),
                    "reveal: no dialog body for {anchor}"
                );
            } else {
                let rail = match self.nav.page {
                    Page::Settings => &mut self.nav.settings_rail,
                    Page::Components => &mut self.nav.components_rail,
                    Page::Processes
                    | Page::Performance
                    | Page::Services
                    | Page::Startup
                    | Page::Network
                    | Page::Users
                    | Page::History
                    | Page::About => {
                        panic!("reveal: {} has no sections", self.nav.page.as_str())
                    }
                };
                rail.reveal(bounds);
            }
            cx.notify();
        }
        if let (Some(section), Some(item)) = (
            control["locate"]["section"].as_str(),
            control["locate"]["item"].as_str(),
        ) {
            // Points out a settings card as a notice does (test only).
            self.locate_setting(section, item, window, cx);
        }
    }
}
