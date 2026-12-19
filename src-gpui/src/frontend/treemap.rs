//! The process page's treemap: the machine's load as area.
//!
//! The list answers what a program is doing; this answers what is taking
//! the machine. Both show the same numbers, so each block is a row's own
//! total, grouped one level coarser (argus_view_logic::treemap::tiles).
//!
//! A panel measures CPU or memory; with both chosen two panels show, side
//! by side or stacked. Every block decides for itself what fits: one too
//! narrow for a name keeps only its icon, centred.
use super::*;

use gpui_kit::gpui::{InteractiveElement, StatefulInteractiveElement};

use super::layout::anchor_probe;

use argus_view_logic::treemap as layout;
use argus_view_logic::treemap::tiles::{self, Metric};

/// How heavy a block must be, as a share of the heaviest, to be drawn at all.
const MIN_SHARE: f64 = 0.004;
/// A block at least this big (device pixels) carries its name and value.
const LABEL_MIN_W: f32 = 56.;
const LABEL_MIN_H: f32 = 44.;
/// An icon's size: at most this large in a roomy block, and never larger
/// than the block allows when only the icon is left.
const ICON_MAX: f32 = 24.;
const ICON_MIN: f32 = 4.;
/// No radius and no seam: blocks tile the panel edge to edge.
const RADIUS: f32 = 0.;
const GAP: f32 = 0.;
/// One share of the machine, as a panel draws it.
struct TileView {
    /// The block's stable key: what the pointer keeps pointing at while the
    /// sample reorders the blocks.
    key: String,
    title: String,
    value: String,
    weight: f64,
    colour: Hsla,
    icon: Option<u32>,
    /// A shape for a block with no executable behind it.
    glyph: Option<&'static str>,
    /// How many processes the block gathers.
    members: usize,
    /// The list row pressing the block selects; empty for a neutral share.
    row_key: String,
    rect: layout::Rect,
}

impl Desktop {
    /// The distribution view: one measure, or both.
    pub(in crate::frontend) fn treemap_view(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(snapshot) = self.snapshot.clone() else {
            return div().size_full().into_any_element();
        };
        let mode = self.process.treemap_mode;
        // The panel's size is known from its paint; until the first one lands,
        // ask for the frame that measures it.
        if self.process.treemap_size.get().is_none() {
            cx.notify();
        }

        let mut row = div().size_full().flex().gap(px(GAP));
        row = match mode {
            TreemapMode::Cpu => {
                row.flex_row()
                    .child(self.treemap_panel(&snapshot, Metric::Cpu, window, cx))
            }
            TreemapMode::Memory => {
                row.flex_row()
                    .child(self.treemap_panel(&snapshot, Metric::Memory, window, cx))
            }
            TreemapMode::SideBySide => row
                .flex_row()
                .child(self.treemap_panel(&snapshot, Metric::Cpu, window, cx))
                .child(self.treemap_panel(&snapshot, Metric::Memory, window, cx)),
            TreemapMode::Stacked => row
                .flex_col()
                .child(self.treemap_panel(&snapshot, Metric::Cpu, window, cx))
                .child(self.treemap_panel(&snapshot, Metric::Memory, window, cx)),
        };
        row.into_any_element()
    }

