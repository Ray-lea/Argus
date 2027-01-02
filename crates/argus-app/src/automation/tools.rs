//! The tools an AI client sees, and how their arguments become a `Query`.
//!
//! Descriptions and messages are written for the model, in English, like log
//! text: they are not interface text and do not go through `locales/`. The
//! tools carry no `title` (clients show it to the user) for the same reason.

use argus_core::inspector::Kind;
use serde::Deserialize;
use serde_json::{Map, Value, json};

use super::answers::inspect::{MAX_PATHS, check_paths};
use super::format::parse_time;
use super::protocol::{
    ConnectionFilter, HistorySort, MAX_KEYS, MAX_POINTS, ProcessField, ProcessMetric, ProcessSort,
    Query, SeriesMetrics,
};

const DAY_MS: i64 = 24 * 3600 * 1000;

struct Tool {
    name: &'static str,
    description: &'static str,
    /// Each argument: name, JSON Schema.
    arguments: fn() -> Vec<(&'static str, Value)>,
    required: &'static [&'static str],
}

fn time_argument(what: &str) -> Value {
    json!({
        "type": "string",
        "description": format!("{what}: ISO 8601 date and time, e.g. 2026-12-04T14:30:00+08:00. Without an offset it is the computer's local time; \"now\" is the current time."),
    })
}

fn limit_argument(default: usize, max: usize) -> Value {
    json!({
        "type": "integer",
        "minimum": 1,
        "maximum": max,
        "description": format!("How many to return; {default} when left out."),
    })
}

fn points_argument() -> Value {
    json!({
        "type": "integer",
        "minimum": 1,
        "maximum": MAX_POINTS,
        "description": "Most buckets to return; 60 when left out.",
    })
}

fn pid_argument(what: &str) -> Value {
    json!({"type": "integer", "minimum": 0, "description": what})
}

/// One of `choices`.
fn choice_argument<T>(choices: &[(&str, T)], what: &str) -> Value {
    json!({"type": "string", "enum": names(choices), "description": what})
}

/// Several of `choices`.
fn choices_argument<T>(choices: &[(&str, T)], what: &str) -> Value {
    json!({
        "type": "array",
        "items": {"type": "string", "enum": names(choices)},
        "minItems": 1,
        "maxItems": choices.len(),
        "description": what,
    })
}

fn names<'a, T>(choices: &[(&'a str, T)]) -> Vec<&'a str> {
    choices.iter().map(|(name, _)| *name).collect()
}

fn range_arguments() -> Vec<(&'static str, Value)> {
    vec![
        (
            "from",
            time_argument("Start of the range; 24 hours before `to` when left out"),
        ),
        ("to", time_argument("End of the range; now when left out")),
    ]
}

