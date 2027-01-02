use super::*;
use crate::util::wide;
use std::cell::RefCell;
use windows::core::PCWSTR;

/// How long a reply may take where no time limit is being tested: only a hung
/// worker should reach it, not one waiting for its turn on a busy machine.
const PATIENCE: Duration = Duration::from_secs(60);

/// Takes in replies as `sample` does until `done`, so that a sample with a
/// short budget finds the healthy workers finished.
fn settle(tracker: &mut DiskTracker, done: impl Fn(&DiskTracker) -> bool) {
    let deadline = Instant::now() + PATIENCE;
    while !done(tracker) {
        let left = deadline.saturating_duration_since(Instant::now());
        let event = tracker.event_rx.recv_timeout(left);
        tracker.apply_event(event.expect("a healthy worker never answered"));
    }
}

fn slot<'a>(tracker: &'a DiskTracker, key: &str) -> Option<&'a worker::DiskSlot> {
    tracker.slots.iter().find(
        |slot| matches!(&slot.target, worker::DiskTarget::Interface { key: k, .. } if k == key),
    )
}

/// Whether the worker of `key` has answered everything it was asked.
fn idle(tracker: &DiskTracker, key: &str) -> bool {
    slot(tracker, key).is_some_and(|slot| slot.state == worker::SlotPhase::Idle)
}

/// The latest rate the worker of `key` delivered.
fn last_read(tracker: &DiskTracker, key: &str) -> Option<u64> {
    slot(tracker, key)?.last_stats.as_ref()?.read
}

/// Builds a tracker with an empty Storage Spaces pool map so fixtures never
/// depend on pools attached to the machine running the tests.
fn tracker_with_sources(
    topology: Box<dyn TopologySource>,
    volumes: volume_probe::VolumeMapper,
    watcher: Option<discovery::InterfaceWatcher>,
    init_budget: Duration,
    sample_budget: Duration,
) -> DiskTracker {
    let mut tracker =
        DiskTracker::with_sources(topology, volumes, watcher, init_budget, sample_budget);
    tracker.pool_source = Box::new(|_| Arc::new(HashMap::new()));
    tracker
}

#[test]
fn disk_info_deserializes_without_pool_fields() {
    let json = r#"{"index":4,"model":"Contoso NVMe","size":1024,"bus":"nvme","ssd":true,"removable":false,"volumes":["C:"]}"#;
    let info: DiskInfo = serde_json::from_str(json).expect("old snapshots stay readable");
    assert_eq!(info.index, 4);
    assert_eq!(info.volumes, vec!["C:"]);
    assert!(!info.storage_pool);
    assert!(info.pool_id.is_empty());
}

#[test]
fn disk_info_serializes_pool_fields_in_camel_case() {
    const POOL_A: &str = "11111111-2222-4333-8444-555555555555";
    let info = DiskInfo {
        index: 7,
        storage_pool: true,
        pool_id: POOL_A.to_owned(),
        ..Default::default()
    };
    let value = serde_json::to_value(&info).unwrap();
    assert_eq!(value["storagePool"], serde_json::json!(true));
    assert_eq!(value["poolId"], POOL_A);
    let roundtrip: DiskInfo = serde_json::from_value(value).unwrap();
    assert_eq!(roundtrip, info);

    // Non-pool disks omit the empty pool id to keep snapshots compact.
    let plain = DiskInfo {
        index: 8,
        ..Default::default()
    };
    let plain_value = serde_json::to_value(&plain).unwrap();
    assert!(plain_value.get("poolId").is_none());
    let plain_roundtrip: DiskInfo = serde_json::from_value(plain_value).unwrap();
    assert_eq!(plain_roundtrip, plain);
}

/// In a folder of its own: programs that hold the temporary folder open keep
/// others from renaming directly in it.
pub(super) struct FileFixture {
    dir: std::path::PathBuf,
    pub(super) path: std::path::PathBuf,
}
impl FileFixture {
    pub(super) fn new() -> Self {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let next = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("argus-disk-removal-{}-{next}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("disk.tmp");
        use std::io::Write;
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(&path)
            .unwrap();
        file.write_all(b"disk handle fixture").unwrap();
        Self { dir, path }
    }
}
impl Drop for FileFixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn details_follow_the_reader_even_for_identical_models() {
    let original = disk(1).info;
    let mut other = (*original).clone();
    other.volumes.push("E:".to_owned());
    assert!(original.same_device(&other));
    other.instance += 1;
    assert!(!original.same_device(&other));
    other.instance = original.instance;
    other.history_id = "Contoso".into();
    assert!(!original.same_device(&other));
}

fn disk(index: u32) -> Disk {
    Disk {
        handle: None,
        generation: 0,
        info: Arc::new(DiskInfo {
            instance: 0,
            history_id: String::new(),
            index,
            model: format!("Disk {index}"),
            reported_model: None,
            size: 1024,
            bus: "nvme",
            ssd: Some(true),
            removable: false,
            volumes: vec![],
            storage_pool: false,
            pool_id: String::new(),
            folders: vec![],
            driver: None,
        }),
        controller: Some("stornvme".into()),
        prev: None,
        fallback: volumes::Counters::default(),
        fallback_reported: false,
        temperature: Some((37., None)),
        temperature_at: None,
        temperature_supported: true,
        temperature_refusals: Some(0),
        temperature_transfers: None,
        thermometer: Thermometer::Property,
    }
}
pub(super) fn counters(second: i64, bytes: i64) -> DISK_PERFORMANCE {
    DISK_PERFORMANCE {
        QueryTime: second * 10_000_000,
        IdleTime: second * 5_000_000,
        BytesRead: bytes,
        BytesWritten: bytes * 2,
        ReadCount: second as u32,
        WriteCount: second as u32,
        ..Default::default()
    }
}

#[test]
fn invalid_function_uses_volume_counters_and_preserves_primary_recovery() {
    let file = FileFixture::new();
    let mut d = disk(0);
    Arc::make_mut(&mut d.info).volumes = vec!["E:".into()];
    d.handle = Some(DeviceHandle::fixture(&file.path));
    d.temperature_supported = false;
    let mut tracker = SyncDisks { disks: vec![d] };
    let volume = |second, bytes| {
        let mut value = counters(second, bytes);
        value
            .StorageManagerName
            .copy_from_slice(&wide("VOLMGR  ")[..8]);
        value.StorageDeviceNumber = 6;
        volumes::Reading::Volume(value)
    };
    assert!(
        tracker.collect_with_fallback(|_| Err(1), |_, _| Ok(volume(1, 100)))[0]
            .read
            .is_none()
    );
    let next = tracker.collect_with_fallback(
        |_| Err(1),
        |index, path| {
            assert_eq!((index, path), (0, "E:"));
            Ok(volume(2, 300))
        },
    );
    assert_eq!(next[0].read, Some(200));
    assert_eq!(next[0].write, Some(400));
    assert_eq!(next[0].active, Some(50.));
    assert_eq!(next[0].temperature, Some(37.));
    assert_eq!(
        next[0].performance_volumes.as_deref(),
        Some(["E:".into()].as_slice())
    );
    let recovered = tracker.collect_with_fallback(
        |_| Ok(counters(3, 500)),
        |_, _| panic!("healthy device needs no fallback"),
    );
    assert!(recovered[0].read.is_none());
    assert!(recovered[0].performance_volumes.is_none());
    assert_eq!(
        tracker.collect_with_fallback(|_| Ok(counters(4, 900)), |_, _| unreachable!())[0].read,
        Some(400)
    );
}

#[test]
fn removal_and_volume_failures_do_not_read_other_sources_or_reuse_old_rates() {
    use windows::Win32::Devices::DeviceAndDriverInstallation::CM_NOTIFY_ACTION_DEVICEQUERYREMOVE;
    let file = FileFixture::new();
    let mut d = disk(0);
    Arc::make_mut(&mut d.info).volumes = vec!["E:".into()];
    d.handle = Some(DeviceHandle::fixture(&file.path));
    let mut tracker = SyncDisks { disks: vec![d] };
    let missing = tracker.collect_with_fallback(|_| Err(1), |_, _| Err(1));
    assert!(missing[0].read.is_none());
    assert!(missing[0].active.is_none());
    tracker.disks[0]
        .handle
        .as_ref()
        .unwrap()
        .notify(CM_NOTIFY_ACTION_DEVICEQUERYREMOVE);
    assert!(
        tracker.collect_with_fallback(
            |_| panic!("read during removal"),
            |_, _| panic!("fallback during removal")
        )[0]
        .read
        .is_none()
    );
}
#[test]
fn unsupported_performance_keeps_both_disks_and_independent_temperature() {
    let mut tracker = SyncDisks {
        disks: vec![disk(0), disk(1)],
    };
    tracker.collect(|d| (d.info.index == 1).then(|| counters(1, 100)));
    let readings = tracker.collect(|d| (d.info.index == 1).then(|| counters(2, 300)));
    assert_eq!(
        readings.iter().map(|d| d.info.index).collect::<Vec<_>>(),
        [0, 1]
    );
    assert!(
        readings[0].active.is_none()
            && readings[0].read.is_none()
            && readings[0].response_ms.is_none()
    );
    assert_eq!(readings[0].temperature, Some(37.));
    assert_eq!(readings[1].active, Some(50.));
    assert_eq!(readings[1].read, Some(200));
    let json = serde_json::to_value(&readings).unwrap();
    assert!(json[0]["active"].is_null());
    assert_eq!(json[0]["info"]["size"], 1024);
}
#[test]
fn a_counter_outage_or_reset_reprimes_without_cross_gap_rates() {
    let mut tracker = SyncDisks {
        disks: vec![disk(0)],
    };
    assert_eq!(tracker.collect(|_| Some(counters(1, 100)))[0].read, None);
    assert_eq!(
        tracker.collect(|_| Some(counters(2, 300)))[0].read,
        Some(200)
    );
    assert_eq!(tracker.collect(|_| None)[0].read, None);
    assert_eq!(tracker.collect(|_| Some(counters(10, 10000)))[0].read, None);
    assert_eq!(
        tracker.collect(|_| Some(counters(11, 10100)))[0].read,
        Some(100)
    );
    assert_eq!(tracker.collect(|_| Some(counters(12, 10)))[0].read, None);
    assert_eq!(tracker.collect(|_| Some(counters(13, 10)))[0].read, Some(0));
}

#[test]
fn removal_and_cancellation_between_samples_reset_the_rate_baseline() {
    use windows::Win32::Devices::DeviceAndDriverInstallation::{
        CM_NOTIFY_ACTION_DEVICEQUERYREMOVE, CM_NOTIFY_ACTION_DEVICEQUERYREMOVEFAILED,
    };
    let file = FileFixture::new();
    let mut d = disk(42);
    d.handle = Some(DeviceHandle::fixture(&file.path));
    let mut tracker = SyncDisks { disks: vec![d] };
    tracker.collect(|d| d.sample_with(|_| Ok(counters(1, 100))));
    let handle = tracker.disks[0].handle.as_ref().unwrap();
    handle.notify(CM_NOTIFY_ACTION_DEVICEQUERYREMOVE);
    handle.notify(CM_NOTIFY_ACTION_DEVICEQUERYREMOVEFAILED);
    let resumed = tracker.collect(|d| d.sample_with(|_| Ok(counters(9, 900))));
    assert!(resumed[0].read.is_none());
    let next = tracker.collect(|d| d.sample_with(|_| Ok(counters(10, 1100))));
    assert_eq!(next[0].read, Some(200));
}

#[test]
fn enumeration_pauses_during_query_remove_and_retirement_drops_the_disk() {
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    use windows::Win32::Devices::DeviceAndDriverInstallation::{
        CM_NOTIFY_ACTION_DEVICEQUERYREMOVE, CM_NOTIFY_ACTION_DEVICEREMOVEPENDING,
    };
    let file = FileFixture::new();
    let handle = DeviceHandle::fixture(&file.path);
    let phase = handle.phase_watch();
    let scans = Arc::new(AtomicUsize::new(0));
    let vol_scans = Arc::new(AtomicUsize::new(0));
    let info = (*disk(42).info).clone();
    let mut tracker = tracker_with_sources(
        Box::new(FakeTopology::single_with_phase(info, phase, scans.clone())),
        volume_probe::VolumeMapper::with_backends(
            Box::new({
                let vol_scans = vol_scans.clone();
                move || {
                    vol_scans.fetch_add(1, Ordering::SeqCst);
                    std::array::from_fn(|_| None)
                }
            }),
            Arc::new(|_| volume_probe::LetterOutcome::NotLocal),
        ),
        None,
        PATIENCE,
        PATIENCE,
    );
    let initial = tracker.sample();
    assert_eq!(initial.len(), 1);
    assert_eq!(initial[0].info.index, 42);
    let scans_before = scans.load(Ordering::SeqCst);
    let vol_scans_before = vol_scans.load(Ordering::SeqCst);
    tracker.reconciled_at = Instant::now() - TOPOLOGY_RECONCILE_EVERY * 2;
    handle.notify(CM_NOTIFY_ACTION_DEVICEQUERYREMOVE);
    let paused = tracker.sample();
    assert_eq!(paused.len(), 1);
    assert_eq!(paused[0].info.index, 42);
    assert!(paused[0].read.is_none());
    assert!(paused[0].temperature.is_none());
    assert_eq!(scans.load(Ordering::SeqCst), scans_before);
    assert_eq!(vol_scans.load(Ordering::SeqCst), vol_scans_before);
    handle.notify(CM_NOTIFY_ACTION_DEVICEREMOVEPENDING);
    assert!(tracker.sample().is_empty());
    assert!(tracker.reconciled_at.elapsed() < TOPOLOGY_RECONCILE_EVERY);
}
#[test]
fn temperature_is_queried_only_on_buses_the_inbox_miniports_serve() {
    for (code, allowed) in [
        (0, false),
        (1, false), // SCSI
        (3, true),  // ATA
        (7, false), // USB
        (8, false), // RAID: Intel RST and VMD, vendor RAID
        (10, false),
        (11, true), // SATA
        (12, false),
        (13, false),
        (14, false),
        (15, false),
        (16, false),
        (17, true), // NVMe
        (99, false),
    ] {
        assert_eq!(
            temperature_query_allowed(bus_name(code), Some("stornvme")),
            allowed,
            "bus type {code}"
        );
    }
}

#[test]
fn iscsi_bus_type_is_named_and_interned() {
    assert_eq!(bus_name(9), "iscsi");
    assert!(crate::serde_intern::DISK_BUSES.contains(&"iscsi"));
}

#[test]
fn temperature_is_queried_only_from_microsofts_own_storage_drivers() {
    for (bus, controller, allowed) in [
        ("nvme", Some("stornvme"), true),
        ("sata", Some("storahci"), true),
        ("ata", Some("atapi"), true),
        // Intel RST VMD passes NVMe drives through with the NVMe bus type,
        // and RST presents SATA drives it manages as SATA.
        ("nvme", Some("iaStorVD"), false),
        ("sata", Some("iaStorAC"), false),
        ("nvme", Some("secnvme"), false),
        // A disk whose driver PnP does not name is not asked either.
        ("nvme", None, false),
        ("sata", None, false),
        ("usb", Some("USBSTOR"), false),
    ] {
        assert_eq!(
            temperature_query_allowed(bus, controller),
            allowed,
            "{bus} behind {controller:?}"
        );
    }
}

#[test]
fn a_disk_behind_a_vendor_storage_driver_is_never_asked_for_its_temperature() {
    use windows::Win32::Devices::DeviceAndDriverInstallation::{
        CM_NOTIFY_ACTION_DEVICEQUERYREMOVE, CM_NOTIFY_ACTION_DEVICEQUERYREMOVEFAILED,
    };
    for (bus, controller) in [
        ("raid", Some("iaStorAC")),
        // What Intel RST VMD reports for an NVMe drive it passes through.
        ("nvme", Some("iaStorVD")),
        ("nvme", None),
    ] {
        let file = FileFixture::new();
        let mut info = (*disk(0).info).clone();
        info.bus = bus;
        let mut d = Disk::new(
            Some(DeviceHandle::fixture(&file.path)),
            info,
            controller.map(String::from),
        );
        let never = |_: HANDLE, _: &mut Thermometer| -> Reading {
            panic!("temperature query sent to a vendor storage driver")
        };
        assert!(
            d.sample_with_queries(|_| Ok(counters(1, 100)), never)
                .is_some()
        );
        // Neither the periodic re-arm nor a reopened device handle starts asking.
        d.arm_temperature();
        d.temperature_at = None;
        assert!(
            d.sample_with_queries(|_| Ok(counters(2, 300)), never)
                .is_some()
        );
        {
            let handle = d.handle.as_ref().unwrap();
            handle.notify(CM_NOTIFY_ACTION_DEVICEQUERYREMOVE);
            handle.notify(CM_NOTIFY_ACTION_DEVICEQUERYREMOVEFAILED);
        }
        assert!(
            d.sample_with_queries(|_| Ok(counters(3, 500)), never)
                .is_some()
        );
        assert!(d.temperature.is_none() && !d.temperature_supported);
    }
}

/// Prints what this machine's disks are served by; run by hand.
#[test]
#[ignore = "reads the PnP tree and opens the disks of this machine"]
fn live_controllers() {
    let started = Instant::now();
    let found = discovery::disks();
    let elapsed = started.elapsed();
    let mut disks: Vec<_> = found.iter().collect();
    disks.sort_by_key(|(index, _)| **index);
    for (index, disk) in disks {
        println!(
            "disk {index}: storage driver={}",
            controller::label(disk.controller.as_deref())
        );
    }
    println!("discovery took {elapsed:?}");
}

#[test]
fn a_declining_nvme_disk_is_asked_again_only_after_a_rescan_or_reopen() {
    use windows::Win32::Devices::DeviceAndDriverInstallation::{
        CM_NOTIFY_ACTION_DEVICEQUERYREMOVE, CM_NOTIFY_ACTION_DEVICEQUERYREMOVEFAILED,
    };
    let file = FileFixture::new();
    let mut d = Disk::new(
        Some(DeviceHandle::fixture(&file.path)),
        (*disk(0).info).clone(),
        Some("stornvme".into()),
    );
    let asked = RefCell::new(String::new());
    let declined = || replies(&asked, Err(Some(1117)), Err(None));
    d.sample_with_queries(|_| Ok(counters(1, 100)), declined());
    d.temperature_at = None;
    d.sample_with_queries(|_| Ok(counters(2, 300)), declined());
    // Declined by both, and not asked again before the rescan.
    assert_eq!(*asked.borrow(), "PL");
    // The log has not answered: the property is asked first again.
    d.arm_temperature();
    d.temperature_at = None;
    d.sample_with_queries(
        |_| Ok(counters(3, 500)),
        replies(&asked, Err(Some(1117)), Ok((41., Some(70.)))),
    );
    assert_eq!(*asked.borrow(), "PLPL");
    assert_eq!(d.temperature, Some((41., Some(70.))));
    {
        let handle = d.handle.as_ref().unwrap();
        handle.notify(CM_NOTIFY_ACTION_DEVICEQUERYREMOVE);
        handle.notify(CM_NOTIFY_ACTION_DEVICEQUERYREMOVEFAILED);
    }
    // A reopened handle starts with the property again.
    d.sample_with_queries(
        |_| Ok(counters(4, 700)),
        replies(&asked, Ok((42., None)), Err(None)),
    );
    assert_eq!(*asked.borrow(), "PLPLP");
    assert_eq!(d.temperature, Some((42., None)));
}

/// A test thermometer: the property answers `property` and the health log
/// `log`; `asked` notes each query, `P` for the property and `L` for the log.
fn replies(
    asked: &RefCell<String>,
    property: Reading,
    log: Reading,
) -> impl FnMut(HANDLE, &mut Thermometer) -> Reading + '_ {
    move |_, source| match source {
        Thermometer::Property => {
            asked.borrow_mut().push('P');
            property
        }
        Thermometer::HealthLog(health_log) => {
            asked.borrow_mut().push('L');
            if log.is_ok() {
                health_log.answer();
            }
            log
        }
    }
}

