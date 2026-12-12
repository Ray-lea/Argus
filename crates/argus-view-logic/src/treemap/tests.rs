//! The layout's geometric contract: area proportional to weight, no
//! overlaps, nothing outside the unit square, slivers dropped.
//!
//! The first nine cases mirror PerfScope's TreemapLayoutTests (MIT); the
//! last three cover what the port promises on top of them.

use super::{Item, Placed, Rect, squarify};

const EPSILON: f64 = 1e-9;

fn items(weights: &[(&str, f64)]) -> Vec<Item> {
    weights
        .iter()
        .map(|(key, weight)| Item {
            key: (*key).to_string(),
            weight: *weight,
        })
        .collect()
}

fn find<'a>(placed: &'a [Placed], key: &str) -> &'a Rect {
    &placed
        .iter()
        .find(|p| p.key == key)
        .unwrap_or_else(|| panic!("{key} missing"))
        .rect
}

/// A descending series like a real CPU or memory distribution.
fn sample(count: usize) -> Vec<Item> {
    (0..count)
        .map(|i| Item {
            key: format!("app{i}"),
            weight: 1000.0 / (i as f64 + 1.0),
        })
        .collect()
}

#[test]
fn empty_input_returns_nothing() {
    assert!(squarify(&[], 0.0).is_empty());
}

#[test]
fn single_item_fills_the_unit_square() {
    let placed = squarify(&items(&[("a", 42.0)]), 0.0);

    let rect = find(&placed, "a");
    assert!((rect.x - 0.0).abs() < EPSILON);
    assert!((rect.y - 0.0).abs() < EPSILON);
    assert!((rect.w - 1.0).abs() < EPSILON);
    assert!((rect.h - 1.0).abs() < EPSILON);
}

#[test]
fn area_follows_weight() {
    let placed = squarify(
        &items(&[("a", 50.0), ("b", 30.0), ("c", 15.0), ("d", 5.0)]),
        0.0,
    );
    assert_eq!(placed.len(), 4);

    for (key, weight) in [("a", 50.0), ("b", 30.0), ("c", 15.0), ("d", 5.0)] {
        let expected = weight / 100.0;
        assert!(
            (find(&placed, key).area() - expected).abs() < 1e-6,
            "{key}: {} vs {expected}",
            find(&placed, key).area(),
        );
    }
}

#[test]
fn rectangles_do_not_overlap() {
    let placed = squarify(&sample(23), 0.0);

    for (i, a) in placed.iter().enumerate() {
        for b in &placed[i + 1..] {
            let width = (a.rect.x + a.rect.w).min(b.rect.x + b.rect.w) - a.rect.x.max(b.rect.x);
            let height = (a.rect.y + a.rect.h).min(b.rect.y + b.rect.h) - a.rect.y.max(b.rect.y);
            assert!(
                !(width > EPSILON && height > EPSILON),
                "{} overlaps {} by {width} x {height}",
                a.key,
                b.key,
            );
        }
    }
}

#[test]
fn rectangles_stay_inside_the_unit_square() {
    let placed = squarify(&sample(40), 0.0);
    assert_eq!(placed.len(), 40);

    for Placed { key, rect } in &placed {
        assert!(rect.x >= -1e-6, "{key} left {}", rect.x);
        assert!(rect.y >= -1e-6, "{key} top {}", rect.y);
        assert!(
            rect.x + rect.w <= 1.0 + 1e-6,
            "{key} right {}",
            rect.x + rect.w
        );
        assert!(
            rect.y + rect.h <= 1.0 + 1e-6,
            "{key} bottom {}",
            rect.y + rect.h
        );
        assert!(
            rect.w > 0.0 && rect.h > 0.0,
            "{key} size {}x{}",
            rect.w,
            rect.h
        );
    }
}

#[test]
fn total_area_is_one() {
    let area: f64 = squarify(&sample(17), 0.0)
        .iter()
        .map(|p| p.rect.area())
        .sum();

    assert!((area - 1.0).abs() < 1e-6, "total area {area}");
}

#[test]
fn min_ratio_drops_fragments() {
    let placed = squarify(
        &items(&[("big", 1000.0), ("mid", 100.0), ("tiny", 1.0)]),
        0.01,
    );

    assert_eq!(placed.len(), 2);
    assert!(!placed.iter().any(|p| p.key == "tiny"));
}

#[test]
fn invalid_weights_are_skipped() {
    let placed = squarify(
        &items(&[
            ("ok", 10.0),
            ("zero", 0.0),
            ("negative", -5.0),
            ("nan", f64::NAN),
            ("infinite", f64::INFINITY),
        ]),
        0.0,
    );

    assert_eq!(placed.len(), 1);
    assert_eq!(placed[0].key, "ok");
}

#[test]
fn aspect_ratio_stays_sane() {
    // The point of squarifying: equal-ish weights must not become 1:100 strips.
    for Placed { key, rect } in squarify(&sample(30), 0.0) {
        let ratio = (rect.w / rect.h).max(rect.h / rect.w);
        assert!(
            ratio < 12.0,
            "{key} is {ratio} to 1 ({}x{})",
            rect.w,
            rect.h
        );
    }
}

// --- what the port promises on top of PerfScope ---

#[test]
fn output_follows_input_order() {
    let placed = squarify(&items(&[("small", 1.0), ("large", 100.0)]), 0.0);

    assert_eq!(
        placed.iter().map(|p| p.key.as_str()).collect::<Vec<_>>(),
        vec!["small", "large"],
        "rectangles come back in the caller's order, not by weight",
    );
}

#[test]
fn shuffling_the_input_keeps_the_areas() {
    let forward = squarify(&sample(25), 0.0);
    let mut reversed_items = sample(25);
    reversed_items.reverse();
    let reversed = squarify(&reversed_items, 0.0);

    for Placed { key, rect } in &forward {
        let other = find(&reversed, key);
        assert!(
            (rect.area() - other.area()).abs() < 1e-9,
            "{key}: {} vs {}",
            rect.area(),
            other.area(),
        );
    }
}

#[test]
fn five_hundred_items_keep_the_total_area() {
    let area: f64 = squarify(&sample(500), 0.0)
        .iter()
        .map(|p| p.rect.area())
        .sum();

    assert!((area - 1.0).abs() < 1e-6, "total area {area}");
}