const TOOLS: &[Tool] = &[
    Tool {
        name: "get_overview",
        description: "Current state of this Windows computer as Argus measures it: CPU, memory, disks, network adapters with their addresses, GPUs, NPUs, batteries, process counts, suspected handle or process leaks, and the time range of recorded history. Call it first: it also gives the computer's current local time, which the history tools take times in.",
        arguments: Vec::new,
        required: &[],
    },
    Tool {
        name: "list_processes",
        description: "Running processes from Argus's latest sample, sorted by the use of one resource, highest first. CPU is percent of the whole machine; memory is the private working set. byName adds up the processes of each program (for example every chrome.exe); include adds each process's path, command line or account. null means not measured, as for a process that has just started, or not readable.",
        arguments: || {
            vec![
                (
                    "sortBy",
                    choice_argument(RESOURCES, "The resource to sort by; cpu when left out."),
                ),
                ("limit", limit_argument(15, 1000)),
                (
                    "nameContains",
                    json!({"type": "string", "description": "Only processes whose executable name or description contains this text, ignoring case."}),
                ),
                (
                    "commandLineContains",
                    json!({"type": "string", "description": "Only processes whose command line contains this text, ignoring case."}),
                ),
                (
                    "byName",
                    json!({"type": "boolean", "description": "One row per executable name, adding up its processes; false when left out."}),
                ),
                (
                    "include",
                    choices_argument(
                        PROCESS_FIELDS,
                        "What to tell of each process besides; not with byName.",
                    ),
                ),
            ]
        },
        required: &[],
    },
    Tool {
        name: "get_process",
        description: "Details of one running process by its PID: path, command line, account, publisher, version and digital signature, parent and children, titles of its taskbar windows, integrity level, priorities and the logical processors it is kept to, CPU, memory, disk, network, GPU and NPU use, threads, handles, and whether it is elevated, suspended or in efficiency mode. null means not known or not measured, as for a process that has just started.",
        arguments: || {
            vec![(
                "pid",
                pid_argument("Process ID, as list_processes gives it."),
            )]
        },
        required: &["pid"],
    },
    Tool {
        name: "inspect_process",
        description: "What one running process holds: its handles (with a count of each type, which shows what a handle leak is made of), open files, loaded modules (DLLs), or threads with their state, wait reason and CPU time. Without administrator rights or the Argus privileged service, Windows refuses this for processes of other accounts and elevated ones.",
        arguments: || {
            vec![
                (
                    "pid",
                    pid_argument("Process ID, as list_processes gives it."),
                ),
                ("what", choice_argument(INSPECTIONS, "What to list.")),
                (
                    "contains",
                    json!({"type": "string", "description": "Only entries whose path, name or type contains this text, ignoring case."}),
                ),
                ("limit", limit_argument(100, 5000)),
            ]
        },
        required: &["pid", "what"],
    },
    Tool {
        name: "find_file_users",
        description: "The running processes that hold files open, for example to find what keeps a file from being deleted. A folder stands for the files in it. The list can be incomplete where processes cannot be read, which it then says.",
        arguments: || {
            vec![(
                "paths",
                json!({"type": "array", "items": {"type": "string"}, "minItems": 1, "maxItems": MAX_PATHS, "description": "Full paths of files or folders, e.g. C:\\Data\\report.docx."}),
            )]
        },
        required: &["paths"],
    },
    Tool {
        name: "list_connections",
        description: "TCP connections, listening TCP ports and UDP endpoints with their addresses and the process each belongs to, for example to find what listens on a port. tcpStates counts those matched by state.",
        arguments: || {
            vec![
                (
                    "pid",
                    pid_argument("Only connections of this process; all when left out."),
                ),
                (
                    "nameContains",
                    json!({"type": "string", "description": "Only connections of processes whose executable name contains this text, ignoring case."}),
                ),
                (
                    "port",
                    json!({"type": "integer", "minimum": 0, "maximum": 65535, "description": "Only connections with this port at either end."}),
                ),
                (
                    "state",
                    choice_argument(
                        TCP_STATES,
                        "Only TCP connections in this state; listen gives the ports open for connections.",
                    ),
                ),
                ("limit", limit_argument(100, 5000)),
            ]
        },
        required: &[],
    },
    Tool {
        name: "list_history_metrics",
        description: "The metrics Argus recorded in its history over a time range, with the keys get_history_series takes and their units.",
        arguments: range_arguments,
        required: &[],
    },
    Tool {
        name: "get_history_series",
        description: "Supply either `keys` for up to 32 metrics or `adapter` for one network adapter's receive and send rates. Returns means and maxima over at most `points` buckets and periods with no recordings. list_history_metrics gives the keys and adapter labels.",
        arguments: || {
            let mut arguments = vec![
                (
                    "keys",
                    json!({"type": "array", "items": {"type": "string"}, "minItems": 1, "maxItems": MAX_KEYS, "description": "Metric keys from list_history_metrics."}),
                ),
                (
                    "adapter",
                    json!({"type": "string", "minLength": 1, "description": "Exact network adapter label for this time range, e.g. Wi-Fi. Use keys if the label is ambiguous or only one direction was recorded."}),
                ),
                ("points", points_argument()),
            ];
            arguments.extend(range_arguments());
            arguments
        },
        required: &[],
    },
    Tool {
        name: "find_history_events",
        description: "Periods in the recorded history of high CPU, memory, GPU, NPU, disk or network use or high CPU temperature, newest first, each with its peak and the program that used the most; also the periods with nothing recorded.",
        arguments: || {
            let mut arguments = range_arguments();
            arguments.push(("limit", limit_argument(20, 500)));
            arguments
        },
        required: &[],
    },
    Tool {
        name: "get_history_processes",
        description: "Processes over a recorded time range, ranked by average or peak CPU, peak memory, disk or network totals, or average GPU or NPU use.",
        arguments: || {
            let mut arguments = range_arguments();
            arguments.push((
                "sortBy",
                choice_argument(RANKINGS, "The ranking; cpu (average) when left out."),
            ));
            arguments.push(("limit", limit_argument(15, 500)));
            arguments
        },
        required: &[],
    },
    Tool {
        name: "get_process_history",
        description: "How one process's CPU, memory, disk, network, GPU or NPU use changed over a recorded time range, for example whether its memory keeps growing. Takes the PID from list_processes or get_history_processes, also of a process that has ended. A PID that Windows used again gives one entry for each process.",
        arguments: || {
            let mut arguments = vec![
                ("pid", pid_argument("Process ID.")),
                (
                    "metrics",
                    choices_argument(RESOURCES, "What to follow; cpu and memory when left out."),
                ),
                ("points", points_argument()),
            ];
            arguments.extend(range_arguments());
            arguments
        },
        required: &["pid"],
    },
    Tool {
        name: "get_history_moment",
        description: "What Argus recorded at one moment: the system's readings and the processes using the most CPU then.",
        arguments: || {
            vec![
                ("at", time_argument("The moment")),
                ("limit", limit_argument(15, 500)),
            ]
        },
        required: &["at"],
    },
    Tool {
        name: "list_services",
        description: "Windows services with their state, start type and process ID; details adds what each runs, its account and description, and whether it accepts being stopped.",
        arguments: || {
            vec![
                (
                    "state",
                    json!({"type": "string", "enum": ["running", "stopped", "all"], "description": "Which services; all when left out."}),
                ),
                (
                    "nameContains",
                    json!({"type": "string", "description": "Only services whose name or display name contains this text, ignoring case."}),
                ),
                (
                    "details",
                    json!({"type": "boolean", "description": "With each service's command, account and description; false when left out."}),
                ),
                ("limit", limit_argument(50, 1000)),
            ]
        },
        required: &[],
    },
    Tool {
        name: "list_startup_items",
        description: "Programs set to start at sign-in or boot, and scheduled tasks that run at set times: the command each runs, whether it is enabled, what starts a scheduled task (triggers: boot, logon, time, daily, weekly, monthly), and whether changing it requires administrator rights (needsAdmin).",
        arguments: Vec::new,
        required: &[],
    },
    Tool {
        name: "get_hardware",
        description: "What the computer is made of and its sensor readings: mainboard and BIOS version, fans and voltages; processor model, caches, clocks, temperatures, power and what limits it now; memory modules, speed and timings; GPUs, NPUs and batteries with their condition.",
        arguments: Vec::new,
        required: &[],
    },
    Tool {
        name: "get_disk_health",
        description: "One disk's identity, link and health: remaining life, data written, power-on hours, temperature, errors and the SMART attributes or NVMe health log. It is read from the drive when asked, which can take seconds; ask only when the user's question is about the disk.",
        arguments: || {
            vec![(
                "disk",
                json!({"type": "integer", "minimum": 0, "description": "The disk's index, as get_overview gives it."}),
            )]
        },
        required: &["disk"],
    },
    Tool {
        name: "list_rules",
        description: "The user's rules in Argus that set a program's priorities, efficiency mode or cores whenever it starts, and what each has done. They explain priorities or cores the program did not choose itself.",
        arguments: Vec::new,
        required: &[],
    },
];

