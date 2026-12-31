//! The selected process's facts: what the details pane shows, and what
//! "Copy details" (Ctrl+Shift+C) puts on the clipboard as text. Both read
//! the same list, so the copy never leaves out a fact the pane shows.
use super::*;
use crate::frontend::cores;
use argus_core::details::{Architecture, ProcessDetails};
use argus_view_logic::cores::{Layout, Means};

/// How the pane shows a fact's text.
pub(super) enum Look {
    Plain,
    /// Text that can be selected, by its element's id.
    Selectable(&'static str),
    /// Quiet text, such as a reading Argus cannot take.
    Faint,
    /// Text in the alerts' amber.
    Alert,
    /// Text with a hint, by its element's id.
    Hinted(String, String),
    /// A link that selects the process row with this key.
    Link(String),
    /// What one of the means keeps the process to.
    Cores(Cores),
}

pub(super) struct Cores {
    /// Its element's id.
    pub id: &'static str,
    /// The processor with those cores lit, where they are not all of it.
    pub strip: Option<(Rc<Layout>, Vec<usize>)>,
    /// The arguments of the picker that changes them, for the last of the
    /// means.
    pub choose: Option<Value>,
}

pub(super) struct Fact {
    pub label: String,
    pub text: String,
    pub look: Look,
    /// A quiet part after the text, such as a peak or a count of requests,
    /// which copies along.
    pub quiet: Option<String>,
}

impl Fact {
    fn new(label: String, text: String, look: Look) -> Self {
        Self {
            label,
            text,
            look,
            quiet: None,
        }
    }
    fn plain(label: String, text: String) -> Self {
        Self::new(label, text, Look::Plain)
    }
    fn selectable(id: &'static str, label: String, text: String) -> Self {
        Self::new(label, text, Look::Selectable(id))
    }
    /// Followed by `quiet`, when there is one.
    fn quiet(mut self, quiet: Option<String>) -> Self {
        self.quiet = quiet;
        self
    }
    /// The text as it copies: a quiet part follows the reading.
    fn copied(&self) -> String {
        match &self.quiet {
            Some(quiet) if quiet.starts_with([' ', '（', '(']) => {
                format!("{}{quiet}", self.text)
            }
            Some(quiet) => format!("{} {quiet}", self.text),
            None => self.text.clone(),
        }
    }
}

/// Events per second, with the unit.
fn event_rate(count: f64) -> String {
    tr!("details.eventRate", value = theme::count(count))
}

/// A quiet count of operations: per second, or since the start.
fn operations(count: f64, rate: bool) -> String {
    if rate {
        tr!("details.operationRate", value = theme::count(count))
    } else {
        tr!("details.operations", value = theme::count(count))
    }
}

pub(super) type ExtraSections = Vec<(String, Vec<String>)>;

/// What the pane lists about the selected row.
pub(super) struct Sheet {
    /// A single process's identity and state; none for an app group.
    pub process: Vec<Fact>,
    pub resources: Vec<Fact>,
    /// Counts since the process started.
    pub totals: Vec<Fact>,
    pub paths: Vec<String>,
    pub command_line: Option<String>,
    pub version: Vec<Fact>,
}

fn column(key: &str) -> String {
    label(&format!("processes.column.{key}.label"))
}

fn title(key: &str) -> String {
    label(&format!("processes.column.{key}.title"))
}

/// Text in sections, as "Copy details" puts it: the heading lines, then
/// each section that has lines under its own heading, a blank line apart.
pub(super) fn sheet_text(head: &[String], sections: &[(String, Vec<String>)]) -> String {
    let mut text = head
        .iter()
        .filter(|line| !line.is_empty())
        .cloned()
        .collect::<Vec<_>>()
        .join("\n");
    for (heading, lines) in sections {
        if lines.is_empty() {
            continue;
        }
        if !text.is_empty() {
            text.push_str("\n\n");
        }
        text.push_str(heading);
        for line in lines {
            text.push('\n');
            text.push_str(line);
        }
    }
    text
}

/// Data a row needs from the rest of the sample. An exited process can
/// keep these inputs without retaining the full process list or device inventory.
#[derive(Default)]
pub(super) struct Sample {
    parent: Option<(Arc<str>, String)>,
    layout: Option<Rc<Layout>>,
    gpu: bool,
    npu: bool,
    network: bool,
}

pub(super) struct Formatter<'a> {
    pub(super) sample: &'a Sample,
    // Scanning the live roster to explain a missing reading is lazy.
    pub(super) disk_hint: &'a dyn Fn(bool) -> String,
    pub(super) network_rate: fn(f64) -> String,
}

