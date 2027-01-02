//! The process details pane: the selected row looked up in the snapshot, or this computer's parts.
use super::*;
use crate::frontend::charts::{bit_rate, byte_rate};
use crate::frontend::units::{ByteUnit, ByteUnitExt, GIGA, link_speed};
use argus_core::ExtraCounters;
use argus_view_logic::disk_health_sheet::disk_kind;
use gpui_kit::base::ElementExt;
use gpui_kit::base::SelectableText;
use sheet::{Fact, Look};
use std::hash::{Hash, Hasher};

mod picked;
mod sheet;

impl Desktop {
    /// Whether the process page shows its details pane now.
    pub(in crate::frontend) fn details_shown(&self) -> bool {
        match self.process.details_mode {
            DetailsMode::Open => true,
            DetailsMode::Closed => self
                .details_visible_key()
                .is_some_and(|key| self.process.details_peek.as_deref() == Some(key)),
            DetailsMode::Auto => self.details_visible_key().is_some(),
        }
    }
    /// Sets when the details pane shows, and keeps the choice.
    pub(in crate::frontend) fn set_details_mode(&mut self, mode: DetailsMode) {
        self.process.details_mode = mode;
        self.process.details_peek = None;
        self.prefs.set("detailsPanel", mode.key());
    }
    /// The details button's menu: each mode, the current one checked.
    pub(in crate::frontend) fn details_menu(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let items = [DetailsMode::Open, DetailsMode::Auto, DetailsMode::Closed]
            .into_iter()
            .map(|mode| {
                MenuItem::new(
                    label(&format!("shell.details.mode.{}", mode.key())),
                    FrontendAction::Details(Some(mode)),
                )
                .checked(self.process.details_mode == mode)
            })
            .collect();
        self.open_popup(items, window, cx);
    }
    /// Row `key` asked for its details. A hidden pane shows them while that
    /// row stays selected and hides again after, keeping the saved mode
    /// (issue #551); the other modes show them already, the row being selected.
    pub(in crate::frontend) fn reveal_details(&mut self, key: &str) {
        if self.process.details_mode == DetailsMode::Closed && !key.is_empty() {
            self.process.details_peek = Some(key.to_owned());
        }
    }

    /// Locates the row currently shown in the details pane inside the process
    /// list: clears search and blocking filters, expands any enclosing user
    /// group, category, app group or tree ancestors, and scrolls it into view.
    pub(in crate::frontend) fn locate_details_row(
        &mut self,
        key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.nav.page != Page::Processes {
            self.act(FrontendAction::Page(Page::Processes), window, cx);
        }
        let Some((lead, members, group)) = self.details_pick(key).and_then(|picked| {
            let lead = picked.process?.clone();
            let members: Vec<argus_core::ProcessRow> =
                picked.members.into_iter().cloned().collect();
            Some((lead, members, picked.group))
        }) else {
            return;
        };
        if !group || self.process.view != ProcessView::Apps {
            self.reveal(&lead, window, cx);
            self.nav.focus.focus(window, cx);
            return;
        }
        // Keep an app group selected in Apps view rather than splitting into
        // one member, unless it collapsed back to a single process row.
        let rules = self.visibility_rules(Page::Processes);
        let featured = self.featured_filter();
        let (clear_visibility, clear_featured) = group_filters_to_clear(
            rules.is_some(),
            featured.is_some(),
            members.iter().map(|member| {
                (
                    rules
                        .as_ref()
                        .is_none_or(|rules| !rules.hides_process(member)),
                    featured
                        .as_ref()
                        .is_none_or(|featured| featured.features(member)),
                )
            }),
        );
        if clear_visibility {
            self.prefs
                .set(visibility::preference(Page::Processes), false);
        }
        if clear_featured {
            self.prefs.set(argus_view_logic::featured::ONLY, false);
        }
        self.process.search_folds.clear();
        self.process.query.clear();
        self.process
            .search
            .update(cx, |s, cx| s.set_value("", window, cx));
        if let Some(users) = self.user_groups() {
            let group_id = model::split_scope(key)
                .1
                .map(str::to_owned)
                .unwrap_or_else(|| users.id_of(&lead).to_owned());
            self.fold_user(&group_id, false);
        }
        let rules = self.visibility_rules(Page::Processes);
        let featured = self.featured_filter();
        let shown: Vec<&argus_core::ProcessRow> = members
            .iter()
            .filter(|member| {
                rules
                    .as_ref()
                    .is_none_or(|rules| !rules.hides_process(member))
                    && featured
                        .as_ref()
                        .is_none_or(|featured| featured.features(member))
            })
            .collect();
        let section = if shown.is_empty() {
            model::SectionKind::of([&lead])
        } else {
            model::SectionKind::of(shown.iter().copied())
        };
        self.process.sections.remove(section.key());
        self.prefs.set(
            "collapsedSections",
            self.process.sections.iter().collect::<Vec<_>>(),
        );
        self.rebuild_rows(false, cx);
        let group_key = if self
            .process
            .rows
            .iter()
            .any(|row| row.section.is_none() && row.key == key)
        {
            Some(key.to_owned())
        } else {
            shown
                .first()
                .map(|member| self.app_row_key(member))
                .filter(|alt| {
                    self.process
                        .rows
                        .iter()
                        .any(|row| row.section.is_none() && row.key == *alt)
                })
        };
        if let Some(target_key) = group_key {
            self.reveal_details(&target_key);
            self.act(FrontendAction::Select(target_key.clone()), window, cx);
            self.bring_into_view(target_key, ScrollStrategy::Center, false, cx);
        } else {
            self.reveal(shown.first().copied().unwrap_or(&lead), window, cx);
        }
        self.nav.focus.focus(window, cx);
    }
}

/// Which active process-list filters to clear when locating an app group:
/// `(clear_visibility, clear_featured)`. Keeps both filters when any member
/// already passes both; otherwise clears the minimal set needed to reveal the
/// group, preferring the filter whose removal reveals more members so the
/// group stays together when possible.
fn group_filters_to_clear(
    vis_active: bool,
    feat_active: bool,
    member_passes: impl IntoIterator<Item = (bool, bool)>,
) -> (bool, bool) {
    let mut vis_only = 0usize;
    let mut feat_only = 0usize;
    for (passes_vis, passes_feat) in member_passes {
        if passes_vis && passes_feat {
            return (false, false);
        }
        vis_only += usize::from(passes_vis);
        feat_only += usize::from(passes_feat);
    }
    let clear_vis = vis_active && (vis_only == 0 || (feat_only > 0 && feat_only >= vis_only));
    let clear_feat = feat_active && (feat_only == 0 || vis_only > feat_only);
    (clear_vis, clear_feat)
}

/// The selected row resolved against the latest processes, so filtering or
/// folding the table never makes a running process look exited.
struct Picked<'a> {
    process: Option<&'a argus_core::ProcessRow>,
    members: Vec<&'a argus_core::ProcessRow>,
    group: bool,
}

impl<'a> Picked<'a> {
    /// A row the list shows: its members are already there.
    fn of_row(row: &'a Row) -> Self {
        let group = row.key.starts_with("g:");
        Picked {
            process: if group {
                row.members().next()
            } else {
                row.primary_process()
            },
            members: row.members().collect(),
            group,
        }
    }
}

/// One computer part in the overview, in the performance page's order.
struct Part {
    device: String,
    glyph: &'static str,
    color: Hsla,
    kind: String,
    name: String,
    detail: String,
}

/// Narrowest box around the fact names; it widens to the longest name.
const FACT_NAME_WIDTH: f32 = 84.;
/// Widest share of the pane's content the names take: a longer name wraps
/// rather than squeeze the readings.
const FACT_NAME_SHARE: f32 = 0.4;
/// Pane width change per arrow key.
const KEY_STEP: f32 = 16.;
/// Largest share of the window the pane takes.
const WINDOW_SHARE: f32 = 0.45;
/// Overview tip text size and line height.
const TIP_SIZE: f32 = 12.;
const TIP_LINE_HEIGHT: f32 = 1.5;
/// The tips' heading row: 6 px above and below one line of tip text, the
/// same space the tips keep between themselves.
const TIP_HEADING_HEIGHT: f32 = 30.;
/// Space right of the tips' 24 px close button, which puts its 14 px glyph
/// 12 px in from the box, as far as the tips' own icons sit from the left.
const TIP_CLOSE_INSET: f32 = 7.;
/// Preference set once the tips are closed: they do not show again.
const TIPS_DISMISSED: &str = "overviewTipsDismissed";
/// Inline panel-button badge drawn inside the overview tip: its box, horizontal
/// margin, glyph size, baseline offset from top (bottom of the glyph centred
/// inside the 1 px border), and drop below the surrounding text baseline.
const KEY_WIDTH: f32 = 20.;
const KEY_HEIGHT: f32 = 18.;
const KEY_MARGIN: f32 = 2.;
const KEY_GLYPH: f32 = 12.;
const KEY_BASELINE: f32 = 15.;
const KEY_DROP: f32 = 4.;

impl Desktop {
    pub(in crate::frontend) const DETAILS_MIN_WIDTH: f32 = 300.;
    pub(in crate::frontend) const DETAILS_MAX_WIDTH: f32 = 560.;

    /// A saved or dragged width within the pane's limits.
    pub(in crate::frontend) fn clamp_details_width(width: f32, window: &Window) -> f32 {
        let width = if width.is_finite() {
            width.round()
        } else {
            f32::from(theme::dimension("detailsWidth"))
        };
        width
            .clamp(Self::DETAILS_MIN_WIDTH, Self::DETAILS_MAX_WIDTH)
            .min(f32::from(window.viewport_size().width) * WINDOW_SHARE)
    }