/// The `tools/list` result.
pub fn list() -> Value {
    let tools: Vec<Value> = TOOLS
        .iter()
        .map(|tool| {
            let properties: Map<String, Value> = (tool.arguments)()
                .into_iter()
                .map(|(name, schema)| (name.to_owned(), schema))
                .collect();
            // Plain object schemas only: some clients' function calling accepts
            // no type lists or conditionals and then drops every tool. `query`
            // takes a null argument as left out and enforces `keys` xor `adapter`.
            json!({
                "name": tool.name,
                "description": tool.description,
                "inputSchema": {
                    "type": "object",
                    "properties": properties,
                    "required": tool.required,
                    "additionalProperties": false,
                },
                "annotations": {
                    "readOnlyHint": true,
                    "destructiveHint": false,
                    "idempotentHint": true,
                    "openWorldHint": false,
                },
            })
        })
        .collect();
    json!({ "tools": tools })
}

#[derive(Debug, PartialEq)]
pub enum CallError {
    /// No such tool: a protocol error.
    Unknown,
    /// The arguments are wrong: told to the model as the tool's result.
    Arguments(String),
}

const PROCESS_FIELDS: &[(&str, ProcessField)] = &[
    ("path", ProcessField::Path),
    ("commandLine", ProcessField::CommandLine),
    ("account", ProcessField::Account),
];

