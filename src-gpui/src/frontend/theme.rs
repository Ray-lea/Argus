//! Semantic application roles backed by the active GPUI theme.
use gpui_kit::component::{ActiveTheme, Icon, Theme, ThemeMode};
use gpui_kit::*;

use super::units::{ByteUnit, ByteUnitExt};
use argus_view_logic::fonts::FontRole;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};

/// Whether the warm eye-comfort palette replaces the light colours. It is a
/// light-mode palette: components still use `ThemeMode::Light`.
static EYE: AtomicBool = AtomicBool::new(false);

/// Selects the eye-comfort palette (or the regular light one) for the next
/// `apply` and every token lookup after it.
pub fn set_eye(eye: bool) {
    EYE.store(eye, Ordering::Relaxed);
}

fn eye() -> bool {
    EYE.load(Ordering::Relaxed)
}

/// Whether the warm eye-comfort palette is active, for places that pick their
/// own fill instead of a token (such as the selected navigation entry).
pub fn eye_active() -> bool {
    eye()
}

/// The colour table of a light or dark mode, honouring the eye-comfort palette.
fn table_key(dark: bool) -> &'static str {
    if dark {
        "dark"
    } else if eye() {
        "eye"
    } else {
        "light"
    }
}

/// Emphasis for names, headings and navigation. Segoe UI Variable supplies
/// this weight. Requesting 600 selects YaHei UI Bold for Chinese text.
pub const LABEL_WEIGHT: FontWeight = FontWeight::MEDIUM;

