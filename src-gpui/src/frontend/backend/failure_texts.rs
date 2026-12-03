//! Which locale texts a failed action's notice is made of, apart from the
//! state the notice reads names from.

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
    use super::{changes_service, own_error_texts, service_failure};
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
}
