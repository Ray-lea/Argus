//! Process column catalog and validated preferences. The header menu and
//! the selection dialog are in the interface (`frontend/columns/dialog.rs`).

use crate::{prefs, signatures};
use argus_core::i18n::text as label;
use argus_core::{ProcessRow, Snapshot};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::borrow::Cow;
use std::collections::{BTreeMap, HashSet};

mod resources;
pub use resources::{ResourceScale, ResourceValues};

pub const PREFERENCE: &str = "processColumns";

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Name,
    Text,
    Identifier,
    Count,
    Percent,
    Memory,
    AddressSpace,
    Rate,
    /// Events per second, as whole numbers.
    EventRate,
    Network,
    Duration,
    Timestamp,
    Boolean,
    /// An estimate shown as one of `argus_core::power::LEVELS`, summed over
    /// a group's members and sorted by the level it shows.
    Power,
    /// The logical processors a process is kept to, drawn and by name
    /// (`Row::core_limits`); an app shows what all its processes share.
    Cores,
}

#[repr(u8)]
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum ProcessColumn {
    Name = 0,
    ImageName,
    /// What Task Manager calls the row: an app, a background process or a
    /// Windows process (`model::SectionKind`).
    Type,
    Pid,
    Ppid,
    Path,
    Description,
    Company,
    Version,
    Signature,
    Architecture,
    UserName,
    Elevated,
    CommandLine,
    SessionId,
    CreateTime,
    Threads,
    PeakThreads,
    Handles,
    Children,
    Runtime,
    Suspended,
    Efficiency,
    Power,
    PowerTrend,
    Cpu,
    CpuKernel,
    CpuUser,
    CpuTime,
    CpuUserTime,
    CpuKernelTime,
    BasePriority,
    Cores,
    ContextSwitchRate,
    ContextSwitches,
    Mem,
    WorkingSet,
    SharedWs,
    PeakWorkingSet,
    Commit,
    PeakCommit,
    VirtualSize,
    PeakVirtualSize,
    PagedPool,
    NonPagedPool,
    PageFaults,
    PageFaultRate,
    HardFaults,
    HardFaultRate,
    MemoryPriority,
    Disk,
    DiskRead,
    DiskWrite,
    DiskReadOps,
    DiskWriteOps,
    DiskReadTotal,
    DiskWriteTotal,
    DiskReadOpsTotal,
    DiskWriteOpsTotal,
    Io,
    IoRead,
    IoWrite,
    IoOther,
    IoReadOps,
    IoWriteOps,
    IoOtherOps,
    IoReadTotal,
    IoWriteTotal,
    IoOtherTotal,
    IoReadOpsTotal,
    IoWriteOpsTotal,
    IoOtherOpsTotal,
    IoPriority,
    Net,
    NetReceived,
    NetSent,
    NetLoopback,
    Gpu,
    GpuEngine,
    GpuDedicated,
    GpuShared,
    Npu,
    NpuEngine,
}