#[derive(Clone, Copy)]
#[cfg_attr(test, derive(Default))]
pub struct Palette {
    pub ink: Hsla,
    pub muted: Hsla,
    pub faint: Hsla,
    pub background: Hsla,
    pub layer: Hsla,
    pub chart_surface: Hsla,
    pub layer_strong: Hsla,
    pub stroke: Hsla,
    pub stroke_strong: Hsla,
    pub tip: Hsla,
    pub control: Hsla,
    pub hover: Hsla,
    /// Alternate row fill of the process list: a slightly darker tone of the
    /// list surface, in both modes.
    pub stripe: Hsla,
    pub accent: Hsla,
    pub cpu: Hsla,
    pub cpu_e: Hsla,
    /// LP E-cores: apart from both other core colours under red-green
    /// colour vision deficiencies too, where a violet would match `cpu_e`.
    pub cpu_lp: Hsla,
    pub memory: Hsla,
    pub io: Hsla,
    pub network: Hsla,
    pub gpu: Hsla,
    pub npu: Hsla,
    pub battery: Hsla,
    /// Temperatures on the history page.
    pub temperature: Hsla,
    pub danger: Hsla,
    /// The process list's categories (`processes.section.*`): apps,
    /// background processes and Windows processes. Apart from the heat of
    /// busy cells and the green of new processes.
    pub group_apps: Hsla,
    pub group_background: Hsla,
    pub group_windows: Hsla,
    /// Users' groups, in turn; the system's group takes `group_windows`.
    pub group_users: [Hsla; 3],
    pub heat: Hsla,
    /// Icons standing in for a missing process icon.
    pub glyph: Hsla,
    pub hover_strong: Hsla,
    /// Fluent roles used by controls, dialogs and notices.
    pub flyout: Hsla,
    /// The Fluent control face (`control` token), unmixed by the component theme.
    pub face: Hsla,
    /// The raised layer over a card, opaque: what passes under it stays hidden.
    pub raised: Hsla,
    /// Fluent control translucent faces (`control`, `control-hover`,
    /// `control-checked` tokens) over whatever is behind, a 1 px stroke, and a
    /// stronger bottom edge (`control_edge`).
    pub control_face: Hsla,
    pub control_hover: Hsla,
    pub control_checked: Hsla,
    /// Laid over the 1 px stroke along a control's bottom so the combined
    /// alpha matches `stroke_strong` (GPUI borders have one colour).
    pub control_edge: Hsla,
    pub press: Hsla,
    pub on_accent: Hsla,
    pub on_danger: Hsla,
    pub dark: bool,
}
/// `name` over `layer` over `window-bg`, as one opaque colour.
fn on_card(name: &str, dark: bool) -> Hsla {
    let color = token("window-bg", dark)
        .blend(token("layer", dark))
        .blend(token(name, dark));
    Hsla { a: 1., ..color }
}
/// What, laid over `under`, gives `over` in its place: both are the same
/// colour at different strengths (the strokes are white or black).
fn remainder(under: Hsla, over: Hsla) -> Hsla {
    Hsla {
        a: 1. - (1. - over.a) / (1. - under.a),
        ..over
    }
}
/// A colour token of the active mode, falling back to the light value.
pub fn token(name: &str, dark: bool) -> Hsla {
    let design = design();
    parse_color(
        design[table_key(dark)][name]
            .as_str()
            .or_else(|| design["light"][name].as_str())
            .expect("theme token"),
    )
}
/// A product token without a component-library role, for the active mode.
pub fn role(cx: &App, key: &str) -> Hsla {
    token(key, cx.theme().mode == ThemeMode::Dark)
}
/// What a cached palette depends on: the mode, the accent, the base colours and
/// whether the eye-comfort table is in use.
type PaletteKey = (ThemeMode, Hsla, Hsla, Hsla, bool);
impl Palette {
    /// The palette of the active theme. Built once per theme and accent: table
    /// cells ask for it on every frame, and building it parses theme tokens.
    pub fn current(cx: &App) -> Self {
        thread_local! {
            static CACHE: std::cell::Cell<Option<(PaletteKey, Palette)>> =
                const { std::cell::Cell::new(None) };
        }
        let theme = cx.theme();
        let key = (
            theme.mode,
            theme.colors.primary,
            theme.colors.foreground,
            theme.colors.background,
            eye(),
        );
        if let Some((cached, palette)) = CACHE.get()
            && cached == key
        {
            return palette;
        }
        let palette = Self::build(cx);
        CACHE.set(Some((key, palette)));
        palette
    }
    fn build(cx: &App) -> Self {
        let theme = cx.theme();
        let colors = &theme.colors;
        let dark = theme.mode == ThemeMode::Dark;
        Self {
            glyph: token("glyph-stroke", dark),
            hover_strong: token("hover-strong", dark),
            stroke_strong: token("stroke-strong", dark),
            flyout: token("flyout", dark),
            // Opaque equivalents of the translucent control colours over a card:
            // stacked translucent fills darken on the transparent window surface.
            face: on_card("control", dark),
            raised: on_card("layer-strong", dark),
            control_face: token("control", dark),
            control_hover: token("control-hover", dark),
            control_checked: token("control-checked", dark),
            control_edge: remainder(token("stroke", dark), token("stroke-strong", dark)),
            press: token("press", dark),
            on_accent: colors.primary_foreground,
            on_danger: token("on-danger", dark),
            dark,
            ink: colors.foreground,
            muted: colors.muted_foreground,
            faint: parse_color(design()[table_key(dark)]["ink-3"].as_str().unwrap()),
            background: if crate::platform::supports_backdrop() && !eye() {
                colors.background.opacity(0.)
            } else {
                colors.background
            },
            layer: colors.group_box,
            chart_surface: colors.background.blend(colors.group_box),
            // Raised marks and pills (the menus' surface is `popover`).
            layer_strong: token("layer-strong", dark),
            stroke: colors.border,
            tip: token("tip", dark),
            control: colors.secondary,
            hover: colors.list_hover,
            stripe: Hsla {
                h: 0.,
                s: 0.,
                l: 0.,
                a: if dark { 0.16 } else { 0.028 },
            },
            accent: colors.primary,
            cpu: colors.chart_1,
            cpu_e: token("cpu-e", dark),
            cpu_lp: token("cpu-lp", dark),
            memory: colors.chart_2,
            io: colors.chart_3,
            network: colors.chart_4,
            gpu: colors.chart_5,
            npu: token("npu", dark),
            battery: colors.chart_bullish,
            temperature: token("temp", dark),
            danger: role(cx, "danger"),
            group_apps: token("group-apps", dark),
            group_background: token("group-background", dark),
            group_windows: token("group-windows", dark),
            group_users: [
                token("group-user-1", dark),
                token("group-user-2", dark),
                token("group-user-3", dark),
            ],
            heat: parse_color(&format!(
                "rgb({})",
                design()[table_key(dark)]["heat-rgb"]
                    .as_str()
                    .expect("heat color")
            )),
        }
    }
}
pub fn apply(mode: ThemeMode, window: &mut Window, cx: &mut App) {
    Theme::change(mode, Some(window), cx);
    let design = design();
    let colors = &design[table_key(mode == ThemeMode::Dark)];
    let color = |key: &str| {
        parse_color(
            colors[key]
                .as_str()
                .or_else(|| design["light"][key].as_str())
                .expect("theme color"),
        )
    };
    resolve_families(cx);
    let sans = family(Kind::Sans);
    let theme = Theme::global_mut(cx);
    let mut tokens = theme.semantic_tokens();
    tokens.colors.background = color("window-bg");
    tokens.colors.foreground = color("ink");
    // Opaque: menus paint their shadow under the whole surface, where it would
    // darken a translucent one.
    tokens.colors.surface = Hsla {
        a: 1.,
        ..color("flyout")
    };
    tokens.colors.surface_foreground = color("ink");
    tokens.colors.primary = color("accent");
    // The eye-comfort palette keeps its own amber accent instead of the system
    // accent colour, which would otherwise bring blue controls into the warm theme.
    if !eye() {
        if let Some(accent) = argus_core::theme::accent_colors() {
            tokens.colors.primary = parse_color(if mode == ThemeMode::Dark {
                &accent.light2
            } else {
                &accent.dark1
            });
        }
    }
    tokens.colors.primary_foreground = color("on-accent");
    tokens.colors.secondary = color("control");
    tokens.colors.secondary_foreground = color("ink");
    tokens.colors.muted = color("layer");
    tokens.colors.muted_foreground = color("ink-2");
    tokens.colors.accent = color("hover");
    tokens.colors.accent_foreground = color("ink");
    tokens.colors.destructive = color("danger");
    tokens.colors.destructive_foreground = color("on-danger");
    tokens.colors.border = color("stroke");
    tokens.colors.input = color("control");
    tokens.colors.ring = color("accent");
    tokens.typography.md.size = font(base_font_size());
    tokens.typography.sans = sans;
    theme.apply_semantic_tokens(&tokens);
    theme.colors.group_box = color("layer");
    theme.colors.list_hover = color("hover");
    // The workspace card paints the layer; the table itself stays clear.
    theme.colors.table = color("layer").opacity(0.);
    theme.colors.table_head = color("layer").opacity(0.);
    theme.colors.table_head_foreground = color("ink-2");
    theme.colors.table_hover = color("hover");
    theme.colors.table_row_border = color("stroke").opacity(0.);
    // Selected rows: the accent at 15%, with the mark drawn by the row itself
    // (`widgets::selection_mark`).
    theme.colors.table_active = theme.colors.primary.opacity(super::widgets::SELECTED_TINT);
    theme.colors.table_active_border = theme.colors.primary.opacity(0.);
    theme.list.active_highlight = true;
    // The library's danger role colours the caption close button: Windows red, white glyph.
    theme.colors.danger = rgb(0xc42b1c).into();
    theme.colors.danger_hover = rgb(0xc42b1c).into();
    theme.colors.danger_active = Hsla::from(rgb(0xc42b1c)).opacity(0.9);
    theme.colors.danger_foreground = gpui_kit::gpui::white();
    theme.colors.tab_foreground = color("ink-2");
    theme.colors.tab_active_foreground = color("ink");
    theme.colors.tab_active = color("control-checked");
    theme.colors.tab_bar = color("control");
    theme.colors.tab_bar_segmented = color("window-bg").blend(color("control"));
    theme.colors.switch = color("ink-3");
    theme.colors.switch_thumb = color("window-bg");
    theme.colors.table_even = color("layer").opacity(0.);
    theme.colors.title_bar = color("window-bg").opacity(0.);
    theme.colors.title_bar_border = color("stroke").opacity(0.);
    theme.colors.chart_1 = color("cpu");
    theme.colors.chart_2 = color("mem");
    theme.colors.chart_3 = color("io");
    theme.colors.chart_4 = color("net");
    theme.colors.chart_5 = color("gpu");
    theme.colors.chart_bullish = color("bat");
    // Dialogs dim the window with their own fading layer (`dialogs::Scrim`);
    // the component backdrop only takes the clicks outside them.
    theme.colors.overlay = color("scrim").opacity(0.);
    if eye() {
        // Component-level legacy colours otherwise stay on the library's blue
        // light palette; bring them into the warm eye-comfort palette too.
        let primary = theme.colors.primary;
        let on_primary = theme.colors.primary_foreground;
        let ink = color("ink");
        let ink2 = color("ink-2");
        let stroke = color("stroke");
        let layer = color("layer");
        let hover = color("hover");
        let control = color("control");
        let clear = Hsla { a: 0., ..ink };
        let flyout = Hsla {
            a: 1.,
            ..color("flyout")
        };
        let danger = theme.colors.danger;
        let danger_foreground = theme.colors.danger_foreground;
        let selected = primary.opacity(super::widgets::SELECTED_TINT);
        let info = color("cpu");
        let success = color("net");
        let warning = color("io");
        theme.colors.primary_hover = primary.opacity(0.9);
        theme.colors.primary_active = primary.opacity(0.8);
        theme.colors.secondary_hover = hover;
        theme.colors.secondary_active = hover;
        theme.colors.accordion = layer;
        theme.colors.button = control;
        theme.colors.button_hover = hover;
        theme.colors.button_active = hover;
        theme.colors.button_foreground = ink;
        theme.colors.button_primary = primary;
        theme.colors.button_primary_hover = primary.opacity(0.9);
        theme.colors.button_primary_active = primary.opacity(0.8);
        theme.colors.button_primary_foreground = on_primary;
        theme.colors.button_secondary = control;
        theme.colors.button_secondary_hover = hover;
        theme.colors.button_secondary_active = hover;
        theme.colors.button_secondary_foreground = ink;
        theme.colors.button_danger = danger;
        theme.colors.button_danger_hover = danger;
        theme.colors.button_danger_active = danger;
        theme.colors.button_danger_foreground = danger_foreground;
        theme.colors.button_info = info;
        theme.colors.button_info_hover = info.opacity(0.9);
        theme.colors.button_info_active = info.opacity(0.8);
        theme.colors.button_info_foreground = on_primary;
        theme.colors.button_success = success;
        theme.colors.button_success_hover = success.opacity(0.9);
        theme.colors.button_success_active = success.opacity(0.8);
        theme.colors.button_success_foreground = on_primary;
        theme.colors.button_warning = warning;
        theme.colors.button_warning_hover = warning.opacity(0.9);
        theme.colors.button_warning_active = warning.opacity(0.8);
        theme.colors.button_warning_foreground = on_primary;
        theme.colors.info = info;
        theme.colors.info_hover = info.opacity(0.9);
        theme.colors.info_active = info.opacity(0.8);
        theme.colors.info_foreground = on_primary;
        theme.colors.success = success;
        theme.colors.success_hover = success.opacity(0.9);
        theme.colors.success_active = success.opacity(0.8);
        theme.colors.success_foreground = on_primary;
        theme.colors.warning = warning;
        theme.colors.warning_hover = warning.opacity(0.9);
        theme.colors.warning_active = warning.opacity(0.8);
        theme.colors.warning_foreground = on_primary;
        theme.colors.link = primary;
        theme.colors.link_hover = primary.opacity(0.85);
        theme.colors.link_active = primary.opacity(0.75);
        theme.colors.caret = primary;
        theme.colors.selection = primary.opacity(0.25);
        theme.colors.list = clear;
        theme.colors.list_hover = hover;
        theme.colors.list_active = selected;
        theme.colors.list_active_border = primary;
        theme.colors.list_even = clear;
        theme.colors.list_head = layer;
        theme.colors.popover = flyout;
        theme.colors.popover_foreground = ink;
        theme.colors.group_box_foreground = ink;
        theme.colors.progress_bar = primary;
        theme.colors.scrollbar = clear;
        theme.colors.scrollbar_thumb = color("scroll-thumb");
        theme.colors.scrollbar_thumb_hover = color("scroll-thumb-hover");
        theme.colors.slider_bar = control;
        theme.colors.slider_thumb = primary;
        theme.colors.chart_grid = stroke;
        theme.colors.chart_bearish = color("temp");
        theme.colors.drag_border = primary;
        theme.colors.drop_target = primary.opacity(0.15);
        theme.colors.description_list_label = layer;
        theme.colors.description_list_label_foreground = ink2;
        theme.colors.skeleton = layer;
        theme.colors.sidebar = theme.colors.background;
        theme.colors.sidebar_foreground = ink;
        theme.colors.sidebar_primary = primary;
        theme.colors.sidebar_primary_foreground = on_primary;
        theme.colors.sidebar_accent = hover;
        theme.colors.sidebar_accent_foreground = ink;
        theme.colors.sidebar_border = stroke;
        theme.colors.tab = clear;
        theme.colors.table_foot = layer;
        theme.colors.status_bar = control;
        theme.colors.status_bar_border = stroke;
        theme.colors.window_border = stroke;
        theme.colors.red = danger;
        theme.colors.red_light = danger.opacity(0.6);
        theme.colors.green = success;
        theme.colors.green_light = success.opacity(0.6);
        theme.colors.blue = info;
        theme.colors.blue_light = info.opacity(0.6);
        theme.colors.yellow = warning;
        theme.colors.yellow_light = warning.opacity(0.6);
        theme.colors.magenta = color("mem");
        theme.colors.magenta_light = color("mem").opacity(0.6);
        theme.colors.cyan = color("cpu");
        theme.colors.cyan_light = color("cpu").opacity(0.6);
    }
    // Dialogs, menus and notices use an 8 px corner radius.
    theme.radius_lg = px(8.);
    theme.tokens = theme.colors.into();
    Theme::sync_base(cx);
    if backdrop_subpixel_text() {
        window.set_subpixel_backdrop(Some(color("window-bg").into()));
    }
}
/// Whether text on the Mica window is blended by colour channel, as on an
/// opaque window. The backdrop is taken to have the theme's window
/// background, the colour Mica has behind an inactive window and is tinted
/// from behind an active one. `ARGUS_GPUI_DISABLE_MICA_CLEARTYPE` keeps the
/// text in grayscale, to compare the two.
fn backdrop_subpixel_text() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| {
        crate::platform::supports_backdrop()
            && std::env::var_os("ARGUS_GPUI_DISABLE_MICA_CLEARTYPE").is_none()
    })
}
pub fn install_surface(cx: &mut App) {
    gpui_kit::base::Root::register_plugin(cx, |_, _| ProductSurface);
}
struct ProductSurface;
impl Render for ProductSurface {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}
impl gpui_kit::base::RootPlugin for ProductSurface {
    fn prepare(&mut self, window: &mut Window, _: &mut Context<Self>) {
        window.set_rem_size(dimension("unit"));
    }
    fn style(&self, surface: &mut Stateful<Div>, _: &mut Window, _: &mut App) {
        // Characters the interface family lacks (Chinese above all) fall back
        // through the theme's font list. Left to DirectWrite, an English system
        // locale renders Chinese in the Japanese Yu Gothic UI.
        surface.text_style().font_fallbacks = Some(font_fallbacks());
        // Keep changing readings stable across pages, dialogs and notices.
        surface.text_style().font_features = Some(tabular());
        // The page, dialogs and notices inherit the shared body line height.
        surface.text_style().line_height = Some(line_height());
        if crate::platform::supports_backdrop() {
            use gpui_kit::gpui::Refineable;
            surface
                .style()
                .refine(&StyleRefinement::default().bg(gpui_kit::gpui::transparent_black()));
        }
    }
}
pub fn design() -> &'static serde_json::Value {
    static DESIGN: std::sync::OnceLock<serde_json::Value> = std::sync::OnceLock::new();
    DESIGN.get_or_init(|| {
        serde_json::from_str(include_str!("../../../resources/theme.json")).expect("product theme")
    })
}
/// Large figures and titles use the display optical size where the system
/// has it, or the interface family the user chose.
pub fn display_font() -> SharedString {
    family(Kind::Display)
}
/// Addresses, ports, commands and code use the monospaced family.
pub fn mono_font() -> SharedString {
    family(Kind::Mono)
}
/// Hover hints: the family of the system's tooltips, which the interface's
/// native `title` tooltips used (or the interface family the user chose),
/// and the families for characters it lacks.
pub fn tooltip_font() -> (SharedString, FontFallbacks) {
    (family(Kind::Tooltip), fallbacks(Kind::Tooltip))
}
/// The interface families after the one in use, for characters it lacks.
fn font_fallbacks() -> FontFallbacks {
    fallbacks(Kind::Sans)
}

