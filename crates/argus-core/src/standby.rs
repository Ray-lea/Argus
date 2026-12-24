//! Process-local power gate shared by the host sampler and its workers.
//! A driver call already in progress finishes on its own thread.
use std::sync::atomic::{AtomicU64, Ordering};

pub(super) static POWER: Power = Power(AtomicU64::new(0));

#[derive(Default)]
pub(super) struct Power(AtomicU64);

/// Identifies one uninterrupted period of sampling.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Epoch(u64);

impl Power {
    pub(super) fn pause(&self, paused: bool) -> bool {
        // Odd epochs are paused. Duplicate notifications preserve the baseline.
        self.0
            .try_update(Ordering::AcqRel, Ordering::Acquire, |n| {
                (n & 1 != u64::from(paused)).then(|| n.wrapping_add(1))
            })
            .is_ok()
    }

    pub(super) fn active(&self) -> Option<Epoch> {
        let n = self.0.load(Ordering::Acquire);
        (n & 1 == 0).then_some(Epoch(n))
    }
}

/// Returns true when the host needs to wake the sampler and shell workers.
pub fn set_paused(paused: bool) -> bool {
    POWER.pause(paused)
}

pub fn active() -> Option<Epoch> {
    POWER.active()
}

/// Skip queued work and discard answers that crossed a power transition.
pub fn read<T>(sample: impl FnOnce() -> T) -> Option<T> {
    let epoch = active()?;
    let value = sample();
    epoch.current().then_some(value)
}

impl Epoch {
    pub fn current(self) -> bool {
        active() == Some(self)
    }
}
