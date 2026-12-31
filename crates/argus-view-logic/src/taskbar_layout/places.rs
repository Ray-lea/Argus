//! Where a gap of the taskbar's monitor is, for its editor to point out: the
//! layout knows how wide its gaps are, not which of the room it leaves is
//! whose, so that the places are those which grow or shrink with it.
use super::*;

/// The least a place moves, pixels, to have been moved by the gap: rounding
/// moves some by one.
const MOVED: i32 = 2;

/// Where a text or a card is, and how far it moves as the gap changes.
#[derive(Clone, Copy)]
struct Piece {
    rect: [i32; 4],
    by: i32,
}

/// The places of `gap` among `groups`, laid out as `lay_out` does: pixels of
/// the image, left, top, right and bottom. None where it shows nowhere.
pub fn gap_places(
    groups: &[Group],
    height: i32,
    scale: f32,
    look: Look,
    gap: Gap,
    fonts: &impl Fonts,
) -> Vec<[i32; 4]> {
    let Some(width) = gap_width(look, gap, false) else {
        return Vec::new();
    };
    let laid = |width: Option<u8>| {
        let mut gaps = look.gaps;
        gaps.set(gap, width);
        lay_out(groups, height, scale, Look { gaps, ..look }, fonts, None)
    };
    let shown = lay_out(groups, height, scale, look, fonts, None);
    match gap {
        Gap::Groups => return shown.seams,
        Gap::Inside => return insides(&shown, fonts),
        Gap::Edge => return ends(&shown, fonts),
        _ => {}
    }
    // As far from what it is as it goes.
    let range = gap.range();
    let far = if width - range.start().min(&width) > range.end().saturating_sub(width) {
        *range.start()
    } else {
        *range.end()
    };
    let other = laid(Some(far));
    if other.runs.len() != shown.runs.len() {
        return Vec::new();
    }
    if gap == Gap::Rows {
        let moved = |(run, other): (&Run, &Run)| Piece {
            rect: written(run, fonts),
            by: other.baseline - run.baseline,
        };
        let runs = shown.runs.iter().zip(&other.runs).map(moved);
        return between_rows(&runs.collect::<Vec<_>>());
    }
    let moved = |(run, other): (&Run, &Run)| Piece {
        rect: written(run, fonts),
        by: other.x - run.x,
    };
    let runs = shown.runs.iter().zip(&other.runs).map(moved);
    along(&runs.collect::<Vec<_>>(), &cards(&shown))
}

/// Where `run` is written.
fn written(run: &Run, fonts: &impl Fonts) -> [i32; 4] {
    let below = run.size / 5;
    [
        run.x,
        run.baseline - fonts.cap(run.size).round() as i32 - below / 2,
        run.x + fonts.width(&run.text, run.size, run.value),
        run.baseline + below / 2,
    ]
}

/// The cards, tiles and capsules behind the readings.
fn cards(layout: &Layout) -> Vec<[i32; 4]> {
    let tiles = layout.tiles.iter().map(|tile| tile.rect);
    tiles
        .chain(layout.pills.iter().map(|pill| pill.rect))
        .collect()
}

/// Whether `inner` lies in `outer` along the taskbar.
fn holds(outer: &[i32; 4], inner: &[i32; 4]) -> bool {
    outer[0] <= inner[0] && inner[2] <= outer[2] + 1
}

/// The room in each card on either side of its text.
fn insides(layout: &Layout, fonts: &impl Fonts) -> Vec<[i32; 4]> {
    let texts = layout.runs.iter().map(|run| written(run, fonts));
    let texts = texts.collect::<Vec<_>>();
    let mut places = Vec::new();
    for card in cards(layout) {
        let inner = texts.iter().filter(|text| holds(&card, text));
        let ends = inner.fold(None, |ends: Option<(i32, i32)>, [left, _, right, _]| {
            let (from, to) = ends.unwrap_or((*left, *right));
            Some((from.min(*left), to.max(*right)))
        });
        if let Some((from, to)) = ends {
            let [left, top, right, bottom] = card;
            places.extend([[left, top, from, bottom], [to, top, right, bottom]]);
        }
    }
    wide(places)
}

/// The room before the first reading and after the last.
fn ends(layout: &Layout, fonts: &impl Fonts) -> Vec<[i32; 4]> {
    let texts = layout.runs.iter().map(|run| written(run, fonts));
    let from = texts.chain(cards(layout));
    let (first, last) = from.fold((layout.width, 0), |(first, last), [left, _, right, _]| {
        (first.min(left), last.max(right))
    });
    let (width, height) = (layout.width, layout.height);
    wide(vec![[0, 0, first, height], [last, 0, width, height]])
}

/// Those of `places` that have a size.
fn wide(mut places: Vec<[i32; 4]>) -> Vec<[i32; 4]> {
    places.retain(|[left, top, right, bottom]| right > left && bottom > top);
    places
}

/// The room between each two of `runs` in a line that changed: what follows
/// it moved further than what is before it.
fn along(runs: &[Piece], cards: &[[i32; 4]]) -> Vec<[i32; 4]> {
    let card = |of: [i32; 4]| cards.iter().find(|card| holds(card, &of)).copied();
    let mut places = Vec::new();
    for row in rows(runs) {
        for pair in row.windows(2) {
            let [before, next] = pair else { continue };
            if (next.by - before.by).abs() < MOVED {
                continue;
            }
            let (mut from, mut to) = (before.rect[2], next.rect[0]);
            // Up to the cards the two stand on, where those differ.
            let (one, other) = (card(before.rect), card(next.rect));
            if one != other {
                from = one.map_or(from, |card| card[2]);
                to = other.map_or(to, |card| card[0]);
            }
            let (top, bottom) = (
                before.rect[1].min(next.rect[1]),
                before.rect[3].max(next.rect[3]),
            );
            places.push([from, top, to, bottom]);
        }
    }
    wide(places)
}

/// `runs` in the lines they stand in, each from its start.
fn rows(runs: &[Piece]) -> Vec<Vec<Piece>> {
    let mut rows: Vec<Vec<Piece>> = Vec::new();
    for run in runs {
        // On one line, whatever its size: their feet are level.
        let row = rows.iter_mut().find(|row| {
            let foot = row.first().map_or(0, |first| first.rect[3]);
            (foot - run.rect[3]).abs() <= 3
        });
        match row {
            Some(row) => row.push(*run),
            None => rows.push(vec![*run]),
        }
    }
    for row in &mut rows {
        row.sort_by_key(|run| run.rect[0]);
    }
    rows
}

/// The room between two texts one over the other that changed.
fn between_rows(runs: &[Piece]) -> Vec<[i32; 4]> {
    let mut places = Vec::new();
    for over in runs {
        let [left, _, right, bottom] = over.rect;
        let under = runs.iter().filter(|under| {
            let [from, top, to, _] = under.rect;
            top >= bottom && from < right && to > left && (under.by - over.by).abs() >= 1
        });
        if let Some(under) = under.min_by_key(|under| under.rect[1]) {
            let [from, top, to, _] = under.rect;
            places.push([left.min(from), bottom, right.max(to), top]);
        }
    }
    wide(places)
}
