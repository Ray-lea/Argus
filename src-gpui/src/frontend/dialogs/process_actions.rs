//! Process actions from dialogs and menus: ending processes and trees,
//! priorities and efficiency mode in batches, rules made from a process,
//! and restarting Explorer.
use super::*;

impl Desktop {
    /// The number of processes started under `root`, as the process tree counts them.
    pub(super) fn descendants(&self, root: &Value) -> usize {
        let processes = values(&self.snapshot["processes"]);
        let mut children: HashMap<u64, Vec<&Value>> = HashMap::new();
        for p in processes {
            children
                .entry(p["ppid"].as_u64().unwrap_or(0))
                .or_default()
                .push(p);
        }
        let mut seen = HashSet::from([root["pid"].as_u64().unwrap_or(0)]);
        let mut stack = vec![root];
        let mut count = 0;
        while let Some(p) = stack.pop() {
            for c in children
                .get(&p["pid"].as_u64().unwrap_or(0))
                .into_iter()
                .flatten()
            {
                let pid = c["pid"].as_u64().unwrap_or(0);
                if model::parent_predates(p, c) && seen.insert(pid) {
                    count += 1;
                    stack.push(c);
                }
            }
        }
        count
    }

    /// Runs one process action on each member off the UI thread and reports
    /// the outcome once, after every member has finished.
    pub(super) fn process_batch(
        &mut self,
        kind: &str,
        args: &Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let members = values(&args["members"]).to_vec();
        let name = text(args, "name").to_owned();
        if members
            .iter()
            .any(|member| number(member, "createTime") < 0.)
        {
            self.notify_toast(ToastKind::Info, label("processes.identityPending"));
            return;
        }
        if members.is_empty() {
            self.notify_toast(ToastKind::Error, label("actions.staleProcess"));
            return;
        }
        let (command, extra) = match kind {
            "end" => ("kill_process", json!({"force":false})),
            "endTree" => ("kill_process_tree", json!({})),
            "priority" => ("set_priority", json!({"priority":args["priority"]})),
            "ioPriority" => ("set_io_priority", json!({"priority":args["priority"]})),
            "memoryPriority" => ("set_memory_priority", json!({"priority":args["priority"]})),
            "suspend" => ("set_suspended", json!({"suspend":args["on"]})),
            _ => ("set_efficiency_mode", json!({"on":args["on"]})),
        };
        let payloads = if kind == "endTree" {
            members.iter().take(1).cloned().collect::<Vec<_>>()
        } else {
            members
        }
        .into_iter()
        .map(|member| {
            let mut payload = json!({"pid":member["pid"],"createTime":member["createTime"]});
            for (key, value) in extra.as_object().into_iter().flatten() {
                payload[key] = value.clone();
            }
            payload
        })
        .collect::<Vec<_>>();
        if self.options.fixture.is_some() {
            return;
        }
        self.next_request += 1;
        let id = self.next_request;
        let summary = json!({"kind":kind,"command":command,"name":name,"priority":args["priority"],"on":args["on"],"picked":args["picked"]});
        self.pending.insert(
            id,
            Pending {
                command: "batch".into(),
                cache: None,
                args: summary.clone(),
            },
        );
        let host = self.host.clone();
        let command = command.to_owned();
        std::thread::spawn(move || {
            let results = payloads
                .into_iter()
                .map(|payload| {
                    let result = crate::dispatch::invoke(&host, &command, payload.clone());
                    json!({"payload":payload,"ok":result.is_ok(),"value":result.unwrap_or_else(|e| e)})
                })
                .collect::<Vec<_>>();
            let mut value = summary;
            value["results"] = json!(results);
            let _ = host.emit("command-response", json!({"id":id,"ok":true,"value":value}));
        });
        let _ = window;
        cx.notify();
    }