#[test]
fn an_nvme_disk_that_declines_the_property_is_read_from_its_health_log() {
    use windows::Win32::Devices::DeviceAndDriverInstallation::{
        CM_NOTIFY_ACTION_DEVICEQUERYREMOVE, CM_NOTIFY_ACTION_DEVICEQUERYREMOVEFAILED,
    };
    let file = FileFixture::new();
    let mut d = Disk::new(
        Some(DeviceHandle::fixture(&file.path)),
        (*disk(0).info).clone(),
        Some("stornvme".into()),
    );
    let asked = RefCell::new(String::new());
    // What a Kingston KC3000 answers: ERROR_IO_DEVICE for the property, its
    // composite temperature and WCTEMP in the log.
    let kc3000 = || replies(&asked, Err(Some(1117)), Ok((46., Some(84.))));
    d.sample_with_queries(|_| Ok(counters(1, 100)), kc3000());
    assert_eq!(*asked.borrow(), "PL");
    assert_eq!(d.temperature, Some((46., Some(84.))));
    assert!(d.temperature_supported && d.temperature_refusals.is_none());
    // Each later reading is one log read: no more declined property queries
    // for the drive's error log.
    for second in 2..=10 {
        d.temperature_at = None;
        d.sample_with_queries(|_| Ok(counters(second, second * 100)), kc3000());
    }
    assert_eq!(*asked.borrow(), format!("P{}", "L".repeat(10)));
    // The periodic re-arm keeps to the log.
    d.arm_temperature();
    d.temperature_at = None;
    d.sample_with_queries(|_| Ok(counters(11, 1100)), kc3000());
    assert!(asked.borrow().ends_with("LL") && asked.borrow().matches('P').count() == 1);
    // A log that has answered stays the source when it declines.
    d.temperature_at = None;
    d.sample_with_queries(
        |_| Ok(counters(12, 1200)),
        replies(&asked, Ok((99., None)), Err(Some(1117))),
    );
    assert_eq!(d.temperature, None);
    d.arm_temperature();
    d.temperature_at = None;
    d.sample_with_queries(|_| Ok(counters(13, 1300)), kc3000());
    assert_eq!(asked.borrow().matches('P').count(), 1);
    assert_eq!(d.temperature, Some((46., Some(84.))));
    // A reopened handle asks the property once more.
    {
        let handle = d.handle.as_ref().unwrap();
        handle.notify(CM_NOTIFY_ACTION_DEVICEQUERYREMOVE);
        handle.notify(CM_NOTIFY_ACTION_DEVICEQUERYREMOVEFAILED);
    }
    asked.borrow_mut().clear();
    d.sample_with_queries(|_| Ok(counters(14, 1400)), kc3000());
    assert_eq!(*asked.borrow(), "PL");
    assert_eq!(d.temperature, Some((46., Some(84.))));
}

#[test]
fn a_powered_down_nvme_disk_is_not_asked_for_its_health_log_either() {
    let file = FileFixture::new();
    let mut d = Disk::new(
        Some(DeviceHandle::fixture(&file.path)),
        (*disk(0).info).clone(),
        Some("stornvme".into()),
    );
    let asked = RefCell::new(String::new());
    let kc3000 = || replies(&asked, Err(Some(1117)), Ok((46., None)));
    d.sample_with_power(|_| Ok(counters(1, 100)), kc3000(), |_| true);
    for second in 2..=4 {
        d.temperature_at = None;
        d.sample_with_power(|_| Ok(counters(second, 100)), kc3000(), |_| false);
        assert_eq!(d.temperature, None);
    }
    assert_eq!(*asked.borrow(), "PL");
    d.temperature_at = None;
    d.sample_with_power(|_| Ok(counters(5, 100)), kc3000(), |_| true);
    assert_eq!(*asked.borrow(), "PLL");
    assert_eq!(d.temperature, Some((46., None)));
}

#[test]
fn only_an_nvme_disk_on_microsofts_nvme_driver_falls_back_to_its_health_log() {
    for (bus, controller, health_log) in [
        ("nvme", "stornvme", true),
        ("nvme", "StorNVMe", true),
        ("sata", "storahci", false),
        ("ata", "atapi", false),
        // Not asked at all; listed so a change to either list shows here.
        ("nvme", "iaStorVD", false),
        ("nvme", "secnvme", false),
        ("usb", "UASPStor", false),
    ] {
        assert_eq!(
            health_log_allowed(bus, Some(controller)),
            health_log,
            "{bus} behind {controller}"
        );
    }
    assert!(!health_log_allowed("nvme", None));
    // A SATA disk that declines is asked for the property alone, and stops
    // after the same number of refusals.
    let file = FileFixture::new();
    let mut d = sata_disk(&file, true);
    let asked = RefCell::new(String::new());
    for second in 1..=10 {
        d.arm_temperature();
        d.temperature_at = None;
        d.sample_with_queries(
            |_| Ok(counters(second, second * 100)),
            replies(&asked, Err(Some(1117)), Ok((46., None))),
        );
    }
    assert_eq!(
        *asked.borrow(),
        "P".repeat(usize::from(TEMPERATURE_REFUSALS))
    );
    assert_eq!(d.temperature, None);
}

