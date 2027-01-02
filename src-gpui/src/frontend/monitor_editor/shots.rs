//! Choices of the editor shown as what they are of: each is the monitor
//! itself with that choice made, drawn as on the taskbar or the desktop with
//! the readings and the values of the moment, never a drawing that stands for
//! it. A picture shows the part of the monitor its choice changes: its first
//! groups, or the group or the reading whose card is open.
use super::*;
use crate::frontend::crop::fitted;
use crate::frontend::monitors::BarImage;
use crate::settings::{
    DEFAULT_TILES_WIDTH, DeskStyle, DesktopMonitor, MonitorGroup, TaskbarMonitor,
};

/// A choice: what tests know it by, what it is called and what it changes.
pub(super) struct Pick {
    pub key: &'static str,
    pub name: String,
    pub patch: MonitorPatch,
    pub on: bool,
}

/// What of the monitor the pictures of some choices show.
#[derive(Clone, Debug)]
pub(super) enum View {
    /// Its first groups: so many, with at most so many readings each.
    First(usize, usize),
    /// The first group with a pair of rates, after its `first` group where
    /// that is another; with at most so many readings `each`, and the pair.
    Rates {
        first: bool,
        each: usize,
    },
    /// One group, by its id.
    Group(String),
    Reading(Reading),
}

/// How choices are set out: in lines `room` wide, their pictures at most
/// `high`, each at least `least` wide.
#[derive(Clone, Copy)]
pub(super) struct Frame {
    pub room: f32,
    pub high: f32,
    pub least: f32,
    /// A picture too high is drawn smaller, not cut short.
    pub whole: bool,
}

impl Frame {
    /// For pictures of the taskbar's monitor, which is as high as this.
    pub const BAR: f32 = 44.;
    /// Those of a tile, or of a group of the lists.
    pub const TILE: f32 = 116.;

    pub fn new(room: f32, high: f32) -> Self {
        Self {
            room,
            high,
            least: 150.,
            whole: true,
        }
    }

    /// How many of `count` stand beside each other, and how wide each is.
    fn across(self, count: usize) -> (u16, f32) {
        let fit = ((self.room + GAP) / (self.least + GAP)).floor().max(1.) as usize;
        let columns = fit.min(count.max(1));
        // Four stand two over two rather than three over one.
        let columns = if columns == 3 && count == 4 {
            2
        } else {
            columns
        };
        let each = (self.room - GAP * (columns - 1) as f32) / columns as f32;
        (columns as u16, each.floor())
    }

    /// In how many columns `count` choices stand, and the room of a picture.
    pub fn pictures(self, count: usize) -> (u16, Size<f32>) {
        let (columns, each) = self.across(count);
        (columns, size(each - 2. * AROUND, self.high))
    }
}

/// Between two choices, and around the picture in one.
const GAP: f32 = 8.;
const AROUND: f32 = 4.;
/// The least a picture is drawn at: its text stays easy to read.
const LEAST: f32 = 0.75;
/// The readings of a group the taskbar's pictures show at most.
const MOST: usize = 3;

/// How large a strip was laid out.
type Extent = Rc<Cell<Option<(f32, f32)>>>;

/// The pictures of the choices on show, by what tests know them by.
#[derive(Default)]
pub(super) struct Shots {
    bars: HashMap<String, BarImage>,
    /// How large a strip got when it was last laid out.
    strips: HashMap<String, Extent>,
    /// Those drawn since the others were let go of.
    drawn: HashSet<String>,
}

impl Shots {
    /// Lets go of the pictures that no longer show in `window`.
    pub fn tidy(&mut self, window: &mut Window) {
        let drawn = std::mem::take(&mut self.drawn);
        self.strips.retain(|key, _| drawn.contains(key));
        let gone = |(key, _): &(&String, &mut BarImage)| !drawn.contains(*key);
        for (_, image) in self.bars.iter_mut().filter(gone) {
            image.drop_from(window);
        }
        self.bars.retain(|key, _| drawn.contains(key));
    }
}

/// `choices` in lines of `columns`.
pub(super) fn beside_each_other<E: IntoElement>(columns: u16, choices: Vec<E>) -> AnyElement {
    div()
        .w_full()
        .grid()
        .grid_cols(columns)
        .gap(px(GAP))
        .children(choices)
        .into_any_element()
}

