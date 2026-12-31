//! A known EC can publish voltages before enabling any tachometers. In
//! that case retry just the input table, never the LPC configuration key.
use std::cell::Cell;
use std::time::{Duration, Instant};

use super::{FAN_INPUT, MonitorIo, byte};

const RETRIES: [u64; 3] = [30, 30, 60];

#[derive(Clone, Copy)]
struct Pending {
    last: Instant,
    next: usize,
}

pub(super) struct FanInputs {
    mask: Cell<u16>,
    pending: Cell<Option<Pending>>,
}

fn scan(io: &impl MonitorIo) -> Option<u16> {
    let mut mask = 0;
    for index in 0..16 {
        let config = byte(io, FAN_INPUT + index)?;
        if config != 0xff && config & 0x80 != 0 {
            mask |= 1 << index;
        }
    }
    Some(mask)
}

impl FanInputs {
    pub(super) fn detect(io: &impl MonitorIo) -> Option<Self> {
        let mask = scan(io)?;
        Some(Self {
            mask: mask.into(),
            pending: (mask == 0)
                .then(|| Pending {
                    last: Instant::now(),
                    next: 0,
                })
                .into(),
        })
    }

    pub(super) fn enabled(&self) -> u16 {
        self.mask.get()
    }

    /// Called only after the customer ID has been checked for this sample.
    pub(super) fn refresh(&self, io: &impl MonitorIo, now: impl FnOnce() -> Instant) -> u16 {
        let Some(pending) = self.pending.get() else {
            return self.enabled();
        };
        let now = now();
        if now.duration_since(pending.last) < Duration::from_secs(RETRIES[pending.next]) {
            return 0;
        }
        // Discard an incomplete scan without losing the other EC sensors.
        let mask = scan(io).unwrap_or(0);
        self.mask.set(mask);
        let next = pending.next + 1;
        self.pending
            .set((mask == 0 && next < RETRIES.len()).then_some(Pending { last: now, next }));
        mask
    }
}
