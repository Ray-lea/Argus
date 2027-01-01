//! The host's [`PrivilegeRouter`]: what needs more rights than Argus runs with
//! goes to the privileged service.

use argus_app::ports::{PrivilegeRouter, PrivilegedOperation, PrivilegedReply, PrivilegedRoute};
use argus_core::actions::ActionError;
use argus_core::handles::HandleReport;
use argus_service::{Operation, Reply, Routed};

pub(crate) struct ServicePrivilegeRouter;

fn to_service_operation(op: &PrivilegedOperation) -> Operation {
    match op {
        PrivilegedOperation::Terminate { pid, create_time } => Operation::Terminate {
            pid: *pid,
            create_time: *create_time,
        },
        PrivilegedOperation::Priority {
            pid,
            create_time,
            priority,
        } => Operation::Priority {
            pid: *pid,
            create_time: *create_time,
            priority: *priority,
        },
        PrivilegedOperation::Efficiency {
            pid,
            create_time,
            on,
        } => Operation::Efficiency {
            pid: *pid,
            create_time: *create_time,
            on: *on,
        },
        PrivilegedOperation::IoPriority {
            pid,
            create_time,
            priority,
        } => Operation::IoPriority {
            pid: *pid,
            create_time: *create_time,
            priority: *priority,
        },
        PrivilegedOperation::MemoryPriority {
            pid,
            create_time,
            priority,
        } => Operation::MemoryPriority {
            pid: *pid,
            create_time: *create_time,
            priority: *priority,
        },
        PrivilegedOperation::Cores {
            pid,
            create_time,
            change,
        } => Operation::Cores {
            pid: *pid,
            create_time: *create_time,
            change: change.clone(),
        },
        PrivilegedOperation::Suspend {
            pid,
            create_time,
            suspend,
        } => Operation::Suspend {
            pid: *pid,
            create_time: *create_time,
            suspend: *suspend,
        },
        PrivilegedOperation::ControlService { name, action } => Operation::ControlService {
            name: name.clone(),
            action: *action,
        },
        PrivilegedOperation::ServiceStartType { name, start_type } => Operation::ServiceStartType {
            name: name.clone(),
            start_type: *start_type,
        },
        PrivilegedOperation::DeleteService { name } => {
            Operation::DeleteService { name: name.clone() }
        }
        PrivilegedOperation::ServiceStartTypeRegistry { name, start_type } => {
            Operation::ServiceStartTypeRegistry {
                name: name.clone(),
                start_type: *start_type,
            }
        }
        PrivilegedOperation::CloseConnection {
            local_address,
            local_port,
            remote_address,
            remote_port,
        } => Operation::CloseConnection {
            local_address: local_address.clone(),
            local_port: *local_port,
            remote_address: remote_address.clone(),
            remote_port: *remote_port,
        },
    }
}

impl PrivilegeRouter for ServicePrivilegeRouter {
    fn is_own_service(&self, name: &str) -> bool {
        argus_service::is_own_service(name)
    }

    fn validate_operation(&self, op: &PrivilegedOperation) -> Result<(), ActionError> {
        to_service_operation(op).validate()
    }

    fn route(&self, op: &PrivilegedOperation) -> Result<PrivilegedRoute, String> {
        let routed = argus_service::route(to_service_operation(op))
            .map_err(|issue| crate::errors::format_service_issue(&issue))?;
        Ok(match routed {
            Routed::Absent => PrivilegedRoute::Absent,
            Routed::Outdated => PrivilegedRoute::Outdated,
            Routed::Replied(reply) => PrivilegedRoute::Replied(Box::new(match *reply {
                Reply::Done => PrivilegedReply::Done,
                Reply::Priority(p) => PrivilegedReply::Priority(p),
                Reply::Cores(limits) => PrivilegedReply::Cores(limits),
                Reply::Error(e) => PrivilegedReply::Error(e),
                _ => PrivilegedReply::Error(ActionError::UnexpectedReply),
            })),
        })
    }

    fn ensure_kernel_sensors_ready(
        &self,
        replace: bool,
    ) -> Result<(), argus_app::ports::KernelSensorError> {
        argus_service::driver::ensure_ready(replace).map_err(|error| {
            argus_app::ports::KernelSensorError {
                message: crate::errors::format_driver_error(&error),
                reboot_required: matches!(error, argus_service::driver::DriverError::Reboot { .. }),
                replaceable: error.replaceable(),
                help: crate::errors::driver_error_help(&error).map(crate::help::Help::name),
            }
        })
    }

    fn kernel_sensors_diagnostic_status(&self) -> String {
        argus_service::driver::diagnostic_status()
    }

    fn find_handle_lockers(&self, paths: Vec<String>) -> HandleReport {
        argus_service::find_handle_lockers(paths)
    }
}