    /// The width the pane occupies: never more than its share of a narrow window.
    pub(in crate::frontend) fn details_display_width(&self, window: &Window) -> f32 {
        self.process
            .details_width
            .value
            .min(f32::from(window.viewport_size().width) * WINDOW_SHARE)
            .max(1.)
    }

    /// Whether the pane takes its place beside the list: while it shows, and
    /// until it has faded out. Fades it when that changed.
    pub(super) fn details_present(&self, cx: &Context<Self>) -> bool {
        self.charts.pane_fade.show(
            self.details_shown(),
            !cx.reduce_motion(),
            &self.charts.live_motions,
            self.render_page_later(cx),
        )
    }

    /// The pane, `width` wide at the card's right. It replays its last paint
    /// while it fades in or out (`details_present`).
    pub(super) fn details_pane(&mut self, width: Pixels, cx: &mut Context<Self>) -> AnyElement {
        let region = self.region(
            regions::RegionKind::Details,
            StyleRefinement::default().w(width).h_full(),
            cx,
        );
        let (fade, motions) = (&self.charts.pane_fade, &self.charts.live_motions);
        let pane = div()
            .flex_shrink_0()
            .w(width)
            .h_full()
            // The list runs on under a pane that fades, out of the pointer's reach.
            .when(fade.crossing(motions), |pane| pane.occlude())
            .child(region);
        fade.draw_pane(pane, motions)
    }

    /// What the pane is about: the selected row, the rows picked together, or
    /// this computer. A pane fading out keeps what it showed, although the
    /// selection is gone or another row's by then.
    fn details_subject(&self) -> fade::Subject {
        if !self.details_shown()
            && let Some(last) = self.charts.pane_fade.subject()
        {
            return last;
        }
        fade::Subject {
            key: self.details_target().unwrap_or_default().to_owned(),
            picks: self.picked_keys().to_vec(),
        }
    }

    /// Whether the row `key` can stand for processes: a category or user
    /// heading selected with the keyboard is no process, nor is a window.
    fn details_key(key: &str) -> bool {
        !(key.is_empty() || ["s:", "u:", "w:"].iter().any(|kind| key.starts_with(kind)))
    }

    /// A row the list shows, as `details_pick` resolves its key, without
    /// looking the row up again.
    fn details_pick_row<'a>(&'a self, row: &'a Row) -> Option<Picked<'a>> {
        self.snapshot.as_ref()?;
        (Self::details_key(&row.key) && row.section.is_none()).then(|| Picked::of_row(row))
    }

