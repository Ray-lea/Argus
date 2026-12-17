//! Which locale texts a failed action's notice is made of, apart from the
//! state the notice reads names from.

use crate::app_command::{HostActionError, RequestMeta};
use argus_core::actions::ActionError;
use argus_core::services::ServiceAction;

/// The group of a process action with its own `actions.<group>.error.<kind>`
/// texts for the causes of Argus's own.
pub(super) fn own_error_texts(command: &str) -> Option<&'static str> {
    match command {
        // A process and its tree fail for the same causes.
        "kill_process" | "kill_process_tree" => Some("end"),
        "set_priority" => Some("priority"),
        "set_efficiency_mode" => Some("efficiency"),
        "set_suspended" => Some("suspend"),
        "set_io_priority" => Some("ioPriority"),
        "set_memory_priority" => Some("memoryPriority"),
        "set_cpu_sets" => Some("cpuSets"),
        "create_dump" => Some("dump"),
        "debug_process" => Some("debug"),
        "control_process_window" => Some("window"),
        _ => None,
    }
}

/// Shared permission/outdated error keys reused across process actions,
/// connections, and services.
pub(super) fn shared_permission_cause(kind: &str) -> Option<&'static str> {
    match kind {
        "accessDenied" => Some("actions.error.accessDenied"),
        "serviceOutdated" => Some("actions.error.serviceOutdated"),
        _ => None,
    }
}

/// Resolves a process action's error text key: action-specific first, then
/// shared `actions.error.*` fallbacks.
pub(super) fn resolve_action_cause_key(
    action: &str,
    kind: &str,
    has_key: impl Fn(&str) -> bool,
) -> Option<String> {
    let specific = format!("actions.{action}.error.{kind}");
    if has_key(&specific) {
        return Some(specific);
    }
    if matches!(action, "dump" | "debug") && kind == "notFound" {
        return Some("actions.error.notFoundNamed".to_owned());
    }
    if !matches!(action, "dump" | "debug" | "window") {
        let shared = match kind {
            "accessDenied" => Some("actions.error.accessDenied"),
            "accessDeniedPrivileged" => Some("actions.error.accessDeniedPrivileged"),
            "serviceOutdated" => Some("actions.error.serviceOutdated"),
            "refused" => Some("actions.error.refused"),
            "notFound" => Some("actions.error.notFound"),
            _ => None,
        };
        if let Some(key) = shared.filter(|key| has_key(key)) {
            return Some(key.to_owned());
        }
    }
    None
}

/// Formats the localized cause for a process action.
pub(super) fn format_action_cause(action: &str, kind: &str, name: &str) -> Option<String> {
    let key = resolve_action_cause_key(action, kind, |k| argus_core::i18n::text(k) != k)?;
    Some(argus_core::i18n::format(&key, &[("name", &name)]))
}

/// Resolves the localized cause for closing a connection.
pub(super) fn connection_cause(kind: &str) -> Option<String> {
    let specific = format!("connections.close.error.{kind}");
    let text = argus_core::i18n::text(&specific);
    if text != specific {
        return Some(text);
    }
    shared_permission_cause(kind).map(argus_core::i18n::text)
}

/// Resolves the localized cause for a service operation (after `services.failed.*`).
pub(super) fn service_cause(kind: &str) -> Option<String> {
    let specific = format!("services.cause.{kind}");
    let text = argus_core::i18n::text(&specific);
    if text != specific {
        return Some(text);
    }
    shared_permission_cause(kind).map(argus_core::i18n::text)
}

/// The text that names which process action failed, before every cause,
/// as the batch texts put it (`actions.<group>.failed`), for the actions
/// whose notice is the failure alone: the action's own texts
/// (`actions.<group>.error.<kind>`) give the cause only. Batches that name
/// the action themselves and dumps and debugging (`single_error`) are not
/// here, so that no notice says it twice.
pub(super) fn process_failure(command: &str) -> Option<&'static str> {
    match command {
        "kill_process" => Some("actions.end.failed"),
        "kill_process_tree" => Some("actions.endTree.failed"),
        "control_process_window" => Some("actions.window.failed"),
        _ => None,
    }
}

