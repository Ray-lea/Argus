//! The process list's groups (users and categories): the colours of their
//! headings, the heading that stays at the top of the list while its group
//! scrolls under it, and a map of the groups on the scrollbar with the
//! group's name beside the thumb while the list scrolls.
//!
//! All three are drawn outside the list, so the list's stretch past its ends
//! (`ScrollBounce`) leaves them in place. The held headings are drawn over
//! the list by the view its rows are in (`TableBody`, or `TableFrame` while
//! the component draws the rows), which renders again whenever the list
//! does. The map and the name are drawn by the page with the scrollbar
//! (`Rail`), at the edge the list shows while the details pane slides. A
//! wheel glide moves the list's offset on in the list's own prepaint, after
//! the views have rendered: what follows the offset takes its place in its
//! prepaint (`Follow`, `Rail`), or it would trail the rows by a frame.
use super::*;

/// The name's height.
const NAME_HEIGHT: f32 = 24.;
/// How long the group's name stays beside the scrollbar once scrolling stops,
/// and how long it then takes to fade.
const NAME_HOLD: Duration = Duration::from_secs(1);
const NAME_FADE: Duration = Duration::from_millis(180);
/// A heading's tint over the list, and of the count beside its title.
pub(in crate::frontend) const HEADING_TINT: f32 = 0.08;
pub(in crate::frontend) const COUNT_TINT: f32 = 0.18;

/// A heading's colour.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Tone {
    Apps,
    Background,
    Windows,
    /// The list's n-th user who is not the system.
    User(usize),
    System,
}

impl Tone {
    pub(super) fn color(self, p: &Palette) -> Hsla {
        match self {
            Tone::Apps => p.group_apps,
            Tone::Background => p.group_background,
            Tone::Windows | Tone::System => p.group_windows,
            Tone::User(n) => p.group_users[n % p.group_users.len()],
        }
    }

    fn key(self) -> String {
        match self {
            Tone::Apps => "apps".into(),
            Tone::Background => "background".into(),
            Tone::Windows => "windows".into(),
            Tone::User(n) => format!("user{}", n + 1),
            Tone::System => "system".into(),
        }
    }
}

/// A user's or a category's group: its heading, and the rows up to the next
/// heading of its level or above.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Group {
    pub(super) heading: usize,
    pub(super) end: usize,
    /// A category rather than a user's group.
    pub(super) category: bool,
    pub(super) tone: Tone,
}

/// The groups of `rows`, in order.
pub(super) fn groups(rows: &[Row]) -> Vec<Group> {
    let mut users = 0;
    let headings: Vec<(usize, bool, Tone)> = rows
        .iter()
        .enumerate()
        .filter_map(|(index, row)| {
            let section = row.section?;
            let tone = match row.user {
                Some(user) if user.system => Tone::System,
                Some(_) => {
                    users += 1;
                    Tone::User(users - 1)
                }
                None => match section {
                    "apps" => Tone::Apps,
                    "windows" => Tone::Windows,
                    _ => Tone::Background,
                },
            };
            Some((index, row.user.is_none(), tone))
        })
        .collect();
    let mut out = vec![
        Group {
            heading: 0,
            end: rows.len(),
            category: false,
            tone: Tone::Background,
        };
        headings.len()
    ];
    let mut next_any = rows.len();
    let mut next_user = rows.len();
    for n in (0..headings.len()).rev() {
        let (heading, category, tone) = headings[n];
        // A category ends at any heading; a user's group at the next user's.
        let end = if category { next_any } else { next_user };
        out[n] = Group {
            heading,
            end,
            category,
            tone,
        };
        next_any = heading;
        if !category {
            next_user = heading;
        }
    }
    out
}

/// Up to two headings held at the top of the list (user heading, then category
/// heading), kept on the stack so scroll frames never heap-allocate for them.
#[derive(Clone, Copy, Default, Debug, PartialEq)]
struct HeldBands {
    items: [(usize, f32); 2],
    len: u8,
}

impl HeldBands {
    fn push(&mut self, band: (usize, f32)) {
        let index = usize::from(self.len);
        if index < self.items.len() {
            self.items[index] = band;
            self.len += 1;
        }
    }

    fn len(&self) -> usize {
        usize::from(self.len)
    }