/// A family's part in the interface: a list in `resources/theme.json`'s
/// `fonts`, and the role whose chosen family takes its place.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Sans,
    Display,
    Mono,
    Tooltip,
}

impl Kind {
    const ALL: [Kind; 4] = [Kind::Sans, Kind::Display, Kind::Mono, Kind::Tooltip];

    fn key(self) -> &'static str {
        match self {
            Kind::Sans => "sans",
            Kind::Display => "display",
            Kind::Mono => "mono",
            Kind::Tooltip => "tooltip",
        }
    }

    fn role(self) -> FontRole {
        match self {
            Kind::Mono => FontRole::Mono,
            Kind::Sans | Kind::Display | Kind::Tooltip => FontRole::Interface,
        }
    }
}

/// What became of the family the user chose for a role, as last applied.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Chosen {
    /// None: the theme's families.
    Default,
    /// The family chosen is in use.
    Applied(SharedString),
    /// The system has no family by the name saved (uninstalled since, or the
    /// preferences came from another computer); the theme's are in use until
    /// it is installed again.
    Missing(SharedString),
    /// A symbol or icon font, or one without Latin letters, which cannot show
    /// the interface; the theme's are in use.
    Unsuitable(SharedString),
}

/// The families in use: the theme's first installed ones, with those the
/// user chose in their place.
struct Families {
    choice: [Option<SharedString>; 2],
    chosen: [Chosen; 2],
    kinds: [SharedString; 4],
}