const INSPECTIONS: &[(&str, Kind)] = &[
    (Kind::Handles.key(), Kind::Handles),
    (Kind::Files.key(), Kind::Files),
    (Kind::Modules.key(), Kind::Modules),
    (Kind::Threads.key(), Kind::Threads),
];

/// TCP states by the names connections carry.
const TCP_STATES: &[(&str, &str)] = &[
    ("listen", "listen"),
    ("established", "established"),
    ("synSent", "synSent"),
    ("synReceived", "synReceived"),
    ("finWait1", "finWait1"),
    ("finWait2", "finWait2"),
    ("closeWait", "closeWait"),
    ("closing", "closing"),
    ("lastAck", "lastAck"),
    ("timeWait", "timeWait"),
    ("closed", "closed"),
];

/// What the processes of a time range are ranked by.
const RANKINGS: &[(&str, HistorySort)] = &[
    ("cpu", HistorySort::Cpu),
    ("cpuPeak", HistorySort::CpuPeak),
    ("memory", HistorySort::Memory),
    ("disk", HistorySort::Disk),
    ("network", HistorySort::Network),
    ("gpu", HistorySort::Gpu),
    ("npu", HistorySort::Npu),
];

/// What processes are sorted by, and what one is followed by.
const RESOURCES: &[(&str, ProcessSort)] = &[
    ("cpu", ProcessSort::Cpu),
    ("memory", ProcessSort::Memory),
    ("disk", ProcessSort::Disk),
    ("network", ProcessSort::Network),
    ("gpu", ProcessSort::Gpu),
    ("npu", ProcessSort::Npu),
];

