//! Parts of the desktop drawn as cached views of their own. The desktop keeps
//! all state; a region renders a part of it. Any desktop notification renders
//! every region again (a notified view refreshes the cached views inside it),
//! but an animation frame or a scroll requested while a region renders redraws
//! only that region: its ancestors render their own trees and replay the other
//! regions. A sample draws only the regions that show it
//! (`Desktop::notify_snapshot`). Live charts belong to the region that built
//! them.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum RegionKind {
    /// The current page, below the navigation (entering pages move it whole).
    Page,
    /// The process details pane.
    Details,
    /// The resource cards above the process list.
    Vitals,
    /// The resource cards docked at the list's bottom-right corner.
    VitalsCorner,
    /// The title bar row: logo and search.
    Toolbar,
    /// The page tabs with the page's controls (top) or the side navigation.
    Navigation,
    /// The page header beside the side navigation: the page's name and controls.
    Header,
    /// The history page's chart card: it moves on its own while it follows
    /// the clock, the page around it replaying.
    HistoryChart,
    /// The history page's process table card: scrolls its rows in isolation
    /// while the lanes and toolbar around it replay.
    HistoryTable,
}

/// One view type for each kind of region: the frame trace lists the views a
/// draw rendered by their types, and `Region<Page>` says which region it was.
pub(super) mod named {
    pub struct Page;
    pub struct Details;
    pub struct Vitals;
    pub struct VitalsCorner;
    pub struct Toolbar;
    pub struct Navigation;
    pub struct Header;
    pub struct HistoryChart;
    pub struct HistoryTable;
}

pub(super) struct Region<Name: 'static> {
    desktop: WeakEntity<Desktop>,
    kind: RegionKind,
    name: std::marker::PhantomData<Name>,
}

impl<Name: 'static> Render for Region<Name> {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let kind = self.kind;
        self.desktop
            .update(cx, |desktop, cx| desktop.render_region(kind, window, cx))
            .unwrap_or_else(|_| div().into_any_element())
    }
}

#[derive(Default)]
pub(super) struct Regions {
    views: HashMap<RegionKind, AnyView>,
    /// The chart ids each region registered when it last rendered.
    charts: HashMap<RegionKind, HashSet<String>>,
    /// Renders of each region: chart continuity counts these.
    renders: HashMap<RegionKind, u64>,
    /// The regions the page placed inside it when it last rendered.
    placed: HashSet<RegionKind>,
}