    pub(super) fn batch_done(&mut self, value: &Value) {
        let kind = text(value, "kind");
        let command = text(value, "command");
        let name = text(value, "name").to_owned();
        let results = values(&value["results"]);
        let failed = results
            .iter()
            .filter(|r| !boolean(r, "ok"))
            .collect::<Vec<_>>();
        let total = results.len();
        let first_error = failed
            .first()
            .map(|r| self.action_error(command, &r["payload"], &r["value"]))
            .unwrap_or_default();
        let outdated = failed
            .iter()
            .any(|r| text(&r["value"], "kind") == "serviceOutdated");
        // Rows picked together have their own texts: they count the
        // processes instead of naming them (`picks`).
        let picked = value["picked"].as_u64().is_some();
        let scope = if picked {
            "actions.selection"
        } else {
            "actions"
        };
        let (kind_out, text_out, ms) = match kind {
            "end" if picked && failed.is_empty() => (
                ToastKind::Success,
                tr!("actions.selection.end.done", count = total),
                5000,
            ),
            "end" if total > 1 || picked => {
                if failed.is_empty() {
                    (
                        ToastKind::Success,
                        tr!("actions.endGroup.done", name = name, count = total),
                        5000,
                    )
                } else {
                    (
                        ToastKind::Error,
                        tr!(
                            "actions.endGroup.partial",
                            error = first_error,
                            count = failed.len()
                        ),
                        5000,
                    )
                }
            }
            "end" => {
                if failed.is_empty() {
                    (
                        ToastKind::Success,
                        tr!("actions.end.done", name = name),
                        2500,
                    )
                } else {
                    (ToastKind::Error, first_error, 5000)
                }
            }
            "endTree" => {
                let report = &results
                    .first()
                    .map(|r| r["value"].clone())
                    .unwrap_or_default();
                if !failed.is_empty() {
                    (ToastKind::Error, first_error, 5000)
                } else if number(report, "criticalityUnknown") > 0. {
                    (
                        ToastKind::Error,
                        tr!(
                            "actions.endTree.unchecked",
                            count = number(report, "terminated") as u64,
                            failed = number(report, "failed") as u64,
                            unchecked = number(report, "criticalityUnknown") as u64
                        ),
                        5000,
                    )
                } else if number(report, "failed") > 0. {
                    (
                        ToastKind::Error,
                        tr!(
                            "actions.endTree.partial",
                            count = number(report, "terminated") as u64,
                            failed = number(report, "failed") as u64
                        ),
                        5000,
                    )
                } else {
                    (
                        ToastKind::Success,
                        tr!(
                            "actions.endTree.done",
                            count = number(report, "terminated") as u64
                        ),
                        2500,
                    )
                }
            }
            "priority" => {
                let wanted = text(value, "priority");
                if failed.len() == total {
                    (
                        ToastKind::Error,
                        format!(
                            "{}：{first_error}",
                            argus_core::i18n::format(
                                &format!("{scope}.priority.failed"),
                                &[("name", &name)]
                            )
                        ),
                        5000,
                    )
                } else if results.iter().any(|r| {
                    boolean(r, "ok") && r["value"].as_str().is_some_and(|got| got != wanted)
                }) {
                    (ToastKind::Error, label("actions.priority.downgraded"), 5000)
                } else if !failed.is_empty() {
                    (
                        ToastKind::Error,
                        tr!(
                            "actions.priority.partial",
                            count = total - failed.len(),
                            failed = failed.len()
                        ),
                        5000,
                    )
                } else {
                    (
                        ToastKind::Success,
                        argus_core::i18n::format(
                            &format!("{scope}.priority.done"),
                            &[
                                ("name", &name),
                                ("count", &total),
                                ("priority", &label(&format!("processes.priority.{wanted}"))),
                            ],
                        ),
                        2500,
                    )
                }
            }
            "ioPriority" | "memoryPriority" => {
                let wanted = text(value, "priority");
                if failed.len() == total {
                    // The whole sentence, cause included, comes from the
                    // locale, its punctuation too.
                    (
                        ToastKind::Error,
                        argus_core::i18n::format(
                            &format!("{scope}.{kind}.failed"),
                            &[("name", &name), ("error", &first_error)],
                        ),
                        5000,
                    )
                } else if !failed.is_empty() {
                    (
                        ToastKind::Error,
                        argus_core::i18n::format(
                            &format!("actions.{kind}.partial"),
                            &[
                                ("count", &(total - failed.len())),
                                ("failed", &failed.len()),
                                ("error", &first_error),
                            ],
                        ),
                        5000,
                    )
                } else {
                    (
                        ToastKind::Success,
                        argus_core::i18n::format(
                            &format!("{scope}.{kind}.done"),
                            &[
                                ("name", &name),
                                ("count", &total),
                                ("priority", &label(&format!("processes.{kind}.{wanted}"))),
                            ],
                        ),
                        2500,
                    )
                }
            }
            _ => {
                // Efficiency mode and suspension: on or off, with the same three outcomes.
                let action = if kind == "suspend" {
                    "suspend"
                } else {
                    "efficiency"
                };
                let state = if boolean(value, "on") { "on" } else { "off" };
                if failed.len() == total {
                    (
                        ToastKind::Error,
                        format!(
                            "{}：{first_error}",
                            argus_core::i18n::format(
                                &format!("{scope}.{action}.{state}.failed"),
                                &[("name", &name)]
                            )
                        ),
                        5000,
                    )
                } else if !failed.is_empty() {
                    (
                        ToastKind::Error,
                        argus_core::i18n::format(
                            &format!("actions.{action}.{state}.partial"),
                            // Suspension texts name the first cause; efficiency's ignore it.
                            &[
                                ("count", &(total - failed.len())),
                                ("failed", &failed.len()),
                                ("error", &first_error),
                            ],
                        ),
                        5000,
                    )
                } else {
                    (
                        ToastKind::Success,
                        argus_core::i18n::format(
                            &format!("{scope}.{action}.{state}.done"),
                            &[("name", &name), ("count", &total)],
                        ),
                        2500,
                    )
                }
            }
        };
        if kind_out == ToastKind::Error && outdated {
            // Denied while the service needs an update: the notice leads to its card.
            self.toast_with(
                ToastKind::Error,
                text_out,
                10000,
                vec![(
                    label("settings.privilege.update"),
                    Rc::new(
                        |this: &mut Desktop, window: &mut Window, cx: &mut Context<Desktop>| {
                            this.locate_setting("privilege", "privilegedService", window, cx)
                        },
                    ),
                )],
            );
        } else {
            self.toast_with(kind_out, text_out, ms, vec![]);
        }
    }