/// Whether the notice for `error` says first what failed
/// (`process_failure`), as it does for every cause but one: ending the
/// desktop's Explorer has its own sentence that says it.
pub(super) fn names_what_failed(error: &HostActionError) -> bool {
    !matches!(error, HostActionError::Action(ActionError::DesktopShell))
}

/// The text that names the connection that could not be closed, from its
/// two ends, before the cause: in Windows's or the host's words, or of
/// Argus's own (`connections.close.error.<kind>`).
pub(super) fn connection_failure(command: &str) -> Option<&'static str> {
    (command == "close_connection").then_some("connections.close.failed")
}

/// The notice for a connection that could not be closed: its two ends, as
/// the request recorded them (`RequestMeta::connection`), then `cause`.
/// `None` for any other command.
pub(super) fn connection_notice(command: &str, meta: &RequestMeta, cause: &str) -> Option<String> {
    let key = connection_failure(command)?;
    let (local, remote) = meta.connection.clone().unwrap_or_default();
    Some(argus_core::i18n::format(
        key,
        &[
            ("local", &local),
            ("remote", &remote),
            ("error", &cause.trim()),
        ],
    ))
}

/// Whether `command` changes a Windows service (and names it by the display
/// name the menu passed along).
pub(super) fn changes_service(command: &str) -> bool {
    matches!(
        command,
        "control_service" | "set_service_start_type" | "set_service_start_type_registry"
    )
}

