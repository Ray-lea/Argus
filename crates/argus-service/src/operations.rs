//! What the service does with a request: the state it keeps between requests
//! and how each operation is carried out. The wire types are in `protocol`,
//! which names none of the modules that do the work.

use argus_core::actions::{self, ActionError};
use argus_core::connections;
use argus_core::rules::{self, RuleActions};
use argus_core::services::ServiceCatalog;

use crate::protocol::{Operation, Reply};

pub(crate) struct Context {
    services: ServiceCatalog,
    network: crate::network::NetworkMonitor,
    sensors: crate::sensors::SensorMonitor,
    disk: crate::disk::DiskMonitor,
}

impl Context {
    pub fn new() -> Self {
        Self {
            services: ServiceCatalog::default(),
            network: crate::network::NetworkMonitor::spawn(),
            sensors: crate::sensors::SensorMonitor::spawn(),
            disk: crate::disk::DiskMonitor::new(),
        }
    }

    pub fn shutdown(&self) {
        self.network.shutdown();
        self.sensors.shutdown();
        self.disk.shutdown();
    }

    #[cfg(test)]
    pub fn testing() -> Self {
        Self {
            services: ServiceCatalog::default(),
            network: crate::network::NetworkMonitor::disabled(),
            sensors: crate::sensors::SensorMonitor::disabled(),
            disk: crate::disk::DiskMonitor::disabled(),
        }
    }

    #[cfg(test)]
    pub(crate) fn with_readers(
        network: crate::network::NetworkMonitor,
        sensors: crate::sensors::SensorMonitor,
        disk: crate::disk::DiskMonitor,
    ) -> Self {
        Self {
            services: ServiceCatalog::default(),
            network,
            sensors,
            disk,
        }
    }
}