thread_local! {
    /// The families the user chose, by `FontRole::index`; `apply` takes them up.
    static CHOICE: RefCell<[Option<SharedString>; 2]> = RefCell::default();
    /// The theme's own families, found once: what a choice falls back to.
    static THEME_FAMILIES: RefCell<Option<[SharedString; 4]>> = const { RefCell::new(None) };
    static FAMILIES: RefCell<Option<Families>> = const { RefCell::new(None) };
    /// The fallback lists by kind and interface language.
    static FALLBACKS: RefCell<HashMap<(u8, u8), FontFallbacks>> = RefCell::default();
    /// Changes with the families in use (`font_epoch`).
    static FONT_EPOCH: Cell<u32> = const { Cell::new(0) };
}

/// Sets the family the user chose for `role`, or none for the theme's; the
/// caller applies the theme again (`apply`), which takes it up, and redraws.
pub fn choose_font(role: FontRole, family: Option<String>) {
    CHOICE.with(|choice| choice.borrow_mut()[role.index()] = family.map(SharedString::from));
}

/// What became of the family chosen for `role` when the theme was last applied.
pub fn chosen_font(role: FontRole) -> Chosen {
    FAMILIES.with(|families| {
        families
            .borrow()
            .as_ref()
            .map_or(Chosen::Default, |families| {
                families.chosen[role.index()].clone()
            })
    })
}