    /// Opens Settings on the rule for `name`, creating one first.
    pub(super) fn add_rule_for(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        if name.is_empty() {
            return;
        }
        let rules = values(&self.data["settings"]["rules"]).to_vec();
        if let Some(rule) = rules
            .iter()
            .find(|r| model::same_executable_name(text(r, "name"), name))
        {
            self.ui.focus_rule = Some((text(rule, "id").to_owned(), Instant::now()));
            self.preference("settingsSection", json!("rules"), window, cx);
            return;
        }
        let processes = values(&self.snapshot["processes"]);
        let same = processes
            .iter()
            .filter(|p| model::same_executable_name(text(p, "name"), name))
            .collect::<Vec<_>>();
        let process = same.first().cloned().cloned().unwrap_or(Value::Null);
        let broad = SHARED_HOSTS.contains(&name.to_ascii_lowercase().as_str())
            || same
                .iter()
                .map(|p| text(p, "path").to_lowercase())
                .collect::<HashSet<_>>()
                .len()
                > 1;
        let display = name_of(&same).unwrap_or_else(|| name.to_owned());
        let name = name.to_owned();
        let create = move |this: &mut Desktop, window: &mut Window, cx: &mut Context<Desktop>| {
            let priority = process["priorityClass"]
                .as_str()
                .filter(|p| *p != "normal" && PRIORITIES.contains(p))
                .map(|p| json!(p))
                .unwrap_or(Value::Null);
            let id = format!(
                "native-{}",
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_nanos()
            );
            let mut rules = values(&this.data["settings"]["rules"]).to_vec();
            rules.push(
                json!({"id":id,"name":name,"enabled":true,"priority":priority,
                "efficiency":if boolean(&process,"efficiency") {json!(true)} else {Value::Null}}),
            );
            this.request(
                "set_rules",
                json!({"rules":rules}),
                Some("settings"),
                window,
                cx,
            );
            this.ui.focus_rule = Some((id, Instant::now()));
            this.preference("settingsSection", json!("rules"), window, cx);
        };
        if broad {
            self.ask(
                label("actions.ruleScope.title"),
                tr!("actions.ruleScope.body", name = display),
                label("actions.ruleScope.confirm"),
                false,
                create,
                window,
                cx,
            );
        } else {
            create(self, window, cx);
        }
    }