    fn is_empty(&self) -> bool {
        self.len == 0
    }

    fn iter(&self) -> std::slice::Iter<'_, (usize, f32)> {
        self.items[..self.len()].iter()
    }
}

/// The headings held at the top of a list scrolled `scroll` down: the
/// user's, then the category's below it, each held while its group fills the
/// top and pushed up by the next heading. With how far down they reach.
fn held(groups: &[Group], count: usize, scroll: f32) -> (HeldBands, f32) {
    let mut bands = HeldBands::default();
    let mut stack = 0.;
    if count == 0 {
        return (bands, 0.);
    }
    for category in [false, true] {
        let at = (((scroll + stack) / ROW_HEIGHT).floor() as usize).min(count - 1);
        let Some(group) = groups
            .iter()
            .find(|group| group.category == category && group.heading <= at && at < group.end)
        else {
            continue;
        };
        if group.heading as f32 * ROW_HEIGHT >= scroll + stack {
            continue;
        };
        let y = (group.end as f32 * ROW_HEIGHT - scroll - ROW_HEIGHT).min(stack);
        if y <= -ROW_HEIGHT {
            continue;
        }
        bands.push((group.heading, y));
        stack = y + ROW_HEIGHT;
    }
    let covered: f32 = stack;
    (bands, covered.max(0.))
}

/// How far down the headings at the top of a list scrolled `scroll` down
/// keep the name beside the scrollbar, and the row it names: a whole row for
/// each heading, counted as half a pixel more of scrolling would hold them.
/// The headings in place at the very top count as they will once held, and
/// a heading pushed up by the next one counts until the next is held in its
/// place, so the name does not jump at either (`held` reaches less there).
fn reach(groups: &[Group], count: usize, scroll: f32) -> f32 {
    held(groups, count, scroll + 0.5).0.len() as f32 * ROW_HEIGHT
}

/// Where the name beside the scrollbar goes: by the thumb, as the bar draws
/// it (`scrollbar::Geometry`), below the headings at the top (`reach`).
fn name_top(scroll: f32, height: f32, max: f32, reach: f32) -> f32 {
    let total = height + max;
    let thumb = (height / total * height).round().max(17.).min(height);
    let middle = scroll / max.max(1.) * (height - thumb) + thumb / 2.;
    (middle - NAME_HEIGHT / 2.)
        .max(reach + 4.)
        .min(height - NAME_HEIGHT - 4.)
}

/// The scroll offset the list has this frame, once it has laid out.
fn scrolled(list: &ScrollHandle) -> f32 {
    f32::from(-list.offset().y).max(0.)
}

/// The name's opacity `since` the list last moved: whole for `NAME_HOLD`,
/// then fading out over `fade`.
fn name_opacity(since: Duration, fade: Duration) -> f32 {
    if since < NAME_HOLD {
        1.
    } else if since < NAME_HOLD + fade {
        1. - (since - NAME_HOLD).as_secs_f32() / fade.as_secs_f32()
    } else {
        0.
    }
}

/// How long the name takes to fade: at once while the system asks for less motion.
fn name_fade(cx: &App) -> Duration {
    if cx.reduce_motion() {
        Duration::ZERO
    } else {
        NAME_FADE
    }
}

/// The innermost of `groups` that row `index` is in.
fn innermost(groups: &[Group], index: usize) -> Option<Group> {
    groups
        .iter()
        .rev()
        .find(|group| group.heading <= index && index < group.end)
        .copied()
}

/// The group the name beside the scrollbar names in a list of `count` rows
/// scrolled `scroll` down, and the row it is at: the first row below the
/// headings at the top (`reach`).
fn named(groups: &[Group], count: usize, scroll: f32) -> Option<(Group, usize)> {
    let last = count.checked_sub(1)?;
    let row = (((scroll + reach(groups, count, scroll)) / ROW_HEIGHT).floor() as usize).min(last);
    innermost(groups, row).map(|group| (group, row))
}

/// `child`, moved down by what `shift` says as it prepaints: after the list
/// has moved its offset on for this frame, where the render saw the last one.
struct Follow<F> {
    child: AnyElement,
    shift: F,
}