impl ProcessColumn {
    pub const fn key(self) -> &'static str {
        DEFINITIONS[self as usize].key
    }

    pub const fn definition(self) -> &'static Definition {
        &DEFINITIONS[self as usize]
    }

    pub const fn format(self) -> Format {
        self.definition().format
    }

    pub const fn category(self) -> &'static str {
        self.definition().category
    }

    pub const fn aggregate(self) -> bool {
        self.definition().aggregate
    }

    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            "name" => Some(Self::Name),
            "imageName" => Some(Self::ImageName),
            "type" => Some(Self::Type),
            "pid" => Some(Self::Pid),
            "ppid" => Some(Self::Ppid),
            "path" => Some(Self::Path),
            "description" => Some(Self::Description),
            "company" => Some(Self::Company),
            "version" => Some(Self::Version),
            "signature" => Some(Self::Signature),
            "architecture" => Some(Self::Architecture),
            "userName" => Some(Self::UserName),
            "elevated" => Some(Self::Elevated),
            "commandLine" => Some(Self::CommandLine),
            "sessionId" => Some(Self::SessionId),
            "createTime" => Some(Self::CreateTime),
            "threads" => Some(Self::Threads),
            "peakThreads" => Some(Self::PeakThreads),
            "handles" => Some(Self::Handles),
            "children" => Some(Self::Children),
            "runtime" => Some(Self::Runtime),
            "suspended" => Some(Self::Suspended),
            "efficiency" => Some(Self::Efficiency),
            "power" => Some(Self::Power),
            "powerTrend" => Some(Self::PowerTrend),
            "cpu" => Some(Self::Cpu),
            "cpuKernel" => Some(Self::CpuKernel),
            "cpuUser" => Some(Self::CpuUser),
            "cpuTime" => Some(Self::CpuTime),
            "cpuUserTime" => Some(Self::CpuUserTime),
            "cpuKernelTime" => Some(Self::CpuKernelTime),
            "basePriority" => Some(Self::BasePriority),
            "cores" => Some(Self::Cores),
            "contextSwitchRate" => Some(Self::ContextSwitchRate),
            "contextSwitches" => Some(Self::ContextSwitches),
            "mem" => Some(Self::Mem),
            "workingSet" => Some(Self::WorkingSet),
            "sharedWs" => Some(Self::SharedWs),
            "peakWorkingSet" => Some(Self::PeakWorkingSet),
            "commit" => Some(Self::Commit),
            "peakCommit" => Some(Self::PeakCommit),
            "virtualSize" => Some(Self::VirtualSize),
            "peakVirtualSize" => Some(Self::PeakVirtualSize),
            "pagedPool" => Some(Self::PagedPool),
            "nonPagedPool" => Some(Self::NonPagedPool),
            "pageFaults" => Some(Self::PageFaults),
            "pageFaultRate" => Some(Self::PageFaultRate),
            "hardFaults" => Some(Self::HardFaults),
            "hardFaultRate" => Some(Self::HardFaultRate),
            "memoryPriority" => Some(Self::MemoryPriority),
            "disk" => Some(Self::Disk),
            "diskRead" => Some(Self::DiskRead),
            "diskWrite" => Some(Self::DiskWrite),
            "diskReadOps" => Some(Self::DiskReadOps),
            "diskWriteOps" => Some(Self::DiskWriteOps),
            "diskReadTotal" => Some(Self::DiskReadTotal),
            "diskWriteTotal" => Some(Self::DiskWriteTotal),
            "diskReadOpsTotal" => Some(Self::DiskReadOpsTotal),
            "diskWriteOpsTotal" => Some(Self::DiskWriteOpsTotal),
            "io" => Some(Self::Io),
            "ioRead" => Some(Self::IoRead),
            "ioWrite" => Some(Self::IoWrite),
            "ioOther" => Some(Self::IoOther),
            "ioReadOps" => Some(Self::IoReadOps),
            "ioWriteOps" => Some(Self::IoWriteOps),
            "ioOtherOps" => Some(Self::IoOtherOps),
            "ioReadTotal" => Some(Self::IoReadTotal),
            "ioWriteTotal" => Some(Self::IoWriteTotal),
            "ioOtherTotal" => Some(Self::IoOtherTotal),
            "ioReadOpsTotal" => Some(Self::IoReadOpsTotal),
            "ioWriteOpsTotal" => Some(Self::IoWriteOpsTotal),
            "ioOtherOpsTotal" => Some(Self::IoOtherOpsTotal),
            "ioPriority" => Some(Self::IoPriority),
            "net" => Some(Self::Net),
            "netReceived" => Some(Self::NetReceived),
            "netSent" => Some(Self::NetSent),
            "netLoopback" => Some(Self::NetLoopback),
            "gpu" => Some(Self::Gpu),
            "gpuEngine" => Some(Self::GpuEngine),
            "gpuDedicated" => Some(Self::GpuDedicated),
            "gpuShared" => Some(Self::GpuShared),
            "npu" => Some(Self::Npu),
            "npuEngine" => Some(Self::NpuEngine),
            _ => None,
        }
    }

    pub const fn is_extra(self) -> bool {
        matches!(
            self,
            Self::PeakThreads
                | Self::Children
                | Self::Runtime
                | Self::CpuKernel
                | Self::CpuUser
                | Self::ContextSwitchRate
                | Self::ContextSwitches
                | Self::SharedWs
                | Self::PeakCommit
                | Self::PeakVirtualSize
                | Self::PagedPool
                | Self::NonPagedPool
                | Self::PageFaultRate
                | Self::HardFaults
                | Self::HardFaultRate
                | Self::DiskReadOps
                | Self::DiskWriteOps
                | Self::DiskReadTotal
                | Self::DiskWriteTotal
                | Self::DiskReadOpsTotal
                | Self::DiskWriteOpsTotal
                | Self::IoReadOps
                | Self::IoWriteOps
                | Self::IoOtherOps
                | Self::IoReadOpsTotal
                | Self::IoWriteOpsTotal
                | Self::IoOtherOpsTotal
        )
    }

    pub const fn is_byte_count(self) -> bool {
        matches!(
            self,
            Self::IoReadTotal
                | Self::IoWriteTotal
                | Self::IoOtherTotal
                | Self::DiskReadTotal
                | Self::DiskWriteTotal
                | Self::PagedPool
                | Self::NonPagedPool
        )
    }

    pub const fn is_disk(self) -> bool {
        matches!(
            self,
            Self::Disk
                | Self::DiskRead
                | Self::DiskWrite
                | Self::DiskReadOps
                | Self::DiskWriteOps
                | Self::DiskReadTotal
                | Self::DiskWriteTotal
                | Self::DiskReadOpsTotal
                | Self::DiskWriteOpsTotal
        )
    }

    pub const fn is_disk_requests(self) -> bool {
        matches!(
            self,
            Self::DiskReadOps
                | Self::DiskWriteOps
                | Self::DiskReadOpsTotal
                | Self::DiskWriteOpsTotal
        )
    }

    /// A level column's levels, lowest first. These are sampled with the
    /// process counters, unlike the other text columns.
    pub const fn rank_levels(self) -> Option<&'static [&'static str]> {
        match self {
            // In the order the list sorted by name files them.
            Self::Type => Some(&["apps", "background", "windows"]),
            Self::IoPriority => Some(&["veryLow", "low", "normal", "high", "critical"]),
            Self::MemoryPriority => Some(&["veryLow", "low", "medium", "belowNormal", "normal"]),
            _ => None,
        }
    }

    /// Where a level column's value stands, lowest first; text columns without
    /// levels sort by what they show.
    pub fn rank(self, value: &str) -> Option<usize> {
        self.rank_levels()?.iter().position(|level| *level == value)
    }

    pub fn shown<'a>(self, value: &'a str) -> Cow<'a, str> {
        match self {
            Self::Architecture => label(&format!("details.arch.{value}")).into(),
            Self::Type => label(&format!("processes.type.{value}")).into(),
            Self::Signature => signatures::column_text(value).map_or(value.into(), Cow::from),
            Self::IoPriority | Self::MemoryPriority => {
                label(&format!("processes.{}.{value}", self.key())).into()
            }
            _ => value.into(),
        }
    }

    /// Reads the numeric metric for this column directly from a [`ProcessRow`].
    pub fn process_metric(self, p: &ProcessRow) -> Option<f64> {
        if matches!(
            self,
            Self::Name
                | Self::ImageName
                | Self::Type
                | Self::Path
                | Self::Description
                | Self::Company
                | Self::Version
                | Self::Signature
                | Self::Architecture
                | Self::UserName
                | Self::CommandLine
                | Self::Cores
                | Self::MemoryPriority
                | Self::IoPriority
                | Self::GpuEngine
                | Self::NpuEngine
        ) {
            return None;
        }
        match self {
            Self::Pid => return Some(f64::from(p.pid)),
            Self::Ppid => return Some(f64::from(p.ppid)),
            Self::CreateTime => {
                return (p.create_time.0 > 0).then_some(p.create_time.0 as f64);
            }
            Self::Gpu => return Some(f64::from(p.gpu)).filter(|v| v.is_finite()),
            Self::Npu => {
                return p
                    .npu
                    .as_ref()
                    .filter(|_| !p.counters_pending)
                    .map(|n| f64::from(n.util))
                    .filter(|v| v.is_finite());
            }
            Self::GpuDedicated => return p.gpu_dedicated.map(|v| v as f64),
            Self::GpuShared => return p.gpu_shared.map(|v| v as f64),
            Self::NetSent => return (p.create_time.0 >= 0).then_some(p.net_sent as f64),
            Self::NetReceived => return (p.create_time.0 >= 0).then_some(p.net_received as f64),
            Self::Net => {
                return (p.create_time.0 >= 0).then_some((p.net_sent + p.net_received) as f64);
            }
            Self::NetLoopback => {
                return p
                    .net_loopback_sent
                    .zip(p.net_loopback_received)
                    .filter(|_| p.create_time.0 >= 0)
                    .map(|(sent, received)| (sent + received) as f64);
            }
            _ => {}
        }
        if p.counters_pending {
            return None;
        }
        match self {
            Self::Elevated => p.facts.elevated.map(|v| f64::from(u8::from(v))),
            Self::SessionId => Some(f64::from(p.session_id)),
            Self::Threads => Some(f64::from(p.threads)),
            Self::Handles => Some(f64::from(p.handles)),
            Self::Suspended => Some(f64::from(u8::from(p.suspended))),
            Self::Efficiency => Some(f64::from(u8::from(p.efficiency))),
            Self::Power => p.power.map(f64::from).filter(|v| v.is_finite()),
            Self::PowerTrend => p.power_trend.map(f64::from).filter(|v| v.is_finite()),
            Self::Cpu => Some(f64::from(p.cpu)).filter(|v| v.is_finite()),
            Self::CpuTime => Some(p.cpu_time as f64),
            Self::CpuUserTime => Some(p.counters.cpu_user_time as f64),
            Self::CpuKernelTime => Some(p.counters.cpu_kernel_time as f64),
            Self::BasePriority => Some(f64::from(p.base_priority)),
            Self::Mem => Some(p.private_ws as f64),
            Self::WorkingSet => Some(p.working_set as f64),
            Self::PeakWorkingSet => Some(p.counters.peak_working_set as f64),
            Self::Commit => Some(p.commit as f64),
            Self::VirtualSize => Some(p.counters.virtual_size as f64),
            Self::PageFaults => Some(f64::from(p.counters.page_faults)),
            Self::Disk => match (p.disk_read, p.disk_write) {
                (None, None) => None,
                (read, write) => Some(read.unwrap_or(0) as f64 + write.unwrap_or(0) as f64),
            },
            Self::DiskRead => p.disk_read.map(|v| v as f64),
            Self::DiskWrite => p.disk_write.map(|v| v as f64),
            Self::Io => Some((p.io_read + p.io_write + p.io_other) as f64),
            Self::IoRead => Some(p.io_read as f64),
            Self::IoWrite => Some(p.io_write as f64),
            Self::IoOther => Some(p.io_other as f64),
            Self::IoReadTotal => Some(p.counters.io_read_total as f64),
            Self::IoWriteTotal => Some(p.counters.io_write_total as f64),
            Self::IoOtherTotal => Some(p.counters.io_other_total as f64),
            Self::PeakThreads => p.extra.as_deref().map(|e| f64::from(e.peak_threads)),
            Self::Children => p.extra.as_deref().map(|e| f64::from(e.children)),
            Self::Runtime => p.extra.as_deref().and_then(|e| e.runtime.map(|v| v as f64)),
            Self::CpuKernel => p
                .extra
                .as_deref()
                .map(|e| f64::from(e.cpu_kernel))
                .filter(|v| v.is_finite()),
            Self::CpuUser => p
                .extra
                .as_deref()
                .map(|e| f64::from(e.cpu_user))
                .filter(|v| v.is_finite()),
            Self::ContextSwitchRate => p.extra.as_deref().map(|e| e.context_switch_rate as f64),
            Self::ContextSwitches => p.extra.as_deref().map(|e| e.context_switches as f64),
            Self::SharedWs => p.extra.as_deref().map(|e| e.shared_ws as f64),
            Self::PeakCommit => p.extra.as_deref().map(|e| e.peak_commit as f64),
            Self::PeakVirtualSize => p.extra.as_deref().map(|e| e.peak_virtual_size as f64),
            Self::PagedPool => p.extra.as_deref().map(|e| e.paged_pool as f64),
            Self::NonPagedPool => p.extra.as_deref().map(|e| e.non_paged_pool as f64),
            Self::PageFaultRate => p.extra.as_deref().map(|e| e.page_fault_rate as f64),
            Self::HardFaults => p.extra.as_deref().map(|e| f64::from(e.hard_faults)),
            Self::HardFaultRate => p.extra.as_deref().map(|e| e.hard_fault_rate as f64),
            Self::DiskReadOps => p
                .extra
                .as_deref()
                .and_then(|e| e.disk_read_ops.map(|v| v as f64)),
            Self::DiskWriteOps => p
                .extra
                .as_deref()
                .and_then(|e| e.disk_write_ops.map(|v| v as f64)),
            Self::DiskReadTotal => p
                .extra
                .as_deref()
                .and_then(|e| e.disk_read_total.map(|v| v as f64)),
            Self::DiskWriteTotal => p
                .extra
                .as_deref()
                .and_then(|e| e.disk_write_total.map(|v| v as f64)),
            Self::DiskReadOpsTotal => p
                .extra
                .as_deref()
                .and_then(|e| e.disk_read_ops_total.map(|v| v as f64)),
            Self::DiskWriteOpsTotal => p
                .extra
                .as_deref()
                .and_then(|e| e.disk_write_ops_total.map(|v| v as f64)),
            Self::IoReadOps => p.extra.as_deref().map(|e| e.io_read_ops as f64),
            Self::IoWriteOps => p.extra.as_deref().map(|e| e.io_write_ops as f64),
            Self::IoOtherOps => p.extra.as_deref().map(|e| e.io_other_ops as f64),
            Self::IoReadOpsTotal => p.extra.as_deref().map(|e| e.io_read_ops_total as f64),
            Self::IoWriteOpsTotal => p.extra.as_deref().map(|e| e.io_write_ops_total as f64),
            Self::IoOtherOpsTotal => p.extra.as_deref().map(|e| e.io_other_ops_total as f64),
            Self::Name
            | Self::ImageName
            | Self::Type
            | Self::Path
            | Self::Description
            | Self::Company
            | Self::Version
            | Self::Signature
            | Self::Architecture
            | Self::UserName
            | Self::CommandLine
            | Self::Cores
            | Self::MemoryPriority
            | Self::IoPriority
            | Self::GpuEngine
            | Self::NpuEngine
            | Self::Npu
            | Self::Pid
            | Self::Ppid
            | Self::CreateTime
            | Self::Gpu
            | Self::GpuDedicated
            | Self::GpuShared
            | Self::NetSent
            | Self::NetReceived
            | Self::NetLoopback
            | Self::Net => unreachable!(),
        }
    }

    /// Reads the raw text value for a text column directly from a [`ProcessRow`].
    pub fn process_text(self, p: &ProcessRow) -> Option<&str> {
        let s = match self {
            Self::Name | Self::ImageName => Some(p.name.as_ref()),
            Self::Path => p.path.as_deref(),
            Self::Description => p.description.as_deref(),
            Self::Company => p.company.as_deref(),
            Self::Version => p.version.as_deref(),
            Self::Signature => p.signature.as_deref().and_then(signatures::column_value),
            Self::Architecture => p.facts.architecture,
            Self::UserName => p.user_name.as_deref(),
            Self::CommandLine => p.facts.command_line.as_deref(),
            Self::GpuEngine => p.gpu_engine.as_deref(),
            Self::NpuEngine => p
                .npu
                .as_ref()
                .filter(|_| !p.counters_pending)
                .and_then(|n| n.engine.as_deref()),
            Self::IoPriority => p.io_priority.map(argus_core::actions::IoPriority::as_str),
            Self::MemoryPriority => p
                .memory_priority
                .map(argus_core::actions::MemoryPriority::as_str),
            _ => None,
        };
        s.filter(|value| !value.is_empty())
    }
}