impl Desktop {
    pub(super) fn sheet_sample(&self, picked: &Picked<'_>) -> Sample {
        let snapshot = self.snapshot.as_deref();
        let single = picked.process.filter(|_| !picked.group);
        let parent = single.and_then(|process| {
            snapshot?.processes.iter().find(|candidate| {
                candidate.pid != process.pid
                    && candidate.pid == process.ppid
                    && model::parent_predates(candidate, process)
            })
        });
        Sample {
            parent: parent.map(|p| (p.name.clone(), model::identity(p))),
            layout: single.and_then(|_| self.processor_layout()),
            gpu: snapshot.is_some_and(|s| !s.hardware.gpus.is_empty()),
            npu: snapshot.is_some_and(|s| !s.hardware.npus.is_empty()),
            network: snapshot.is_some_and(|s| s.process_network),
        }
    }

    /// The row's facts, with the details asked for it when they have come.
    pub(super) fn details_sheet(
        &self,
        key: &str,
        picked: &Picked<'_>,
        info: Option<&ProcessDetails>,
    ) -> Sheet {
        Formatter {
            sample: &self.sheet_sample(picked),
            disk_hint: &|requests| self.missing_disk_hint(requests),
            network_rate: self.network_rate_formatter(),
        }
        .sheet(picked, info, self.held.signatures.get(key), || {
            self.awaits(&Answer::Signature(key.to_owned()))
        })
    }
}

