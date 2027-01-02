//! AI access: the switch, the pipe's state with the last question answered,
//! and what an AI client is set up with. The host tells the state
//! (`AccessStatus`); the page asks again on every poll while it shows.
//! Whoever turned it on before the answers came to hold more is asked once
//! after every start whether to go on (`announce_ai_scope`).
use super::super::section_rail::SectionCard;
use super::*;
use crate::frontend::widgets::ButtonExt;

impl Desktop {
    /// Asks the user to agree to what AI clients are told now, where they
    /// agreed to an earlier scope: once after a start, when nothing else is
    /// open. Until they do, clients are answered nothing.
    pub(in crate::frontend) fn announce_ai_scope(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.overlay.ai_scope_asked
            || !self.held.settings.ai_access_unconfirmed()
            || !self.past_start()
            || self.overlay.modal.is_some()
            || !self.overlay.queued.is_empty()
        {
            return false;
        }
        self.ask_ai_scope(window, cx);
        true
    }

    /// Cancelling leaves it to the settings page and the next start.
    fn ask_ai_scope(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.overlay.ai_scope_asked = true;
        let answer = |enabled| -> widgets::Handler {
            Rc::new(move |this, window, cx| {
                this.request(
                    crate::app_command::AppCommand::SetAiAccess { enabled },
                    Some(Answer::Settings),
                    crate::app_command::RequestMeta::default(),
                    window,
                    cx,
                );
            })
        };
        let agree = answer(true);
        self.ask_with_alt(
            label("settings.ai.confirm.title"),
            label("settings.ai.confirm.body"),
            label("settings.ai.confirm.continue"),
            false,
            move |this, window, cx| agree(this, window, cx),
            Some(dialogs::Alt {
                label: label("settings.ai.confirm.turnOff"),
                icon: None,
                then: answer(false),
            }),
            window,
            cx,
        );
    }

    pub(super) fn ai_cards(
        &mut self,
        cards: &mut Vec<SectionCard>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let p = self.nav.palette;
        let on = self.held.settings.ai_access;
        let guide = self.anchored(
            "ai-guide",
            self.btn(
                "ai-guide",
                label("settings.ai.guide"),
                Some("ExternalIcon"),
                Tone::Plain,
            )
            .on_click(cx.listener(|this, _, window, cx| {
                this.request(
                    crate::app_command::AppCommand::OpenProjectPage {
                        page: "aiAccess".into(),
                    },
                    None,
                    crate::app_command::RequestMeta::default(),
                    window,
                    cx,
                );
            })),
        );
        let switch = self.setting_toggle(
            "aiAccess",
            "settings.ai.title",
            on,
            |enabled| crate::app_command::AppCommand::SetAiAccess { enabled },
            window,
            cx,
        );
        cards.push(SectionCard::new(
            self.setting(
                "aiAccess",
                self.glyph("BotIcon"),
                label("settings.ai.title"),
                Some(
                    div()
                        .flex()
                        .flex_col()
                        .child(label("settings.ai.desc"))
                        .child(div().text_color(p.faint).child(label("settings.ai.scope")))
                        .into_any_element(),
                ),
                None,
                vec![guide, switch],
            ),
            [
                label("settings.ai.title"),
                label("settings.ai.desc"),
                label("settings.ai.scope"),
                "MCP".to_owned(),
            ],
        ));
        // How it stands and how a client is set up matter only while it is on.
        cards.push(self.ai_status_card(on, cx).folded("aiAccessStatus", on));
        cards.push(self.ai_prompt_card(cx).folded("aiAccessPrompt", on));
        cards.push(self.ai_client_card(cx).folded("aiAccessClient", on));
    }