#[derive(Clone, Copy)]
pub struct Definition {
    pub col: ProcessColumn,
    pub key: &'static str,
    pub category: &'static str,
    pub format: Format,
    pub width: f32,
    pub aggregate: bool,
}

const fn column(
    col: ProcessColumn,
    key: &'static str,
    category: &'static str,
    format: Format,
    width: f32,
    aggregate: bool,
) -> Definition {
    Definition {
        col,
        key,
        category,
        format,
        width,
        aggregate,
    }
}

pub const CATEGORIES: [&str; 7] = ["general", "cpu", "memory", "io", "network", "gpu", "npu"];

use Format::*;
pub const DEFINITIONS: &[Definition] = &[
    column(ProcessColumn::Name, "name", "general", Name, 220., false),
    column(
        ProcessColumn::ImageName,
        "imageName",
        "general",
        Text,
        180.,
        false,
    ),
    column(ProcessColumn::Type, "type", "general", Text, 120., false),
    column(ProcessColumn::Pid, "pid", "general", Identifier, 72., false),
    column(
        ProcessColumn::Ppid,
        "ppid",
        "general",
        Identifier,
        82.,
        false,
    ),
    column(ProcessColumn::Path, "path", "general", Text, 300., false),
    column(
        ProcessColumn::Description,
        "description",
        "general",
        Text,
        220.,
        false,
    ),
    column(
        ProcessColumn::Company,
        "company",
        "general",
        Text,
        200.,
        false,
    ),
    column(
        ProcessColumn::Version,
        "version",
        "general",
        Text,
        130.,
        false,
    ),
    column(
        ProcessColumn::Signature,
        "signature",
        "general",
        Text,
        180.,
        false,
    ),
    column(
        ProcessColumn::Architecture,
        "architecture",
        "general",
        Text,
        110.,
        false,
    ),
    column(
        ProcessColumn::UserName,
        "userName",
        "general",
        Text,
        160.,
        false,
    ),
    column(
        ProcessColumn::Elevated,
        "elevated",
        "general",
        Boolean,
        90.,
        false,
    ),
    column(
        ProcessColumn::CommandLine,
        "commandLine",
        "general",
        Text,
        360.,
        false,
    ),
    column(
        ProcessColumn::SessionId,
        "sessionId",
        "general",
        Identifier,
        80.,
        false,
    ),
    column(
        ProcessColumn::CreateTime,
        "createTime",
        "general",
        Timestamp,
        160.,
        false,
    ),
    column(
        ProcessColumn::Threads,
        "threads",
        "general",
        Count,
        76.,
        true,
    ),
    column(
        ProcessColumn::PeakThreads,
        "peakThreads",
        "general",
        Count,
        100.,
        false,
    ),
    column(
        ProcessColumn::Handles,
        "handles",
        "general",
        Count,
        86.,
        true,
    ),
    column(
        ProcessColumn::Children,
        "children",
        "general",
        Count,
        90.,
        false,
    ),
    column(
        ProcessColumn::Runtime,
        "runtime",
        "general",
        Duration,
        110.,
        false,
    ),
    column(
        ProcessColumn::Suspended,
        "suspended",
        "general",
        Boolean,
        90.,
        false,
    ),
    column(
        ProcessColumn::Efficiency,
        "efficiency",
        "general",
        Boolean,
        100.,
        false,
    ),
    column(ProcessColumn::Power, "power", "general", Power, 120., true),
    column(
        ProcessColumn::PowerTrend,
        "powerTrend",
        "general",
        Power,
        140.,
        true,
    ),
    column(ProcessColumn::Cpu, "cpu", "cpu", Percent, 70., true),
    column(
        ProcessColumn::CpuKernel,
        "cpuKernel",
        "cpu",
        Percent,
        90.,
        true,
    ),
    column(ProcessColumn::CpuUser, "cpuUser", "cpu", Percent, 90., true),
    column(
        ProcessColumn::CpuTime,
        "cpuTime",
        "cpu",
        Duration,
        100.,
        true,
    ),
    column(
        ProcessColumn::CpuUserTime,
        "cpuUserTime",
        "cpu",
        Duration,
        115.,
        true,
    ),
    column(
        ProcessColumn::CpuKernelTime,
        "cpuKernelTime",
        "cpu",
        Duration,
        115.,
        true,
    ),
    column(
        ProcessColumn::BasePriority,
        "basePriority",
        "cpu",
        Identifier,
        100.,
        false,
    ),
    column(ProcessColumn::Cores, "cores", "cpu", Cores, 180., false),
    column(
        ProcessColumn::ContextSwitchRate,
        "contextSwitchRate",
        "cpu",
        EventRate,
        130.,
        true,
    ),
    column(
        ProcessColumn::ContextSwitches,
        "contextSwitches",
        "cpu",
        Count,
        120.,
        true,
    ),
    column(ProcessColumn::Mem, "mem", "memory", Memory, 96., true),
    column(
        ProcessColumn::WorkingSet,
        "workingSet",
        "memory",
        Memory,
        110.,
        true,
    ),
    column(
        ProcessColumn::SharedWs,
        "sharedWs",
        "memory",
        Memory,
        120.,
        true,
    ),
    column(
        ProcessColumn::PeakWorkingSet,
        "peakWorkingSet",
        "memory",
        Memory,
        125.,
        false,
    ),
    column(
        ProcessColumn::Commit,
        "commit",
        "memory",
        Memory,
        110.,
        true,
    ),
    column(
        ProcessColumn::PeakCommit,
        "peakCommit",
        "memory",
        Memory,
        125.,
        false,
    ),
    column(
        ProcessColumn::VirtualSize,
        "virtualSize",
        "memory",
        AddressSpace,
        150.,
        false,
    ),
    column(
        ProcessColumn::PeakVirtualSize,
        "peakVirtualSize",
        "memory",
        AddressSpace,
        160.,
        false,
    ),
    column(
        ProcessColumn::PagedPool,
        "pagedPool",
        "memory",
        Memory,
        100.,
        true,
    ),
    column(
        ProcessColumn::NonPagedPool,
        "nonPagedPool",
        "memory",
        Memory,
        110.,
        true,
    ),
    column(
        ProcessColumn::PageFaults,
        "pageFaults",
        "memory",
        Count,
        110.,
        true,
    ),
    column(
        ProcessColumn::PageFaultRate,
        "pageFaultRate",
        "memory",
        EventRate,
        120.,
        true,
    ),
    column(
        ProcessColumn::HardFaults,
        "hardFaults",
        "memory",
        Count,
        110.,
        true,
    ),
    column(
        ProcessColumn::HardFaultRate,
        "hardFaultRate",
        "memory",
        EventRate,
        130.,
        true,
    ),
    column(
        ProcessColumn::MemoryPriority,
        "memoryPriority",
        "memory",
        Text,
        120.,
        false,
    ),
    column(ProcessColumn::Disk, "disk", "io", Rate, 92., true),
    column(ProcessColumn::DiskRead, "diskRead", "io", Rate, 104., true),
    column(
        ProcessColumn::DiskWrite,
        "diskWrite",
        "io",
        Rate,
        104.,
        true,
    ),
    column(
        ProcessColumn::DiskReadOps,
        "diskReadOps",
        "io",
        EventRate,
        130.,
        true,
    ),
    column(
        ProcessColumn::DiskWriteOps,
        "diskWriteOps",
        "io",
        EventRate,
        130.,
        true,
    ),
    column(
        ProcessColumn::DiskReadTotal,
        "diskReadTotal",
        "io",
        Memory,
        130.,
        true,
    ),
    column(
        ProcessColumn::DiskWriteTotal,
        "diskWriteTotal",
        "io",
        Memory,
        130.,
        true,
    ),
    column(
        ProcessColumn::DiskReadOpsTotal,
        "diskReadOpsTotal",
        "io",
        Count,
        140.,
        true,
    ),
    column(
        ProcessColumn::DiskWriteOpsTotal,
        "diskWriteOpsTotal",
        "io",
        Count,
        140.,
        true,
    ),
    column(ProcessColumn::Io, "io", "io", Rate, 92., true),
    column(ProcessColumn::IoRead, "ioRead", "io", Rate, 110., true),
    column(ProcessColumn::IoWrite, "ioWrite", "io", Rate, 110., true),
    column(ProcessColumn::IoOther, "ioOther", "io", Rate, 110., true),
    column(
        ProcessColumn::IoReadOps,
        "ioReadOps",
        "io",
        EventRate,
        140.,
        true,
    ),
    column(
        ProcessColumn::IoWriteOps,
        "ioWriteOps",
        "io",
        EventRate,
        140.,
        true,
    ),
    column(
        ProcessColumn::IoOtherOps,
        "ioOtherOps",
        "io",
        EventRate,
        140.,
        true,
    ),
    column(
        ProcessColumn::IoReadTotal,
        "ioReadTotal",
        "io",
        Memory,
        130.,
        true,
    ),
    column(
        ProcessColumn::IoWriteTotal,
        "ioWriteTotal",
        "io",
        Memory,
        130.,
        true,
    ),
    column(
        ProcessColumn::IoOtherTotal,
        "ioOtherTotal",
        "io",
        Memory,
        130.,
        true,
    ),
    column(
        ProcessColumn::IoReadOpsTotal,
        "ioReadOpsTotal",
        "io",
        Count,
        150.,
        true,
    ),
    column(
        ProcessColumn::IoWriteOpsTotal,
        "ioWriteOpsTotal",
        "io",
        Count,
        150.,
        true,
    ),
    column(
        ProcessColumn::IoOtherOpsTotal,
        "ioOtherOpsTotal",
        "io",
        Count,
        150.,
        true,
    ),
    column(
        ProcessColumn::IoPriority,
        "ioPriority",
        "io",
        Text,
        110.,
        false,
    ),
    column(ProcessColumn::Net, "net", "network", Network, 92., true),
    column(
        ProcessColumn::NetReceived,
        "netReceived",
        "network",
        Network,
        110.,
        true,
    ),
    column(
        ProcessColumn::NetSent,
        "netSent",
        "network",
        Network,
        110.,
        true,
    ),
    column(
        ProcessColumn::NetLoopback,
        "netLoopback",
        "network",
        Network,
        110.,
        true,
    ),
    column(ProcessColumn::Gpu, "gpu", "gpu", Percent, 70., true),
    column(
        ProcessColumn::GpuEngine,
        "gpuEngine",
        "gpu",
        Text,
        140.,
        false,
    ),
    column(
        ProcessColumn::GpuDedicated,
        "gpuDedicated",
        "gpu",
        Memory,
        130.,
        true,
    ),
    column(
        ProcessColumn::GpuShared,
        "gpuShared",
        "gpu",
        Memory,
        130.,
        true,
    ),
    column(ProcessColumn::Npu, "npu", "npu", Percent, 70., true),
    column(
        ProcessColumn::NpuEngine,
        "npuEngine",
        "npu",
        Text,
        150.,
        false,
    ),
];

