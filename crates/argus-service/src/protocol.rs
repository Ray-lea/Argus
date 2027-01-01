//! What travels over the service's pipe: requests, replies and the typed
//! pairs of the two that clients use. Carrying a request out is in
//! `operations`.

use argus_core::actions::{
    ActionError, CoreChange, CoreLimits, IoPriority, MemoryPriority, Priority,
};
use argus_core::process::users;
use argus_core::rules::RuleActions;
use argus_core::services::{ServiceAction, StartType};
use argus_core::{BirthTime, ProcessBirthMs};
use serde::{Deserialize, Serialize};

pub const MAX_FRAME: usize = 16 * 1024;
pub const MAX_REPLY: usize = 1024 * 1024;
/// Two 256-unit account fields per process, even at six JSON bytes per unit.
pub(crate) const MAX_PROCESS_USERS: usize = 256;

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(test, derive(Clone))]
#[serde(tag = "op", rename_all = "camelCase", deny_unknown_fields)]
pub enum Operation {
    Ping,
    RestoreTaskManager,
    NetworkSnapshot,
    SensorSnapshot {},
    MemorySnapshot {},
    /// Frames of the AMD power table, only where its layout is not known.
    SmuTableSample {},
    DiskSnapshot {},
    ProcessUsers {
        keys: Vec<users::Key>,
    },
    DiskDetails {
        index: u32,
    },
    FindHandles {
        paths: Vec<String>,
    },
    /// What a rule asks of a process. Answered with `Reply::Cores` where it
    /// sets the cores, and `Reply::Done` otherwise.
    ApplyRule {
        pid: u32,
        create_time: ProcessBirthMs,
        priority: Option<Priority>,
        efficiency: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        io_priority: Option<IoPriority>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        memory_priority: Option<MemoryPriority>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cores: Option<CoreChange>,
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
    Cores {
        pid: u32,
        create_time: ProcessBirthMs,
        change: CoreChange,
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
    ProcessUsers(Vec<users::Entry>),
    /// The service's disk query failed: why, in fixed words and codes.
    DiskFailed(argus_core::disk_process::DiskFailure),
    DiskDetails(Box<argus_core::hardware::disk_details::DiskDetails>),
    Sensors(Box<argus_core::hardware::CpuSensors>),
    Memory(Option<argus_core::hardware::MemorySensors>),
    SmuTable(Box<argus_core::hardware::SmuTableSample>),
    Handles(argus_core::handles::HandleReport),
    Priority(Priority),
    /// What the process is kept to after the change.
    Cores(CoreLimits),
    Error(ActionError),
    ProtocolMismatch {
        protocol: u32,
    },
}

/// Typed binding between a wire `Operation` and the `Reply` variant expected
/// from the service (`crate::PROTOCOL`).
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

pub(crate) struct ProcessUsersOp(pub Vec<users::Key>);
impl RpcOperation for ProcessUsersOp {
    type Output = Vec<users::Entry>;
    fn into_operation(self) -> Operation {
        Operation::ProcessUsers { keys: self.0 }
    }
    fn parse_reply(reply: Reply) -> crate::util::Result<Self::Output> {
        match reply {
            Reply::ProcessUsers(entries) if entries.len() <= MAX_PROCESS_USERS => Ok(entries),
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
    pub actions: RuleActions,
}
impl RpcOperation for ApplyRuleOp {
    /// The cores the process is kept to, where the rule sets them.
    type Output = Result<Option<CoreLimits>, ActionError>;
    fn into_operation(self) -> Operation {
        Operation::ApplyRule {
            pid: self.pid,
            create_time: self.create_time,
            priority: self.actions.priority,
            efficiency: self.actions.efficiency,
            io_priority: self.actions.io_priority,
            memory_priority: self.actions.memory_priority,
            cores: self.actions.cores,
        }
    }
    fn parse_reply(reply: Reply) -> crate::util::Result<Self::Output> {
        match reply {
            Reply::Done => Ok(Ok(None)),
            Reply::Cores(limits) => Ok(Ok(Some(limits))),
            Reply::Error(e) => Ok(Err(e)),
            _ => Err(crate::util::INCOMPATIBLE),
        }
    }
}

impl Operation {
    pub fn validate(&self) -> Result<(), ActionError> {
        match self {
            Self::ProcessUsers { keys } => {
                if keys.is_empty()
                    || keys.len() > MAX_PROCESS_USERS
                    || keys[0].0 == 0
                    || !keys.windows(2).all(|w| w[0] < w[1])
                {
                    return Err(ActionError::Refused);
                }
            }
            Self::DiskDetails { index } => {
                if *index > 4095 {
                    return Err(ActionError::Refused);
                }
            }
            Self::FindHandles { paths } => argus_core::handles::validate_paths(paths)?,
            Self::Terminate { pid, create_time }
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
            // As the operations of its parts below.
            Self::ApplyRule {
                pid,
                create_time,
                io_priority,
                cores,
                ..
            } => {
                if *pid <= 4
                    || *pid == std::process::id()
                    || !matches!(create_time.birth(), BirthTime::Verified(_))
                    || io_priority.is_some_and(|priority| !priority.settable())
                    || cores.as_ref().is_some_and(|change| !change.acceptable())
                {
                    return Err(ActionError::Refused);
                }
            }
            // Whether the processors exist is for the action to check.
            Self::Cores {
                pid,
                create_time,
                change,
            } => {
                if *pid <= 4
                    || *pid == std::process::id()
                    || !matches!(create_time.birth(), BirthTime::Verified(_))
                    || !change.acceptable()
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
            Self::Ping
            | Self::NetworkSnapshot
            | Self::SensorSnapshot {}
            | Self::MemorySnapshot {}
            | Self::SmuTableSample {}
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
    fn a_table_sample_takes_no_argument_and_its_reply_fits_the_frame() {
        use argus_core::hardware::{CpuCoreSensors, CpuSensors, SmuTableFrame, SmuTableSample};
        assert!(serde_json::from_str::<Operation>(r#"{"op":"smuTableSample"}"#).is_ok());
        for input in [
            r#"{"op":"smuTableSample","address":4096}"#,
            r#"{"op":"smuTableSample","version":4980743}"#,
            r#"{"op":"smuTableSample","bytes":65536}"#,
        ] {
            assert!(serde_json::from_str::<Operation>(input).is_err());
        }
        let frame = SmuTableFrame {
            words: vec![u32::MAX; 1024],
            readings: CpuSensors {
                cores: vec![CpuCoreSensors::default(); 64],
                ..Default::default()
            },
            ..Default::default()
        };
        let reply = Reply::SmuTable(Box::new(SmuTableSample {
            frames: vec![frame; 3],
            ..Default::default()
        }));
        assert!(serde_json::to_vec(&reply).unwrap().len() < MAX_REPLY / 4);
    }

    #[test]
    fn report_metadata_is_optional_and_slots_only_travel_with_the_sample() {
        use argus_core::hardware::{
            CpuCoreSensors, CpuSensors, SmuRead, SmuTableFrame, SmuTableSample,
        };
        let legacy:SmuTableSample = serde_json::from_str(r#"{"version":4980743,"state":"sampled","frames":[{"words":[1],"readings":{"cores":[{"core":2}]}}]}"#).unwrap();
        assert!(legacy.attempts.is_empty());
        assert!(legacy.frames[0].smu_slots.is_empty());
        assert!(legacy.sensor_failure.is_none());
        let snapshot = CpuSensors {
            cores: vec![CpuCoreSensors {
                core: 2,
                smu_slot: Some(5),
                ..Default::default()
            }],
            ..Default::default()
        };
        let sample = SmuTableSample {
            attempts: vec![SmuRead::Read, SmuRead::BusBusy, SmuRead::Empty],
            frames: vec![SmuTableFrame {
                words: vec![1],
                readings: snapshot,
                smu_slots: vec![5],
                ..Default::default()
            }],
            ..legacy
        };
        let bytes = serde_json::to_vec(&Reply::SmuTable(Box::new(sample))).unwrap();
        let Reply::SmuTable(decoded) = serde_json::from_slice(&bytes).unwrap() else {
            panic!("unexpected reply")
        };
        assert_eq!(decoded.frames[0].readings.cores[0].core, 2);
        assert_eq!(decoded.frames[0].readings.cores[0].smu_slot, None);
        assert_eq!(decoded.frames[0].smu_slots, [5]);
        assert_eq!(
            decoded.attempts,
            [SmuRead::Read, SmuRead::BusBusy, SmuRead::Empty]
        );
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
    fn a_rule_is_held_to_what_its_parts_are_and_an_earlier_one_reads() {
        use argus_core::actions::Processors;
        let rule = |io_priority, cores| Operation::ApplyRule {
            pid: 1234,
            create_time: ProcessBirthMs::from_raw(1),
            priority: None,
            efficiency: None,
            io_priority,
            memory_priority: None,
            cores,
        };
        let affinity = |masks: Vec<u64>| {
            Some(CoreChange {
                sets: None,
                affinity: Some(Processors::from(masks)),
            })
        };
        assert!(
            rule(Some(IoPriority::Low), affinity(vec![0, 1]))
                .validate()
                .is_ok()
        );
        for refused in [
            rule(Some(IoPriority::High), None),
            rule(None, affinity(vec![1, 1])),
            rule(None, Some(CoreChange::default())),
        ] {
            assert!(matches!(refused.validate(), Err(ActionError::Refused)));
        }
        // A rule without the parts added later is sent as it was before them.
        let sent = serde_json::to_string(&rule(None, None)).unwrap();
        assert!(!sent.contains("io_priority") && !sent.contains("cores"));
        assert!(serde_json::from_str::<Operation>(&sent).is_ok());
    }

    #[test]
    fn cores_refuse_empty_changes_and_protected_targets() {
        use argus_core::actions::Processors;
        let cores = |pid, create_time, change: CoreChange| Operation::Cores {
            pid,
            create_time: ProcessBirthMs::from_raw(create_time),
            change,
        };
        let sets = |processors| CoreChange {
            sets: Some(processors),
            affinity: None,
        };
        let affinity = |processors| CoreChange {
            sets: None,
            affinity: Some(processors),
        };
        let some = Processors::of_group(0, 0b1100);
        for (pid, create_time) in [(0, 1), (4, 1), (std::process::id(), 1), (1234, 0)] {
            assert!(matches!(
                cores(pid, create_time, sets(some.clone())).validate(),
                Err(ActionError::Refused)
            ));
        }
        for change in [
            CoreChange::default(),
            // An affinity across processor groups, which no process has.
            affinity(Processors::from(vec![1, 1])),
        ] {
            assert!(matches!(
                cores(1234, 1, change).validate(),
                Err(ActionError::Refused)
            ));
        }
        for change in [
            sets(some.clone()),
            sets(Processors::from(vec![1, 1])),
            sets(Processors::default()),
            affinity(some),
            affinity(Processors::default()),
        ] {
            let sent = serde_json::to_string(&cores(1234, 1, change.clone())).unwrap();
            let Operation::Cores { change: read, .. } = serde_json::from_str(&sent).unwrap() else {
                panic!("wrong operation");
            };
            // Lifting a limit must not arrive as leaving it alone.
            assert_eq!(read, change);
            assert!(cores(1234, 1, read).validate().is_ok());
        }
        for invalid in [
            r#"{"op":"cores","pid":1234,"create_time":1}"#,
            r#"{"op":"cores","pid":1234,"create_time":1,"change":{"sets":"all"}}"#,
            r#"{"op":"cores","pid":1234,"create_time":1,"change":{"sets":[-1]}}"#,
            r#"{"op":"cores","pid":1234,"create_time":1,"change":{"sets":[1],"mask":3}}"#,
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
            smu_slot: Some(255),
            group: 3,
            processor: 63,
            celsius: Some(125.0),
            distance_to_limit: Some(127.0),
            clock_mhz: Some(12000.0),
            clock_from_windows: false,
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
            package_celsius: Some(55.0),
            package_source: Some(CpuSensorSource::Acpi),
            cores: vec![value; 256],
            core_temperatures: vec![
                CoreTemperature {
                    group: 3,
                    processor: 63,
                    celsius: 125.0
                };
                256
            ],
            metrics: {
                let mut metrics = vec![CpuMetric {
                    kind: CpuMetricKind::CriticalTripCelsius,
                    value: 115.0,
                    source: CpuSensorSource::Acpi,
                }];
                metrics.extend(vec![
                    CpuMetric {
                        kind: CpuMetricKind::SecondCoreVrmCelsius,
                        value: 1234.5678,
                        source: CpuSensorSource::Svi3,
                    };
                    64
                ]);
                metrics
            },
            ..Default::default()
        }));
        let bytes = serde_json::to_vec(&reply).unwrap();
        assert!(bytes.len() < 256 * 1024);
        assert!(bytes.len() < MAX_REPLY);
        let decoded = serde_json::from_slice::<Reply>(&bytes).unwrap();
        assert!(matches!(
            decoded,
            Reply::Sensors(frame)
                if frame.package_source == Some(CpuSensorSource::Acpi)
                    && frame.package_celsius == Some(55.0)
                    && frame.value(CpuMetricKind::CriticalTripCelsius) == Some(115.0)
        ));
        // AMD package temperature now carries its explicit SMN source.
        let smn = Reply::Sensors(Box::new(CpuSensors {
            package_celsius: Some(61.0),
            package_source: Some(CpuSensorSource::Smn),
            ..Default::default()
        }));
        let decoded = serde_json::from_slice::<Reply>(&serde_json::to_vec(&smn).unwrap()).unwrap();
        assert!(matches!(
            decoded,
            Reply::Sensors(frame)
                if frame.package_source == Some(CpuSensorSource::Smn)
                    && frame.package_celsius == Some(61.0)
        ));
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
            loopback: vec![(u64::MAX, u64::MAX); crate::network::MAX_COUNTERS],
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

#[cfg(test)]
mod fuzz {
    use super::*;
    use serde_json::{Value, json};

    /// Both ends of the pipe: a client of any user writes the requests, and
    /// the replies are kept to the reader's limits all the same.
    #[test]
    fn fuzz_service_messages() {
        let rule = json!({"op": "applyRule", "pid": 100, "create_time": 1_790_000_000_000u64,
            "priority": "high", "efficiency": true, "io_priority": "low", "memory_priority": "low",
            "cores": {"sets": [[0, 15]]}});
        let operations = [
            json!("ping"),
            json!({"op": "ping"}),
            json!({"op": "sensorSnapshot"}),
            json!({"op": "processUsers", "keys": [[4,0],[100,1]]}),
            json!({"op": "diskDetails", "index": 1}),
            json!({"op": "findHandles", "paths": [r"C:\Data\a.txt", r"\\?\C:\Data"]}),
            rule,
            json!({"op": "terminate", "pid": 100, "create_time": 1_790_000_000_000u64}),
            json!({"op": "suspend", "pid": 100, "create_time": 1_790_000_000_000u64, "suspend": true}),
            json!({"op": "controlService", "name": "Spooler", "action": "restart"}),
            json!({"op": "serviceStartType", "name": "Spooler", "start_type": "manual"}),
            json!({"op": "closeConnection", "local_address": "192.0.2.1", "local_port": 1,
                "remote_address": "198.51.100.2", "remote_port": 443}),
        ];
        let mut seeds: Vec<Value> = operations
            .iter()
            .map(|operation| json!({"protocol": crate::PROTOCOL, "operation": operation}))
            .collect();
        for reply in [
            Reply::Done,
            Reply::Network(None),
            Reply::Disk(None),
            Reply::ProcessUsers(Vec::new()),
            Reply::DiskDetails(Default::default()),
            Reply::Sensors(Default::default()),
            Reply::Memory(Some(Default::default())),
            Reply::Handles(Default::default()),
            Reply::ProtocolMismatch { protocol: 3 },
            Reply::Pong {
                version: "0.9.2".into(),
                protocol: crate::PROTOCOL,
                diagnostics: None,
                sensor_driver_version: Some(2),
            },
        ] {
            seeds.push(serde_json::to_value(reply).unwrap());
        }
        argus_fuzz::Fuzz::new("service-messages", seeds.iter().map(Value::to_string))
            .json()
            .words(&[
                "op",
                "kind",
                "value",
                "pid",
                "create_time",
                "4294967295",
                "-1",
                "\\u0000",
                "0.0.0.0",
                r"\\\\?\\",
            ])
            .longest(MAX_FRAME)
            .run(|input| {
                if let Ok(request) = serde_json::from_slice::<Request>(input) {
                    let _ = std::hint::black_box(request.operation.validate());
                    let again = serde_json::to_vec(&request).unwrap();
                    assert!(serde_json::from_slice::<Request>(&again).is_ok());
                }
                let read = || serde_json::from_slice::<Reply>(input);
                if let Ok(reply) = read() {
                    if let Reply::DiskDetails(details) = &reply {
                        let mut details = details.clone();
                        details.refresh_legacy_health();
                        std::hint::black_box((
                            details.unsupported(),
                            details.unasked_driver().is_some(),
                            details.needs_smart_supplement(),
                        ));
                    }
                    let _ = PingOp::parse_reply(reply);
                    let _ = NetworkSnapshotOp::parse_reply(read().unwrap());
                    let _ = SensorSnapshotOp::parse_reply(read().unwrap());
                    let _ = MemorySnapshotOp::parse_reply(read().unwrap());
                    let _ = ApplyRuleOp::parse_reply(read().unwrap());
                }
            });
    }
}