/// The query a tool call asks. `now` is Unix milliseconds; `offset_at`
/// gives local time's offset from UTC in seconds at a moment.
pub fn query(
    name: &str,
    arguments: &Value,
    now: i64,
    offset_at: &dyn Fn(i64) -> i32,
) -> Result<Query, CallError> {
    let tool = TOOLS
        .iter()
        .find(|t| t.name == name)
        .ok_or(CallError::Unknown)?;
    let empty = Map::new();
    let given = match arguments {
        Value::Object(map) => map,
        Value::Null => &empty,
        _ => return Err(bad("The arguments are a JSON object.")),
    };
    let known: Vec<&str> = (tool.arguments)().into_iter().map(|(n, _)| n).collect();
    if let Some(unknown) = given.keys().find(|k| !known.contains(&k.as_str())) {
        return Err(bad(format!(
            "{name} takes no argument `{unknown}`; it takes {}.",
            if known.is_empty() {
                "none".to_owned()
            } else {
                known.join(", ")
            }
        )));
    }
    for required in tool.required {
        if given.get(*required).is_none_or(Value::is_null) {
            return Err(bad(format!("`{required}` is required.")));
        }
    }
    let args = Args {
        given,
        now,
        offset_at,
    };
    Ok(match name {
        "get_overview" => Query::Overview,
        "list_processes" => {
            let by_name = args.flag("byName")?;
            let include = args.choices("include", &[], PROCESS_FIELDS)?;
            if by_name && !include.is_empty() {
                return Err(bad(
                    "`include` is told of single processes: leave out `byName`.",
                ));
            }
            Query::Processes {
                sort: args.choice("sortBy", ProcessSort::Cpu, RESOURCES)?,
                limit: args.limit(15, 1000)?,
                name: args.text("nameContains")?,
                command_line: args.text("commandLineContains")?,
                by_name,
                include,
            }
        }
        "get_process" => Query::Process { pid: args.pid()? },
        "inspect_process" => Query::Inspect {
            pid: args.pid()?,
            what: args.choice("what", Kind::Handles, INSPECTIONS)?,
            name: args.text("contains")?,
            limit: args.limit(100, 5000)?,
        },
        "find_file_users" => {
            let paths = args.list("paths", "file or folder paths")?;
            check_paths(&paths).map_err(bad)?;
            Query::FileUsers { paths }
        }
        "list_connections" => Query::Connections {
            filter: ConnectionFilter {
                pid: args.whole("pid", "a process ID")?,
                name: args.text("nameContains")?,
                port: args.whole("port", "a port, 0 to 65535")?,
                state: args
                    .get("state")
                    .map(|_| args.choice("state", "", TCP_STATES))
                    .transpose()?
                    .map(str::to_owned),
            },
            limit: args.limit(100, 5000)?,
        },
        "list_history_metrics" => {
            let (from, to) = args.range()?;
            Query::HistoryMetrics { from, to }
        }
        "get_history_series" => {
            let (from, to) = args.range()?;
            // A null argument counts as absent, as for every other tool.
            let metrics = match (args.get("keys"), args.get("adapter")) {
                (Some(_), None) => SeriesMetrics::Keys(args.list("keys", "metric keys")?),
                (None, Some(Value::String(name))) => SeriesMetrics::Adapter(name.clone()),
                (None, Some(_)) => return Err(bad("`adapter` is a network adapter name.")),
                _ => return Err(bad("Provide exactly one of `keys` or `adapter`.")),
            };
            metrics.validate().map_err(bad)?;
            Query::HistorySeries {
                metrics,
                from,
                to,
                points: args.count("points", 60, MAX_POINTS)?,
            }
        }
        "find_history_events" => {
            let (from, to) = args.range()?;
            Query::HistoryEvents {
                from,
                to,
                limit: args.limit(20, 500)?,
            }
        }
        "get_history_processes" => {
            let (from, to) = args.range()?;
            Query::HistoryProcesses {
                from,
                to,
                sort: args.choice("sortBy", HistorySort::Cpu, RANKINGS)?,
                limit: args.limit(15, 500)?,
            }
        }
        "get_process_history" => {
            let (from, to) = args.range()?;
            Query::ProcessHistory {
                pid: args.pid()?,
                metrics: args.choices(
                    "metrics",
                    &[ProcessMetric::Cpu, ProcessMetric::Memory],
                    RESOURCES,
                )?,
                from,
                to,
                points: args.count("points", 60, MAX_POINTS)?,
            }
        }
        "get_history_moment" => Query::HistoryMoment {
            at: args.time("at")?.unwrap_or(now),
            limit: args.limit(15, 500)?,
        },
        "list_services" => Query::Services {
            state: match args.text("state")?.as_deref() {
                None | Some("all") => None,
                Some(state @ ("running" | "stopped")) => Some(state.to_owned()),
                Some(_) => return Err(bad("`state` is running, stopped or all.")),
            },
            name: args.text("nameContains")?,
            details: args.flag("details")?,
            limit: args.limit(50, 1000)?,
        },
        "list_startup_items" => Query::Startup,
        "get_hardware" => Query::Hardware,
        "get_disk_health" => Query::DiskHealth {
            index: args
                .whole("disk", "a disk's index")?
                .ok_or_else(|| bad("`disk` is required."))?,
        },
        "list_rules" => Query::Rules,
        _ => return Err(CallError::Unknown),
    })
}

fn bad(message: impl Into<String>) -> CallError {
    CallError::Arguments(message.into())
}