/// The theme's own family for `role`: what is in use without a choice.
pub fn theme_font(role: FontRole) -> SharedString {
    let kind = match role {
        FontRole::Interface => Kind::Sans,
        FontRole::Mono => Kind::Mono,
    };
    THEME_FAMILIES
        .with(|families| families.borrow().as_ref().map(|f| f[kind as usize].clone()))
        .unwrap_or_else(|| listed(kind))
}

/// A number that changes whenever the families in use do: measurements
/// kept across frames (column widths, toolbar levels) compare it, as they
/// compare the font size.
pub fn font_epoch() -> u32 {
    FONT_EPOCH.get()
}

/// The family in use for `kind`; before the theme is applied (in tests), the
/// first of its theme list.
fn family(kind: Kind) -> SharedString {
    FAMILIES
        .with(|families| {
            families
                .borrow()
                .as_ref()
                .map(|families| families.kinds[kind as usize].clone())
        })
        .unwrap_or_else(|| listed(kind))
}

fn listed(kind: Kind) -> SharedString {
    SharedString::new_static(theme_list(kind.key()).first().copied().unwrap_or_default())
}

/// The names of a `fonts` list of the theme.
fn theme_list(key: &str) -> Vec<&'static str> {
    design()["fonts"][key]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(serde_json::Value::as_str)
        .collect()
}

/// The families of a kind's theme list after the one in use, then the
/// interface language's CJK families, for the characters it lacks.
fn fallbacks(kind: Kind) -> FontFallbacks {
    let locale = argus_core::i18n::locale();
    let key = (kind as u8, locale as u8);
    if let Some(cached) = FALLBACKS.with(|cache| cache.borrow().get(&key).cloned()) {
        return cached;
    }
    let script = match locale {
        argus_core::i18n::Locale::JaJp => "japanese",
        argus_core::i18n::Locale::KoKr => "korean",
        argus_core::i18n::Locale::ZhTw => "traditionalChinese",
        // Segoe UI Variable has no Hebrew; Segoe UI does.
        argus_core::i18n::Locale::HeIl => "hebrew",
        argus_core::i18n::Locale::ArSa => "arabic",
        _ => "fallback",
    };
    let fallbacks = FontFallbacks::from_fonts(argus_view_logic::fonts::fallbacks(
        &family(kind),
        &theme_list(kind.key()),
        &theme_list(script),
    ));
    FALLBACKS.with(|cache| cache.borrow_mut().insert(key, fallbacks.clone()));
    fallbacks
}