/// Whether a strip is laid out as another size than it `was`. It is measured
/// between whole pixels, which its place decides, and its size decides that:
/// what a pixel makes is none.
fn resized(was: Option<(f32, f32)>, now: Option<(f32, f32)>) -> bool {
    match (was, now) {
        (Some(was), Some(now)) => (was.0 - now.0).abs() > 1.5 || (was.1 - now.1).abs() > 1.5,
        _ => was != now,
    }
}

/// The groups of `all` that `view` shows.
fn seen(all: Vec<MonitorGroup>, view: &View) -> Vec<MonitorGroup> {
    match view {
        View::First(groups, each) => all
            .into_iter()
            .take(*groups)
            .map(|mut group| {
                group.readings.truncate(*each);
                group
            })
            .collect(),
        View::Rates { first, each } => {
            let pair = |group: &MonitorGroup| {
                let rates = |of: &Reading| of.metric.paired();
                group.readings.iter().position(rates)
            };
            let rates = all.iter().position(|group| pair(group).is_some());
            let Some(rates) = rates else {
                return if *first {
                    seen(all, &View::First(2, *each))
                } else {
                    Vec::new()
                };
            };
            all.into_iter()
                .enumerate()
                .filter(|(at, _)| *at == rates || *first && *at == 0)
                .map(|(_, mut group)| {
                    // Halves stand after one another in a group by hand.
                    let least = pair(&group).map_or(1, |at| at + 1);
                    let halved = group.readings.get(least);
                    let halved = halved.is_some_and(|next| {
                        next.rate.is_some() && next.whole() == group.readings[least - 1].whole()
                    });
                    let count = least + usize::from(halved);
                    group.readings.truncate(count.max(*each));
                    group
                })
                .collect()
        }
        View::Group(id) => all.into_iter().filter(|group| group.id == *id).collect(),
        View::Reading(reading) => {
            let is = |of: &Reading| of == reading || of.whole() == *reading;
            all.into_iter()
                .filter_map(|mut group| {
                    group.readings.retain(is);
                    (!group.readings.is_empty()).then_some(group)
                })
                .collect()
        }
    }
}

impl Desktop {
    /// The groups of `monitor` a picture of `view` shows; the processor and
    /// the memory while it shows none, or a disk for its rates.
    fn viewed(&self, monitor: Monitor, view: &View) -> Vec<MonitorGroup> {
        let groups = seen(self.groups_now(monitor), view);
        if !groups.is_empty() {
            return groups;
        }
        let stand_in: &[&str] = match view {
            View::Rates { first: false, .. } => &["disk"],
            _ => &["cpu", "memory"],
        };
        stand_in
            .iter()
            .copied()
            .filter_map(|key| Some(MonitorGroup::new(key, vec![Reading::parse(key)?])))
            .collect()
    }

    /// `view` of the taskbar's monitor as `patch` leaves it, known as `key`.
    fn bar_shot(
        &mut self,
        key: &str,
        view: &View,
        patch: &TaskbarMonitorPatch,
        window: &mut Window,
    ) -> Option<AnyElement> {
        let mut groups = self.viewed(Monitor::Taskbar, view);
        for group in &mut groups {
            group.readings.truncate(MOST);
        }
        let mut look = self.held.settings.taskbar_monitor.clone();
        patch.clone().apply(&mut look);
        look.set_groups(groups);
        self.bar_shot_of(key, &look, window)
    }

    /// The taskbar's monitor as `look` has it, known as `key`.
    pub(super) fn bar_shot_of(
        &mut self,
        key: &str,
        look: &TaskbarMonitor,
        window: &mut Window,
    ) -> Option<AnyElement> {
        let shots = &mut self.editor.shots;
        shots.drawn.insert(key.to_owned());
        let mut kept = shots.bars.remove(key).unwrap_or_default();
        let picture = self.bar_picture(look, &mut kept, window);
        self.editor.shots.bars.insert(key.to_owned(), kept);
        picture.map(|(picture, _)| picture)
    }