pub const DEFAULTS: [&str; 11] = [
    "name",
    "pid",
    "cpu",
    "mem",
    "diskRead",
    "diskWrite",
    "io",
    "gpu",
    "net",
    "threads",
    "handles",
];

/// The optional sources of process columns that the snapshot measures.
/// Selected columns of an unmeasured category stay selected but hidden.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sources {
    /// Per-process network traffic, measured locally or by the service.
    pub network: bool,
    /// Local network tracing failed because Windows has no event tracing
    /// session or provider slot left (#417); the service cannot say why.
    pub network_slots_full: bool,
    /// A GPU the performance page lists; without one, the software renderer
    /// of a machine without a GPU is not reported as GPU usage.
    pub gpu: bool,
    pub npu: bool,
}

impl Sources {
    pub const ALL: Self = Self {
        network: true,
        network_slots_full: false,
        gpu: true,
        npu: true,
    };

    pub fn of(snapshot: &Snapshot) -> Self {
        use argus_core::collector::LocalNetworkState;
        Self {
            network: snapshot.process_network,
            network_slots_full: matches!(
                snapshot.local_network,
                LocalNetworkState::SystemLoggersFull
                    | LocalNetworkState::SessionsFull
                    | LocalNetworkState::ProviderLimit
            ),
            gpu: !snapshot.hardware.gpus.is_empty(),
            npu: !snapshot.hardware.npus.is_empty(),
        }
    }

