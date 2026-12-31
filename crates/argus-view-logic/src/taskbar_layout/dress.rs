//! What the taskbar monitor draws of its readings beside their text and
//! puts behind them: as its style does, or as chosen over that, for all of
//! them, a reading or a group.
use super::{BarGraph, BarPlate, End, Ends, Group, Layout, Look, Paint, Pill, Style};
use argus_core::monitors::Align;

/// What a reading, or the group it is in, has of its own.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Own {
    pub graph: Option<BarGraph>,
    /// Its group's.
    pub plate: Option<BarPlate>,
    pub align: Option<Align>,
    /// Its colour, in place of its device's.
    pub tone: Option<[u8; 3]>,
}

/// How far a value goes towards its limit, as a bar under its text.
#[derive(Clone, Debug, PartialEq)]
pub struct Meter {
    pub rect: [i32; 4],
    /// How much of it is filled, 0 to 1.
    pub share: f32,
    pub paint: Paint,
}

impl Group {
    /// The colour that marks it: its own, or its device's.
    pub(super) fn paint(&self) -> Paint {
        match self.own.tone {
            Some(own) => Paint::Custom(own),
            None => Paint::Tone(self.tone),
        }
    }

    /// How far the value in `row` goes towards its limit; with none, that
    /// of its one value or both of a pair's together.
    pub(super) fn share(&self, row: Option<usize>) -> f32 {
        let row = row.and_then(|row| self.pair.get(row));
        let last = row.unwrap_or(&self.history).last();
        last.copied()
            .filter(|share| share.is_finite())
            .unwrap_or(0.)
            .clamp(0., 1.)
    }
}

impl Look {
    /// What is drawn of `group`'s values.
    pub(super) fn graph(self, group: &Group) -> BarGraph {
        if self.bare {
            return BarGraph::None;
        }
        let own = group.own.graph.or(self.graph);
        own.unwrap_or(self.style.graph())
    }

    /// What lies behind it.
    pub(super) fn plate(self, group: &Group) -> BarPlate {
        if self.bare {
            return BarPlate::None;
        }
        let own = group.own.plate.or(self.plate);
        own.unwrap_or(self.style.plate())
    }

    /// Which side `group`'s lines keep to.
    pub(super) fn side(self, group: &Group) -> Align {
        group.own.align.unwrap_or(self.align)
    }

    /// How far what lies behind a group reaches beyond its text along the
    /// taskbar, logical pixels: where a style has a plate for a reading of
    /// its own, that has its own.
    pub(super) fn inside(self, group: &Group, vertical: bool) -> f32 {
        let own = match self.style {
            Style::Labels | Style::Figures => false,
            // Down a vertical taskbar it shows tiles.
            Style::Graphs => vertical,
            Style::Curves | Style::Capsules => true,
        };
        if own {
            return 0.;
        }
        self.dense(match (self.plate(group), vertical) {
            (BarPlate::None, _) => return 0.,
            (BarPlate::Card, false) => [4., 6., 9.],
            (BarPlate::Capsule, false) => [8., 11., 14.],
            (BarPlate::Card, true) => [2., 4., 6.],
            (BarPlate::Capsule, true) => [5., 8., 10.],
        })
    }
}

/// Puts what lies behind the groups that end at `ends`, the first of which
/// starts at `first`, behind each as a whole, from `top` to `bottom`.
pub(super) fn plates(
    layout: &mut Layout,
    groups: &[Group],
    ends: &[End],
    first: i32,
    [top, bottom]: [i32; 2],
    look: Look,
) {
    let mut from = first;
    for (index, end) in ends.iter().enumerate() {
        if index > 0 && !end.joined {
            from = ends[index - 1].x + end.gap;
        }
        if ends.get(index + 1).is_some_and(|next| next.joined) {
            continue;
        }
        let Some(group) = groups.get(end.place) else {
            continue;
        };
        if end.tail > 0 {
            layout.pills.push(Pill {
                rect: [from - end.tail, top, end.x + end.tail, bottom],
                dot: None,
                paint: group.paint(),
                plate: look.plate(group),
            });
        }
    }
}