#[test]
fn readings_out_of_range_count_as_declined() {
    assert_eq!(plausible(46, Some(84)), Ok((46., Some(84.))));
    assert_eq!(plausible(46, Some(0)), Ok((46., None)));
    assert_eq!(plausible(46, Some(-273)), Ok((46., None)));
    assert_eq!(plausible(119, None), Ok((119., None)));
    for celsius in [0, -273, 120, 65_262] {
        assert_eq!(plausible(celsius, Some(84)), Err(None), "{celsius}");
    }
}

/// Reads each disk's temperature property and NVMe health log once, with
/// the sampler's zero-access handle, where the sampler may send them.
#[test]
#[ignore = "read-only temperature property and NVMe health log of this machine's disks"]
fn live_temperature_sources() {
    for (index, found) in discovery::disks() {
        let (info, _) = found
            .handle
            .read(|raw, _| Ok(describe(raw, index, Vec::new(), &mut Default::default())))
            .unwrap();
        let controller = found.controller.as_deref();
        if !temperature_query_allowed(info.bus, controller) {
            println!("disk {index}: bus={}; not asked", info.bus);
            continue;
        }
        let report = found.handle.read(|raw, _| {
            let started = Instant::now();
            let property = temperature(raw);
            let property_us = started.elapsed().as_micros();
            let log = health_log_allowed(info.bus, controller).then(|| {
                let mut log = super::super::disk_details::HealthLog::default();
                let started = Instant::now();
                let first = log.read(raw);
                let first_us = started.elapsed().as_micros();
                let started = Instant::now();
                let second = log.read(raw);
                (first, first_us, second, started.elapsed().as_micros())
            });
            Ok(format!(
                "disk {index}: bus={}; property {property:?} in {property_us} us; health log {log:?}",
                info.bus
            ))
        });
        println!(
            "{}",
            report.unwrap_or_else(|code| format!("disk {index}: {code}"))
        );
    }
}

#[test]
fn a_disk_that_never_answers_stops_being_asked_until_it_is_reopened() {
    use windows::Win32::Devices::DeviceAndDriverInstallation::{
        CM_NOTIFY_ACTION_DEVICEQUERYREMOVE, CM_NOTIFY_ACTION_DEVICEQUERYREMOVEFAILED,
    };
    let file = FileFixture::new();
    let mut d = Disk::new(
        Some(DeviceHandle::fixture(&file.path)),
        (*disk(0).info).clone(),
        Some("stornvme".into()),
    );
    let asked = RefCell::new(String::new());
    // Samples once with the query armed and due.
    let ask_again = |d: &mut Disk, second: i64, property: Reading, log: Reading| {
        d.arm_temperature();
        d.temperature_at = None;
        d.sample_with_queries(
            |_| Ok(counters(second, second * 100)),
            replies(&asked, property, log),
        );
        d.temperature
    };
    for second in 1..=20 {
        ask_again(&mut d, second, Err(Some(1117)), Err(Some(1117)));
    }
    // The property and then the health log, as often as the property alone
    // was asked before there was a log to fall back to.
    assert_eq!(
        *asked.borrow(),
        "PL".repeat(usize::from(TEMPERATURE_REFUSALS))
    );
    {
        let handle = d.handle.as_ref().unwrap();
        handle.notify(CM_NOTIFY_ACTION_DEVICEQUERYREMOVE);
        handle.notify(CM_NOTIFY_ACTION_DEVICEQUERYREMOVEFAILED);
    }
    asked.borrow_mut().clear();
    assert_eq!(
        ask_again(&mut d, 21, Ok((40., None)), Err(None)),
        Some((40., None))
    );
    // Having answered once, it is asked again however often it declines.
    for second in 22..=41 {
        ask_again(&mut d, second, Err(None), Err(None));
    }
    assert_eq!(*asked.borrow(), format!("P{}", "PL".repeat(20)));
}

/// A disk on the inbox AHCI driver; `ssd` false makes it a hard disk.
fn sata_disk(file: &FileFixture, ssd: bool) -> Disk {
    let mut info = (*disk(0).info).clone();
    info.bus = "sata";
    info.ssd = Some(ssd);
    Disk::new(
        Some(DeviceHandle::fixture(&file.path)),
        info,
        Some("storahci".into()),
    )
}

#[test]
fn sleeping_disk_defers_geometry_until_a_confirmed_wake() {
    let mut capacity = worker::Capacity::default();
    assert!(!capacity.due());
    for state in [Some(false), Some(false), None] {
        assert_eq!(
            capacity.query(state, || panic!("unexpected geometry request")),
            None
        );
        assert!(!capacity.due());
    }
    assert_eq!(capacity.query(Some(true), || Ok(123)), Some(Ok(123)));
    assert!(!capacity.due());
    // No power reporting at all: retain media detection and retry behavior.
    let mut unsupported = worker::Capacity::default();
    assert_eq!(unsupported.query(None, || Err(1112)), Some(Err(1112)));
    assert!(!unsupported.due());
}

/// One sample whose temperature query is due; counts the queries sent.
fn sample_power(
    d: &mut Disk,
    asked: &std::cell::Cell<u32>,
    read: Result<DISK_PERFORMANCE, u32>,
    working: bool,
) {
    d.temperature_at = None;
    d.sample_with_power(
        |_| read,
        |_, _| {
            asked.set(asked.get() + 1);
            Ok((30. + asked.get() as f32, None))
        },
        |_| working,
    );
}

#[test]
fn a_powered_down_disk_is_not_asked_and_is_asked_once_after_it_wakes() {
    for ssd in [false, true] {
        let file = FileFixture::new();
        let mut d = sata_disk(&file, ssd);
        let asked = std::cell::Cell::new(0);
        sample_power(&mut d, &asked, Ok(counters(1, 100)), true);
        assert_eq!((asked.get(), d.temperature), (1, Some((31., None))));
        // Powered down: no query, and no reading of a drive that is off.
        for _ in 0..3 {
            sample_power(&mut d, &asked, Ok(counters(1, 100)), false);
            assert_eq!((asked.get(), d.temperature), (1, None));
            assert!(d.temperature_supported);
        }
        // Awake without a transfer counted, as after another tool's query.
        sample_power(&mut d, &asked, Ok(counters(1, 100)), true);
        assert_eq!((asked.get(), d.temperature), (2, Some((32., None))));
    }
}

#[test]
fn an_idle_hard_disk_keeps_its_reading_and_is_asked_after_transfers() {
    let file = FileFixture::new();
    let mut d = sata_disk(&file, false);
    let asked = std::cell::Cell::new(0);
    sample_power(&mut d, &asked, Ok(counters(1, 100)), true);
    for _ in 0..3 {
        sample_power(&mut d, &asked, Ok(counters(1, 100)), true);
        assert_eq!((asked.get(), d.temperature), (1, Some((31., None))));
    }
    sample_power(&mut d, &asked, Ok(counters(2, 300)), true);
    assert_eq!((asked.get(), d.temperature), (2, Some((32., None))));
    // Without counters there is no telling: asked as before.
    sample_power(&mut d, &asked, Err(1), true);
    sample_power(&mut d, &asked, Err(1), true);
    assert_eq!(asked.get(), 4);

    // An SSD has no idle time to protect.
    let file = FileFixture::new();
    let mut d = sata_disk(&file, true);
    let asked = std::cell::Cell::new(0);
    for _ in 0..3 {
        sample_power(&mut d, &asked, Ok(counters(1, 100)), true);
    }
    assert_eq!(asked.get(), 3);
}

#[test]
#[ignore = "read-only power state of the physical disks; sends nothing to a drive"]
fn live_power_state() {
    use windows::Win32::System::Power::GetDevicePowerState;
    for (index, found) in discovery::disks() {
        let (info, _) = found
            .handle
            .read(|raw, _| Ok(describe(raw, index, Vec::new(), &mut Default::default())))
            .unwrap();
        let report = found.handle.read(|raw, _| {
            let mut on = windows::core::BOOL(0);
            let started = Instant::now();
            let rounds = 1000;
            let mut answered = false;
            for _ in 0..rounds {
                answered = unsafe { GetDevicePowerState(raw, &mut on) }.as_bool();
            }
            Ok(serde_json::json!({"disk": info.index, "bus": info.bus,
                "answered": answered, "on": on.as_bool(), "working": working(raw),
                "queryMicros": started.elapsed().as_secs_f64() * 1e6 / f64::from(rounds)}))
        });
        println!("{report:?}");
    }
}

#[test]
fn empty_media_is_distinct_from_an_unavailable_internal_drive() {
    let mut info = (*disk(0).info).clone();
    info.size = 0;
    assert!(!no_media(&info, Some(21)));
    assert!(!no_media(&info, Some(50)));
    info.removable = true;
    assert!(no_media(&info, Some(21)));
    assert!(no_media(&info, Some(1112)));
    info.volumes.push("E:".into());
    assert!(!no_media(&info, Some(21)));
}

#[test]
fn a_virtual_drive_with_an_empty_extent_is_on_no_disk() {
    let extent = |disk, length| DISK_EXTENT {
        DiskNumber: disk,
        StartingOffset: 1 << 20,
        ExtentLength: length,
    };
    assert_eq!(extent_disks(&[extent(1, 1 << 30)]), Ok(vec![1]));
    // A volume spanning disks belongs to each, once.
    assert_eq!(
        extent_disks(&[extent(2, 10), extent(0, 10), extent(2, 5)]),
        Ok(vec![0, 2])
    );
    // What Dokan answers for its drive letters: one extent, nothing filled in.
    let dokan = DISK_EXTENT {
        DiskNumber: 0,
        StartingOffset: 0,
        ExtentLength: 0,
    };
    assert!(extent_disks(&[dokan]).is_err());
    assert!(extent_disks(&[extent(1, 10), extent(0, -1)]).is_err());
}
#[test]
#[ignore = "read-only device inventory using current rights; never elevates or enables diskperf settings"]
fn live_inventory() {
    crate::diagnostics::capture_helper_failures();
    let at = Instant::now();
    let mut tracker = DiskTracker::new();
    println!("disk inventory initialization: {:?}", at.elapsed());
    for round in 0..3 {
        if round == 2 {
            let at = Instant::now();
            tracker.reconcile_interfaces(Instant::now(), false);
            println!("disk reconcile: {:?}", at.elapsed());
        }
        let at = Instant::now();
        let sample = tracker.sample();
        println!(
            "disk sample: {:?}; {}",
            at.elapsed(),
            serde_json::to_string(&sample).unwrap()
        );
        std::thread::sleep(Duration::from_millis(600));
    }
    for entry in crate::diagnostics::take_helper_failures() {
        println!("{entry}");
    }
}

#[test]
#[ignore = "read-only comparison of physical and volume performance interfaces"]
fn live_performance_paths() {
    for (index, volumes) in volume_map() {
        for path in std::iter::once(format!(r"\\.\PhysicalDrive{index}"))
            .chain(volumes.into_iter().map(|letter| format!(r"\\.\{letter}")))
        {
            let result =
                DeviceHandle::open(&path).and_then(|handle| handle.read(|raw, _| performance(raw)));
            match result {
                Ok(value) => println!(
                    "{path}: manager={:?}; number={}; read={}; write={}; idle={}; time={}",
                    String::from_utf16_lossy(&value.StorageManagerName),
                    value.StorageDeviceNumber,
                    value.BytesRead,
                    value.BytesWritten,
                    value.IdleTime,
                    value.QueryTime
                ),
                Err(code) => println!("{path}: error={code}"),
            }
        }
    }
    let query = crate::pdh::Query::open().unwrap();
    let counters = [
        r"\PhysicalDisk(*)\Disk Read Bytes/sec",
        r"\PhysicalDisk(*)\% Idle Time",
        r"\LogicalDisk(*)\Disk Read Bytes/sec",
    ]
    .map(|path| (path, query.add(PCWSTR(wide(path).as_ptr()))));
    query.collect();
    std::thread::sleep(Duration::from_millis(600));
    query.collect();
    let mut buffer = AlignedBuf::with_capacity(16384);
    for (path, counter) in counters {
        println!(
            "{path}: {:?}",
            counter.map(|c| crate::pdh::array(c, &mut buffer))
        );
    }
}