impl Formatter<'_> {
    pub(super) fn sheet(
        &self,
        picked: &Picked<'_>,
        info: Option<&ProcessDetails>,
        signature: Option<&argus_core::signatures::Signature>,
        checking: impl FnOnce() -> bool,
    ) -> Sheet {
        let Some(process) = picked.process else {
            return Sheet {
                process: Vec::new(),
                resources: Vec::new(),
                totals: Vec::new(),
                paths: Vec::new(),
                command_line: None,
                version: Vec::new(),
            };
        };
        let mut resources = self.details_resource_facts(&picked.members, picked.group);
        let mut seen_paths: HashSet<&str> = HashSet::new();
        let mut paths: Vec<String> = Vec::new();
        for path in picked
            .members
            .iter()
            .filter_map(|m| m.path.as_deref())
            .filter(|path| !path.is_empty())
        {
            if seen_paths.insert(path) {
                paths.push(path.to_owned());
            }
        }
        let process_facts = if picked.group {
            let earliest = picked
                .members
                .iter()
                .filter_map(|m| columns::ProcessColumn::CreateTime.process_metric(m))
                .reduce(f64::min);
            resources.push(Fact::plain(
                label("details.group.earliest"),
                earliest
                    .map(date_time)
                    .unwrap_or_else(|| label("format.missing")),
            ));
            Vec::new()
        } else {
            self.details_process_fact_list(process, info)
        };
        // The snapshot reads the command line and file version itself; the
        // details query adds what it could not, and the product name.
        let command_line = (!picked.group)
            .then(|| {
                info.and_then(|info| info.command_line.as_deref())
                    .or(process.facts.command_line.as_deref())
            })
            .flatten()
            .filter(|command| !command.is_empty())
            .map(str::to_owned);
        let version = info.map(|info| &info.version);
        let product = version
            .and_then(|v| v.product_name.as_deref())
            .filter(|s| !s.is_empty());
        let file_version = version
            .and_then(|v| v.file_version.as_deref())
            .or(process.version.as_deref())
            .filter(|s| !s.is_empty());
        let mut version = Vec::new();
        if let Some(product) = product {
            version.push(Fact::selectable(
                "details-product",
                label("details.product"),
                product.to_owned(),
            ));
        }
        if let Some(file_version) = file_version {
            version.push(Fact::selectable(
                "details-file-version",
                label("details.version"),
                file_version.to_owned(),
            ));
        }
        if !picked.group {
            version.extend(Self::signature_fact(process, signature, checking));
        }
        Sheet {
            process: process_facts,
            resources,
            totals: self.details_total_facts(&picked.members),
            paths,
            command_line,
            version,
        }
    }

    /// The signature of the process's program: as the samples tell it, else
    /// as it was checked for the pane. None for a process without a file.
    fn signature_fact(
        process: &argus_core::ProcessRow,
        fallback: Option<&argus_core::signatures::Signature>,
        checking: impl FnOnce() -> bool,
    ) -> Option<Fact> {
        process.path.as_ref()?;
        let name = column("signature");
        let Some(signature) = process.signature.as_deref().or(fallback) else {
            let text = if checking() {
                "details.signature.checking"
            } else {
                "format.missing"
            };
            return Some(Fact::new(name, label(text), Look::Faint));
        };
        let Some(told) = argus_view_logic::signatures::describe(signature) else {
            return Some(Fact::plain(name, label("format.missing")));
        };
        let look = match told.hint {
            _ if signature.state.invalid() => Look::Alert,
            Some(hint) => Look::Hinted("details-signature".into(), hint),
            None => Look::Plain,
        };
        Some(Fact::new(name, told.text, look).quiet(told.note))
    }

    /// What each means keeps the process to, and the way to change it.
    fn core_facts(&self, process: &argus_core::ProcessRow) -> [Fact; 2] {
        let layout = &self.sample.layout;
        [Means::Sets, Means::Affinity].map(|means| {
            let known = layout.as_ref().zip(process.core_limits.as_ref());
            let (text, count) = known.map_or_else(
                || (label("format.missing"), None),
                |(layout, limits)| cores::told(layout, means.of(limits)),
            );
            let strip = known
                .map(|(layout, limits)| (layout, means.of(limits)))
                .filter(|(_, processors)| !processors.is_empty())
                .map(|(layout, processors)| (layout.clone(), layout.numbers(processors)));
            // The menu's choice, which the service may grant even where what
            // the process is kept to can't be read.
            let ready = layout.is_some() && process.create_time.0 >= 0;
            let choose = (ready && means == Means::Affinity).then(|| {
                let member = json!({"pid": process.pid, "createTime": process.create_time.0});
                json!({"name": model::title(process), "pid": process.pid, "members": [member]})
            });
            Fact::new(
                cores::means_name(means),
                text,
                Look::Cores(Cores {
                    id: match means {
                        Means::Sets => "details-cpu-sets",
                        Means::Affinity => "details-affinity",
                    },
                    strip,
                    choose,
                }),
            )
            .quiet(count.map(|count| tr!("details.inBrackets", text = count)))
        })
    }

    fn details_process_fact_list(
        &self,
        process: &argus_core::ProcessRow,
        info: Option<&ProcessDetails>,
    ) -> Vec<Fact> {
        let missing = || label("format.missing");
        let parent = match &self.sample.parent {
            Some((name, key)) => Fact::new(
                label("details.parent"),
                tr!(
                    "details.parentLink",
                    name = name.as_ref(),
                    pid = process.ppid
                ),
                Look::Link(key.clone()),
            ),
            None => Fact::new(
                label("details.parent"),
                tr!("details.noParent", pid = process.ppid),
                Look::Faint,
            ),
        };
        let integrity = info
            .and_then(|info| info.integrity)
            .map(|level| label(&format!("details.integrityLevel.{}", level.as_str())))
            .unwrap_or_else(missing);
        // The snapshot reads the architecture itself; the details query
        // stands in until it has.
        let architecture = process
            .facts
            .architecture
            .or_else(|| {
                info.and_then(|info| info.architecture)
                    .map(Architecture::as_str)
            })
            .map(|value| label(&format!("details.arch.{value}")))
            .unwrap_or_else(missing);
        let priority = tables::base_priority(process).unwrap_or_else(missing);
        // I/O and memory priority as the menus name them.
        let level = |key: &str, value: Option<&'static str>| {
            value
                .map(|v| label(&format!("processes.{key}.{v}")))
                .unwrap_or_else(missing)
        };
        let reading = |col: columns::ProcessColumn, shown: fn(f64) -> String| {
            col.process_metric(process)
                .map(shown)
                .unwrap_or_else(missing)
        };
        let pending = process.counters_pending;
        let on_off = |flag: bool, on: &'static str, off: &'static str| {
            if pending {
                missing()
            } else {
                label(if flag { on } else { off })
            }
        };
        let [sets, affinity] = self.core_facts(process);
        vec![
            Fact::selectable(
                "details-pid",
                label("processes.column.pid.label"),
                process.pid.to_string(),
            ),
            parent,
            Fact::selectable(
                "details-children",
                column("children"),
                reading(columns::ProcessColumn::Children, theme::count),
            ),
            Fact::selectable(
                "details-started",
                label("details.started"),
                reading(columns::ProcessColumn::CreateTime, date_time),
            ),
            Fact::selectable(
                "details-runtime",
                column("runtime"),
                reading(columns::ProcessColumn::Runtime, cpu_time),
            ),
            Fact::selectable(
                "details-user",
                label("details.user"),
                info.and_then(|info| info.user.clone())
                    .unwrap_or_else(missing),
            ),
            Fact::selectable("details-integrity", label("details.integrity"), integrity),
            Fact::selectable(
                "details-architecture",
                label("details.architecture"),
                architecture,
            ),
            Fact::selectable("details-priority", label("details.priority"), priority),
            Fact::selectable(
                "details-io-priority",
                column("ioPriority"),
                level("ioPriority", process.io_priority.map(|p| p.as_str())),
            ),
            Fact::selectable(
                "details-memory-priority",
                column("memoryPriority"),
                level(
                    "memoryPriority",
                    process.memory_priority.map(|p| p.as_str()),
                ),
            ),
            sets,
            affinity,
            Fact::selectable(
                "details-efficiency",
                label("common.efficiencyMode"),
                on_off(process.efficiency, "common.on", "common.off"),
            ),
            Fact::selectable(
                "details-suspended",
                column("suspended"),
                on_off(
                    process.suspended,
                    "processes.columns.yes",
                    "processes.columns.no",
                ),
            ),
            Fact::selectable(
                "details-session",
                label("details.session"),
                if pending {
                    missing()
                } else {
                    process.session_id.to_string()
                },
            ),
        ]
    }

    /// Resource readings of one process, or of an app group's members added up.
    fn details_resource_facts(
        &self,
        members: &[&argus_core::ProcessRow],
        group: bool,
    ) -> Vec<Fact> {
        use columns::ProcessColumn as Col;
        let missing = || label("format.missing");
        // Only measured members count; none measured is no reading at all.
        let measured = |col: Col| {
            members
                .iter()
                .filter_map(|m| col.process_metric(m))
                .reduce(|a, b| a + b)
        };
        let memory = |col: Col| measured(col).map(theme::memory).unwrap_or_else(missing);
        let bytes = |value: f64| theme::bytes(value, false);
        let percent = |col: Col| {
            measured(col)
                .map(|value| format!("{}%", theme::cpu(value)))
                .unwrap_or_else(missing)
        };
        // Peaks and address ranges are a single process's.
        let peak = |col: Col, shown: &dyn Fn(f64) -> String| {
            measured(col)
                .filter(|_| !group)
                .map(|value| tr!("details.peak", value = shown(value)))
        };
        let mut facts = vec![
            Fact::plain(column("cpuKernel"), percent(Col::CpuKernel)),
            Fact::plain(column("cpuUser"), percent(Col::CpuUser)),
            Fact::plain(
                label("details.contextSwitches"),
                measured(Col::ContextSwitchRate)
                    .map(event_rate)
                    .unwrap_or_else(missing),
            ),
            Fact::plain(label("details.privateWs"), memory(Col::Mem)),
            Fact::plain(label("details.workingSet"), memory(Col::WorkingSet))
                .quiet(peak(Col::PeakWorkingSet, &theme::memory)),
            Fact::plain(column("sharedWs"), memory(Col::SharedWs)),
            Fact::plain(label("details.commit"), memory(Col::Commit))
                .quiet(peak(Col::PeakCommit, &theme::memory)),
        ];
        if !group {
            facts.push(
                Fact::plain(
                    column("virtualSize"),
                    measured(Col::VirtualSize)
                        .map(bytes)
                        .unwrap_or_else(missing),
                )
                .quiet(peak(Col::PeakVirtualSize, &bytes)),
            );
        }
        for (field, col) in [
            ("pagedPool", Col::PagedPool),
            ("nonPagedPool", Col::NonPagedPool),
        ] {
            facts.push(Fact::plain(
                column(field),
                measured(col).map(bytes).unwrap_or_else(missing),
            ));
        }
        facts.push(
            Fact::plain(
                label("details.pageFaults"),
                measured(Col::PageFaultRate)
                    .map(event_rate)
                    .unwrap_or_else(missing),
            )
            .quiet(
                measured(Col::HardFaultRate)
                    .map(|count| tr!("details.hardFaultRate", value = theme::count(count))),
            ),
        );
        let disk = measured(Col::Disk);
        let tip = if disk.is_some() {
            title("disk")
        } else {
            (self.disk_hint)(false)
        };
        facts.push(Fact::new(
            column("disk"),
            disk.map(byte_rate).unwrap_or_else(missing),
            Look::Hinted("details-disk".into(), tip),
        ));
        facts.extend(self.details_disk_facts(members, false));
        let io = [Col::IoRead, Col::IoWrite, Col::IoOther]
            .into_iter()
            .filter_map(measured)
            .reduce(|a, b| a + b);
        facts.push(Fact::new(
            column("io"),
            io.map(byte_rate).unwrap_or_else(missing),
            Look::Hinted("details-io".into(), label("processes.column.io.title")),
        ));
        for (field, col, count_col) in [
            ("ioRead", Col::IoRead, Col::IoReadOps),
            ("ioWrite", Col::IoWrite, Col::IoWriteOps),
            ("ioOther", Col::IoOther, Col::IoOtherOps),
        ] {
            facts.push(
                Fact::new(
                    column(field),
                    measured(col).map(byte_rate).unwrap_or_else(missing),
                    Look::Hinted(format!("details-{field}"), title(field)),
                )
                .quiet(measured(count_col).map(|count| operations(count, true))),
            );
        }
        if self.sample.npu {
            use argus_view_logic::gpu_usage::{GpuUsage, aggregate};
            let mut readings = members
                .iter()
                .filter_map(|m| GpuUsage::of_npu(m, None))
                .peekable();
            let usage = readings.peek().is_some().then(|| aggregate(readings));
            facts.push(
                Fact::plain(
                    label("common.resource.npu"),
                    usage
                        .as_ref()
                        .map(|n| format!("{}%", theme::cpu(n.gpu)))
                        .unwrap_or_else(missing),
                )
                .quiet(usage.and_then(|n| n.engine)),
            );
        }
        if self.sample.gpu {
            let busiest = members
                .iter()
                .copied()
                .max_by(|a, b| a.gpu.total_cmp(&b.gpu));
            let engine = busiest
                .filter(|b| !group || b.gpu > 0.)
                .and_then(|b| b.gpu_engine.as_deref())
                .filter(|engine| !engine.is_empty());
            let usage = format!(
                "{}%",
                theme::cpu(
                    members
                        .iter()
                        .map(|m| f64::from(m.gpu))
                        .sum::<f64>()
                        .min(100.)
                )
            );
            facts.push(
                Fact::plain(label("common.resource.gpu"), usage)
                    .quiet(engine.map(|engine| tr!("details.gpuEngine", engine = engine))),
            );
            facts.push(Fact::plain(
                label("details.gpuDedicated"),
                members
                    .iter()
                    .try_fold(0., |sum, m| m.gpu_dedicated.map(|v| sum + v as f64))
                    .map(theme::memory)
                    .unwrap_or_else(missing),
            ));
            facts.push(Fact::plain(
                label("details.gpuShared"),
                members
                    .iter()
                    .try_fold(0., |sum, m| m.gpu_shared.map(|v| sum + v as f64))
                    .map(theme::memory)
                    .unwrap_or_else(missing),
            ));
        }
        let network = self.sample.network;
        facts.push(if network && measured(Col::NetSent).is_none() {
            Fact::plain(label("common.resource.network"), missing())
        } else if network {
            let sent = members.iter().map(|m| m.net_sent as f64).sum::<f64>();
            let recv = members.iter().map(|m| m.net_received as f64).sum::<f64>();
            Fact::plain(
                label("common.resource.network"),
                tr!(
                    "processes.netRates",
                    sent = (self.network_rate)(sent),
                    received = (self.network_rate)(recv)
                ),
            )
        } else {
            Fact::new(
                label("common.resource.network"),
                label("details.netNeedsAdmin"),
                Look::Faint,
            )
        });
        // Listed at zero too, so that local traffic coming and going does not
        // move the rows below.
        if network && measured(Col::NetLoopback).is_some() {
            let rate = |of: fn(&argus_core::ProcessRow) -> Option<u64>| {
                let sum = members.iter().filter_map(|m| of(m)).map(|v| v as f64).sum();
                (self.network_rate)(sum)
            };
            facts.push(Fact::new(
                column("netLoopback"),
                tr!(
                    "processes.netRates",
                    sent = rate(|p| p.net_loopback_sent),
                    received = rate(|p| p.net_loopback_received)
                ),
                Look::Hinted("details-netLoopback".into(), title("netLoopback")),
            ));
        }
        // A group's level is that of its members' estimates added up, as in the table.
        let power = measured(Col::Power).map(columns::power_label);
        let trend = measured(Col::PowerTrend).map(columns::power_label);
        facts.push(Fact::plain(
            column("power"),
            match (power, trend) {
                (Some(level), Some(trend)) => {
                    tr!("details.powerTrend", level = level, trend = trend)
                }
                (Some(level), None) => level,
                (None, _) => missing(),
            },
        ));
        facts.push(
            Fact::plain(
                label("details.threads"),
                measured(Col::Threads)
                    .map(theme::count)
                    .unwrap_or_else(missing),
            )
            .quiet(peak(Col::PeakThreads, &theme::count)),
        );
        facts.push(Fact::plain(
            label("details.handles"),
            measured(Col::Handles)
                .map(theme::count)
                .unwrap_or_else(missing),
        ));
        facts
    }

    /// Counts since the start: processor time, context switches, page
    /// faults, disk and I/O transferred, added up over an app group's members.
    fn details_total_facts(&self, members: &[&argus_core::ProcessRow]) -> Vec<Fact> {
        use columns::ProcessColumn as Col;
        let measured = |col: Col| {
            members
                .iter()
                .filter_map(|m| col.process_metric(m))
                .reduce(|a, b| a + b)
        };
        let reading = |id: &'static str, name: String, col: Col, shown: fn(f64) -> String| {
            Fact::selectable(
                id,
                name,
                measured(col)
                    .map(shown)
                    .unwrap_or_else(|| label("format.missing")),
            )
        };
        let transferred = |value: f64| theme::bytes(value, false);
        let mut facts = vec![
            reading(
                "details-cpu-time",
                label("details.cpuTime"),
                Col::CpuTime,
                cpu_time,
            ),
            reading(
                "details-cpu-user",
                column("cpuUserTime"),
                Col::CpuUserTime,
                cpu_time,
            ),
            reading(
                "details-cpu-kernel",
                column("cpuKernelTime"),
                Col::CpuKernelTime,
                cpu_time,
            ),
            reading(
                "details-context-switches",
                label("details.contextSwitches"),
                Col::ContextSwitches,
                theme::count,
            ),
            reading(
                "details-page-faults",
                column("pageFaults"),
                Col::PageFaults,
                theme::count,
            )
            .quiet(
                measured(Col::HardFaults)
                    .map(|count| tr!("details.hardFaults", value = theme::count(count))),
            ),
        ];
        facts.extend(self.details_disk_facts(members, true));
        for (id, field, total_col, ops_col) in [
            (
                "details-io-read",
                "ioRead",
                Col::IoReadTotal,
                Col::IoReadOpsTotal,
            ),
            (
                "details-io-write",
                "ioWrite",
                Col::IoWriteTotal,
                Col::IoWriteOpsTotal,
            ),
            (
                "details-io-other",
                "ioOther",
                Col::IoOtherTotal,
                Col::IoOtherOpsTotal,
            ),
        ] {
            facts.push(
                reading(id, column(field), total_col, transferred)
                    .quiet(measured(ops_col).map(|count| operations(count, false))),
            );
        }
        facts
    }

    /// Disk reads and writes, per second or since the start, each with its
    /// requests; a missing reading tells why in its hint.
    fn details_disk_facts(&self, members: &[&argus_core::ProcessRow], totals: bool) -> Vec<Fact> {
        use columns::ProcessColumn as Col;
        let measured = |col: Col| {
            members
                .iter()
                .filter_map(|m| col.process_metric(m))
                .reduce(|a, b| a + b)
        };
        // The counters these rows carry only on request have come.
        let requested = measured(Col::ContextSwitches).is_some();
        [
            (
                "diskRead",
                "diskReadTotal",
                Col::DiskRead,
                Col::DiskReadTotal,
                "diskReadOps",
                "diskReadOpsTotal",
                Col::DiskReadOps,
                Col::DiskReadOpsTotal,
            ),
            (
                "diskWrite",
                "diskWriteTotal",
                Col::DiskWrite,
                Col::DiskWriteTotal,
                "diskWriteOps",
                "diskWriteOpsTotal",
                Col::DiskWriteOps,
                Col::DiskWriteOpsTotal,
            ),
        ]
        .into_iter()
        .map(
            |(
                field,
                total_key,
                live_col,
                total_col,
                ops_key,
                total_ops_key,
                live_ops_col,
                total_ops_col,
            )| {
                let (bytes_key, bytes_col, count_col) = if totals {
                    (total_key, total_col, total_ops_col)
                } else {
                    (field, live_col, live_ops_col)
                };
                let _ = (ops_key, total_ops_key);
                let (text, tip, quiet) = match (measured(bytes_col), measured(count_col)) {
                    (Some(value), count) => {
                        let text = if totals {
                            theme::bytes(value, false)
                        } else {
                            byte_rate(value)
                        };
                        let tip = if count.is_none() && requested {
                            (self.disk_hint)(true)
                        } else {
                            title(bytes_key)
                        };
                        (text, tip, count.map(|count| operations(count, !totals)))
                    }
                    // Totals not sent yet for a row just selected: no reason to give.
                    (None, _) if totals && !requested => {
                        (label("format.missing"), title(bytes_key), None)
                    }
                    (None, _) => (label("format.missing"), (self.disk_hint)(false), None),
                };
                Fact::new(
                    column(field),
                    text,
                    Look::Hinted(format!("details-{bytes_key}"), tip),
                )
                .quiet(quiet)
            },
        )
        .collect()
    }
}

