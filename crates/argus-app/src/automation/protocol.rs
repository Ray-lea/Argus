//! What the bridge asks the running Argus over the local pipe, and what it
//! is told. One request and one reply per connection, each a JSON message.
//!
//! Both ends are normally the same build; a bridge and an instance of
//! different versions meet after an update the instance has not restarted
//! for, or when a portable copy and an installed one share an identifier.
//! `PROTOCOL` changes whenever a query or an answer changes shape (at most
//! once between releases), and an instance refuses a request of another
//! protocol before reading it, so that neither side misreads the other.

use argus_core::inspector::Kind;
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const PROTOCOL: u32 = 4;
/// The longest request the instance reads.
pub const MAX_REQUEST: usize = 64 * 1024;
/// The longest reply the bridge reads.
pub const MAX_REPLY: usize = 8 * 1024 * 1024;
/// The most AI clients answered at the same time; a further one waits.
pub const CLIENTS: u32 = 4;
/// What the user agrees to on turning AI access on, counted up whenever the
/// answers come to hold more kinds of data than before: an agreement to an
/// earlier scope answers nothing until the user agrees to this one.
/// 1: command lines, accounts, connections and addresses, open files, and
/// serial numbers.
pub const SCOPE: u32 = 1;
/// The most metric keys one series query names, and the most points a
/// series holds.
pub const MAX_KEYS: usize = 32;
pub const MAX_POINTS: usize = 2000;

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
        /// Only processes whose name or description contains this, ignoring
        /// case.
        name: Option<String>,
        /// Only processes whose command line contains this, ignoring case.
        command_line: Option<String>,
        /// One row per executable name, adding up its processes.
        by_name: bool,
        /// What each process is told with besides its use of resources.
        include: Vec<ProcessField>,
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
        /// With each one's command, account and description.
        details: bool,
        limit: usize,
    },
    Startup,
    Connections {
        filter: ConnectionFilter,
        limit: usize,
    },
    /// What a process holds.
    Inspect {
        pid: u32,
        what: Kind,
        /// Only entries whose name, path or type contains this, ignoring case.
        name: Option<String>,
        limit: usize,
    },
    /// The processes that hold files open, or files in folders.
    FileUsers {
        paths: Vec<String>,
    },
    Hardware,
    DiskHealth {
        index: u32,
    },
    Rules,
}

/// What the process list tells only when asked, as it makes the answer long.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ProcessField {
    Path,
    CommandLine,
    Account,
}

/// Which connections are wanted; every one without any of these.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct ConnectionFilter {
    pub pid: Option<u32>,
    /// Part of the process's name, ignoring case.
    pub name: Option<String>,
    /// The port at either end.
    pub port: Option<u16>,
    /// A TCP state by `argus_core::connections::Connection::state`'s names.
    pub state: Option<String>,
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
            Self::Keys(keys) if !(1..=MAX_KEYS).contains(&keys.len()) => {
                Err("Ask for 1 to 32 metric keys.")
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
    /// The bridge speaks another protocol: the two are different versions.
    Protocol,
    /// The user has not agreed to the current `SCOPE` yet.
    Scope,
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

    /// The same entry as a TOML table, for clients that keep their servers
    /// in `config.toml` (`[mcp_servers.argus]`). Strings are basic TOML
    /// strings, so a path with backslashes or quotes stays valid.
    pub fn client_config_toml(&self) -> String {
        let args = self
            .args
            .iter()
            .map(|arg| toml_string(arg))
            .collect::<Vec<_>>()
            .join(", ");
        format!(
            "[mcp_servers.argus]\ncommand = {}\nargs = [{args}]\n",
            toml_string(&self.program)
        )
    }
}

/// `value` as a TOML basic string: quoted, with the characters TOML forbids
/// raw written as escapes.
fn toml_string(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for c in value.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => out.push_str(&format!("\\u{:04X}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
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
                command_line: None,
                by_name: false,
                include: vec![ProcessField::CommandLine],
            },
        };
        let bytes = serde_json::to_vec(&request).unwrap();
        assert_eq!(read_request(&bytes).unwrap(), request);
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
    fn the_toml_entry_quotes_the_program_and_its_arguments() {
        let status = AccessStatus {
            program: r"C:\Program Files\Argus\argus.exe".into(),
            args: vec!["--mcp".into()],
            ..Default::default()
        };
        assert_eq!(
            status.client_config_toml(),
            "[mcp_servers.argus]\ncommand = \"C:\\\\Program Files\\\\Argus\\\\argus.exe\"\nargs = [\"--mcp\"]\n"
        );
    }

    #[test]
    fn toml_strings_escape_quotes_backslashes_and_control_characters() {
        assert_eq!(toml_string("a\"b\\c\n\u{1}"), "\"a\\\"b\\\\c\\n\\u0001\"");
        assert_eq!(toml_string(""), "\"\"");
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