    fn details_pick(&self, key: &str) -> Option<Picked<'_>> {
        if !Self::details_key(key) {
            return None;
        }
        let snapshot = self.snapshot.as_ref()?;
        // The visible rows already hold their members; anything filtered out
        // or folded away is found in the snapshot instead.
        if let Some(row) = self
            .process
            .rows
            .iter()
            .find(|row| row.section.is_none() && row.key == key)
        {
            return Some(Picked::of_row(row));
        }
        let processes = &snapshot.processes;
        if key.starts_with("g:") {
            // An app row inside a user's group stands for that user's processes.
            let (app, group) = model::split_scope(key);
            let users = group.map(|_| model::UserGroups::new(&snapshot.sessions));
            let rules = self.visibility_rules(Page::Processes);
            let featured = self.featured_filter();
            let shown_keys = self.shown_app_keys(processes);
            let mut members: Vec<&argus_core::ProcessRow> = shown_keys
                .members(processes, app)
                .filter(|p| {
                    rules.as_ref().is_none_or(|rules| !rules.hides_process(p))
                        && featured
                            .as_ref()
                            .is_none_or(|featured| featured.features(p))
                        && users
                            .as_ref()
                            .zip(group)
                            .is_none_or(|(users, group)| users.id_of(p) == group)
                })
                .collect();
            if members.is_empty() {
                let keys = model::AppKeys::of(processes);
                members = keys
                    .members(processes, app)
                    .filter(|p| {
                        users
                            .as_ref()
                            .zip(group)
                            .is_none_or(|(users, group)| users.id_of(p) == group)
                    })
                    .collect();
            }
            // The member the row shows first (`lead_order`).
            members.sort_by_key(|p| model::lead_order(p));
            return Some(Picked {
                process: members.first().copied(),
                members,
                group: true,
            });
        }
        let pid = key
            .split_once(':')
            .and_then(|(pid, _)| pid.parse::<u32>().ok());
        let process = pid.and_then(|pid| {
            processes
                .iter()
                .find(|p| p.pid == pid && model::identity(p) == key)
        });
        Some(Picked {
            process,
            members: process.into_iter().collect(),
            group: false,
        })
    }

    /// Tells the sampler what the lists and this pane need beyond the usual
    /// readings: the programs' signatures, and the counters only some
    /// optional columns and this pane show: every row's for such a column,
    /// else those of the processes the pane shows.
    pub(in crate::frontend) fn sync_extra_counters(&self) {
        let shown = columns::Preferences::load(&self.prefs);
        // Every program is checked while the lists show what that tells; the
        // pane has the selected one checked itself (`details_track`).
        crate::commands::set_signature_checks(
            self.host.app(),
            shown.shows(columns::ProcessColumn::Signature)
                || argus_view_logic::name_marks::Shown::load(&self.prefs).signature,
        );
        let user_names = shown.shows(columns::ProcessColumn::UserName);
        if self.process_user_names.replace(user_names) != user_names {
            crate::commands::set_process_user_names(self.host.app(), user_names);
        }
        let rows = if shown.needs_extra_counters() {
            ExtraCounters::All
        } else if self.nav.page == Page::Processes && self.details_shown() {
            let pids = |members: &mut dyn Iterator<Item = &argus_core::ProcessRow>| {
                members.map(|member| member.pid).collect()
            };
            // Rows picked together: the pane adds up all of their processes.
            let picked = self.picked_rows();
            if !picked.is_empty() {
                ExtraCounters::processes(pids(&mut picked.iter().flat_map(|row| row.members())))
            } else {
                ExtraCounters::processes(
                    self.details_target()
                        .and_then(|key| self.details_pick(key))
                        .map(|picked| pids(&mut picked.members.into_iter()))
                        .unwrap_or_default(),
                )
            }
        } else {
            ExtraCounters::Off
        };
        if *self.extra_counters.borrow() == rows {
            return;
        }
        // Only a newly enabled column needs an immediate sample. The pane
        // fills in missing counters on the next tick so selecting a row
        // never refreshes the whole list between ticks.
        let fill = rows == ExtraCounters::All;
        self.extra_counters.replace(rows.clone());
        crate::commands::set_extra_counters(self.host.app(), rows, fill);
    }

    /// Starts following a newly selected row's slow details; the timeline
    /// already keeps every process's and app's history.
    pub(in crate::frontend) fn details_track(
        &mut self,
        key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let target = self
            .details_pick(key)
            .and_then(|picked| picked.process)
            .map(|p| {
                let path = p.path.as_deref().map(str::to_owned);
                (p.pid, p.create_time.0, path, p.signature.is_none())
            });
        if let Some((pid, create_time, path, unchecked)) = target {
            // Past the latest few, only this row's details stay.
            if self.held.details.len() > 8 {
                self.held.details.retain(|held, _| held == key);
                self.held.signatures.retain(|held, _| held == key);
            }
            if unchecked && let Some(path) = path.clone() {
                self.request(
                    crate::app_command::AppCommand::CheckSignature { path },
                    Some(Answer::Signature(key.to_owned())),
                    crate::app_command::RequestMeta::default(),
                    window,
                    cx,
                );
            }
            self.request(
                crate::app_command::AppCommand::ProcessDetails {
                    pid,
                    create_time: Some(create_time),
                    path,
                },
                Some(Answer::Details(key.to_owned())),
                crate::app_command::RequestMeta::default(),
                window,
                cx,
            );
        }
    }

    pub(in crate::frontend) fn details_view(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let mut subject = self.details_subject();
        let key = subject.key.clone();
        let picked = self.details_pick(&key);
        let scroll = window
            .use_keyed_state("details-scroll", cx, |_, _| {
                let handle = ScrollHandle::new();
                handle.isolate_glides();
                handle
            })
            .read(cx)
            .clone();
        // Rows picked together show as one selection, which fades in once
        // rather than with each row picked.
        let picks = std::mem::take(&mut subject.picks);
        let rows = self.rows_of(&picks);
        let (body, actions) = match picked {
            _ if !rows.is_empty() => {
                let (body, actions) = self.details_picks(&rows, window, cx);
                (body, Some(actions))
            }
            Some(picked) if picked.process.is_some() => {
                let args = json!({
                    "members": &picked.members,
                    "name": picked.process.map(model::title),
                });
                // A group's processes end together; no tree is ended for them.
                let tree =
                    (!picked.group).then(|| FrontendAction::Dialog("endTree".into(), args.clone()));
                let actions = self.details_actions(
                    &picked,
                    FrontendAction::Dialog("end".into(), args),
                    tree,
                    cx,
                );
                (self.details_body(&key, &picked, window, cx), Some(actions))
            }
            Some(_) => (self.details_exited(cx), None),
            None => (self.overview_view(cx), None),
        };
        // Rows a filter has hidden since leave the selected one alone.
        if !rows.is_empty() {
            subject.picks = picks;
        }
        // Each selection's elements keep a state of their own (selected text).
        let content_id = {
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            subject.id().hash(&mut hasher);
            ElementId::NamedInteger("details-content".into(), hasher.finish())
        };
        let outgoing = !self.details_shown() || (self.process_focus().is_none() && !key.is_empty());
        let chart_layer = self.charts.layer.as_ref().map(|layer| layer.entity_id());
        let fade = self.charts.pane_fade.clone();
        let glide = scroll.clone();
        let content = div()
            .id(content_id)
            .relative()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .on_prepaint(move |_, window, _| {
                // Curve placement is painted by a sibling of the pane. Give
                // it the same glide steps when the pane has charts of its own.
                if glide.gliding()
                    && !fade.charts.borrow().is_empty()
                    && let Some(layer) = chart_layer
                {
                    window
                        .on_next_frame(move |window, _| window.request_isolated_view_redraw(layer));
                }
            })
            .child(
                div()
                    .id("details-scroll")
                    .track_scroll(&scroll)
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .pt(px(14.))
                    .pb(px(16.))
                    .pl(px(16.))
                    .pr(px(16. + scrollbar::SIZE))
                    .child(body)
                    .child(scrollbar::scrollbar("details-scrollbar", &scroll, p.dark)),
            )
            .children(actions);
        // Another selection fades in where the last one was.
        let motions = &self.charts.live_motions;
        self.charts.pane_fade.show_subject(
            subject,
            !cx.reduce_motion(),
            motions,
            self.render_region_later(regions::RegionKind::Details, cx),
        );
        let content = self.charts.pane_fade.draw_content(content, motions);
        let panel = div()
            .id("process-details")
            // The pane's rows and buttons take their hover fills in place:
            // the pane does not render for the pointer moving over it.
            .hover_fills_in_place()
            .relative()
            .w(px(self.details_display_width(window)))
            .h_full()
            .flex()
            .flex_col()
            // The workspace card already paints the layer; the pane only adds
            // its separator.
            .border_l_1()
            .border_color(p.stroke)
            .line_height(relative(1.4))
            .aria_label(label("shell.details.label"))
            .child(content)
            .child(self.details_splitter(window, cx))
            // The outgoing content is visual only: its controls keep their
            // hit boxes while the pane fades out.
            .when(outgoing, |d| d.child(div().absolute().inset_0().occlude()));
        // Its fade is drawn around the region (`details_pane`).
        panel.into_any_element()
    }

    /// The handle on the pane's left edge: drag it, use the arrow keys, Home or
    /// End, or double-click to go back to the default.
    fn details_splitter(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.nav.palette;
        let focus = window
            .use_keyed_state("details-splitter-focus", cx, |_, cx| {
                cx.focus_handle().tab_stop(true)
            })
            .read(cx)
            .clone();
        let dragging = self
            .nav
            .drag
            .as_ref()
            .is_some_and(|(kind, _, _)| kind == "details");
        let shown = dragging || focus.is_focused(window);
        let grip = div()
            .absolute()
            .top(relative(0.5))
            .mt(px(-16.))
            .left_0()
            .w(px(2.))
            .h(px(32.))
            .rounded(px(1.))
            .bg(if dragging {
                p.accent
            } else {
                design_color("stroke-strong", cx)
            })
            .when(!shown, |grip| {
                grip.opacity(0.)
                    .group_hover("details-splitter", |style| style.opacity(1.))
            });
        div()
            .id("details-splitter")
            .group("details-splitter")
            .absolute()
            .top_0()
            .bottom_0()
            // Over the pane's border, so the grip covers the line it moves.
            .left(px(-1.))
            .w(px(8.))
            .cursor_col_resize()
            .track_focus(&focus)
            .role(Role::Splitter)
            .aria_label(label("details.resize"))
            .when(self.options.test, |d| {
                d.child(layout::anchor_probe(
                    "details-splitter",
                    self.nav.anchors.clone(),
                ))
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    let start = this.details_display_width(window);
                    if event.click_count >= 2 {
                        this.nav.drag = None;
                        let target = Self::clamp_details_width(
                            f32::from(theme::dimension("detailsWidth")),
                            window,
                        );
                        this.process.details_width = PanelSize::resetting(start, target, cx);
                        this.prefs.set("detailsWidth", target);
                    } else {
                        this.process.details_width.interrupt();
                        this.nav.drag = Some(("details".into(), event.position, start));
                    }
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                // The pane sits right of its handle: moving the handle left widens it.
                let width = match mirror::logical_key(event.keystroke.key.as_str()) {
                    "left" => this.process.details_width.value + KEY_STEP,
                    "right" => this.process.details_width.value - KEY_STEP,
                    "home" => Self::DETAILS_MIN_WIDTH,
                    "end" => Self::DETAILS_MAX_WIDTH,
                    _ => return,
                };
                let width = Self::clamp_details_width(width, window);
                this.process.details_width = PanelSize::new(width);
                this.prefs.set("detailsWidth", width);
                cx.stop_propagation();
                cx.notify();
            }))
            .child(grip)
            .into_any_element()
    }

    fn details_body(
        &self,
        key: &str,
        picked: &Picked<'_>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let Some(process) = picked.process else {
            return div().into_any_element();
        };
        let info = self.held.details.get(key);
        let mono = theme::mono_font();
        let name = if picked.group {
            format!(
                "{} · {}",
                process.name,
                tr!("details.group.count", count = picked.members.len())
            )
        } else if let Some(role) = process
            .subprocess
            .as_deref()
            .filter(|s| s.work_units.is_empty())
            .and_then(|s| s.role)
            .and_then(model::subprocess_role_text)
        {
            format!("{} · {role}", process.name)
        } else {
            process.name.to_string()
        };
        let subtitle = details_process_subtitle(
            name,
            process.company.as_deref().filter(|c| !c.is_empty()),
            p.muted,
        );
        let watch_target = if picked.group {
            picked
                .members
                .iter()
                .copied()
                .find(|member| member.create_time.0 > 0)
        } else {
            (process.create_time.0 > 0).then_some(process)
        };
        let inspector = (!picked.group && process.create_time.0 > 0).then(|| {
            self.details_icon_button(
                "process-inspector",
                "SearchIcon",
                label("details.inspector.title"),
                FrontendAction::Dialog(
                    "inspector".into(),
                    json!({
                        "pid": process.pid,
                        "createTime": process.create_time,
                        "name": process.name,
                    }),
                ),
                px(14.),
                cx,
            )
            .child(crate::frontend::layout::anchor_probe(
                "process-inspector",
                self.nav.anchors.clone(),
            ))
        });
        let locate = self
            .details_icon_button(
                "details-locate",
                "MapPinIcon",
                label("details.locate"),
                FrontendAction::LocateDetails(key.to_owned()),
                px(14.),
                cx,
            )
            .child(crate::frontend::layout::anchor_probe(
                "details-locate",
                self.nav.anchors.clone(),
            ));
        let watch = watch_target.map(|target| {
            self.details_icon_button(
                "details-watch",
                "EyeIcon",
                label("history.watch.start"),
                FrontendAction::WatchProcess(json!({
                    "op": "start",
                    "pid": target.pid,
                    "createTime": target.create_time.0,
                    "name": target.name,
                })),
                px(14.),
                cx,
            )
            .child(self.watch_anchor("details-watch"))
        });
        let controls = div()
            .flex()
            .flex_col()
            .items_end()
            .gap(px(2.))
            .child(
                div()
                    .flex()
                    .gap(px(2.))
                    .child(self.details_icon_button(
                        "copy-process-details",
                        "CopyIcon",
                        label("details.copy.action"),
                        FrontendAction::CopyDetails(key.to_owned()),
                        px(14.),
                        cx,
                    ))
                    .child(self.details_icon_button(
                        "deselect-process",
                        "DismissIcon",
                        label("details.deselect"),
                        FrontendAction::Select(String::new()),
                        px(14.),
                        cx,
                    )),
            )
            .child(
                div()
                    .flex()
                    .gap(px(2.))
                    .child(locate)
                    .children(inspector)
                    .children(watch),
            );
        let head = self.details_head(
            self.details_process_icon(process, window, cx),
            selectable_ordered("details-title", model::title(process), 1),
            Some(subtitle),
            controls.into_any_element(),
        );
        let sum = |col: columns::ProcessColumn| {
            picked
                .members
                .iter()
                .filter_map(|m| col.process_metric(m))
                .reduce(|a, b| a + b)
        };
        let (cpu, memory) = (
            sum(columns::ProcessColumn::Cpu),
            sum(columns::ProcessColumn::Mem),
        );
        let prefix = if picked.group { "group" } else { "process" };
        let charts = div()
            .mt(px(16.))
            .flex()
            .gap(px(8.))
            .child(
                self.details_mini_chart(
                    "details-cpu",
                    label("common.resource.cpu"),
                    cpu.map(|v| format!("{}%", theme::cpu(v)))
                        .unwrap_or_else(|| label("format.missing")),
                    &format!("{prefix}.{key}.cpu"),
                    p.cpu,
                    Some(100.),
                    cx,
                ),
            )
            .child(
                self.details_mini_chart(
                    "details-memory",
                    label("common.resource.memory"),
                    memory
                        .map(theme::memory)
                        .unwrap_or_else(|| label("format.missing")),
                    &format!("{prefix}.{key}.mem"),
                    p.memory,
                    None,
                    cx,
                ),
            );
        // A leak alert comes first after the heading: it is why to look here.
        let leak = self.leak_card(&picked.members, cx);
        let mut body = div()
            .flex()
            .flex_col()
            .child(head)
            .children(leak)
            .child(charts);

        let hosted = self.hosted_service_list(&picked.members);
        if !hosted.is_empty() {
            body = body
                .child(self.details_section_title(tr!("details.services", count = hosted.len())))
                .child(self.details_services(&hosted, cx));
        }
        if !picked.group
            && let Some(units) = process
                .subprocess
                .as_deref()
                .map(|s| s.work_units.as_slice())
                .filter(|u| !u.is_empty())
        {
            body = body
                .child(self.details_section_title(tr!("details.tasks", count = units.len())))
                .child(self.details_tasks(units));
        }

        let sheet = self.details_sheet(key, picked, info);
        // One name width for every section, so the readings line up.
        let names = self.fact_name_width(
            [
                &sheet.process,
                &sheet.resources,
                &sheet.totals,
                &sheet.version,
            ]
            .into_iter()
            .flatten()
            .map(|fact| fact.label.as_str()),
            window,
            cx,
        );
        if !picked.group {
            body = body
                .child(self.details_section_title(label("details.section.process")))
                .child(self.details_fact_rows(sheet.process, names, cx));
        }
        body = body
            .child(self.details_section_title(label("details.section.resources")))
            .child(self.details_fact_rows(sheet.resources, names, cx))
            .child(self.details_section_title(label("details.section.totals")))
            .child(self.details_fact_rows(sheet.totals, names, cx));
        if picked.group {
            body = body
                .child(self.details_section_title(tr!(
                    "details.group.members",
                    count = picked.members.len()
                )))
                .child(self.details_members(&picked.members, cx));
        }
        if !sheet.paths.is_empty() {
            body = body.child(self.details_section_title(label("details.section.location")));
            for (index, path) in sheet.paths.iter().enumerate() {
                let id = if picked.group {
                    format!("group-path-{index}")
                } else {
                    "process-path".into()
                };
                body = body.child(
                    self.details_path_row(&id, path, &mono, cx)
                        .when(index > 0, |row| row.mt(px(4.))),
                );
            }
        }
        if let Some(command) = &sheet.command_line {
            body = body
                .child(self.details_section_title(label("details.section.commandLine")))
                .child(self.details_code("process-command", command, &mono));
        }
        if !picked.group && info.is_some_and(|info| !info.accessible) {
            body = body.child(
                div()
                    .mt(px(14.))
                    .px(px(10.))
                    .py(px(8.))
                    .flex()
                    .gap(px(8.))
                    .rounded(px(6.))
                    .bg(p.hover)
                    .text_color(p.muted)
                    .text_size(theme::font(12.))
                    .child(
                        div()
                            .flex_shrink_0()
                            .mt(px(1.))
                            .child(icon("InfoIcon", p.muted)),
                    )
                    .child(div().flex_1().min_w_0().child(label("details.noAccess"))),
            );
        }

        if !sheet.version.is_empty() {
            body = body
                .child(self.details_section_title(label("details.section.version")))
                .child(self.details_fact_rows(sheet.version, names, cx));
        }
        body.into_any_element()
    }

    /// The width of the fact names' box: the longest name on one line, at
    /// least `FACT_NAME_WIDTH` and at most `FACT_NAME_SHARE` of the content.
    fn fact_name_width<'a>(
        &self,
        names: impl IntoIterator<Item = &'a str>,
        window: &Window,
        cx: &App,
    ) -> f32 {
        type LabelStyleSig = (argus_core::i18n::Revision, u32, SharedString);
        type LabelWidthCache = (Option<LabelStyleSig>, HashMap<String, f32>);
        thread_local! {
            static LABEL_WIDTHS: RefCell<LabelWidthCache> = RefCell::new((None, HashMap::new()));
        }
        let size = theme::font(13.);
        let style_key = (
            argus_core::i18n::revision(),
            f32::from(size).to_bits(),
            cx.theme().font_family.clone(),
        );
        let widest = LABEL_WIDTHS.with(|cache| {
            let mut cache = cache.borrow_mut();
            if cache.0.as_ref() != Some(&style_key) {
                cache.0 = Some(style_key);
                cache.1.clear();
            }
            names
                .into_iter()
                .map(|name| {
                    if let Some(&width) = cache.1.get(name) {
                        return width;
                    }
                    let width = f32::from(theme::text_width(name, size, window, cx)).ceil() + 1.;
                    if cache.1.len() >= 128 {
                        cache.1.clear();
                    }
                    cache.1.insert(name.to_owned(), width);
                    width
                })
                .fold(0., f32::max)
        });
        let content = self.details_display_width(window) - 32. - scrollbar::SIZE;
        widest.clamp(
            FACT_NAME_WIDTH,
            (content * FACT_NAME_SHARE).max(FACT_NAME_WIDTH),
        )
    }

    /// Facts as the pane shows them: name and value in two columns.
    fn details_fact_rows(&self, facts: Vec<Fact>, names: f32, cx: &Context<Self>) -> AnyElement {
        let p = self.nav.palette;
        let rows = facts
            .into_iter()
            .map(|fact| {
                let mut below = Vec::new();
                let value = match fact.look {
                    Look::Plain => fact.text.into_any_element(),
                    Look::Selectable(id) => selectable(id, fact.text),
                    Look::Faint => div()
                        .text_color(p.faint)
                        .child(fact.text)
                        .into_any_element(),
                    Look::Alert => div().text_color(p.io).child(fact.text).into_any_element(),
                    Look::Hinted(id, tip) => div()
                        .id(SharedString::from(id))
                        .child(fact.text)
                        .tooltip(move |window, cx| widgets::tooltip(tip.clone(), window, cx))
                        .into_any_element(),
                    Look::Link(key) => {
                        let accent = p.accent;
                        Button::new("details-parent")
                            .justify_start()
                            .line_height(relative(1.4))
                            .text_color(accent)
                            .hover(|style| style.underline())
                            .child(fact.text)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.act(FrontendAction::Select(key.clone()), window, cx)
                            }))
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .into_any_element()
                    }
                    Look::Cores(cores) => {
                        if let Some((layout, shown)) = &cores.strip {
                            let strip = crate::frontend::cores::strip(layout, shown, p);
                            below.push(strip.h(px(10.)).into_any_element());
                        }
                        if let Some(args) = cores.choose {
                            below.push(self.choose_cores_link(args, cx));
                        }
                        selectable(cores.id, fact.text)
                    }
                };
                let value = match fact.quiet {
                    // Wrapped as a whole after the reading when the pane is narrow.
                    Some(quiet) => div()
                        .flex()
                        .flex_wrap()
                        .child(value)
                        .child(div().text_color(p.faint).child(quiet))
                        .into_any_element(),
                    None => value,
                };
                let value = if below.is_empty() {
                    value
                } else {
                    div()
                        .flex()
                        .flex_col()
                        .items_start()
                        .gap(px(5.))
                        .child(value)
                        .children(below)
                        .into_any_element()
                };
                (fact.label, value)
            })
            .collect();
        self.details_facts(rows, names)
    }

    /// Opens the core picker for the process of `args`, as its menu does.
    fn choose_cores_link(&self, args: Value, cx: &Context<Self>) -> AnyElement {
        div()
            .relative()
            .child(
                Button::new("details-choose-cores")
                    .justify_start()
                    .line_height(relative(1.4))
                    .text_color(self.nav.palette.accent)
                    .hover(|style| style.underline())
                    .child(label("processes.cores.choose"))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let open = FrontendAction::Dialog("corePicker".into(), args.clone());
                        this.act(open, window, cx)
                    }))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()),
            )
            .child(crate::frontend::layout::anchor_probe(
                "details-choose-cores",
                self.nav.anchors.clone(),
            ))
            .into_any_element()
    }

    /// Why a process shows no disk reading, of `requests` or of bytes.
    pub(in crate::frontend) fn missing_disk_hint(&self, requests: bool) -> String {
        use argus_service::ServiceState;
        let processes = self.snapshot.as_ref().map_or(&[][..], |s| &s.processes);
        let bytes = processes.iter().any(|p| {
            p.disk_read.is_some()
                || p.disk_write.is_some()
                || p.extra
                    .as_ref()
                    .is_some_and(|e| e.disk_read_total.is_some())
        });
        let ops_total = processes.iter().any(|p| {
            p.extra
                .as_ref()
                .is_some_and(|e| e.disk_read_ops_total.is_some())
        });
        let info = &self.held.info;
        let reason = match self.held.privilege.get() {
            // A privileged service from before requests were reported.
            _ if requests && bytes && !ops_total => "requests",
            _ if bytes => "pending",
            None => "unavailable",
            _ if info.elevated => "unavailable",
            Some(service) if service.state == ServiceState::NotInstalled => "enable",
            Some(service) => {
                // A version that is not known is not taken for another one.
                let version = service.version.as_deref().unwrap_or_default();
                let app = info.version.as_str();
                if service.incompatible
                    || (!version.is_empty() && !app.is_empty() && version != app)
                {
                    "update"
                } else if service.state == ServiceState::Stopped && service.authorized {
                    "start"
                } else {
                    "service"
                }
            }
        };
        label(&format!("processes.diskUnavailable.{reason}"))
    }

    fn network_rate(&self, bytes_per_second: f64) -> String {
        if self.prefs.get::<String>("netUnit", "bytes".into()) == "bits" {
            bit_rate(bytes_per_second)
        } else {
            byte_rate(bytes_per_second)
        }
    }

    fn details_services(
        &self,
        hosted: &[&argus_core::services::ServiceInfo],
        cx: &Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let mut list = div().flex().flex_col().gap(px(2.));
        for service in hosted {
            let name = service.name.clone();
            let display = service.display_name.clone();
            let tip = service
                .description
                .as_deref()
                .filter(|d| !d.is_empty())
                .map(str::to_owned)
                .unwrap_or_else(|| display.clone());
            let target = name.clone();
            list = list.child(
                Button::new(SharedString::from(format!("hosted-service-{name}")))
                    .w_full()
                    .justify_start()
                    .items_baseline()
                    .gap(px(8.))
                    .px(px(8.))
                    .py(px(4.))
                    .rounded(px(4.))
                    .line_height(relative(1.4))
                    .hover(move |style| style.bg(p.hover))
                    .accessibility_label(display.clone())
                    .tooltip(move |window, cx| widgets::tooltip(tip.clone(), window, cx))
                    .child(div().min_w_0().overflow_hidden().child(display))
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_size(theme::font(12.))
                            .text_color(p.faint)
                            .child(name),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.act(FrontendAction::GoToService(target.clone()), window, cx)
                    }))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()),
            );
        }
        list.into_any_element()
    }

    fn details_tasks(&self, units: &[argus_core::WorkUnit]) -> AnyElement {
        let p = self.nav.palette;
        let mut list = div().flex().flex_col().gap(px(2.));
        for unit in units {
            list = list.child(
                div()
                    .w_full()
                    .px(px(8.))
                    .py(px(3.))
                    .rounded(px(4.))
                    .text_size(theme::font(13.))
                    .line_height(relative(1.4))
                    .text_color(p.ink)
                    .child(unit.title.to_string()),
            );
        }
        list.into_any_element()
    }

    /// An app group's processes, busiest first; a click opens one on its own.
    fn details_members(
        &self,
        members: &[&argus_core::ProcessRow],
        cx: &Context<Self>,
    ) -> AnyElement {
        const MAX_SHOWN: usize = 50;
        let p = self.nav.palette;
        let cmp = |a: &&argus_core::ProcessRow, b: &&argus_core::ProcessRow| {
            b.cpu
                .total_cmp(&a.cpu)
                .then_with(|| b.private_ws.cmp(&a.private_ws))
                .then_with(|| a.pid.cmp(&b.pid))
                .then_with(|| a.create_time.cmp(&b.create_time))
        };
        let total = members.len();
        let mut sorted = members.to_vec();
        if sorted.len() > MAX_SHOWN {
            sorted.select_nth_unstable_by(MAX_SHOWN, cmp);
            sorted.truncate(MAX_SHOWN);
        }
        sorted.sort_by(cmp);
        let mut list = div().flex().flex_col().gap(px(2.)).font_features(tabular());
        for member in sorted {
            let pid = member.pid;
            let pid_text = format!("{} {pid}", label("processes.column.pid.label"));
            let sub = model::subprocess_label(member);
            let open_tip = tr!("details.group.open", pid = pid);
            let tip = match &sub {
                Some(sub) => format!("{sub} · {open_tip}"),
                None => open_tip,
            };
            let target = json!({"pid": pid, "createTime": member.create_time.0});
            let lead = match sub {
                Some(sub) => div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_baseline()
                    .gap(px(6.))
                    .child(div().flex_1().min_w_0().truncate().child(sub))
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_size(theme::font(12.))
                            .text_color(p.faint)
                            .child(pid_text),
                    ),
                None => div().flex_1().min_w_0().overflow_hidden().child(pid_text),
            };
            list = list.child(
                Button::new(SharedString::from(format!(
                    "group-member-{}",
                    model::identity(member)
                )))
                .w_full()
                .justify_start()
                .items_baseline()
                .gap(px(8.))
                .px(px(8.))
                .py(px(4.))
                .rounded(px(4.))
                .line_height(relative(1.4))
                .hover(move |style| style.bg(p.hover))
                .accessibility_label(tip.clone())
                .tooltip(move |window, cx| widgets::tooltip(tip.clone(), window, cx))
                .child(lead)
                .child(
                    div()
                        .w(px(56.))
                        .flex_shrink_0()
                        .flex()
                        .justify_end()
                        .text_color(p.muted)
                        .child(
                            columns::ProcessColumn::Cpu
                                .process_metric(member)
                                .map(|v| format!("{}%", theme::cpu(v)))
                                .unwrap_or_else(|| label("format.missing")),
                        ),
                )
                .child(
                    div()
                        .w(px(72.))
                        .flex_shrink_0()
                        .flex()
                        .justify_end()
                        .text_color(p.muted)
                        .child(theme::memory(member.private_ws as f64)),
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.act(FrontendAction::RevealProcess(target.clone()), window, cx)
                }))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()),
            );
        }
        if total > MAX_SHOWN {
            list = list.child(
                div()
                    .px(px(8.))
                    .py(px(4.))
                    .text_size(theme::font(12.))
                    .text_color(p.faint)
                    .child(theme::counted(
                        "history.table.rest",
                        (total - MAX_SHOWN) as u64,
                        &[],
                    )),
            );
        }
        list.into_any_element()
    }

    /// The bar under the details: ending what the pane shows (`end`), and
    /// its process tree (`tree`) for a single process.
    fn details_actions(
        &self,
        picked: &Picked<'_>,
        end: FrontendAction,
        tree: Option<FrontendAction>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        if picked.process.is_none() {
            return div().into_any_element();
        }
        let shell = crate::frontend::menus::desktop_shell_member(
            &picked.members,
            self.held.desktop_shell.get(),
        );
        let danger = p.danger;
        let on_danger = cx.theme().danger_foreground;
        let control_hover = design_color("control-hover", cx);
        let action_button = |id: &'static str, name: String, action: FrontendAction| {
            Button::new(id)
                .disabled(picked.members.iter().any(|member| member.create_time.0 < 0))
                .line_height(theme::line_height())
                .flex_1()
                .min_w_0()
                .h(px(32.))
                .px(px(12.))
                .rounded(px(4.))
                .border_1()
                .accessibility_label(name.clone())
                .child(div().truncate().child(name))
                .on_click(
                    cx.listener(move |this, _, window, cx| this.act(action.clone(), window, cx)),
                )
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        };
        let mut row = div()
            .flex_shrink_0()
            .flex()
            .gap(px(8.))
            .px(px(16.))
            .py(px(12.))
            .border_t_1()
            .border_color(p.stroke)
            .when_some(shell, |row, shell| {
                row.child(
                    action_button(
                        "details-restart-explorer",
                        label("tasks.explorer.restart"),
                        FrontendAction::Dialog("restartExplorer".into(), json!(shell)),
                    )
                    .border_color(p.stroke)
                    .bg(p.control)
                    .text_color(p.ink)
                    .hover(move |style| style.bg(control_hover)),
                )
            })
            .when(shell.is_none(), |row| {
                row.child(
                    action_button(
                        "details-end",
                        label(if picked.group {
                            "actions.endAll"
                        } else {
                            "common.endProcess"
                        }),
                        end,
                    )
                    .border_color(danger.opacity(0.))
                    .bg(danger)
                    .text_color(on_danger)
                    .hover(move |style| {
                        style.bg(Hsla {
                            l: (danger.l * 1.08).min(1.),
                            ..danger
                        })
                    }),
                )
            });
        if let Some(tree) = tree.filter(|_| shell.is_none()) {
            row = row.child(
                action_button("details-end-tree", label("common.endProcessTree"), tree)
                    .border_color(p.stroke)
                    .bg(p.control)
                    .text_color(p.ink)
                    .hover(move |style| style.bg(control_hover)),
            );
        }
        row.into_any_element()
    }

    fn details_exited(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.nav.palette;
        let glyph = icon("InfoIcon", p.ink)
            .w(px(32.))
            .h(px(32.))
            .into_any_element();
        let close = self.details_icon_button(
            "deselect-exited",
            "DismissIcon",
            label("common.close"),
            FrontendAction::Select(String::new()),
            px(14.),
            cx,
        );
        self.details_head(
            glyph,
            label("details.exited.title"),
            None,
            close.into_any_element(),
        )
        .items_center()
        .into_any_element()
    }

    /// Icon, wrapping title and subtitle, and the controls on the right.
    fn details_head(
        &self,
        glyph: AnyElement,
        title: impl IntoElement,
        subtitle: Option<Div>,
        controls: AnyElement,
    ) -> Div {
        div()
            .flex()
            .items_start()
            .gap(px(12.))
            .child(div().size(px(32.)).flex_shrink_0().child(glyph))
            .child(details_head_text(title, subtitle))
            .child(controls)
    }

    pub(in crate::frontend) fn details_process_icon(
        &self,
        process: &argus_core::ProcessRow,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let size = px(32.);
        let picture = self.process_picture(process, 32. * window.scale_factor());
        if let Some(id) = picture.id
            && let Some(image) = self.process_image(id)
        {
            return img(image).size(size).into_any_element();
        }
        icon(
            picture.glyph.unwrap_or(if process.path.is_none() {
                "KernelIcon"
            } else {
                "AppIcon"
            }),
            design_color("glyph-stroke", cx),
        )
        .w(size)
        .h(size)
        .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn details_mini_chart(
        &self,
        id: &str,
        title: String,
        value: String,
        key: &str,
        color: Hsla,
        maximum: Option<f64>,
        cx: &mut Context<Self>,
    ) -> Div {
        let p = self.nav.palette;
        // The card is the matte for the curve and the figures painted above it.
        let chart = self.chart(id, &[(key, color)], maximum, px(36.), false, cx);
        div()
            .relative()
            .flex_1()
            .min_w_0()
            .h(px(74.))
            .px(px(10.))
            .py(px(8.))
            .border_1()
            .border_color(p.stroke)
            .rounded(px(6.))
            .bg(p.chart_surface)
            .child(
                div()
                    .absolute()
                    .top(px(33.))
                    .left(px(1.))
                    .right(px(1.))
                    .child(chart),
            )
            .child(
                div()
                    .text_size(theme::font(12.))
                    .text_color(p.muted)
                    .child(title),
            )
            .child(
                div()
                    .font_family(theme::display_font())
                    .text_size(theme::font(18.))
                    .font_features(tabular())
                    .child(value),
            )
    }

    fn details_section_title(&self, title: String) -> AnyElement {
        use crate::frontend::plain::{PlainStyled as _, plain};
        let mut row = plain()
            .text_size(theme::font(12.))
            .font_weight(theme::LABEL_WEIGHT)
            .text_color(self.nav.palette.muted);
        row.plain_style().margin.top = Some(px(20.).into());
        row.plain_style().margin.bottom = Some(px(6.).into());
        row.child(title).into_any_element()
    }

    /// Name and value pairs in two columns.
    fn details_facts(&self, rows: Vec<(String, AnyElement)>, names: f32) -> AnyElement {
        use crate::frontend::plain::{PlainStyled as _, plain};
        let p = self.nav.palette;
        let tabular_features = tabular();
        let mut list = plain().flex().gap(px(5.));
        list.plain_style().flex_direction = Some(FlexDirection::Column);
        for (name, value) in rows {
            let mut row = plain().flex().gap(px(12.));
            row.plain_style().align_items = Some(AlignItems::FlexStart);
            let label_box = plain()
                .w(px(names))
                .flex_shrink_0()
                .text_color(p.muted)
                .child(name);
            let mut value_box = plain().flex_1().min_w_0();
            value_box.text_style().font_features = Some(tabular_features.clone());
            list = list.child(row.child(label_box).child(value_box.child(value)));
        }
        list.into_any_element()
    }

    /// Monospaced, selectable text in a box: a path or a command line.
    fn details_code(&self, id: &str, value: &str, mono: &SharedString) -> Div {
        let p = self.nav.palette;
        div()
            .flex_1()
            .min_w_0()
            .px(px(10.))
            .py(px(8.))
            .border_1()
            .border_color(p.stroke)
            .rounded(px(6.))
            .bg(p.layer)
            .font_family(mono.clone())
            .text_size(theme::font(12.))
            .line_height(relative(1.5))
            .child(selectable(id, value))
    }

    fn details_path_row(
        &self,
        id: &str,
        path: &str,
        mono: &SharedString,
        cx: &Context<Self>,
    ) -> Div {
        div()
            .flex()
            .items_start()
            .gap(px(4.))
            .child(self.details_code(id, path, mono))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(self.details_icon_button(
                        format!("{id}-reveal"),
                        "FolderIcon",
                        label("common.openFileLocation"),
                        FrontendAction::Invoke(crate::app_command::UiCommand::RevealInExplorer {
                            path: path.to_owned(),
                        }),
                        px(14.),
                        cx,
                    ))
                    .child(self.details_icon_button(
                        format!("{id}-copy"),
                        "CopyIcon",
                        label("common.copyPath"),
                        FrontendAction::Copy(path.into(), "actions.copyWhat.path"),
                        px(14.),
                        cx,
                    )),
            )
    }

    /// A small ghost button holding only a glyph, named by its tooltip.
    fn details_icon_button(
        &self,
        id: impl Into<SharedString>,
        glyph: &str,
        name: String,
        action: FrontendAction,
        glyph_size: Pixels,
        cx: &Context<Self>,
    ) -> Button {
        let p = self.nav.palette;
        let tip = name.clone();
        Button::new(id.into())
            .size(px(24.))
            .flex_shrink_0()
            .rounded(px(4.))
            .text_color(p.ink)
            .hover(move |style| style.bg(p.hover))
            .accessibility_label(name)
            .tooltip(move |window, cx| widgets::tooltip(tip.clone(), window, cx))
            .child(icon(glyph, p.ink).w(glyph_size).h(glyph_size))
            .on_click(cx.listener(move |this, _, window, cx| this.act(action.clone(), window, cx)))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
    }

    fn overview_view(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.nav.palette;
        let parts = self.overview_parts();
        let visible = self.prefs.get("overviewHardwareVisible", true);
        let copied = std::iter::once(label("details.overview.title"))
            .chain(parts.iter().map(|part| {
                let line = tr!(
                    "details.overview.copyPart",
                    kind = &part.kind,
                    name = &part.name
                );
                if part.detail.is_empty() {
                    line
                } else {
                    format!("{line}\n{}", part.detail)
                }
            }))
            .collect::<Vec<_>>()
            .join("\n\n");
        let visibility = label(if visible {
            "details.overview.hide"
        } else {
            "details.overview.show"
        });
        let controls = div()
            .flex()
            .gap(px(2.))
            .child(
                self.details_icon_button(
                    "overview-copy",
                    "CopyIcon",
                    label("details.overview.copy"),
                    FrontendAction::Copy(copied, "details.overview.copyWhat"),
                    px(16.),
                    cx,
                )
                .disabled(parts.is_empty()),
            )
            .child(self.details_icon_button(
                "overview-visibility",
                if visible { "EyeIcon" } else { "EyeOffIcon" },
                visibility,
                FrontendAction::Preference("overviewHardwareVisible".into(), json!(!visible)),
                px(16.),
                cx,
            ))
            .into_any_element();
        let head = self
            .details_head(
                icon("ComputerIcon", p.ink)
                    .w(px(32.))
                    .h(px(32.))
                    .into_any_element(),
                label("details.overview.title"),
                None,
                controls,
            )
            .items_center();
        let accent = p.accent;
        let tip = |glyph: &str, content: AnyElement| {
            div()
                .flex()
                .items_start()
                .gap(px(8.))
                .child(
                    div()
                        .w(px(14.))
                        .flex_shrink_0()
                        .mt(px(2.))
                        .child(icon(glyph, accent).w(px(14.)).h(px(14.))),
                )
                .child(div().flex_1().min_w_0().child(content))
        };
        let mut body = div().flex().flex_col().child(head);
        // The tips show until closed, then stay away for good.
        if !self.prefs.get(TIPS_DISMISSED, false) {
            let name = label("details.overview.tipsDismiss");
            let tip_name = name.clone();
            let close = SharedString::from("overview-tips-close");
            let anchors = self.nav.anchors.clone();
            let anchor = close.clone();
            let heading = div()
                .flex()
                .items_center()
                .h(px(TIP_HEADING_HEIGHT))
                .pl(px(12.))
                .pr(px(TIP_CLOSE_INSET))
                .gap(px(8.))
                .child(
                    div()
                        .w(px(14.))
                        .flex_shrink_0()
                        .child(icon("TipIcon", accent).w(px(14.)).h(px(14.))),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .font_weight(theme::LABEL_WEIGHT)
                        .child(label("details.overview.tips")),
                )
                .child(
                    Button::new(close)
                        .relative()
                        .size(px(24.))
                        .flex_shrink_0()
                        .rounded(px(4.))
                        .hover(move |style| style.bg(p.hover))
                        .active(move |style| style.bg(p.press))
                        .accessibility_label(name)
                        .tooltip(move |window, cx| widgets::tooltip(tip_name.clone(), window, cx))
                        .child(icon("DismissIcon", p.muted).w(px(14.)).h(px(14.)))
                        // Where tests press it (`clickAnchor`).
                        .when(self.options.test, |button| {
                            button.child(
                                canvas(
                                    move |bounds, _, _| {
                                        anchors.borrow_mut().insert(anchor.clone(), bounds);
                                    },
                                    |_, _, _, _| {},
                                )
                                .absolute()
                                .inset_0(),
                            )
                        })
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.act(
                                FrontendAction::Preference(TIPS_DISMISSED.into(), json!(true)),
                                window,
                                cx,
                            )
                        }))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()),
                );
            body = body.child(
                div()
                    .mt(px(16.))
                    .flex()
                    .flex_col()
                    .border_1()
                    .border_dashed()
                    .border_color(design_color("stroke-strong", cx))
                    .rounded(px(6.))
                    .text_color(p.muted)
                    .text_size(theme::font(TIP_SIZE))
                    .line_height(relative(TIP_LINE_HEIGHT))
                    .child(heading)
                    .child(
                        div()
                            .px(px(12.))
                            .pb(px(10.))
                            .flex()
                            .flex_col()
                            .gap(px(6.))
                            .child(tip(
                                "PointerIcon",
                                label("details.overview.selectTip").into_any_element(),
                            ))
                            .child(tip("PanelIcon", self.overview_close_tip())),
                    ),
            );
        }
        if visible {
            let ink = p.ink;
            let mut list = div().mt(px(16.)).flex().flex_col().gap(px(4.));
            for part in parts {
                let device = part.device.clone();
                list = list.child(
                    Button::new(SharedString::from(format!("overview-{}", part.device)))
                        .w_full()
                        .items_start()
                        .justify_start()
                        .gap(px(12.))
                        .p(px(8.))
                        .rounded(px(6.))
                        .line_height(relative(1.4))
                        .hover(move |style| style.bg(p.hover))
                        .accessibility_label(part.name.clone())
                        .child(
                            div()
                                .size(px(32.))
                                .flex_shrink_0()
                                .rounded(px(8.))
                                .bg(part.color.opacity(0.14))
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(icon(part.glyph, mix(part.color, ink, 0.75))),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(1.))
                                .child(
                                    div()
                                        .text_size(theme::font(11.))
                                        .text_color(p.muted)
                                        .child(part.kind),
                                )
                                .child(div().font_weight(FontWeight::MEDIUM).child(part.name))
                                .when(!part.detail.is_empty(), |text| {
                                    text.child(
                                        div()
                                            .text_size(theme::font(12.))
                                            .text_color(p.muted)
                                            .font_features(tabular())
                                            .child(part.detail),
                                    )
                                }),
                        )
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.act(FrontendAction::Device(device.clone()), window, cx)
                        }))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()),
                );
            }
            body = body.child(list);
        }
        body.into_any_element()
    }

    /// The second tip, with the toolbar's panel button rendered inline inside
    /// the sentence.
    fn overview_close_tip(&self) -> AnyElement {
        let p = self.nav.palette;
        const MARK: char = '\u{FFFC}';
        let key = div()
            .w(px(KEY_WIDTH))
            .h(px(KEY_HEIGHT))
            .flex()
            .items_center()
            .justify_center()
            .border_1()
            .border_color(p.stroke)
            .rounded(px(4.))
            .bg(p.control)
            .child(icon("PanelIcon", p.ink).w(px(KEY_GLYPH)).h(px(KEY_GLYPH)));
        inline::inline_text(
            tr!("details.overview.closeTip", icon = MARK),
            vec![inline::part(
                MARK,
                key,
                px(KEY_MARGIN),
                inline::Align::Baseline {
                    baseline: px(KEY_BASELINE),
                    drop: px(KEY_DROP),
                },
            )],
        )
        .into_any_element()
    }

    /// This computer's parts, each a way to its view on the performance page
    ///.
    /// Whether a new sample changes what the details pane shows. A picked
    /// process shows its readings; the overview of the machine changes only
    /// when a part of it does, and is otherwise left as drawn.
    pub(in crate::frontend) fn details_follow_sample(&self) -> bool {
        if !self.details_shown() {
            return false;
        }
        use std::hash::{Hash, Hasher};
        if self
            .details_target()
            .and_then(|key| self.details_pick(key))
            .is_some()
        {
            return true;
        }
        let mut digest = std::collections::hash_map::DefaultHasher::new();
        for part in self.overview_parts() {
            (&part.device, &part.kind, &part.name, &part.detail).hash(&mut digest);
        }
        let digest = Some(digest.finish());
        self.process.overview_seen.replace(digest) != digest
    }

    fn overview_parts(&self) -> Vec<Part> {
        let Some(snapshot) = self.snapshot.as_ref() else {
            return Vec::new();
        };
        let p = self.nav.palette;
        let hw = &snapshot.hardware;
        let cpu = &hw.cpu;
        let memory = &hw.memory;
        let mut cores = tr!("details.overview.cores", count = cpu.cores as u64);
        let performance = cpu.performance_cores as u64;
        let efficiency = cpu.efficiency_cores as u64;
        let low_power = cpu.low_power_cores as u64;
        if performance > 0 {
            cores.push_str(&match (efficiency > 0, low_power > 0) {
                (true, true) => tr!(
                    "details.overview.hybridLp",
                    performance = performance,
                    efficiency = efficiency,
                    lowPower = low_power
                ),
                (false, true) => tr!(
                    "details.overview.hybridLpOnly",
                    performance = performance,
                    lowPower = low_power
                ),
                _ => tr!(
                    "details.overview.hybrid",
                    performance = performance,
                    efficiency = efficiency
                ),
            });
        }
        let installed = if memory.installed > 0 {
            memory.installed as f64
        } else {
            snapshot.system.mem_total as f64
        };
        let mut parts = vec![
            Part {
                device: "cpu".into(),
                glyph: "ChipIcon",
                color: p.cpu,
                kind: label("details.overview.cpu"),
                name: cpu.name.clone(),
                detail: joined([
                    cores,
                    tr!("details.overview.threads", count = cpu.logical as u64),
                    if cpu.base_mhz > 0 {
                        tr!(
                            "details.overview.base",
                            speed = crate::regional::number!(
                                "{:.2} GHz",
                                f64::from(cpu.base_mhz) / 1000.
                            )
                        )
                    } else {
                        String::new()
                    },
                ]),
            },
            Part {
                device: "memory".into(),
                glyph: "MemoryIcon",
                color: p.memory,
                kind: label("common.resource.memory"),
                name: joined_with(
                    " ",
                    [
                        ByteUnit::current().figure(installed, GIGA, 0),
                        memory.kind.as_deref().unwrap_or_default().into(),
                    ],
                ),
                detail: joined([
                    if memory.speed.unwrap_or(0) > 0 {
                        format!("{} MT/s", memory.speed.unwrap_or(0))
                    } else {
                        String::new()
                    },
                    if memory.slots_total > 0 {
                        tr!(
                            "details.overview.slots",
                            used = memory.slots_used,
                            total = memory.slots_total
                        )
                    } else {
                        String::new()
                    },
                    match memory.form_factor.as_deref().unwrap_or_default() {
                        "onboard" => label("performance.memory.onboard"),
                        other => other.into(),
                    },
                ]),
            },
        ];
        for disk in &hw.disks {
            let info = &disk.info;
            let size = info.size as f64;
            parts.push(Part {
                device: format!("disk:{}", info.index),
                glyph: "DiskIcon",
                color: p.io,
                kind: label("details.overview.disk"),
                name: if info.model.is_empty() {
                    tr!("performance.disk.title", index = info.index)
                } else {
                    info.model.clone()
                },
                detail: joined([
                    if size > 0. {
                        capacity(size)
                    } else {
                        String::new()
                    },
                    disk_kind(info),
                    info.volumes.join(" "),
                ]),
            });
        }
        for nic in &hw.nics {
            let info = &nic.info;
            if info.kind == "virtual" {
                continue;
            }
            let (name, description) = (&info.name, &info.description);
            parts.push(Part {
                device: format!("nic:{}", info.id),
                glyph: "NetworkIcon",
                color: p.network,
                kind: label(&format!("performance.network.kind.{}", info.kind)),
                name: if description.is_empty() {
                    name.clone()
                } else {
                    description.clone()
                },
                detail: joined([
                    if name != description {
                        name.clone()
                    } else {
                        String::new()
                    },
                    if info.link_speed > 0 {
                        link_speed(info.link_speed as f64)
                    } else {
                        String::new()
                    },
                ]),
            });
        }
        for gpu in &hw.gpus {
            let info = &gpu.info;
            let dedicated = info.dedicated_total as f64;
            parts.push(Part {
                device: format!("gpu:{}", info.id),
                glyph: "GpuIcon",
                color: p.gpu,
                kind: label("details.overview.gpu"),
                name: info.name.clone(),
                detail: if dedicated > 0. {
                    tr!(
                        "details.overview.vram",
                        size = ByteUnit::current().figure(dedicated, GIGA, 1)
                    )
                } else {
                    label("details.overview.sharedMemory")
                },
            });
        }
        for (index, npu) in hw.npus.iter().enumerate() {
            parts.push(Part {
                device: format!("npu:{}", npu.id),
                glyph: "CpuIcon",
                color: p.npu,
                kind: format!("{} {index}", label("common.resource.npu")),
                name: npu.name.clone(),
                detail: String::new(),
            });
        }
        for battery in &hw.batteries {
            let info = &battery.info;
            let designed = f64::from(info.designed_capacity.unwrap_or(0));
            let full = f64::from(info.full_capacity.unwrap_or(0));
            let name = joined([info.manufacturer.clone(), info.name.clone()]);
            parts.push(Part {
                device: format!("bat:{}", info.id),
                glyph: "BatteryIcon",
                color: p.battery,
                kind: label("details.overview.battery"),
                name: if name.is_empty() {
                    label("details.overview.battery")
                } else {
                    name
                },
                detail: joined([
                    if designed > 0. {
                        tr!(
                            "details.overview.designed",
                            capacity =
                                crate::regional::number!("{:.0} Wh", (designed / 1000.).round())
                        )
                    } else {
                        String::new()
                    },
                    if designed > 0. && full > 0. {
                        tr!(
                            "details.overview.health",
                            percent = (full / designed * 100.).round()
                        )
                    } else {
                        String::new()
                    },
                ]),
            });
        }
        parts
    }
}