/// The `services.failed.<operation>` text that names which operation on a
/// service failed, before the cause in Windows's or the host's words.
pub(super) fn service_failure(
    command: &str,
    action: Option<ServiceAction>,
) -> Option<&'static str> {
    match command {
        "control_service" => Some(match action? {
            ServiceAction::Start => "services.failed.start",
            ServiceAction::Stop => "services.failed.stop",
            ServiceAction::Restart => "services.failed.restart",
        }),
        "set_service_start_type" | "set_service_start_type_registry" => {
            Some("services.failed.startType")
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::{
        changes_service, connection_failure, connection_notice, names_what_failed, own_error_texts,
        process_failure, resolve_action_cause_key, service_failure, shared_permission_cause,
    };
    use crate::app_command::{HostActionError, RequestMeta, UiCommand};
    use argus_core::actions::ActionError;
    use argus_core::i18n::{Locale, format_in, text_in};
    use argus_core::services::ServiceAction;

    const KINDS: [&str; 9] = [
        "accessDenied",
        "accessDeniedPrivileged",
        "notFound",
        "refused",
        "serviceOutdated",
        "critical",
        "criticalityUnknown",
        "stillSuspended",
        "windowRejected",
    ];

    fn exists(locale: Locale, key: &str) -> bool {
        text_in(locale, key) != key
    }

    #[test]
    fn priority_and_efficiency_failures_do_not_speak_of_ending() {
        crate::catalog::register();
        for command in ["set_priority", "set_efficiency_mode"] {
            let group = own_error_texts(command).expect("own texts");
            for kind in ["accessDenied", "refused", "serviceOutdated"] {
                for locale in Locale::ALL {
                    let key = resolve_action_cause_key(group, kind, |k| exists(locale, k))
                        .unwrap_or_else(|| panic!("{group}.{kind} missing in {locale:?}"));
                    assert!(
                        !key.starts_with("actions.end."),
                        "{group}.{kind} resolved to ending key {key}"
                    );
                }
            }
        }
        assert_ne!(
            own_error_texts("set_priority"),
            own_error_texts("set_efficiency_mode")
        );
    }

    /// Ending a process or its tree, and controlling a window, have a text
    /// for every cause of Argus's own they can meet, said after what failed
    /// (`process_failure`), as other process actions say theirs.
    #[test]
    fn ending_and_windows_have_their_own_text_for_each_cause() {
        crate::catalog::register();
        let groups: [(&[&str], &str, &[&str]); 2] = [
            (
                &["kill_process", "kill_process_tree"],
                "end",
                &[
                    "accessDenied",
                    "accessDeniedPrivileged",
                    "notFound",
                    "critical",
                    "criticalityUnknown",
                    "refused",
                    "serviceOutdated",
                ],
            ),
            (
                &["control_process_window"],
                "window",
                &[
                    "accessDenied",
                    "accessDeniedPrivileged",
                    "windowRejected",
                    "notFound",
                    "refused",
                ],
            ),
        ];
        for (commands, group, kinds) in groups {
            for command in commands {
                assert_eq!(own_error_texts(command), Some(group), "{command}");
                assert!(process_failure(command).is_some(), "{command}");
            }
            for kind in kinds {
                for locale in Locale::ALL {
                    let key = resolve_action_cause_key(group, kind, |k| exists(locale, k));
                    assert!(key.is_some(), "{group}.{kind} missing in {locale:?}");
                }
            }
        }
    }

    /// A cause that follows the process's name (`process_failure`) does not
    /// name it again.
    #[test]
    fn a_cause_after_the_name_does_not_repeat_it() {
        crate::catalog::register();
        for group in ["end", "window"] {
            for locale in Locale::ALL {
                for kind in KINDS {
                    let Some(key) = resolve_action_cause_key(group, kind, |k| exists(locale, k))
                    else {
                        continue;
                    };
                    let cause = format_in(locale, &key, &[("name", &"x.exe")]);
                    assert!(
                        !cause.contains("x.exe"),
                        "{key} names the process in {locale:?}: {cause}"
                    );
                }
            }
        }
    }

    /// A cause the action's own texts give does not say again what the
    /// notice's first part already says (`actions.<group>.failed`).
    #[test]
    fn a_cause_does_not_repeat_what_failed() {
        crate::catalog::register();
        // Dumps and debugging show their causes alone, never after `failed`.
        let heads: [(&str, &[&str]); 8] = [
            ("end", &["actions.end.failed", "actions.endTree.failed"]),
            ("window", &["actions.window.failed"]),
            ("ioPriority", &["actions.ioPriority.failed"]),
            ("memoryPriority", &["actions.memoryPriority.failed"]),
            ("cpuSets", &["actions.cpuSets.failed"]),
            ("priority", &["actions.priority.failed"]),
            (
                "efficiency",
                &[
                    "actions.efficiency.on.failed",
                    "actions.efficiency.off.failed",
                ],
            ),
            (
                "suspend",
                &["actions.suspend.on.failed", "actions.suspend.off.failed"],
            ),
        ];
        for locale in Locale::ALL {
            for (group, failed) in heads {
                for failed in failed {
                    // What failed, without the cause.
                    let head = format_in(locale, failed, &[("name", &"x.exe"), ("error", &"")]);
                    let head = head.trim().trim_end_matches(['.', '。', ':', '：']);
                    for kind in KINDS {
                        let Some(key) =
                            resolve_action_cause_key(group, kind, |k| exists(locale, k))
                        else {
                            continue;
                        };
                        let cause = format_in(locale, &key, &[("name", &"x.exe")]);
                        assert!(
                            !cause.contains(head),
                            "{key} repeats {failed} in {locale:?}: {cause}"
                        );
                    }
                }
            }
        }
    }

    /// A process action that fails for a reason in Windows's words names
    /// the process and the action first, unless its notice already does.
    #[test]
    fn a_failed_process_action_names_the_process_and_the_cause() {
        crate::catalog::register();
        let keys = [
            "kill_process",
            "kill_process_tree",
            "control_process_window",
        ]
        .map(|command| process_failure(command).expect("a process action"));
        for (i, key) in keys.iter().enumerate() {
            assert!(!keys[..i].contains(key), "{key} twice");
            for locale in Locale::ALL {
                assert!(exists(locale, key), "{key} missing in {locale:?}");
                let text = format_in(locale, key, &[("name", &"x.exe"), ("error", &"0x80070005")]);
                assert!(text.contains("x.exe"), "{key} in {locale:?}");
                assert!(text.contains("0x80070005"), "{key} in {locale:?}");
            }
        }
        // Their notices name the action themselves (`actions.<group>.failed`,
        // `single_error`).
        for command in [
            "set_priority",
            "set_efficiency_mode",
            "set_suspended",
            "set_io_priority",
            "set_memory_priority",
            "set_cpu_sets",
            "create_dump",
            "debug_process",
            "control_service",
        ] {
            assert_eq!(process_failure(command), None, "{command}");
        }
    }

    /// What failed is said before any cause, Argus's own included, but for
    /// Explorer's own sentence, which says it.
    #[test]
    fn what_failed_is_named_before_every_cause_but_explorers() {
        for error in [
            HostActionError::Action(ActionError::Os { code: 0x80070005 }),
            HostActionError::Action(ActionError::AccessDenied),
            HostActionError::Action(ActionError::WindowRejected),
            HostActionError::Action(ActionError::Failed),
            HostActionError::ServiceOutdated,
            HostActionError::Routing("x".into()),
        ] {
            assert!(names_what_failed(&error), "{error:?}");
        }
        assert!(!names_what_failed(&HostActionError::Action(
            ActionError::DesktopShell
        )));
    }

    /// Closing a connection names its two ends before the cause, in every
    /// language, with texts of its own for the causes of Argus's own.
    #[test]
    fn a_failed_close_names_the_connection() {
        crate::catalog::register();
        let key = connection_failure("close_connection").expect("a connection");
        assert_eq!(connection_failure("kill_process"), None);
        assert_eq!(process_failure("close_connection"), None);
        for locale in Locale::ALL {
            let text = format_in(
                locale,
                key,
                &[
                    ("local", &"192.0.2.1:50000"),
                    ("remote", &"198.51.100.2:443"),
                    ("error", &"0x80070005"),
                ],
            );
            for part in ["192.0.2.1:50000", "198.51.100.2:443", "0x80070005"] {
                assert!(text.contains(part), "{key} in {locale:?}: {text}");
            }
            for kind in ["accessDenied", "accessDeniedPrivileged", "serviceOutdated"] {
                let specific = format!("connections.close.error.{kind}");
                let has = exists(locale, &specific)
                    || shared_permission_cause(kind).is_some_and(|k| exists(locale, k));
                assert!(has, "{specific} missing in {locale:?}");
            }
        }
    }

    /// The notice for a failed close carries the two ends the request was
    /// made for, from the menu's command and from the confirmation's
    /// arguments alike, an IPv6 address in brackets, and then the cause.
    #[test]
    fn a_failed_close_notice_carries_both_ends_and_the_cause() {
        crate::catalog::register();
        let cases = [
            (
                ("192.0.2.10", 50000, "198.51.100.20", 443),
                ["192.0.2.10:50000", "198.51.100.20:443"],
            ),
            (
                ("2001:db8::10", 50001, "2001:db8::20", 8443),
                ["[2001:db8::10]:50001", "[2001:db8::20]:8443"],
            ),
        ];
        for ((local, local_port, remote, remote_port), ends) in cases {
            let (_, meta) = UiCommand::CloseConnection {
                local_address: local.into(),
                local_port,
                remote_address: remote.into(),
                remote_port,
            }
            .into_request();
            let confirmed = RequestMeta::from_json(&serde_json::json!({
                "localAddress": local,
                "localPort": local_port,
                "remoteAddress": remote,
                "remotePort": remote_port,
            }));
            assert_eq!(confirmed.connection, meta.connection);
            let notice =
                connection_notice("close_connection", &meta, " 0x80070005 ").expect("a connection");
            for part in [ends[0], ends[1], "0x80070005"] {
                assert!(notice.contains(part), "{part} not in {notice}");
            }
            assert!(!notice.contains("{"), "{notice}");
            let local_at = notice.find(ends[0]).expect("local end");
            let remote_at = notice.find(ends[1]).expect("remote end");
            assert!(local_at < remote_at, "{notice}");
        }
        assert_eq!(
            connection_notice("kill_process", &RequestMeta::default(), "x"),
            None
        );
    }

    #[test]
    fn a_service_failure_names_the_operation() {
        crate::catalog::register();
        let keys = [
            service_failure("control_service", Some(ServiceAction::Start)),
            service_failure("control_service", Some(ServiceAction::Stop)),
            service_failure("control_service", Some(ServiceAction::Restart)),
            service_failure("set_service_start_type", None),
        ]
        .map(|key| key.expect("a service operation"));
        for (i, key) in keys.iter().enumerate() {
            assert!(!keys[..i].contains(key), "{key} twice");
            for locale in Locale::ALL {
                assert!(exists(locale, key), "{key} missing in {locale:?}");
                let text = format_in(
                    locale,
                    key,
                    &[("name", &"Contoso Update"), ("error", &"0x80070002")],
                );
                assert!(text.contains("Contoso Update"), "{key} in {locale:?}");
                assert!(text.contains("0x80070002"), "{key} in {locale:?}");
            }
        }
        assert_eq!(
            service_failure("set_service_start_type_registry", None),
            service_failure("set_service_start_type", None)
        );
        // Without the action the general cause stands alone.
        assert_eq!(service_failure("control_service", None), None);
        assert_eq!(service_failure("set_io_priority", None), None);
        assert!(changes_service("control_service"));
        assert!(!changes_service("delete_service"));
    }

    /// A service's operation is named before a cause of Argus's own too
    /// (`services.cause.<kind>`), and a denial with administrator rights has
    /// a text for every process action that can meet it.
    #[test]
    fn causes_of_argus_own_have_texts_wherever_the_notice_names_the_action() {
        crate::catalog::register();
        for locale in Locale::ALL {
            for kind in [
                "accessDenied",
                "notFound",
                "refused",
                "serviceOutdated",
                "accessDeniedPrivileged",
            ] {
                let specific = format!("services.cause.{kind}");
                let has = exists(locale, &specific)
                    || shared_permission_cause(kind).is_some_and(|k| exists(locale, k));
                assert!(has, "{specific} missing in {locale:?}");
            }
            for group in [
                "end",
                "priority",
                "ioPriority",
                "memoryPriority",
                "cpuSets",
                "efficiency",
                "suspend",
            ] {
                assert!(
                    resolve_action_cause_key(group, "accessDeniedPrivileged", |k| exists(
                        locale, k
                    ))
                    .is_some(),
                    "{group}.accessDeniedPrivileged missing in {locale:?}"
                );
            }
            for key in [
                "connections.close.error.accessDeniedPrivileged",
                "actions.error.notFoundNamed",
                "app.unexplained",
                "app.failed",
            ] {
                assert!(exists(locale, key), "{key} missing in {locale:?}");
            }
        }
    }

    /// What failed and why read as one notice in each language: the cause
    /// follows with the language's own punctuation, never a second mark
    /// after the first part's.
    #[test]
    fn a_failure_and_its_cause_read_as_one_notice() {
        crate::catalog::register();
        let mut keys = vec![
            "actions.end.failed".to_owned(),
            "actions.endTree.failed".to_owned(),
            "actions.window.failed".to_owned(),
            "connections.close.failed".to_owned(),
        ];
        for scope in ["actions", "actions.selection"] {
            for group in ["priority", "ioPriority", "memoryPriority", "cpuSets"] {
                keys.push(format!("{scope}.{group}.failed"));
            }
            for group in ["efficiency", "suspend"] {
                for state in ["on", "off"] {
                    keys.push(format!("{scope}.{group}.{state}.failed"));
                }
            }
        }
        const MARKS: [char; 8] = ['.', '。', ':', '：', '!', '！', '?', '？'];
        for locale in Locale::ALL {
            for key in &keys {
                assert!(exists(locale, key), "{key} missing in {locale:?}");
                let text = format_in(
                    locale,
                    key,
                    &[("name", &"x.exe"), ("error", &"Contoso error.")],
                );
                assert!(text.contains("Contoso error."), "{key} in {locale:?}");
                let marks = text
                    .chars()
                    .filter(|c| !c.is_whitespace())
                    .collect::<Vec<_>>();
                assert!(
                    !marks
                        .windows(2)
                        .any(|pair| MARKS.contains(&pair[0]) && MARKS.contains(&pair[1])),
                    "{key} in {locale:?}: {text}"
                );
            }
        }
    }
}