impl Desktop {
    /// The region as a cached view laid out at `style`.
    pub(super) fn region(
        &mut self,
        kind: RegionKind,
        style: StyleRefinement,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        fn view<Name: 'static>(
            desktop: WeakEntity<Desktop>,
            kind: RegionKind,
            cx: &mut Context<Desktop>,
        ) -> AnyView {
            cx.new(|_| Region::<Name> {
                desktop,
                kind,
                name: std::marker::PhantomData,
            })
            .into()
        }
        self.nav.regions.placed.insert(kind);
        let desktop = cx.entity().downgrade();
        self.nav
            .regions
            .views
            .entry(kind)
            .or_insert_with(|| match kind {
                RegionKind::Page => view::<named::Page>(desktop, kind, cx),
                RegionKind::Details => view::<named::Details>(desktop, kind, cx),
                RegionKind::Vitals => view::<named::Vitals>(desktop, kind, cx),
                RegionKind::VitalsCorner => view::<named::VitalsCorner>(desktop, kind, cx),
                RegionKind::Toolbar => view::<named::Toolbar>(desktop, kind, cx),
                RegionKind::Navigation => view::<named::Navigation>(desktop, kind, cx),
                RegionKind::Header => view::<named::Header>(desktop, kind, cx),
                RegionKind::HistoryChart => view::<named::HistoryChart>(desktop, kind, cx),
                RegionKind::HistoryTable => view::<named::HistoryTable>(desktop, kind, cx),
            })
            .clone()
            .cached(style)
            .into_any_element()
    }

    /// Whether the region has been drawn, so that it can be drawn again alone.
    pub(super) fn has_region(&self, kind: RegionKind) -> bool {
        self.nav.regions.views.contains_key(&kind)
    }

    /// Draws one region alone on the next frame: the views around it replay,
    /// for a change that stays inside it.
    pub(super) fn redraw_region_alone(&self, kind: RegionKind, window: &Window) {
        if let Some(view) = self.nav.regions.views.get(&kind) {
            window.request_isolated_view_redraw(view.entity_id());
        }
    }

    /// Draws one region again on the next frame; the desktop around it renders
    /// its own tree and replays the other regions.
    pub(super) fn refresh_region(&self, kind: RegionKind, cx: &mut Context<Self>) {
        if let Some(view) = self.nav.regions.views.get(&kind) {
            let app: &mut App = cx;
            app.notify(view.entity_id());
        }
    }

    /// Draws one region's own tree again on the next frame and replays the
    /// regions inside it: they are drawn again when they are told themselves.
    pub(super) fn redraw_region(&self, kind: RegionKind, window: &Window) {
        if let Some(view) = self.nav.regions.views.get(&kind) {
            window.request_view_redraw(view.entity_id());
        }
    }

    fn render_region(
        &mut self,
        kind: RegionKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.forget_region_charts(kind);
        let before = self.charts.active.borrow().clone();
        let renders = self.nav.regions.renders.entry(kind).or_default();
        *renders = renders.wrapping_add(1);
        let _render_guard = state::RenderCountGuard::swap(&self.nav.render_count, *renders);
        let element = match kind {
            RegionKind::Page => {
                self.nav.regions.placed.clear();
                // The flex column the page used to fill directly. The process
                // page fills it: measured here, on every page and while the
                // processes load, the band's room is known before that page
                // is first drawn.
                let element = div()
                    .relative()
                    .size_full()
                    .min_h_0()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(self.page_height_observer(window, cx))
                    .child(self.page_content(window, cx))
                    .into_any_element();
                // Regions of the page it no longer shows take their charts along,
                // and their charts start afresh when they come back (as after a
                // break in the desktop's renders).
                for nested in [
                    RegionKind::Details,
                    RegionKind::Vitals,
                    RegionKind::VitalsCorner,
                ] {
                    if !self.nav.regions.placed.contains(&nested) {
                        self.forget_region_charts(nested);
                        let renders = self.nav.regions.renders.entry(nested).or_default();
                        *renders = renders.wrapping_add(2);
                    }
                }
                element
            }
            RegionKind::Details => self.details_view(window, cx),
            RegionKind::Vitals => div()
                .size_full()
                .flex()
                .flex_col()
                .child(self.vitals(window, cx))
                .into_any_element(),
            RegionKind::VitalsCorner => div()
                .size_full()
                .child(self.vitals_corner(window, cx))
                .into_any_element(),
            // Each in the flex container it used to fill: a column for the
            // toolbar and the tabs, the body row for the side navigation.
            RegionKind::Toolbar => div()
                .size_full()
                .flex()
                .flex_col()
                .child(self.toolbar(window, cx))
                .into_any_element(),
            RegionKind::Navigation => {
                let navigation_at_top = self.navigation_at_top(window);
                div()
                    .size_full()
                    .flex()
                    .when(navigation_at_top, |d| d.flex_col())
                    .child(self.navigation(navigation_at_top, window, cx))
                    .into_any_element()
            }
            RegionKind::Header => div()
                .size_full()
                .flex()
                .flex_col()
                .child(self.page_header(window, cx))
                .into_any_element(),
            RegionKind::HistoryChart => self.history_chart_region(window, cx),
            RegionKind::HistoryTable => self.history_table(window, cx),
        };
        drop(_render_guard);
        let added = self
            .charts
            .active
            .borrow()
            .difference(&before)
            .cloned()
            .collect();
        if kind == RegionKind::Details {
            self.charts
                .pane_motion
                .borrow_mut()
                .charts
                .clone_from(&added);
        }
        self.nav.regions.charts.insert(kind, added);
        self.prune_inactive_charts();
        self.schedule_chart_tick(window, cx);
        element
    }

    /// Renders the current page again when called (after an animation that
    /// moved parts of it with live transforms), or the whole desktop when the
    /// page is not a region of its own.
    pub(super) fn render_page_later(&self, cx: &Context<Self>) -> impl FnOnce(&mut App) + 'static {
        let page = self
            .nav
            .regions
            .views
            .get(&RegionKind::Page)
            .map(|page| page.downgrade());
        let desktop = cx.entity().downgrade();
        move |cx| {
            let rendered = page
                .and_then(|page| page.upgrade())
                .map(|page| cx.notify(page.entity_id()))
                .is_some();
            if !rendered {
                let _ = desktop.update(cx, |_, cx| cx.notify());
            }
        }
    }

    /// Stops drawing the charts a region built (it renders them again, or is gone).
    fn forget_region_charts(&mut self, kind: RegionKind) {
        if kind == RegionKind::Details {
            self.charts.pane_motion.borrow_mut().charts.clear();
        }
        if let Some(ids) = self.nav.regions.charts.remove(&kind) {
            let mut active = self.charts.active.borrow_mut();
            for id in ids {
                active.remove(&id);
            }
        }
    }
}
