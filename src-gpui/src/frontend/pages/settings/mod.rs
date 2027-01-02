//! Settings: cards grouped into sections, with a list of the sections on the
//! left that follows the scroll (`section_rail`).
//!
//! This module lays out the page and lists each section's cards; a card that
//! needs more than a switch or a choice (its controls, state and commands) is
//! in a submodule named for its section. `cards` holds the card frames and
//! controls the sections share (other pages build their cards with them
//! too), and `results` what the host's answers to settings commands change.
use super::section_rail::{Located, RailEntry, RailSection, SectionCard};
use super::*;
use crate::frontend::widgets::Tone;
use crate::updater::UpdatePhase;

mod ai;
mod animation;
mod cards;
mod data;
mod fonts;
mod hotkey;
mod language;
mod name_marks;
mod plugins;
mod privilege;
mod results;
mod rules;
mod shortcuts;
mod startup;
mod transfer;
mod update;
pub(in crate::frontend) use fonts::{FontTarget, monitor_family};

pub(in crate::frontend) use animation::AdapterListing;
pub(in crate::frontend) use cards::BODY_INDENT;
pub(in crate::frontend) use plugins::PluginPanel;

pub(super) const SECTIONS: [&str; 10] = [
    "language",
    "startup",
    "hotkey",
    "privilege",
    "motion",
    "data",
    "ai",
    "rules",
    "update",
    "transfer",
];
fn section_icon(section: &str) -> &'static str {
    match section {
        "language" => "GlobeIcon",
        "startup" => "PowerIcon",
        "hotkey" => "KeyboardIcon",
        "privilege" => "ShieldIcon",
        "motion" => "SparkleIcon",
        "data" => "HistoryIcon",
        "ai" => "BotIcon",
        "rules" => "RulesIcon",
        "update" => "UpdateIcon",
        "transfer" => "ArchiveIcon",
        _ => "InfoIcon",
    }
}

/// A short local time for "last checked" (month-day hour:minute).
pub(super) fn short_time(ms: i64) -> String {
    let Some(value) = time::OffsetDateTime::from_unix_timestamp(ms.div_euclid(1000))
        .ok()
        .and_then(crate::regional::local_time)
    else {
        return label("format.missing");
    };
    format!(
        "{:02}-{:02} {:02}:{:02}",
        u8::from(value.month()),
        value.day(),
        value.hour(),
        value.minute()
    )
}

impl Desktop {
    /// Settings polls once on arrival; only the state of AI access follows.
    pub(in crate::frontend) fn poll_settings(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.nav.settings_epoch != Some(self.nav.page_epoch) {
            use crate::app_command::{AppCommand, RequestMeta};
            self.nav.settings_epoch = Some(self.nav.page_epoch);
            self.request(
                AppCommand::HistoryUsage,
                Some(Answer::HistoryUsage),
                RequestMeta::default(),
                window,
                cx,
            );
            self.request(
                AppCommand::TaskManagerStatus,
                Some(Answer::Taskmgr),
                RequestMeta::default(),
                window,
                cx,
            );
            self.request(
                AppCommand::PrivilegedServiceStatus,
                Some(Answer::Privilege),
                RequestMeta::default(),
                window,
                cx,
            );
            self.request(
                AppCommand::AdministratorStatus,
                Some(Answer::Administrator),
                RequestMeta::default(),
                window,
                cx,
            );
            self.request(
                AppCommand::UpdateStatus,
                Some(Answer::Updates),
                RequestMeta::default(),
                window,
                cx,
            );
            self.read_graphics_adapters(cx);
            self.read_plugins(window, cx);
        }
        self.request(
            crate::app_command::AppCommand::AiAccessStatus,
            Some(Answer::AiAccess),
            crate::app_command::RequestMeta::default(),
            window,
            cx,
        );
    }

    /// Opens Settings at a card, scrolled into view, pointing it out.
    pub(in crate::frontend) fn locate_setting(
        &mut self,
        section: &str,
        item: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Leading to another page leads away from the file lock dialog too.
        if self
            .overlay
            .modal
            .as_ref()
            .is_some_and(|m| m.kind == dialogs::ModalKind::FileLock)
        {
            self.close_overlay(window, cx);
        }
        // The tray's settings are on the Components page, in its first section.
        if section == "components" {
            self.open_components("tray", window, cx);
        } else {
            self.set_settings_section(section, window, cx);
        }
        self.nav.located = Some(Located::new(item));
    }

    pub(in crate::frontend) fn tick_settings(&mut self) -> bool {
        let mut changed = false;
        if self
            .nav
            .located
            .as_ref()
            .is_some_and(|located| located.at.elapsed() > Duration::from_millis(2000))
        {
            self.nav.located = None;
            changed = true;
        }
        changed
    }

