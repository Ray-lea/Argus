//! Display units for process resources. Groups and sorting keep the original
//! metrics, with the same conversion for every row in a snapshot.
use super::{ProcessColumn, Snapshot};
use serde::{Deserialize, Serialize};

/// True selects percentages. The defaults preserve the original column units.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ResourceValues {
    cpu: bool,
    mem: bool,
    disk: bool,
    net: bool,
    gpu: bool,
    npu: bool,
}

impl Default for ResourceValues {
    fn default() -> Self {
        Self {
            cpu: true,
            mem: false,
            disk: false,
            net: false,
            gpu: true,
            npu: true,
        }
    }
}

impl ProcessColumn {
    /// Directional rates use the same units as the combined column. Byte
    /// counters, request counts and loopback traffic keep their own units.
    pub fn resource(self) -> Self {
        match self {
            Self::DiskRead | Self::DiskWrite => Self::Disk,
            Self::NetReceived | Self::NetSent => Self::Net,
            _ => self,
        }
    }
}

impl ResourceValues {
    pub fn choices(self) -> [(ProcessColumn, bool); 6] {
        [
            (ProcessColumn::Cpu, self.cpu),
            (ProcessColumn::Mem, self.mem),
            (ProcessColumn::Disk, self.disk),
            (ProcessColumn::Net, self.net),
            (ProcessColumn::Gpu, self.gpu),
            (ProcessColumn::Npu, self.npu),
        ]
    }

    pub fn set_percentage(&mut self, column: ProcessColumn, percent: bool) {
        let current = match column.resource() {
            ProcessColumn::Cpu => &mut self.cpu,
            ProcessColumn::Mem => &mut self.mem,
            ProcessColumn::Disk => &mut self.disk,
            ProcessColumn::Net => &mut self.net,
            ProcessColumn::Gpu => &mut self.gpu,
            ProcessColumn::Npu => &mut self.npu,
            _ => return,
        };
        *current = percent;
    }

    pub fn percentage(self, column: ProcessColumn) -> Option<bool> {
        self.choices()
            .into_iter()
            .find(|(resource, _)| *resource == column.resource())
            .map(|(_, percent)| percent)
    }