    /// Writes a memory dump of the process in `args` off the UI thread. A
    /// full dump of a large process takes a while: a notice shows meanwhile,
    /// and a second request for the same process waits for the first.
    pub(super) fn create_dump(
        &mut self,
        args: &Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if number(args, "createTime") < 0. {
            self.notify_toast(ToastKind::Info, label("processes.identityPending"));
            return;
        }
        let key = dump_key(args);
        if self.ui.dumps.contains_key(&key) {
            return;
        }
        let writing = self.toast_with(
            ToastKind::Info,
            tr!("actions.dump.writing", name = text(args, "name")),
            600_000,
            vec![],
        );
        self.ui.dumps.insert(key, writing);
        // A fixture writes nothing: a test control (`resolve`) answers instead.
        self.request("create_dump", args.clone(), None, window, cx);
        cx.notify();
    }

    /// Says where the dump went, with a button that shows it in Explorer as
    /// Task Manager's "Open file location" does, or why there is none.
    pub(super) fn dump_finished(&mut self, args: &Value, outcome: Result<&Value, &Value>) {
        if let Some(writing) = self.ui.dumps.remove(&dump_key(args)) {
            self.dismiss_toast(writing);
        }
        let name = text(args, "name");
        match outcome {
            Ok(path) => {
                let path = path.as_str().unwrap_or_default().to_owned();
                let reveal = path.clone();
                self.toast_titled(
                    ToastKind::Success,
                    Some(tr!("actions.dump.done", name = name)),
                    breakable_path(&path),
                    15000,
                    vec![(
                        label("common.openFileLocation"),
                        Rc::new(
                            move |this: &mut Desktop,
                                  window: &mut Window,
                                  cx: &mut Context<Desktop>| {
                                this.request(
                                    "reveal_in_explorer",
                                    json!({"path": reveal}),
                                    None,
                                    window,
                                    cx,
                                )
                            },
                        ),
                    )],
                );
            }
            Err(error) => {
                let message = self.single_error("dump", "create_dump", args, error);
                self.notify_toast_for(ToastKind::Error, message, 8000);
            }
        }
    }

    /// Why one process action failed: Windows's own words after the name of
    /// what failed (`actions.<action>.failed`), or the action's own text for
    /// the cause (`actions.<action>.error.<kind>`).
    pub(super) fn single_error(
        &self,
        action: &str,
        command: &str,
        args: &Value,
        error: &Value,
    ) -> String {
        match error["message"].as_str() {
            Some(reason) if text(error, "kind") == "os" => argus_core::i18n::format(
                &format!("actions.{action}.failed"),
                &[("name", &text(args, "name")), ("error", &reason)],
            ),
            _ => self.action_error(command, args, error),
        }
    }

