//! Test-only control: `--test` instances read JSON lines that switch pages,
//! drive the pointer and keyboard through the normal dispatch path, and print
//! what the interface laid out. Never reachable outside test mode.
//!
//! One control may hold several keys. `Desktop::test_control` applies them in
//! a fixed order, a group of keys at a time; each group is a method in one of
//! the modules below, named after what it stands for.
use super::*;
mod data;
mod input;
mod memory;
mod pointer;
mod probes;
mod report;
mod rows;
mod shell;
mod text_audit;
mod view;
impl Desktop {
    /// Routes JSON test-control preference commands onto typed `FrontendAction`
    /// variants when they represent UI actions rather than saved preferences.
    fn dispatch_test_preference(
        &mut self,
        key: &str,
        value: Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let action = match key {
            "fitProcessColumn" => {
                let Some(col) = value.as_str() else { return };
                FrontendAction::FitProcessColumn(col.to_owned())
            }
            "processColumnsReset" => FrontendAction::ProcessColumnsReset,
            "processSort" => {
                let Some(column) = value["key"]
                    .as_str()
                    .and_then(columns::ProcessColumn::from_key)
                else {
                    return;
                };
                FrontendAction::ProcessSort {
                    column,
                    desc: value["desc"].as_bool().unwrap_or(false),
                }
            }
            "toggleProcessColumn" => {
                let Some(col) = value.as_str() else { return };
                FrontendAction::ToggleProcessColumn(col.to_owned())
            }
            "columnsCategory" => {
                FrontendAction::ColumnsCategory(value.as_str().unwrap_or("all").to_owned())
            }
            "finishOnboarding" => FrontendAction::FinishOnboarding,
            "configurePrivilege" => FrontendAction::ConfigurePrivilege,
            "refreshDiskDetails" => {
                let Some(index) = value.as_u64() else { return };
                FrontendAction::RefreshDiskDetails(index)
            }
            "watchProcess" => FrontendAction::WatchProcess(value),
            "goToService" => {
                let Some(name) = value.as_str() else { return };
                FrontendAction::GoToService(name.to_owned())
            }
            "clearSearch" => FrontendAction::ClearSearch,
            "revealProcess" => FrontendAction::RevealProcess(value),
            "ruleToggle" => FrontendAction::RuleToggle(value),
            "ruleDelete" => FrontendAction::RuleDelete(value),
            "openDetails" => FrontendAction::OpenDetails(value.as_str().map(str::to_owned)),
            "deleteNote" => {
                let Some(id) = value.as_str() else { return };
                FrontendAction::DeleteNote(id.to_owned())
            }
            "pin" => FrontendAction::Pin(value.as_str().map(str::to_owned)),
            "settingsSection" => {
                FrontendAction::SettingsSection(value.as_str().unwrap_or_default().to_owned())
            }
            "historyPage" => FrontendAction::HistoryPage(pages::history::Source::named(
                value.as_str().unwrap_or_default(),
            )),
            pages::performance::rail::HIDE => FrontendAction::SetDeviceHidden(value),
            pages::performance::rail::HIDE_NAME => FrontendAction::SetDeviceNameHidden(value),
            pages::performance::rail::RESTORE => FrontendAction::RestoreDevices,
            pages::performance::rail::DISK_ORDER => FrontendAction::SetDiskOrder(
                pages::performance::rail::DiskOrder::parse(value.as_str().unwrap_or_default()),
            ),
            pages::performance::rail::RESET_ORDER => FrontendAction::ResetDeviceOrder,
            _ if key.starts_with("filter.") => {
                self.set_filter(&key[7..], value.as_str().unwrap_or("all"), cx);
                cx.notify();
                return;
            }
            _ if key.starts_with("dialog.") => {
                if let Some(modal) = &mut self.overlay.modal {
                    if !modal.args.is_object() {
                        modal.args = json!({});
                    }
                    modal.args[&key[7..]] = value;
                }
                cx.notify();
                return;
            }
            _ => {
                self.preference(key, value, window, cx);
                return;
            }
        };
        self.act(action, window, cx);
    }