fn live_sync_disks() -> SyncDisks {
    let volumes = volume_map();
    let mut disks = Vec::new();
    for (index, found) in discovery::disks() {
        let vols = volumes.get(&index).cloned().unwrap_or_default();
        let handle =
            DeviceHandle::open(&format!(r"\\.\PhysicalDrive{index}")).unwrap_or(found.handle);
        let (info, _) = handle
            .read(|raw, _| Ok(describe(raw, index, vols.clone(), &mut Default::default())))
            .unwrap_or_else(|_| (unknown_disk(index, vols), None));
        disks.push(Disk::new(Some(handle), info, found.controller));
    }
    disks.sort_by_key(|d| d.info.index);
    SyncDisks { disks }
}

#[test]
#[ignore = "read-only volume compatibility probe with simulated physical counter rejection"]
fn live_volume_fallback() {
    let mut tracker = live_sync_disks();
    let before = tracker.collect_with_fallback(|_| Err(1), volumes::read);
    std::thread::sleep(Duration::from_millis(600));
    let start = Instant::now();
    let after = tracker.collect_with_fallback(|_| Err(1), volumes::read);
    println!(
        "compatibility sample: {:?}; {}",
        start.elapsed(),
        serde_json::to_string(&after).unwrap()
    );
    assert_eq!(before.len(), after.len());
    assert!(
        after
            .iter()
            .any(|disk| disk.read.is_some() && disk.performance_volumes.is_some())
    );
    for disk in &tracker.disks {
        for volume in &disk.info.volumes {
            disk.handle
                .as_ref()
                .unwrap()
                .read(|_, _| {
                    assert!(volumes::read(disk.info.index + 100, volume).is_err());
                    Ok(())
                })
                .unwrap();
        }
    }
}

#[test]
#[ignore = "read-only device queries and simulated notifications; never requests device ejection"]
fn live_removal_cancellation() {
    use windows::Win32::Devices::DeviceAndDriverInstallation::{
        CM_NOTIFY_ACTION_DEVICEQUERYREMOVE, CM_NOTIFY_ACTION_DEVICEQUERYREMOVEFAILED,
    };
    let mut tracker = live_sync_disks();
    let registered: Vec<_> = tracker
        .disks
        .iter()
        .filter(|d| d.handle.as_ref().is_some_and(DeviceHandle::registered))
        .map(|d| d.info.index)
        .collect();
    assert!(!registered.is_empty());
    tracker.collect_with_fallback(performance, volumes::read);
    for disk in &tracker.disks {
        if registered.contains(&disk.info.index) {
            disk.handle
                .as_ref()
                .unwrap()
                .notify(CM_NOTIFY_ACTION_DEVICEQUERYREMOVE);
        }
    }
    let paused = tracker.collect_with_fallback(performance, volumes::read);
    assert!(
        paused
            .iter()
            .filter(|d| registered.contains(&d.info.index))
            .all(|d| d.read.is_none() && d.temperature.is_none())
    );
    for disk in &tracker.disks {
        if registered.contains(&disk.info.index) {
            disk.handle
                .as_ref()
                .unwrap()
                .notify(CM_NOTIFY_ACTION_DEVICEQUERYREMOVEFAILED);
        }
    }
    let resumed = tracker.collect_with_fallback(performance, volumes::read);
    assert!(
        resumed
            .iter()
            .filter(|d| registered.contains(&d.info.index))
            .all(|d| d.read.is_none())
    );
    std::thread::sleep(Duration::from_millis(100));
    let next = tracker.collect_with_fallback(performance, volumes::read);
    assert_eq!(next.len(), paused.len());
    println!(
        "registered disks: {}; resumed counter streams: {}",
        registered.len(),
        next.iter().filter(|d| d.read.is_some()).count()
    );
}

type WorkerFactory = Box<dyn FnMut(&worker::DiskTarget) -> Box<dyn worker::DiskWorkerOps> + Send>;

struct FakeTopology {
    interfaces: std::sync::Arc<std::sync::Mutex<Vec<discovery::InterfaceEntry>>>,
    dos: std::sync::Arc<std::sync::Mutex<Vec<(u32, String)>>>,
    scans: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    factory: WorkerFactory,
}

impl FakeTopology {
    fn single_with_phase(
        info: DiskInfo,
        phase: access::PhaseWatch,
        scans: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    ) -> Self {
        let key = format!("fake-{}", info.index);
        let interfaces =
            std::sync::Arc::new(std::sync::Mutex::new(vec![discovery::InterfaceEntry {
                key: key.clone(),
                path: key,
                controller: Some("stornvme".into()),
            }]));
        let dos = std::sync::Arc::new(std::sync::Mutex::new(vec![(
            info.index,
            format!(r"\Device\Harddisk{}\DR{}", info.index, info.index),
        )]));
        Self {
            interfaces,
            dos,
            scans,
            factory: Box::new(move |_| {
                Box::new(MockOps {
                    info: info.clone(),
                    phase: Some(phase.clone()),
                    init_gate: None,
                    init_outcome: None,
                    describe_outcomes: None,
                    sample_gate: None,
                    sample_count: std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0)),
                    baseline_resets: std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0)),
                })
            }),
        }
    }
}

impl TopologySource for FakeTopology {
    fn interfaces(&mut self) -> Option<Vec<discovery::InterfaceEntry>> {
        self.scans.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Some(self.interfaces.lock().unwrap().clone())
    }

    fn dos_physical_drives(&mut self) -> Vec<(u32, String)> {
        self.dos.lock().unwrap().clone()
    }

    fn make_worker(&mut self, target: &worker::DiskTarget) -> Box<dyn worker::DiskWorkerOps> {
        (self.factory)(target)
    }
}

struct MockOps {
    info: DiskInfo,
    phase: Option<access::PhaseWatch>,
    init_gate: Option<std::sync::mpsc::Receiver<Option<u32>>>,
    init_outcome: Option<worker::InitOutcome>,
    describe_outcomes: Option<std::sync::mpsc::Receiver<worker::DescribeOutcome>>,
    sample_gate: Option<std::sync::mpsc::Receiver<Option<u32>>>,
    sample_count: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    baseline_resets: std::sync::Arc<std::sync::atomic::AtomicUsize>,
}

impl MockOps {
    fn simple(info: DiskInfo) -> Self {
        Self {
            info,
            phase: None,
            init_gate: None,
            init_outcome: None,
            describe_outcomes: None,
            sample_gate: None,
            sample_count: std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0)),
            baseline_resets: std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0)),
        }
    }
}

#[test]
fn pool_membership_sync_updates_published_snapshots() {
    let (tx, rx) = std::sync::mpsc::channel();
    let mut info = unknown_disk(4, vec![]);
    info.history_id = "pool-member-fixture".into();
    let mut slot = worker::DiskSlot::spawn(
        1,
        worker::DiskTarget::Legacy {
            index: 4,
            dos_target: "test".into(),
        },
        Box::new(MockOps::simple(info)),
        tx,
        |_, message| message,
    )
    .unwrap();
    let worker::WorkerMessage::Init(init) = rx.recv_timeout(PATIENCE).unwrap() else {
        panic!("expected init");
    };
    slot.apply_init(init);
    slot.apply_sample(worker::SampleReply {
        output: worker::SampleOutput {
            read: Some(4096),
            write: Some(1024),
            ..Default::default()
        },
        elapsed: Duration::from_millis(1),
        observed: Instant::now(),
    });
    // Initially a standalone disk in both live stats and cached stats.
    assert!(!slot.snapshot(Instant::now()).unwrap().info.storage_pool);
    assert!(slot.last_stats.is_some());

    let first_pool = "11111111-2222-4333-8444-555555555555";
    let second_pool = "aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee";
    slot.sync_pool(Some(first_pool));
    let live = slot.snapshot(Instant::now()).unwrap();
    assert!(live.info.storage_pool);
    assert_eq!(live.info.pool_id, first_pool);
    assert_eq!(slot.last_stats.as_ref().unwrap().info.pool_id, first_pool);

    // Disk number reused by a member of another pool: published metadata moves too.
    slot.sync_pool(Some(second_pool));
    let moved = slot.snapshot(Instant::now()).unwrap();
    assert_eq!(moved.info.pool_id, second_pool);
    assert_eq!(moved.read, Some(4096));
    assert_eq!(slot.last_stats.as_ref().unwrap().info.pool_id, second_pool);

    // Leaves all pools: falls back to a standalone ungrouped disk.
    slot.sync_pool(None);
    let ungrouped = slot.snapshot(Instant::now()).unwrap();
    assert!(!ungrouped.info.storage_pool);
    assert!(ungrouped.info.pool_id.is_empty());
    // An empty pool id is treated the same as no pool at all.
    slot.sync_pool(Some(second_pool));
    slot.sync_pool(Some(""));
    let empty_id = slot.snapshot(Instant::now()).unwrap();
    assert!(!empty_id.info.storage_pool);
    assert!(empty_id.info.pool_id.is_empty());
    drop(slot);

    // A Storage Spaces virtual disk keeps the pool GUID from its own descriptor.
    let (tx, rx) = std::sync::mpsc::channel();
    let mut virtual_info = unknown_disk(17, vec!["E:".into()]);
    virtual_info.bus = "spaces";
    virtual_info.pool_id = first_pool.into();
    let mut virtual_slot = worker::DiskSlot::spawn(
        2,
        worker::DiskTarget::Legacy {
            index: 17,
            dos_target: "virtual-test".into(),
        },
        Box::new(MockOps::simple(virtual_info)),
        tx,
        |_, message| message,
    )
    .unwrap();
    let worker::WorkerMessage::Init(init) = rx.recv_timeout(PATIENCE).unwrap() else {
        panic!("expected init");
    };
    virtual_slot.apply_init(init);
    virtual_slot.sync_pool(Some(second_pool));
    virtual_slot.sync_pool(None);
    let virtual_now = virtual_slot.snapshot(Instant::now()).unwrap();
    assert!(!virtual_now.info.storage_pool);
    assert_eq!(virtual_now.info.pool_id, first_pool);
}

#[test]
fn pool_sync_clears_cached_snapshot_after_describe_resets_metadata() {
    let (tx, rx) = std::sync::mpsc::channel();
    let mut info = unknown_disk(4, vec![]);
    info.history_id = "pool-reset-fixture".into();
    let mut slot = worker::DiskSlot::spawn(
        1,
        worker::DiskTarget::Legacy {
            index: 4,
            dos_target: "test".into(),
        },
        Box::new(MockOps::simple(info)),
        tx,
        |_, message| message,
    )
    .unwrap();
    let worker::WorkerMessage::Init(init) = rx.recv_timeout(PATIENCE).unwrap() else {
        panic!("expected init");
    };
    slot.apply_init(init);
    slot.apply_sample(worker::SampleReply {
        output: worker::SampleOutput {
            read: Some(4096),
            ..Default::default()
        },
        elapsed: Duration::from_millis(1),
        observed: Instant::now(),
    });
    let pool = "11111111-2222-4333-8444-555555555555";
    slot.sync_pool(Some(pool));
    assert_eq!(slot.last_stats.as_ref().unwrap().info.pool_id, pool);

    // A delayed describe reply resets the live metadata to default pool
    // fields while the cached sample snapshot keeps the old membership.
    slot.apply_describe(worker::DescribeReply {
        outcome: worker::DescribeOutcome::Updated {
            info: Box::new(unknown_disk(4, vec![])),
            geometry_error: None,
            temperature_supported: false,
        },
        elapsed: Duration::from_millis(1),
        finished_at: Instant::now(),
    });
    assert!(!slot.info.as_deref().unwrap().storage_pool);
    assert_eq!(slot.last_stats.as_ref().unwrap().info.pool_id, pool);

    // The pool map cleared: the live metadata already has default pool
    // fields, but the cached snapshot must still drop the old membership.
    slot.sync_pool(None);
    let published = slot.snapshot(Instant::now()).unwrap();
    assert!(!published.info.storage_pool);
    assert!(published.info.pool_id.is_empty());
    assert_eq!(published.read, Some(4096));
}