impl Desktop {
    /// The row's details as text, as the pane lists them ("Copy details").
    pub(in crate::frontend) fn details_text(&self, key: &str) -> Option<String> {
        if let Some(last) = self.exited_details(key) {
            return Some(last.text());
        }
        let picked = self.details_pick(key)?;
        self.picked_text(key, picked)
    }

    /// The details of a row the list shows, as `details_text` gives them
    /// for its key: rows picked together are copied without looking each
    /// one up in the list again.
    pub(in crate::frontend) fn row_details_text(&self, row: &Row) -> Option<String> {
        let picked = self.details_pick_row(row)?;
        self.picked_text(&row.key, picked)
    }

    /// The details of the row `key`, resolved as `picked`, as text.
    fn picked_text(&self, key: &str, picked: Picked<'_>) -> Option<String> {
        let process = picked.process?;
        let info = self.held.details.get(key);
        let sheet = self.details_sheet(key, &picked, info);
        let (head, extra) = Self::details_labels(process, &picked, self.hosted_labels(&picked));
        Some(sheet.text(&head, extra))
    }

    pub(super) fn hosted_labels(&self, picked: &Picked<'_>) -> Vec<String> {
        self.hosted_service_list(&picked.members)
            .into_iter()
            .map(|service| joined([service.display_name.clone(), service.name.clone()]))
            .collect()
    }

