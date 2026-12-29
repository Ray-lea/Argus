//! Test controls for the tables: a click on a header, the rows as built,
//! sorting, folding, the details pane's width and the per-page preferences.
use super::*;

impl Desktop {
    /// `clickHeader`: a click on a column header, as the pointer makes it.
    pub(super) fn control_header_click(
        &mut self,
        control: &Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.options.fixture.is_some()
            && let Some(key) = control["clickHeader"].as_str()
            && let Some(bounds) = self.table_chrome.header_bounds.borrow().get(key).copied()
        {
            // Exercise the real hit target, away from the text and sort indicator.
            let position = point(
                bounds.left() + bounds.size.width * 0.15,
                bounds.top() + bounds.size.height * 0.25,
            );
            window.defer(cx, move |window, cx| {
                window.dispatch_event(
                    PlatformInput::MouseMove(MouseMoveEvent {
                        position,
                        ..Default::default()
                    }),
                    cx,
                );
                window.dispatch_event(
                    PlatformInput::MouseDown(MouseDownEvent {
                        position,
                        button: MouseButton::Left,
                        click_count: 1,
                        ..Default::default()
                    }),
                    cx,
                );
                window.dispatch_event(
                    PlatformInput::MouseUp(MouseUpEvent {
                        position,
                        button: MouseButton::Left,
                        click_count: 1,
                        ..Default::default()
                    }),
                    cx,
                );
                window.dispatch_event(
                    PlatformInput::MouseMove(MouseMoveEvent {
                        position: point(px(-1.), px(-1.)),
                        ..Default::default()
                    }),
                    cx,
                );
            });
        }
    }

    /// The render counts `inspectLayout` also prints, `dumpRows`, `sort`,
    /// `foldRow`, `detailsWidth` and the preferences a control names by their
    /// own key.
    pub(super) fn control_rows(
        &mut self,
        control: &Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (sort, descending) = self.sort_report();
        if let Some(label) = control["inspectLayout"].as_str() {
            println!(
                "{}",
                json!({"event":"ui-render-counts","label":label,"desktop":self.nav.render_count.get(),"chartTicks":self.charts.frame,"sort":sort,"descending":descending})
            );
        }
        // The page's rows as built, to inspect titles and ordering.
        if let Some(label) = control["dumpRows"].as_str() {
            let rows: Vec<Value> = self
                .process
                .rows
                .iter()
                .map(|row| {
                    let count = if row.section.is_some()
                        || (self.nav.page == Page::Network && row.expandable)
                    {
                        json!(row.entry_count())
                    } else {
                        json!(row.member_count())
                    };
                    json!({
                        "key": row.key,
                        "title": row.title,
                        "detail": row.detail,
                        "depth": row.depth,
                        "count": count,
                        "section": row.section,
                        "nested": row.nested,
                        "cpu": row.metric(columns::ProcessColumn::Cpu),
                        "gpu": row.metric(columns::ProcessColumn::Gpu),
                        "npu": row.metric(columns::ProcessColumn::Npu),
                    })
                })
                .collect();
            println!(
                "{}",
                json!({"event":"rows","label":label,"page":self.nav.page,"view":self.process.view,"sort":sort,"descending":descending,"rows":rows})
            );
        }
        // A column the table shown does not sort by leaves the order as it is.
        if let Some(key) = control["sort"]
            .as_str()
            .and_then(|key| tables::SortColumn::of(self.nav.page, key))
        {
            self.act(FrontendAction::Sort(key), window, cx);
        }
        if let Some(index) = control["foldRow"].as_u64()
            && let Some(row) = self.process.rows.get(index as usize)
        {
            self.act(FrontendAction::Fold(row.key.clone()), window, cx);
        }
        // The details pane's width, as dragging its edge sets it (test only).
        if let Some(width) = control["detailsWidth"].as_f64() {
            self.process.details_width =
                PanelSize::new(Self::clamp_details_width(width as f32, window));
        }
        for key in [
            "navPosition",
            "navExpanded",
            "coreFilter",
            "diskPage",
            "historyPage",
            "uiMotion",
            "windowMotion",
            "historyRange",
            "netUnit",
            "fontSize",
            "uiScale",
        ] {
            if let Some(value) = control.get(key) {
                self.dispatch_test_preference(key, value.clone(), window, cx);
            }
        }
    }
}
