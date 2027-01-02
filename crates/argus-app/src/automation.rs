//! Read-only access for AI clients over the Model Context Protocol.
//!
//! An AI client starts `argus --mcp`, the bridge, and speaks MCP with it over
//! its standard input and output (`mcp`). The bridge turns each tool call
//! into a `Query` (`tools`) and asks the running Argus over a local pipe
//! (`protocol`); the instance answers from what it has already measured
//! (`answers`), without sampling again. The answers are their own types,
//! not the collection layer's, so that renaming an internal field does not
//! change what clients read. They hold what Argus itself shows; the user
//! agrees to that on turning access on (`protocol::SCOPE`).
//!
//! The transport is the host's: a named pipe on Windows.

pub mod answers;
pub mod format;
pub mod mcp;
pub mod protocol;
pub mod tools;

pub use protocol::{AccessStatus, LastAccess, Query, Refusal, Reply, Request, SCOPE};