/// Finds the families in use when the choices changed since: the first of
/// each theme list that the system has (a missing family would otherwise
/// fall back to a proportional default), or the family chosen where it is
/// installed and can show the interface.
///
/// A family found missing stays so until Argus restarts: the text system
/// keeps the fallback it resolved to. One installed since, never asked for
/// before, is found (the text system reads the fonts again for it).
fn resolve_families(cx: &App) {
    let choice = CHOICE.with(|choice| choice.borrow().clone());
    if FAMILIES.with(|families| {
        families
            .borrow()
            .as_ref()
            .is_some_and(|families| families.choice == choice)
    }) {
        return;
    }
    let system = cx.text_system();
    // Resolved to itself and not to a fallback: the family is installed.
    let installed = |name: &str| {
        let id = system.resolve_font(&gpui_kit::font(name.to_string()));
        system
            .get_font_for_id(id)
            .is_some_and(|resolved| resolved.family.as_ref() == name)
    };
    let theme = THEME_FAMILIES.with(|families| {
        families
            .borrow_mut()
            .get_or_insert_with(|| {
                Kind::ALL.map(|kind| {
                    theme_list(kind.key())
                        .into_iter()
                        .find(|name| installed(name))
                        .map(SharedString::new_static)
                        .unwrap_or_else(|| {
                            if kind == Kind::Mono {
                                cx.theme().mono_font_family.clone()
                            } else {
                                cx.theme().font_family.clone()
                            }
                        })
                })
            })
            .clone()
    });
    let chosen = choice.clone().map(|name| match name {
        None => Chosen::Default,
        Some(name) if !installed(&name) => Chosen::Missing(name),
        Some(name) if crate::system_fonts::family_usable(&name) == Some(false) => {
            Chosen::Unsuitable(name)
        }
        Some(name) => Chosen::Applied(name),
    });
    let kinds = Kind::ALL.map(|kind| match &chosen[kind.role().index()] {
        Chosen::Applied(name) => name.clone(),
        _ => theme[kind as usize].clone(),
    });
    let changed = FAMILIES.with(|families| {
        let mut families = families.borrow_mut();
        let changed = families.as_ref().is_none_or(|old| old.kinds != kinds);
        *families = Some(Families {
            choice,
            chosen,
            kinds,
        });
        changed
    });
    if changed {
        FALLBACKS.with(|cache| cache.borrow_mut().clear());
        FONT_EPOCH.set(FONT_EPOCH.get().wrapping_add(1));
    }
}
pub fn dimension(key: &str) -> Pixels {
    px(design()["layout"][key].as_f64().expect("layout token") as f32)
}
thread_local! {
    /// The base font size (`fontSize`) over the theme's, see `font`.
    static FONT_SCALE: std::cell::Cell<f32> = const { std::cell::Cell::new(1.) };
}
/// The theme's base font size, which the interface's text sizes are written for.
pub fn base_font_size() -> f32 {
    design()["fontSize"].as_f64().expect("theme font size") as f32
}
/// The inherited line height is 1.4 times the font size.
/// GPUI's default (about 1.618) made wrapped text,
/// and the boxes it sizes, taller than the interface's.
pub fn line_height() -> DefiniteLength {
    // Read once and share across text layouts.
    static LINE_HEIGHT: std::sync::OnceLock<f32> = std::sync::OnceLock::new();
    relative(
        *LINE_HEIGHT
            .get_or_init(|| design()["lineHeight"].as_f64().expect("theme line height") as f32),
    )
}
/// A text size written for the theme's 13 px base, following the base font
/// size the user chose: the interface's `calc(N rem / 13)`. Spacing and
/// control sizes stay in pixels, as there.
pub fn font(size: f32) -> Pixels {
    px(size * FONT_SCALE.get())
}
/// A text size from the layout tokens (figures, titles), as `font`.
pub fn font_dimension(key: &str) -> Pixels {
    font(f32::from(dimension(key)))
}
/// Use the same family and fallbacks as the text drawn by the product surface.
pub fn text_run(text: &str, weight: FontWeight, cx: &App) -> TextRun {
    let mut font = gpui_kit::font(cx.theme().font_family.clone());
    font.fallbacks = Some(font_fallbacks());
    font.features = tabular();
    font.weight = weight;
    TextRun {
        len: text.len(),
        font,
        color: Hsla::default(),
        background_color: None,
        underline: None,
        strikethrough: None,
    }
}
/// Equal-width digits shared by rendered text and its width measurements.
pub fn tabular() -> FontFeatures {
    static FEATURES: std::sync::OnceLock<FontFeatures> = std::sync::OnceLock::new();
    FEATURES
        .get_or_init(|| FontFeatures(std::sync::Arc::new(vec![("tnum".into(), 1)])))
        .clone()
}
/// The width of one line of interface text at `size`.
pub fn text_width(text: &str, size: Pixels, window: &Window, cx: &App) -> Pixels {
    window
        .text_system()
        .layout_line(text, size, &[text_run(text, FontWeight::NORMAL, cx)], None)
        .width
}
/// How much taller a line of `size` px text at `line_height` gets at the
/// chosen font size: what the interface's content-sized boxes grew by, for
/// heights written here in pixels (zero at the default size).
pub fn text_growth(size: f32, line_height: f32) -> Pixels {
    (font(size) - px(size)) * line_height
}
/// Sets the base font size `font` scales to; the caller applies the theme
/// again (the component font size follows) and redraws.
pub fn set_font_size(size: f32) {
    FONT_SCALE.set(size / base_font_size());
}
pub fn heat_alpha(field: &str, value: f64) -> f32 {
    let heat = &design()["heat"];
    if matches!(field, "power" | "powerTrend") {
        // By the level shown, none for the lowest.
        let top = argus_core::power::LEVELS.len() - 1;
        let level = argus_core::power::level(value) as f64 / top as f64;
        return (level * heat["opacity"].as_f64().unwrap()) as f32;
    }
    let kind = match field {
        "cpu" | "cpuKernel" | "cpuUser" | "gpu" => "percent",
        "mem" | "workingSet" | "commit" | "gpuDedicated" | "gpuShared" => "memory",
        "io" | "ioRead" | "ioWrite" | "ioOther" | "diskRead" | "diskWrite" | "net"
        | "netReceived" | "netSent" => "rate",
        _ => return 0.,
    };
    let rule = &heat[kind];
    let minimum = rule["minimum"].as_f64().expect("heat threshold");
    if value < minimum || !value.is_finite() {
        return 0.;
    }
    let level = if kind == "rate" {
        (value / minimum + 1.).log10() / rule["logScale"].as_f64().unwrap()
    } else {
        value / rule["full"].as_f64().unwrap()
    };
    (level.clamp(0., 1.) * heat["opacity"].as_f64().unwrap()) as f32
}
/// The interface's slower motion, 250 ms on the Fluent move curve; still under reduced motion.
pub fn transition_slow(cx: &App) -> gpui_kit::base::motion::Transition {
    gpui_kit::base::motion::Transition::new(if cx.reduce_motion() {
        std::time::Duration::ZERO
    } else {
        std::time::Duration::from_millis(250)
    })
    .ease(gpui_kit::base::animation::cubic_bezier(0.33, 0., 0.1, 1.))
}
pub fn transition() -> gpui_kit::base::motion::Transition {
    gpui_kit::base::motion::Transition::new(motion_duration())
}
/// A CSS cubic-bezier timing function sampled at `t`.
pub fn bezier(x1: f32, y1: f32, x2: f32, y2: f32, t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    let curve = |a: f32, b: f32, s: f32| {
        let u = 1. - s;
        3. * u * u * s * a + 3. * u * s * s * b + s * s * s
    };
    // Solve x(s) = t by bisection; the curves used here are monotonic in x.
    let (mut low, mut high) = (0f32, 1f32);
    for _ in 0..24 {
        let mid = (low + high) / 2.;
        if curve(x1, x2, mid) < t {
            low = mid;
        } else {
            high = mid;
        }
    }
    curve(y1, y2, (low + high) / 2.)
}
/// `from` moved toward `to` by `t`, the way CSS animates and `color-mix`es
/// colours: premultiplied sRGB, alpha included. (`Hsla::blend` keeps the
/// first colour's alpha, so it cannot bring a translucent stroke to the accent.)
pub fn mix(from: Hsla, to: Hsla, t: f32) -> Hsla {
    let (a, b) = (Rgba::from(from), Rgba::from(to));
    let t = t.clamp(0., 1.);
    let alpha = a.a + (b.a - a.a) * t;
    if alpha <= 0. {
        return Hsla::transparent_black();
    }
    let channel = |x: f32, y: f32| (x * a.a + (y * b.a - x * a.a) * t) / alpha;
    Rgba {
        r: channel(a.r, b.r),
        g: channel(a.g, b.g),
        b: channel(a.b, b.b),
        a: alpha,
    }
    .into()
}
/// Fluent's decelerating entrance curve.
pub fn ease_out(t: f32) -> f32 {
    bezier(0.1, 0.9, 0.2, 1., t)
}
/// The page's entrance, which slides in without fading: an ease-out cubic.
/// Fluent's entrance curve leaves the move to a fade and front-loads it: a
/// page drawn in place at once jumped most of the way in its first frames,
/// then crept the last pixels.
pub fn ease_enter(t: f32) -> f32 {
    bezier(0.33, 1., 0.68, 1., t)
}
/// Fluent's accelerating exit curve.
pub fn ease_in(t: f32) -> f32 {
    bezier(0.7, 0., 1., 0.5, t)
}
/// Fluent's curve for things moving between two places.
pub fn ease_move(t: f32) -> f32 {
    bezier(0.33, 0., 0.1, 1., t)
}
/// A transition of `ms` milliseconds on one of the curves above.
pub fn fluent(ms: u64, curve: fn(f32) -> f32) -> gpui_kit::base::motion::Transition {
    gpui_kit::base::motion::Transition::new(std::time::Duration::from_millis(ms)).ease(curve)
}
pub fn motion_duration() -> std::time::Duration {
    let milliseconds = design()["light"]["t-med"]
        .as_str()
        .expect("motion duration")
        .trim_end_matches("ms")
        .parse()
        .expect("motion milliseconds");
    std::time::Duration::from_millis(milliseconds)
}
pub(super) fn parse_color(css: &str) -> Hsla {
    if let Some(hex) = css.strip_prefix('#') {
        return rgb(u32::from_str_radix(hex, 16).expect("theme hex color")).into();
    }
    let components = css
        .strip_prefix("rgb(")
        .and_then(|s| s.strip_suffix(')'))
        .expect("theme RGB color")
        .split_whitespace()
        .filter(|p| *p != "/")
        .map(|p| p.parse::<f32>().expect("theme color component"))
        .collect::<Vec<_>>();
    Rgba {
        r: components[0] / 255.,
        g: components[1] / 255.,
        b: components[2] / 255.,
        a: components.get(3).copied().unwrap_or(1.),
    }
    .into()
}
/// A product icon in `color`: the Lucide icon named for it (`assets`), in
/// the interface's stroke.
pub fn icon(name: &str, color: Hsla) -> Icon {
    glyph(name).text_color(color)
}
/// An icon in the text colour around it (`currentColor`), following hover.
/// In a right-to-left interface a chevron points the other way: what it
/// leads to (a submenu, a collapsed row's children, the next page) lies to
/// its left.
pub fn glyph(name: &str) -> Icon {
    let name = match name {
        "GoToIcon" | "ArrowRightIcon" if gpui_kit::gpui::is_right_to_left_interface() => {
            "ArrowLeftIcon"
        }
        "PanelIcon" if gpui_kit::gpui::is_right_to_left_interface() => "NavSideIcon",
        "PanelAutoIcon" if gpui_kit::gpui::is_right_to_left_interface() => "PanelAutoLeftIcon",
        "ChevronRight" if gpui_kit::gpui::is_right_to_left_interface() => "ChevronLeft",
        "ChevronLeft" if gpui_kit::gpui::is_right_to_left_interface() => "ChevronRight",
        name => name,
    };
    Icon::empty().path(super::assets::icon_path(name)).size_4()
}
pub fn label(key: &str) -> String {
    argus_core::i18n::text(key)
}
pub fn count(value: f64) -> String {
    crate::regional::count(value)
}
/// A grouped integer with plural selection independent of its separators.
pub fn counted(key: &str, value: u64, extra: &[(&str, &dyn std::fmt::Display)]) -> String {
    let display = crate::regional::digits(&value.to_string());
    let mut args: Vec<(&str, &dyn std::fmt::Display)> = vec![("count", &display)];
    args.extend_from_slice(extra);
    argus_core::i18n::format_count(key, value, &args)
}
/// A fractional quantity keeps its raw value for language-specific plural rules.
pub fn quantity(key: &str, value: f64) -> String {
    let display = crate::regional::numeric(value.to_string());
    argus_core::i18n::format_count(key, value, &[("count", &display)])
}
pub fn cpu(value: f64) -> String {
    if value < 0.05 {
        "0".into()
    } else if value >= 10. {
        crate::regional::number!("{value:.0}")
    } else {
        crate::regional::number!("{value:.1}")
    }
}
/// Memory in the chosen byte units (`ByteUnit::memory`).
pub fn memory(value: f64) -> String {
    ByteUnit::current().memory(value)
}
/// A size or, with `rate`, a rate in the chosen byte units; idle rates show a bare 0.
pub fn bytes(value: f64, rate: bool) -> String {
    if rate {
        ByteUnit::current().rate(value)
    } else {
        ByteUnit::current().size(value)
    }
}
/// An idle rate with its unit: "0 KB/s", or "0 Kbps" in bits.
pub fn idle_rate(bits: bool) -> String {
    if bits {
        "0 Kbps".into()
    } else {
        ByteUnit::current().rate_shown(0.)
    }
}
pub fn network(value: f64, bits: bool) -> String {
    if !bits {
        return bytes(value, true);
    }
    let mut amount = value * 8.;
    let mut unit = 0;
    let units = ["b/s", "Kbps", "Mbps", "Gbps", "Tbps"];
    while amount >= 1000. && unit + 1 < units.len() {
        amount /= 1000.;
        unit += 1;
    }
    crate::regional::number!("{amount:.1} {}", units[unit])
}