    /// Prints `ui-settled` once the instance has nothing left to do: no
    /// command awaiting its answer and no shown window with a frame to draw
    /// or present, at three checks in a row 16 ms apart; or after `within` ms
    /// with `settled: false`. A hidden window (the tray's flyouts made ahead
    /// of use, the main window in the tray) draws nothing until shown, so its
    /// demand does not count. Nor does a timer that will change the interface
    /// later (a hover card's delay, a tooltip's): the steps wait for those
    /// themselves.
    fn settle(&mut self, label: String, within: u64, window: &mut Window, cx: &mut Context<Self>) {
        let started = Instant::now();
        let within = std::time::Duration::from_millis(within);
        cx.spawn_in(window, async move |this, cx| {
            let mut quiet = 0;
            loop {
                smol::Timer::after(std::time::Duration::from_millis(16)).await;
                let Ok(busy) = this.update_in(cx, |this, window, cx| {
                    let main = window.window_handle();
                    let drawing =
                        |window: &Window| window.is_visible() && window.has_frame_demand();
                    !this.pending.is_empty()
                        || drawing(window)
                        || cx.windows().into_iter().any(|other| {
                            other != main
                                && other
                                    .update(cx, |_, window, _| drawing(window))
                                    .unwrap_or(false)
                        })
                }) else {
                    return;
                };
                quiet = if busy { 0 } else { quiet + 1 };
                let waited = started.elapsed();
                if quiet >= 3 || waited >= within {
                    println!(
                        "{}",
                        json!({"event":"ui-settled","label":label,"settled":quiet >= 3,
                            "ms":waited.as_millis() as u64})
                    );
                    return;
                }
            }
        })
        .detach();
    }

    /// `"in": "rules"` or `"editor"`: the control's text, pointer and keys go
    /// to the rules window or to the monitors' editor.
    fn control_beside(&mut self, control: &Value, cx: &mut Context<Self>) {
        let name = control["in"].as_str().unwrap_or_default();
        let handle = match name {
            "rules" => self.rules.window(),
            "editor" => self.editor.window(),
            _ => panic!("in: no window {name}"),
        };
        let Some(handle) = handle else {
            panic!("the {name} window is not open");
        };
        let control = control.clone();
        let owner = cx.weak_entity();
        cx.defer(move |cx| {
            let _ = handle.update(cx, |_, window, cx| {
                let _ = owner.update(cx, |this, cx| {
                    this.control_forms(&control, window, cx);
                    this.control_pointer(&control, window, cx);
                    this.control_keys(&control, window, cx);
                    this.notify_rules(cx);
                    this.notify_editor(cx);
                });
            });
        });
    }

    pub(in crate::frontend) fn test_control(
        &mut self,
        control: &Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Asked on its own line after the controls it waits for, which are
        // then already applied; answering it changes nothing.
        if let Some(label) = control["settle"].as_str() {
            let within = control["within"].as_u64().unwrap_or(5000);
            self.settle(label.to_owned(), within, window, cx);
            return;
        }
        // Also on its own line: the frame it records shows what the controls
        // before it left.
        if let Some(label) = control["inspectText"].as_str() {
            self.inspect_text(label.to_owned(), window, cx);
            return;
        }
        if control["in"].is_string() {
            self.control_beside(control, cx);
            return;
        }
        self.control_forms(control, window, cx);
        self.control_tray(control, window, cx);
        self.control_monitors(control, window, cx);
        self.control_window(control, window, cx);
        self.control_probes(control, window, cx);
        if self.control_endings(control, window) {
            return;
        }
        self.control_pointer(control, window, cx);
        self.inspect_layout(control, window, cx);
        self.control_header_click(control, window, cx);
        if self.control_data(control, window, cx) {
            return;
        }
        self.control_notices(control, window, cx);
        self.control_keys(control, window, cx);
        self.control_rows(control, window, cx);
        self.control_view(control, window, cx);
        // A passive control stands for the input it dispatches alone: it draws
        // again only what the same input from the system would, so a frame
        // trace shows what a pointer move or a wheel notch invalidates.
        if control["passive"].as_bool() != Some(true) {
            cx.notify();
        }
    }
}