/// The one of `choices` that `text` names, ignoring case.
fn chosen<T: Copy>(name: &str, text: &str, choices: &[(&str, T)]) -> Result<T, CallError> {
    choices
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case(text))
        .map(|(_, value)| *value)
        .ok_or_else(|| bad(format!("`{name}` is one of {}.", names(choices).join(", "))))
}

struct Args<'a> {
    given: &'a Map<String, Value>,
    now: i64,
    offset_at: &'a dyn Fn(i64) -> i32,
}

impl Args<'_> {
    fn get(&self, name: &str) -> Option<&Value> {
        self.given.get(name).filter(|v| !v.is_null())
    }

    fn text(&self, name: &str) -> Result<Option<String>, CallError> {
        match self.get(name) {
            None => Ok(None),
            Some(Value::String(text)) => Ok(Some(text.clone())),
            Some(_) => Err(bad(format!("`{name}` is text."))),
        }
    }

    fn flag(&self, name: &str) -> Result<bool, CallError> {
        match self.get(name) {
            None => Ok(false),
            Some(Value::Bool(on)) => Ok(*on),
            Some(_) => Err(bad(format!("`{name}` is true or false."))),
        }
    }

    fn integer(&self, name: &str) -> Result<Option<i64>, CallError> {
        match self.get(name) {
            None => Ok(None),
            Some(value) => value
                .as_i64()
                .or_else(|| value.as_f64().filter(|v| v.fract() == 0.).map(|v| v as i64))
                .map(Some)
                .ok_or_else(|| bad(format!("`{name}` is a whole number."))),
        }
    }

    /// A whole number of a type that holds every one `what` can be.
    fn whole<T: TryFrom<i64>>(&self, name: &str, what: &str) -> Result<Option<T>, CallError> {
        self.integer(name)?
            .map(|n| T::try_from(n).map_err(|_| bad(format!("`{name}` is {what}."))))
            .transpose()
    }

    fn pid(&self) -> Result<u32, CallError> {
        self.whole("pid", "a process ID")?
            .ok_or_else(|| bad("`pid` is a process ID."))
    }

    fn list(&self, name: &str, what: &str) -> Result<Vec<String>, CallError> {
        Vec::deserialize(self.get(name).unwrap_or(&Value::Null))
            .map_err(|_| bad(format!("`{name}` is a list of {what}.")))
    }

    fn count(&self, name: &str, default: usize, max: usize) -> Result<usize, CallError> {
        match self.integer(name)? {
            None => Ok(default),
            Some(n) if n >= 1 && n as usize <= max => Ok(n as usize),
            Some(_) => Err(bad(format!("`{name}` is 1 to {max}."))),
        }
    }

    fn limit(&self, default: usize, max: usize) -> Result<usize, CallError> {
        self.count("limit", default, max)
    }

    fn choice<T: Copy>(
        &self,
        name: &str,
        default: T,
        choices: &[(&str, T)],
    ) -> Result<T, CallError> {
        match self.text(name)? {
            None => Ok(default),
            Some(text) => chosen(name, &text, choices),
        }
    }

    /// A list of `choices`, each once.
    fn choices<T: Copy + PartialEq>(
        &self,
        name: &str,
        default: &[T],
        choices: &[(&str, T)],
    ) -> Result<Vec<T>, CallError> {
        if self.get(name).is_none() {
            return Ok(default.to_vec());
        }
        let mut list = Vec::new();
        for text in self.list(name, "names")? {
            let value = chosen(name, &text, choices)?;
            if !list.contains(&value) {
                list.push(value);
            }
        }
        Ok(list)
    }

    fn time(&self, name: &str) -> Result<Option<i64>, CallError> {
        match self.text(name)? {
            None => Ok(None),
            Some(text) => parse_time(&text, self.now, self.offset_at)
                .map(Some)
                .ok_or_else(|| {
                    bad(format!(
                        "`{name}` is not a time: {text:?}. Write ISO 8601, e.g. 2026-12-04T14:30:00+08:00."
                    ))
                }),
        }
    }

    fn range(&self) -> Result<(i64, i64), CallError> {
        let to = self.time("to")?.unwrap_or(self.now);
        let from = self.time("from")?.unwrap_or(to - DAY_MS);
        if from >= to {
            return Err(bad("`from` must be before `to`."));
        }
        Ok((from, to))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_796_365_925_000;

    fn ask(name: &str, arguments: Value) -> Result<Query, CallError> {
        query(name, &arguments, NOW, &|_| 8 * 3600)
    }

    #[test]
    fn every_tool_is_read_only_and_its_schema_names_its_arguments() {
        let listed = list();
        let tools = listed["tools"].as_array().unwrap();
        assert_eq!(tools.len(), TOOLS.len());
        for tool in tools {
            assert_eq!(tool["annotations"]["readOnlyHint"], true);
            assert_eq!(tool["annotations"]["destructiveHint"], false);
            assert_eq!(tool["inputSchema"]["type"], "object");
            for required in tool["inputSchema"]["required"].as_array().unwrap() {
                let required = required.as_str().unwrap();
                assert!(
                    tool["inputSchema"]["properties"].get(required).is_some(),
                    "{required}"
                );
            }
            // Model-facing only: no title a client would show.
            assert!(tool.get("title").is_none());
        }
    }

    #[test]
    fn every_tool_is_answered_with_its_defaults() {
        for tool in TOOLS {
            let arguments = match tool.name {
                "get_process" | "get_process_history" => json!({"pid": 4}),
                "inspect_process" => json!({"pid": 4, "what": "files"}),
                "find_file_users" => json!({"paths": [r"C:\Data\report.docx"]}),
                "get_disk_health" => json!({"disk": 0}),
                "get_history_series" => json!({"keys": ["cpu"]}),
                "get_history_moment" => json!({"at": "now"}),
                _ => json!({}),
            };
            assert!(ask(tool.name, arguments).is_ok(), "{}", tool.name);
        }
    }

    #[test]
    fn arguments_are_read_into_the_query() {
        assert_eq!(
            ask(
                "list_processes",
                json!({"sortBy": "memory", "limit": 5, "nameContains": "chrome", "byName": true})
            ),
            Ok(Query::Processes {
                sort: ProcessSort::Memory,
                limit: 5,
                name: Some("chrome".into()),
                command_line: None,
                by_name: true,
                include: vec![],
            })
        );
        assert_eq!(
            ask(
                "list_processes",
                json!({"commandLineContains": "server.js", "include": ["commandline", "path"]})
            ),
            Ok(Query::Processes {
                sort: ProcessSort::Cpu,
                limit: 15,
                name: None,
                command_line: Some("server.js".into()),
                by_name: false,
                include: vec![ProcessField::CommandLine, ProcessField::Path],
            })
        );
        assert_eq!(
            ask(
                "list_connections",
                json!({"port": 443, "state": "Established", "pid": null})
            ),
            Ok(Query::Connections {
                filter: ConnectionFilter {
                    port: Some(443),
                    state: Some("established".into()),
                    ..Default::default()
                },
                limit: 100,
            })
        );
        assert_eq!(
            ask(
                "inspect_process",
                json!({"pid": 8, "what": "threads", "contains": "pool"})
            ),
            Ok(Query::Inspect {
                pid: 8,
                what: Kind::Threads,
                name: Some("pool".into()),
                limit: 100,
            })
        );
        assert_eq!(
            ask("find_history_events", json!({})),
            Ok(Query::HistoryEvents {
                from: NOW - DAY_MS,
                to: NOW,
                limit: 20
            })
        );
        assert_eq!(
            ask(
                "get_history_processes",
                json!({"from": "2026-12-04T13:32:05+08:00", "to": "2026-12-04T14:32:05", "sortBy": "cpuPeak"})
            ),
            Ok(Query::HistoryProcesses {
                from: NOW - 3_600_000,
                to: NOW,
                sort: HistorySort::CpuPeak,
                limit: 15
            })
        );
        assert_eq!(
            ask(
                "get_history_series",
                json!({"keys": ["cpu", "mem"], "points": 30})
            ),
            Ok(Query::HistorySeries {
                metrics: SeriesMetrics::Keys(vec!["cpu".into(), "mem".into()]),
                from: NOW - DAY_MS,
                to: NOW,
                points: 30
            })
        );
        for (metrics, expected) in [
            (json!(null), vec![ProcessMetric::Cpu, ProcessMetric::Memory]),
            (
                json!(["Disk", "cpu", "disk"]),
                vec![ProcessMetric::Disk, ProcessMetric::Cpu],
            ),
        ] {
            assert_eq!(
                ask(
                    "get_process_history",
                    json!({"pid": 8, "metrics": metrics, "points": 30})
                ),
                Ok(Query::ProcessHistory {
                    pid: 8,
                    metrics: expected,
                    from: NOW - DAY_MS,
                    to: NOW,
                    points: 30
                })
            );
        }
        // Clients that fill unset optional arguments with null are answered
        // as if they had left them out.
        assert_eq!(
            ask(
                "get_history_series",
                json!({"keys": ["cpu"], "adapter": null})
            ),
            Ok(Query::HistorySeries {
                metrics: SeriesMetrics::Keys(vec!["cpu".into()]),
                from: NOW - DAY_MS,
                to: NOW,
                points: 60
            })
        );
        assert_eq!(
            ask(
                "get_history_series",
                json!({"keys": null, "adapter": "Wi-Fi"})
            ),
            Ok(Query::HistorySeries {
                metrics: SeriesMetrics::Adapter("Wi-Fi".into()),
                from: NOW - DAY_MS,
                to: NOW,
                points: 60
            })
        );
    }

    #[test]
    fn wrong_arguments_are_told_to_the_model() {
        for (name, arguments) in [
            ("list_processes", json!({"sort": "cpu"})),
            ("list_processes", json!({"sortBy": "temperature"})),
            ("list_processes", json!({"limit": 0})),
            ("list_processes", json!({"limit": 1001})),
            ("list_processes", json!({"include": ["environment"]})),
            (
                "list_processes",
                json!({"byName": true, "include": ["path"]}),
            ),
            ("inspect_process", json!({"pid": 4})),
            ("inspect_process", json!({"pid": 4, "what": "memory"})),
            ("find_file_users", json!({"paths": []})),
            ("find_file_users", json!({"paths": "C:\\Data"})),
            ("find_file_users", json!({"paths": ["report.docx"]})),
            ("find_file_users", json!({"paths": [r"\\.\PhysicalDrive0"]})),
            (
                "find_file_users",
                json!({"paths": [r"\\192.0.2.10\share\report.docx"]}),
            ),
            ("find_file_users", json!({"paths": vec!["C:\\Data"; 21]})),
            ("list_connections", json!({"port": 65536})),
            ("list_connections", json!({"state": "open"})),
            ("get_disk_health", json!({})),
            ("get_disk_health", json!({"disk": -1})),
            ("get_process", json!({})),
            ("get_process", json!({"pid": -1})),
            ("get_process_history", json!({})),
            (
                "get_process_history",
                json!({"pid": 4, "metrics": ["temperature"]}),
            ),
            ("get_process_history", json!({"pid": 4, "points": 2001})),
            ("get_history_series", json!({"keys": []})),
            ("get_history_series", json!({})),
            ("get_history_series", json!({"keys": null, "adapter": null})),
            ("get_history_series", json!({"adapter": "  "})),
            ("get_history_series", json!({"adapter": 3})),
            (
                "get_history_series",
                json!({"adapter": "Wi-Fi", "keys": ["cpu"]}),
            ),
            (
                "get_history_series",
                json!({"adapter": "Wi-Fi", "points": 2001}),
            ),
            ("get_history_series", json!({"keys": vec!["cpu"; 33]})),
            ("find_history_events", json!({"from": "yesterday"})),
            (
                "find_history_events",
                json!({"from": "2026-12-05T00:00:00Z", "to": "2026-12-04T00:00:00Z"}),
            ),
            ("list_services", json!({"state": "paused"})),
            ("get_overview", json!([1])),
        ] {
            assert!(
                matches!(ask(name, arguments.clone()), Err(CallError::Arguments(_))),
                "{name} {arguments}"
            );
        }
        assert_eq!(
            ask("kill_process", json!({"pid": 4})),
            Err(CallError::Unknown)
        );
    }
}
