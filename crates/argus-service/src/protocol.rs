//! What travels over the service's pipe: requests, replies and the typed
//! pairs of the two that clients use. Carrying a request out is in
//! `operations`.

use argus_core::actions::{ActionError, CpuSets, IoPriority, MemoryPriority, Priority};
use argus_core::services::{ServiceAction, StartType};
use argus_core::{BirthTime, ProcessBirthMs};
use serde::{Deserialize, Serialize};

pub const MAX_FRAME: usize = 16 * 1024;
pub const MAX_REPLY: usize = 1024 * 1024;

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "camelCase", deny_unknown_fields)]
pub enum Operation {
    Ping,
    RestoreTaskManager,
    NetworkSnapshot,
    SensorSnapshot {},
    MemorySnapshot {},
    DiskSnapshot {},
    DiskDetails {
        index: u32,
    },
    FindHandles {
        paths: Vec<String>,
    },
    ApplyRule {
        pid: u32,
        create_time: ProcessBirthMs,
        priority: Option<Priority>,
        efficiency: Option<bool>,
    },
    Terminate {
        pid: u32,
        create_time: ProcessBirthMs,
    },
    Priority {
        pid: u32,
        create_time: ProcessBirthMs,
        priority: Priority,
    },
    Efficiency {
        pid: u32,
        create_time: ProcessBirthMs,
        on: bool,
    },
    IoPriority {
        pid: u32,
        create_time: ProcessBirthMs,
        priority: IoPriority,
    },
    MemoryPriority {
        pid: u32,
        create_time: ProcessBirthMs,
        priority: MemoryPriority,
    },
    CpuSets {
        pid: u32,
        create_time: ProcessBirthMs,
        sets: CpuSets,
    },
    Suspend {
        pid: u32,
        create_time: ProcessBirthMs,
        suspend: bool,
    },
    ControlService {
        name: String,
        action: ServiceAction,
    },
    ServiceStartType {
        name: String,
        start_type: StartType,
    },
    /// Removes a service; a running one goes once it has stopped.
    DeleteService {
        name: String,
    },
    /// Writes `Start` in the registry key of a packaged service whose SCM
    /// security descriptor refuses the change.
    ServiceStartTypeRegistry {
        name: String,
        start_type: StartType,
    },
    CloseConnection {
        local_address: String,
        local_port: u16,
        remote_address: String,
        remote_port: u16,
    },
    /// Enables or disables one device by its instance id.
    SetDeviceState {
        instance_id: String,
        enable: bool,
    },
    /// Removes one device subtree; with `delete_driver` also uninstalls its
    /// third-party OEM INF package when the device uses one.
    RemoveDevice {
        instance_id: String,
        delete_driver: bool,
    },
    /// Asks Configuration Manager to rescan for hardware changes.
    RescanDevices {
        synchronous: bool,
    },
    /// Installs a driver package from the INF file the user picked.
    InstallDriver {
        inf_path: String,
    },
    /// Rolls one device back to its previously installed driver.
    RollbackDriver {
        instance_id: String,
    },
    /// Arms or disarms a device's wake capability.
    SetWakeArmed {
        instance_id: String,
        enable: bool,
    },
}

/// The outcome of a device write operation: success or the Configuration
/// Manager / Win32 code that refused it, and whether a restart is needed.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct DeviceOpOutcome {
    pub ok: bool,
    pub reboot_required: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub configret: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub win32_error: Option<u32>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub protocol: u32,
    pub operation: Operation,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "camelCase")]
pub enum Reply {
    Pong {
        version: String,
        protocol: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        diagnostics: Option<crate::ServiceDiagnostics>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sensor_driver_version: Option<u32>,
    },
    Done,
    Network(Option<crate::NetworkFrame>),
    Disk(Option<argus_core::disk_process::DiskSnapshot>),
    /// The service's disk query failed: why, in fixed words and codes.
    DiskFailed(argus_core::disk_process::DiskFailure),
    DiskDetails(Box<argus_core::hardware::disk_details::DiskDetails>),
    Sensors(Box<argus_core::hardware::CpuSensors>),
    Memory(Option<argus_core::hardware::MemorySensors>),
    Handles(argus_core::handles::HandleReport),
    Priority(Priority),
    DeviceOp(DeviceOpOutcome),
    Error(ActionError),
    ProtocolMismatch {
        protocol: u32,
    },
}