/// Wrapping title and subtitle column, keeping text selection inside the header.
fn details_head_text(title: impl IntoElement, subtitle: Option<Div>) -> AnyElement {
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .child(
            div()
                .font_family(theme::display_font())
                .text_size(theme::font(18.))
                .font_weight(theme::LABEL_WEIGHT)
                .line_height(relative(1.25))
                .child(title),
        )
        .children(subtitle.map(|subtitle| subtitle.flex().flex_col()))
        .contain_text_selection("details-head-text")
        .into_any_element()
}

/// Process name and optional publisher lines under the details heading.
fn details_process_subtitle(name: String, company: Option<&str>, muted: Hsla) -> Div {
    let mut subtitle =
        div()
            .mt(px(2.))
            .text_color(muted)
            .child(selectable_ordered("details-name", name, 2));
    if let Some(company) = company {
        subtitle = subtitle.child(selectable_ordered("details-company", company, 3));
    }
    subtitle
}

/// Selectable plain text with a stable identity.
fn selectable(id: &str, value: impl ToString) -> AnyElement {
    selectable_ordered(id, value, 0)
}

/// Selectable plain text with an explicit reading order inside a contained region.
fn selectable_ordered(id: &str, value: impl ToString, order: u64) -> AnyElement {
    SelectableText::new(
        ElementId::Name(SharedString::from(id.to_owned())),
        value.to_string(),
    )
    .document_order(order)
    .into_any_element()
}

