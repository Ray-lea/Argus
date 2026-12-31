//! Handle filters live with the table for one opening of the inspector.
use super::*;

impl Desktop {
    fn filter_handles(&self, change: impl FnOnce(&mut HandleFilter), cx: &mut Context<Self>) {
        let Some(table) = &self.overlay.inspector_table else {
            return;
        };
        table.update(cx, |state, cx| {
            let data = state.delegate_mut();
            change(&mut data.filter);
            data.filter_rows();
            state.clear_selection(cx);
            state.scroll_to_row(0, cx);
        });
        cx.notify();
    }

    pub(super) fn inspector_filters(
        &self,
        filter: HandleFilter,
        mut types: Vec<String>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let selected = types
            .iter()
            .position(|t| Some(t) == filter.object_type.as_ref())
            .map_or(0, |i| i + 1);
        types.insert(0, label("details.inspector.allTypes"));
        let picker = self.select(
            "inspector-type",
            label("details.inspector.type"),
            types.clone(),
            Some(selected),
            types.len() == 1,
            move |this, index, _, cx| {
                this.filter_handles(
                    |f| {
                        f.object_type = types.get(index).filter(|_| index != 0).cloned();
                    },
                    cx,
                );
            },
            cx,
        );
        let checkbox =
            |id: &'static str, key: &'static str, checked: bool, toggle: fn(&mut HandleFilter)| {
                Button::new(id)
                    .relative()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .text_size(theme::font(13.))
                    .line_height(theme::line_height())
                    .text_color(self.nav.palette.ink)
                    .role(Role::CheckBox)
                    .aria_toggled(if checked {
                        Toggled::True
                    } else {
                        Toggled::False
                    })
                    .child(self.check_box(checked, false))
                    .child(label(key))
                    .child(layout::anchor_probe(id, self.nav.anchors.clone()))
                    .on_click(cx.listener(move |this, _, _, cx| this.filter_handles(toggle, cx)))
            };
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_x(px(20.))
            .gap_y(px(10.))
            .child(picker)
            .child(checkbox(
                "inspector-hide-unnamed",
                "details.inspector.hideUnnamed",
                filter.hide_unnamed,
                |f| f.hide_unnamed = !f.hide_unnamed,
            ))
            .child(checkbox(
                "inspector-hide-etw",
                "details.inspector.hideEtw",
                filter.hide_etw,
                |f| f.hide_etw = !f.hide_etw,
            ))
            .into_any_element()
    }
}
