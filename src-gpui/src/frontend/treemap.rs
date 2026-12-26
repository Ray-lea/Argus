//! The process page's distribution view: the machine's load as area.
//!
//! The list answers what a program is doing; this answers what is taking the
//! machine. Its blocks are the list's own rows (`argus_view_logic::treemap`),
//! so pressing one selects a row, and the search and the filters apply to
//! both alike.
//!
//! A panel measures CPU or memory; with both chosen two panels show, side by
//! side or stacked. Each block decides for itself what fits: one too small
//! for its name and value keeps only its icon, centred.
use super::*;

use gpui_kit::gpui::StatefulInteractiveElement;

use super::layout::anchor_probe;

use argus_view_logic::treemap as layout;
use argus_view_logic::treemap::tiles::{self, Metric, Share};

/// The inside margin of a block that carries text, its ring included.
const PAD: f32 = 5.;
/// Between the panels of two measures, which both have an idle block.
const PANEL_GAP: f32 = 6.;
const NAME_FONT: f32 = 13.;
const VALUE_FONT: f32 = 11.;
/// The icon in the corner of a block that carries text.
const CORNER_ICON: f32 = 20.;
/// The icon alone in a block: no larger than this, and none where it would
/// have to be smaller than `ICON_MIN`.
const ICON_MAX: f32 = 24.;
const ICON_MIN: f32 = 10.;

/// One share of the machine, as a panel draws it.
struct TileView {
    /// The block's stable key, across samples that reorder the blocks: its
    /// row's, or the neutral share's name.
    key: String,
    title: String,
    value: String,
    /// How many processes the block gathers; none for a neutral share.
    members: usize,
    colour: Hsla,
    icon: Option<u32>,
    /// A shape for a block with no executable behind it.
    glyph: Option<&'static str>,
    /// Whether the block is a row of the list, which pressing it selects.
    row: bool,
    selected: bool,
    rect: layout::Rect,
}

impl Desktop {
    /// Whether the distribution view stands in for the process table.
    pub(in crate::frontend) fn shows_treemap(&self) -> bool {
        self.nav.page == Page::Processes && self.process.view == ProcessView::Treemap
    }

    /// The distribution view: one measure, or both.
    pub(in crate::frontend) fn treemap_view(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (metrics, panel) = self.treemap_panels(self.process.treemap_area.get());
        let panels: Vec<AnyElement> = metrics
            .iter()
            .map(|&metric| self.treemap_panel(metric, panel, window, cx))
            .collect();
        // What fits in a block depends on the room the view has: measured
        // here, and drawn again before it shows when that changed. Nothing
        // else would draw it while sampling is paused.
        let measured = self.process.treemap_area.clone();
        let owner = cx.entity().downgrade();
        let probe = canvas(
            move |bounds, window, cx| {
                if !state::size_changed(measured.get(), bounds.size, window.scale_factor()) {
                    return;
                }
                measured.set(bounds.size);
                window.defer_presentation_until_layout();
                window.defer(cx, move |_, cx| {
                    let _ = owner.update(cx, |_, cx| cx.notify());
                });
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0();
        self.treemap_frame()
            .children(panels)
            .child(probe)
            .into_any_element()
    }

    /// The view as it is beside the details pane, `pane` wide, to look at
    /// only. While the pane fades it is drawn over the view, which has all of
    /// the card by then, and fades with the pane: the blocks go from one
    /// width to the other without a step.
    pub(in crate::frontend) fn treemap_beside(
        &self,
        pane: Pixels,
        window: &Window,
        cx: &App,
    ) -> AnyElement {
        let mut area = self.process.treemap_area.get();
        area.width = (area.width - pane).max(px(0.));
        let (metrics, panel) = self.treemap_panels(area);
        let panels = metrics.iter().map(|&metric| {
            let blocks = self.treemap_tiles(metric, window.scale_factor());
            let blocks = blocks
                .iter()
                .map(|view| self.tile_content(self.tile_box(view), view, panel, window, cx));
            panel_box().children(blocks.collect::<Vec<_>>())
        });
        self.treemap_frame()
            .children(panels.collect::<Vec<_>>())
            .into_any_element()
    }

    /// The box the panels share.
    fn treemap_frame(&self) -> Div {
        div()
            .relative()
            .size_full()
            .flex()
            .when(self.process.treemap_mode == TreemapMode::Stacked, |view| {
                view.flex_col()
            })
            .gap(px(PANEL_GAP))
    }

    /// The measures the view shows, and the room each has in `area`.
    fn treemap_panels(&self, area: Size<Pixels>) -> (&'static [Metric], Size<Pixels>) {
        match self.process.treemap_mode {
            TreemapMode::Cpu => (&[Metric::Cpu], area),
            TreemapMode::Memory => (&[Metric::Memory], area),
            TreemapMode::SideBySide => (
                &[Metric::Cpu, Metric::Memory],
                size((area.width - px(PANEL_GAP)) / 2., area.height),
            ),
            TreemapMode::Stacked => (
                &[Metric::Cpu, Metric::Memory],
                size(area.width, (area.height - px(PANEL_GAP)) / 2.),
            ),
        }
    }

    /// The block of `metric` under the pointer. Looked up by its key: a
    /// sample moves the blocks, and the card stays with the program it names.
    fn hovered_tile<'v>(&self, metric: Metric, views: &'v [TileView]) -> Option<&'v TileView> {
        let hovered = self.process.treemap_hovered.borrow();
        let key = hovered
            .as_deref()?
            .strip_prefix(scope(metric))?
            .strip_prefix(':')?;
        views.iter().find(|view| view.key == key)
    }

