//! The real Windows sampler records into a temp folder of the test's own.
#![cfg(windows)]

use argus_app::{
    channel::Channel,
    sampler::{Control, Sampler},
};
use argus_core::history::{self, HistoryRecorder};
use argus_core::{Collector, MetaStore};
use std::sync::{Arc, mpsc};
use std::time::Duration;

const HOUR: i64 = 3_600_000;

/// Imported settings switch recording off between two runs, so that no marker
/// tells of it.
#[test]
#[ignore = "real Windows collector integration, run explicitly with --ignored"]
fn a_run_without_recording_is_told_as_off_once_recording_is_switched_on() {
    let dir = std::env::temp_dir().join(format!("argus-sampler-off-{}", std::process::id()));
    history::prepare_directory(&dir, None).unwrap();
    let mut earlier = Collector::new(MetaStore::new()).sample();
    earlier.timestamp -= HOUR;
    let before = earlier.timestamp;
    let mut rec = HistoryRecorder::new(dir.clone());
    rec.record(&earlier);
    rec.stop(false);

    let sampler = Sampler::spawn(
        || Collector::new(MetaStore::new()),
        Arc::new(argus_service::RuleRunner::inactive()),
    );
    let (tx, rx) = mpsc::channel();
    sampler.send(Control::SetHistoryDir(None));
    sampler.send(Control::Subscribe(Channel::new(
        move |snapshot: argus_core::Snapshot| {
            tx.send(snapshot.timestamp)?;
            Ok(())
        },
    )));
    let next = || rx.recv_timeout(Duration::from_secs(30)).unwrap();
    let launched = next();
    let mut on = launched;
    while on < launched + 3000 {
        on = next();
    }
    sampler.send(Control::SetHistoryDir(Some(dir.clone())));
    let mut now = on;
    while now < on + 3000 {
        now = next();
    }
    let (tx, done) = mpsc::channel();
    sampler.send(Control::Shutdown(tx));
    done.recv_timeout(Duration::from_secs(5)).unwrap();

    let gaps = history::series(&dir, before, now, 300_000, 0, &["cpu".into()]).gaps;
    let _ = std::fs::remove_dir_all(&dir);
    let [down, off] = gaps[..] else {
        panic!("{gaps:?}");
    };
    assert_ne!(down.reason, "off", "{gaps:?}");
    assert_eq!((off.from, off.reason), (down.to, "off"), "{gaps:?}");
    assert!(off.from <= launched && off.to >= on, "{gaps:?}");
}