/// The parts that are known, in a line: "a · b".
fn joined(items: impl IntoIterator<Item = String>) -> String {
    joined_with(" · ", items)
}

fn joined_with(separator: &str, items: impl IntoIterator<Item = String>) -> String {
    items
        .into_iter()
        .filter(|item| !item.is_empty())
        .collect::<Vec<_>>()
        .join(separator)
}

/// Mixes `amount` of `color` with the rest of `other` (CSS `color-mix` in sRGB).
fn mix(color: Hsla, other: Hsla, amount: f32) -> Hsla {
    let (a, b) = (color.to_rgb(), other.to_rgb());
    let channel = |x: f32, y: f32| x * amount + y * (1. - amount);
    Rgba {
        r: channel(a.r, b.r),
        g: channel(a.g, b.g),
        b: channel(a.b, b.b),
        a: channel(a.a, b.a),
    }
    .into()
}

/// A theme color the native palette does not carry.
fn design_color(key: &str, cx: &App) -> Hsla {
    let design = theme::design();
    let mode = if cx.theme().mode == ThemeMode::Dark {
        "dark"
    } else {
        "light"
    };
    theme::parse_color(
        design[mode][key]
            .as_str()
            .or_else(|| design["light"][key].as_str())
            .expect("theme color"),
    )
}

