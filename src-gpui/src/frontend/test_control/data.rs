//! Test controls that stand for the backend (fixture only): page data, a
//! made-up sample, commands held in flight and their answers, and the
//! notices a test never gets on its own.
use super::*;

/// Says that a control named a command `AppCommand::from_test_control` does
/// not build or could not read the arguments of. The key is then left out,
/// and a step that waits on it would otherwise fail far from the cause.
fn refused(control: &str, command: &str) {
    println!(
        "{}",
        json!({"event": "ui-control-refused", "control": control, "command": command})
    );
}

impl Desktop {
    /// `data`, `sample`, `hold` and `resolve`. True when a sample was all the
    /// control held: it has then been shown, and nothing else follows.
    pub(super) fn control_data(
        &mut self,
        control: &Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.options.fixture.is_some()
            && let Some(data) = control["data"].as_object()
        {
            // Each entry as the host would have given it (`fixture`).
            for (key, value) in data {
                if let Err(refused) = self.inject(key, value) {
                    println!("{}", refused.event("data", key));
                }
            }
            // The updater tells its state as it changes (`HostEvent::UpdateStatus`).
            if data.contains_key("updates") {
                self.follow_update_check(window, cx);
            }
            // A replacement startup snapshot follows the same row path as ListStartup.
            if self.nav.page == Page::Startup && data.contains_key("startup") {
                self.table_chrome
                    .startup_order
                    .accept_read(self.next_request + 1);
                self.rebuild_rows(true, cx);
            }
        }
        // A sample made up from the current one (fixture only), accepted as a
        // collected one: taken `at` ms from now on the wall clock, with `set`
        // replacing values by JSON pointer. The first one starts the chart
        // clock as in a live session, so that a test can watch curves scroll
        // while samples arrive (`chartTime` still stops it).
        if self.options.fixture.is_some()
            && let Some(sample) = control.get("sample")
        {
            let wall = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs_f64()
                * 1000.;
            let mut raw = self.fixture_raw.clone().unwrap_or_else(|| json!({}));
            raw["timestamp"] = json!((wall + number(sample, "at")).round());
            raw["seq"] = json!(self.sequence + 1);
            if let Some(set) = sample["set"].as_object() {
                for (pointer, value) in set {
                    if let Some(slot) = raw.pointer_mut(pointer) {
                        *slot = value.clone();
                    } else if let Some((parent, key)) = pointer.rsplit_once('/')
                        && let Some(serde_json::Value::Object(parent)) = raw.pointer_mut(parent)
                    {
                        // A field a sample leaves out while it is unknown.
                        parent.insert(key.to_owned(), value.clone());
                    }
                }
            }
            self.fixture_raw = Some(raw.clone());
            let snap: argus_core::Snapshot =
                serde_json::from_value(raw).expect("valid fixture sample");
            let prev_state = self
                .snapshot
                .as_deref()
                .and_then(|s| s.hardware.cpu_sensors.as_ref().map(|c| c.state));
            let next_state = snap.hardware.cpu_sensors.as_ref().map(|c| c.state);
            let full = self.snapshot.is_none() || prev_state != next_state;
            self.accept_snapshot(Arc::new(snap), window, cx);
            if !self.fixture_samples {
                self.fixture_samples = true;
                self.charts.clock.borrow_mut().set_paused(false);
            }
            if control.as_object().is_some_and(|object| object.len() == 1) {
                self.notify_snapshot(full, window, cx);
                return true;
            }
            cx.notify();
        }
        // A command in flight (fixture only): held and never dispatched, so the
        // view shows what it shows while waiting, until `resolve` answers it.
        if self.options.fixture.is_some()
            && let Some(command) = control["hold"]["command"].as_str()
        {
            match crate::app_command::AppCommand::from_test_control(
                command,
                &control["hold"]["args"],
            ) {
                Ok((cmd, meta)) => {
                    self.next_request += 1;
                    self.pending.insert(
                        self.next_request,
                        Pending {
                            command: cmd.pending(),
                            cache: control["hold"]["cache"].as_str().and_then(Answer::named),
                            meta,
                        },
                    );
                }
                Err(_) => refused("hold", command),
            }
        }
        // Answers a held command, or one made up here, through the normal
        // completion path (fixture only): nothing is ended or restarted.
        if self.options.fixture.is_some()
            && let Some(command) = control["resolve"]["command"].as_str()
        {
            let answer = &control["resolve"];
            let held = self
                .pending
                .iter()
                .find(|(_, pending)| pending.command.command_name() == command)
                .map(|(id, _)| *id);
            let id = match held {
                Some(id) => Some(id),
                None => {
                    match crate::app_command::AppCommand::from_test_control(
                        command,
                        &answer["args"],
                    ) {
                        Ok((cmd, meta)) => {
                            self.next_request += 1;
                            self.pending.insert(
                                self.next_request,
                                Pending {
                                    command: cmd.pending(),
                                    cache: answer["cache"].as_str().and_then(Answer::named),
                                    meta,
                                },
                            );
                            Some(self.next_request)
                        }
                        Err(_) => {
                            refused("resolve", command);
                            None
                        }
                    }
                }
            };
            if let Some(id) = id {
                let value = answer["value"].clone();
                let result = if boolean(answer, "ok") {
                    crate::app_command::AppReply::from_resolve(command, value)
                } else {
                    Err(crate::app_command::HostActionError::from_resolve(
                        command, value,
                    ))
                };
                self.complete(id, result, window, cx);
            }
        }
        false
    }

    /// `toast`, `starPrompt`, `portableNotice`, `updateNotice` and
    /// `recordHotkey`.
    pub(super) fn control_notices(
        &mut self,
        control: &Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(text) = control["toast"].as_str() {
            self.notify_toast(widgets::ToastKind::Info, text.to_owned());
        }
        // The star request, whatever the day (tests never get it on their own).
        if control["starPrompt"].as_bool() == Some(true) {
            self.show_star();
        }
        // A portable copy's notice, which tests never get on their own either.
        if control["portableNotice"].as_bool() == Some(true) {
            self.show_portable_notice();
        }
        if self.options.fixture.is_some() && control["updateNotice"].as_bool() == Some(true) {
            // With no status told, the notice of an update ready to install.
            let status = self.held.updates.get();
            let state = status.map_or(crate::updater::UpdatePhase::Ready, |status| status.state);
            let version = status
                .and_then(|status| status.version.clone())
                .unwrap_or_default();
            self.show_update_notice(state, &version);
        }
        if control["recordHotkey"].as_bool() == Some(true) {
            self.begin_hotkey(window, cx);
        }
    }
}