impl Ends {
    /// How far what lies behind the group at `place` reaches beyond it.
    pub(super) fn inside(&self, place: usize) -> i32 {
        self.insides.get(place).copied().unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::super::{
        Cell, Fonts, Group, Layout, Look, Paint, Style, Tone, lay_out_column, lay_out_within,
    };
    use super::Own;
    use argus_core::monitors::{BarGraph, BarPlate, ColorMode};

    /// Every character as wide as half its size; capitals seven tenths of it.
    struct Half;

    impl Fonts for Half {
        fn width(&self, text: &str, size: i32, _value: bool) -> i32 {
            (text.chars().count() as i32 * size + 1) / 2
        }

        fn cap(&self, size: i32) -> f32 {
            size as f32 * 0.7
        }
    }

    const STYLES: [Style; 5] = [
        Style::Labels,
        Style::Graphs,
        Style::Curves,
        Style::Capsules,
        Style::Figures,
    ];

    fn reading(key: &str, tone: Tone, bunch: usize) -> Group {
        let cell = |label: &str| Cell {
            label: label.into(),
            key: key.into(),
            value: "41%".into(),
            widest: "100%".into(),
            ..Cell::default()
        };
        let paired = matches!(tone, Tone::Disk | Tone::Network);
        Group {
            cells: if paired {
                vec![cell("↓"), cell("↑")]
            } else {
                vec![cell("CPU")]
            },
            tone,
            history: vec![0.2, 0.5],
            pair: if paired {
                vec![vec![0.1, 0.25], vec![0.2, 0.75]]
            } else {
                Vec::new()
            },
            bunch: Some(bunch),
            ..Group::default()
        }
    }

    fn groups() -> Vec<Group> {
        vec![
            reading("cpu", Tone::Cpu, 0),
            reading("cpuTemperature", Tone::Cpu, 0),
            reading("network", Tone::Network, 0),
            reading("memory", Tone::Memory, 1),
            reading("disk", Tone::Disk, 2),
        ]
    }

    fn within([left, top, right, bottom]: [i32; 4], [a, b, c, d]: [i32; 4]) -> bool {
        left >= a && top >= b && right <= c && bottom <= d
    }

    /// What is drawn stays on the monitor, and what lies behind a group
    /// holds all its text.
    fn check(layout: &Layout, plates: usize, what: &str) {
        let all = [0, 0, layout.width, layout.height];
        let rects = (layout.pills.iter().map(|pill| pill.rect))
            .chain(layout.tiles.iter().map(|tile| tile.rect))
            .chain(layout.meters.iter().map(|meter| meter.rect))
            .chain(layout.bands.iter().map(|band| band.curve));
        for rect in rects {
            assert!(within(rect, all), "{what}: {rect:?} in {all:?}");
            assert!(rect[0] < rect[2] && rect[1] < rect[3], "{what}: {rect:?}");
        }
        let drawn = layout.pills.iter().map(|pill| (pill.rect, pill.plate));
        let drawn = drawn.chain(layout.tiles.iter().map(|tile| (tile.rect, tile.plate)));
        let drawn = drawn.filter(|(_, plate)| *plate != BarPlate::None);
        let drawn = drawn.map(|(rect, _)| rect).collect::<Vec<_>>();
        assert_eq!(drawn.len(), plates, "{what}");
        for (index, one) in drawn.iter().enumerate() {
            let apart = |other: &[i32; 4]| {
                one[2] <= other[0] || other[2] <= one[0] || one[3] <= other[1] || other[3] <= one[1]
            };
            assert!(drawn[index + 1..].iter().all(apart), "{what}: {drawn:?}");
        }
        if plates > 0 {
            for run in &layout.runs {
                let width = Half.width(&run.text, run.size, run.value);
                let cap = Half.cap(run.size) as i32;
                let text = [run.x, run.baseline - cap, run.x + width, run.baseline];
                assert!(
                    drawn.iter().any(|plate| within(text, *plate)),
                    "{what}: {run:?} on {drawn:?}"
                );
            }
        }
    }

    #[test]
    fn every_graph_and_plate_goes_with_every_style() {
        let groups = groups();
        for style in STYLES {
            for graph in BarGraph::ALL {
                for plate in BarPlate::ALL {
                    for rows in [1, 2] {
                        let look = Look {
                            style,
                            graph: Some(graph),
                            plate: Some(plate),
                            rows,
                            ..Look::default()
                        };
                        // A plate a reading, or one a group.
                        let own = matches!(style, Style::Curves | Style::Capsules);
                        let plates = |shown: usize, tiles: bool| match plate {
                            BarPlate::None => 0,
                            _ if own || tiles => shown,
                            _ => [0, 1, 1, 1, 2, 3][shown],
                        };
                        let what = format!("{style:?} {graph:?} {plate:?} {rows}");
                        let along = |room| lay_out_within(&groups, 48, 1., look, &Half, None, room);
                        let whole = along(i32::MAX);
                        check(&whole, plates(5, false), &what);
                        assert_eq!(whole.meters.is_empty(), graph != BarGraph::Bar, "{what}");
                        let curves = whole.bands.len()
                            + whole.tiles.iter().filter(|t| !t.history.is_empty()).count();
                        assert_eq!(curves == 0, graph != BarGraph::Curve, "{what}");
                        for room in (1..=whole.width).rev().step_by(9) {
                            let cut = along(room);
                            assert!(cut.width <= room, "{what} in {room}: {}", cut.width);
                            check(&cut, plates(5 - cut.cut.len(), false), &what);
                        }

                        let down = |room| lay_out_column(&groups, 62, 1., look, &Half, None, room);
                        let whole = down(i32::MAX);
                        let tiles = style == Style::Graphs;
                        check(&whole, plates(5, tiles), &what);
                        for room in (1..=whole.height).rev().step_by(9) {
                            let cut = down(room);
                            assert!(cut.height <= room, "{what} in {room}: {}", cut.height);
                            check(&cut, plates(5 - cut.cut.len(), tiles), &what);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn a_reading_and_a_group_have_their_own() {
        let mut groups = groups();
        groups[1].own = Own {
            graph: Some(BarGraph::Bar),
            tone: Some([1, 2, 3]),
            ..Own::default()
        };
        groups[3].own.plate = Some(BarPlate::Capsule);
        let look = Look {
            style: Style::Figures,
            ..Look::default()
        };
        let layout = lay_out_within(&groups, 48, 1., look, &Half, None, i32::MAX);
        let [meter] = layout.meters.as_slice() else {
            panic!("{:?}", layout.meters);
        };
        assert_eq!((meter.share, meter.paint), (0.5, Paint::Custom([1, 2, 3])));
        let [pill] = layout.pills.as_slice() else {
            panic!("{:?}", layout.pills);
        };
        assert_eq!(
            (pill.plate, pill.paint),
            (BarPlate::Capsule, Paint::Tone(Tone::Memory))
        );
        // Its name is in its colour however the others' are; its value only
        // where values have their devices'.
        let painted = |look: Look| {
            let runs = lay_out_within(&groups, 48, 1., look, &Half, None, i32::MAX).runs;
            let own = runs
                .iter()
                .filter(|run| run.paint == Paint::Custom([1, 2, 3]));
            own.map(|run| run.value).collect::<Vec<_>>()
        };
        let plain = Look {
            label_color_mode: ColorMode::Monochrome,
            ..look
        };
        assert_eq!(painted(plain), [false]);
        let coloured = Look {
            value_color_mode: ColorMode::Colored,
            ..look
        };
        assert_eq!(painted(coloured), [false, true, true]);
    }

    #[test]
    fn a_taskbar_too_low_for_two_rows_shows_text_alone() {
        let mut groups = groups();
        groups[0].own.graph = Some(BarGraph::Curve);
        let look = Look {
            graph: Some(BarGraph::Bar),
            plate: Some(BarPlate::Card),
            ..Look::default()
        };
        let layout = lay_out_within(&groups, 30, 1., look, &Half, None, i32::MAX);
        assert!(!layout.runs.is_empty());
        assert!(layout.meters.is_empty() && layout.pills.is_empty() && layout.bands.is_empty());
    }
}
