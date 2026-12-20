//! Keep the blocking PDH provider on its original worker across suspend.
//! A request, its baseline and even a cached answer belong to one awake epoch.
use super::{
    BoundedWorker, CpuPower, EnergyPdhState, Instant, MeterPowerOrigin, SampleOutcome, meter_power,
    meter_request_ms, worker,
};
use std::sync::atomic::{AtomicU64, Ordering};

static POWER: Power = Power(AtomicU64::new(0));

struct Power(AtomicU64);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Epoch(u64);

impl Power {
    fn pause(&self, paused: bool) {
        // Odd epochs are paused. Duplicate notifications leave the baseline intact.
        let _ = self.0.try_update(Ordering::AcqRel, Ordering::Acquire, |n| {
            (n & 1 != u64::from(paused)).then(|| n.wrapping_add(1))
        });
    }

    fn active(&self) -> Option<Epoch> {
        let n = self.0.load(Ordering::Acquire);
        (n & 1 == 0).then_some(Epoch(n))
    }
}

/// Called from the host's power notifications. Never waits for PDH.
pub fn set_energy_meter_paused(paused: bool) {
    POWER.pause(paused);
}

pub(super) fn active() -> Option<Epoch> {
    POWER.active()
}

impl Epoch {
    pub(super) fn current(self) -> bool {
        active() == Some(self)
    }
}

type Reply = (Epoch, (i64, CpuPower));
pub(super) type Worker = BoundedWorker<(Epoch, i64), Reply>;

pub(super) fn spawn() -> Option<Worker> {
    BoundedWorker::spawn(
        "argus-energy-pdh",
        "energy-meter",
        || match active() {
            Some(epoch) => Some(Some((epoch, EnergyPdhState::open(epoch)?))),
            None => Some(None),
        },
        |state, (epoch, request_ms): (Epoch, i64)| {
            // A delayed reply can dispatch a queued request after suspend.
            if !epoch.current() {
                return SampleOutcome::keep(None);
            }
            if let Some((base, meter)) = state
                && *base == epoch
            {
                let reply = meter.sample(epoch);
                return SampleOutcome {
                    value: reply.value.map(|power| (epoch, (request_ms, power))),
                    stop: reply.stop,
                };
            }
            // Discard the previous query on this thread. The first collection
            // after wake establishes a baseline; publish only the next one.
            *state = None;
            if epoch.current() {
                let Some(meter) = EnergyPdhState::open(epoch) else {
                    return SampleOutcome::stop(None);
                };
                *state = Some((epoch, meter));
            }
            SampleOutcome::keep(None)
        },
    )
}

pub(super) fn finish(
    worker: &mut Worker,
    started: Instant,
    epoch: Epoch,
) -> (CpuPower, MeterPowerOrigin) {
    if !epoch.current() {
        return Default::default();
    }
    let reading = worker.finish_poll(started, || (epoch, meter_request_ms()));
    accept(&POWER, reading)
}

fn accept(
    power: &Power,
    reading: Option<worker::Reading<'_, Reply>>,
) -> (CpuPower, MeterPowerOrigin) {
    meter_power(
        reading
            .filter(|r| Some(r.value.0) == power.active())
            .map(|r| worker::Reading {
                value: &r.value.1,
                new: r.new,
            }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suspend_rejects_late_and_cached_power_even_after_wake() {
        let gate = Power(AtomicU64::new(0));
        let before = gate.active().unwrap();
        let value = (
            before,
            (
                123,
                CpuPower {
                    package: Some(42.),
                    ..Default::default()
                },
            ),
        );
        let read = |new| {
            accept(&gate, Some(worker::Reading { value: &value, new }))
                .0
                .package
        };
        gate.pause(false);
        assert_eq!(read(true), Some(42.));
        gate.pause(true);
        gate.pause(true);
        assert_eq!(gate.active(), None);
        assert_eq!(read(false), None);
        gate.pause(false);
        assert_ne!(gate.active().unwrap(), before);
        assert_eq!(read(true), None);
        assert_eq!(read(false), None);
    }
}