impl<F: Fn() -> f32 + 'static> Element for Follow<F> {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.child.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let shift = (self.shift)();
        window.with_element_offset(point(px(0.), px(shift)), |window| {
            self.child.prepaint(window, cx)
        });
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child.paint(window, cx);
    }
}

/// What the rows' view draws over the list this frame.
#[derive(Default)]
pub(super) struct Overlay {
    /// Headings held at the top, the user's before the category's, and how
    /// far down from the list's top each is.
    bands: HeldBands,
    /// How far down the held headings reach.
    covered: f32,
    /// The list's height.
    height: f32,
}

/// The process list's groups and what scrolling shows of them.
#[derive(Default)]
pub(super) struct GroupView {
    pub(super) groups: Rc<Vec<Group>>,
    overlay: Overlay,
    last_scroll: Option<f32>,
    /// When the list last moved: the name beside the scrollbar shows until
    /// `NAME_HOLD` after, then fades.
    scrolled: Option<Instant>,
    /// Tells the view that draws the name when its hold is over.
    timer: Option<Task<()>>,
    /// The view that draws the map and the name beside the scrollbar (`Rail`).
    rail: Cell<Option<EntityId>>,
}

impl GroupView {
    /// The group headed by row `index`.
    pub(super) fn tone(&self, index: usize) -> Option<Tone> {
        self.groups
            .binary_search_by_key(&index, |group| group.heading)
            .ok()
            .map(|at| self.groups[at].tone)
    }

    /// The name's opacity at `now`.
    fn name_opacity(&self, now: Instant, fade: Duration) -> f32 {
        self.scrolled.map_or(0., |at| {
            name_opacity(now.saturating_duration_since(at), fade)
        })
    }

    /// Whether the pointer is over a held heading: the rows under it give no hints.
    /// The headings are drawn outside the list, so its stretch leaves them.
    pub(super) fn covers(&self, list: &ScrollHandle, stretch: Pixels, window: &Window) -> bool {
        let mut viewport = list.bounds();
        viewport.origin.y -= stretch;
        let at = window.mouse_position();
        self.overlay.covered > 0.
            && viewport.contains(&at)
            && at.y < viewport.top() + px(self.overlay.covered)
    }

    /// The groups, the headings held at the top and the name beside the
    /// scrollbar of `rows`, scrolled as `list` is now.
    fn diagnostics(&self, rows: &[Row], list: Option<&ScrollHandle>, fade: Duration) -> Value {
        let key = |index: usize| rows.get(index).map(|row| row.key.clone());
        let name = list
            .filter(|_| self.name_opacity(Instant::now(), fade) > 0.)
            .and_then(|list| named(&self.groups, rows.len(), scrolled(list)));
        json!({
            "groups": self.groups.iter().map(|group| json!({
                "key": key(group.heading),
                "tone": group.tone.key(),
                "rows": group.end - group.heading - 1,
            })).collect::<Vec<_>>(),
            "held": self.overlay.bands.iter().map(|(index, y)| json!({"key": key(*index), "y": y})).collect::<Vec<_>>(),
            "name": name.map(|(group, row)| json!({
                "key": key(group.heading),
                "index": row.saturating_sub(group.heading).max(1),
                "count": group.end - group.heading - 1,
            })),
        })
    }
}