    /// `view` of the desktop's monitor as `patch` leaves it, known as `key`:
    /// tiles as wide as `room`, everything else as wide as it is.
    fn desk_shot(
        &mut self,
        key: &str,
        view: &View,
        patch: &DesktopMonitorPatch,
        room: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut look = self.held.settings.desktop_monitor.clone();
        patch.clone().apply(&mut look);
        look.set_groups(self.viewed(Monitor::Desktop, view));
        if look.style == DeskStyle::Tiles {
            // Two beside each other where the picture has the room.
            let two = f32::from(DEFAULT_TILES_WIDTH);
            let holds = matches!(view, View::First(2.., _)) && room >= two * LEAST;
            look.tiles_width = if holds { room.max(two) } else { room } as u16;
        }
        self.desk_shot_of(key, &look, window, cx)
    }

    /// The desktop's monitor as `look` has it, known as `key`.
    pub(super) fn desk_shot_of(
        &mut self,
        key: &str,
        look: &DesktopMonitor,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let shots = &mut self.editor.shots;
        shots.drawn.insert(key.to_owned());
        let extent = shots.strips.entry(key.to_owned()).or_default().clone();
        let was = extent.get();
        let picture = self.desk_picture(look, extent.clone(), None, window, cx);
        if look.layout == DeskLayout::Panel {
            return picture.element;
        }
        // A strip is as wide as it was laid out: known in the next frame.
        let owner = cx.entity().downgrade();
        let learnt = canvas(
            move |_, window, cx| {
                if resized(was, extent.get()) {
                    window.defer(cx, move |_, cx| {
                        let _ = owner.update(cx, |this, cx| this.notify_editor(cx));
                    });
                }
            },
            |_, _, _, _| {},
        );
        div()
            .relative()
            .child(picture.element)
            .child(learnt.absolute().size_0())
            .into_any_element()
    }

    /// What `patch` makes of `view`, in `room`, known as `key`, over what is
    /// behind the monitor there.
    pub(super) fn shot(
        &mut self,
        key: &str,
        patch: &MonitorPatch,
        view: &View,
        (room, whole): (Size<f32>, bool),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let (shown, behind) = match patch {
            MonitorPatch::Taskbar(patch) => (
                self.bar_shot(key, view, patch, window),
                monitors::taskbar_ground(crate::shell::taskbar_light()),
            ),
            MonitorPatch::Desktop(patch) => (
                Some(self.desk_shot(key, view, patch, room.width, window, cx)),
                self.stage_backdrop().ground(),
            ),
            MonitorPatch::Thresholds(_) => (None, self.nav.palette.layer),
        };
        div()
            .flex_1()
            .m(px(AROUND - 1.))
            .min_h(px(match patch {
                MonitorPatch::Taskbar(_) => room.height,
                _ => 0.,
            }))
            .rounded(px(4.))
            .bg(behind)
            .flex()
            .items_center()
            .justify_center()
            .children(shown.map(|shown| {
                let shown = fitted(shown, room, LEAST);
                if whole { shown } else { shown.cut_low() }
            }))
    }

    /// `picks` beside each other, known to tests as `<id>-<key>`: each what
    /// it makes of `view`, over its name.
    pub(super) fn editor_picks(
        &mut self,
        id: &str,
        picks: Vec<Pick>,
        view: &View,
        frame: Frame,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (columns, room) = frame.pictures(picks.len());
        let mut choices = Vec::with_capacity(picks.len());
        for pick in picks {
            let key = format!("{id}-{}", pick.key);
            let picture = self.shot(&key, &pick.patch, view, (room, frame.whole), window, cx);
            let Pick {
                name, patch, on, ..
            } = pick;
            let caption = div().px(px(4.)).text_center().child(name.clone());
            choices.push(
                self.pictured(key.into(), (name, on), picture, caption)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if !on {
                            this.change_monitor(patch.clone(), window, cx);
                        }
                    })),
            );
        }
        beside_each_other(columns, choices)
    }

    /// The choice `id`, called `name` and `on` or not: its `picture` over
    /// its `caption`.
    pub(super) fn pictured(
        &self,
        id: SharedString,
        (name, on): (String, bool),
        picture: Div,
        caption: Div,
    ) -> Button {
        let p = self.nav.palette;
        Button::new(id.clone())
            .relative()
            .min_w_0()
            .h_full()
            .flex_col()
            .items_stretch()
            .justify_start()
            .rounded(px(7.))
            .border_1()
            .border_color(if on { p.accent } else { p.stroke_strong })
            .bg(if on {
                p.accent.opacity(0.14)
            } else {
                p.control_face
            })
            .hover(move |card| {
                card.bg(if on {
                    p.accent.opacity(0.18)
                } else {
                    p.control_hover
                })
            })
            .active(move |card| card.bg(p.press))
            .role(Role::RadioButton)
            .aria_toggled(if on { Toggled::True } else { Toggled::False })
            .accessibility_label(name)
            .child(picture)
            .child(
                caption
                    .flex_none()
                    .pt(px(1.))
                    .pb(px(5.))
                    .text_size(theme::font(12.))
                    .line_height(theme::line_height())
                    .text_color(if on { p.ink } else { p.muted }),
            )
            .children(self.editor_anchor(id))
    }
}