    /// The catalog key that says why a category's selected columns are
    /// hidden.
    pub fn unavailable_label(self, category: &str) -> String {
        if category == "network" && self.network_slots_full {
            "processes.columns.networkSlotsFull".to_owned()
        } else {
            format!("processes.columns.{category}Unavailable")
        }
    }

    pub fn measures(self, category: &str) -> bool {
        match category {
            "network" => self.network,
            "gpu" => self.gpu,
            "npu" => self.npu,
            _ => true,
        }
    }
}

pub fn definition(key: &str) -> Option<&'static Definition> {
    ProcessColumn::from_key(key).map(ProcessColumn::definition)
}

/// Memory columns shown in bytes to the kilobyte rather than in megabytes:
/// transfer totals, and kernel pools, which are often a few kilobytes.
pub fn byte_count(key: &str) -> bool {
    ProcessColumn::from_key(key).is_some_and(ProcessColumn::is_byte_count)
}

/// The disk columns, which explain a missing reading by the disk source.
pub fn disk(key: &str) -> bool {
    ProcessColumn::from_key(key).is_some_and(ProcessColumn::is_disk)
}

/// The disk columns counting requests, which an older privileged service
/// does not report.
pub fn disk_requests(key: &str) -> bool {
    ProcessColumn::from_key(key).is_some_and(ProcessColumn::is_disk_requests)
}

