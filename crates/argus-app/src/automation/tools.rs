//! The tools an AI client sees, and how their arguments become a `Query`.
//!
//! Descriptions and messages are written for the model, in English, like log
//! text: they are not interface text and do not go through `locales/`. The
//! tools carry no `title` (clients show it to the user) for the same reason.

use serde::Deserialize;
use serde_json::{Map, Value, json};

use super::format::parse_time;
use super::protocol::{HistorySort, ProcessSort, Query, SeriesMetrics};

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
        description: "Current state of this Windows computer as Argus measures it: CPU, memory, disks, network adapters, GPUs, batteries, process counts, suspected handle or process leaks, and the time range of recorded history. Call it first: it also gives the computer's current local time, which the history tools take times in.",
        arguments: Vec::new,
        required: &[],
    },
    Tool {
        name: "list_processes",
        description: "Running processes from Argus's latest sample, sorted by the use of one resource, highest first. CPU is percent of the whole machine; memory is the private working set. byName adds up the processes of each program (for example every chrome.exe).",
        arguments: || {
            vec![
                (
                    "sortBy",
                    json!({"type": "string", "enum": ["cpu", "memory", "disk", "network", "gpu"], "description": "The resource to sort by; cpu when left out."}),
                ),
                ("limit", limit_argument(15, 100)),
                (
                    "nameContains",
                    json!({"type": "string", "description": "Only processes whose executable name or description contains this text, ignoring case."}),
                ),
                (
                    "byName",
                    json!({"type": "boolean", "description": "One row per executable name, adding up its processes; false when left out."}),
                ),
            ]
        },
        required: &[],
    },
    Tool {
        name: "get_process",
        description: "Details of one running process by its PID: path, publisher, version and digital signature, parent and children, titles of its taskbar windows, CPU, memory, disk, network and GPU use, threads, handles, and whether it is elevated, suspended or in efficiency mode.",
        arguments: || {
            vec![(
                "pid",
                json!({"type": "integer", "minimum": 0, "description": "Process ID, as list_processes gives it."}),
            )]
        },
        required: &["pid"],
    },
    Tool {
        name: "list_history_metrics",
        description: "The metrics Argus recorded in its history over a time range, with the keys get_history_series takes and their units.",
        arguments: range_arguments,
        required: &[],
    },
    Tool {
        name: "get_history_series",
        description: "Supply either `keys` for up to eight metrics or `adapter` for one network adapter's receive and send rates. Returns means and maxima over at most `points` buckets and periods with no recordings. list_history_metrics gives the keys and adapter labels.",
        arguments: || {
            let mut arguments = vec![
                (
                    "keys",
                    json!({"type": "array", "items": {"type": "string"}, "minItems": 1, "maxItems": 8, "description": "Metric keys from list_history_metrics."}),
                ),
                (
                    "adapter",
                    json!({"type": "string", "minLength": 1, "description": "Exact network adapter label for this time range, e.g. Wi-Fi. Use keys if the label is ambiguous or only one direction was recorded."}),
                ),
                (
                    "points",
                    json!({"type": "integer", "minimum": 1, "maximum": 200, "description": "Most buckets to return; 60 when left out."}),
                ),
            ];
            arguments.extend(range_arguments());
            arguments
        },
        required: &[],
    },
    Tool {
        name: "find_history_events",
        description: "Periods in the recorded history of high CPU, memory, GPU, disk or network use or high CPU temperature, newest first, each with its peak and the program that used the most; also the periods with nothing recorded.",
        arguments: || {
            let mut arguments = range_arguments();
            arguments.push(("limit", limit_argument(20, 50)));
            arguments
        },
        required: &[],
    },
    Tool {
        name: "get_history_processes",
        description: "Processes over a recorded time range, ranked by average or peak CPU, peak memory, disk or network totals, or average GPU.",
        arguments: || {
            let mut arguments = range_arguments();
            arguments.push((
                "sortBy",
                json!({"type": "string", "enum": ["cpu", "cpuPeak", "memory", "disk", "network", "gpu"], "description": "The ranking; cpu (average) when left out."}),
            ));
            arguments.push(("limit", limit_argument(15, 100)));
            arguments
        },
        required: &[],
    },
    Tool {
        name: "get_history_moment",
        description: "What Argus recorded at one moment: the system's readings and the processes using the most CPU then.",
        arguments: || {
            vec![
                ("at", time_argument("The moment")),
                ("limit", limit_argument(15, 100)),
            ]
        },
        required: &["at"],
    },
    Tool {
        name: "list_services",
        description: "Windows services with their state, start type and process ID.",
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
                ("limit", limit_argument(50, 300)),
            ]
        },
        required: &[],
    },
    Tool {
        name: "list_tasks",
        description: "Task timelines defined in Argus, with phases, process instances, CPU, memory, disk, network and GPU totals, and measured versus estimated energy. Read-only; does not start, attach to, end or delete tasks.",
        arguments: Vec::new,
        required: &[],
    },
    Tool {
        name: "list_startup_items",
        description: "Programs set to start at sign-in or boot, and scheduled tasks that run at set times: whether each is enabled, what starts a scheduled task (triggers: boot, logon, time, daily, weekly, monthly), and whether changing it requires administrator rights (needsAdmin).",
        arguments: Vec::new,
        required: &[],
    },
    Tool {
        name: "get_hardware",
        description: "Detailed hardware readings from the hardware center: CPU identity, cache and features, memory slots, timings and temperatures, power, fan and board sensor readings, disks, GPUs, NPUs, network adapters and batteries. Omits serial numbers, SMART data, MAC and IP addresses. Does not run the hardware self-check or its interactive tests.",
        arguments: Vec::new,
        required: &[],
    },
    Tool {
        name: "list_devices",
        description: "Devices from the device manager, with status, problem code and driver metadata. Set details to include resources, power wake state and recent device events. Omits device instance IDs, hardware IDs, location paths and property lists. Read-only; does not enable, disable, remove, rescan or update drivers.",
        arguments: || {
            vec![
                (
                    "class",
                    json!({"type": "string", "description": "Only devices of this system class, e.g. Display, Net or USB."}),
                ),
                (
                    "state",
                    json!({"type": "string", "enum": ["present", "disabled", "problem", "notPresent", "all"], "description": "Which device states; all when left out."}),
                ),
                (
                    "nameContains",
                    json!({"type": "string", "description": "Only devices whose name or description contains this text, ignoring case."}),
                ),
                (
                    "includeHidden",
                    json!({"type": "boolean", "description": "Also list devices that are not currently present; false when left out."}),
                ),
                (
                    "details",
                    json!({"type": "boolean", "description": "Include resources, power wake state and recent events; false when left out."}),
                ),
                ("limit", limit_argument(50, 200)),
            ]
        },
        required: &[],
    },
    Tool {
        name: "list_installed_apps",
        description: "Programs registered as installed in Windows, with version, publisher, estimated size and install date. Omits uninstall commands and registry keys. Read-only; does not uninstall anything.",
        arguments: || {
            vec![
                (
                    "nameContains",
                    json!({"type": "string", "description": "Only programs whose name or publisher contains this text, ignoring case."}),
                ),
                ("limit", limit_argument(50, 300)),
            ]
        },
        required: &[],
    },
    Tool {
        name: "list_driver_packages",
        description: "Third-party driver packages installed on this computer (oemN.inf), with provider, class, version, date, catalog signer and size. Read-only; does not install, roll back or search Windows Update for drivers.",
        arguments: Vec::new,
        required: &[],
    },
    Tool {
        name: "list_cleanup_categories",
        description: "Scans the whitelisted temporary-file and usage-trace categories of the hardware center and reports their sizes, item counts, risk and whether cleaning needs administrator rights. Read-only; deletes nothing.",
        arguments: Vec::new,
        required: &[],
    },
    Tool {
        name: "get_task_series",
        description: "Recorded resource curves for the task timeline over a time range: the whole machine and task samples (CPU, memory, GPU, disk, network, power, temperatures), optionally one task's process curves. Points are thinned to the requested count. Read-only; does not start, attach to, end or delete tasks.",
        arguments: || {
            let mut arguments = vec![
                (
                    "taskId",
                    json!({"type": "integer", "minimum": 0, "description": "Only this task from list_tasks; all tasks without it."}),
                ),
                (
                    "points",
                    json!({"type": "integer", "minimum": 1, "maximum": 300, "description": "Most samples to return per series; 120 when left out."}),
                ),
                (
                    "includeProcesses",
                    json!({"type": "boolean", "description": "With taskId, include that task's per-process curves; false when left out."}),
                ),
            ];
            arguments.extend(range_arguments());
            arguments
        },
        required: &[],
    },
    Tool {
        name: "list_firewall_products",
        description: "Firewall products detected by the firewall center: Windows Defender Firewall, simplewall, TinyWall and Portmaster, with whether each is installed or running, its version and whether it is the built-in product. Omits executable paths and website links. Read-only; changes no firewall policy or service.",
        arguments: Vec::new,
        required: &[],
    },
    Tool {
        name: "get_network_topology",
        description: "Summary of the performance page's network topology, firewall counters and Wireshark detection: ports with link speed and traffic rates, online and physical port counts, edge, path and flow counts, admitted or blocked firewall bytes and events, and whether Wireshark or tshark is installed. Omits connections, IP and MAC addresses, interface GUIDs, flow endpoints and packet contents.",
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
        "list_processes" => Query::Processes {
            sort: args.choice(
                "sortBy",
                ProcessSort::Cpu,
                &[
                    ("cpu", ProcessSort::Cpu),
                    ("memory", ProcessSort::Memory),
                    ("disk", ProcessSort::Disk),
                    ("network", ProcessSort::Network),
                    ("gpu", ProcessSort::Gpu),
                ],
            )?,
            limit: args.limit(15, 100)?,
            name: args.text("nameContains")?,
            by_name: args.flag("byName")?,
        },
        "get_process" => Query::Process {
            pid: u32::try_from(args.integer("pid")?.unwrap_or(-1))
                .map_err(|_| bad("`pid` is a process ID."))?,
        },
        "list_history_metrics" => {
            let (from, to) = args.range()?;
            Query::HistoryMetrics { from, to }
        }
        "get_history_series" => {
            let (from, to) = args.range()?;
            // A null argument counts as absent, as for every other tool.
            let metrics = match (args.get("keys"), args.get("adapter")) {
                (Some(keys), None) => SeriesMetrics::Keys(
                    Vec::<String>::deserialize(keys)
                        .map_err(|_| bad("`keys` is a list of metric keys."))?,
                ),
                (None, Some(Value::String(name))) => SeriesMetrics::Adapter(name.clone()),
                (None, Some(_)) => return Err(bad("`adapter` is a network adapter name.")),
                _ => return Err(bad("Provide exactly one of `keys` or `adapter`.")),
            };
            metrics.validate().map_err(bad)?;
            Query::HistorySeries {
                metrics,
                from,
                to,
                points: args.count("points", 60, 200)?,
            }
        }
        "find_history_events" => {
            let (from, to) = args.range()?;
            Query::HistoryEvents {
                from,
                to,
                limit: args.limit(20, 50)?,
            }
        }
        "get_history_processes" => {
            let (from, to) = args.range()?;
            Query::HistoryProcesses {
                from,
                to,
                sort: args.choice(
                    "sortBy",
                    HistorySort::Cpu,
                    &[
                        ("cpu", HistorySort::Cpu),
                        ("cpuPeak", HistorySort::CpuPeak),
                        ("memory", HistorySort::Memory),
                        ("disk", HistorySort::Disk),
                        ("network", HistorySort::Network),
                        ("gpu", HistorySort::Gpu),
                    ],
                )?,
                limit: args.limit(15, 100)?,
            }
        }
        "get_history_moment" => Query::HistoryMoment {
            at: args.time("at")?.unwrap_or(now),
            limit: args.limit(15, 100)?,
        },
        "list_services" => Query::Services {
            state: match args.text("state")?.as_deref() {
                None | Some("all") => None,
                Some(state @ ("running" | "stopped")) => Some(state.to_owned()),
                Some(_) => return Err(bad("`state` is running, stopped or all.")),
            },
            name: args.text("nameContains")?,
            limit: args.limit(50, 300)?,
        },
        "list_startup_items" => Query::Startup,
        "list_tasks" => Query::Tasks,
        "get_hardware" => Query::Hardware,
        "list_devices" => Query::Devices {
            class: args.text("class")?,
            state: match args.text("state")?.as_deref() {
                None | Some("all") => None,
                Some(state @ ("present" | "disabled" | "problem" | "notPresent")) => {
                    Some(state.to_owned())
                }
                Some(_) => {
                    return Err(bad(
                        "`state` is present, disabled, problem, notPresent or all.",
                    ));
                }
            },
            name: args.text("nameContains")?,
            include_hidden: args.flag("includeHidden")?,
            details: args.flag("details")?,
            limit: args.limit(50, 200)?,
        },
        "list_installed_apps" => Query::InstalledApps {
            name: args.text("nameContains")?,
            limit: args.limit(50, 300)?,
        },
        "list_driver_packages" => Query::DriverPackages,
        "list_cleanup_categories" => Query::Cleanup,
        "list_firewall_products" => Query::FirewallProducts,
        "get_task_series" => {
            let (from, to) = args.range()?;
            let task_id = match args.integer("taskId")? {
                None => None,
                Some(id) if id >= 0 => Some(id as u64),
                Some(_) => return Err(bad("`taskId` is a task ID.")),
            };
            Query::TaskSeries {
                task_id,
                from,
                to,
                points: args.count("points", 120, 300)?,
                include_processes: args.flag("includeProcesses")?,
            }
        }
        "get_network_topology" => Query::NetworkTopology,
        _ => return Err(CallError::Unknown),
    })
}