#[cfg(test)]
mod tests {
    use super::{Frame, GAP, View, resized, seen};
    use crate::settings::{MonitorGroup, Reading};

    #[test]
    fn a_strip_that_is_a_pixel_off_is_as_large_as_it_was() {
        assert!(resized(None, Some((300., 40.))));
        assert!(!resized(Some((300., 40.)), Some((300.8, 40.))));
        assert!(resized(Some((300., 40.)), Some((302., 40.))));
        assert!(resized(Some((300., 40.)), Some((300., 58.))));
    }

    fn read(text: &str) -> Reading {
        Reading::parse(text).unwrap()
    }

    fn groups() -> Vec<MonitorGroup> {
        let group = |id: &str, of: &[&str]| {
            MonitorGroup::new(id, of.iter().map(|text| read(text)).collect::<Vec<_>>())
        };
        vec![
            group("cpu", &["cpu", "cpuTemperature", "cpuPower"]),
            group("memory", &["memory"]),
            group("network", &["network"]),
            group("disk", &["diskActive", "diskTemperature", "disk"]),
        ]
    }

    #[test]
    fn a_picture_shows_what_its_choice_changes() {
        let ids = |view: &View| {
            let shown = seen(groups(), view).into_iter();
            shown
                .map(|group| (group.id, group.readings.len()))
                .collect::<Vec<_>>()
        };
        let named = |of: &[(&str, usize)]| {
            let of = of.iter().map(|(id, count)| ((*id).to_owned(), *count));
            of.collect::<Vec<_>>()
        };
        assert_eq!(ids(&View::First(2, 2)), named(&[("cpu", 2), ("memory", 1)]));
        assert_eq!(ids(&View::Group("cpu".into())), named(&[("cpu", 3)]));
        let one = View::Reading(read("cpuPower"));
        assert_eq!(ids(&one), named(&[("cpu", 1)]));
        assert!(ids(&View::Group("gone".into())).is_empty());
        let rates = |first: bool| View::Rates { first, each: 2 };
        assert_eq!(ids(&rates(false)), named(&[("network", 1)]));
        assert_eq!(ids(&rates(true)), named(&[("cpu", 2), ("network", 1)]));
        // The pair shows however far down its group it is.
        let disk = groups().split_off(3);
        assert_eq!(seen(disk, &rates(true))[0].readings.len(), 3);
        // Without any, the first groups stand for the styles.
        let none = groups()[..2].to_vec();
        assert_eq!(seen(none.clone(), &rates(true)).len(), 2);
        assert!(seen(none, &rates(false)).is_empty());
    }

    #[test]
    fn a_pair_stands_for_its_rates() {
        let pair = read("network");
        let parted = vec![MonitorGroup::new("network", pair.halves())];
        let shown = seen(parted, &View::Reading(pair.clone()));
        assert_eq!(shown[0].readings, pair.halves());
    }

    #[test]
    fn choices_fill_the_lines_they_stand_in() {
        for room in [300., 344., 502., 517., 560.] {
            for count in 1..=6 {
                let (columns, each) = Frame::new(room, Frame::TILE).across(count);
                let taken = each * f32::from(columns) + GAP * f32::from(columns - 1);
                assert!(
                    taken <= room && usize::from(columns) <= count,
                    "{room}: {count}"
                );
                assert!(each >= 146., "{room}: {count}: {each}");
            }
        }
        assert_eq!(Frame::new(502., Frame::TILE).across(4).0, 2);
        assert_eq!(Frame::new(502., Frame::TILE).across(5).0, 3);
    }
}