/// A text column's value as the table shows it, which is also what it sorts by.
pub fn shown<'a>(key: &str, value: &'a str) -> Cow<'a, str> {
    match ProcessColumn::from_key(key) {
        Some(col) => col.shown(value),
        None => value.into(),
    }
}

/// The level a power estimate shows: its index in `argus_core::power::LEVELS`.
pub fn power_level(estimate: f64) -> usize {
    argus_core::power::level(estimate)
}

/// What a power estimate shows.
pub fn power_label(estimate: f64) -> String {
    label(&format!(
        "processes.power.{}",
        argus_core::power::LEVELS[power_level(estimate)]
    ))
}

/// The columns of `category` ("all" for every one), or those matching every
/// word of `query` by key, name or description.
pub fn matching(category: &str, query: &str) -> Vec<&'static Definition> {
    let terms = query
        .split_whitespace()
        .map(crate::search_fold::fold)
        .collect::<Vec<_>>();
    DEFINITIONS
        .iter()
        .filter(|column| {
            if terms.is_empty() {
                return category == "all" || column.category == category;
            }
            let text = crate::search_fold::fold(&format!(
                "{} {} {} {}",
                column.key,
                label(&format!("processes.column.{}.label", column.key)),
                label(&format!("processes.column.{}.title", column.key)),
                if column.key == "virtualSize" {
                    label("processes.columns.virtualAliases")
                } else {
                    String::new()
                }
            ));
            let compact = text
                .chars()
                .filter(|c| !c.is_whitespace())
                .collect::<String>();
            terms
                .iter()
                .all(|term| text.contains(term) || compact.contains(term))
        })
        .collect()
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Preferences {
    pub selected: Vec<String>,
    /// All known columns retain a position, including temporarily hidden columns.
    pub order: Vec<String>,
    pub auto_width: bool,
    /// The widths the columns keep while automatic widths are off.
    pub widths: BTreeMap<String, f32>,
    /// Columns dragged to a width while automatic widths are on: they keep
    /// it until restored, the others still follow their contents.
    pub overrides: BTreeMap<String, f32>,
    /// The name column stretches over the room the others leave, so the
    /// columns span the table with nothing empty on the right.
    pub full_width: bool,
    pub resources: ResourceValues,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            selected: DEFAULTS.iter().map(|s| (*s).into()).collect(),
            order: Vec::new(),
            auto_width: true,
            widths: BTreeMap::new(),
            overrides: BTreeMap::new(),
            full_width: false,
            resources: ResourceValues::default(),
        }
    }
}