    /// One panel: the blocks of `metric` in a box of `panel`'s size.
    fn treemap_panel(
        &self,
        metric: Metric,
        panel: Size<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let views = self.treemap_tiles(metric, window.scale_factor());
        let card = self
            .hovered_tile(metric, &views)
            .map(|view| self.treemap_card(view, panel, window, cx));
        let blocks: Vec<AnyElement> = views
            .iter()
            .enumerate()
            .map(|(index, view)| self.tile(index, view, panel, scope(metric), window, cx))
            .collect();
        panel_box()
            .children(blocks)
            .children(card)
            .into_any_element()
    }

    /// The card of the block under the pointer. It opens at the block's own
    /// corner, below its name and value where it shows them, and moves in
    /// where the panel's far edges would cut it off.
    fn treemap_card(&self, view: &TileView, panel: Size<Pixels>, window: &Window, cx: &App) -> Div {
        const MARGIN: f32 = 4.;
        let p = self.nav.palette;
        let mut text = format!("{}   {}", view.title, view.value);
        if view.members > 0 {
            text.push_str("   ");
            text.push_str(&theme::counted("processes.total", view.members as u64, &[]));
        }
        let font = theme::font(12.);
        // px_2 and py_1 inside a 1 px border.
        let width = theme::text_width(&text, font, window, cx).ceil() + px(18.);
        let height = theme::line_height().to_pixels(font.into(), window.rem_size()) + px(10.);
        let below = if names_block(view, panel, window, cx) {
            words_height(window) + px(PAD + MARGIN)
        } else {
            px(2. * MARGIN)
        };
        let place = |at: f64, inset: Pixels, room: Pixels, length: Pixels| {
            (room * at as f32 + inset)
                .min(room - length - px(MARGIN))
                .max(px(MARGIN))
        };
        div()
            .absolute()
            .left(place(view.rect.x, px(2. * MARGIN), panel.width, width))
            .top(place(view.rect.y, below, panel.height, height))
            .px_2()
            .py_1()
            .rounded(px(4.))
            .bg(p.tip)
            .border_1()
            .border_color(p.stroke)
            .text_size(font)
            .text_color(p.ink)
            .whitespace_nowrap()
            .child(text)
    }

    /// A block's place and fill.
    fn tile_box(&self, view: &TileView) -> Div {
        let p = self.nav.palette;
        div()
            .absolute()
            .left(relative(view.rect.x as f32))
            .top(relative(view.rect.y as f32))
            .w(relative(view.rect.w as f32))
            .h(relative(view.rect.h as f32))
            .overflow_hidden()
            .bg(view.colour)
            // The ring is always there, so that lighting it moves nothing;
            // unlit, it is the seam between neighbours of one colour.
            .border_1()
            .border_color(if view.selected {
                p.accent
            } else {
                hsla(0., 0., 0., if p.dark { 0.35 } else { 0.09 })
            })
    }

