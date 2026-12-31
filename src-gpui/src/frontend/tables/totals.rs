//! The figures above the process columns' labels.
use super::*;
use columns::ResourceScale;

#[derive(Clone, Default, PartialEq)]
pub(super) struct Total {
    pub text: String,
    pub entries: Option<String>,
    pub missing: bool,
    pub scale: Option<ResourceScale>,
}

pub(super) fn entries(count: usize) -> String {
    theme::counted("processes.section.entries", count as u64, &[])
}

pub(super) fn processes(count: usize) -> String {
    theme::counted("processes.total", count as u64, &[])
}

impl Total {
    pub(super) fn full_text(&self) -> String {
        match &self.entries {
            Some(entries) => format!("{} · {entries}", self.text),
            None => self.text.clone(),
        }
    }
}

/// Aggregate adapter readings, not process allocations (which may be shared).
fn adapter_memory(values: impl Iterator<Item = (u64, u64)>) -> Option<u64> {
    values
        .filter(|&(capacity, used)| capacity > 0 || used > 0)
        .map(|(_, used)| used)
        .reduce(u64::saturating_add)
}

impl Desktop {
    pub(super) fn process_column_totals(
        &self,
        preferences: &columns::Preferences,
    ) -> HashMap<String, Total> {
        if self.nav.page != Page::Processes {
            return HashMap::new();
        }
        // Read, write and combined rates share one scan of the full snapshot.
        let disk = std::cell::OnceCell::new();
        preferences
            .selected
            .iter()
            .map(|key| {
                let scale = self.snapshot.as_deref().and_then(|snapshot| {
                    let column = columns::ProcessColumn::from_key(key)?;
                    let scale = || preferences.resources.scale(column, snapshot);
                    if column.resource() == columns::ProcessColumn::Disk {
                        *disk.get_or_init(scale)
                    } else {
                        scale()
                    }
                });
                let value = self.column_total(key, scale);
                let total = Total {
                    scale,
                    missing: value.is_none(),
                    entries: (key == "name"
                        && self.process.view == ProcessView::Apps
                        && self.snapshot.is_some())
                    .then(|| entries(self.process.app_counts.entries)),
                    text: value.unwrap_or_else(|| label("format.missing")),
                };
                (key.clone(), total)
            })
            .collect()
    }
    /// The apps header keeps the hidden count in its tooltip, since the
    /// visible count can also reflect a search or the featured filter.
    pub(super) fn with_hidden_processes(&self, total: String) -> String {
        let Some(snapshot) = self.snapshot.as_ref() else {
            return total;
        };
        let hidden = self.visibility_rules(Page::Processes).map_or(0, |rules| {
            snapshot
                .processes
                .iter()
                .filter(|p| rules.hides_process(p))
                .count()
        });
        if hidden == 0 {
            total
        } else {
            tr!("processes.totalHidden", total = total, count = hidden)
        }
    }

    /// A column without a total stays blank. None means its reading is missing.
    fn column_total(&self, key: &str, scale: Option<ResourceScale>) -> Option<String> {
        let Some(snapshot) = self.snapshot.as_ref() else {
            return Some(String::new());
        };
        let sys = &snapshot.system;
        let processes = &snapshot.processes;
        // CPU, memory and GPU retain their system-wide percentages.
        match scale {
            Some(ResourceScale::Disk { active, .. }) if key == "disk" => {
                return Some(format!("{}%", theme::cpu(f64::from(active?))));
            }
            Some(scale @ (ResourceScale::Network(_) | ResourceScale::Disk { .. })) => {
                let col = columns::ProcessColumn::from_key(key)?;
                let rate = processes
                    .iter()
                    .filter_map(|p| col.process_metric(p))
                    .reduce(|a, b| a + b)?;
                return display::resource_value(scale, rate);
            }
            Some(ResourceScale::Memory(0)) => return None,
            _ => {}
        }
        Some(match key {
            "name" => {
                let total = self::processes(sys.process_count as usize);
                if self.process.view == ProcessView::Apps {
                    let count = self.process.app_counts.processes;
                    return Some(if count == sys.process_count as usize {
                        total
                    } else {
                        tr!(
                            "processes.groupPlace",
                            index = theme::count(count as f64),
                            total = total
                        )
                    });
                }
                self.with_hidden_processes(total)
            }
            "cpu" => format!("{}%", f64::from(sys.cpu).round()),
            "mem" => format!(
                "{}%",
                (sys.mem_used as f64 / (sys.mem_total as f64).max(1.) * 100.).round()
            ),
            "npu" => argus_view_logic::monitor_projection::busiest_npu(&snapshot.hardware)
                .and_then(|n| n.util)
                .map(|v| format!("{}%", v.round()))
                .unwrap_or_else(|| label("format.missing")),
            "gpu" => {
                let gpus = &snapshot.hardware.gpus;
                if gpus.is_empty() {
                    String::new()
                } else {
                    format!(
                        "{}%",
                        gpus.iter()
                            .map(|g| f64::from(g.util))
                            .fold(0., f64::max)
                            .round()
                    )
                }
            }
            "gpuDedicated" | "gpuShared" => {
                let used = adapter_memory(snapshot.hardware.gpus.iter().map(|gpu| {
                    if key == "gpuDedicated" {
                        (gpu.info.dedicated_total, gpu.dedicated_used)
                    } else {
                        (gpu.info.shared_total, gpu.shared_used)
                    }
                }))?;
                theme::bytes(used as f64, false)
            }
            "io" => theme::bytes((sys.io_read + sys.io_write + sys.io_other) as f64, true),
            "disk" | "diskRead" | "diskWrite" => {
                let col = columns::ProcessColumn::from_key(key)?;
                let total = processes
                    .iter()
                    .filter_map(|p| col.process_metric(p))
                    .reduce(|a, b| a + b)?;
                charts::byte_rate(total)
            }
            "net" => self.network_total(processes, |p| p.net_sent + p.net_received),
            "netReceived" => self.network_total(processes, |p| p.net_received),
            "netSent" => self.network_total(processes, |p| p.net_sent),
            // Unknown from a privileged service that does not tell it apart.
            "netLoopback" if processes.iter().all(|p| p.net_loopback_sent.is_none()) => {
                return None;
            }
            "netLoopback" => self.network_total(processes, |p| {
                p.net_loopback_sent.unwrap_or(0) + p.net_loopback_received.unwrap_or(0)
            }),
            "threads" => theme::count(f64::from(sys.thread_count)),
            "handles" => theme::count(f64::from(sys.handle_count)),
            _ => String::new(),
        })
    }

    /// The traffic of every process in the network unit the user picked.
    fn network_total(
        &self,
        processes: &[argus_core::ProcessRow],
        traffic: impl Fn(&argus_core::ProcessRow) -> u64,
    ) -> String {
        let bits = self.prefs.get::<String>("netUnit", "bytes".into()) == "bits";
        let total = processes.iter().map(|p| traffic(p) as f64).sum::<f64>();
        if total < 1. {
            "0".into()
        } else {
            theme::network(total, bits)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::adapter_memory;

    #[test]
    fn gpu_headers_distinguish_missing_idle_and_multiple_adapters() {
        let sum = |v: &[(u64, u64)]| adapter_memory(v.iter().copied());
        assert_eq!(sum(&[]), None);
        assert_eq!(sum(&[(0, 0)]), None);
        assert_eq!(sum(&[(4096, 0)]), Some(0));
        assert_eq!(sum(&[(0, 0), (2048, 400), (4096, 220)]), Some(620));
        assert_eq!(sum(&[(0, 80)]), Some(80));
    }
}
