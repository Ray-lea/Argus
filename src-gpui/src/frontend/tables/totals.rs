//! The figures above the process columns' labels.
use super::*;

#[derive(Clone, Default, PartialEq)]
pub(super) struct Total {
    pub text: String,
    pub missing: bool,
}

impl Desktop {
    pub(super) fn process_column_totals(
        &self,
        preferences: &columns::Preferences,
    ) -> HashMap<String, Total> {
        if self.nav.page != Page::Processes {
            return HashMap::new();
        }
        preferences
            .selected
            .iter()
            .map(|key| {
                let value = self.column_total(key);
                let total = Total {
                    missing: value.is_none(),
                    text: value.unwrap_or_else(|| label("format.missing")),
                };
                (key.clone(), total)
            })
            .collect()
    }
    /// A column without a total stays blank. None means its reading is missing.
    fn column_total(&self, key: &str) -> Option<String> {
        let Some(snapshot) = self.snapshot.as_ref() else {
            return Some(String::new());
        };
        let sys = &snapshot.system;
        let processes = &snapshot.processes;
        Some(match key {
            "name" => {
                let total = tr!("processes.total", count = sys.process_count as usize);
                // With system processes hidden, how many of them the list leaves out.
                let hidden = self.visibility_rules(Page::Processes).map_or(0, |rules| {
                    processes
                        .iter()
                        .filter(|process| rules.hides_process(process))
                        .count()
                });
                if hidden == 0 {
                    total
                } else {
                    tr!("processes.totalHidden", total = total, count = hidden)
                }
            }
            "cpu" => format!("{}%", f64::from(sys.cpu).round()),
            "mem" => format!(
                "{}%",
                (sys.mem_used as f64 / (sys.mem_total as f64).max(1.) * 100.).round()
            ),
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
            "io" => theme::bytes((sys.io_read + sys.io_write + sys.io_other) as f64, true),
            "diskRead" => processes
                .iter()
                .filter_map(|p| p.disk_read.map(|v| v as f64))
                .reduce(|a, b| a + b)
                .map(charts::byte_rate)?,
            "diskWrite" => processes
                .iter()
                .filter_map(|p| p.disk_write.map(|v| v as f64))
                .reduce(|a, b| a + b)
                .map(charts::byte_rate)?,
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
