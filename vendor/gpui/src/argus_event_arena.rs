//! Emitted events are drained at the end of an update. Most updates use
//! very little space, but an individual event can still need a full chunk.
use super::{Arena, NonZeroUsize};

impl Arena {
    pub(crate) fn for_events() -> Self {
        let mut arena = Self::new(16 * 1024);
        // A spill uses the same allocation path and size as before. Never
        // resize the first chunk while a queued effect can point into it.
        arena.chunk_size = NonZeroUsize::new(1024 * 1024).unwrap();
        arena
    }
}
