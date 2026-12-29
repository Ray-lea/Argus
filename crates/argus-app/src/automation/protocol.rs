//! What the bridge asks the running Argus over the local pipe, and what it
//! is told. One request and one reply per connection, each a JSON message.
//!
//! Both ends are normally the same build; a bridge and an instance of
//! different versions meet after an update the instance has not restarted
//! for, or when a portable copy and an installed one share an identifier.
//! `PROTOCOL` changes whenever a query or an answer changes shape (at most
//! once between releases), and an instance refuses a request of another
//! protocol before reading it, so that neither side misreads the other.

use argus_core::ending::EndOutcome;
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const PROTOCOL: u32 = 3;
/// The longest request the instance reads.
pub const MAX_REQUEST: usize = 64 * 1024;
/// The longest reply the bridge reads.
pub const MAX_REPLY: usize = 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Request {
    pub protocol: u32,
    pub query: Query,
}

/// What a tool call asks. Times are Unix milliseconds; the bridge has read
/// them from the client's words already.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum Query {
    Overview,
    Processes {
        sort: ProcessSort,
        limit: usize,
        /// Only processes whose name contains this, ignoring case.
        name: Option<String>,
        /// One row per executable name, adding up its processes.
        by_name: bool,
    },
    Process {
        pid: u32,
    },
    HistoryMetrics {
        from: i64,
        to: i64,
    },
    HistorySeries {
        metrics: SeriesMetrics,
        from: i64,
        to: i64,
        points: usize,
    },
    HistoryEvents {
        from: i64,
        to: i64,
        limit: usize,
    },
    HistoryProcesses {
        from: i64,
        to: i64,
        sort: HistorySort,
        limit: usize,
    },
    /// One process over time, whatever its rank.
    ProcessHistory {
        pid: u32,
        metrics: Vec<ProcessMetric>,
        from: i64,
        to: i64,
        points: usize,
    },
    HistoryMoment {
        at: i64,
        limit: usize,
    },
    Services {
        /// `running` or `stopped`; every state without it.
        state: Option<String>,
        name: Option<String>,
        limit: usize,
    },
    Startup,
    /// Not a question but a step of ending a process (`ending`), which the
    /// instance's host takes; `answers` has none for it.
    End(EndCall),
}

/// What the bridge says of a process an AI client wants ended. The bridge
/// ends it itself, once the user has accepted: the instance only asks the
/// user and passes the answer on.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "step",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum EndCall {
    Propose {
        target: Target,
        /// As the bridge read it from the process; the instance reads it
        /// again and refuses another.
        path: String,
        /// The client's words.
        reason: String,
    },
    /// Asks for the user's answer.
    Collect { id: u64, target: Target },
    Report {
        id: u64,
        target: Target,
        outcome: EndOutcome,
    },
}

/// The process a proposal is about. Every step names it, so that an answer
/// never reaches a request for another process.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Target {
    pub pid: u32,
    /// Its exact start, Unix milliseconds.
    pub started: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SeriesMetrics {
    Keys(Vec<String>),
    Adapter(String),
}