    /// One panel: the blocks of `metric`, sized by `span`.
    fn treemap_panel(
        &self,
        snapshot: &argus_core::Snapshot,
        metric: Metric,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = Palette::current(cx);
        // This panel's own size, as the last frame laid it out.
        let (panel_w, panel_h) = self.process.treemap_size.get().unwrap_or((0., 0.));
        let laid_out = self.process.treemap_size.get();
        // The page's search narrows the blocks as it narrows the rows.
        let query = self.process.query.trim().to_lowercase();
        let visibility = self.visibility_rules(Page::Processes);
        // The list's "shown at all" rule is visibility AND the featured-only
        // filter; either can turn a group into a singleton (or remove it), so
        // both belong to the visible set. Search is separate: it only narrows
        // which blocks are drawn, never a group's identity.
        let featured = self.featured_filter();
        let visible = |p: &argus_core::ProcessRow| {
            visibility
                .as_ref()
                .is_none_or(|rules| !rules.hides_process(p))
                && featured
                    .as_ref()
                    .is_none_or(|featured| featured.features(p))
        };
        let keep = |p: &argus_core::ProcessRow| {
            query.is_empty()
                || p.name.to_lowercase().contains(&query)
                || p.description
                    .as_deref()
                    .is_some_and(|d| d.to_lowercase().contains(&query))
                || p.path
                    .as_deref()
                    .is_some_and(|s| s.to_lowercase().contains(&query))
        };
        let users = self.user_groups();
        let mut views =
            self.treemap_tiles(snapshot, metric, &palette, &visible, &keep, users.as_ref());
        views = coalesce_small(views, MIN_SHARE, metric, &palette);
        let _ = laid_out;

        let items: Vec<layout::Item> = views
            .iter()
            .enumerate()
            .map(|(index, view)| layout::Item {
                key: index.to_string(),
                weight: view.weight,
            })
            .collect();
        let placed = layout::squarify(&items, 0.);
        for spot in &placed {
            if let Ok(index) = spot.key.parse::<usize>()
                && let Some(view) = views.get_mut(index)
            {
                view.rect = spot.rect;
            }
        }
        views.retain(|view| view.rect.w > 0. && view.rect.h > 0.);

        let for_paint = views
            .iter()
            .map(|view| (view.rect, view.colour))
            .collect::<Vec<_>>();

        // The card the hovered block shows, looked up by its stable key: the
        // sample reorders the blocks every second, and an index would name
        // another one — or none.
        let scope = match metric {
            Metric::Cpu => "cpu",
            Metric::Memory => "memory",
        };
        let moved = self.process.treemap_hovered.borrow().clone();
        let card = moved
            .as_deref()
            .and_then(|key| {
                views
                    .iter()
                    .find(|view| format!("{scope}:{}", view.key) == key)
            })
            .map(|view| {
                let text = if view.members > 0 {
                    theme::counted(
                        "processes.treemap.card",
                        view.members as u64,
                        &[("name", &view.title), ("value", &view.value)],
                    )
                } else {
                    format!("{}   {}", view.title, view.value)
                };
                // The card opens inside the block, but never past the panel's
                // right or bottom edge: the panel clips what spills out, and
                // a block at the edge would lose the words the card is for.
                // The card is text_xs with px_2 / py_1 and a 1px border.
                let width =
                    f32::from(theme::text_width(&text, theme::font(12.), window, cx).ceil()) + 24.;
                let height = f32::from(theme::font(12.)) * 1.4 + 14.;
                let left = (view.rect.x as f32 * panel_w + 8.)
                    .min(panel_w - width - 4.)
                    .max(4.);
                let top = (view.rect.y as f32 * panel_h + 8.)
                    .min(panel_h - height - 4.)
                    .max(4.);
                (left, top, text)
            });
        let contents: Vec<AnyElement> = views
            .iter()
            .enumerate()
            .map(|(index, view)| {
                self.tile(index, view, (panel_w, panel_h), &palette, scope, window, cx)
            })
            .collect();

        let measured = self.process.treemap_size.clone();
        let probe = canvas(
            move |bounds, _, _| {
                let next = (f32::from(bounds.size.width), f32::from(bounds.size.height));
                if measured.get() != Some(next) {
                    measured.set(Some(next));
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0();

        div()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .relative()
            .overflow_hidden()
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, _| {
                        let width = f32::from(bounds.size.width);
                        let height = f32::from(bounds.size.height);
                        for (rect, colour) in &for_paint {
                            let x = bounds.origin.x + px(rect.x as f32 * width);
                            let y = bounds.origin.y + px(rect.y as f32 * height);
                            let w = px((rect.w as f32 * width).max(1.));
                            let h = px((rect.h as f32 * height).max(1.));
                            let body = Bounds::new(
                                point(x + px(GAP / 2.), y + px(GAP / 2.)),
                                size(w - px(GAP), h - px(GAP)),
                            );
                            window
                                .paint_quad(gpui_kit::fill(body, *colour).corner_radii(px(RADIUS)));
                        }
                    },
                )
                .absolute()
                .size_full(),
            )
            .child(probe)
            .children(contents)
            .when_some(card, |element, (left, top, text)| {
                element.child(
                    div()
                        .absolute()
                        .left_at(px(left))
                        .top(px(top))
                        .px_2()
                        .py_1()
                        .rounded(px(4.))
                        .bg(palette.tip)
                        .border_1()
                        .border_color(palette.stroke)
                        .text_xs()
                        .text_color(palette.ink)
                        .child(text),
                )
            })
            .into_any_element()
    }

    /// One block: its name and value when they fit whole, its icon always.
    #[allow(clippy::too_many_arguments)]
    fn tile(
        &self,
        index: usize,
        view: &TileView,
        panel: (f32, f32),
        palette: &Palette,
        scope: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let width = view.rect.w as f32 * panel.0;
        let height = view.rect.h as f32 * panel.1;
        // Not merely room enough, but room for the words themselves and for
        // the icon beside them: anything cut short reads worse than no text.
        let name = f32::from(theme::text_width(&view.title, theme::font(13.), window, cx));
        let value = f32::from(theme::text_width(&view.value, theme::font(11.), window, cx));
        // p_1 on both sides, and the corner icon next to the value's line.
        let pad = 8.;
        let icon = 20.;
        // Two lines and the padding around them: a block shorter than this
        // shows the icon alone rather than one and a half lines of text.
        let roomy = width >= LABEL_MIN_W
            && height >= LABEL_MIN_H
            && name + pad <= width
            && value + icon + 6. + pad <= width;
        let icon = view.icon.and_then(|id| self.process_image(id));
        let glyph = view.glyph;

        // Device pixels: the panel's laid-out size is known from the last
        // frame, so a block's place does not depend on percentage layout.
        // Pressing a block selects the row it stands for; hovering names it.
        let desktop = cx.entity().downgrade();
        // The block already carries the row key the list would use for it
        // (identity for a lone process, the app key for a group), so folded
        // sections cannot make a tile unclickable.
        let row_key = view.row_key.clone();
        let has_row = !row_key.is_empty();
        let selected = self
            .process
            .selected
            .get(&Page::Processes)
            .is_some_and(|key| key == &view.row_key);
        let hovered = self.process.treemap_hovered.clone();
        let hover_key = format!("{scope}:{}", view.key);
        // A selectable block is a tab stop: a focused one takes Enter or
        // Space like a click. Neutral blocks stay out of the tab order.
        let focus = has_row.then(|| {
            window
                .use_keyed_state(
                    SharedString::from(format!("treemap-tile-focus:{scope}:{}", view.key)),
                    cx,
                    |_, cx| cx.focus_handle().tab_stop(true),
                )
                .read(cx)
                .clone()
        });

        let block = div()
            .absolute()
            // The canvas paints in physical coordinates (left to right), so
            // the hitbox and the card take theirs the same way: in a right-
            // to-left interface, .left would mirror them off the colour.
            .left_at(px(view.rect.x as f32 * panel.0))
            .top(px(view.rect.y as f32 * panel.1))
            .w(px(width.max(1.)))
            .h(px(height.max(1.)))
            .overflow_hidden()
            .p_1()
            // A stateful element: only one with an id takes clicks and a tooltip.
            .id(SharedString::from(format!(
                "treemap-tile:{scope}:{}",
                view.key
            )))
            .when(has_row, |element| {
                element.on_click(move |_, window, cx| {
                    let _ = desktop.update(cx, |this, cx| {
                        this.act(FrontendAction::Select(row_key.clone()), window, cx);
                    });
                })
            })
            // The block owns its hover: it sets the key the card is drawn
            // from, so the card lasts as long as the pointer does — no tooltip
            // whose state a redraw takes away.
            .hover(move |style| style.border_1().border_color(palette.accent))
            // A selected block keeps its ring after the pointer leaves: the
            // list's selection is what Delete acts on.
            .when(selected, |element| {
                element.border_1().border_color(palette.accent)
            })
            .aria_label(SharedString::from(format!(
                "{}   {}",
                view.title, view.value
            )))
            .when(has_row, |element| element.role(Role::Button))
            .when(!has_row, |element| element.role(Role::Group))
            .when_some(focus, |element, handle| {
                element
                    .track_focus(&handle)
                    .focus(move |style| style.border_1().border_color(palette.accent))
            })
            .on_hover({
                let hovered = hovered.clone();
                let key = hover_key.clone();
                let desktop = cx.entity().downgrade();
                move |is_hovered: &bool, _window, app| {
                    let inside = *is_hovered;
                    let already = hovered.borrow().as_deref() == Some(key.as_str());
                    if inside && !already {
                        *hovered.borrow_mut() = Some(key.clone());
                        let _ = desktop.update(app, |_, cx| cx.notify());
                    } else if !inside && already {
                        *hovered.borrow_mut() = None;
                        let _ = desktop.update(app, |_, cx| cx.notify());
                    }
                }
            })
            // Tests reach a block's bounds through this anchor: hover one at
            // the panel's edge, or click it in a right-to-left interface.
            .child(anchor_probe(
                SharedString::from(format!("treemap-tile:{scope}:{index}")),
                self.nav.anchors.clone(),
            ));

        if !roomy {
            // Only the icon is left, as large as the block allows and centred.
            let size = (width.min(height) - 6.).clamp(ICON_MIN, ICON_MAX);
            return block
                .flex()
                .items_center()
                .justify_center()
                .when_some(icon, |element, image| {
                    element.child(img(image).size(px(size)).flex_shrink_0())
                })
                .when_some(glyph, |element, name| {
                    element.child(
                        theme::glyph(name)
                            .size(px(size))
                            .text_color(palette.ink.opacity(0.85))
                            .flex_shrink_0(),
                    )
                })
                .into_any_element();
        }

        block
            .flex()
            .flex_col()
            .justify_between()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .min_w_0()
                    .child(
                        div()
                            .text_sm()
                            .text_color(palette.ink)
                            .min_w_0()
                            .truncate()
                            .child(view.title.clone()),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(palette.ink.opacity(0.72))
                            .min_w_0()
                            .truncate()
                            .child(view.value.clone()),
                    ),
            )
            .when_some(icon, |element, image| {
                element.child(
                    div()
                        .absolute()
                        .right_2()
                        .bottom_2()
                        .child(img(image).size(px(20.)).flex_shrink_0()),
                )
            })
            .when_some(glyph, |element, name| {
                element.child(
                    div().absolute().right_2().bottom_2().child(
                        theme::glyph(name)
                            .size(px(20.))
                            .text_color(palette.ink.opacity(0.85))
                            .flex_shrink_0(),
                    ),
                )
            })
            .into_any_element()
    }