/// Typed binding between a wire `Operation` and the `Reply` variant expected
/// from the service (`PROTOCOL = 15`).
pub trait RpcOperation {
    type Output;
    fn into_operation(self) -> Operation;
    fn parse_reply(reply: Reply) -> crate::util::Result<Self::Output>;
}

pub(crate) struct PingOp;
impl RpcOperation for PingOp {
    type Output = Option<u32>;
    fn into_operation(self) -> Operation {
        Operation::Ping
    }
    fn parse_reply(reply: Reply) -> crate::util::Result<Self::Output> {
        match reply {
            Reply::Pong {
                sensor_driver_version,
                ..
            } => Ok(sensor_driver_version),
            _ => Err(crate::util::INCOMPATIBLE),
        }
    }
}

pub(crate) struct NetworkSnapshotOp;
impl RpcOperation for NetworkSnapshotOp {
    type Output = Option<crate::NetworkFrame>;
    fn into_operation(self) -> Operation {
        Operation::NetworkSnapshot
    }
    fn parse_reply(reply: Reply) -> crate::util::Result<Self::Output> {
        match reply {
            Reply::Network(frame) => Ok(frame),
            _ => Err(crate::util::INCOMPATIBLE),
        }
    }
}

pub(crate) struct MemorySnapshotOp;
impl RpcOperation for MemorySnapshotOp {
    type Output = Option<argus_core::hardware::MemorySensors>;
    fn into_operation(self) -> Operation {
        Operation::MemorySnapshot {}
    }
    fn parse_reply(reply: Reply) -> crate::util::Result<Self::Output> {
        match reply {
            Reply::Memory(frame) => Ok(frame),
            _ => Err(crate::util::INCOMPATIBLE),
        }
    }
}

pub(crate) struct SensorSnapshotOp;
impl RpcOperation for SensorSnapshotOp {
    type Output = Box<argus_core::hardware::CpuSensors>;
    fn into_operation(self) -> Operation {
        Operation::SensorSnapshot {}
    }
    fn parse_reply(reply: Reply) -> crate::util::Result<Self::Output> {
        match reply {
            Reply::Sensors(frame) => Ok(frame),
            _ => Err(crate::util::INCOMPATIBLE),
        }
    }
}

pub(crate) struct DiskSnapshotOp;
impl RpcOperation for DiskSnapshotOp {
    type Output = Reply;
    fn into_operation(self) -> Operation {
        Operation::DiskSnapshot {}
    }
    fn parse_reply(reply: Reply) -> crate::util::Result<Self::Output> {
        Ok(reply)
    }
}

pub(crate) struct ApplyRuleOp {
    pub pid: u32,
    pub create_time: ProcessBirthMs,
    pub priority: Option<Priority>,
    pub efficiency: Option<bool>,
}
impl RpcOperation for ApplyRuleOp {
    type Output = Result<(), ActionError>;
    fn into_operation(self) -> Operation {
        Operation::ApplyRule {
            pid: self.pid,
            create_time: self.create_time,
            priority: self.priority,
            efficiency: self.efficiency,
        }
    }
    fn parse_reply(reply: Reply) -> crate::util::Result<Self::Output> {
        match reply {
            Reply::Done => Ok(Ok(())),
            Reply::Error(e) => Ok(Err(e)),
            _ => Err(crate::util::INCOMPATIBLE),
        }
    }
}