    /// Prepare the conversion once per column, before filtering or grouping.
    /// None keeps the column's normal format. Missing denominators stay unknown.
    pub fn scale(self, column: ProcessColumn, snapshot: &Snapshot) -> Option<ResourceScale> {
        let sys = &snapshot.system;
        Some(match column.resource() {
            ProcessColumn::Cpu if !self.cpu => ResourceScale::BusyTime(sys.logical_cpus),
            ProcessColumn::Gpu if !self.gpu => ResourceScale::BusyTime(1),
            ProcessColumn::Npu if !self.npu => ResourceScale::BusyTime(1),
            ProcessColumn::Mem if self.mem => ResourceScale::Memory(sys.mem_total),
            ProcessColumn::Disk if self.disk => ResourceScale::Disk {
                active: snapshot
                    .hardware
                    .disks
                    .iter()
                    .filter_map(|disk| disk.active)
                    .filter(|value| (0.0..=100.0).contains(value))
                    .reduce(f32::max),
                rate: snapshot
                    .processes
                    .iter()
                    .filter_map(|p| ProcessColumn::Disk.process_metric(p))
                    .sum(),
            },
            ProcessColumn::Net if self.net => {
                // ETW has no adapter identity per process. Prefer the busiest
                // hardware link, avoiding virtual copies of the same packets.
                let link = snapshot
                    .hardware
                    .nics
                    .iter()
                    .max_by_key(|nic| {
                        (
                            nic.info.kind != "virtual",
                            nic.rx.saturating_add(nic.tx),
                            nic.info.link_speed,
                        )
                    })
                    .map_or(0, |nic| match column {
                        ProcessColumn::NetReceived => nic.info.receive_link_speed,
                        ProcessColumn::NetSent => nic.info.transmit_link_speed,
                        _ => nic.info.link_speed,
                    });
                ResourceScale::Network(link)
            }
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ResourceScale {
    /// Logical processors, or one GPU engine. A fully busy unit uses 1000 ms/s.
    BusyTime(u32),
    Memory(u64),
    /// No per-process device time is available. Apportion the busiest disk's
    /// active time by each process's share of the observed disk bytes.
    Disk {
        active: Option<f32>,
        rate: f64,
    },
    /// Negotiated link speed in bits/s.
    Network(u64),
}

impl ResourceScale {
    pub fn convert(self, value: f64) -> Option<f64> {
        match self {
            Self::BusyTime(count) if count > 0 => Some(value * 10. * f64::from(count)),
            Self::Memory(total) if total > 0 => Some(value * 100. / total as f64),
            Self::Disk { active, rate } => {
                let active = f64::from(active?);
                if rate > 0. {
                    Some(active * (value / rate).min(1.))
                } else {
                    (value == 0.).then_some(0.)
                }
            }
            Self::Network(link) if link > 0 => Some((value * 800. / link as f64).min(100.)),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{ProcessColumn::*, ResourceScale, ResourceValues, Snapshot};
    use crate::columns::Preferences;
    use argus_core::ProcessRow;
    use argus_core::hardware::{DiskStats, NicStats};
    use serde_json::json;

    #[test]
    fn resource_choices_are_independent_and_preserve_old_settings() {
        let mut prefs = Preferences::parse(&json!({"selected":["mem","net"],"autoWidth":false}));
        let mut sample = Snapshot::default();
        sample.system.logical_cpus = 8;
        sample.system.mem_total = 4000;
        for (column, default) in prefs.resources.choices() {
            assert_eq!(prefs.resources.scale(column, &sample), None);
            prefs.resources.set_percentage(column, !default);
        }
        let restored = Preferences::parse(&json!(prefs));
        assert_eq!(restored, prefs);
        let scale = |column| restored.resources.scale(column, &sample).unwrap();
        assert_eq!(scale(Cpu).convert(25.), Some(2000.));
        assert_eq!(scale(Gpu).convert(25.), Some(250.));
        assert_eq!(scale(Npu).convert(25.), Some(250.));
        assert_eq!(scale(Mem).convert(1000.), Some(25.));
        assert_eq!(scale(Disk).convert(10.), None);
        assert_eq!(scale(Net).convert(10.), None);
        assert_eq!(ResourceScale::Memory(0).convert(0.), None);
        assert_eq!(ResourceScale::BusyTime(0).convert(0.), None);
        for col in [DiskReadTotal, DiskWriteOps, NetLoopback, CpuTime, GpuShared] {
            assert_eq!(restored.resources.scale(col, &sample), None);
        }
    }

    #[test]
    fn disk_shares_use_all_sampled_processes_and_keep_idle_and_missing_distinct() {
        let prefs = ResourceValues {
            disk: true,
            ..Default::default()
        };
        let mut sample = Snapshot::default();
        sample.hardware.disks = [None, Some(20.), Some(80.)]
            .map(|active| DiskStats {
                active,
                ..Default::default()
            })
            .into();
        assert_eq!(prefs.scale(Disk, &sample).unwrap().convert(0.), Some(0.));
        sample.processes = [100, 300]
            .map(|rate| ProcessRow {
                disk_read: Some(rate),
                disk_write: Some(0),
                ..Default::default()
            })
            .into();
        sample.processes.push(ProcessRow::default());
        let scale = prefs.scale(Disk, &sample).unwrap();
        assert_eq!(prefs.scale(DiskRead, &sample), Some(scale));
        assert_eq!(prefs.scale(DiskWrite, &sample), Some(scale));
        assert_eq!(scale.convert(100.), Some(20.));
        assert_eq!(scale.convert(400.), Some(80.));
        assert_eq!(Disk.process_metric(&sample.processes[2]), None);
    }

    #[test]
    fn network_uses_the_busiest_physical_link_and_converts_bytes_to_bits() {
        let prefs = ResourceValues {
            net: true,
            ..Default::default()
        };
        let mut sample = Snapshot::default();
        let nic = |kind: &str, link_speed: u64, rx| NicStats {
            info: serde_json::from_value(json!({"kind":kind,"linkSpeed":link_speed})).unwrap(),
            rx,
            ..Default::default()
        };
        sample.hardware.nics = vec![
            nic("ethernet", 1_000_000_000, 0),
            nic("virtual", 10_000_000_000, 10_000_000),
            nic("wifi", 100_000_000, 6_250_000),
        ];
        let scale = prefs.scale(Net, &sample).unwrap();
        assert_eq!(scale.convert(6_250_000.), Some(50.));
        assert_eq!(scale.convert(20_000_000.), Some(100.));
        sample.hardware.nics[2].info = serde_json::from_value(json!({
            "kind":"wifi","linkSpeed":100_000_000,"receiveLinkSpeed":100_000_000,
            "transmitLinkSpeed":50_000_000
        }))
        .unwrap();
        assert_eq!(prefs.scale(NetReceived, &sample), Some(scale));
        assert_eq!(
            prefs.scale(NetSent, &sample).unwrap().convert(3_125_000.),
            Some(50.)
        );
        sample.hardware.nics.push(nic("ethernet", 0, 15_000_000));
        assert_eq!(prefs.scale(Net, &sample).unwrap().convert(1.), None);
    }
}