    /// A button that copies `text`, named `what` in the toast; inert until
    /// the host has told what to copy.
    fn ai_copy(
        &self,
        id: &'static str,
        key: &str,
        what: &'static str,
        text: String,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.anchored(
            id,
            self.btn(id, label(key), Some("CopyIcon"), Tone::Plain)
                .inert(text.is_empty())
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.copy_text(text.clone(), label(what), cx);
                    cx.notify();
                })),
        )
    }

    /// Text shown in a framed box below a card's title, as it will be copied.
    fn ai_copied_text(&self, text: String, mono: bool) -> AnyElement {
        let p = self.nav.palette;
        let body = div()
            .px(px(10.))
            .py(px(8.))
            .border_1()
            .border_color(p.stroke)
            .rounded(px(6.))
            .bg(p.layer_strong)
            .text_size(theme::font(12.))
            .text_color(p.ink);
        let body = if mono {
            body.font_family(theme::mono_font())
        } else {
            body
        };
        body.child(if text.is_empty() {
            label("format.missing")
        } else {
            text
        })
        .into_any_element()
    }

    /// One instruction for an AI client that can change its own setup:
    /// pasted into it, the client adds Argus to its MCP configuration.
    fn ai_prompt_card(&self, cx: &mut Context<Self>) -> SectionCard {
        let prompt = self
            .held
            .ai_access
            .get()
            .filter(|s| !s.program.is_empty())
            .map(|s| {
                tr!(
                    "settings.ai.prompt.text",
                    program = s.program.clone(),
                    args = s.args.join(" ")
                )
            })
            .unwrap_or_default();
        let copy = self.ai_copy(
            "ai-copy-prompt",
            "settings.ai.prompt.copy",
            "settings.ai.prompt.what",
            prompt.clone(),
            cx,
        );
        SectionCard::new(
            self.setting_card(
                "aiAccessPrompt",
                self.glyph("ChatIcon"),
                label("settings.ai.prompt.title"),
                Some(label("settings.ai.prompt.desc").into_any_element()),
                None,
                vec![copy],
                Some(self.ai_copied_text(prompt, false)),
            ),
            [
                label("settings.ai.prompt.title"),
                label("settings.ai.prompt.desc"),
                "MCP".to_owned(),
            ],
        )
    }

    fn ai_status_card(&self, on: bool, cx: &mut Context<Self>) -> SectionCard {
        let unconfirmed = self.held.settings.ai_access_unconfirmed();
        let status = self.held.ai_access.get();
        let failure = status.and_then(|s| s.failure).filter(|_| on);
        let listening = status.is_some_and(|s| s.listening);
        let (state, tone) = if !self.held.ai_access.came() {
            ("settings.ai.state.checking", "busy")
        } else if !on {
            ("settings.ai.state.off", "off")
        } else if unconfirmed {
            ("settings.ai.state.unconfirmed", "warn")
        } else if listening {
            ("settings.ai.state.on", "ok")
        } else if failure.is_some() {
            ("settings.ai.state.failed", "warn")
        } else {
            ("settings.ai.state.checking", "busy")
        };
        // The last question is told while the switch is off too: it says
        // whether anything asked since Argus started.
        let said = match status.and_then(|s| s.last.as_ref()) {
            _ if unconfirmed => label("settings.ai.status.unconfirmed"),
            Some(last) => tr!(
                "settings.ai.status.last",
                client = last
                    .client
                    .clone()
                    .unwrap_or_else(|| label("settings.ai.status.unknownClient")),
                time = short_time(last.at)
            ),
            None if on => label("settings.ai.status.waiting"),
            None => label("settings.ai.status.off"),
        };
        let mut controls = Vec::new();
        if unconfirmed {
            controls.push(
                self.anchored(
                    "ai-confirm",
                    self.btn(
                        "ai-confirm",
                        label("settings.ai.confirm.open"),
                        None,
                        Tone::Accent,
                    )
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.ask_ai_scope(window, cx);
                        cx.notify();
                    })),
                ),
            );
        }
        controls.push(self.state_pill(label(state), tone));
        SectionCard::new(
            self.setting(
                "aiAccessStatus",
                self.glyph("PulseIcon"),
                label("settings.ai.status.title"),
                Some(said.clone().into_any_element()),
                failure.map(|code| {
                    tr!("settings.ai.status.failed", code = code.to_string()).into_any_element()
                }),
                controls,
            ),
            [label("settings.ai.status.title"), said, label(state)],
        )
    }

    fn ai_client_card(&self, cx: &mut Context<Self>) -> SectionCard {
        let status = self.held.ai_access.get().filter(|s| !s.program.is_empty());
        let command = status.map(|s| s.command_line()).unwrap_or_default();
        let config = status
            .map(|s| {
                if self.ai_toml {
                    s.client_config_toml()
                } else {
                    s.client_config()
                }
            })
            .unwrap_or_default();
        let controls = vec![
            self.select(
                "ai-copy-format",
                label("settings.ai.client.config"),
                vec![
                    label("settings.ai.client.formatJson"),
                    label("settings.ai.client.formatToml"),
                ],
                Some(usize::from(self.ai_toml)),
                status.is_none(),
                |this, index, _, cx| {
                    this.ai_toml = index == 1;
                    cx.notify();
                },
                cx,
            ),
            self.ai_copy(
                "ai-copy-config",
                "settings.ai.client.copyConfig",
                "settings.ai.client.config",
                config,
                cx,
            ),
            self.ai_copy(
                "ai-copy-command",
                "settings.ai.client.copyCommand",
                "settings.ai.client.command",
                command.clone(),
                cx,
            ),
        ];
        let body = self.ai_copied_text(command, true);
        SectionCard::new(
            self.setting_card(
                "aiAccessClient",
                self.glyph("RunTaskIcon"),
                label("settings.ai.client.title"),
                Some(label("settings.ai.client.desc").into_any_element()),
                None,
                controls,
                Some(body),
            ),
            [
                label("settings.ai.client.title"),
                label("settings.ai.client.desc"),
                "MCP".to_owned(),
            ],
        )
    }
}
