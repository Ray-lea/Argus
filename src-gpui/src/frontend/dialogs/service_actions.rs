//! Service actions that need a dialog: writing the start type of a packaged
//! service to the registry once the Service Control Manager refused it.
use super::*;

impl Desktop {
    /// Asks before writing the refused `set_service_start_type` request's
    /// start type to the service's registry key.
    pub(super) fn offer_registry_start_type(
        &mut self,
        name: String,
        start_type: argus_core::services::StartType,
        display: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let display_label = display
            .as_deref()
            .filter(|d| !d.is_empty())
            .unwrap_or(&name)
            .to_owned();
        let display_meta = Some(display_label.clone());
        let start_key = match start_type {
            argus_core::services::StartType::Auto => "auto",
            argus_core::services::StartType::AutoDelayed => "autoDelayed",
            argus_core::services::StartType::Manual => "manual",
            argus_core::services::StartType::Disabled => "disabled",
        };
        let chosen = label(&format!("services.startType.{start_key}"));
        self.ask(
            label("services.packaged.title"),
            argus_core::i18n::format(
                "services.packaged.body",
                &[
                    ("name", &display_label as &dyn std::fmt::Display),
                    ("type", &chosen as &dyn std::fmt::Display),
                ],
            ),
            label("services.packaged.confirm"),
            false,
            move |this, window, cx| {
                this.request(
                    crate::app_command::AppCommand::SetServiceStartTypeRegistry {
                        name: name.clone(),
                        start_type,
                    },
                    None,
                    crate::app_command::RequestMeta {
                        display: display_meta.clone(),
                        ..Default::default()
                    },
                    window,
                    cx,
                );
            },
            window,
            cx,
        );
    }
}