pub fn execute(operation: Operation, context: &Context, client_pid: u32) -> Reply {
    if let Err(e) = operation.validate() {
        return Reply::Error(e);
    }
    let result = match operation {
        Operation::DiskDetails { index } => {
            // Bound hardware work across clients; a blocked storage driver must
            // not consume every connection or start concurrent reads of a disk.
            static READING: std::sync::Mutex<()> = std::sync::Mutex::new(());
            let Ok(_reading) = READING.try_lock() else {
                return Reply::Error(ActionError::Refused);
            };
            return Reply::DiskDetails(Box::new(
                argus_core::hardware::disk_details::query_privileged(index),
            ));
        }
        // The client asks for elevation on anything but success, whatever the
        // cause: it goes to the service's own log.
        Operation::RestoreTaskManager => crate::taskmgr::restore().map_err(|error| {
            argus_core::diagnostics::warn("task manager restore by service", error.diagnostic());
            ActionError::Failed
        }),
        Operation::FindHandles { paths } => {
            return Reply::Handles(crate::handles::scan_local(paths));
        }
        Operation::NetworkSnapshot => return Reply::Network(context.network.snapshot()),
        Operation::ProcessUsers { keys } => return crate::process_users::read(&keys),
        Operation::MemorySnapshot {} => return Reply::Memory(context.sensors.memory()),
        Operation::SmuTableSample {} => {
            return Reply::SmuTable(Box::new(crate::sensors::sample_smu_table(
                |at, tolerance| context.sensors.table_reference(at, tolerance),
            )));
        }
        Operation::SensorSnapshot {} => {
            let mut frame = context.sensors.snapshot();
            frame.memory_snapshot_available = crate::driver::SUPPORTED;
            frame.skipped_probes = crate::sensors::guard::skipped();
            return Reply::Sensors(Box::new(frame));
        }
        Operation::DiskSnapshot {} => {
            return match context.disk.snapshot() {
                Some(Ok(frame)) => Reply::Disk(Some(frame)),
                Some(Err(failure)) => Reply::DiskFailed(failure),
                None => Reply::Disk(None),
            };
        }
        Operation::ApplyRule {
            pid,
            create_time,
            priority,
            efficiency,
            io_priority,
            memory_priority,
            cores,
        } => {
            let rule = RuleActions {
                priority,
                efficiency,
                io_priority,
                memory_priority,
                cores,
            };
            return match rules::apply_rule(&rule, pid, create_time) {
                Ok(Some(limits)) => Reply::Cores(limits),
                Ok(None) => Reply::Done,
                Err(e) => Reply::Error(e),
            };
        }
        Operation::Ping => {
            return Reply::Pong {
                version: crate::VERSION.into(),
                protocol: crate::PROTOCOL,
                diagnostics: crate::diagnostics::snapshot(),
                sensor_driver_version: crate::driver::cached_running_device_version(),
            };
        }
        // A client cannot ask the broker to bypass the host's self-protection.
        Operation::Terminate { pid, .. } if pid == client_pid => Err(ActionError::Refused),
        Operation::Terminate { pid, create_time } => actions::terminate(pid, create_time, false),
        Operation::Priority {
            pid,
            create_time,
            priority,
        } => {
            return match actions::set_priority(pid, create_time, priority) {
                Ok(p) => Reply::Priority(p),
                Err(e) => Reply::Error(e),
            };
        }
        Operation::Efficiency {
            pid,
            create_time,
            on,
        } => actions::set_efficiency_mode(pid, create_time, on),
        Operation::IoPriority {
            pid,
            create_time,
            priority,
        } => actions::set_io_priority(pid, create_time, priority).map(|_| ()),
        Operation::MemoryPriority {
            pid,
            create_time,
            priority,
        } => actions::set_memory_priority(pid, create_time, priority).map(|_| ()),
        Operation::Cores {
            pid,
            create_time,
            change,
        } => {
            return match actions::set_cores(pid, create_time, &change) {
                Ok(limits) => Reply::Cores(limits),
                Err(e) => Reply::Error(e),
            };
        }
        // Suspending the host would freeze the window that asked.
        Operation::Suspend { pid, .. } if pid == client_pid => Err(ActionError::Refused),
        Operation::Suspend {
            pid,
            create_time,
            suspend,
        } => actions::set_suspended(pid, create_time, suspend),
        Operation::ControlService { name, action } => context.services.control(&name, action),
        Operation::ServiceStartType { name, start_type } => {
            context.services.set_start_type(&name, start_type)
        }
        Operation::DeleteService { name } => context.services.delete(&name),
        Operation::ServiceStartTypeRegistry { name, start_type } => context
            .services
            .set_start_type_in_registry(&name, start_type),
        Operation::CloseConnection {
            local_address,
            local_port,
            remote_address,
            remote_port,
        } => connections::close_tcp(&local_address, local_port, &remote_address, remote_port),
    };
    result.map_or_else(Reply::Error, |_| Reply::Done)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::*;
    use argus_core::ProcessBirthMs;

    #[test]
    fn suspend_refuses_system_service_unresolved_and_client_targets() {
        let suspend = |pid, create_time| Operation::Suspend {
            pid,
            create_time: ProcessBirthMs::from_raw(create_time),
            suspend: true,
        };
        for (pid, create_time) in [(0, 1), (4, 1), (std::process::id(), 1), (1234, 0)] {
            assert!(matches!(
                suspend(pid, create_time).validate(),
                Err(ActionError::Refused)
            ));
        }
        assert!(suspend(1234, 1).validate().is_ok());
        assert!(matches!(
            execute(suspend(1234, 1), &Context::testing(), 1234),
            Reply::Error(ActionError::Refused)
        ));
        let valid = r#"{"op":"suspend","pid":1234,"create_time":1,"suspend":true"#;
        assert!(serde_json::from_str::<Operation>(&format!("{valid}}}")).is_ok());
        assert!(serde_json::from_str::<Operation>(&format!(r#"{valid},"tree":true}}"#)).is_err());
    }

    #[test]
    fn sensor_snapshot_advertises_memory_only_where_its_reader_exists() {
        let reply = execute(Operation::SensorSnapshot {}, &Context::testing(), 123);
        let Reply::Sensors(frame) = reply else {
            panic!("expected sensors reply");
        };
        assert_eq!(
            frame.memory_snapshot_available,
            cfg!(target_arch = "x86_64")
        );
        assert_eq!(frame.memory_snapshot_available, crate::driver::SUPPORTED);
    }

    #[test]
    fn disk_snapshot_is_fixed_and_fits_the_reply_budget() {
        assert!(serde_json::from_str::<Operation>(r#"{"op":"diskSnapshot","pid":42}"#).is_err());
        let reply = Reply::Disk(Some(argus_core::disk_process::DiskSnapshot {
            sampled_at_ms: u64::MAX,
            counters: vec![
                (
                    u32::MAX,
                    ProcessBirthMs::from_raw(i64::MAX),
                    u64::MAX,
                    u64::MAX
                );
                argus_core::disk_process::MAX_PROCESSES
            ],
            operations: vec![(u64::MAX, u64::MAX); argus_core::disk_process::MAX_PROCESSES],
        }));
        let bytes = serde_json::to_vec(&reply).unwrap();
        assert!(bytes.len() < MAX_REPLY);
        assert!(serde_json::from_slice::<Reply>(&bytes).is_ok());
        assert!(matches!(
            execute(Operation::DiskSnapshot {}, &Context::testing(), 123),
            Reply::Disk(None)
        ));
        // A failure crosses as its category and code, nothing else.
        use argus_core::disk_process::DiskFailure;
        for failure in [
            DiskFailure::Query(0xC000_0022_u32 as i32),
            DiskFailure::Length,
            DiskFailure::Misaligned,
            DiskFailure::Truncated,
            DiskFailure::ProcessId,
            DiskFailure::TooMany,
        ] {
            let bytes = serde_json::to_vec(&Reply::DiskFailed(failure)).unwrap();
            assert!(matches!(
                serde_json::from_slice::<Reply>(&bytes).unwrap(),
                Reply::DiskFailed(back) if back == failure
            ));
        }
        assert_eq!(
            serde_json::to_string(&Reply::DiskFailed(DiskFailure::Query(-1073741790))).unwrap(),
            r#"{"kind":"diskFailed","value":{"query":-1073741790}}"#
        );
        assert!(serde_json::from_str::<Reply>(r#"{"kind":"diskFailed","value":"path"}"#).is_err());
    }
}