#[test]
fn late_capacity_updates_the_snapshot_without_losing_counters_or_volumes() {
    let (tx, rx) = std::sync::mpsc::channel();
    let mut info = unknown_disk(4, vec!["D:".into()]);
    info.history_id = "fixed-test".into();
    let mut slot = worker::DiskSlot::spawn(
        1,
        worker::DiskTarget::Legacy {
            index: 4,
            dos_target: "test".into(),
        },
        Box::new(MockOps::simple(info)),
        tx,
        |_, message| message,
    )
    .unwrap();
    let worker::WorkerMessage::Init(init) = rx.recv_timeout(PATIENCE).unwrap() else {
        panic!("expected init");
    };
    slot.apply_init(init);
    assert!(!slot.needs_describe);
    let before = slot.snapshot(Instant::now()).unwrap();
    slot.apply_sample(worker::SampleReply {
        output: worker::SampleOutput {
            capacity: Some(Ok(123)),
            read: Some(41),
            ..Default::default()
        },
        elapsed: Duration::ZERO,
        observed: Instant::now(),
    });
    let after = slot.snapshot(Instant::now()).unwrap();
    assert_eq!(before.info.size, 0);
    assert_eq!(after.info.size, 123);
    assert_eq!(after.info.history_id, "fixed-test");
    assert_eq!(after.info.volumes, ["D:"]);
    assert_eq!(after.read, Some(41));
    assert!(!slot.needs_describe);
}

impl worker::DiskWorkerOps for MockOps {
    fn init(&mut self) -> worker::InitOutcome {
        let mut geometry_error = None;
        if let Some(gate) = self.init_gate.take() {
            geometry_error = gate.recv().ok().flatten();
        }
        if let Some(outcome) = self.init_outcome.take() {
            return outcome;
        }
        worker::InitOutcome::Ready(Box::new(worker::InitSuccess {
            index: self.info.index,
            info: Box::new(self.info.clone()),
            geometry_error,
            phase: self.phase.clone(),
            controller: Some("stornvme".into()),
            temperature_supported: false,
        }))
    }

    fn refresh_describe(&mut self) -> worker::DescribeOutcome {
        if let Some(rx) = &self.describe_outcomes
            && let Ok(outcome) = rx.recv()
        {
            if let worker::DescribeOutcome::Updated { ref info, .. } = outcome {
                self.info = info.as_ref().clone();
            }
            return outcome;
        }
        worker::DescribeOutcome::Updated {
            info: Box::new(self.info.clone()),
            geometry_error: None,
            temperature_supported: false,
        }
    }

    fn sample(
        &mut self,
        _fallback_volumes: Option<&[String]>,
        _arm_temperature: bool,
        before_temperature: Option<&dyn Fn()>,
    ) -> worker::SampleOutput {
        let n = self
            .sample_count
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst)
            + 1;
        if self.info.model == "Mock delayed temperature"
            && let Some(ready) = before_temperature
        {
            ready();
        }
        if let Some(gate) = &self.sample_gate
            && let Ok(Some(err)) = gate.recv()
        {
            return worker::SampleOutput {
                error: Some(err),
                ..Default::default()
            };
        }
        worker::SampleOutput {
            capacity: None,
            active: Some(10.0),
            read: Some(n as u64 * 1024),
            write: Some(n as u64 * 512),
            response_ms: Some(0.5),
            temperature: Some(40.0),
            temperature_warning: None,
            performance_volumes: None,
            error: None,
        }
    }

    fn reset_baseline(&mut self) {
        self.baseline_resets
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }
}

fn empty_volumes() -> volume_probe::VolumeMapper {
    volume_probe::VolumeMapper::with_backends(
        Box::new(|| std::array::from_fn(|_| None)),
        Arc::new(|_| volume_probe::LetterOutcome::NotLocal),
    )
}

#[test]
fn delayed_disk_diagnostics_distinguish_disk_zero_from_an_unknown_index() {
    assert_eq!(diagnostic_index(Some(0)), "0");
    assert_eq!(diagnostic_index(None), "unknown");
}

#[test]
fn prime_returns_after_counters_and_the_first_snapshot_has_temperature_and_rates() {
    let mut info = (*disk(0).info).clone();
    info.model = "Mock delayed temperature".into();
    let mut topology =
        FakeTopology::single_with_phase(info.clone(), access::PhaseWatch::new(), Arc::default());
    let (release, gate) = std::sync::mpsc::channel();
    let mut gate = Some(gate);
    topology.factory = Box::new(move |_| {
        let mut ops = MockOps::simple(info.clone());
        ops.sample_gate = gate.take();
        Box::new(ops)
    });
    let mut tracker = tracker_with_sources(
        Box::new(topology),
        empty_volumes(),
        None,
        PATIENCE,
        PATIENCE,
    );
    let prime = tracker.sample();
    assert_eq!(prime[0].temperature, None);
    assert!(tracker.slots[0].state == worker::SlotPhase::InFlight);
    release.send(None).unwrap();
    drop(release);
    let first = tracker.sample();
    assert_eq!(first[0].temperature, Some(40.));
    assert_eq!(first[0].read, Some(2048));
}