    pub(in crate::frontend) fn settings_view(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.nav.located.is_some() {
            window.request_animation_frame();
        }
        let pending_update = self.held.updates.get().is_some_and(|status| {
            matches!(status.state, UpdatePhase::Ready | UpdatePhase::Available)
                && status.version.is_some()
        });
        let sections = SECTIONS
            .into_iter()
            .map(|section| RailSection {
                headed: true,
                entry: RailEntry {
                    key: section,
                    name: label(&format!("settings.sections.{section}")),
                    icon: section_icon(section),
                    dot: (section == "update").then_some(pending_update),
                },
                cards: self.settings_section_cards(section, window, cx),
                overlays: Vec::new(),
            })
            .collect();
        self.section_page(
            "settings",
            |this| &mut this.nav.settings_rail,
            sections,
            window,
            cx,
        )
    }

    fn settings_section_cards(
        &mut self,
        section: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<SectionCard> {
        let mut cards: Vec<SectionCard> = vec![];
        match section {
            "language" => {
                let lang_title = label("settings.language.title");
                cards.push(SectionCard::new(
                    self.setting(
                        "language",
                        self.glyph("GlobeIcon"),
                        lang_title.clone(),
                        None,
                        None,
                        vec![self.language_select("settings-language", cx)],
                    ),
                    [lang_title],
                ));
                cards.push(self.plugins_setting(cx));
                let themes = ["system", "light", "dark"]
                    .map(|value| (value, label(&format!("settings.theme.{value}"))));
                let theme = String::from(self.held.settings.theme);
                let theme_title = label("settings.theme.title");
                let mut theme_terms = vec![theme_title.clone()];
                theme_terms.extend(themes.iter().map(|(_, text)| text.clone()));
                cards.push(SectionCard::new(
                    self.setting(
                        "theme",
                        self.glyph("ThemeIcon"),
                        theme_title,
                        None,
                        None,
                        vec![self.setting_choices(
                            "theme",
                            &theme,
                            &themes,
                            Some(|theme| crate::app_command::UiCommand::SetTheme {
                                theme: serde_json::from_value(json!(theme)).unwrap_or_default(),
                            }),
                            cx,
                        )],
                    ),
                    theme_terms,
                ));
                let positions = [("side", "NavSideIcon"), ("top", "NavTopIcon")];
                cards.push(self.setting_text(
                    "navigation",
                    if self.nav.nav_top {
                        "NavTopIcon"
                    } else {
                        "NavSideIcon"
                    },
                    "settings.navigation.title",
                    "settings.navigation.desc",
                    vec![self.segments(
                        "setting-navPosition",
                        positions
                            .into_iter()
                            .map(|(value, glyph)| {
                                (
                                    label(&format!("settings.navigation.{value}")),
                                    Some(glyph),
                                    FrontendAction::Preference("navPosition".into(), json!(value)),
                                    (value == "top") == self.nav.nav_top,
                                )
                            })
                            .collect(),
                        cx,
                    )],
                ));
                cards.push(self.appearance_setting(
                    &appearance::SCALE,
                    "ui-scale",
                    "InterfaceScaleIcon",
                    "settings.appearance.scaleTitle",
                    "settings.appearance.scaleDesc",
                    "%",
                    window,
                    cx,
                ));
                cards.push(self.appearance_setting(
                    &appearance::FONT_SIZE,
                    "font-size",
                    "FontSizeIcon",
                    "settings.appearance.fontTitle",
                    "settings.appearance.fontDesc",
                    "px",
                    window,
                    cx,
                ));
                #[cfg(target_os = "windows")]
                if crate::frontend::text_aa::visible(self.options.test) {
                    cards.push(self.setting_text(
                        "text-aa",
                        "FontSizeIcon",
                        "settings.appearance.aaTitle",
                        "settings.appearance.aaDesc",
                        vec![self.text_aa_select(cx)],
                    ));
                }
                cards.push(self.font_setting(FontRole::Interface, cx));
                cards.push(self.font_setting(FontRole::Mono, cx));
                cards.push(self.setting_text(
                    "vitalsMode",
                    "GaugeIcon",
                    "settings.vitals.title",
                    "settings.vitals.desc",
                    vec![self.vitals_mode_setting(cx)],
                ));
                cards.push(self.setting_text(
                    "processVisibility",
                    "EyeOffIcon",
                    "settings.visibility.title",
                    "settings.visibility.desc",
                    vec![self.visibility_editor_button(cx)],
                ));
                for (key, title, desc) in [
                    (
                        "hideProcessExe",
                        "settings.visibility.hideExe",
                        "settings.visibility.hideExeDesc",
                    ),
                    (
                        "expandTreeOnStart",
                        "settings.visibility.expandTree",
                        "settings.visibility.expandTreeDesc",
                    ),
                ] {
                    let toggle = self.toggle(
                        key,
                        label(title),
                        self.prefs.get(key, false),
                        false,
                        move |this, on, window, cx| {
                            this.preference(key, json!(on), window, cx);
                        },
                        window,
                        cx,
                    );
                    cards.push(self.setting_text(key, "ListIcon", title, desc, vec![toggle]));
                }
                cards.push(self.setting_text(
                    "groupByUser",
                    "UsersIcon",
                    "settings.userGroups.title",
                    "settings.userGroups.desc",
                    vec![self.user_grouping_setting(cx)],
                ));
                cards.push(self.setting_text(
                    "groupByType",
                    "LayersIcon",
                    "settings.typeGroups.title",
                    "settings.typeGroups.desc",
                    vec![self.type_grouping_setting(cx)],
                ));
                let device_apps = self.toggle(
                    "deviceAppsOnHover",
                    label("settings.deviceApps.title"),
                    self.prefs.get("deviceAppsOnHover", false),
                    false,
                    |this, on, window, cx| {
                        this.preference("deviceAppsOnHover", json!(on), window, cx);
                    },
                    window,
                    cx,
                );
                cards.push(self.setting_text(
                    "deviceAppsOnHover",
                    "ListIcon",
                    "settings.deviceApps.title",
                    "settings.deviceApps.desc",
                    vec![device_apps],
                ));
                let hold = self.toggle(
                    "holdOrder",
                    label("settings.holdOrder.title"),
                    self.hover_holds_order(),
                    false,
                    |this, on, window, cx| {
                        this.preference(tables::HOLD_ORDER, json!(on), window, cx);
                    },
                    window,
                    cx,
                );
                cards.push(self.setting_text(
                    "holdOrder",
                    "OrderIcon",
                    "settings.holdOrder.title",
                    "settings.holdOrder.desc",
                    vec![hold],
                ));
                let confirm_end = self.toggle(
                    "confirmEnd",
                    label("settings.confirmEnd.title"),
                    self.prefs.get(dialogs::CONFIRM_END, true),
                    false,
                    |this, on, window, cx| {
                        this.preference(dialogs::CONFIRM_END, json!(on), window, cx);
                    },
                    window,
                    cx,
                );
                let confirm_end_title = label("settings.confirmEnd.title");
                cards.push(SectionCard::new(
                    self.setting(
                        "confirmEnd",
                        self.glyph("EndIcon"),
                        confirm_end_title.clone(),
                        None,
                        None,
                        vec![confirm_end],
                    ),
                    [confirm_end_title],
                ));
                cards.push(self.leak_setting(window, cx));
                cards.push(self.name_marks_setting(window, cx));
            }
            "startup" => {
                let autostart = self.setting_toggle(
                    "autostart",
                    "settings.startup.autostart.title",
                    self.held.settings.autostart,
                    |enabled| crate::app_command::AppCommand::SetAutostart { enabled },
                    window,
                    cx,
                );
                if self.portable() {
                    let title = label("settings.startup.autostart.title");
                    let desc = label("settings.startup.autostart.desc");
                    let note = label("settings.startup.autostart.portableNote");
                    let p = self.nav.palette;
                    cards.push(SectionCard::new(
                        self.setting(
                            "autostart",
                            self.glyph("PowerIcon"),
                            title.clone(),
                            Some(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.))
                                    .child(desc.clone())
                                    .child(
                                        div()
                                            .text_size(theme::font(12.))
                                            .text_color(p.muted)
                                            .child(note.clone()),
                                    )
                                    .into_any_element(),
                            ),
                            None,
                            vec![autostart],
                        ),
                        [title, desc, note],
                    ));
                } else {
                    cards.push(self.setting_text(
                        "autostart",
                        "PowerIcon",
                        "settings.startup.autostart.title",
                        "settings.startup.autostart.desc",
                        vec![autostart],
                    ));
                }
                cards.push(self.start_page_setting(cx));
                // The tray's settings are on the Components page.
                cards.push(self.components_link(cx));
            }
            "hotkey" => {
                cards.push(self.hotkey_card(window, cx));
                let view = self
                    .btn(
                        "shortcuts",
                        label("settings.shortcuts.view"),
                        None,
                        Tone::Plain,
                    )
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.open_dialog("shortcuts", json!({}), window, cx)
                    }))
                    .into_any_element();
                let shortcuts_title = label("settings.shortcuts.title");
                cards.push(SectionCard::new(
                    self.setting(
                        "shortcuts",
                        self.glyph("KeyboardIcon"),
                        shortcuts_title.clone(),
                        None,
                        None,
                        vec![view],
                    ),
                    [
                        shortcuts_title,
                        label("settings.shortcuts.view"),
                        label("settings.shortcuts.scope"),
                    ],
                ));
            }
            "privilege" => {
                cards.push(self.administrator_card(window, cx));
                cards.push(self.service_card(cx));
                if self.kernel_sensors_supported() {
                    cards.push(self.sensors_card(window, cx));
                }
                cards.push(self.task_manager_card(cx));
                if self.portable() {
                    cards.push(self.portable_cleanup_card(cx));
                }
            }
            "motion" => {
                let window_motion = self.toggle(
                    "window-motion",
                    label("settings.motion.window.title"),
                    crate::window_motion::enabled(),
                    false,
                    |this, on, window, cx| {
                        this.preference(
                            "windowMotion",
                            json!(if on { "on" } else { "off" }),
                            window,
                            cx,
                        );
                    },
                    window,
                    cx,
                );
                cards.push(self.setting_text(
                    "windowMotion",
                    "AppIcon",
                    "settings.motion.window.title",
                    "settings.motion.window.desc",
                    vec![window_motion],
                ));
                // The Task Manager entries fade in only with the window fades on;
                // the choice is kept while they are off.
                use crate::frontend::backend::TASK_MANAGER_FADE;
                let task_manager_fade = self.toggle(
                    "task-manager-fade",
                    label("settings.motion.taskManager.title"),
                    self.prefs.get::<bool>(TASK_MANAGER_FADE, false),
                    false,
                    |this, on, window, cx| {
                        this.preference(TASK_MANAGER_FADE, json!(on), window, cx);
                    },
                    window,
                    cx,
                );
                cards.push(
                    self.setting_text(
                        "taskManagerFade",
                        "KeyboardIcon",
                        "settings.motion.taskManager.title",
                        "settings.motion.taskManager.desc",
                        vec![task_manager_fade],
                    )
                    .folded("taskManagerFade", crate::window_motion::enabled()),
                );
                let motion = self.motion_toggle("ui-motion", window, cx);
                cards.push(self.setting_text(
                    "uiMotion",
                    "SparkleIcon",
                    "settings.motion.ui.title",
                    "settings.motion.ui.desc",
                    vec![motion],
                ));
                let chart = self.chart_select("chart-mode", window, cx);
                cards.push(self.setting_text(
                    "chartMode",
                    "PulseIcon",
                    "settings.motion.chart.title",
                    "settings.motion.chart.desc",
                    vec![chart],
                ));
                let acceleration_on = self.held.settings.hardware_acceleration;
                let acceleration = self.toggle(
                    "hardwareAcceleration",
                    label("settings.motion.acceleration.title"),
                    acceleration_on,
                    false,
                    |this, on, window, cx| {
                        this.request(
                            crate::app_command::AppCommand::SetHardwareAcceleration { enabled: on },
                            Some(Answer::Settings),
                            crate::app_command::RequestMeta::default(),
                            window,
                            cx,
                        );
                    },
                    window,
                    cx,
                );
                cards.push(self.setting_text(
                    "hardwareAcceleration",
                    "GpuIcon",
                    "settings.motion.acceleration.title",
                    "settings.motion.acceleration.desc",
                    vec![acceleration],
                ));
                // Which graphics card draws matters only while one does; the
                // choice is kept for when it does again.
                let gpu = self.gpu_select(!acceleration_on, cx);
                cards.push(
                    self.setting_text(
                        "graphicsAdapter",
                        "GpuIcon",
                        "settings.motion.gpu.title",
                        "settings.motion.gpu.desc",
                        vec![gpu],
                    )
                    .folded("graphicsAdapter", acceleration_on),
                );
            }
            "data" => self.data_cards(&mut cards, window, cx),
            "ai" => self.ai_cards(&mut cards, window, cx),
            "rules" => cards.push(self.rules_setting(cx)),
            "update" => self.update_cards(&mut cards, window, cx),
            "transfer" => self.transfer_cards(&mut cards, cx),
            _ => {}
        }
        cards
    }
}

#[cfg(test)]
mod tests {
    use super::short_time;

    #[test]
    fn short_time_uses_each_dates_local_offset() {
        // January and July exercise both offsets in DST zones.
        for seconds in [1_768_478_400, 1_784_116_800] {
            let value = time::OffsetDateTime::from_unix_timestamp(seconds).unwrap();
            let expected = value
                .to_offset(time::UtcOffset::local_offset_at(value).unwrap_or(time::UtcOffset::UTC));
            assert_eq!(
                short_time(seconds * 1000),
                format!(
                    "{:02}-{:02} {:02}:{:02}",
                    u8::from(expected.month()),
                    expected.day(),
                    expected.hour(),
                    expected.minute()
                )
            );
        }
    }
}