    pub(super) fn details_labels(
        process: &argus_core::ProcessRow,
        picked: &Picked<'_>,
        hosted: Vec<String>,
    ) -> ([String; 2], ExtraSections) {
        let name = process.name.to_string();
        let subtitle = if picked.group {
            joined([
                name,
                tr!("details.group.count", count = picked.members.len()),
            ])
        } else if let Some(role) = process
            .subprocess
            .as_deref()
            .filter(|s| s.work_units.is_empty())
            .and_then(|s| s.role)
            .and_then(model::subprocess_role_text)
        {
            joined([name, role])
        } else {
            name
        };
        let company = process.company.as_deref().unwrap_or_default().to_owned();
        let head = [model::title(process), joined([subtitle, company])];
        let mut sections = Vec::new();
        if !hosted.is_empty() {
            sections.push((tr!("details.services", count = hosted.len()), hosted));
        }
        if !picked.group
            && let Some(units) = process
                .subprocess
                .as_deref()
                .map(|s| s.work_units.as_slice())
                .filter(|u| !u.is_empty())
        {
            sections.push((
                tr!("details.tasks", count = units.len()),
                units.iter().map(|u| u.title.as_ref().to_owned()).collect(),
            ));
        }
        if picked.group {
            let mut members = picked.members.clone();
            members.sort_by_key(|m| m.pid);
            sections.push((
                tr!("details.group.members", count = members.len()),
                members
                    .iter()
                    .map(|member| {
                        joined([
                            model::subprocess_label(member).unwrap_or_default(),
                            format!("{} {}", label("processes.column.pid.label"), member.pid),
                            columns::ProcessColumn::Cpu
                                .process_metric(member)
                                .map(|v| format!("{}%", theme::cpu(v)))
                                .unwrap_or_default(),
                            columns::ProcessColumn::Mem
                                .process_metric(member)
                                .map(theme::memory)
                                .unwrap_or_default(),
                        ])
                    })
                    .collect(),
            ));
        }
        (head, sections)
    }

