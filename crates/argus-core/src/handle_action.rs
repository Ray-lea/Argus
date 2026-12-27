//! Shared result DTOs; keep policy models independent of the native executor.
use serde::{Deserialize, Serialize};
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Status {
    Closed,
    Changed,
    Expired,
    Gone,
    AccessDenied,
    StandardOnly,
    Unsupported,
    Protected,
    Unavailable,
    Busy,
    Unknown,
    Ambiguous,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Outcome {
    pub status: Status,
    pub code: Option<u32>,
}
impl Outcome {
    pub fn new(status: Status) -> Self {
        Self { status, code: None }
    }
}