    /// Every share of the machine the panel draws, before it is placed.
    fn treemap_tiles(
        &self,
        snapshot: &argus_core::Snapshot,
        metric: Metric,
        palette: &Palette,
        visible: &impl Fn(&argus_core::ProcessRow) -> bool,
        keep: &impl Fn(&argus_core::ProcessRow) -> bool,
        users: Option<&argus_view_logic::model::UserGroups>,
    ) -> Vec<TileView> {
        let blocks = tiles::tiles_filtered(&snapshot.processes, metric, visible, keep, users);
        // The machine's own totals ignore the search: what the filtered-out
        // processes use is still in use, so it belongs to Idle / Unattributed
        // rather than making them grow.
        let attributed: f64 = tiles::tiles(&snapshot.processes, metric)
            .iter()
            .map(|block| block.value)
            .sum();
        // What the search hid still takes room on the map, or the blocks left
        // would be stretched to fill it and disagree with their own labels.
        let hidden: f64 = attributed - blocks.iter().map(|block| block.value).sum::<f64>();

        let mut views: Vec<TileView> = blocks
            .iter()
            .enumerate()
            .map(|(index, block)| TileView {
                key: block.key.clone(),
                title: block.title.clone(),
                value: match metric {
                    Metric::Cpu => format!("{}%", theme::cpu(block.value)),
                    Metric::Memory => theme::memory(block.value),
                },
                weight: block.value,
                colour: tile_colour(index, palette),
                icon: block.icon,
                members: block.members,
                row_key: block.row_key.clone(),
                glyph: tile_glyph(&block.title),
                rect: layout::Rect::default(),
            })
            .collect();

        if hidden > 0.0 {
            views.push(TileView {
                key: "filtered".to_string(),
                title: label("processes.treemap.filtered"),
                value: match metric {
                    Metric::Cpu => format!("{}%", theme::cpu(hidden)),
                    Metric::Memory => theme::memory(hidden),
                },
                weight: hidden,
                colour: palette.layer_strong,
                icon: None,
                members: 0,
                row_key: String::new(),
                glyph: None,
                rect: layout::Rect::default(),
            });
        }

        match metric {
            Metric::Cpu => {
                // Nothing charged to a row is idle time: the areas add up to 100%.
                let idle = 100. - attributed;
                if idle > 0. {
                    views.push(TileView {
                        key: "idle".to_string(),
                        title: label("processes.treemap.idle"),
                        value: format!("{}%", theme::cpu(idle)),
                        weight: idle,
                        colour: palette.layer,
                        icon: None,
                        members: 0,
                        row_key: String::new(),
                        glyph: None,
                        rect: layout::Rect::default(),
                    });
                } else if attributed > 100. {
                    // Some samples charge more than a machine's worth (two
                    // rows of 60%): scale every share to the whole so a
                    // block's area and its label agree.
                    let factor = 100. / attributed;
                    for view in &mut views {
                        view.weight *= factor;
                        view.value = format!("{}%", theme::cpu(view.weight));
                    }
                }
            }
            Metric::Memory => {
                let total = snapshot.system.mem_total as f64;
                let available = snapshot.system.mem_available as f64;
                let used = (total - available).max(0.);
                if total > 0. {
                    // Shared pages are counted twice across programs, so the
                    // shares may claim more than the machine holds: scale
                    // them. The same holds when no memory is in use: a zero
                    // budget scales every share to zero, and the idle block
                    // then takes the whole panel.
                    if attributed > used {
                        let factor = used / attributed;
                        for view in &mut views {
                            view.weight *= factor;
                            view.value = theme::memory(view.weight);
                        }
                        // A zero budget leaves nothing to draw (and nothing
                        // to count in Other): drop the empty blocks.
                        views.retain(|view| view.weight > 0.);
                    } else if attributed < used {
                        let rest = used - attributed;
                        if rest > 0. {
                            views.push(TileView {
                                key: "unattributed".to_string(),
                                title: label("processes.treemap.unattributed"),
                                value: theme::memory(rest),
                                weight: rest,
                                colour: palette.layer_strong,
                                icon: None,
                                members: 0,
                                row_key: String::new(),
                                glyph: None,
                                rect: layout::Rect::default(),
                            });
                        }
                    }
                    let free = available.max(0.);
                    if free > 0. {
                        views.push(TileView {
                            key: "idle".to_string(),
                            title: label("processes.treemap.idle"),
                            value: theme::memory(free),
                            weight: free,
                            colour: palette.layer,
                            icon: None,
                            members: 0,
                            row_key: String::new(),
                            glyph: None,
                            rect: layout::Rect::default(),
                        });
                    }
                }
            }
        }
        views
    }
}

