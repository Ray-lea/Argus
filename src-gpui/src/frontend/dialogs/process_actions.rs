//! Process actions from dialogs and menus: ending processes and trees,
//! priorities and efficiency mode in batches, rules made from a process,
//! and restarting Explorer.
use super::*;

fn priority_warning(
    results: &[crate::app_command::BatchItemResult],
    wanted: Option<argus_core::actions::Priority>,
    first_error: &str,
) -> Option<String> {
    use crate::app_command::BatchItemValue;
    let (mut applied, mut downgraded, mut failed) = (0, 0, 0);
    for item in results {
        match (&item.result, wanted) {
            (Err(_), _) => failed += 1,
            (Ok(BatchItemValue::Priority(got)), Some(want)) if *got != want => downgraded += 1,
            (Ok(_), _) => applied += 1,
        }
    }
    let mut lines = Vec::new();
    if failed > 0 {
        // The partial notice counts all changes, including an applied lower priority.
        lines.push(tr!(
            "actions.priority.partial",
            count = applied + downgraded,
            failed = failed
        ));
        lines.push(first_error.to_owned());
    }
    if downgraded > 0 {
        lines.push(label("actions.priority.downgraded"));
    }
    (!lines.is_empty()).then(|| lines.join("\n"))
}

impl Desktop {
    /// The number of processes started under `root`, as the process tree counts them.
    pub(super) fn descendants(&self, pid: u32, create_time: i64) -> usize {
        let Some(snapshot) = self.snapshot.as_ref() else {
            return 0;
        };
        let Some(root) = snapshot
            .processes
            .iter()
            .find(|p| p.pid == pid && p.create_time.0 == create_time)
        else {
            return 0;
        };
        let mut children: HashMap<u32, Vec<&argus_core::ProcessRow>> = HashMap::new();
        for p in &snapshot.processes {
            children.entry(p.ppid).or_default().push(p);
        }
        let mut seen = HashSet::from([root.pid]);
        let mut stack = vec![root];
        let mut count = 0;
        while let Some(p) = stack.pop() {
            for c in children.get(&p.pid).into_iter().flatten() {
                if model::parent_predates(p, c) && seen.insert(c.pid) {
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
        let command_name = match kind {
            "end" => "kill_process",
            "endTree" => "kill_process_tree",
            "priority" => "set_priority",
            "ioPriority" => "set_io_priority",
            "memoryPriority" => "set_memory_priority",
            "suspend" => "set_suspended",
            _ => "set_efficiency_mode",
        };
        let on = args.get("on").and_then(Value::as_bool);
        let priority = (!args["priority"].is_null()).then(|| args["priority"].clone());
        let Ok(operation) = crate::app_command::BatchOperation::from_name(
            command_name,
            priority.as_ref(),
            on,
            false,
        ) else {
            return;
        };
        let targets = if kind == "endTree" {
            members.iter().take(1).cloned().collect::<Vec<_>>()
        } else {
            members
        }
        .into_iter()
        .map(|member| crate::app_command::BatchTarget {
            pid: member["pid"].as_u64().unwrap_or(0) as u32,
            create_time: member["createTime"].as_i64().unwrap_or(0),
        })
        .collect::<Vec<_>>();
        if self.options.fixture.is_some() {
            return;
        }
        self.request(
            crate::app_command::AppCommand::ProcessBatch(crate::app_command::ProcessBatchRequest {
                kind: kind.to_owned(),
                operation,
                name,
                priority,
                on,
                picked: args["picked"].as_u64(),
                targets,
            }),
            None,
            crate::app_command::RequestMeta::default(),
            window,
            cx,
        );
    }

    pub(super) fn batch_done(&mut self, batch: &crate::app_command::BatchReply) {
        let kind = batch.kind.as_str();
        let command = batch.command.as_str();
        let name = batch.name.clone();
        let results = &batch.results;
        let failed = results
            .iter()
            .filter(|r| r.result.is_err())
            .collect::<Vec<_>>();
        let total = results.len();
        // Rows picked together have their own texts: they count the
        // processes instead of naming them (`picks`).
        let picked = batch.picked.is_some();
        // The first failure's cause alone, for the texts that say what failed
        // themselves, and as a whole notice, for those that do not (ending).
        let (first_error, first_notice) = failed
            .first()
            .and_then(|r| {
                r.result.as_ref().err().map(|error| {
                    // One of several names the process that failed, as the
                    // list shows it: the group's or the picked rows' name
                    // would say they all failed.
                    let target = if total > 1 || picked {
                        self.listed_name(r.pid).unwrap_or_else(|| {
                            if picked {
                                format!("PID {}", r.pid)
                            } else {
                                name.clone()
                            }
                        })
                    } else {
                        name.clone()
                    };
                    let meta = crate::app_command::RequestMeta {
                        target_name: Some(target),
                        ..Default::default()
                    };
                    (
                        self.action_cause(command, Some(r.pid), &meta, error),
                        self.action_error(command, Some(r.pid), &meta, error),
                    )
                })
            })
            .unwrap_or_default();
        let outdated = failed.iter().any(|r| {
            matches!(
                r.result.as_ref().err(),
                Some(crate::app_command::HostActionError::ServiceOutdated)
            )
        });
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
                            error = first_notice,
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
                    (ToastKind::Error, first_notice, 5000)
                }
            }
            "endTree" => {
                let report = results.first().and_then(|r| match &r.result {
                    Ok(crate::app_command::BatchItemValue::TreeKill(report)) => Some(report),
                    _ => None,
                });
                if !failed.is_empty() {
                    (ToastKind::Error, first_notice, 5000)
                } else if let Some(report) = report.filter(|r| r.criticality_unknown > 0) {
                    (
                        ToastKind::Error,
                        tr!(
                            "actions.endTree.unchecked",
                            count = report.terminated as u64,
                            failed = report.failed as u64,
                            unchecked = report.criticality_unknown as u64
                        ),
                        5000,
                    )
                } else if let Some(report) = report.filter(|r| r.failed > 0) {
                    (
                        ToastKind::Error,
                        tr!(
                            "actions.endTree.partial",
                            count = report.terminated as u64,
                            failed = report.failed as u64
                        ),
                        5000,
                    )
                } else {
                    let terminated = report.map_or(0, |r| r.terminated as u64);
                    (
                        ToastKind::Success,
                        tr!("actions.endTree.done", count = terminated),
                        2500,
                    )
                }
            }
            "priority" => {
                let wanted = batch
                    .priority
                    .as_ref()
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                let wanted_typed: Option<argus_core::actions::Priority> = batch
                    .priority
                    .as_ref()
                    .and_then(|v| serde_json::from_value(v.clone()).ok());
                if failed.len() == total {
                    (
                        ToastKind::Error,
                        argus_core::i18n::format(
                            &format!("{scope}.priority.failed"),
                            &[("name", &name), ("error", &first_error)],
                        ),
                        5000,
                    )
                } else if let Some(warning) = priority_warning(results, wanted_typed, &first_error)
                {
                    (ToastKind::Error, warning, 5000)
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
                let wanted = batch
                    .priority
                    .as_ref()
                    .and_then(Value::as_str)
                    .unwrap_or_default();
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
                let state = if batch.on == Some(true) { "on" } else { "off" };
                if failed.len() == total {
                    (
                        ToastKind::Error,
                        argus_core::i18n::format(
                            &format!("{scope}.{action}.{state}.failed"),
                            &[("name", &name), ("error", &first_error)],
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
    pub(in crate::frontend) fn add_rule_for(
        &mut self,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if name.is_empty() {
            return;
        }
        // While a settings command is in flight the rules are about to change
        // (the program's rule removed, say): its rule is looked for once the
        // commands before have answered, and only a program that has none
        // then is asked about (`settings_edit::open_rule`).
        if self.awaits(&Answer::Settings) {
            self.edit_settings(
                crate::frontend::backend::settings_edit::open_rule(name),
                window,
                cx,
            );
            self.set_settings_section("rules", window, cx);
            return;
        }
        let rule =
            crate::frontend::backend::settings_edit::rule_for(&self.held.settings.rules, name);
        if let Some(id) = rule.map(|rule| rule.id.clone()) {
            self.nav.focus_rule = Some((id, Instant::now()));
            self.set_settings_section("rules", window, cx);
            return;
        }
        let Some(snapshot) = self.snapshot.as_ref() else {
            return;
        };
        let same = snapshot
            .processes
            .iter()
            .filter(|p| model::same_executable_name(&p.name, name))
            .collect::<Vec<_>>();
        let process = same.first().copied().cloned();
        let broad = SHARED_HOSTS.contains(&name.to_ascii_lowercase().as_str())
            || same
                .iter()
                .map(|p| p.path.as_deref().unwrap_or("").to_lowercase())
                .collect::<HashSet<_>>()
                .len()
                > 1;
        let display = name_of(&same).unwrap_or_else(|| name.to_owned());
        let name = name.to_owned();
        let create = move |this: &mut Desktop, window: &mut Window, cx: &mut Context<Desktop>| {
            let id = format!(
                "native-{}",
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_nanos()
            );
            let priority = process
                .as_ref()
                .and_then(model::priority_class)
                .filter(|p| *p != "normal" && PRIORITIES.contains(p))
                .and_then(|p| serde_json::from_value(json!(p)).ok());
            let rule = argus_core::rules::ProcessRule {
                id: id.clone(),
                name: name.clone(),
                enabled: true,
                priority,
                efficiency: if process.as_ref().is_some_and(|p| p.efficiency) {
                    Some(true)
                } else {
                    None
                },
            };
            // Shown once saved; a rule the program has by then is shown
            // instead.
            this.nav.focus_rule = Some((id, Instant::now()));
            this.edit_settings(
                crate::frontend::backend::settings_edit::add_rule(rule),
                window,
                cx,
            );
            this.set_settings_section("rules", window, cx);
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
        let pid = args["pid"].as_u64().unwrap_or(0) as u32;
        let create_time = args["createTime"].as_i64().unwrap_or(0);
        if create_time < 0 {
            self.notify_toast(ToastKind::Info, label("processes.identityPending"));
            return;
        }
        let key = dump_key(pid, create_time);
        if self.overlay.dumps.contains_key(&key) {
            return;
        }
        let name = text(args, "name").to_owned();
        let writing = self.toast_with(
            ToastKind::Info,
            tr!("actions.dump.writing", name = &name),
            600_000,
            vec![],
        );
        self.overlay.dumps.insert(key, writing);
        // A fixture writes nothing: a test control (`resolve`) answers instead.
        self.request(
            crate::app_command::AppCommand::CreateDump { pid, create_time },
            None,
            crate::app_command::RequestMeta {
                target_name: Some(name),
                ..Default::default()
            },
            window,
            cx,
        );
        cx.notify();
    }

    /// Says where the dump went, with a button that shows it in Explorer as
    /// Task Manager's "Open file location" does, or why there is none.
    pub(super) fn dump_finished(
        &mut self,
        pid: u32,
        create_time: i64,
        name: &str,
        outcome: Result<&str, &crate::app_command::HostActionError>,
    ) {
        if let Some(writing) = self.overlay.dumps.remove(&dump_key(pid, create_time)) {
            self.dismiss_toast(writing);
        }
        match outcome {
            Ok(path) => {
                let reveal = path.to_owned();
                self.toast_titled(
                    ToastKind::Success,
                    Some(tr!("actions.dump.done", name = name)),
                    breakable_path(path),
                    15000,
                    vec![(
                        label("common.openFileLocation"),
                        Rc::new(
                            move |this: &mut Desktop,
                                  window: &mut Window,
                                  cx: &mut Context<Desktop>| {
                                this.request(
                                    crate::app_command::AppCommand::RevealInExplorer {
                                        path: reveal.clone(),
                                    },
                                    None,
                                    crate::app_command::RequestMeta::default(),
                                    window,
                                    cx,
                                )
                            },
                        ),
                    )],
                );
            }
            Err(error) => {
                let message = self.single_error("dump", "create_dump", Some(pid), name, error);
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
        pid: Option<u32>,
        name: &str,
        error: &crate::app_command::HostActionError,
    ) -> String {
        match error.cause() {
            Some(reason) => argus_core::i18n::format(
                &format!("actions.{action}.failed"),
                &[("name", &name), ("error", &reason)],
            ),
            None => self.action_error(
                command,
                pid,
                &crate::app_command::RequestMeta {
                    target_name: Some(name.to_owned()),
                    ..Default::default()
                },
                error,
            ),
        }
    }

    /// Restarts the desktop shell with a pending notice, then says how it went.
    pub(super) fn restart_explorer(
        &mut self,
        shell: Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.overlay.busy.contains("explorer") {
            return;
        }
        self.overlay.busy.insert("explorer".into());
        if boolean(&shell, "locker") {
            self.overlay.explorer_locker = true;
        }
        let pending = self.toast_with(ToastKind::Info, shell_label("restarting"), 60000, vec![]);
        self.overlay.explorer_toast = Some(pending);
        // A fixture shows the restart under way but never asks for it; a
        // test control (`resolve`) answers in its place.
        if self.options.fixture.is_some() {
            return;
        }
        let pid = shell["pid"].as_u64().unwrap_or(0) as u32;
        let create_time = shell["createTime"].as_i64().unwrap_or(0);
        self.request(
            crate::app_command::AppCommand::RestartExplorer { pid, create_time },
            None,
            crate::app_command::RequestMeta::default(),
            window,
            cx,
        );
    }

    pub(super) fn explorer_finished(
        &mut self,
        error: Option<&crate::app_command::HostActionError>,
    ) {
        self.overlay.busy.remove("explorer");
        self.overlay.explorer_locker = false;
        if let Some(id) = self.overlay.explorer_toast.take() {
            self.dismiss_toast(id);
        }
        let Some(error) = error else {
            self.notify_toast(ToastKind::Success, shell_label("done"));
            return;
        };
        let (kind_key, code, shell_missing) = match error {
            crate::app_command::HostActionError::Restart(err) => {
                use crate::explorer::ErrorKind;
                let suffix = match err.kind {
                    ErrorKind::Stale => "stale",
                    ErrorKind::Unsupported => "unsupported",
                    ErrorKind::Permission => "permission",
                    ErrorKind::Prepare => "prepare",
                    ErrorKind::Shutdown => "shutdown",
                    ErrorKind::Restore => "restore",
                    ErrorKind::Busy => "busy",
                };
                (
                    shell_label(&format!("error.{suffix}")),
                    Some(err.code).filter(|&c| c != 0),
                    err.shell_missing,
                )
            }
            _ => (shell_label("error.prepare"), None, false),
        };
        let mut message = kind_key;
        if let Some(code) = code {
            message = tr!(
                "tasks.explorer.errorCode",
                error = message,
                code = format!("0x{code:08X}")
            );
        }
        let actions: Vec<(String, Handler)> = if shell_missing {
            vec![(shell_label("recover"), Rc::new(recover_shell))]
        } else {
            vec![]
        };
        self.toast_with(ToastKind::Error, message, 15000, actions);
    }
}

/// Opens the desktop shell again after a restart left it closed.
#[cfg(windows)]
fn recover_shell(this: &mut Desktop, window: &mut Window, cx: &mut Context<Desktop>) {
    this.open_dialog(
        "task",
        json!({"command":"%WINDIR%\\explorer.exe"}),
        window,
        cx,
    );
}

#[cfg(target_os = "macos")]
fn recover_shell(_this: &mut Desktop, _window: &mut Window, _cx: &mut Context<Desktop>) {
    if let Err(error) = std::process::Command::new("/usr/bin/open")
        .args(["-a", "Finder"])
        .spawn()
    {
        argus_core::diagnostics::warn(
            "open Finder after restart",
            format_args!("error={:?}", error.kind()),
        );
    }
}

#[cfg(all(not(windows), not(target_os = "macos")))]
fn recover_shell(this: &mut Desktop, window: &mut Window, cx: &mut Context<Desktop>) {
    this.open_dialog("task", json!({"command":"explorer.exe"}), window, cx);
}

/// The process instance a dump is written of.
fn dump_key(pid: u32, create_time: i64) -> String {
    format!("{pid}:{create_time}")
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
    fn priority_warning_includes_partial_failure_cause_and_downgrade() {
        use super::{label, priority_warning};
        use crate::app_command::{BatchItemResult, BatchItemValue, HostActionError};
        use argus_core::actions::Priority::{High, Realtime};
        crate::catalog::register();
        let reason = "case-42";
        let results = [
            BatchItemResult {
                pid: 1,
                result: Ok(BatchItemValue::Priority(Realtime)),
            },
            BatchItemResult {
                pid: 2,
                result: Ok(BatchItemValue::Priority(High)),
            },
            BatchItemResult {
                pid: 3,
                result: Err(HostActionError::Message(reason.into())),
            },
        ];
        let partial = argus_core::tr!("actions.priority.partial", count = 2, failed = 1);
        let downgraded = label("actions.priority.downgraded");
        let mixed = priority_warning(&results, Some(Realtime), reason).unwrap();
        assert_eq!(
            mixed.lines().collect::<Vec<_>>(),
            [partial.as_str(), reason, &downgraded]
        );
        assert_eq!(
            priority_warning(&results[..2], Some(Realtime), ""),
            Some(downgraded)
        );
        assert_eq!(priority_warning(&results[..1], Some(Realtime), ""), None);
    }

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
