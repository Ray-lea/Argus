//! Access for AI clients over the Model Context Protocol: reading, and one
//! proposal the user decides on, to end a process (`ending`).
//!
//! An AI client starts `argus --mcp`, the bridge, and speaks MCP with it over
//! its standard input and output (`mcp`). The bridge turns each tool call
//! into a `Query` (`tools`) and asks the running Argus over a local pipe
//! (`protocol`); the instance answers from what it has already measured
//! (`answers`), without sampling again. The answers are their own types,
//! not the collection layer's, so that renaming an internal field does not
//! change what clients read; what they leave out on purpose (command lines,
//! window titles, accounts, connections) is listed in `answers`.
//!
//! The transport is the host's: a named pipe on Windows.

pub mod answers;
pub mod ending;
pub mod format;
pub mod mcp;
pub mod protocol;
pub mod tools;

pub use protocol::{AccessStatus, LastAccess, Query, Refusal, Reply, Request};