    /// The services hosted by these processes.
    pub(super) fn hosted_service_list(
        &self,
        members: &[&argus_core::ProcessRow],
    ) -> Vec<&argus_core::services::ServiceInfo> {
        let pids: HashSet<u32> = members.iter().map(|m| m.pid).collect();
        self.net_lists
            .services
            .as_deref()
            .into_iter()
            .flatten()
            .filter(|s| pids.contains(&s.pid))
            .map(|s| s.as_ref())
            .collect()
    }
}

impl Sheet {
    pub(super) fn freeze(&mut self, process: &argus_core::ProcessRow) {
        for fact in &mut self.process {
            match &mut fact.look {
                Look::Link(_) => fact.look = Look::Selectable("details-parent"),
                Look::Cores(cores) => cores.choose = None,
                _ => {}
            }
        }
        // Live CPU is above the sheet in a chart. A snapshot has no charts.
        let cpu = columns::ProcessColumn::Cpu
            .process_metric(process)
            .map(|v| format!("{}%", theme::cpu(v)))
            .unwrap_or_else(|| label("format.missing"));
        self.resources
            .insert(0, Fact::plain(label("common.resource.cpu"), cpu));
    }

    pub(super) fn text(self, head: &[String], extra: ExtraSections) -> String {
        let missing = label("format.missing");
        let lines = |facts: Vec<Fact>| {
            facts
                .into_iter()
                .filter(|fact| fact.text != missing)
                .map(|fact| {
                    tr!(
                        "details.copy.field",
                        name = &fact.label,
                        value = fact.copied()
                    )
                })
                .collect::<Vec<_>>()
        };
        let heading = |name: String| tr!("details.copy.heading", name = name);
        let mut sections = vec![
            (
                heading(label("details.section.process")),
                lines(self.process),
            ),
            (
                heading(label("details.section.resources")),
                lines(self.resources),
            ),
            (heading(label("details.section.totals")), lines(self.totals)),
        ];
        sections.extend(
            extra
                .into_iter()
                .map(|(name, values)| (heading(name), values)),
        );
        sections.push((heading(label("details.section.location")), self.paths));
        sections.push((
            heading(label("details.section.commandLine")),
            self.command_line.into_iter().collect(),
        ));
        sections.push((
            heading(label("details.section.version")),
            lines(self.version),
        ));
        sheet_text(head, &sections)
    }
}

