//! Keep the blocking PDH provider on its original worker across suspend.
//! A request, its baseline and even a cached answer belong to one awake epoch.
use super::{
    BoundedWorker, CpuPower, EnergyPdhState, Instant, MeterPowerOrigin, MeterSample, SampleOutcome,
    meter_power, meter_request_ms, worker,
};
pub(super) use crate::standby::{Epoch, active};
use crate::standby::{POWER, Power};

type Reply = (Epoch, (i64, MeterSample));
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
        let gate = Power::default();
        let before = gate.active().unwrap();
        let value = (
            before,
            (
                123,
                MeterSample {
                    power: CpuPower {
                        package: Some(42.),
                        ..Default::default()
                    },
                    graphics_emi: false,
                },
            ),
        );
        let read = |new| {
            accept(&gate, Some(worker::Reading { value: &value, new }))
                .0
                .package
        };
        assert!(!gate.pause(false));
        assert_eq!(read(true), Some(42.));
        assert!(gate.pause(true));
        assert!(!gate.pause(true));
        assert_eq!(gate.active(), None);
        assert_eq!(read(false), None);
        assert!(gate.pause(false));
        assert_ne!(gate.active().unwrap(), before);
        assert_eq!(read(true), None);
        assert_eq!(read(false), None);
    }
}