impl Preferences {
    pub fn load(prefs: &prefs::Prefs) -> Self {
        Self::parse(prefs.values().get(PREFERENCE).unwrap_or(&Value::Null))
    }

    pub fn parse(value: &Value) -> Self {
        let mut preferences = Self::deserialize(value).unwrap_or_default();
        let mut seen = HashSet::new();
        preferences
            .selected
            .retain(|key| definition(key).is_some() && key != "name" && seen.insert(key.clone()));
        preferences.selected.insert(0, "name".into());
        preferences.normalize_order();
        let valid = |key: &String, width: &mut f32| {
            definition(key).is_some() && width.is_finite() && (48. ..=1200.).contains(width)
        };
        preferences.widths.retain(valid);
        preferences.overrides.retain(valid);
        preferences
    }

    /// The width set by hand that column `key` is drawn at, if any: the
    /// saved width while automatic widths are off, else its override.
    pub fn set_width(&self, key: &str) -> Option<f32> {
        if self.auto_width {
            self.overrides.get(key).copied()
        } else {
            self.widths.get(key).copied()
        }
    }

    /// Whether a selected column shows one of the counters the rows carry
    /// only on request.
    pub fn needs_extra_counters(&self) -> bool {
        self.selected
            .iter()
            .filter_map(|key| ProcessColumn::from_key(key))
            .any(ProcessColumn::is_extra)
    }

    pub fn shows(&self, column: ProcessColumn) -> bool {
        self.selected.iter().any(|key| key == column.key())
    }

    pub fn visible(&self, sources: Sources) -> Vec<&'static Definition> {
        self.ordered_selected()
            .into_iter()
            .filter_map(|key| definition(key))
            .filter(|column| sources.measures(column.category))
            .collect()
    }

    pub fn set_selected(&mut self, key: &str, enabled: bool) {
        if key == "name" || definition(key).is_none() {
            return;
        }
        self.normalize_order();
        if enabled {
            if !self.selected.iter().any(|saved| saved == key) {
                self.selected.push(key.into());
            }
        } else {
            self.selected.retain(|saved| saved != key);
        }
        self.sync_selected_order();
    }

    fn normalize_order(&mut self) {
        let mut seen = HashSet::new();
        self.order
            .retain(|key| key != "name" && definition(key).is_some() && seen.insert(key.clone()));
        self.order.insert(0, "name".into());
        seen.insert("name".into());
        for key in &self.selected {
            if seen.insert(key.clone()) {
                self.order.push(key.clone());
            }
        }
        for column in DEFINITIONS {
            if seen.insert(column.key.into()) {
                self.order.push(column.key.into());
            }
        }
        self.sync_selected_order();
    }

    fn sync_selected_order(&mut self) {
        let selected: HashSet<_> = self.selected.iter().cloned().collect();
        self.selected = self
            .order
            .iter()
            .filter(|key| selected.contains(*key))
            .cloned()
            .collect();
    }

    pub fn ordered_selected(&self) -> Vec<&str> {
        let order = if self.order.is_empty() {
            &self.selected
        } else {
            &self.order
        };
        order
            .iter()
            .filter(|key| self.selected.contains(key))
            .map(String::as_str)
            .collect()
    }

    pub fn move_before(&mut self, key: &str, before: Option<&str>) -> bool {
        if key == "name"
            || !self.selected.iter().any(|value| value == key)
            || before.is_some_and(|target| {
                target == "name" || target == key || definition(target).is_none()
            })
        {
            return false;
        }
        self.normalize_order();
        let previous = self.order.clone();
        self.order.retain(|value| value != key);
        let index = before
            .and_then(|target| self.order.iter().position(|value| value == target))
            .unwrap_or(self.order.len());
        self.order.insert(index, key.into());
        self.sync_selected_order();
        self.order != previous
    }
}

#[cfg(test)]
mod tests {
    use super::{DEFAULTS, DEFINITIONS, Preferences, ProcessColumn, Sources};
    use argus_core::Snapshot;
    use argus_core::hardware::{GpuInfo, GpuStats, Hardware};
    use serde_json::json;
    use std::collections::HashSet;
    use std::sync::Arc;

    const WITHOUT_NETWORK: Sources = Sources {
        network: false,
        network_slots_full: false,
        gpu: true,
        npu: false,
    };

    #[test]
    fn selection_keeps_name_and_rejects_unknown_duplicate_and_invalid_widths() {
        let preferences = Preferences::parse(
            &json!({"selected":["gpu","unknown","pid","gpu","name"],"autoWidth":false,"widths":{"gpu":98,"pid":-1,"unknown":150,"name":2000},
                "overrides":{"cpu":90,"name":20}}),
        );
        assert_eq!(preferences.selected, ["name", "gpu", "pid"]);
        assert!(!preferences.auto_width);
        assert_eq!(preferences.widths.len(), 1);
        assert_eq!(preferences.widths["gpu"], 98.);
        // Automatic widths off: the saved widths apply, not the overrides.
        assert_eq!(preferences.set_width("gpu"), Some(98.));
        assert_eq!(preferences.set_width("cpu"), None);
        let auto = Preferences::parse(&json!({"overrides":{"cpu":90,"name":20}}));
        assert_eq!(auto.set_width("cpu"), Some(90.));
        assert_eq!(auto.set_width("name"), None);
        assert_eq!(auto.set_width("gpu"), None);
        assert_eq!(
            Preferences::parse(&json!({"selected":[]})).selected,
            ["name"]
        );
    }

    #[test]
    fn unavailable_network_columns_remain_selected_for_recovery() {
        let preferences = Preferences::default();
        assert!(preferences.auto_width);
        assert_eq!(preferences.visible(Sources::ALL).len(), DEFAULTS.len());
        assert_eq!(
            preferences.visible(WITHOUT_NETWORK).len(),
            DEFAULTS.len() - 1
        );
        assert!(preferences.selected.iter().any(|key| key == "net"));
        assert_eq!(
            DEFINITIONS
                .iter()
                .map(|c| c.key)
                .collect::<HashSet<_>>()
                .len(),
            DEFINITIONS.len()
        );
    }

