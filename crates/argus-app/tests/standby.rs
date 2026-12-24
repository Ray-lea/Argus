//! A separate process owns the power gate and a real Windows sampler.
#![cfg(windows)]

use argus_app::{
    channel::Channel,
    sampler::{Control, Sampler, activity},
};
use argus_core::{Collector, MetaStore, standby};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

#[test]
#[ignore = "real Windows collector integration, run explicitly with --ignored"]
fn standby_blocks_periodic_and_forced_samples_but_keeps_control_responsive() {
    let late = standby::read(|| {
        assert!(standby::set_paused(true));
        assert!(standby::read(|| panic!("read while suspended")).is_none());
        assert!(standby::set_paused(false));
    });
    assert!(late.is_none());
    let sampler = Sampler::spawn(
        || Collector::new(MetaStore::new()),
        Arc::new(argus_service::RuleRunner::inactive()),
    );
    let power = |paused| {
        assert!(standby::set_paused(paused));
        sampler.send(Control::Standby(paused));
    };
    let (tx, rx) = mpsc::channel();
    let slow = Duration::from_secs(30);
    sampler.send(Control::SetInterval(slow));
    sampler.send(Control::Subscribe(Channel::new(
        move |snapshot: argus_core::Snapshot| {
            tx.send(snapshot.seq)?;
            Ok(())
        },
    )));
    let first = rx.recv_timeout(slow).unwrap();
    power(true);
    sampler.send(Control::SetInterval(Duration::from_millis(250)));
    sampler.send(Control::Refresh);
    let (tx, barrier) = mpsc::channel();
    sampler.send(Control::PauseHistory(tx));
    barrier.recv_timeout(Duration::from_secs(5)).unwrap();
    let count = activity().samples;
    assert!(rx.recv_timeout(Duration::from_secs(1)).is_err());
    assert_eq!(activity().samples, count);
    sampler.send(Control::SetInterval(slow));
    power(false);
    let next = rx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(next, first + 1);

    // A user-paused view stays paused through a second sleep/wake cycle.
    sampler.send(Control::SetPaused(true));
    power(true);
    power(false);
    let start = Instant::now();
    while activity().samples == count + 1 {
        assert!(start.elapsed() < Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(rx.recv_timeout(Duration::from_millis(100)).is_err());
    assert!(activity().paused);
    power(true);
    let (tx, done) = mpsc::channel();
    sampler.send(Control::Shutdown(tx));
    done.recv_timeout(Duration::from_secs(5)).unwrap();
}