#[cfg(test)]
mod tests {
    use super::{Cores, Fact, Look, Sheet, sheet_text};

    #[test]
    fn exit_retains_copyable_facts_but_no_live_targets_or_pending_checks() {
        let mut sheet = Sheet {
            process: vec![
                Fact::new(
                    "Parent".into(),
                    "Contoso (42)".into(),
                    Look::Link("42:1".into()),
                ),
                Fact::new(
                    "CPU set".into(),
                    "All".into(),
                    Look::Cores(Cores {
                        id: "sets",
                        strip: None,
                        choose: Some(serde_json::json!({"pid": 42})),
                    }),
                ),
            ],
            resources: vec![],
            totals: vec![],
            paths: vec!["C:/Contoso/Report.exe".into()],
            command_line: Some("Report.exe --output sample.csv".into()),
            version: vec![
                super::Formatter::signature_fact(
                    &argus_core::ProcessRow {
                        path: Some("C:/Contoso/Report.exe".into()),
                        ..Default::default()
                    },
                    None,
                    || false,
                )
                .unwrap(),
            ],
        };
        sheet.freeze(&argus_core::ProcessRow {
            cpu: 23.,
            ..Default::default()
        });
        assert!(matches!(sheet.process[0].look, Look::Selectable(_)));
        assert!(matches!(&sheet.process[1].look, Look::Cores(c) if c.choose.is_none()));
        assert!(sheet.resources[0].text.contains("23"));
        let copy = sheet.text(&["Report".into()], vec![]);
        for expected in [
            "Contoso (42)",
            "C:/Contoso/Report.exe",
            "Report.exe --output sample.csv",
        ] {
            assert!(copy.contains(expected));
        }
        assert!(!copy.contains(&super::label("details.signature.checking")));
    }

    fn lines(items: &[&str]) -> Vec<String> {
        items.iter().map(|item| (*item).to_owned()).collect()
    }

    #[test]
    fn sections_follow_the_heading_a_blank_line_apart() {
        let text = sheet_text(
            &lines(&["Title", "title.exe"]),
            &[
                ("[A]".into(), lines(&["a: 1", "b: 2"])),
                ("[Empty]".into(), Vec::new()),
                ("[B]".into(), lines(&["c"])),
            ],
        );
        assert_eq!(text, "Title\ntitle.exe\n\n[A]\na: 1\nb: 2\n\n[B]\nc");
    }

    #[test]
    fn empty_heading_lines_are_left_out() {
        let text = sheet_text(&lines(&["Title", ""]), &[("[A]".into(), lines(&["a"]))]);
        assert_eq!(text, "Title\n\n[A]\na");
        assert_eq!(sheet_text(&[], &[("[A]".into(), lines(&["a"]))]), "[A]\na");
    }
}
