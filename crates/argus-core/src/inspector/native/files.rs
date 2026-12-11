//! Process -> disk-file handles, queried only by the Files tab in the helper.
//! File type is selected before duplication and checked again on the retained
//! duplicate. Pipes and character devices never reach the name query.
use super::{granted_access, nt_error, object_text, object_type_of, open};
use crate::{
    actions::ActionError,
    inspector::{Entry, Event, MAX_ENTRIES, Request},
    nt,
    paths::PathResolver,
    util::{AlignedBuf, OwnedHandle, wide},
};
use windows::{
    Win32::{
        Foundation::{DUPLICATE_SAME_ACCESS, DuplicateHandle, HANDLE},
        Storage::FileSystem::{
            CreateFileW, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, FILE_TYPE_DISK,
            FILE_TYPE_UNKNOWN, GetFileType, OPEN_EXISTING,
        },
        System::Threading::{GetCurrentProcess, PROCESS_DUP_HANDLE, PROCESS_QUERY_INFORMATION},
    },
    core::PCWSTR,
};

pub(super) fn scan(
    request: Request,
    after: Option<u64>,
    emit: &mut impl FnMut(Event) -> bool,
) -> Result<(), ActionError> {
    let process = open(request, PROCESS_QUERY_INFORMATION | PROCESS_DUP_HANDLE)?;
    // Same local NUL anchor as the existing file-lock scanner: learn the File
    // type index without opening any of the target's objects.
    let anchor = OwnedHandle(unsafe {
        CreateFileW(
            PCWSTR(wide("NUL").as_ptr()),
            0,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            None,
            OPEN_EXISTING,
            Default::default(),
            None,
        )
    }?);
    let file_type = object_type_of(anchor.0).ok_or(ActionError::Failed)?.0;
    let mut buffer = AlignedBuf::with_capacity(64 * 1024);
    let entries = nt::process_handles(process.0, 0, 32 * 1024 * 1024, &mut buffer)
        .map_err(|e| nt_error(e.0))?;
    let mut candidates = entries
        .iter()
        .filter(|entry| entry.object_type == file_type)
        .collect::<Vec<_>>();
    candidates.sort_unstable_by_key(|entry| entry.handle);
    if candidates.len() > MAX_ENTRIES {
        candidates.truncate(MAX_ENTRIES);
        if !emit(Event::Partial) {
            return Ok(());
        }
    }
    let resolver = PathResolver::new();
    for entry in candidates
        .into_iter()
        .filter(|entry| after.is_none_or(|value| entry.handle as u64 > value))
    {
        if !emit(Event::Progress(entry.handle as u64)) {
            break;
        }
        let mut duplicate = HANDLE::default();
        if unsafe {
            DuplicateHandle(
                process.0,
                HANDLE(entry.handle as *mut _),
                GetCurrentProcess(),
                &mut duplicate,
                0,
                false,
                DUPLICATE_SAME_ACCESS,
            )
        }
        .is_err()
        {
            if !emit(Event::Partial) {
                break;
            }
            continue;
        }
        let duplicate = OwnedHandle(duplicate);
        // A numeric handle may have been reused since the snapshot. Do not
        // issue file queries unless this duplicate is still a File object.
        match object_text(duplicate.0, 2).as_deref() {
            Some("File") => {}
            _ => {
                if !emit(Event::Partial) {
                    break;
                }
                continue;
            }
        }
        let kind = unsafe { GetFileType(duplicate.0) };
        if kind != FILE_TYPE_DISK {
            if kind == FILE_TYPE_UNKNOWN && !emit(Event::Partial) {
                break;
            }
            continue;
        }
        let path = object_text(duplicate.0, 1).map(|name| resolver.to_dos(&name).unwrap_or(name));
        let access = granted_access(duplicate.0);
        if (path.is_none() || access.is_none()) && !emit(Event::Partial) {
            break;
        }
        if !emit(Event::Entry(Entry::File {
            value: entry.handle as u64,
            path,
            access,
        })) {
            break;
        }
    }
    Ok(())
}