    /// One block, to point at and press.
    fn tile(
        &self,
        index: usize,
        view: &TileView,
        panel: Size<Pixels>,
        scope: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let id = SharedString::from(format!("treemap-tile:{scope}:{}", view.key));
        let hover_key = format!("{scope}:{}", view.key);
        let hovered = self.process.treemap_hovered.clone();
        let desktop = cx.entity().downgrade();
        // A block that is a row is a tab stop, and Enter or Space presses it.
        let focus = view.row.then(|| {
            window
                .use_keyed_state(id.clone(), cx, |_, cx| cx.focus_handle().tab_stop(true))
                .read(cx)
                .clone()
        });
        let block = self
            .tile_box(view)
            .id(id)
            .hover(move |style| style.border_color(p.accent))
            .role(if view.row { Role::Button } else { Role::Group })
            .aria_label(SharedString::from(format!(
                "{}   {}",
                view.title, view.value
            )))
            .when_some(focus, |block, focus| {
                let key = view.key.clone();
                block
                    .track_focus(&focus)
                    .focus(move |style| style.border_color(p.accent))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.act(FrontendAction::Select(key.clone()), window, cx);
                    }))
            })
            // The card is drawn from the key kept here rather than as a
            // tooltip, which each sample's redraw would take away.
            .on_hover(move |inside: &bool, _, cx| {
                let shown = hovered.borrow().as_deref() == Some(hover_key.as_str());
                if *inside == shown {
                    return;
                }
                *hovered.borrow_mut() = inside.then(|| hover_key.clone());
                let _ = desktop.update(cx, |_, cx| cx.notify());
            })
            // Tests reach a block through this anchor, heaviest first.
            .child(anchor_probe(
                format!("treemap-tile:{scope}:{index}"),
                self.nav.anchors.clone(),
            ));
        self.tile_content(block, view, panel, window, cx)
    }

    /// What `block` shows of `view`: its name and value when they fit whole,
    /// else its icon.
    fn tile_content<E: Styled + ParentElement + IntoElement>(
        &self,
        block: E,
        view: &TileView,
        panel: Size<Pixels>,
        window: &Window,
        cx: &App,
    ) -> AnyElement {
        let p = self.nav.palette;
        let (width, height) = (
            panel.width * view.rect.w as f32,
            panel.height * view.rect.h as f32,
        );
        let picture = |length: Pixels| {
            view.icon
                .and_then(|id| self.process_image(id))
                .map(|image| {
                    img(image)
                        .w(length)
                        .h(length)
                        .flex_shrink_0()
                        .into_any_element()
                })
                .or_else(|| {
                    let glyph = theme::glyph(view.glyph?)
                        .size(length)
                        .text_color(p.ink.opacity(0.85))
                        .flex_shrink_0();
                    Some(glyph.into_any_element())
                })
        };
        if !names_block(view, panel, window, cx) {
            let length = (width.min(height) - px(6.)).min(px(ICON_MAX));
            return block
                .flex()
                .items_center()
                .justify_center()
                .when(length >= px(ICON_MIN), |block| {
                    block.children(picture(length))
                })
                .into_any_element();
        }
        block
            .p(px(PAD - 1.))
            .whitespace_nowrap()
            .child(
                div()
                    .text_size(theme::font(NAME_FONT))
                    .text_color(p.ink)
                    .child(view.title.clone()),
            )
            .child(
                div()
                    .text_size(theme::font(VALUE_FONT))
                    .text_color(p.ink.opacity(0.72))
                    .child(view.value.clone()),
            )
            .children(picture(px(CORNER_ICON)).map(|picture| {
                div()
                    .absolute()
                    .right(px(PAD))
                    .bottom(px(PAD))
                    .child(picture)
            }))
            .into_any_element()
    }

    /// The blocks and the card that show, for the layout report of a test;
    /// null outside the view.
    pub(in crate::frontend) fn treemap_state(&self, window: &Window, cx: &App) -> Value {
        if !self.shows_treemap() {
            return Value::Null;
        }
        let (metrics, panel) = self.treemap_panels(self.process.treemap_area.get());
        let panels: serde_json::Map<String, Value> = metrics
            .iter()
            .map(|&metric| {
                let views = self.treemap_tiles(metric, window.scale_factor());
                let blocks: Vec<Value> = views
                    .iter()
                    .map(|view| {
                        json!({
                            "title": view.title,
                            "value": view.value,
                            "members": view.members,
                            "named": names_block(view, panel, window, cx),
                        })
                    })
                    .collect();
                (scope(metric).to_owned(), json!(blocks))
            })
            .collect();
        let hovered = metrics.iter().find_map(|&metric| {
            let views = self.treemap_tiles(metric, window.scale_factor());
            self.hovered_tile(metric, &views)
                .map(|view| view.title.clone())
        });
        json!({
            "mode": self.process.treemap_mode,
            "panel": [f32::from(panel.width), f32::from(panel.height)],
            "blocks": panels,
            "card": hovered,
        })
    }

    /// The blocks a panel draws, placed.
    fn treemap_tiles(&self, metric: Metric, scale: f32) -> Vec<TileView> {
        let Some(snapshot) = self.snapshot.as_deref() else {
            return Vec::new();
        };
        let rows = &self.process.rows;
        let selected = self.process.selected.get(&Page::Processes);
        let p = self.nav.palette;
        let blocks = tiles::blocks(rows, snapshot, metric);
        let items: Vec<layout::Item> = blocks
            .iter()
            .enumerate()
            .map(|(index, block)| layout::Item {
                key: index.to_string(),
                weight: block.weight,
            })
            .collect();
        layout::squarify(&items, 0.)
            .into_iter()
            .filter_map(|placed| {
                let block = blocks.get(placed.key.parse::<usize>().ok()?)?;
                let neutral = |key: &str, colour: Hsla| TileView {
                    key: key.to_owned(),
                    title: label(&format!("processes.treemap.{key}")),
                    value: String::new(),
                    members: 0,
                    colour,
                    icon: None,
                    glyph: None,
                    row: false,
                    selected: false,
                    rect: placed.rect,
                };
                let mut view = match block.share {
                    Share::Program(index) => {
                        let row = rows.get(index)?;
                        let lead = row.primary_process()?;
                        let picture = self.row_picture(row, CORNER_ICON * scale);
                        TileView {
                            key: row.key.clone(),
                            title: row.title.clone(),
                            value: String::new(),
                            members: row.member_count(),
                            colour: tile_colour(&row.key, &p),
                            icon: picture.id,
                            glyph: picture.glyph.or_else(|| windows_glyph(&lead.name)),
                            row: true,
                            selected: selected == Some(&row.key) || self.is_picked(&row.key),
                            rect: placed.rect,
                        }
                    }
                    Share::Filtered => neutral("filtered", p.layer_strong),
                    Share::Unattributed => neutral("unattributed", p.layer_strong),
                    Share::Idle => neutral("idle", p.layer),
                    Share::Other(members) => TileView {
                        members,
                        glyph: Some("LayersIcon"),
                        ..neutral("other", p.layer_strong)
                    },
                };
                view.value = match metric {
                    Metric::Cpu => format!("{}%", theme::cpu(block.weight)),
                    Metric::Memory => theme::memory(block.weight),
                };
                Some(view)
            })
            .collect()
    }
}