fn tabular() -> FontFeatures {
    FontFeatures(Arc::new(vec![("tnum".into(), 1)]))
}

/// CPU time as h:mm:ss.
pub(in crate::frontend) fn cpu_time(milliseconds: f64) -> String {
    let seconds = (milliseconds.max(0.) / 1000.) as u64;
    format!(
        "{}:{:02}:{:02}",
        seconds / 3600,
        seconds % 3600 / 60,
        seconds % 60
    )
}

/// Date and time in Windows regional format; a zero start is system startup.
pub(in crate::frontend) fn date_time(unix_ms: f64) -> String {
    if unix_ms <= 0. || !unix_ms.is_finite() {
        return label("format.sinceBoot");
    }
    time::OffsetDateTime::from_unix_timestamp((unix_ms / 1000.).floor() as i64)
        .ok()
        .and_then(crate::regional::local_time)
        .map_or_else(|| label("format.missing"), crate::regional::date_time)
}

/// A drive's capacity in the chosen byte units.
fn capacity(bytes: f64) -> String {
    ByteUnit::current().capacity(bytes)
}

#[cfg(test)]
mod tests {
    // Named imports keep the glob-imported GPUI `test` macro out of scope.
    use super::{
        bit_rate, byte_rate, capacity, cpu_time, details_head_text, details_process_subtitle,
        group_filters_to_clear, joined, link_speed, selectable, selectable_ordered,
    };
    use crate::regional;
    use gpui_kit::base::{TextSelection, TextSelectionLayer};
    use gpui_kit::gpui::{
        AppContext as _, Bounds, Context, Hsla, IntoElement, Modifiers, MouseButton,
        ParentElement as _, Pixels, Render, Styled as _, VisualTestContext, Window, WindowHandle,
        canvas, div, point, px,
    };
    use gpui_test::TestAppContext;
    use std::cell::RefCell;
    use std::rc::Rc;