    #[test]
    fn order_migrates_and_survives_hiding_a_column_and_restart() {
        let mut prefs = Preferences::parse(&json!({"selected":["name","gpu","cpu","net","mem"]}));
        assert_eq!(
            prefs.ordered_selected(),
            ["name", "gpu", "cpu", "net", "mem"]
        );
        assert!(prefs.move_before("mem", Some("gpu")));
        assert_eq!(
            prefs.ordered_selected(),
            ["name", "mem", "gpu", "cpu", "net"]
        );
        prefs.set_selected("gpu", false);
        prefs.set_selected("gpu", true);
        let reloaded = Preferences::parse(&serde_json::to_value(&prefs).unwrap());
        assert_eq!(
            reloaded.ordered_selected(),
            ["name", "mem", "gpu", "cpu", "net"]
        );
        assert!(!prefs.move_before("name", None));
        assert!(!prefs.move_before("cpu", Some("name")));
        assert_eq!(
            prefs
                .visible(WITHOUT_NETWORK)
                .iter()
                .map(|field| field.key)
                .collect::<Vec<_>>(),
            ["name", "mem", "gpu", "cpu"]
        );
    }

    #[test]
    fn gpu_columns_hide_without_a_gpu_and_stay_selected() {
        let mut prefs = Preferences::default();
        for key in ["gpuEngine", "gpuDedicated", "gpuShared"] {
            prefs.set_selected(key, true);
        }
        // The software renderer is all a machine without a GPU has.
        let snapshot = Snapshot {
            process_network: true,
            ..Default::default()
        };
        assert_eq!(
            Sources::of(&snapshot),
            Sources {
                network: true,
                network_slots_full: false,
                npu: false,
                gpu: false
            }
        );
        let shown = prefs
            .visible(Sources::of(&snapshot))
            .iter()
            .map(|column| column.key)
            .collect::<Vec<_>>();
        assert!(shown.contains(&"net"));
        assert!(!shown.iter().any(|key| key.starts_with("gpu")));
        assert!(prefs.selected.iter().any(|key| key == "gpuShared"));
        let mut gpu_info = GpuInfo::default();
        gpu_info.id = "1".into();
        let snapshot = Snapshot {
            process_network: false,
            hardware: Hardware {
                gpus: vec![GpuStats {
                    info: Arc::new(gpu_info),
                    ..Default::default()
                }],
                ..Default::default()
            },
            ..Default::default()
        };
        let shown = prefs
            .visible(Sources::of(&snapshot))
            .iter()
            .map(|column| column.key)
            .collect::<Vec<_>>();
        assert!(!shown.contains(&"net"));
        for key in ["gpu", "gpuEngine", "gpuDedicated", "gpuShared"] {
            assert!(shown.contains(&key));
        }
    }

    #[test]
    fn full_tracing_slots_explain_the_hidden_network_columns() {
        use argus_core::collector::LocalNetworkState;
        let unavailable = Sources::of(&Snapshot::default());
        assert_eq!(
            unavailable.unavailable_label("network"),
            "processes.columns.networkUnavailable"
        );
        for state in [
            LocalNetworkState::SystemLoggersFull,
            LocalNetworkState::SessionsFull,
            LocalNetworkState::ProviderLimit,
        ] {
            let sources = Sources::of(&Snapshot {
                local_network: state,
                ..Default::default()
            });
            assert_eq!(
                sources.unavailable_label("network"),
                "processes.columns.networkSlotsFull"
            );
            assert_eq!(
                sources.unavailable_label("gpu"),
                "processes.columns.gpuUnavailable"
            );
        }
        // Access denied hands the work to the service; nothing to explain.
        let denied = Sources::of(&Snapshot {
            local_network: LocalNetworkState::AccessDenied,
            ..Default::default()
        });
        assert!(!denied.network_slots_full);
    }

    #[test]
    fn extra_counters_are_requested_only_for_their_columns() {
        // The collector's optional counters, by the names the rows carry.
        let carried = serde_json::to_value(argus_core::ProcessExtra::default()).unwrap();
        let carried = carried
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect::<HashSet<_>>();
        let extra_keys: HashSet<_> = DEFINITIONS
            .iter()
            .filter(|d| d.col.is_extra())
            .map(|d| d.key)
            .collect();
        assert_eq!(carried, extra_keys);
        for (index, def) in DEFINITIONS.iter().enumerate() {
            assert_eq!(def.col as usize, index);
            assert_eq!(ProcessColumn::from_key(def.key), Some(def.col));
            assert_eq!(def.col.key(), def.key);
        }
        for key in extra_keys {
            assert!(super::definition(key).is_some(), "{key}");
            assert!(!DEFAULTS.contains(&key), "{key}");
        }
        let mut prefs = Preferences::default();
        assert!(!prefs.needs_extra_counters());
        prefs.set_selected("diskReadOps", true);
        assert!(prefs.needs_extra_counters());
        prefs.set_selected("diskReadOps", false);
        assert!(!prefs.needs_extra_counters());
        assert!(!prefs.shows(ProcessColumn::Signature));
        prefs.set_selected("signature", true);
        assert!(prefs.shows(ProcessColumn::Signature));
        assert!(!prefs.shows(ProcessColumn::UserName));
        prefs.set_selected("userName", true);
        assert!(prefs.shows(ProcessColumn::UserName));
        assert!(!prefs.needs_extra_counters());
    }

    #[test]
    fn every_selectable_column_has_entries_in_every_locale() {
        for locale in argus_core::i18n::Locale::ALL {
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../locales")
                .join(locale.tag())
                .join("processes.json");
            let text = std::fs::read_to_string(path).unwrap();
            let catalog: serde_json::Value = serde_json::from_str(&text).unwrap();
            for column in DEFINITIONS {
                for key in ["label", "title"] {
                    assert!(
                        catalog["column"][column.key][key]
                            .as_str()
                            .is_some_and(|s| !s.is_empty()),
                        "{} {key}",
                        column.key
                    );
                }
            }
        }
    }
}
