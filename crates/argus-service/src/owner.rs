//! The authorization record, `owner.sid`: the account an installed service
//! serves. Reading it is all there is here; `install` writes and deletes it.

use std::fs;
use std::path::Path;

use crate::security;
use crate::util::{Result, io};

pub(crate) const OWNER_FILE: &str = "owner.sid";

/// The account the installation in `dir` authorizes, read while the record
/// is pinned as a protected path of that folder.
pub(crate) fn owner(dir: &Path) -> Result<String> {
    let path = dir.join(OWNER_FILE);
    let _guard = security::protect_directory(&path, dir)?;
    read_owner(&path)
}

/// Reads the record at `path`, which the caller has pinned.
pub(crate) fn read_owner(path: &Path) -> Result<String> {
    if fs::metadata(path).map_err(io)?.len() > 184 {
        return Err(87);
    }
    let sid = fs::read_to_string(path).map_err(io)?;
    security::validate_sid(&sid)?;
    Ok(sid)
}