    const MB: f64 = 1_048_576.;
    const GB: f64 = 1_073_741_824.;

    #[test]
    fn rates_match_the_table_formats() {
        assert_eq!(byte_rate(0.), "0 KB/s");
        assert_eq!(byte_rate(10.), "1 KB/s");
        assert_eq!(byte_rate(3. * MB), regional::numeric("3.0 MB/s".into()));
        assert_eq!(bit_rate(0.), "0 Kbps");
        assert_eq!(bit_rate(1000.), regional::numeric("8.0 Kbps".into()));
        assert_eq!(bit_rate(1e6), regional::numeric("8.00 Mbps".into()));
    }

    #[test]
    fn cpu_time_counts_whole_hours() {
        assert_eq!(cpu_time(0.), "0:00:00");
        assert_eq!(cpu_time(343_806.9), "0:05:43");
        assert_eq!(cpu_time(90_061_000.), "25:01:01");
    }

    #[test]
    fn hardware_strings_follow_windows_units() {
        assert_eq!(capacity(2e12), regional::numeric("1.8 TB".into()));
        assert_eq!(capacity(512. * GB), "512 GB");
        assert_eq!(link_speed(1.201e9), regional::numeric("1.2 Gbps".into()));
        assert_eq!(link_speed(1e9), "1 Gbps");
        assert_eq!(link_speed(1e8), "100 Mbps");
        assert_eq!(joined(["a".into(), String::new(), "b".into()]), "a · b");
    }

