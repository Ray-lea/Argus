//! Rule enumeration is confined to this disposable helper, not the sampler.
use super::*;
use crate::handle_rules::Rule;

pub(super) fn unique(
    process: HANDLE,
    query: crate::inspector::Request,
    rule: &Rule,
) -> Result<(Request, OwnedHandle)> {
    let probe = probe(&rule.object_type)?;
    let mut own = crate::util::AlignedBuf::with_capacity(0);
    let rows = crate::nt::process_handles(
        unsafe { GetCurrentProcess() },
        256,
        16 * 1024 * 1024,
        &mut own,
    )
    .map_err(|_| failure(Status::Unavailable))?;
    let index = rows
        .iter()
        .find(|r| r.handle == probe.0.0 as usize)
        .ok_or_else(|| failure(Status::Unavailable))?
        .object_type;
    let mut buffer = crate::util::AlignedBuf::with_capacity(0);
    let rows = crate::nt::process_handles(process, 256, 16 * 1024 * 1024, &mut buffer)
        .map_err(|_| failure(Status::Unavailable))?;
    if rows.len() > 20000 {
        return Err(failure(Status::Unavailable));
    }
    let mut found = None;
    for row in rows.iter().filter(|r| r.object_type == index) {
        let request = Request {
            process: query,
            value: row.handle as u64,
            object_type: rule.object_type.clone(),
            name: rule.name.clone(),
            access: row.granted_access,
        };
        let witness = duplicate(process, request.value)?;
        if rule.object_type == "File" {
            use windows::Win32::Foundation::{ERROR_SUCCESS, GetLastError, SetLastError};
            use windows::Win32::Storage::FileSystem::FILE_TYPE_UNKNOWN;
            unsafe { SetLastError(ERROR_SUCCESS) };
            match unsafe { GetFileType(witness.0) } {
                FILE_TYPE_DISK => {}
                FILE_TYPE_UNKNOWN if unsafe { GetLastError() } != ERROR_SUCCESS => {
                    return Err(failure(Status::Unavailable));
                }
                _ => continue,
            }
        }
        let kind = crate::nt::exact_object_text(witness.0, 2)
            .ok_or_else(|| failure(Status::Unavailable))?;
        if kind != rule.object_type {
            return Err(failure(Status::Changed));
        }
        let name = crate::nt::exact_object_text(witness.0, 1)
            .ok_or_else(|| failure(Status::Unavailable))?;
        if name != rule.name {
            continue;
        }
        // Once a name matches, failed access/file metadata is uncertainty,
        // not a non-match that could hide a second matching open instance.
        metadata(witness.0, &request)?;
        if row.attributes != 0 {
            return Err(failure(Status::Protected));
        }
        if found.is_some() {
            return Err(failure(Status::Ambiguous));
        }
        found = Some((request, witness));
    }
    found.ok_or_else(|| failure(Status::Gone))
}

impl Prepared {
    pub fn prepare_rule(query: crate::inspector::Request, rule: Rule) -> Result<Self> {
        if !rule.valid() || query.pid <= 4 || query.kind != crate::inspector::Kind::Handles {
            return Err(failure(Status::Unsupported));
        }
        let current = identity(unsafe { GetCurrentProcess() })?;
        if current.elevated {
            return Err(failure(Status::StandardOnly));
        }
        if query.pid == unsafe { GetCurrentProcessId() } {
            return Err(failure(Status::Protected));
        }
        let crate::BirthTime::Verified(birth) = query.create_time.birth() else {
            return Err(failure(Status::Gone));
        };
        let process = crate::actions::open_verified(
            query.pid,
            birth,
            PROCESS_DUP_HANDLE | PROCESS_QUERY_INFORMATION | PROCESS_SYNCHRONIZE,
        )
        .map_err(|_| failure(Status::AccessDenied))?;
        let mut critical = windows::core::BOOL::default();
        unsafe { IsProcessCritical(process.0, &mut critical) }.map_err(os)?;
        if critical.as_bool() {
            return Err(failure(Status::Protected));
        }
        let actual = identity(process.0)?;
        if actual.elevated
            || actual.owner != current.owner
            || actual.session != current.session
            || actual.image == current.image
        {
            return Err(failure(Status::Protected));
        }
        if actual.image != rule.image {
            return Err(failure(Status::Changed));
        }
        let (request, original) = unique(process.0, query, &rule)?;
        let mut prepared = Self::prepare(request)?;
        if prepared.identity != actual
            || prepared.details.image != rule.image
            || !unsafe { CompareObjectHandles(original.0, prepared.witness.0) }.as_bool()
        {
            return Err(failure(Status::Changed));
        }
        prepared.rule = Some(rule);
        Ok(prepared)
    }
}