/// The name of a panel in the keys of its blocks.
fn scope(metric: Metric) -> &'static str {
    match metric {
        Metric::Cpu => "cpu",
        Metric::Memory => "memory",
    }
}

/// The box of one panel's blocks.
fn panel_box() -> Div {
    div()
        .flex_1()
        .min_w_0()
        .min_h_0()
        .relative()
        .overflow_hidden()
}

/// Whether a block has room for its name and value, whole: a name cut short
/// says less than the icon alone.
fn names_block(view: &TileView, panel: Size<Pixels>, window: &Window, cx: &App) -> bool {
    let (name, value) = (theme::font(NAME_FONT), theme::font(VALUE_FONT));
    let beside = if view.icon.is_some() || view.glyph.is_some() {
        px(CORNER_ICON + 6.)
    } else {
        px(0.)
    };
    let room = panel.width * view.rect.w as f32 - px(2. * PAD);
    words_height(window) + px(2. * PAD) <= panel.height * view.rect.h as f32
        && theme::text_width(&view.title, name, window, cx).ceil() <= room
        && theme::text_width(&view.value, value, window, cx).ceil() + beside <= room
}

/// The height of a block's name and value, one above the other.
fn words_height(window: &Window) -> Pixels {
    let line = |font: f32| {
        theme::line_height()
            .to_pixels(theme::font(font).into(), window.rem_size())
            .ceil()
    };
    line(NAME_FONT) + line(VALUE_FONT)
}

/// Windows' own processes without an executable have no icon: a shape rather
/// than an empty corner.
fn windows_glyph(name: &str) -> Option<&'static str> {
    match name {
        "Memory Compression" => Some("MemoryIcon"),
        "Secure System" => Some("ShieldIcon"),
        "vmmemWSL" => Some("ComputerIcon"),
        _ => None,
    }
}

/// A program's colour: one of the interface's series colours, mixed into the
/// surface so that a wall of blocks reads as a calm field. It goes by the
/// row's key, not by its place: the order changes with every sample, and the
/// colours of the whole map would change with it.
fn tile_colour(key: &str, palette: &Palette) -> Hsla {
    let series = [
        palette.cpu,
        palette.memory,
        palette.io,
        palette.network,
        palette.gpu,
        palette.accent,
    ];
    // FNV-1a: the same in every run, unlike the standard hasher.
    let hash = key.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    });
    let shade = [0.62, 0.72, 0.8][(hash >> 32) as usize % 3];
    theme::mix(
        series[(hash % series.len() as u64) as usize],
        palette.background,
        shade,
    )
}