#[test]
fn stalled_disk_init_does_not_delay_healthy_disks_or_exceed_budget() {
    use std::sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
        mpsc,
    };
    let (release_usb, usb_gate) = mpsc::channel::<Option<u32>>();
    let usb_gate = Arc::new(Mutex::new(Some(usb_gate)));
    let usb_samples = Arc::new(AtomicUsize::new(0));
    let usb_samples_factory = usb_samples.clone();
    let nvme_info = (*disk(2).info).clone();
    let mut usb_info = (*disk(3).info).clone();
    usb_info.bus = "usb";
    usb_info.size = 0;

    let interfaces = Arc::new(Mutex::new(vec![
        discovery::InterfaceEntry {
            key: "nvme-2".into(),
            path: "nvme-2".into(),
            controller: Some("stornvme".into()),
        },
        discovery::InterfaceEntry {
            key: "usb-3".into(),
            path: "usb-3".into(),
            controller: Some("USBSTOR".into()),
        },
    ]));
    let dos = Arc::new(Mutex::new(vec![
        (2, r"\Device\Harddisk2\DR2".into()),
        (3, r"\Device\Harddisk3\DR3".into()),
    ]));
    let mut tracker = tracker_with_sources(
        Box::new(FakeTopology {
            interfaces,
            dos,
            scans: Arc::new(AtomicUsize::new(0)),
            factory: Box::new(move |target| match target {
                worker::DiskTarget::Interface { key, .. } if key == "nvme-2" => {
                    Box::new(MockOps::simple(nvme_info.clone()))
                }
                _ => Box::new(MockOps {
                    info: usb_info.clone(),
                    phase: None,
                    init_gate: usb_gate.lock().unwrap().take(),
                    init_outcome: None,
                    describe_outcomes: None,
                    sample_gate: None,
                    sample_count: usb_samples_factory.clone(),
                    baseline_resets: Arc::new(AtomicUsize::new(0)),
                }),
            }),
        }),
        empty_volumes(),
        None,
        Duration::from_millis(80),
        Duration::from_millis(30),
    );
    settle(&mut tracker, |t| idle(t, "nvme-2"));
    // Disk 3 answers only once released below: the first sample gives up on
    // it, lists disk 2 and reads it.
    let first = tracker.sample();
    assert_eq!(
        first.iter().map(|d| d.info.index).collect::<Vec<_>>(),
        vec![2]
    );
    assert!(slot(&tracker, "usb-3").unwrap().state == worker::SlotPhase::InitDelayed);
    settle(&mut tracker, |t| idle(t, "nvme-2"));
    assert_eq!(last_read(&tracker, "nvme-2"), Some(1024));

    // Later samples wait for disk 2 alone while disk 3 is still hung.
    tracker.sample_budget = PATIENCE;
    let second = tracker.sample();
    assert_eq!(second[0].read, Some(2048));
    assert!(slot(&tracker, "usb-3").unwrap().state == worker::SlotPhase::InitDelayed);

    // Unblock disk 3 with ERROR_SEM_TIMEOUT (121): it enters backoff rather
    // than immediately being hammered by a performance sample.
    release_usb.send(Some(ERROR_SEM_TIMEOUT)).unwrap();
    let deadline = Instant::now() + PATIENCE;
    loop {
        let snap = tracker.sample();
        if snap.iter().any(|d| d.info.index == 3) {
            let usb = snap.iter().find(|d| d.info.index == 3).unwrap();
            assert!(usb.read.is_none());
            assert_eq!(usb_samples.load(Ordering::SeqCst), 0);
            break;
        }
        assert!(
            Instant::now() < deadline,
            "usb disk never reported after release"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn stalled_disk_sample_does_not_block_healthy_disks_and_clears_stale_rates() {
    use std::sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
        mpsc,
    };
    let (gate_tx, gate_rx) = mpsc::channel::<Option<u32>>();
    let gate_rx = Arc::new(Mutex::new(Some(gate_rx)));
    let resets = Arc::new(AtomicUsize::new(0));
    let resets_factory = resets.clone();
    let healthy_info = (*disk(0).info).clone();
    let slow_info = (*disk(1).info).clone();
    let interfaces = Arc::new(Mutex::new(vec![
        discovery::InterfaceEntry {
            key: "d0".into(),
            path: "d0".into(),
            controller: Some("stornvme".into()),
        },
        discovery::InterfaceEntry {
            key: "d1".into(),
            path: "d1".into(),
            controller: Some("USBSTOR".into()),
        },
    ]));
    let mut tracker = tracker_with_sources(
        Box::new(FakeTopology {
            interfaces,
            dos: Arc::new(Mutex::new(vec![])),
            scans: Arc::new(AtomicUsize::new(0)),
            factory: Box::new(move |target| match target {
                worker::DiskTarget::Interface { key, .. } if key == "d0" => {
                    Box::new(MockOps::simple(healthy_info.clone()))
                }
                _ => Box::new(MockOps {
                    info: slow_info.clone(),
                    phase: None,
                    init_gate: None,
                    init_outcome: None,
                    describe_outcomes: None,
                    sample_gate: gate_rx.lock().unwrap().take(),
                    sample_count: Arc::new(AtomicUsize::new(0)),
                    baseline_resets: resets_factory.clone(),
                }),
            }),
        }),
        empty_volumes(),
        None,
        PATIENCE,
        PATIENCE,
    );
    // Allow first sample on disk 1 to succeed so it has a live reading.
    gate_tx.send(None).unwrap();
    let first = tracker.sample();
    assert_eq!(first.len(), 2);
    assert_eq!(first[0].read, Some(1024));
    assert_eq!(first[1].read, Some(1024));

    // Next sample blocks disk 1; disk 0 advances and disk 1 retains its fresh reading.
    tracker.sample_budget = Duration::from_millis(30);
    let delayed = tracker.sample();
    assert_eq!(delayed[1].read, Some(1024));
    assert!(slot(&tracker, "d1").unwrap().state == worker::SlotPhase::Delayed);
    settle(&mut tracker, |t| idle(t, "d0"));
    assert_eq!(last_read(&tracker, "d0"), Some(2048));

    // Age disk 1 past STALE_AFTER: rates and temperature clear while disk 1 stays listed.
    let slot1 = tracker
        .slots
        .iter_mut()
        .find(|s| s.index == Some(1))
        .unwrap();
    slot1.last_observed = Some(Instant::now() - worker::STALE_AFTER - Duration::from_secs(1));
    tracker.sample_budget = PATIENCE;
    let stale = tracker.sample();
    assert_eq!(stale[0].read, Some(3072));
    assert!(stale[1].read.is_none() && stale[1].temperature.is_none());

    // Release disk 1 with ERROR_SEM_TIMEOUT: baseline resets and cooldown engages.
    gate_tx.send(Some(ERROR_SEM_TIMEOUT)).unwrap();
    let deadline = Instant::now() + PATIENCE;
    loop {
        let _ = tracker.sample();
        let slot1 = tracker.slots.iter().find(|s| s.index == Some(1)).unwrap();
        if slot1.backoff.active(Instant::now()) {
            assert!(resets.load(Ordering::SeqCst) >= 1);
            break;
        }
        assert!(Instant::now() < deadline, "timeout backoff never engaged");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn stalled_volume_letter_does_not_block_healthy_volumes_or_disks() {
    use std::sync::{Arc, Mutex, atomic::AtomicUsize, mpsc};
    let (release_d, d_gate) = mpsc::channel::<()>();
    let d_gate = Arc::new(Mutex::new(Some(d_gate)));
    let prober: volume_probe::LetterProber = Arc::new(move |letter| match letter {
        "C:" => volume_probe::LetterOutcome::Disks(vec![0]),
        "D:" => {
            if let Some(rx) = d_gate.lock().unwrap().take() {
                let _ = rx.recv();
            }
            volume_probe::LetterOutcome::Disks(vec![1])
        }
        _ => volume_probe::LetterOutcome::NotLocal,
    });
    let targets = || {
        let mut arr: [Option<String>; 26] = std::array::from_fn(|_| None);
        arr[2] = Some(r"\Device\HarddiskVolume1".into()); // C:
        arr[3] = Some(r"\Device\HarddiskVolume2".into()); // D:
        arr
    };
    let d0 = (*disk(0).info).clone();
    let d1 = (*disk(1).info).clone();
    let interfaces = Arc::new(Mutex::new(vec![
        discovery::InterfaceEntry {
            key: "d0".into(),
            path: "d0".into(),
            controller: Some("stornvme".into()),
        },
        discovery::InterfaceEntry {
            key: "d1".into(),
            path: "d1".into(),
            controller: Some("USBSTOR".into()),
        },
    ]));
    let mut tracker = tracker_with_sources(
        Box::new(FakeTopology {
            interfaces,
            dos: Arc::new(Mutex::new(vec![])),
            scans: Arc::new(AtomicUsize::new(0)),
            factory: Box::new(move |target| {
                let info = match target {
                    worker::DiskTarget::Interface { key, .. } if key == "d0" => d0.clone(),
                    _ => d1.clone(),
                };
                Box::new(MockOps::simple(info))
            }),
        }),
        volume_probe::VolumeMapper::with_backends(Box::new(targets), prober.clone()),
        None,
        Duration::from_millis(80),
        Duration::from_millis(30),
    );
    settle(&mut tracker, |t| {
        idle(t, "d0") && idle(t, "d1") && t.volumes.pending_initial() == 1
    });
    // D: answers only once released below: the sample does without it.
    let snap = tracker.sample();
    assert_eq!(snap.len(), 2);
    assert_eq!(snap[0].info.volumes, vec!["C:"]);
    assert!(snap[1].info.volumes.is_empty());

    // Bounded one-shot volume_map also returns C: without hanging on D:.
    let (b_tx, b_rx) = mpsc::channel::<()>();
    let b_rx = Arc::new(Mutex::new(Some(b_rx)));
    let bounded = volume_probe::volume_map_bounded_with(
        // Spent in full waiting for D:, and ample for C: on a busy machine.
        Duration::from_secs(2),
        (1 << 2) | (1 << 3),
        Arc::new(move |letter| match letter {
            "C:" => volume_probe::LetterOutcome::Disks(vec![0]),
            "D:" => {
                if let Some(rx) = b_rx.lock().unwrap().take() {
                    let _ = rx.recv();
                }
                volume_probe::LetterOutcome::Disks(vec![1])
            }
            _ => volume_probe::LetterOutcome::NotLocal,
        }),
        None,
    );
    assert_eq!(
        bounded.get(&0).map(Vec::as_slice),
        Some(["C:".into()].as_slice())
    );
    assert!(!bounded.contains_key(&1));
    assert!(b_tx.send(()).is_ok(), "D: was still being probed");

    // Once D: unblocks, it attaches asynchronously to disk 1.
    release_d.send(()).unwrap();
    let deadline = Instant::now() + PATIENCE;
    loop {
        let snap = tracker.sample();
        if snap[1].info.volumes == vec!["D:"] {
            break;
        }
        assert!(Instant::now() < deadline, "D: never attached after release");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn backoff_escalates_on_timeout_and_resets_on_spinup_or_recovery() {
    let mut backoff = Backoff::default();
    let t0 = Instant::now();
    // 3s successful HDD spin-up must not lock out the drive.
    assert_eq!(backoff.observe(t0, Duration::from_secs(3), None), None);
    assert!(!backoff.active(t0));

    // Timeout (code 121) escalates 30s -> 60s -> 120s -> 120s.
    assert_eq!(
        backoff.observe(t0, Duration::from_millis(50), Some(ERROR_SEM_TIMEOUT)),
        Some(Duration::from_secs(30))
    );
    assert!(backoff.active(t0 + Duration::from_secs(29)));
    assert!(!backoff.active(t0 + Duration::from_secs(30)));
    assert_eq!(
        backoff.observe(t0, Duration::from_secs(3), Some(433)),
        Some(Duration::from_secs(60))
    );
    assert_eq!(
        backoff.observe(t0, worker::STALE_AFTER, None),
        Some(Duration::from_secs(120))
    );
    assert_eq!(
        backoff.observe(t0, Duration::from_secs(1), Some(ERROR_SEM_TIMEOUT)),
        Some(Duration::from_secs(120))
    );

    // Fast non-timeout failure does not arm stall backoff.
    let mut fast = Backoff::default();
    assert_eq!(fast.observe(t0, Duration::from_millis(5), Some(21)), None);
    assert!(!fast.active(t0));

    // Normal success clears backoff.
    assert_eq!(backoff.observe(t0, Duration::from_millis(2), None), None);
    assert!(!backoff.active(t0));
}

#[test]
fn pigeonhole_skips_legacy_probe_while_setupdi_disk_is_hung() {
    use std::sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
        mpsc,
    };
    let (release_hung, hung_gate) = mpsc::channel::<Option<u32>>();
    let hung_gate = Arc::new(Mutex::new(Some(hung_gate)));
    let legacy_spawns = Arc::new(AtomicUsize::new(0));
    let legacy_spawns_factory = legacy_spawns.clone();
    let d0 = (*disk(0).info).clone();
    let d1 = (*disk(1).info).clone();
    let d2 = (*disk(2).info).clone();
    let interfaces = Arc::new(Mutex::new(vec![
        discovery::InterfaceEntry {
            key: "i0".into(),
            path: "i0".into(),
            controller: Some("stornvme".into()),
        },
        discovery::InterfaceEntry {
            key: "i1".into(),
            path: "i1".into(),
            controller: Some("USBSTOR".into()),
        },
    ]));
    let dos = Arc::new(Mutex::new(vec![
        (0, r"\Device\Harddisk0\DR0".into()),
        (1, r"\Device\Harddisk1\DR1".into()),
    ]));
    let dos_handle = dos.clone();
    let mut tracker = tracker_with_sources(
        Box::new(FakeTopology {
            interfaces,
            dos,
            scans: Arc::new(AtomicUsize::new(0)),
            factory: Box::new(move |target| match target {
                worker::DiskTarget::Interface { key, .. } if key == "i0" => {
                    Box::new(MockOps::simple(d0.clone()))
                }
                worker::DiskTarget::Interface { .. } => Box::new(MockOps {
                    info: d1.clone(),
                    phase: None,
                    init_gate: hung_gate.lock().unwrap().take(),
                    init_outcome: None,
                    describe_outcomes: None,
                    sample_gate: None,
                    sample_count: Arc::new(AtomicUsize::new(0)),
                    baseline_resets: Arc::new(AtomicUsize::new(0)),
                }),
                worker::DiskTarget::Legacy { index, .. } => {
                    legacy_spawns_factory.fetch_add(1, Ordering::SeqCst);
                    let mut info = d2.clone();
                    info.index = *index;
                    Box::new(MockOps::simple(info))
                }
            }),
        }),
        empty_volumes(),
        None,
        Duration::from_millis(60),
        Duration::from_millis(30),
    );
    settle(&mut tracker, |t| idle(t, "i0"));
    let _ = tracker.sample();
    tracker.reconcile_legacy(false);
    // 1 unclaimed DOS drive (1) <= 1 unresolved SetupDi interface (i1): no duplicate probe.
    assert_eq!(legacy_spawns.load(Ordering::SeqCst), 0);

    // Adding a genuine non-PnP virtual disk (PhysicalDrive2) triggers legacy discovery.
    dos_handle
        .lock()
        .unwrap()
        .push((2, r"\Device\RamDisk2".into()));
    tracker.reconcile_legacy(false);
    assert!(legacy_spawns.load(Ordering::SeqCst) >= 1);

    let _ = release_hung.send(None);
}

#[test]
fn dropping_tracker_returns_immediately_while_workers_are_blocked() {
    use std::sync::{Arc, Mutex, atomic::AtomicUsize, mpsc};
    let (disk_tx, disk_rx) = mpsc::channel::<Option<u32>>();
    let (vol_tx, vol_rx) = mpsc::channel::<()>();
    let disk_rx = Arc::new(Mutex::new(Some(disk_rx)));
    let vol_rx = Arc::new(Mutex::new(Some(vol_rx)));
    let d3 = (*disk(3).info).clone();
    let mut tracker = tracker_with_sources(
        Box::new(FakeTopology {
            interfaces: Arc::new(Mutex::new(vec![discovery::InterfaceEntry {
                key: "hung".into(),
                path: "hung".into(),
                controller: Some("USBSTOR".into()),
            }])),
            dos: Arc::new(Mutex::new(vec![])),
            scans: Arc::new(AtomicUsize::new(0)),
            factory: Box::new(move |_| {
                Box::new(MockOps {
                    info: d3.clone(),
                    phase: None,
                    init_gate: disk_rx.lock().unwrap().take(),
                    init_outcome: None,
                    describe_outcomes: None,
                    sample_gate: None,
                    sample_count: Arc::new(AtomicUsize::new(0)),
                    baseline_resets: Arc::new(AtomicUsize::new(0)),
                })
            }),
        }),
        volume_probe::VolumeMapper::with_backends(
            Box::new(|| {
                let mut arr: [Option<String>; 26] = std::array::from_fn(|_| None);
                arr[3] = Some(r"\Device\HarddiskVolume9".into());
                arr
            }),
            Arc::new(move |_| {
                if let Some(rx) = vol_rx.lock().unwrap().take() {
                    let _ = rx.recv();
                }
                volume_probe::LetterOutcome::NotLocal
            }),
        ),
        None,
        Duration::from_millis(50),
        Duration::from_millis(20),
    );
    let _ = tracker.sample();
    drop(tracker);
    // Both workers still wait: the drop did not join them.
    assert!(disk_tx.send(None).is_ok());
    assert!(vol_tx.send(()).is_ok());
}

#[test]
fn startup_with_mixed_setupdi_and_legacy_disks_avoids_double_probing() {
    use std::sync::{Arc, Mutex, atomic::AtomicUsize};
    let legacy_probed: Arc<Mutex<Vec<u32>>> = Arc::new(Mutex::new(Vec::new()));
    let legacy_probed_factory = legacy_probed.clone();
    let d0 = (*disk(0).info).clone();
    let mut d5 = (*disk(5).info).clone();
    d5.model = "Virtual RAMDisk".into();
    let interfaces = Arc::new(Mutex::new(vec![discovery::InterfaceEntry {
        key: "i0".into(),
        path: "i0".into(),
        controller: Some("stornvme".into()),
    }]));
    let dos = Arc::new(Mutex::new(vec![
        (0, r"\Device\Harddisk0\DR0".into()),
        (5, r"\Device\RamDisk5".into()),
    ]));
    let mut tracker = tracker_with_sources(
        Box::new(FakeTopology {
            interfaces,
            dos,
            scans: Arc::new(AtomicUsize::new(0)),
            factory: Box::new(move |target| match target {
                worker::DiskTarget::Interface { .. } => Box::new(MockOps::simple(d0.clone())),
                worker::DiskTarget::Legacy { index, .. } => {
                    legacy_probed_factory.lock().unwrap().push(*index);
                    let mut info = d5.clone();
                    info.index = *index;
                    Box::new(MockOps::simple(info))
                }
            }),
        }),
        empty_volumes(),
        None,
        PATIENCE,
        PATIENCE,
    );
    // Construction must not eagerly spawn legacy probes before SetupDi resolves.
    assert!(legacy_probed.lock().unwrap().is_empty());

    let snap = tracker.sample();
    assert_eq!(
        snap.iter().map(|d| d.info.index).collect::<Vec<_>>(),
        vec![0, 5]
    );
    // Only the genuine non-PnP disk 5 was probed via Legacy; SetupDi disk 0 was not double-probed.
    assert_eq!(*legacy_probed.lock().unwrap(), vec![5]);
}

#[test]
fn transient_describe_failure_keeps_retry_and_recovers_metadata_and_temperature() {
    use std::sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
        mpsc,
    };
    let (desc_tx, desc_rx) = mpsc::channel::<worker::DescribeOutcome>();
    let desc_rx = Arc::new(Mutex::new(Some(desc_rx)));
    let sample_count = Arc::new(AtomicUsize::new(0));
    let sample_count_factory = sample_count.clone();

    let mut initial_info = unknown_disk(4, Vec::new());
    initial_info.history_id = "d4".into();
    let mut recovered = (*disk(4).info).clone();
    recovered.history_id = "d4".into();
    recovered.model = "Recovered NVMe".into();
    recovered.size = 512_000_000_000;
    recovered.bus = "nvme";

    let interfaces = Arc::new(Mutex::new(vec![discovery::InterfaceEntry {
        key: "d4".into(),
        path: "d4".into(),
        controller: Some("stornvme".into()),
    }]));
    let mut tracker = tracker_with_sources(
        Box::new(FakeTopology {
            interfaces,
            dos: Arc::new(Mutex::new(vec![])),
            scans: Arc::new(AtomicUsize::new(0)),
            factory: Box::new(move |_| {
                Box::new(MockOps {
                    info: initial_info.clone(),
                    phase: None,
                    init_gate: None,
                    init_outcome: Some(worker::InitOutcome::Ready(Box::new(worker::InitSuccess {
                        index: 4,
                        info: Box::new(initial_info.clone()),
                        geometry_error: Some(1167),
                        phase: None,
                        controller: Some("stornvme".into()),
                        temperature_supported: false,
                    }))),
                    describe_outcomes: desc_rx.lock().unwrap().take(),
                    sample_gate: None,
                    sample_count: sample_count_factory.clone(),
                    baseline_resets: Arc::new(AtomicUsize::new(0)),
                })
            }),
        }),
        empty_volumes(),
        None,
        PATIENCE,
        PATIENCE,
    );

    let first = tracker.sample();
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].info.size, 0);
    assert!(tracker.slots[0].needs_describe);
    assert_eq!(sample_count.load(Ordering::SeqCst), 0);

    // Transient RefreshDescribe failure must NOT clear needs_describe or geometry_error.
    desc_tx
        .send(worker::DescribeOutcome::Failed { code: 1167 })
        .unwrap();
    tracker.slots[0].next_retry = Some(Instant::now() - Duration::from_secs(1));
    let _ = tracker.sample();
    assert!(tracker.slots[0].needs_describe);
    assert_eq!(tracker.slots[0].geometry_error, Some(1167));
    assert_eq!(sample_count.load(Ordering::SeqCst), 0);

    // Subsequent successful RefreshDescribe restores metadata, temperature flag, and sampling.
    desc_tx
        .send(worker::DescribeOutcome::Updated {
            info: Box::new(recovered.clone()),
            geometry_error: None,
            temperature_supported: true,
        })
        .unwrap();
    tracker.slots[0].next_retry = Some(Instant::now() - Duration::from_secs(1));
    let after_describe = tracker.sample();
    assert_eq!(after_describe[0].info.size, recovered.size);
    assert_eq!(after_describe[0].info.model, "Recovered NVMe");
    assert!(!tracker.slots[0].needs_describe);
    assert!(tracker.slots[0].temperature_supported);

    let sampled = tracker.sample();
    assert_eq!(sampled[0].read, Some(1024));
    assert_eq!(sample_count.load(Ordering::SeqCst), 1);
}

#[test]
fn pnp_change_during_query_remove_is_preserved_until_resume() {
    use std::sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    };
    use windows::Win32::Devices::DeviceAndDriverInstallation::{
        CM_NOTIFY_ACTION_DEVICEQUERYREMOVE, CM_NOTIFY_ACTION_DEVICEQUERYREMOVEFAILED,
    };
    let file = FileFixture::new();
    let handle = DeviceHandle::fixture(&file.path);
    let phase = handle.phase_watch();
    let scans = Arc::new(AtomicUsize::new(0));
    let d0 = (*disk(0).info).clone();
    let d1 = (*disk(1).info).clone();
    let interfaces = Arc::new(Mutex::new(vec![discovery::InterfaceEntry {
        key: "d0".into(),
        path: "d0".into(),
        controller: Some("stornvme".into()),
    }]));
    let interfaces_handle = interfaces.clone();
    let watcher = discovery::InterfaceWatcher::fixture();

    let mut tracker = tracker_with_sources(
        Box::new(FakeTopology {
            interfaces,
            dos: Arc::new(Mutex::new(vec![])),
            scans: scans.clone(),
            factory: Box::new(move |target| match target {
                worker::DiskTarget::Interface { key, .. } if key == "d0" => Box::new(MockOps {
                    info: d0.clone(),
                    phase: Some(phase.clone()),
                    ..MockOps::simple(d0.clone())
                }),
                _ => Box::new(MockOps::simple(d1.clone())),
            }),
        }),
        empty_volumes(),
        Some(watcher),
        PATIENCE,
        PATIENCE,
    );
    let _ = tracker.sample();
    let scans_before = scans.load(Ordering::SeqCst);

    // Enter QueryRemove, then signal a PnP arrival of disk 1 while paused.
    handle.notify(CM_NOTIFY_ACTION_DEVICEQUERYREMOVE);
    interfaces_handle
        .lock()
        .unwrap()
        .push(discovery::InterfaceEntry {
            key: "d1".into(),
            path: "d1".into(),
            controller: Some("USBSTOR".into()),
        });
    tracker.watcher.as_ref().unwrap().signal();

    let paused = tracker.sample();
    assert_eq!(paused.len(), 1);
    assert_eq!(scans.load(Ordering::SeqCst), scans_before);

    // Once QueryRemove is cancelled, the preserved PnP signal triggers immediate discovery.
    handle.notify(CM_NOTIFY_ACTION_DEVICEQUERYREMOVEFAILED);
    let deadline = Instant::now() + PATIENCE;
    loop {
        let resumed = tracker.sample();
        if resumed.len() == 2 {
            assert_eq!(
                resumed.iter().map(|d| d.info.index).collect::<Vec<_>>(),
                vec![0, 1]
            );
            assert!(scans.load(Ordering::SeqCst) > scans_before);
            break;
        }
        assert!(
            Instant::now() < deadline,
            "preserved PnP arrival was never reconciled after resume"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn thread_label_handles_multibyte_controller_names() {
    let target = worker::DiskTarget::Interface {
        key: "k".into(),
        path: "p".into(),
        controller: Some("存储控制器驱动名称超过十二字节".into()), // i18n-ignore
    };
    let label = target.thread_label();
    assert!(label.starts_with("argus-disk-"));
    assert!(label.is_ascii());
    assert!(label.len() <= "argus-disk-".len() + 12);
}

#[test]
fn removable_media_ejection_and_insertion_update_visibility() {
    use std::sync::{Arc, Mutex, atomic::AtomicUsize, mpsc};
    let (sample_tx, sample_rx) = mpsc::channel::<Option<u32>>();
    let (desc_tx, desc_rx) = mpsc::channel::<worker::DescribeOutcome>();
    let sample_rx = Arc::new(Mutex::new(Some(sample_rx)));
    let desc_rx = Arc::new(Mutex::new(Some(desc_rx)));

    let mut with_card = (*disk(2).info).clone();
    with_card.removable = true;
    with_card.size = 64_000_000_000;
    let mut empty_reader = with_card.clone();
    empty_reader.size = 0;

    let interfaces = Arc::new(Mutex::new(vec![discovery::InterfaceEntry {
        key: "card".into(),
        path: "card".into(),
        controller: Some("RTSPER".into()),
    }]));
    let mut tracker = tracker_with_sources(
        Box::new(FakeTopology {
            interfaces,
            dos: Arc::new(Mutex::new(vec![])),
            scans: Arc::new(AtomicUsize::new(0)),
            factory: Box::new(move |_| {
                Box::new(MockOps {
                    info: with_card.clone(),
                    phase: None,
                    init_gate: None,
                    init_outcome: None,
                    describe_outcomes: desc_rx.lock().unwrap().take(),
                    sample_gate: sample_rx.lock().unwrap().take(),
                    sample_count: Arc::new(AtomicUsize::new(0)),
                    baseline_resets: Arc::new(AtomicUsize::new(0)),
                })
            }),
        }),
        empty_volumes(),
        None,
        PATIENCE,
        PATIENCE,
    );

    // Card inserted: visible with live rates.
    sample_tx.send(None).unwrap();
    let initial = tracker.sample();
    assert_eq!(initial.len(), 1);
    assert_eq!(initial[0].read, Some(1024));

    // Card ejected: Sample fails with ERROR_NOT_READY (21), scheduling RefreshDescribe.
    sample_tx.send(Some(21)).unwrap();
    let after_err = tracker.sample();
    assert!(tracker.slots[0].needs_describe);
    assert!(after_err[0].read.is_none());

    // RefreshDescribe sees size=0 + code 21 (no_media): reader hides cleanly.
    desc_tx
        .send(worker::DescribeOutcome::Updated {
            info: Box::new(empty_reader.clone()),
            geometry_error: Some(21),
            temperature_supported: false,
        })
        .unwrap();
    let ejected = tracker.sample();
    assert!(ejected.is_empty());

    // Card re-inserted: RefreshDescribe restores size > 0 and visibility.
    let mut reinserted = empty_reader;
    reinserted.size = 128_000_000_000;
    desc_tx
        .send(worker::DescribeOutcome::Updated {
            info: Box::new(reinserted),
            geometry_error: None,
            temperature_supported: false,
        })
        .unwrap();
    tracker.slots[0].next_retry = Some(Instant::now() - Duration::from_secs(1));
    let restored = tracker.sample();
    assert_eq!(restored.len(), 1);
    assert_eq!(restored[0].info.size, 128_000_000_000);
}

#[test]
fn legacy_target_replacement_respawns_worker_and_volume_only_fallback_works() {
    use std::sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    };
    let spawns = Arc::new(AtomicUsize::new(0));
    let spawns_factory = spawns.clone();
    let dos = Arc::new(Mutex::new(vec![
        (5, r"\Device\RamDiskA".into()),
        (7, r"\Device\ProtectedDisk7".into()),
    ]));
    let dos_handle = dos.clone();

    let mut tracker = tracker_with_sources(
        Box::new(FakeTopology {
            interfaces: Arc::new(Mutex::new(vec![])),
            dos,
            scans: Arc::new(AtomicUsize::new(0)),
            factory: Box::new(move |target| match target {
                worker::DiskTarget::Legacy {
                    index: 5,
                    dos_target,
                } => {
                    spawns_factory.fetch_add(1, Ordering::SeqCst);
                    let mut info = (*disk(5).info).clone();
                    info.model = dos_target.clone();
                    Box::new(MockOps::simple(info))
                }
                _ => {
                    let info = (*disk(7).info).clone();
                    Box::new(MockOps {
                        init_outcome: Some(worker::InitOutcome::Failed {
                            index: Some(7),
                            stage: "disk.open",
                            code: 5,
                        }),
                        ..MockOps::simple(info)
                    })
                }
            }),
        }),
        volume_probe::VolumeMapper::with_backends(
            Box::new(|| {
                let mut arr: [Option<String>; 26] = std::array::from_fn(|_| None);
                arr[6] = Some(r"\Device\HarddiskVolume7".into()); // G:
                arr
            }),
            Arc::new(|letter| match letter {
                "G:" => volume_probe::LetterOutcome::Disks(vec![7]),
                _ => volume_probe::LetterOutcome::NotLocal,
            }),
        ),
        None,
        PATIENCE,
        PATIENCE,
    );

    let first = tracker.sample();
    assert_eq!(spawns.load(Ordering::SeqCst), 1);
    assert_eq!(
        first.iter().map(|d| d.info.index).collect::<Vec<_>>(),
        vec![5, 7]
    );
    assert_eq!(first[0].info.model, r"\Device\RamDiskA");
    // Disk 7 failed physical open but remains listed via volume-only fallback.
    assert_eq!(first[1].info.volumes, vec!["G:"]);

    // Replacing PhysicalDrive5's DOS target must respawn its worker with fresh metadata.
    dos_handle.lock().unwrap()[0].1 = r"\Device\RamDiskB".into();
    tracker.reconcile_legacy(false);
    assert_eq!(spawns.load(Ordering::SeqCst), 2);
    let deadline = Instant::now() + PATIENCE;
    loop {
        let next = tracker.sample();
        if next.iter().any(|d| d.info.model == r"\Device\RamDiskB") {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "replaced legacy disk never reported updated metadata"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn volume_only_fallback_keeps_pool_membership() {
    use std::sync::{Arc, Mutex, atomic::AtomicUsize};
    const POOL_A: &str = "11111111-2222-4333-8444-555555555555";

    let mut tracker = DiskTracker::with_sources(
        Box::new(FakeTopology {
            interfaces: Arc::new(Mutex::new(vec![])),
            dos: Arc::new(Mutex::new(vec![(7, r"\Device\ProtectedDisk7".into())])),
            scans: Arc::new(AtomicUsize::new(0)),
            factory: Box::new(|_| {
                let info = (*disk(7).info).clone();
                Box::new(MockOps {
                    init_outcome: Some(worker::InitOutcome::Failed {
                        index: Some(7),
                        stage: "disk.open",
                        code: 5,
                    }),
                    ..MockOps::simple(info)
                })
            }),
        }),
        volume_probe::VolumeMapper::with_backends(
            Box::new(|| {
                let mut arr: [Option<String>; 26] = std::array::from_fn(|_| None);
                arr[6] = Some(r"\Device\HarddiskVolume7".into());
                arr
            }),
            Arc::new(|letter| match letter {
                "G:" => volume_probe::LetterOutcome::Disks(vec![7]),
                _ => volume_probe::LetterOutcome::NotLocal,
            }),
        ),
        None,
        PATIENCE,
        PATIENCE,
    );
    tracker.pool_source = {
        let pool = POOL_A.to_owned();
        Box::new(move |_| Arc::new(HashMap::from([(7u32, pool.clone())])))
    };

    let sample = tracker.sample();
    let fallback = sample
        .iter()
        .find(|d| d.info.index == 7)
        .expect("volume-only disk stays listed");
    assert_eq!(fallback.info.volumes, vec!["G:"]);
    assert!(fallback.info.storage_pool);
    assert_eq!(fallback.info.pool_id, POOL_A);
}

#[test]
fn legacy_disk_number_reuse_without_pnp_forces_pool_map_refresh() {
    use std::sync::{Arc, Mutex, atomic::AtomicUsize};
    const POOL_A: &str = "11111111-2222-4333-8444-555555555555";
    const POOL_B: &str = "aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee";

    let dos = Arc::new(Mutex::new(vec![(7, r"\Device\RamDiskA".to_owned())]));
    let mut tracker = DiskTracker::with_sources(
        Box::new(FakeTopology {
            interfaces: Arc::new(Mutex::new(vec![])),
            dos: dos.clone(),
            scans: Arc::new(AtomicUsize::new(0)),
            factory: Box::new(move |target| {
                let worker::DiskTarget::Legacy { dos_target, .. } = target else {
                    unreachable!("legacy target expected")
                };
                let mut info = unknown_disk(7, vec![]);
                info.size = 64 << 30;
                info.model = dos_target.clone();
                Box::new(MockOps::simple(info))
            }),
        }),
        volume_probe::VolumeMapper::with_backends(
            Box::new(|| std::array::from_fn(|_| None)),
            Arc::new(|_| volume_probe::LetterOutcome::NotLocal),
        ),
        None,
        PATIENCE,
        PATIENCE,
    );

    // Models `PoolCache` with a live 15 s TTL: only `force` consults the OS for
    // fresh pool membership; a non-forced read inside the TTL returns its cache.
    let source_pool = Arc::new(Mutex::new(POOL_A.to_owned()));
    let cached_pool = Arc::new(Mutex::new(POOL_A.to_owned()));
    let forces = Arc::new(Mutex::new(Vec::<bool>::new()));
    tracker.pool_source = {
        let source_pool = source_pool.clone();
        let cached_pool = cached_pool.clone();
        let forces = forces.clone();
        Box::new(move |force| {
            forces.lock().unwrap().push(force);
            if force {
                *cached_pool.lock().unwrap() = source_pool.lock().unwrap().clone();
            }
            let mut map = HashMap::new();
            map.insert(7, cached_pool.lock().unwrap().clone());
            Arc::new(map)
        })
    };
    tracker.pool_map = (tracker.pool_source)(true);

    let first = tracker.sample();
    let initial = first
        .iter()
        .find(|d| d.info.index == 7)
        .expect("disk 7 listed before replacement");
    assert_eq!(initial.info.pool_id, POOL_A);
    assert!(initial.info.storage_pool);

    // The device behind PhysicalDrive7 is replaced with a member of pool B,
    // without a PnP notification. A TTL-bound cache still serves pool A.
    dos.lock().unwrap()[0].1 = r"\Device\RamDiskB".into();
    *source_pool.lock().unwrap() = POOL_B.to_owned();
    let stale = (tracker.pool_source)(false);
    assert_eq!(stale.get(&7).map(String::as_str), Some(POOL_A));
    forces.lock().unwrap().clear();

    // Zero-PnP legacy reconciliation detects the DOS target change and must
    // refresh the pool map before publishing the replacement's membership.
    tracker.reconcile_legacy(false);
    let deadline = Instant::now() + PATIENCE;
    let replaced = loop {
        let next = tracker.sample();
        if let Some(disk) = next
            .iter()
            .find(|d| d.info.index == 7 && d.info.model == r"\Device\RamDiskB")
        {
            break disk.info.clone();
        }
        assert!(
            Instant::now() < deadline,
            "replaced disk never reported updated metadata"
        );
        std::thread::sleep(Duration::from_millis(10));
    };
    assert!(
        forces.lock().unwrap().contains(&true),
        "replacement must force pool refresh"
    );
    assert_eq!(replaced.pool_id, POOL_B);
    assert!(replaced.storage_pool);
}

#[test]
fn pool_refresh_consumes_dirty_once_and_never_triple_refreshes() {
    use super::pool_refresh_mode;

    // PnP flag already set while slots also changed: still one forced refresh,
    // and because `sample` consumed `pool_map_dirty` unconditionally, the next
    // unchanged sample refreshes nothing (no third forced pass either).
    assert_eq!(pool_refresh_mode(true, true, true), Some(true));
    assert_eq!(pool_refresh_mode(false, false, false), None);
    // Non-PnP slot replacement forces once; periodic reconcile uses TTL cache.
    assert_eq!(pool_refresh_mode(false, true, false), Some(true));
    assert_eq!(pool_refresh_mode(false, false, true), Some(false));

    use std::sync::{Arc, Mutex};
    const POOL_A: &str = "11111111-2222-4333-8444-555555555555";
    let dos = Arc::new(Mutex::new(vec![(7, r"\Device\RamDiskA".to_owned())]));
    let mut tracker = DiskTracker::with_sources(
        Box::new(FakeTopology {
            interfaces: Arc::new(Mutex::new(vec![])),
            dos: dos.clone(),
            scans: Arc::new(std::sync::atomic::AtomicUsize::new(0)),
            factory: Box::new(|target| {
                let worker::DiskTarget::Legacy { dos_target, .. } = target else {
                    unreachable!("legacy target expected")
                };
                let mut info = unknown_disk(7, vec![]);
                info.size = 64 << 30;
                info.model = dos_target.clone();
                Box::new(MockOps::simple(info))
            }),
        }),
        volume_probe::VolumeMapper::with_backends(
            Box::new(|| std::array::from_fn(|_| None)),
            Arc::new(|_| volume_probe::LetterOutcome::NotLocal),
        ),
        None,
        PATIENCE,
        PATIENCE,
    );
    let calls = Arc::new(Mutex::new(Vec::<bool>::new()));
    tracker.pool_source = {
        let calls = calls.clone();
        Box::new(move |force| {
            calls.lock().unwrap().push(force);
            let mut map = HashMap::new();
            map.insert(7, POOL_A.to_owned());
            Arc::new(map)
        })
    };

    // Construction's `reconcile_interfaces` must not refresh `pool_map` on
    // its own; the first `sample` performs the single forced refresh.
    assert!(calls.lock().unwrap().is_empty());
    let _ = tracker.sample();
    let after_first = calls.lock().unwrap().clone();
    assert_eq!(after_first.iter().filter(|&&f| f).count(), 1);

    // Replace the legacy disk without PnP, then run reconciliation explicitly
    // (records dirty) followed by samples: exactly one more forced refresh
    // overall and no lingering dirty refresh on unchanged samples.
    dos.lock().unwrap()[0].1 = r"\Device\RamDiskB".into();
    calls.lock().unwrap().clear();
    tracker.reconcile_interfaces(Instant::now(), true);
    assert!(
        calls.lock().unwrap().is_empty(),
        "reconcile_interfaces itself must not refresh pool map"
    );
    let _ = tracker.sample();
    let _ = tracker.sample();
    let calls_after = calls.lock().unwrap().clone();
    assert_eq!(
        calls_after,
        vec![true],
        "expected exactly one forced refresh, got {calls_after:?}"
    );
}

#[test]
fn volume_mapper_ignores_stale_replies_and_caps_in_flight_probes() {
    use std::sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
        mpsc,
    };
    let current_target: Arc<Mutex<Option<String>>> =
        Arc::new(Mutex::new(Some(r"\Device\HarddiskVolume1".into())));
    let current_target_scan = current_target.clone();
    let probe_calls = Arc::new(AtomicUsize::new(0));
    let probe_calls_cb = probe_calls.clone();
    let (gate_tx, gate_rx) = mpsc::channel::<()>();
    let gate_rx = Arc::new(Mutex::new(gate_rx));

    let mut mapper = volume_probe::VolumeMapper::with_backends(
        Box::new(move || {
            let mut arr: [Option<String>; 26] = std::array::from_fn(|_| None);
            arr[4] = current_target_scan.lock().unwrap().clone(); // E:
            arr
        }),
        Arc::new(move |_| {
            probe_calls_cb.fetch_add(1, Ordering::SeqCst);
            let _ = gate_rx.lock().unwrap().recv();
            volume_probe::LetterOutcome::Disks(vec![9])
        }),
    );

    let (tx, rx) = mpsc::channel();
    let t0 = Instant::now();
    // Target v1 -> spawns probe #1 (blocked).
    assert_eq!(mapper.sync(t0, false, false, &tx, |r| r), 1);
    // Target v2 -> spawns probe #2 (blocked), reaching MAX_IN_FLIGHT_PER_LETTER (2).
    *current_target.lock().unwrap() = Some(r"\Device\HarddiskVolume2".into());
    assert_eq!(mapper.sync(t0, false, false, &tx, |r| r), 1);
    // Target v3 -> capped at 2 in-flight probes; must NOT spawn a 3rd thread.
    *current_target.lock().unwrap() = Some(r"\Device\HarddiskVolume3".into());
    assert_eq!(mapper.sync(t0, false, false, &tx, |r| r), 0);

    // Wait for both spawned threads to enter the prober, then release the stale probes.
    let deadline = Instant::now() + PATIENCE;
    while probe_calls.load(Ordering::SeqCst) < 2 {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(5));
    }
    gate_tx.send(()).unwrap();
    gate_tx.send(()).unwrap();
    let r1 = rx.recv_timeout(PATIENCE).unwrap();
    let r2 = rx.recv_timeout(PATIENCE).unwrap();
    // Both replies belong to older generations (v1/v2) while slot is at v3: both must be ignored.
    assert!(!mapper.apply(r1));
    assert!(!mapper.apply(r2));
    assert!(mapper.volumes().is_empty());

    // Now that in-flight dropped back to 0, v3 dispatches and populates disk 9.
    assert_eq!(mapper.sync(t0, false, false, &tx, |r| r), 1);
    gate_tx.send(()).unwrap();
    let r3 = rx.recv_timeout(PATIENCE).unwrap();
    assert!(mapper.apply(r3));
    assert_eq!(
        mapper.volumes().get(&9).map(Vec::as_slice),
        Some(["E:".into()].as_slice())
    );
}