    /// Restarts Explorer with a pending notice, then says how it went.
    pub(super) fn restart_explorer(
        &mut self,
        shell: Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.ui.busy.contains("explorer") {
            return;
        }
        self.ui.busy.insert("explorer".into());
        if boolean(&shell, "locker") {
            self.ui
                .errors
                .insert("explorerLocker".into(), String::new());
        }
        let pending = self.toast_with(
            ToastKind::Info,
            label("tasks.explorer.restarting"),
            60000,
            vec![],
        );
        self.ui
            .errors
            .insert("explorerToast".into(), pending.to_string());
        // A fixture shows the restart under way but never asks for it; a
        // test control (`resolve`) answers in its place.
        if self.options.fixture.is_some() {
            return;
        }
        self.request(
            "restart_explorer",
            json!({"pid":shell["pid"],"createTime":shell["createTime"]}),
            None,
            window,
            cx,
        );
    }

    pub(super) fn explorer_finished(&mut self, error: Option<&Value>) {
        self.ui.busy.remove("explorer");
        self.ui.errors.remove("explorerLocker");
        if let Some(id) = self
            .ui
            .errors
            .remove("explorerToast")
            .and_then(|id| id.parse::<u64>().ok())
        {
            self.dismiss_toast(id);
        }
        let Some(error) = error else {
            self.notify_toast(ToastKind::Success, label("tasks.explorer.done"));
            return;
        };
        let kind = text(error, "kind");
        let key = if matches!(
            kind,
            "stale" | "unsupported" | "permission" | "prepare" | "shutdown" | "restore" | "busy"
        ) {
            format!("tasks.explorer.error.{kind}")
        } else {
            "tasks.explorer.error.prepare".into()
        };
        let mut message = label(&key);
        if let Some(code) = hex_code(&error["code"]) {
            message = format!("{message} {code}");
        }
        let actions: Vec<(String, Handler)> = if boolean(error, "shellMissing") {
            vec![(
                label("tasks.explorer.recover"),
                Rc::new(
                    |this: &mut Desktop, window: &mut Window, cx: &mut Context<Desktop>| {
                        this.open_dialog(
                            "task",
                            json!({"command":"%WINDIR%\\explorer.exe"}),
                            window,
                            cx,
                        )
                    },
                ),
            )]
        } else {
            vec![]
        };
        self.toast_with(ToastKind::Error, message, 15000, actions);
    }
}

/// The process instance a dump is written of.
fn dump_key(args: &Value) -> String {
    format!("{}:{}", args["pid"], args["createTime"])
}

/// `path` able to wrap after each folder: line breaking (UAX #14) never
/// breaks after a backslash, so a long path broke after its drive's colon
/// and then only at the edge. A zero-width space after each one, shown as
/// nothing, lets the file name start the second line instead.
fn breakable_path(path: &str) -> String {
    path.replace('\\', "\\\u{200B}")
}

#[cfg(test)]
mod tests {
    // Named imports keep the glob-imported GPUI `test` macro out of scope.
    use super::breakable_path;
    use gpui_kit::gpui::LineWrapper;

    #[test]
    fn a_dump_path_wraps_after_its_folders() {
        let path = breakable_path(r"C:\Users\Contoso\AppData\Local\Temp\Review.DMP");
        // Each first line it can wrap after, as shown.
        let lines: Vec<String> = LineWrapper::break_indices(&path)
            .filter(|&at| at > 0 && at < path.len())
            .map(|at| path[..at].replace('\u{200B}', ""))
            .collect();
        assert_eq!(
            lines,
            [
                r"C:",
                r"C:\",
                r"C:\Users\",
                r"C:\Users\Contoso\",
                r"C:\Users\Contoso\AppData\",
                r"C:\Users\Contoso\AppData\Local\",
                r"C:\Users\Contoso\AppData\Local\Temp\",
            ]
        );
        assert_eq!(
            path.replace('\u{200B}', ""),
            r"C:\Users\Contoso\AppData\Local\Temp\Review.DMP"
        );
    }
}
