//! Configuration export and import: saving non-local settings and interface
//! preferences to a portable `.json` file, and replacing the current
//! configuration after validation and confirmation before restarting Argus.
use super::super::section_rail::SectionCard;
use super::*;
use crate::app_command::{AppCommand, RequestMeta};
use crate::frontend::file_picker::file_name_part;
use crate::frontend::widgets::ButtonExt;
use crate::platform::file_picker::Pick;
use argus_app::settings::transfer::{self, ImportedConfig};
use time::OffsetDateTime;

fn suggested_export_name(stem: &str, now: OffsetDateTime) -> String {
    let stem = file_name_part(stem);
    format!(
        "{stem} {}_{:02}-{:02}-{:02}.json",
        now.date(),
        now.hour(),
        now.minute(),
        now.second()
    )
}

impl Desktop {
    pub(super) fn transfer_cards(&self, cards: &mut Vec<SectionCard>, cx: &mut Context<Self>) {
        let p = self.nav.palette;
        let busy = self.overlay.busy.contains("configTransfer");
        let export_label = label("settings.transfer.export");
        let import_label = label("settings.transfer.import");
        let export_btn = self
            .btn(
                "export-config",
                export_label.clone(),
                Some("DownloadIcon"),
                Tone::Plain,
            )
            .inert(busy)
            .on_click(cx.listener(|this, _, window, cx| this.export_config(window, cx)))
            .into_any_element();
        let import_btn = self
            .btn(
                "import-config",
                import_label.clone(),
                Some("UploadIcon"),
                Tone::Plain,
            )
            .inert(busy)
            .on_click(cx.listener(|this, _, window, cx| this.import_config(window, cx)))
            .into_any_element();
        let title = label("settings.transfer.title");
        let desc_text = label("settings.transfer.desc");
        let excluded_text = label("settings.transfer.excluded");
        let desc = div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(desc_text.clone())
            .child(div().text_color(p.faint).child(excluded_text.clone()))
            .into_any_element();
        let element = self.setting(
            "configFile",
            self.glyph("ArchiveIcon"),
            title.clone(),
            Some(desc),
            None,
            vec![export_btn, import_btn],
        );
        cards.push(SectionCard::new(
            element,
            [title, desc_text, excluded_text, export_label, import_label],
        ));
    }

    pub(in crate::frontend) fn export_config(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.overlay.busy.contains("configTransfer") {
            return;
        }
        let now = OffsetDateTime::now_local().unwrap_or_else(|_| OffsetDateTime::now_utc());
        let name = suggested_export_name(&label("settings.transfer.fileStem"), now);
        if self.options.fixture.is_some() {
            let bytes = transfer::export(
                &self.held.settings.settings,
                self.prefs.values(),
                &self.held.info.version,
                now,
            )
            .expect("serialize configuration to memory");
            let content = String::from_utf8(bytes).expect("configuration JSON is UTF-8");
            self.trace.config_transfer = Some(json!({
                "action": "export",
                "name": name,
                "content": content,
            }));
            cx.notify();
            return;
        }
        let dialog = rfd::FileDialog::new()
            .add_filter(label("settings.transfer.filter"), &["json"])
            .set_file_name(name);
        let Some(picker) = self.start_picker(window, cx, "config-export", dialog, Pick::Save)
        else {
            return;
        };
        cx.spawn_in(window, async move |this, cx| {
            let Some(path) = picker.choose().await else {
                return;
            };
            let _ = this.update_in(cx, |this, window, cx| {
                if !this.overlay.busy.insert("configTransfer".into()) {
                    return;
                }
                let preferences = this.prefs.values().clone();
                this.request(
                    AppCommand::ExportConfig { path, preferences },
                    None,
                    RequestMeta::default(),
                    window,
                    cx,
                );
                cx.notify();
            });
        })
        .detach();
    }

