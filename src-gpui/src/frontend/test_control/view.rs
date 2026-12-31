//! Test controls for what the window shows: preferences, motion, language,
//! the page and its query, the selected row, menus, the view of a page,
//! the device, a dialog, the theme and the window picker.
use super::*;

impl Desktop {
    /// Applies the keys that choose what is on screen, in the order a control
    /// holding several of them needs.
    pub(super) fn control_view(
        &mut self,
        control: &Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Any preference, through the same path as the interface's own
        // controls: `{"preference": {"diskPage": "details"}}`.
        if let Some(preferences) = control["preference"].as_object() {
            for (key, value) in preferences {
                self.dispatch_test_preference(key, value.clone(), window, cx);
            }
        }
        if let Some(mode) = control["motion"].as_str() {
            self.preference("motion.chartMode", json!(mode), window, cx);
        }
        if let Some(language) = control["language"].as_str()
            && let Ok(language) = serde_json::from_value(json!(language))
        {
            self.request(
                crate::app_command::AppCommand::SetLanguage { language },
                Some(Answer::Settings),
                crate::app_command::RequestMeta::default(),
                window,
                cx,
            );
        }
        // What the plugin card does once a file dialog, which no control
        // reaches, has given it a path.
        if let Some(plugin) = control["languagePlugin"].as_object() {
            let path = |key: &str| {
                let path = plugin.get(key).and_then(Value::as_str);
                path.map(std::path::PathBuf::from)
            };
            if let Some(path) = path("add") {
                self.add_plugin(path, window, cx);
            }
            if let Some(path) = path("follow") {
                self.follow_plugin(path, window, cx);
            }
            if let Some(path) = path("template") {
                self.write_template(path, window, cx);
            }
        }
        // A name that is no page's is left out, as an unknown key is.
        if let Some(page) = control["page"].as_str().and_then(Page::named) {
            self.act(FrontendAction::Page(page), window, cx);
        }
        if let Some(query) = control["query"].as_str() {
            if self.nav.page == Page::Processes && self.process.query != query {
                self.process.search_folds.clear();
            }
            self.process.query = query.into();
            self.process
                .search
                .update(cx, |s, cx| s.set_value(query.to_owned(), window, cx));
            self.rebuild_rows(false, cx);
        }
        if let Some(index) = control["selectRow"].as_u64()
            && let Some(row) = self.process.rows.get(index as usize)
        {
            self.act(FrontendAction::Select(row.key.clone()), window, cx);
        }
        if let Some(key) = control["headerMenu"].as_str() {
            // As a right press at the start of that column's header would.
            let at = self
                .table_chrome
                .header_bounds
                .borrow()
                .get(key)
                .map(|bounds| point(bounds.left() + px(16.), bounds.bottom()));
            self.process_header_menu(Some(key.into()), at, window, cx);
        }
        // What a right press on that row does; `pointer` presses on it for real.
        if let Some(index) = control["rowMenu"].as_u64() {
            self.open_row_menu(index as usize, window, cx);
        }
        if control["dismiss"].as_bool() == Some(true) {
            self.act(FrontendAction::CloseOverlay, window, cx);
        }
        // A name that is none of the choices leaves the view as it is.
        if let Some(view) = control["view"].as_str().and_then(ProcessView::named) {
            self.act(FrontendAction::View(view), window, cx);
        }
        if let Some(mode) = control["treemapMode"].as_str().and_then(TreemapMode::named) {
            self.act(FrontendAction::TreemapMode(mode), window, cx);
        }
        if let Some(view) = control["connectionView"]
            .as_str()
            .and_then(ConnectionView::named)
        {
            self.act(FrontendAction::ConnectionView(view), window, cx);
        }
        if let Some(device) = control["device"].as_str() {
            self.act(FrontendAction::Device(device.into()), window, cx);
        }
        if let Some(kind) = control["deviceKind"].as_str() {
            let hw = self.snapshot.as_deref().map(|s| &s.hardware);
            let device = match kind {
                "cpu" | "memory" => Some(kind.to_owned()),
                "gpu" => hw
                    .and_then(|h| h.gpus.first())
                    .map(|g| format!("gpu:{}", g.info.id)),
                "npu" => hw
                    .and_then(|h| h.npus.first())
                    .map(|n| format!("npu:{}", n.id)),
                "disk" => hw
                    .and_then(|h| h.disks.first())
                    .map(|d| format!("disk:{}", d.info.index)),
                "network" => hw
                    .and_then(|h| h.nics.first())
                    .map(|n| format!("nic:{}", n.info.id)),
                _ => None,
            };
            if let Some(device) = device {
                self.act(FrontendAction::Device(device), window, cx);
            }
        }
        // A view of the CPU's overview, or "details" for its other page.
        if let Some(mode) = control["cpuMode"].as_str() {
            if let Some(mode) = CpuMode::named(mode) {
                self.act(FrontendAction::CpuMode(mode), window, cx);
            } else if DevicePage::named(mode) == Some(DevicePage::Details) {
                self.act(FrontendAction::CpuPage(DevicePage::Details), window, cx);
            }
        }
        if !control["details"].is_null() {
            self.process.details_mode = DetailsMode::parse(&control["details"]);
        }
        if let Some(dialog) = control["dialog"].as_str() {
            self.open_dialog(dialog, control["args"].clone(), window, cx);
        }
        if let Some(theme) = control["theme"].as_str()
            && let Ok(theme) = serde_json::from_value(json!(theme))
        {
            self.request(
                crate::app_command::AppCommand::SetTheme { theme },
                Some(Answer::Settings),
                crate::app_command::RequestMeta::default(),
                window,
                cx,
            );
        }
        if self.options.fixture.is_some()
            && let Some(pick) = control.get("pickWindow")
        {
            match pick {
                Value::Bool(true) => self.begin_window_pick(cx),
                Value::Bool(false) => self.cancel_window_pick(cx),
                Value::String(s) if s == "start" => self.begin_window_pick(cx),
                Value::String(s) if s == "cancel" => self.cancel_window_pick(cx),
                Value::String(s) if s == "clicked" => {
                    self.window_picked(
                        &crate::native_runtime::WindowPickOutcome::Clicked,
                        window,
                        cx,
                    );
                }
                Value::Object(_) => self.window_picked(
                    &crate::native_runtime::WindowPickOutcome::Picked {
                        pid: pick["pid"].as_u64().unwrap_or(0),
                        create_time: pick["createTime"].as_i64(),
                    },
                    window,
                    cx,
                ),
                _ => {}
            }
        }
    }
}
