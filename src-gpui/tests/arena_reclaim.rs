//! Exercise the vendored policy with a deterministic clock.
#[path = "../../vendor/gpui/src/argus_arena_reclaim.rs"]
mod reclaim;
use std::time::{Duration, Instant};

#[test]
fn releases_only_continuously_idle_suffixes() {
    let mut idle = reclaim::IdleChunks::default();
    let mut chunks = vec![1, 2, 3, 4, 5];
    let start = Instant::now();
    let at = |seconds| start + Duration::from_secs(seconds);
    idle.trim(&mut chunks, 2, || at(0));
    idle.trim(&mut chunks, 4, || at(13));
    idle.trim(&mut chunks, 1, || at(29));
    assert_eq!(chunks.len(), 5);
    idle.trim(&mut chunks, 2, || at(30));
    assert_eq!(chunks, [1, 2, 3, 4]);
    idle.trim(&mut chunks, 1, || at(31));
    idle.trim(&mut chunks, 1, || at(62));
    assert_eq!(chunks, [1, 2]);
    idle.trim(&mut chunks, 1, || panic!("no idle tail to time"));
}

#[test]
fn returning_to_the_large_view_cancels_the_countdown() {
    let mut idle = reclaim::IdleChunks::default();
    let mut chunks = vec![1, 2, 3, 4];
    let start = Instant::now();
    idle.trim(&mut chunks, 1, || start);
    idle.trim(&mut chunks, 4, || panic!("fully used"));
    idle.trim(&mut chunks, 1, || start + Duration::from_secs(45));
    assert_eq!(chunks.len(), 4);
    idle.trim(&mut chunks, 3, || start + Duration::from_secs(75));
    assert_eq!(chunks, [1, 2, 3]);
}