    pub(in crate::frontend) fn import_config(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.overlay.busy.contains("configTransfer") {
            return;
        }
        if self.options.fixture.is_some() {
            let now = OffsetDateTime::now_local().unwrap_or_else(|_| OffsetDateTime::now_utc());
            let bytes = transfer::export(
                &self.held.settings.settings,
                self.prefs.values(),
                &self.held.info.version,
                now,
            )
            .expect("serialize configuration to memory");
            let imported = transfer::parse(&bytes).expect("exported configuration parses");
            self.confirm_import_config(imported, window, cx);
            return;
        }
        let dialog =
            rfd::FileDialog::new().add_filter(label("settings.transfer.filter"), &["json"]);
        let Some(picker) = self.start_picker(window, cx, "config-import", dialog, Pick::File)
        else {
            return;
        };
        cx.spawn_in(window, async move |this, cx| {
            let Some(path) = picker.choose().await else {
                return;
            };
            let _ = this.update_in(cx, |this, window, cx| {
                if !this.overlay.busy.insert("configTransfer".into()) {
                    return;
                }
                this.request(
                    AppCommand::ReadConfigImport { path },
                    None,
                    RequestMeta::default(),
                    window,
                    cx,
                );
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn confirm_import_config(
        &mut self,
        imported: ImportedConfig,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let version = imported
            .app_version
            .clone()
            .filter(|v| !v.trim().is_empty())
            .unwrap_or_else(|| label("format.missing"));
        let time = exported_at(&imported);
        self.ask(
            label("settings.transfer.confirm.title"),
            tr!(
                "settings.transfer.confirm.body",
                version = version,
                time = time
            ),
            label("settings.transfer.confirm.action"),
            false,
            move |this, window, cx| {
                if this.options.fixture.is_some() {
                    let now =
                        OffsetDateTime::now_local().unwrap_or_else(|_| OffsetDateTime::now_utc());
                    let merged =
                        transfer::merge_settings(&imported.settings, &this.held.settings.settings);
                    let bytes = transfer::export(
                        &merged,
                        &imported.preferences,
                        &this.held.info.version,
                        now,
                    )
                    .expect("serialize merged configuration");
                    let content = String::from_utf8(bytes).expect("configuration JSON is UTF-8");
                    this.trace.config_transfer = Some(json!({
                        "action": "import",
                        "appVersion": imported.app_version,
                        "content": content,
                    }));
                    cx.notify();
                    return;
                }
                if !this.overlay.busy.insert("configTransfer".into()) {
                    return;
                }
                this.overlay.import_prefs_backup = Some(this.prefs.values().clone());
                this.overlay.pending_import_prefs = Some(imported.preferences.clone());
                this.request(
                    AppCommand::ApplyImportedSettings {
                        settings: Box::new(imported.settings.clone()),
                    },
                    None,
                    RequestMeta::default(),
                    window,
                    cx,
                );
            },
            window,
            cx,
        );
    }
}

/// When the file says it was exported, in local time. The file may name any
/// time, ones no local date can hold included.
fn exported_at(imported: &ImportedConfig) -> String {
    imported
        .exported_at
        .and_then(crate::regional::local_time)
        .map_or_else(|| label("format.missing"), crate::regional::date_time)
}

#[cfg(test)]
mod tests {
    use super::{exported_at, suggested_export_name};
    use argus_core::i18n::{Locale, text_in};

    #[test]
    fn suggested_filenames_keep_local_time_and_avoid_reserved_path_characters() {
        crate::catalog::register();
        let now = time::OffsetDateTime::from_unix_timestamp(0)
            .unwrap()
            .to_offset(time::UtcOffset::from_hms(8, 0, 0).unwrap());
        for locale in Locale::ALL {
            let stem = text_in(locale, "settings.transfer.fileStem");
            assert_ne!(stem, "settings.transfer.fileStem", "{locale:?}");
            let name = suggested_export_name(&stem, now);
            assert!(name.contains("1970-01-01_08-00-00"), "{name}");
            assert!(name.ends_with(".json"), "{name}");
            assert!(
                !name.contains(['<', '>', ':', '"', '/', '\\', '|', '?', '*']),
                "{locale:?}: {name}"
            );
        }
    }

    /// The last hours of the year 9999 may be the year 10000 in local time.
    #[test]
    fn a_file_exported_at_the_end_of_the_calendar_can_be_imported() {
        crate::catalog::register();
        let time = |stamp: &str| {
            let file = serde_json::json!({
                "argusConfig": 1,
                "appVersion": "0.9.1",
                "exportedAt": stamp,
                "settings": {},
                "preferences": {},
            });
            let imported = argus_app::settings::transfer::parse(file.to_string().as_bytes());
            exported_at(&imported.unwrap())
        };
        let missing = crate::frontend::theme::label("format.missing");
        // Past the end of the calendar in every time zone.
        assert_eq!(time("9999-12-31T01:00:00-23:59"), missing);
        assert_ne!(time("2026-12-10T12:00:00+08:00"), missing);
        // Whether these have a local time depends on where the test runs.
        time("9999-12-31T23:59:59Z");
        time("-9999-01-01T00:00:00Z");
    }
}

#[cfg(test)]
mod fuzz {
    /// The time a settings file says it was exported at, as the dialog that
    /// asks before importing shows it (`confirm_import_config`).
    #[test]
    fn fuzz_import_dialog_time() {
        let file = |stamp: &str| {
            serde_json::json!({"argusConfig": 1, "appVersion": "0.9.1", "exportedAt": stamp, "settings": {}, "preferences": {}})
                .to_string()
        };
        argus_fuzz::Fuzz::new(
            "host-import-time",
            [
                "2026-12-10T12:00:00+08:00",
                "9999-12-31T01:00:00Z",
                "0000-01-01T00:00:00Z",
            ],
        )
        .words(&[
            "9999-12-31",
            "0000-01-01",
            "T23:59:59",
            "Z",
            "+23:59",
            "-23:59",
        ])
        .longest(40)
        .run(|input| {
            let bytes = file(&String::from_utf8_lossy(input));
            let imported = argus_app::settings::transfer::parse(bytes.as_bytes()).unwrap();
            std::hint::black_box(super::exported_at(&imported));
        });
    }
}
