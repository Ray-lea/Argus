//! The strip's plain style: names and values in one low line and nothing
//! else, no bars, curves, boxes or lines between devices; the room between
//! them sets them apart. Two rates stand over one another in it, smaller. A
//! ▲ goes before a device one of whose readings is past a limit, and after a
//! rate that is.
use super::blocks::{
    Inks, MARK_GAP, Shown, figures, flow, shared_unit, stacked, warning, written, written_width,
};
use super::stack::Lettering;
use super::*;
use crate::settings::Gap;
use argus_view_logic::desk_blocks::{Block, Cell as Value, together};
use argus_view_logic::desk_spacing::Spaces;

/// The line's height: two rates, each half of it.
const LINE: f32 = 26.;
const NAME: f32 = 12.;
const AFTER_NAME: f32 = 5.;
/// The room at either end, over that over the line and under it.
const ENDS: f32 = 8.;

const FIRST: Face = Face {
    figure: 14.,
    unit: 11.5,
    display: false,
};
const OTHERS: Face = Face {
    figure: 12.,
    unit: 12.,
    display: false,
};
const RATES: Lettering = Lettering {
    face: Face {
        figure: 11.5,
        unit: 10.5,
        display: false,
    },
    weights: [FontWeight::SEMIBOLD, FontWeight::NORMAL],
    mark: (10.5, FontWeight::NORMAL),
};

/// After two rates, and after a value as wide as the room it keeps: about
/// what others keep for a third digit, for what follows to look as far away.
const AFTER: f32 = 6.;

/// ▲ before a device, in the room between it and the one before: nearer to
/// its name where that is narrow.
const WARNING: f32 = 7.;
const BEFORE: f32 = 9.;

pub(super) fn strip(
    shown: &Shown,
    room: f32,
    extent: Rc<Cell<Option<(f32, f32)>>>,
    window: &Window,
    cx: &App,
) -> Div {
    let spaces = Spaces::of(shown.look);
    let groups = shown.blocks.iter().map(|block| {
        let drawn = group(block, &shown.inks, &spaces, window, cx);
        set_down(drawn, shown.spots.as_ref(), block.first.clone())
    });
    let apart = [spaces.groups, spaces.edge];
    let around = [spaces.edge + ENDS, spaces.edge];
    flow(groups.collect(), room, apart, around, extent)
}

/// What says so of a device one of whose readings is past a limit; a rate
/// says it itself.
fn alarm(block: &Block, i: &Inks) -> Option<Div> {
    let past = |level: Level| {
        let mut values = block.cells();
        values.any(|value| !value.paired && value.level == level)
    };
    let level = [Level::Critical, Level::High]
        .into_iter()
        .find(|l| past(*l))?;
    warning(level, WARNING, i)
}

fn group(block: &Block, i: &Inks, spaces: &Spaces, window: &Window, cx: &App) -> Div {
    // Two that share a unit have it after the second.
    let shared = shared_unit(&block.main).is_some();
    let first = block.main.first().filter(|_| shared);
    let quiet = i.quiet();
    let one = |value: &Value, leads: bool| {
        let bare = first.is_some_and(|first| first.key == value.key);
        let text = |text: &str| match bare {
            true => figures(text),
            false => text.to_owned(),
        };
        let (face, weight, i) = match leads {
            true => (FIRST, FontWeight::SEMIBOLD, i),
            false => (OTHERS, FontWeight::NORMAL, &quiet),
        };
        let room = |of: &str| written_width(&text(of), face, weight, window, cx);
        let (widest, now) = (room(&value.widest), room(&value.text));
        // Words that stand for a value take more than it keeps.
        let room = match value.spares_a_digit() && now <= widest {
            true => widest,
            false => widest.max(now) + AFTER,
        };
        let mark = text_width(&value.mark, NAME, FontWeight::NORMAL, false, window, cx);
        let mark = if mark > 0. { mark + MARK_GAP } else { 0. };
        let drawn = div()
            .flex()
            .flex_none()
            .items_baseline()
            .min_w(px(mark + room))
            .when(mark > 0., |line| {
                let mark = i.write(value.mark.clone(), NAME, FontWeight::NORMAL, i.title());
                line.child(mark.mr(px(MARK_GAP)))
            })
            // The ▲ is the device's: here the colour is enough.
            .child(written(&text(&value.text), value, face, weight, i));
        noted(drawn, || value.key.clone())
    };
    let rates = |one: &Value, other: &Value| {
        let lines = stacked([one, other], RATES, [LINE / 2.; 2], i, window, cx);
        div()
            .flex()
            .flex_col()
            .flex_none()
            .pr(px(AFTER))
            .children(lines)
    };
    let values = together(block.cells(), true);
    // Beside two lines of rates the others keep to the middle.
    let paired = values.iter().any(|(_, other)| other.is_some());
    let level = |row: Div| match paired {
        true => row.items_center(),
        false => row.items_baseline(),
    };
    let leads = |value: &Value| block.main.iter().any(|first| first.key == value.key);
    let values = values.into_iter().map(|(value, other)| match other {
        Some(other) => rates(value, other),
        None => one(value, leads(value)),
    });
    let values = level(div().flex())
        .flex_none()
        .gap(px(spaces.within))
        .spaced(Gap::Within, spaces.within)
        .children(values);
    let name = (!block.brief.is_empty()).then(|| {
        let name = block.brief.clone();
        i.write(name, NAME, FontWeight::NORMAL, i.title())
            .mr(px(AFTER_NAME))
    });
    let line = level(div().flex())
        .flex_none()
        .line_height(theme::font(18.))
        .children(name)
        .child(values);
    div()
        .relative()
        .flex()
        .flex_none()
        .items_center()
        .h(theme::font(LINE))
        .child(line)
        .children(alarm(block, i).map(|mark| {
            mark.absolute()
                .left(px(-(spaces.groups + 1.).clamp(WARNING + 1., BEFORE)))
                .top_0()
                .bottom_0()
                .my_auto()
        }))
}