fn bad(message: impl Into<String>) -> CallError {
    CallError::Arguments(message.into())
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
            Some(text) => choices
                .iter()
                .find(|(key, _)| key.eq_ignore_ascii_case(&text))
                .map(|(_, value)| *value)
                .ok_or_else(|| {
                    bad(format!(
                        "`{name}` is one of {}.",
                        choices
                            .iter()
                            .map(|(k, _)| *k)
                            .collect::<Vec<_>>()
                            .join(", ")
                    ))
                }),
        }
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
                "get_process" => json!({"pid": 4}),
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
                by_name: true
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
        assert_eq!(
            ask(
                "list_devices",
                json!({"class": "USB", "state": "problem", "nameContains": "contoso", "includeHidden": true, "details": true, "limit": 5})
            ),
            Ok(Query::Devices {
                class: Some("USB".into()),
                state: Some("problem".into()),
                name: Some("contoso".into()),
                include_hidden: true,
                details: true,
                limit: 5
            })
        );
        assert_eq!(
            ask(
                "list_installed_apps",
                json!({"nameContains": "contoso", "limit": 10})
            ),
            Ok(Query::InstalledApps {
                name: Some("contoso".into()),
                limit: 10
            })
        );
        assert_eq!(
            ask(
                "get_task_series",
                json!({"taskId": 7, "points": 30, "includeProcesses": true})
            ),
            Ok(Query::TaskSeries {
                task_id: Some(7),
                from: NOW - DAY_MS,
                to: NOW,
                points: 30,
                include_processes: true
            })
        );
        assert_eq!(ask("get_hardware", json!({})), Ok(Query::Hardware));
        assert_eq!(
            ask("list_cleanup_categories", json!({})),
            Ok(Query::Cleanup)
        );
        assert_eq!(
            ask("list_driver_packages", json!({})),
            Ok(Query::DriverPackages)
        );
        assert_eq!(
            ask("list_firewall_products", json!({})),
            Ok(Query::FirewallProducts)
        );
        assert_eq!(
            ask("get_network_topology", json!({})),
            Ok(Query::NetworkTopology)
        );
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
            ("list_processes", json!({"limit": 101})),
            ("get_process", json!({})),
            ("get_process", json!({"pid": -1})),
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
                json!({"adapter": "Wi-Fi", "points": 201}),
            ),
            ("get_history_series", json!({"keys": vec!["cpu"; 9]})),
            ("find_history_events", json!({"from": "yesterday"})),
            (
                "find_history_events",
                json!({"from": "2026-12-05T00:00:00Z", "to": "2026-12-04T00:00:00Z"}),
            ),
            ("list_services", json!({"state": "paused"})),
            ("list_devices", json!({"state": "paused"})),
            ("list_devices", json!({"limit": 201})),
            ("get_task_series", json!({"taskId": -1})),
            ("get_task_series", json!({"points": 301})),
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