#[cfg(test)]
mod tests {
    use gpui_kit::gpui::LineWrapper;

    #[test]
    fn heat_is_limited_to_live_resource_usage() {
        for field in [
            "virtualSize",
            "peakWorkingSet",
            "pageFaults",
            "cpuTime",
            "ioReadTotal",
            "ioWriteTotal",
            "ioOtherTotal",
        ] {
            assert_eq!(super::heat_alpha(field, 2_199_023_255_552.), 0.);
        }
        for field in [
            "cpu",
            "gpu",
            "workingSet",
            "commit",
            "gpuDedicated",
            "gpuShared",
            "net",
            "io",
            "power",
            "powerTrend",
        ] {
            assert!(super::heat_alpha(field, 1_000_000_000.) > 0.);
        }
        // An idle process's power level has no heat.
        assert_eq!(super::heat_alpha("power", 0.), 0.);
        assert_eq!(
            super::bytes(2_199_023_255_552., false),
            crate::regional::numeric("2.0 TB".into())
        );
    }

    /// Every string in the Chinese and Japanese interface text.
    fn cjk_strings() -> Vec<String> {
        fn collect(value: &serde_json::Value, out: &mut Vec<String>) {
            match value {
                serde_json::Value::String(text) => out.push(text.clone()),
                serde_json::Value::Array(items) => items.iter().for_each(|v| collect(v, out)),
                serde_json::Value::Object(map) => map.values().for_each(|v| collect(v, out)),
                _ => {}
            }
        }
        let mut out = Vec::new();
        for locale in ["zh-CN", "zh-TW", "ja-JP"] {
            let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../locales")
                .join(locale);
            for entry in std::fs::read_dir(dir).expect("CJK locale") {
                let path = entry.expect("locale file").path();
                if path.extension().is_some_and(|e| e == "json") {
                    let text = std::fs::read_to_string(&path).expect("locale text");
                    collect(&serde_json::from_str(&text).expect("locale JSON"), &mut out);
                }
            }
        }
        out
    }

