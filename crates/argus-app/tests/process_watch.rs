//! Real sampler integration; only observes this test process and writes its own temp folder.
#![cfg(windows)]

use argus_app::{
    channel::Channel,
    sampler::{Control, Sampler, StorageController},
};
use argus_core::{
    Collector, MetaStore,
    watch::{FILE_NAME, WatchAction, WatchError, WatchRecorder, WatchState, WatchView},
};
use std::sync::{Arc, mpsc};
use std::time::Duration;

fn request(
    sampler: &Sampler,
    dir: &std::path::Path,
    action: WatchAction,
) -> Result<Option<WatchView>, WatchError> {
    let (tx, rx) = mpsc::channel();
    sampler.send(Control::Watch(dir.to_owned(), action, tx));
    rx.recv_timeout(Duration::from_secs(15)).unwrap()
}

#[test]
#[ignore = "real Windows collector integration, run explicitly with --ignored"]
fn observes_and_deletes_through_the_real_sampler() {
    let dir = std::env::temp_dir().join(format!("argus-sampler-watch-{}", std::process::id()));
    // Watch files live only in a folder Argus has marked as its own, as the
    // host prepares its history folder.
    argus_core::history::prepare_directory(&dir, None).unwrap();
    let rules = Arc::new(argus_service::RuleRunner::spawn(false));
    // No rules are installed and no service operations or system settings are changed.
    let sampler = Sampler::spawn(|| Collector::new(MetaStore::new()), rules);
    let (tx, rx) = mpsc::channel();
    sampler.send(Control::Subscribe(Channel::new(move |snapshot| {
        tx.send(snapshot)?;
        Ok(())
    })));
    let snapshot = rx.recv_timeout(Duration::from_secs(30)).unwrap();
    let own = snapshot
        .processes
        .iter()
        .find(|p| p.pid == std::process::id())
        .unwrap();
    let start = WatchAction::Start {
        pid: own.pid,
        create_time: own.create_time,
        name: "sampler-owned-test".into(),
    };
    request(&sampler, &dir, start).unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(15);
    loop {
        let _ = rx.recv_timeout(Duration::from_secs(10)).unwrap();
        let view = request(&sampler, &dir, WatchAction::Status)
            .unwrap()
            .unwrap();
        if view.points.iter().any(|point| point.memory.is_some()) {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "no valid observation through sampler"
        );
    }
    let stopped = request(&sampler, &dir, WatchAction::Stop).unwrap().unwrap();
    assert_eq!(stopped.state, WatchState::Stopped);
    assert_eq!(stopped.live_runs, 0);
    assert!(WatchRecorder::storage_bytes(&dir) > 0);
    assert!(
        request(&sampler, &dir, WatchAction::Delete)
            .unwrap()
            .is_none()
    );
    assert!(!dir.join(FILE_NAME).exists());
    assert_eq!(WatchRecorder::storage_bytes(&dir), 0);
    request(
        &sampler,
        &dir,
        WatchAction::Start {
            pid: own.pid,
            create_time: own.create_time,
            name: "sampler-owned-test".into(),
        },
    )
    .unwrap();
    StorageController::clear_history(&sampler, &dir, true, false, Default::default()).unwrap();
    assert!(
        request(&sampler, &dir, WatchAction::Status)
            .unwrap()
            .is_none()
    );
    assert_eq!(WatchRecorder::storage_bytes(&dir), 0);
    // Resuming after the clear starts history maintenance on a thread of its
    // own, which keeps a lock file in the folder while it runs. A pause
    // returns only once that run is over, and keeps another from starting.
    StorageController::pause_history(&sampler, &dir, true, false, Default::default()).unwrap();
    drop(sampler);
    drop(rx);
    // Only the folder's ownership marker is left.
    let left: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(left.len(), 1, "left in the folder: {left:?}");
    std::fs::remove_dir_all(dir).unwrap();
}
