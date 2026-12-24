//! The places the items of a flat list keep while its order is held: the
//! history page's list of the running processes, under the pointer. New
//! items follow those listed. The process list, with its headings and nested
//! rows, keeps its own (`model::Row::keep_places`).

use std::collections::HashMap;
use std::hash::Hash;

/// Moves the `items` that `held` lists to the front, in its order; the others
/// follow in the order they have. Whether that moved any of them.
pub fn keep_places<T, K: Eq + Hash>(items: &mut [T], held: &[K], key: impl Fn(&T) -> K) -> bool {
    if held.is_empty() {
        return false;
    }
    let places: HashMap<&K, usize> = held.iter().enumerate().map(|(i, k)| (k, i)).collect();
    let place = |item: &T| places.get(&key(item)).copied().unwrap_or(usize::MAX);
    let moved = !items.is_sorted_by_key(place);
    if moved {
        items.sort_by_cached_key(place);
    }
    moved
}

/// Cuts `items` to the first `room`, as many as `held` lists at most. Those
/// it lists stay, and the others only take the room they leave. Whether that
/// keeps out an item there was room for.
pub fn keep_listed<T, K: Eq + Hash>(
    items: &mut Vec<T>,
    room: usize,
    held: &[K],
    key: impl Fn(&T) -> K,
) -> bool {
    let kept_out = items
        .iter()
        .skip(room)
        .any(|item| held.contains(&key(item)));
    keep_places(items, held, key);
    items.truncate(room);
    kept_out
}

#[cfg(test)]
mod tests {
    use super::{keep_listed, keep_places};

    #[test]
    fn held_rows_keep_their_places_and_new_ones_follow() {
        let held = ["alpha", "gone", "beta", "gamma"];
        // As sorted now: another order, two new, one gone.
        let mut rows = vec!["new", "gamma", "alpha", "newer", "beta"];
        assert!(keep_places(&mut rows, &held, |row| *row));
        assert_eq!(rows, ["alpha", "beta", "gamma", "new", "newer"]);
        // In their places already.
        assert!(!keep_places(&mut rows, &held, |row| *row));
        // Nothing is held.
        let mut rows = vec!["beta", "alpha"];
        assert!(!keep_places(&mut rows, &[], |row| *row));
        assert_eq!(rows, ["beta", "alpha"]);
    }

    #[test]
    fn a_full_list_takes_new_rows_only_in_the_room_left() {
        let held = ["alpha", "beta", "gamma"];
        // A busier newcomer finds no room while all of them run.
        let mut rows = vec!["new", "gamma", "alpha", "beta", "idle"];
        assert!(keep_listed(&mut rows, 3, &held, |row| *row));
        assert_eq!(rows, ["alpha", "beta", "gamma"]);
        // One exits: the busiest of the others comes last.
        let mut rows = vec!["new", "gamma", "alpha", "idle"];
        assert!(!keep_listed(&mut rows, 3, &held, |row| *row));
        assert_eq!(rows, ["alpha", "gamma", "new"]);
        // Nothing is held: only the cut.
        let mut rows = vec!["new", "gamma", "alpha", "beta"];
        assert!(!keep_listed(&mut rows, 3, &[], |row| *row));
        assert_eq!(rows, ["new", "gamma", "alpha"]);
    }
}