impl SeriesMetrics {
    // Both the bridge and the instance validate the selection before reading history.
    pub(super) fn validate(&self) -> Result<(), &'static str> {
        match self {
            Self::Keys(keys) if !(1..=8).contains(&keys.len()) => {
                Err("Ask for one to eight metric keys.")
            }
            Self::Adapter(name) if name.trim().is_empty() => Err("Provide an adapter name."),
            _ => Ok(()),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ProcessSort {
    Cpu,
    Memory,
    Disk,
    Network,
    Gpu,
    Npu,
}

/// What a process's history can be followed by: what the list sorts by.
pub type ProcessMetric = ProcessSort;

pub use argus_core::history::TableSort as HistorySort;

/// The instance's reply: the answer, or why there is none.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Reply {
    Answer(Value),
    Refused { reason: Refusal, message: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Refusal {
    /// The query does not make sense (an unknown metric, a reversed range).
    Invalid,
    /// What the query reads is not there: no sample yet, no history.
    Unavailable,
    /// Ending the process is not offered to the user: turned off, a limit,
    /// or a process AI clients may not end.
    Denied,
    /// The bridge speaks another protocol: the two are different versions.
    Protocol,
}

impl Reply {
    pub fn refused(reason: Refusal, message: impl Into<String>) -> Self {
        Self::Refused {
            reason,
            message: message.into(),
        }
    }
}

/// Reads a request, refusing one of another protocol before its query: a
/// newer bridge may ask what this instance cannot parse.
pub fn read_request(bytes: &[u8]) -> Result<Request, Reply> {
    let value: Value = serde_json::from_slice(bytes)
        .map_err(|_| Reply::refused(Refusal::Invalid, "The request is not JSON."))?;
    match value.get("protocol").and_then(Value::as_u64) {
        Some(protocol) if protocol == u64::from(PROTOCOL) => {}
        _ => {
            return Err(Reply::refused(
                Refusal::Protocol,
                format!(
                    "This Argus speaks protocol {PROTOCOL}; the program the AI client started is another version. Restart Argus, or point the client at the Argus that is running."
                ),
            ));
        }
    }
    serde_json::from_value(value)
        .map_err(|e| Reply::refused(Refusal::Invalid, format!("Unreadable request: {e}")))
}

/// The state of AI access the settings page shows.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AccessStatus {
    /// The pipe is open for AI clients.
    pub listening: bool,
    /// Why it could not be opened: the system's error code.
    pub failure: Option<u32>,
    /// What an AI client starts: this program with these arguments.
    pub program: String,
    pub args: Vec<String>,
    /// The latest request answered since Argus started.
    pub last: Option<LastAccess>,
}

impl AccessStatus {
    /// The command as a command line: the program quoted where it has a
    /// space, as a client's "command" box or a shell takes it.
    pub fn command_line(&self) -> String {
        std::iter::once(self.program.as_str())
            .chain(self.args.iter().map(String::as_str))
            .map(|part| {
                if part.is_empty() || part.contains([' ', '\t']) {
                    format!("\"{part}\"")
                } else {
                    part.to_owned()
                }
            })
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// The entry most clients' configuration files take (`mcpServers`, a
    /// command started over standard input and output).
    pub fn client_config(&self) -> String {
        let config = serde_json::json!({
            "mcpServers": {
                "argus": {
                    "command": self.program,
                    "args": self.args,
                }
            }
        });
        serde_json::to_string_pretty(&config).unwrap_or_default()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct LastAccess {
    /// Unix milliseconds.
    pub at: i64,
    /// The program that started the bridge, as Argus names it; None when
    /// it could not be told.
    pub client: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_request_of_another_protocol_is_refused_before_its_query_is_read() {
        let bytes =
            serde_json::to_vec(&json!({"protocol": 99, "query": {"kind": "teleport"}})).unwrap();
        let Err(Reply::Refused { reason, .. }) = read_request(&bytes) else {
            panic!("accepted");
        };
        assert_eq!(reason, Refusal::Protocol);
    }

    #[test]
    fn a_request_round_trips() {
        let request = Request {
            protocol: PROTOCOL,
            query: Query::Processes {
                sort: ProcessSort::Memory,
                limit: 5,
                name: Some("chrome".into()),
                by_name: true,
            },
        };
        let bytes = serde_json::to_vec(&request).unwrap();
        assert_eq!(read_request(&bytes).unwrap(), request);
    }

    #[test]
    fn a_step_of_ending_a_process_round_trips() {
        let target = Target {
            pid: 100,
            started: 1_796_365_925_123,
        };
        for call in [
            EndCall::Propose {
                target,
                path: r"D:\Contoso\app.exe".into(),
                reason: "It hangs.".into(),
            },
            EndCall::Collect { id: 1, target },
            EndCall::Report {
                id: 1,
                target,
                outcome: EndOutcome::Denied(argus_core::ending::EndDenied::Changed),
            },
            EndCall::Report {
                id: 1,
                target,
                outcome: EndOutcome::Failed(argus_core::actions::ActionError::Os { code: 5 }),
            },
        ] {
            let request = Request {
                protocol: PROTOCOL,
                query: Query::End(call),
            };
            let bytes = serde_json::to_vec(&request).unwrap();
            assert_eq!(read_request(&bytes).unwrap(), request);
        }
        // Without the process it is about, or with more than that.
        for query in [
            json!({"kind": "end", "step": "collect", "id": 1}),
            json!({"kind": "end", "step": "collect", "id": 1, "target": target, "force": true}),
            json!({"kind": "end", "step": "endNow", "target": target}),
        ] {
            let bytes = serde_json::to_vec(&json!({"protocol": PROTOCOL, "query": query})).unwrap();
            assert!(read_request(&bytes).is_err(), "{query}");
        }
    }

    #[test]
    fn a_client_is_told_the_program_and_its_arguments() {
        let status = AccessStatus {
            program: r"C:\Program Files\Argus\argus.exe".into(),
            args: vec!["--mcp".into()],
            ..Default::default()
        };
        assert_eq!(
            status.command_line(),
            r#""C:\Program Files\Argus\argus.exe" --mcp"#
        );
        let config: Value = serde_json::from_str(&status.client_config()).unwrap();
        assert_eq!(
            config,
            json!({"mcpServers": {"argus": {"command": r"C:\Program Files\Argus\argus.exe", "args": ["--mcp"]}}})
        );
    }

    #[test]
    fn unknown_fields_and_queries_are_invalid() {
        for value in [
            json!({"protocol": PROTOCOL, "query": {"kind": "overview"}, "extra": 1}),
            json!({"protocol": PROTOCOL, "query": {"kind": "killProcess", "pid": 4}}),
        ] {
            let bytes = serde_json::to_vec(&value).unwrap();
            let Err(Reply::Refused { reason, .. }) = read_request(&bytes) else {
                panic!("accepted {value}");
            };
            assert_eq!(reason, Refusal::Invalid);
        }
    }
}
