//! Which locale texts a failed action's notice is made of, apart from the
//! state the notice reads names from.

use crate::app_command::HostActionError;
use argus_core::actions::ActionError;
use argus_core::services::ServiceAction;

/// The group of a process action with its own `actions.<group>.error.<kind>`
/// texts. The general `actions.error` texts are about ending a process; these
/// actions say what they could not do wherever the cause reads differently.
pub(super) fn own_error_texts(command: &str) -> Option<&'static str> {
    match command {
        "set_priority" => Some("priority"),
        "set_efficiency_mode" => Some("efficiency"),
        "set_suspended" => Some("suspend"),
        "set_io_priority" => Some("ioPriority"),
        "set_memory_priority" => Some("memoryPriority"),
        "create_dump" => Some("dump"),
        "debug_process" => Some("debug"),
        "control_process_window" => Some("window"),
        _ => None,
    }
}

/// The text that names which process action failed, before a cause in
/// Windows's or the host's words, for the actions whose notice is the
/// failure alone. Batches that name the action themselves
/// (`actions.<group>.failed`) and dumps and debugging (`single_error`) are
/// not here, so that no notice says it twice.
pub(super) fn process_failure(command: &str) -> Option<&'static str> {
    match command {
        "kill_process" => Some("actions.error.generic"),
        "kill_process_tree" => Some("actions.endTree.failed"),
        "control_process_window" => Some("actions.window.failed"),
        _ => None,
    }
}

/// Whether the cause of `error` is in Windows's or the host's words, which
/// do not say what failed. Ending the desktop's Explorer has its own
/// sentence that does.
pub(super) fn names_no_action(error: &HostActionError) -> bool {
    error.cause().is_some() && !matches!(error, HostActionError::Action(ActionError::DesktopShell))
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
        changes_service, names_no_action, own_error_texts, process_failure, service_failure,
    };
    use crate::app_command::HostActionError;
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
                let own = format!("actions.{group}.error.{kind}");
                for locale in Locale::ALL {
                    assert!(exists(locale, &own), "{own} missing in {locale:?}");
                    assert_ne!(
                        format_in(locale, &own, &[("name", &"x.exe")]),
                        format_in(
                            locale,
                            &format!("actions.error.{kind}"),
                            &[("name", &"x.exe")]
                        ),
                        "{own} in {locale:?}"
                    );
                }
            }
        }
        assert_ne!(
            own_error_texts("set_priority"),
            own_error_texts("set_efficiency_mode")
        );
        assert_eq!(own_error_texts("kill_process"), None);
    }

    /// A cause the action's own texts give does not say again what the
    /// notice's first part already says (`actions.<group>.failed`).
    #[test]
    fn a_cause_does_not_repeat_what_failed() {
        crate::catalog::register();
        // Dumps and debugging show their causes alone, never after `failed`.
        let heads: [(&str, &[&str]); 5] = [
            ("ioPriority", &["actions.ioPriority.failed"]),
            ("memoryPriority", &["actions.memoryPriority.failed"]),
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
                        let key = format!("actions.{group}.error.{kind}");
                        if !exists(locale, &key) {
                            continue;
                        }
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
            "create_dump",
            "debug_process",
            "control_service",
        ] {
            assert_eq!(process_failure(command), None, "{command}");
        }
    }

    #[test]
    fn only_a_cause_in_other_words_gets_the_action_named() {
        assert!(names_no_action(&HostActionError::Action(ActionError::Os {
            code: 0x80070005
        })));
        assert!(names_no_action(&HostActionError::Routing("x".into())));
        // Argus's own sentences say what failed.
        assert!(!names_no_action(&HostActionError::Action(
            ActionError::DesktopShell
        )));
        assert!(!names_no_action(&HostActionError::Action(
            ActionError::AccessDenied
        )));
        assert!(!names_no_action(&HostActionError::ServiceOutdated));
        assert!(!names_no_action(&HostActionError::Message("x".into())));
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
                let cause = format!("services.cause.{kind}");
                assert!(exists(locale, &cause), "{cause} missing in {locale:?}");
            }
            for key in [
                "actions.error.accessDeniedPrivileged",
                "actions.priority.error.accessDeniedPrivileged",
                "actions.ioPriority.error.accessDeniedPrivileged",
                "actions.memoryPriority.error.accessDeniedPrivileged",
                "actions.efficiency.error.accessDeniedPrivileged",
                "actions.suspend.error.accessDeniedPrivileged",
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
        let mut keys = vec![];
        for scope in ["actions", "actions.selection"] {
            for group in ["priority", "ioPriority", "memoryPriority"] {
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
