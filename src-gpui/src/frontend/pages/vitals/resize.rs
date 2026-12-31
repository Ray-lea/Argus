//! The gap below the overview remains reachable at the top of the table
//! after the last card has disappeared.
use super::*;

const STEP: f32 = 8.;

fn maximum() -> f32 {
    f32::from(theme::dimension("vitalsHeight"))
}

impl Desktop {
    pub(super) fn vitals_height(&self) -> Pixels {
        let max = maximum();
        px(sizing::saved(self.prefs.get("vitalsHeight", max), max))
    }

    pub(super) fn vitals_limit(&self) -> Pixels {
        let full = px(maximum() + GAP);
        self.process.page_height.get().map_or(full, |height| {
            (height - self.minimum_process_table_height()).clamp(px(0.), full)
        })
    }

    fn largest_vitals_height(&self) -> f32 {
        sizing::largest(f32::from(self.vitals_limit()), maximum())
    }

    pub(in crate::frontend) fn vitals_target(&self) -> Pixels {
        if let Some(height) = self.process.vitals.preview {
            px(height)
        } else if self.resizing_vitals() {
            // Take over a running transition at the position the user grabbed.
            self.process.vitals.displayed
        } else if self.show_vitals_band() {
            self.vitals_height() + px(GAP)
        } else {
            px(0.)
        }
    }

    pub(in crate::frontend) fn resizing_vitals(&self) -> bool {
        self.nav
            .drag
            .as_ref()
            .is_some_and(|(kind, _, _)| kind == "vitals")
    }

    pub(in crate::frontend) fn drag_vitals(&mut self, start: f32, dy: f32, cx: &mut Context<Self>) {
        let limit = f32::from(self.vitals_limit());
        let height = (start + dy).clamp(0., limit);
        if height == self.process.vitals.preview.unwrap_or(start) {
            return;
        }
        self.process.vitals.preview = Some(height);
        self.refresh_region(regions::RegionKind::Page, cx);
    }

    pub(in crate::frontend) fn finish_vitals_drag(&mut self, cx: &mut Context<Self>) {
        if let Some(total) = self.process.vitals.preview.take()
            && self.nav.page == Page::Processes
            && self.vitals_limit() >= px(sizing::MIN + GAP)
        {
            let height = sizing::release(total, self.largest_vitals_height());
            self.save_vitals_height(height, cx);
        }
    }

    /// A window resize never writes a preference. An explicit pull from
    /// hidden, or beyond the automatic ten-row budget, opts into Show.
    fn save_vitals_height(&mut self, height: Option<f32>, cx: &mut Context<Self>) {
        let mode = self.vitals_mode();
        if let Some(height) = height {
            if px(height) != self.vitals_height() {
                self.prefs.set("vitalsHeight", height);
            }
            if mode == BandMode::Hide || (mode == BandMode::Auto && !self.show_vitals_band()) {
                self.prefs.set("vitalsMode", "show");
            }
        } else if mode != BandMode::Hide {
            // Keep the last nonzero height when the setting changes to Hide.
            self.prefs.set("vitalsMode", "hide");
        }
        self.refresh_region(regions::RegionKind::Page, cx);
        cx.notify();
    }

    pub(in crate::frontend) fn vitals_splitter(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.vitals_limit() < px(sizing::MIN + GAP) && !self.resizing_vitals() {
            return div().absolute().size_0().into_any_element();
        }
        let focus = window
            .use_keyed_state("vitals-splitter-focus", cx, |_, cx| {
                cx.focus_handle().tab_stop(true)
            })
            .read(cx)
            .clone();
        let dragging = self.resizing_vitals();
        let p = self.nav.palette;
        let height = self.process.vitals.displayed;
        let grip = div()
            .w(px(36.))
            .h(px(2.))
            .rounded_full()
            .bg(if dragging { p.accent } else { p.stroke_strong })
            .when(!dragging && !focus.is_focused(window), |d| {
                d.opacity(0.)
                    .group_hover("vitals-splitter", |s| s.opacity(1.))
            });
        div()
            .id("vitals-splitter")
            .group("vitals-splitter")
            .absolute()
            .left(px(12.))
            .right(px(12.))
            .top((height - px(GAP)).max(px(-GAP / 2.)))
            .h(px(GAP))
            .flex()
            .items_center()
            .justify_center()
            .cursor_row_resize()
            .track_focus(&focus)
            .role(Role::Splitter)
            .aria_label(label("processes.vitals.resize"))
            .child(grip)
            .when(self.options.test, |d| {
                d.child(layout::anchor_probe(
                    "vitals-splitter",
                    self.nav.anchors.clone(),
                ))
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    focus.focus(window, cx);
                    this.process.vitals.preview = None;
                    if event.click_count >= 2 {
                        this.nav.drag = None;
                        this.save_vitals_height(Some(this.largest_vitals_height()), cx);
                    } else {
                        this.nav.drag = Some(("vitals".into(), event.position, f32::from(height)));
                        cx.notify();
                    }
                    cx.stop_propagation();
                }),
            )
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                let shown = this.show_vitals_band();
                let height = f32::from(this.vitals_height());
                let largest = this.largest_vitals_height();
                let next = match event.keystroke.key.as_str() {
                    "up" if !shown || height <= sizing::MIN => None,
                    "up" => Some((height - STEP).max(sizing::MIN)),
                    "down" if !shown => Some(sizing::MIN),
                    "down" => Some((height + STEP).min(largest)),
                    "home" => None,
                    "end" => Some(largest),
                    _ => return,
                };
                this.save_vitals_height(next, cx);
                cx.stop_propagation();
            }))
            .into_any_element()
    }
}