/// A driver installation takes only a local absolute INF file path: a drive
/// letter, no UNC or device prefix, no parent-directory segments, no control
/// characters or quotes, and a bounded length.
fn valid_inf_path(path: &str) -> bool {
    if path.is_empty()
        || path.len() > 1024
        || path.chars().any(char::is_control)
        || path.contains('"')
        || !path.to_ascii_lowercase().ends_with(".inf")
    {
        return false;
    }
    let bytes = path.as_bytes();
    let drive_letter = bytes[0].is_ascii_alphabetic()
        && bytes.get(1) == Some(&b':')
        && matches!(bytes.get(2), Some(b'\\' | b'/'));
    if !drive_letter {
        return false;
    }
    let rest = &path[3..];
    let mut segments = rest.split(['\\', '/']);
    let mut last = "";
    for segment in segments.by_ref() {
        if segment == ".." || segment.contains(':') {
            return false;
        }
        if !segment.is_empty() {
            last = segment;
        }
    }
    // The file name must carry a non-empty stem before the extension.
    last.len() > 4
}

impl Operation {
    pub fn validate(&self) -> Result<(), ActionError> {
        match self {
            Self::DiskDetails { index } => {
                if *index > 4095 {
                    return Err(ActionError::Refused);
                }
            }
            Self::FindHandles { paths } => argus_core::handles::validate_paths(paths)?,
            Self::ApplyRule {
                pid, create_time, ..
            }
            | Self::Terminate { pid, create_time }
            | Self::Priority {
                pid, create_time, ..
            }
            | Self::Efficiency {
                pid, create_time, ..
            }
            | Self::MemoryPriority {
                pid, create_time, ..
            }
            | Self::Suspend {
                pid, create_time, ..
            } => {
                if *pid <= 4
                    || *pid == std::process::id()
                    || !matches!(create_time.birth(), BirthTime::Verified(_))
                {
                    return Err(ActionError::Refused);
                }
            }
            // A custom set is only read, never sent.
            Self::CpuSets {
                pid,
                create_time,
                sets,
            } => {
                if *pid <= 4
                    || *pid == std::process::id()
                    || !matches!(create_time.birth(), BirthTime::Verified(_))
                    || !sets.settable()
                {
                    return Err(ActionError::Refused);
                }
            }
            // High and critical I/O are Windows's own levels.
            Self::IoPriority {
                pid,
                create_time,
                priority,
            } => {
                if *pid <= 4
                    || *pid == std::process::id()
                    || !matches!(create_time.birth(), BirthTime::Verified(_))
                    || !priority.settable()
                {
                    return Err(ActionError::Refused);
                }
            }
            Self::ControlService { name, .. }
            | Self::ServiceStartType { name, .. }
            | Self::DeleteService { name }
            | Self::ServiceStartTypeRegistry { name, .. } => {
                if name.is_empty()
                    || name.len() > 256
                    || name.contains(['\0', '/', '\\'])
                    || crate::is_own_service(name)
                {
                    return Err(ActionError::Refused);
                }
            }
            Self::CloseConnection {
                local_address,
                remote_address,
                ..
            } => {
                if local_address.parse::<std::net::Ipv4Addr>().is_err()
                    || remote_address.parse::<std::net::Ipv4Addr>().is_err()
                {
                    return Err(ActionError::Refused);
                }
            }
            Self::SetDeviceState { instance_id, .. }
            | Self::RemoveDevice { instance_id, .. }
            | Self::RollbackDriver { instance_id }
            | Self::SetWakeArmed { instance_id, .. } => {
                if instance_id.is_empty()
                    || instance_id.len() > 200
                    || instance_id.chars().any(char::is_control)
                    || !instance_id.contains('\\')
                {
                    return Err(ActionError::Refused);
                }
            }
            Self::InstallDriver { inf_path } => {
                if !valid_inf_path(inf_path) {
                    return Err(ActionError::Refused);
                }
            }
            Self::RescanDevices { .. } => {}
            Self::Ping
            | Self::NetworkSnapshot
            | Self::SensorSnapshot {}
            | Self::MemorySnapshot {}
            | Self::DiskSnapshot {}
            | Self::RestoreTaskManager => {}
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_start_type_guards_the_name_like_the_scm_operation() {
        let op = |name: &str| Operation::ServiceStartTypeRegistry {
            name: name.into(),
            start_type: StartType::Manual,
        };
        for name in [
            "",
            "ArgusPrivileged",
            "argusprivilegeddev",
            r"Foo\..\Bar",
            "a/b",
            "x\0",
        ] {
            assert!(
                matches!(op(name).validate(), Err(ActionError::Refused)),
                "{name}"
            );
        }
        assert!(op("CoworkVMService").validate().is_ok());
        let json =
            r#"{"op":"serviceStartTypeRegistry","name":"CoworkVMService","start_type":"manual"}"#;
        assert!(serde_json::from_str::<Operation>(json).is_ok());
        assert!(serde_json::from_str::<Operation>(&json.replace("manual", "boot")).is_err());
    }

    #[test]
    fn device_operations_reject_bad_instance_ids_and_round_trip() {
        let long = "A".repeat(201);
        for id in ["", "x\0y", "a\nb", long.as_str()] {
            assert!(matches!(
                Operation::SetDeviceState {
                    instance_id: id.into(),
                    enable: true
                }
                .validate(),
                Err(ActionError::Refused)
            ));
            assert!(matches!(
                Operation::RemoveDevice {
                    instance_id: id.into(),
                    delete_driver: false
                }
                .validate(),
                Err(ActionError::Refused)
            ));
        }
        let ok = Operation::SetDeviceState {
            instance_id: r"USB\VID_046D&PID_C52B\CONTOSO".into(),
            enable: false,
        };
        assert!(ok.validate().is_ok());
        let json = r#"{"op":"setDeviceState","instance_id":"USB\\VID_046D","enable":false}"#;
        assert!(serde_json::from_str::<Operation>(json).is_ok());
        assert!(
            serde_json::from_str::<Operation>(
                r#"{"op":"setDeviceState","instance_id":"x","enable":false,"extra":1}"#
            )
            .is_err()
        );
        assert!(
            serde_json::from_str::<Operation>(r#"{"op":"rescanDevices","synchronous":true}"#)
                .is_ok()
        );
        let reply = Reply::DeviceOp(DeviceOpOutcome {
            ok: false,
            reboot_required: false,
            configret: Some(51),
            win32_error: None,
        });
        let text = serde_json::to_string(&reply).unwrap();
        assert!(text.contains("deviceOp") && text.contains("configret"));
    }

    #[test]
    fn driver_and_wake_operations_validate_their_arguments() {
        for path in [
            "",
            r"C:\Drivers\contoso.exe",
            "contoso.inf\0",
            r#"C:\Drivers\"quoted.inf"#,
            r"\\server\share\contoso.inf",
            r"\\?\C:\Drivers\contoso.inf",
            r"Drivers\contoso.inf",
            r"C:\Drivers\..\contoso.inf",
            r"C:\.inf",
            &format!("C:\\{}.inf", "a".repeat(1024)),
        ] {
            assert!(
                matches!(
                    Operation::InstallDriver {
                        inf_path: path.into()
                    }
                    .validate(),
                    Err(ActionError::Refused)
                ),
                "{path}"
            );
        }
        assert!(
            Operation::InstallDriver {
                inf_path: r"C:\Drivers\Contoso Test.INF".into()
            }
            .validate()
            .is_ok()
        );
        for id in ["", "x\0y", "a\nb", "not-a-device-id"] {
            assert!(matches!(
                Operation::RollbackDriver {
                    instance_id: id.into()
                }
                .validate(),
                Err(ActionError::Refused)
            ));
            assert!(matches!(
                Operation::SetWakeArmed {
                    instance_id: id.into(),
                    enable: true
                }
                .validate(),
                Err(ActionError::Refused)
            ));
        }
        assert!(
            Operation::RollbackDriver {
                instance_id: r"PCI\VEN_1AF4&DEV_1050".into()
            }
            .validate()
            .is_ok()
        );
        assert!(
            Operation::SetWakeArmed {
                instance_id: r"USB\VID_046D&PID_C52B".into(),
                enable: false
            }
            .validate()
            .is_ok()
        );
        assert!(
            serde_json::from_str::<Operation>(
                r#"{"op":"installDriver","inf_path":"C:\\Drivers\\contoso.inf"}"#
            )
            .is_ok()
        );
        assert!(
            serde_json::from_str::<Operation>(
                r#"{"op":"rollbackDriver","instance_id":"PCI\\VEN_1AF4"}"#
            )
            .is_ok()
        );
        assert!(
            serde_json::from_str::<Operation>(
                r#"{"op":"setWakeArmed","instance_id":"PCI\\VEN_1AF4","enable":true}"#
            )
            .is_ok()
        );
        assert!(
            serde_json::from_str::<Operation>(
                r#"{"op":"installDriver","inf_path":"x.inf","args":"/q"}"#
            )
            .is_err()
        );
    }

    #[test]
    fn disk_details_accept_only_a_bounded_disk_number() {
        for input in [
            r#"{"op":"diskDetails","index":0,"command":176}"#,
            r#"{"op":"diskDetails","index":0,"path":"C:"}"#,
            r#"{"op":"diskDetails","index":-1}"#,
        ] {
            assert!(serde_json::from_str::<Operation>(input).is_err());
        }
        assert!(Operation::DiskDetails { index: 0 }.validate().is_ok());
        assert!(Operation::DiskDetails { index: 4096 }.validate().is_err());
    }

    #[test]
    fn io_and_memory_priority_refuse_reserved_levels_and_protected_targets() {
        let io = |pid, create_time, priority| Operation::IoPriority {
            pid,
            create_time: ProcessBirthMs::from_raw(create_time),
            priority,
        };
        let memory = |pid, create_time| Operation::MemoryPriority {
            pid,
            create_time: ProcessBirthMs::from_raw(create_time),
            priority: MemoryPriority::VeryLow,
        };
        for (pid, create_time) in [(0, 1), (4, 1), (std::process::id(), 1), (1234, 0)] {
            assert!(matches!(
                io(pid, create_time, IoPriority::Low).validate(),
                Err(ActionError::Refused)
            ));
            assert!(matches!(
                memory(pid, create_time).validate(),
                Err(ActionError::Refused)
            ));
        }
        for priority in [IoPriority::High, IoPriority::Critical] {
            assert!(matches!(
                io(1234, 1, priority).validate(),
                Err(ActionError::Refused)
            ));
        }
        assert!(io(1234, 1, IoPriority::VeryLow).validate().is_ok());
        assert!(memory(1234, 1).validate().is_ok());
        for valid in [
            r#"{"op":"ioPriority","pid":1234,"create_time":1,"priority":"veryLow"}"#,
            r#"{"op":"memoryPriority","pid":1234,"create_time":1,"priority":"belowNormal"}"#,
        ] {
            assert!(serde_json::from_str::<Operation>(valid).is_ok());
        }
        for invalid in [
            r#"{"op":"ioPriority","pid":1234,"create_time":1,"priority":"idle"}"#,
            r#"{"op":"memoryPriority","pid":1234,"create_time":1,"priority":6}"#,
            r#"{"op":"memoryPriority","pid":1234,"create_time":1,"priority":"low","tree":true}"#,
        ] {
            assert!(serde_json::from_str::<Operation>(invalid).is_err());
        }
    }

    #[test]
    fn cpu_sets_refuse_custom_sets_and_protected_targets() {
        let sets = |pid, create_time, sets| Operation::CpuSets {
            pid,
            create_time: ProcessBirthMs::from_raw(create_time),
            sets,
        };
        for (pid, create_time) in [(0, 1), (4, 1), (std::process::id(), 1), (1234, 0)] {
            assert!(matches!(
                sets(pid, create_time, CpuSets::Performance).validate(),
                Err(ActionError::Refused)
            ));
        }
        assert!(matches!(
            sets(1234, 1, CpuSets::Custom).validate(),
            Err(ActionError::Refused)
        ));
        for choice in [CpuSets::All, CpuSets::Performance, CpuSets::Efficient] {
            assert!(sets(1234, 1, choice).validate().is_ok());
        }
        assert!(
            serde_json::from_str::<Operation>(
                r#"{"op":"cpuSets","pid":1234,"create_time":1,"sets":"efficient"}"#
            )
            .is_ok()
        );
        for invalid in [
            r#"{"op":"cpuSets","pid":1234,"create_time":1,"sets":"pCores"}"#,
            r#"{"op":"cpuSets","pid":1234,"create_time":1,"sets":[1,2]}"#,
            r#"{"op":"cpuSets","pid":1234,"create_time":1,"sets":"all","mask":3}"#,
        ] {
            assert!(serde_json::from_str::<Operation>(invalid).is_err());
        }
    }

    #[test]
    fn disk_details_round_trip_preserves_protocol_specific_fields() {
        let details = serde_json::from_value(serde_json::json!({
            "index": 0, "queriedAt": 1, "volumes": [], "viaService": false, "queries": [],
            "ataIdentity": {"model":"Disk", "serialNumber":"0000Factory", "smartSupported":true,
                "smartEnabled":true, "rotationRpm":7200, "solidState":false},
            "smartHealth": {"source":"sat", "predictFailure":null, "attributes":[
                {"id":5,"flags":1,"current":100,"worst":90,"threshold":null,"raw":[1,2,3,4,5,6],"failing":false}
            ],"counters":[]}
        })).unwrap();
        let bytes = serde_json::to_vec(&Reply::DiskDetails(Box::new(details))).unwrap();
        assert!(bytes.len() < MAX_REPLY);
        let Reply::DiskDetails(decoded) = serde_json::from_slice::<Reply>(&bytes).unwrap() else {
            panic!("wrong reply");
        };
        assert_eq!(
            decoded.ata_identity.unwrap().serial_number.as_deref(),
            Some("0000Factory")
        );
        let health = decoded.smart_health.unwrap();
        assert_eq!(health.predict_failure, None);
        assert_eq!(health.attributes[0].raw, [1, 2, 3, 4, 5, 6]);
        assert_eq!(health.attributes[0].threshold, None);
    }

    #[test]
    fn expanded_cpu_snapshot_stays_within_the_reply_budget() {
        use argus_core::hardware::{
            CoreTemperature, CpuCoreSensors, CpuMetric, CpuMetricKind, CpuSensorSource, CpuSensors,
        };
        let value = CpuCoreSensors {
            core: 255,
            group: 3,
            processor: 63,
            celsius: Some(125.0),
            distance_to_limit: Some(127.0),
            clock_mhz: Some(12000.0),
            effective_mhz: Some(12000.0),
            watts: Some(2000.0),
            vid: Some(2.0),
            multiplier: Some(120.0),
            c0_percent: Some(100.0),
            thermal_throttling: Some(true),
            voltage: Some(2.0),
            smu_c0_percent: Some(100.0),
            c1_percent: Some(100.0),
            c6_percent: Some(100.0),
            os_c1_percent: Some(100.0),
            os_c2_percent: Some(100.0),
            os_c3_percent: Some(100.0),
            efficient: true,
            limits: [
                argus_core::hardware::CpuLimitReason::Thermal,
                argus_core::hardware::CpuLimitReason::Prochot,
                argus_core::hardware::CpuLimitReason::CriticalTemperature,
                argus_core::hardware::CpuLimitReason::Power,
                argus_core::hardware::CpuLimitReason::Current,
                argus_core::hardware::CpuLimitReason::CrossDomain,
            ]
            .into_iter()
            .map(|reason| argus_core::hardware::CpuLimitStatus {
                reason,
                active: true,
                occurred: true,
            })
            .collect(),
        };
        let reply = Reply::Sensors(Box::new(CpuSensors {
            cores: vec![value; 256],
            core_temperatures: vec![
                CoreTemperature {
                    group: 3,
                    processor: 63,
                    celsius: 125.0
                };
                256
            ],
            metrics: vec![
                CpuMetric {
                    kind: CpuMetricKind::SecondCoreVrmCelsius,
                    value: 1234.5678,
                    source: CpuSensorSource::Svi3
                };
                64
            ],
            ..Default::default()
        }));
        let bytes = serde_json::to_vec(&reply).unwrap();
        assert!(bytes.len() < 256 * 1024);
        assert!(bytes.len() < MAX_REPLY);
        assert!(serde_json::from_slice::<Reply>(&bytes).is_ok());
        // Boxing affects in-process layout only; older wire snapshots still decode.
        assert!(matches!(
            serde_json::from_str::<Reply>(r#"{"kind":"sensors","value":{"state":"ready"}}"#).unwrap(),
            Reply::Sensors(frame) if frame.state == argus_core::hardware::SensorState::Ready
        ));
    }

    #[test]
    fn handle_queries_validate_paths_and_bound_the_reply() {
        assert!(
            Operation::FindHandles {
                paths: vec![r"\\server\share".into()]
            }
            .validate()
            .is_err()
        );
        assert!(
            Operation::FindHandles {
                paths: vec![r"C:\folder".into()]
            }
            .validate()
            .is_ok()
        );
        let reply = Reply::Handles(argus_core::handles::HandleReport {
            lockers: (0..argus_core::handles::MAX_LOCKERS)
                .map(|pid| argus_core::handles::HandleLocker {
                    pid: pid as u32,
                    create_time: ProcessBirthMs::from_raw(i64::MAX),
                    name: "\u{0001}".repeat(256),
                    path: "\u{0001}".repeat(1024),
                    count: usize::MAX,
                })
                .collect(),
            summary: Default::default(),
        });
        assert!(serde_json::to_vec(&reply).unwrap().len() < MAX_REPLY);
    }

    #[test]
    fn largest_network_snapshot_fits_the_reply_budget() {
        let reply = Reply::Network(Some(crate::NetworkFrame {
            epoch: "0".repeat(38),
            elapsed_us: u64::MAX,
            counters: (0..crate::network::MAX_COUNTERS)
                .map(|_| (u32::MAX, u64::MAX, u64::MAX, u64::MAX, u64::MAX))
                .collect(),
        }));
        assert!(serde_json::to_vec(&reply).unwrap().len() < MAX_REPLY);
    }

    #[test]
    fn rejects_unchecked_processes_and_service_self_control() {
        assert!(
            Operation::Terminate {
                pid: 100,
                create_time: ProcessBirthMs::KERNEL_BOOT
            }
            .validate()
            .is_err()
        );
        assert!(
            Operation::Terminate {
                pid: 4,
                create_time: ProcessBirthMs::from_raw(1)
            }
            .validate()
            .is_err()
        );
        assert!(
            Operation::ControlService {
                name: "argusprivilegedDEV".into(),
                action: ServiceAction::Stop
            }
            .validate()
            .is_err()
        );
        assert!(
            Operation::ControlService {
                name: "Spooler\0other".into(),
                action: ServiceAction::Start
            }
            .validate()
            .is_err()
        );
        // Argus's own service is never deleted through itself.
        for name in ["ArgusPrivileged", "argusprivilegeddev", "", r"a\b"] {
            assert!(
                Operation::DeleteService { name: name.into() }
                    .validate()
                    .is_err()
            );
        }
        assert!(
            Operation::DeleteService {
                name: "Spooler".into()
            }
            .validate()
            .is_ok()
        );
    }

    #[test]
    fn rejects_unknown_operations_and_force_flag() {
        assert!(
            serde_json::from_str::<Operation>(r#"{"op":"sensorSnapshot","register":416}"#).is_err()
        );
        assert!(
            serde_json::from_str::<Operation>(
                r#"{"op":"sensorSnapshot","module":"untrusted.bin"}"#
            )
            .is_err()
        );
        assert!(
            serde_json::from_str::<Operation>(r#"{"op":"sensorSnapshot"}"#)
                .unwrap()
                .validate()
                .is_ok()
        );
        assert!(
            serde_json::from_str::<Request>(
                r#"{"protocol":1,"operation":{"op":"execute","command":"cmd"}}"#
            )
            .is_err()
        );
        assert!(
            serde_json::from_str::<Operation>(
                r#"{"op":"terminate","pid":5,"create_time":1,"force":true}"#
            )
            .is_err()
        );
    }
}