/// Windows' own shares have no executable behind them: name them with a shape
/// rather than leaving the corner of their block empty. Idle and Unattributed
/// stay without one — they are not programs.
fn tile_glyph(title: &str) -> Option<&'static str> {
    match title {
        "Memory Compression" => Some("MemoryIcon"),
        "Secure System" => Some("ShieldIcon"),
        "vmmemWSL" => Some("ComputerIcon"),
        _ => None,
    }
}

/// Merges the blocks too small to draw into one "other" block, so the areas
/// still add up to the whole: dropping their weight would silently rescale
/// every other block.
fn coalesce_small(
    mut views: Vec<TileView>,
    min_share: f64,
    metric: Metric,
    palette: &Palette,
) -> Vec<TileView> {
    let max = views.iter().map(|view| view.weight).fold(0.0, f64::max);
    if max <= 0.0 {
        return views;
    }
    let threshold = max * min_share;
    let mut rest_weight = 0.0;
    let mut rest_members = 0_usize;
    views.retain(|view| {
        if view.weight < threshold {
            rest_weight += view.weight;
            rest_members += view.members;
            false
        } else {
            true
        }
    });
    if rest_weight > 0.0 {
        views.push(TileView {
            key: "rest".to_string(),
            title: label("processes.treemap.other"),
            glyph: Some("LayersIcon"),
            value: match metric {
                Metric::Cpu => format!("{}%", theme::cpu(rest_weight)),
                Metric::Memory => theme::memory(rest_weight),
            },
            weight: rest_weight,
            colour: palette.layer_strong,
            icon: None,
            members: rest_members,
            row_key: String::new(),
            rect: layout::Rect::default(),
        });
    }
    views
}

/// A block's colour: Argus' own series (processor, memory, disk, network,
/// GPU), one step apart so neighbouring blocks tell apart, with the same
/// layering the charts use.
fn tile_colour(index: usize, palette: &Palette) -> Hsla {
    let series = [
        palette.cpu,
        palette.memory,
        palette.io,
        palette.network,
        palette.gpu,
        palette.accent,
    ];
    let colour = series[index % series.len()];
    let layer = (index / series.len()) % 3;
    // The secondary shade of a series colour: mixed into the surface so a wall
    // of blocks reads as a calm field rather than as lit panels.
    let blend = [0.62, 0.74, 0.84][layer];
    theme::mix(colour, palette.background, blend)
}