impl NativeTable {
    /// Works out this frame's held headings from where the list is scrolled
    /// to, and notes when it moved for the name beside the scrollbar. Called
    /// by the view the rows are in, before the table renders.
    pub(super) fn plan_groups(&mut self, window: &mut Window, cx: &mut Context<TableState<Self>>) {
        let view = &mut self.group_view;
        view.overlay = Overlay::default();
        let (Some(list), false, false) = (
            self.list.as_ref(),
            view.groups.is_empty(),
            self.rows.is_empty(),
        ) else {
            view.last_scroll = None;
            return;
        };
        let height = f32::from(list.bounds().size.height);
        if height <= 0. {
            return;
        }
        let scroll = scrolled(list);
        let count = self.rows.len();
        let (bands, covered) = held(&view.groups, count, scroll);
        view.overlay = Overlay {
            bands,
            covered,
            height,
        };
        // The name beside the scrollbar shows from the first moved frame
        // until a second after the last. The page draws it (`Rail`), and
        // draws it again for this frame; once the hold is over, the page is
        // told to fade it.
        if view.last_scroll.is_some_and(|last| {
            crate::frontend::state::measurement_changed(px(last), px(scroll), window.scale_factor())
        }) {
            view.scrolled = Some(Instant::now());
            if view.timer.is_none() {
                view.timer = Some(cx.spawn(async move |table, cx| {
                    // Each move begins the hold again.
                    loop {
                        let Ok(left) = table.read_with(cx, |table, _| {
                            table
                                .delegate()
                                .group_view
                                .scrolled
                                .map_or(Duration::ZERO, |at| NAME_HOLD.saturating_sub(at.elapsed()))
                        }) else {
                            return;
                        };
                        if left.is_zero() {
                            break;
                        }
                        cx.background_executor()
                            .timer(left + Duration::from_millis(5))
                            .await;
                    }
                    let _ = table.update(cx, |table, cx| {
                        let view = &mut table.delegate_mut().group_view;
                        if let Some(rail) = view.rail.get() {
                            App::notify(cx, rail);
                        }
                        view.timer = None;
                    });
                }));
            }
        }
        view.last_scroll = Some(scroll);
    }

    /// The groups, the headings held at the top and the name beside the
    /// scrollbar (`inspect columns`).
    pub(super) fn group_diagnostics(&self, cx: &App) -> Value {
        self.group_view
            .diagnostics(&self.rows, self.list.as_ref(), name_fade(cx))
    }