    #[derive(Default)]
    struct HeadBounds {
        head: Option<Bounds<Pixels>>,
        pid: Option<Bounds<Pixels>>,
    }

    struct HeaderSelectionView {
        bounds: Rc<RefCell<HeadBounds>>,
    }

    impl Render for HeaderSelectionView {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let head_bounds = self.bounds.clone();
            let pid_bounds = self.bounds.clone();
            let subtitle = details_process_subtitle(
                "argus-taskmgr-ui.exe".into(),
                Some("Argus contributors"),
                Hsla::default(),
            );
            div()
                .size_full()
                .p(px(16.))
                .flex()
                .flex_col()
                .gap(px(16.))
                .child(TextSelectionLayer)
                .child(
                    div()
                        .relative()
                        .w(px(300.))
                        .flex()
                        .child(details_head_text(
                            selectable_ordered("details-title", "Argus", 1),
                            Some(subtitle),
                        ))
                        .child(
                            canvas(
                                move |bounds, _, _| head_bounds.borrow_mut().head = Some(bounds),
                                |_, _, _, _| {},
                            )
                            .absolute()
                            .inset_0(),
                        ),
                )
                .child(
                    div()
                        .relative()
                        .w(px(300.))
                        .child(selectable("details-pid", "31300"))
                        .child(
                            canvas(
                                move |bounds, _, _| pid_bounds.borrow_mut().pid = Some(bounds),
                                |_, _, _, _| {},
                            )
                            .absolute()
                            .inset_0(),
                        ),
                )
        }
    }

    fn draw_header(cx: &mut TestAppContext, window: WindowHandle<HeaderSelectionView>) {
        cx.update_window(window.into(), |_, window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        })
        .unwrap();
    }

    fn drag_select(
        cx: &mut TestAppContext,
        window: WindowHandle<HeaderSelectionView>,
        from: gpui_kit::gpui::Point<Pixels>,
        to: gpui_kit::gpui::Point<Pixels>,
    ) -> String {
        let mut visual = VisualTestContext::from_window(window.into(), cx);
        visual.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
        visual.simulate_mouse_move(to, Some(MouseButton::Left), Modifiers::default());
        visual.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
        draw_header(cx, window);
        cx.update_window(window.into(), |_, window, cx| {
            TextSelection::selected_text(window, cx)
        })
        .unwrap()
    }

    #[test]
    fn header_lines_select_in_order_and_stay_contained() {
        let mut cx = TestAppContext::single();
        cx.update(gpui_kit::init);
        let bounds = Rc::new(RefCell::new(HeadBounds::default()));
        let window = cx.add_window({
            let bounds = bounds.clone();
            |_, _| HeaderSelectionView { bounds }
        });
        draw_header(&mut cx, window);

        let head = bounds.borrow().head.expect("header bounds");
        let pid = bounds.borrow().pid.expect("pid bounds");
        let left = head.left() + px(1.);
        let right = head.right() - px(1.);
        let title_y = head.top() + px(10.);
        let name_y = head.top() + px(30.);
        let company_y = head.bottom() - px(6.);
        let pid_y = pid.top() + pid.size.height / 2.;

        assert_eq!(
            drag_select(&mut cx, window, point(left, title_y), point(right, title_y)),
            "Argus"
        );
        assert_eq!(
            drag_select(&mut cx, window, point(left, name_y), point(right, name_y)),
            "argus-taskmgr-ui.exe"
        );
        assert_eq!(
            drag_select(
                &mut cx,
                window,
                point(left, company_y),
                point(right, company_y)
            ),
            "Argus contributors"
        );
        // Dragging past the header onto PID keeps all three header lines in
        // reading order without leaking into the fact rows below.
        assert_eq!(
            drag_select(&mut cx, window, point(left, title_y), point(right, pid_y)),
            "Argus\nargus-taskmgr-ui.exe\nArgus contributors"
        );
        // Dragging upward across the header still copies top to bottom.
        assert_eq!(
            drag_select(
                &mut cx,
                window,
                point(right, company_y),
                point(left, title_y)
            ),
            "Argus\nargus-taskmgr-ui.exe\nArgus contributors"
        );
        // Dragging upward from PID never leaks into the header.
        assert_eq!(
            drag_select(&mut cx, window, point(right, pid_y), point(left, title_y)),
            "31300"
        );
    }

    #[test]
    fn group_filters_to_clear_keeps_multi_member_groups_visible() {
        // Any member passing both filters leaves both filters untouched.
        assert_eq!(
            group_filters_to_clear(true, true, [(true, true), (false, false)]),
            (false, false)
        );
        // Single active filter hiding all members clears only that filter.
        assert_eq!(
            group_filters_to_clear(true, false, [(false, true), (false, true)]),
            (true, false)
        );
        assert_eq!(
            group_filters_to_clear(false, true, [(true, false), (true, false)]),
            (false, true)
        );
        // Both filters active and hiding every member clears both.
        assert_eq!(
            group_filters_to_clear(true, true, [(false, false), (false, false)]),
            (true, true)
        );
        // Disjoint filters hiding the whole group clear the filter whose removal
        // restores more members, keeping multi-member groups together.
        assert_eq!(
            group_filters_to_clear(true, true, [(false, true), (true, false), (false, true)]),
            (true, false)
        );
        assert_eq!(
            group_filters_to_clear(true, true, [(false, true), (true, false), (true, false)]),
            (false, true)
        );
    }
}