    /// Wrapped Chinese text keeps punctuation with its text:
    /// no line starts with closing punctuation or
    /// ends with opening punctuation, while ideographs still break.
    #[test]
    fn cjk_text_respects_punctuation() {
        let strings = cjk_strings();
        assert!(!strings.is_empty());
        let mut ideograph_breaks = 0;
        for text in &strings {
            let breaks: std::collections::HashSet<usize> =
                LineWrapper::break_indices(text).collect();
            let mut previous = None;
            for (index, after) in text.char_indices() {
                let Some(before) = previous.replace(after) else {
                    continue;
                };
                // A space or a line feed always ends its line.
                if before == ' ' || before == '\n' {
                    continue;
                }
                let allowed = breaks.contains(&index);
                assert!(
                    !(allowed && "。，、）」』】》”：；！？…".contains(after)),
                    "a line may start with {after:?} in {text:?}"
                );
                assert!(
                    !(allowed && "（「『【《“".contains(before)),
                    "a line may end with {before:?} in {text:?}"
                );
                let ideograph = |c: char| ('\u{4E00}'..='\u{9FFF}').contains(&c);
                if allowed && ideograph(before) && ideograph(after) {
                    ideograph_breaks += 1;
                }
            }
        }
        assert!(ideograph_breaks > 0);
    }

    /// The normal break rules for Chinese and Japanese text: small kana and
    /// the prolonged sound mark may start a line, a quotation mark stays with
    /// the text it encloses, ellipses and dashes stay together, and ideographs
    /// break from Latin words without a space.
    #[test]
    fn cjk_breaks_follow_the_normal_rules() {
        let allowed = |text: &str, before: &str| {
            assert!(text.starts_with(before));
            LineWrapper::break_indices(text).any(|index| index == before.len())
        };
        assert!(allowed("きゃく", "き"));
        assert!(allowed("カード", "カ"));
        let quoted = "选择“跟随系统”时";
        assert!(!allowed(quoted, "选择“"));
        assert!(allowed(quoted, "选择“跟"));
        assert!(!allowed(quoted, "选择“跟随系统"));
        assert!(!allowed("请稍候……完成", "请稍候"));
        assert!(!allowed("请稍候……完成", "请稍候…"));
        assert!(allowed("请稍候……完成", "请稍候……"));
        assert!(allowed("中文——中文", "中文"));
        assert!(!allowed("中文——中文", "中文—"));
        assert!(allowed("使用GPU加速", "使用"));
        assert!(allowed("使用GPU加速", "使用GPU"));
        assert!(!allowed("使用GPU加速", "使用G"));
    }
}