    /// What the rows' view draws over the list, `top` down from the frame's
    /// top, where the list starts (`process_list_top`): the held headings.
    pub(super) fn group_overlay(
        &mut self,
        top: Pixels,
        window: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> Option<AnyElement> {
        let p = Palette::current(cx);
        let overlay = &self.group_view.overlay;
        let height = overlay.height;
        if height <= 0. || overlay.bands.is_empty() {
            return None;
        }
        let bands = overlay.bands;
        let last = bands.len().saturating_sub(1);
        let mut layer = div()
            .absolute()
            .left_0()
            .right_0()
            .top(top)
            .h(px(height))
            .overflow_hidden();
        for (n, &(heading, y)) in bands.iter().enumerate() {
            // The next heading pushes it up out of the layer as the list scrolls.
            let band = crate::frontend::crop::partly_shown(
                self.held_heading(heading, y, n == last, &p, window, cx),
                point(false, true),
            )
            .into_any_element();
            let (Some(list), groups, count) = (
                self.list.clone(),
                self.group_view.groups.clone(),
                self.rows.len(),
            ) else {
                layer = layer.child(band);
                continue;
            };
            // Where it is held now; out of sight once it no longer is.
            let shift = move || {
                held(&groups, count, scrolled(&list))
                    .0
                    .iter()
                    .find(|(at, _)| *at == heading)
                    .map_or(-y - 2. * ROW_HEIGHT, |(_, now)| now - y)
            };
            layer = layer.child(Follow { child: band, shift });
        }
        Some(layer.into_any_element())
    }

    /// A heading held at the top, `y` down from the list's top: the heading
    /// row as the list draws it, on an opaque face so the rows under it
    /// stay hidden. A press on it folds the group, as on the heading.
    fn held_heading(
        &mut self,
        heading: usize,
        y: f32,
        lowest: bool,
        p: &Palette,
        window: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> AnyElement {
        let tone = self
            .group_view
            .tone(heading)
            .map_or(p.accent, |tone| tone.color(p));
        let key = self.rows[heading].key.clone();
        let owner = self.owner.clone();
        let offset = self
            .horizontal
            .as_ref()
            .map_or(px(0.), |handle| handle.offset().x);
        // Each cell as the table wraps it (`render_cell`): the columns have no padding.
        let cell = |width: Pixels, content: AnyElement| {
            div()
                .w(width)
                .h_full()
                .flex_shrink_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_sm()
                .child(content)
        };
        let name_width = self.columns.first().map_or(px(0.), |column| column.width);
        let name = self.td_content(heading, 0, window, cx);
        let mut lane = div().absolute().top_0().left(offset).h_full().flex();
        for column in 1..self.fields.len().min(self.columns.len()) {
            let width = self.columns[column].width;
            let content = self.td_content(heading, column, window, cx);
            let content = self.arriving_cell(column, content);
            lane = lane.child(cell(width, content));
        }
        div()
            .id(("held-heading", heading))
            .absolute()
            .left_0()
            .right_0()
            .top(px(y))
            .h(px(ROW_HEIGHT))
            .flex()
            .bg(p.chart_surface.blend(tone.opacity(HEADING_TINT)))
            // The rows under it neither light up nor take the press; the wheel still scrolls.
            .block_mouse_except_scroll()
            .child(cell(name_width, name))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .relative()
                    .overflow_hidden()
                    // Scrolled across with the list's columns.
                    .child(crate::frontend::crop::partly_shown(
                        lane,
                        point(true, false),
                    )),
            )
            .when(lowest, |d| {
                d.child(
                    div()
                        .absolute()
                        .left_0()
                        .right_0()
                        .bottom_0()
                        .h(px(1.))
                        .bg(p.stroke_strong),
                )
            })
            .on_click(move |_, window, cx| {
                let owner = owner.clone();
                let key = key.clone();
                window.defer(cx, move |window, cx| {
                    let _ = owner.update(cx, |this, cx| {
                        this.act(FrontendAction::Fold(key), window, cx)
                    });
                });
            })
            .into_any_element()
    }
}

/// The groups along the scrollbar's track: each a line in its colour at the
/// track's outer edge, clear of the thumb (3 px in from both sides, 2 px
/// under the pointer), and fainter than it so the thumb stays the thing to
/// find; the group at the top of the list (headed by `current`) stronger
/// than the rest. `height` is the list's, `max` how far it scrolls.
fn marks(
    groups: &[Group],
    current: Option<usize>,
    p: &Palette,
    height: f32,
    max: f32,
) -> AnyElement {
    let total = height + max;
    // The innermost groups: groups are strictly nested in ascending heading
    // order, so a group contains an inner group iff the next heading lies
    // before its end.
    let leaves = groups.iter().enumerate().filter_map(|(i, group)| {
        let has_inner = groups
            .get(i + 1)
            .is_some_and(|next| next.heading > group.heading && next.heading < group.end);
        (!has_inner).then_some(group)
    });
    let mut track = div()
        .absolute()
        .top_0()
        .right_0()
        .w(px(scrollbar::SIZE))
        .h(px(height));
    for group in leaves {
        let top = group.heading as f32 * ROW_HEIGHT / total * height;
        let bottom = group.end as f32 * ROW_HEIGHT / total * height;
        let color = group.tone.color(p);
        track = track.child(
            div()
                .absolute()
                .right_0()
                .w(px(2.))
                .top(px(top + 1.))
                .h(px((bottom - top - 2.).max(2.)))
                .rounded(px(1.))
                .bg(color.opacity(if Some(group.heading) == current {
                    0.75
                } else {
                    0.3
                })),
        );
    }
    track.into_any_element()
}

/// What the name beside the scrollbar says for row `row` of `group`: the
/// group's title, and the row's place in it.
fn name_text(rows: &[Row], groups: &[Group], group: Group, row: usize) -> Option<(String, String)> {
    let title = &rows.get(group.heading)?.title;
    // A category in a user's group names the user too.
    let user = group
        .category
        .then(|| {
            groups.iter().find(|outer| {
                !outer.category && outer.heading < group.heading && group.heading < outer.end
            })
        })
        .flatten()
        .and_then(|outer| rows.get(outer.heading));
    let name = match user {
        Some(user) => tr!(
            "processes.groupIn",
            user = user.title.clone(),
            group = title.clone()
        ),
        None => title.clone(),
    };
    let place = tr!(
        "processes.groupPlace",
        index = row.saturating_sub(group.heading).max(1),
        total = group.end - group.heading - 1
    );
    Some((name, place))
}

/// The name beside the scrollbar's thumb, `top` down from the list's top.
fn name_tag(
    (name, place): (String, String),
    color: Hsla,
    top: f32,
    opacity: f32,
    p: &Palette,
) -> AnyElement {
    div()
        .absolute()
        .right(px(scrollbar::SIZE + 6.))
        .top(px(top))
        .h(px(NAME_HEIGHT))
        .px(px(10.))
        .flex()
        .items_center()
        .gap(px(6.))
        .rounded_full()
        .bg(p.raised)
        .border_1()
        .border_color(p.stroke_strong)
        .text_size(theme::font(12.))
        .text_color(p.ink)
        .whitespace_nowrap()
        .opacity(opacity)
        .child(div().size(px(8.)).rounded(px(2.)).flex_shrink_0().bg(color))
        .child(name)
        .child(div().text_color(p.faint).child(place))
        .into_any_element()
}

/// The process list's groups along its scrollbar, and while it scrolls the
/// name of the group at the top beside the thumb. The page draws it under
/// the bar (`Desktop::table_group_rail`), and like the bar it stays at the
/// edge the list shows while the details pane slides, where the table only
/// replays its last paint under a narrower clip. It reads the list as it
/// prepaints, after the list has laid out its rows and moved its offset on
/// for this frame: a fold or a step of a glide shows in the frame it
/// happens in, as the bar's thumb does.
pub(super) struct Rail {
    table: WeakEntity<TableState<NativeTable>>,
}

impl Rail {
    pub(super) fn new(table: &Entity<TableState<NativeTable>>) -> Self {
        Self {
            table: table.downgrade(),
        }
    }
}

impl Element for Rail {
    type RequestLayoutState = ();
    type PrepaintState = Option<AnyElement>;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        // No room taken: it is placed over the list as it prepaints.
        let mut style = Style {
            position: Position::Absolute,
            ..Default::default()
        };
        style.inset.top = px(0.).into();
        style.inset.left = px(0.).into();
        style.size.width = px(0.).into();
        style.size.height = px(0.).into();
        (window.request_layout(style, None, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let table = self.table.upgrade()?;
        let fade = name_fade(cx);
        let (list, stretch, groups, rows, opacity) = {
            let delegate = table.read(cx).delegate();
            if delegate.page != Page::Processes {
                return None;
            }
            // The view drawing the rail is told when the name is to fade.
            delegate.group_view.rail.set(Some(window.current_view()));
            (
                delegate.list.clone()?,
                delegate.stretch.get(),
                delegate.group_view.groups.clone(),
                delegate.rows.clone(),
                delegate.group_view.name_opacity(Instant::now(), fade),
            )
        };
        // A glide draws only the view around the list, which this is not:
        // meanwhile it asks for its own frames, as the bar does.
        if list.gliding() && table.entity_id() != window.current_view() {
            window.request_isolated_animation_frame();
        }
        // Beside the bar, which a stretch past an end leaves in place.
        let mut viewport = list.bounds();
        viewport.origin.y -= stretch;
        let height = f32::from(viewport.size.height);
        let max = f32::from(list.max_offset().y);
        if groups.is_empty() || rows.is_empty() || height <= 0. {
            return None;
        }
        let scroll = scrolled(&list);
        let count = rows.len();
        let at = named(&groups, count, scroll);
        let p = Palette::current(cx);
        let mut layer = div()
            .relative()
            .w(viewport.size.width)
            .h(viewport.size.height);
        if max >= 0.5 {
            layer = layer.child(marks(
                &groups,
                at.map(|(group, _)| group.heading),
                &p,
                height,
                max,
            ));
        }
        if opacity > 0. {
            if opacity < 1. {
                window.request_animation_frame();
            }
            if let Some((group, row)) = at
                && let Some(text) = name_text(&rows, &groups, group, row)
            {
                let top = name_top(scroll, height, max, reach(&groups, count, scroll));
                layer = layer.child(name_tag(text, group.tone.color(&p), top, opacity, &p));
            }
        }
        let mut element = layer.into_any_element();
        element.layout_as_root(
            size(
                AvailableSpace::Definite(viewport.size.width),
                AvailableSpace::Definite(viewport.size.height),
            ),
            window,
            cx,
        );
        element.prepaint_at(viewport.origin, window, cx);
        Some(element)
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        element: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(element) = element {
            element.paint(window, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Group, NAME_HOLD, ROW_HEIGHT, Tone, groups, held, name_opacity, named, reach};
    use crate::frontend::model::{Row, UserHeading};
    use std::sync::Arc;

    fn heading(section: &'static str, user: Option<UserHeading>) -> Row {
        let mut row = Row::service(Default::default(), format!("s:{section}"), String::new());
        row.section = Some(section);
        row.user = user;
        row
    }

    fn process() -> Row {
        Row::service(Arc::default(), "p".into(), String::new())
    }

    #[test]
    fn a_category_ends_at_the_next_heading_and_a_user_at_the_next_user() {
        let human = UserHeading {
            system: false,
            current: true,
            disconnected: false,
        };
        let system = UserHeading {
            system: true,
            current: false,
            disconnected: false,
        };
        let rows = vec![
            heading("user", Some(human)),
            heading("apps", None),
            process(),
            process(),
            heading("background", None),
            process(),
            heading("user", Some(system)),
            heading("windows", None),
            process(),
        ];
        assert_eq!(
            groups(&rows),
            vec![
                Group {
                    heading: 0,
                    end: 6,
                    category: false,
                    tone: Tone::User(0)
                },
                Group {
                    heading: 1,
                    end: 4,
                    category: true,
                    tone: Tone::Apps
                },
                Group {
                    heading: 4,
                    end: 6,
                    category: true,
                    tone: Tone::Background
                },
                Group {
                    heading: 6,
                    end: 9,
                    category: false,
                    tone: Tone::System
                },
                Group {
                    heading: 7,
                    end: 9,
                    category: true,
                    tone: Tone::Windows
                },
            ]
        );
    }

    #[test]
    fn a_list_without_headings_has_no_groups() {
        assert!(groups(&[process(), process()]).is_empty());
    }
    #[test]
    fn the_name_keeps_below_the_headings_at_the_top_without_jumping() {
        let human = UserHeading {
            system: false,
            current: true,
            disconnected: false,
        };
        // Three categories of three processes each.
        let mut rows = Vec::new();
        for section in ["apps", "background", "windows"] {
            rows.push(heading(section, None));
            rows.extend((0..3).map(|_| process()));
        }
        let categories = groups(&rows);
        let count = rows.len();
        // Unscrolled, the first heading is in place rather than held; the
        // background heading pushes the apps heading out from 90 to 120.
        assert_eq!(held(&categories, count, 0.).1, 0.);
        assert!(held(&categories, count, 105.).1 < ROW_HEIGHT);
        for scroll in [0., 0.25, 10., 89.5, 90., 105., 119.9, 120., 120.2, 150.] {
            assert_eq!(reach(&categories, count, scroll), ROW_HEIGHT, "at {scroll}");
        }
        // A user's heading and its first category's both sit at the top.
        let mut rows = vec![heading("user", Some(human))];
        for section in ["apps", "background"] {
            rows.push(heading(section, None));
            rows.extend((0..3).map(|_| process()));
        }
        let users = groups(&rows);
        for scroll in [0., 0.25, 10., 60., 75., 90., 100.] {
            assert_eq!(
                reach(&users, rows.len(), scroll),
                2. * ROW_HEIGHT,
                "at {scroll}"
            );
        }
    }

    #[test]
    fn the_name_names_the_first_row_below_the_headings_at_the_top() {
        let mut rows = Vec::new();
        for section in ["apps", "background"] {
            rows.push(heading(section, None));
            rows.extend((0..3).map(|_| process()));
        }
        let categories = groups(&rows);
        let count = rows.len();
        // Unscrolled, the apps heading stands where it is held: its first row.
        let (group, row) = named(&categories, count, 0.).expect("named");
        assert_eq!((group.heading, row), (0, 1));
        // Past the end, the last row: a list shorter than its view.
        let (group, row) = named(&categories, count, 1000.).expect("named");
        assert_eq!((group.heading, row), (4, count - 1));
        assert_eq!(named(&[], 0, 0.), None);
    }

    #[test]
    fn the_name_holds_after_the_last_move_then_fades() {
        let ms = std::time::Duration::from_millis;
        let fade = ms(180);
        assert_eq!(name_opacity(ms(0), fade), 1.);
        assert_eq!(name_opacity(NAME_HOLD - ms(1), fade), 1.);
        assert!((name_opacity(NAME_HOLD + ms(90), fade) - 0.5).abs() < 1e-3);
        assert_eq!(name_opacity(NAME_HOLD + fade, fade), 0.);
        // With less motion it goes at once.
        assert_eq!(name_opacity(NAME_HOLD, ms(0)), 0.);
    }
}
