use super::{Entry, Event, Kind, MAX_ENTRIES, Request};
use crate::{
    NtBirthTicks,
    actions::ActionError,
    nt::{self, object_text},
    util::{AlignedBuf, OwnedHandle, filetime_ticks},
};
use windows::Wdk::Foundation::{NtQueryObject, OBJECT_INFORMATION_CLASS};
use windows::Win32::Foundation::{DUPLICATE_SAME_ACCESS, DuplicateHandle, HANDLE, HMODULE};
use windows::Win32::System::JobObjects::CreateJobObjectW;
use windows::Win32::System::ProcessStatus::{
    EnumProcessModulesEx, GetModuleFileNameExW, GetModuleInformation, LIST_MODULES_ALL, MODULEINFO,
};
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetProcessTimes, OpenProcess, PROCESS_ACCESS_RIGHTS, PROCESS_DUP_HANDLE,
    PROCESS_QUERY_INFORMATION, PROCESS_VM_READ,
};
use windows::Win32::System::WindowsProgramming::PUBLIC_OBJECT_BASIC_INFORMATION;
mod files;

fn open(request: Request, rights: PROCESS_ACCESS_RIGHTS) -> Result<OwnedHandle, ActionError> {
    if request.create_time.0 <= 0 {
        return Err(ActionError::NotFound);
    }
    let process = OwnedHandle(unsafe { OpenProcess(rights, false, request.pid) }?);
    let (mut c, mut e, mut k, mut u) = Default::default();
    unsafe { GetProcessTimes(process.0, &mut c, &mut e, &mut k, &mut u) }?;
    if NtBirthTicks(filetime_ticks(c)).to_birth_ms() != request.create_time {
        return Err(ActionError::NotFound);
    }
    Ok(process)
}

fn nt_error(code: i32) -> ActionError {
    match code as u32 {
        0xc0000022 => ActionError::AccessDenied,
        _ => ActionError::Failed,
    }
}

/// Only the helper process may call this function. No source handle is closed.
pub fn scan(request: Request, mut emit: impl FnMut(Event) -> bool) -> Result<(), ActionError> {
    scan_after(request, None, &mut emit)
}

pub fn scan_after(
    request: Request,
    after: Option<u64>,
    mut emit: impl FnMut(Event) -> bool,
) -> Result<(), ActionError> {
    match request.kind {
        Kind::Threads => threads(request, &mut emit)?,
        Kind::Modules => modules(request, &mut emit)?,
        Kind::Handles => handles(request, after, &mut emit)?,
        Kind::Files => files::scan(request, after, &mut emit)?,
    }
    emit(Event::Done);
    Ok(())
}

fn threads(request: Request, emit: &mut impl FnMut(Event) -> bool) -> Result<(), ActionError> {
    nt::with_system_processes(|mut processes| {
        let process = processes
            .find(|p| {
                p.info.unique_process_id.0 as usize == request.pid as usize
                    && NtBirthTicks(p.info.create_time).to_birth_ms() == request.create_time
            })
            .ok_or(ActionError::NotFound)?;
        for t in process.threads {
            if !emit(Event::Entry(Entry::Thread {
                tid: t.unique_thread.0 as usize as u32,
                start: t.start_address as u64,
                priority: t.priority,
                state: t.thread_state,
                wait_reason: t.wait_reason,
                cpu_ms: (t.kernel_time.max(0) as u64 + t.user_time.max(0) as u64) / 10_000,
                switches: t.context_switches,
            })) {
                break;
            }
        }
        Ok(())
    })
    .map_err(nt_error)?
}

fn modules(request: Request, emit: &mut impl FnMut(Event) -> bool) -> Result<(), ActionError> {
    let process = open(request, PROCESS_QUERY_INFORMATION | PROCESS_VM_READ)?;
    let mut modules = vec![HMODULE::default(); 256];
    let mut complete = false;
    for _ in 0..4 {
        let mut needed = 0;
        unsafe {
            EnumProcessModulesEx(
                process.0,
                modules.as_mut_ptr(),
                std::mem::size_of_val(modules.as_slice()) as u32,
                &mut needed,
                LIST_MODULES_ALL,
            )
        }?;
        let count = needed as usize / size_of::<HMODULE>();
        if count <= modules.len() {
            modules.truncate(count);
            complete = true;
            break;
        }
        if count > MAX_ENTRIES {
            return Err(ActionError::Failed);
        }
        modules.resize(count, HMODULE::default());
    }
    if !complete {
        return Err(ActionError::Failed);
    }
    for module in modules {
        let mut path = vec![0u16; 32768];
        let n = unsafe { GetModuleFileNameExW(Some(process.0), Some(module), &mut path) } as usize;
        let path = (n > 0 && n < path.len()).then(|| String::from_utf16_lossy(&path[..n]));
        let mut info = MODULEINFO::default();
        let size = unsafe {
            GetModuleInformation(process.0, module, &mut info, size_of::<MODULEINFO>() as u32)
        }
        .ok()
        .map(|()| info.SizeOfImage);
        if !emit_module(
            Entry::Module {
                base: module.0 as u64,
                size,
                path,
            },
            emit,
        ) {
            break;
        }
    }
    Ok(())
}

fn emit_module(entry: Entry, emit: &mut impl FnMut(Event) -> bool) -> bool {
    if matches!(
        &entry,
        Entry::Module { size: None, .. } | Entry::Module { path: None, .. }
    ) && !emit(Event::Partial)
    {
        return false;
    }
    emit(Event::Entry(entry))
}

// All fields in a resolved row come from this retained duplicate, never from
// a handle-table entry that may already describe a different object.
fn granted_access(local: HANDLE) -> Option<u32> {
    let mut basic = PUBLIC_OBJECT_BASIC_INFORMATION::default();
    let status = unsafe {
        NtQueryObject(
            Some(local),
            OBJECT_INFORMATION_CLASS(0),
            Some((&mut basic as *mut PUBLIC_OBJECT_BASIC_INFORMATION).cast()),
            size_of::<PUBLIC_OBJECT_BASIC_INFORMATION>() as u32,
            None,
        )
    };
    (status.0 >= 0).then_some(basic.GrantedAccess)
}

fn resolved_handle(value: u64, local: HANDLE) -> Option<Entry> {
    let access = granted_access(local)?;
    Some(Entry::Handle {
        value,
        object_type: object_text(local, 2),
        name: object_text(local, 1),
        access,
    })
}

fn emit_resolved(entry: Option<Entry>, emit: &mut impl FnMut(Event) -> bool) -> bool {
    let Some(entry) = entry else {
        return emit(Event::Partial);
    };
    if matches!(
        &entry,
        Entry::Handle {
            object_type: None,
            ..
        } | Entry::Handle { name: None, .. }
    ) && !emit(Event::Partial)
    {
        return false;
    }
    emit(Event::Resolved(entry))
}

// Identify Job entries without opening or duplicating any target Job. The
// empty probe belongs to this helper and never has processes assigned to it.
fn job_type() -> Option<(u32, String)> {
    let probe = OwnedHandle(unsafe { CreateJobObjectW(None, None) }.ok()?);
    object_type_of(probe.0)
}

fn object_type_of(probe: HANDLE) -> Option<(u32, String)> {
    let name = object_text(probe, 2)?;
    let mut buffer = AlignedBuf::with_capacity(64 * 1024);
    let own = nt::process_handles(
        unsafe { GetCurrentProcess() },
        64,
        8 * 1024 * 1024,
        &mut buffer,
    )
    .ok()?;
    own.iter()
        .find(|entry| entry.handle == probe.0 as usize)
        .map(|entry| (entry.object_type, name))
}

const ETW_REGISTRATION: &str = "EtwRegistration";

// A provider registration can appear in the snapshot but refuse duplication.
// Learn its type index from the helper's own handles, never from an object
// name or a hard-coded index. Only query type names, once per candidate type.
fn etw_registration_type() -> Option<u32> {
    let mut buffer = AlignedBuf::with_capacity(64 * 1024);
    let own = nt::process_handles(
        unsafe { GetCurrentProcess() },
        64,
        8 * 1024 * 1024,
        &mut buffer,
    )
    .ok()?;
    let mut checked = std::collections::HashSet::new();
    for entry in own {
        if !checked.insert(entry.object_type) {
            continue;
        }
        let handle = HANDLE(entry.handle as _);
        if object_text(handle, 2).as_deref() == Some(ETW_REGISTRATION) {
            // This is a borrowed handle. Recheck both the type name and the
            // index against a fresh snapshot in case the handle was reused.
            let (index, name) = object_type_of(handle)?;
            return (index == entry.object_type && name == ETW_REGISTRATION).then_some(index);
        }
    }
    None
}

fn handles(
    request: Request,
    after: Option<u64>,
    emit: &mut impl FnMut(Event) -> bool,
) -> Result<(), ActionError> {
    let process = open(request, PROCESS_QUERY_INFORMATION | PROCESS_DUP_HANDLE)?;
    let job = job_type();
    let mut buffer = AlignedBuf::with_capacity(64 * 1024);
    let entries = nt::process_handles(process.0, 0, 32 * 1024 * 1024, &mut buffer)
        .map_err(|e| nt_error(e.0))?;
    let mut entries = entries.iter().collect::<Vec<_>>();
    entries.sort_unstable_by_key(|h| h.handle);
    if entries.len() > MAX_ENTRIES {
        entries.truncate(MAX_ENTRIES);
        if !emit(Event::Partial) {
            return Ok(());
        }
    }
    // Publish the table before resolving names, so one blocking object does not
    // hide all subsequent handles. Resolution is live: each complete row comes
    // from one retained duplicate, including after a worker restart.
    if after.is_none() {
        let etw = etw_registration_type();
        for h in &entries {
            if !emit(Event::Entry(Entry::Handle {
                value: h.handle as u64,
                object_type: job
                    .as_ref()
                    .filter(|(kind, _)| *kind == h.object_type)
                    .map(|(_, name)| name.clone())
                    .or_else(|| (etw == Some(h.object_type)).then(|| ETW_REGISTRATION.to_owned())),
                name: None,
                access: h.granted_access,
            })) {
                return Ok(());
            }
        }
    }
    // Fail closed if the Job type could not be classified: publish the table,
    // but do not blindly duplicate foreign objects.
    let Some((job_kind, _)) = job else {
        emit(Event::Partial);
        return Ok(());
    };
    for h in entries
        .into_iter()
        .filter(|h| after.is_none_or(|a| h.handle as u64 > a))
    {
        if h.object_type == job_kind {
            if !emit(Event::Partial) {
                break;
            }
            continue;
        }
        if !emit(Event::Progress(h.handle as u64)) {
            return Ok(());
        }
        let mut local = HANDLE::default();
        let resolved = if unsafe {
            DuplicateHandle(
                process.0,
                HANDLE(h.handle as *mut _),
                GetCurrentProcess(),
                &mut local,
                0,
                false,
                DUPLICATE_SAME_ACCESS,
            )
        }
        .is_ok()
        {
            let local = OwnedHandle(local);
            resolved_handle(h.handle as u64, local.0)
        } else {
            None
        };
        if !emit_resolved(resolved, emit) {
            break;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{Event, Kind, Request, scan};
    use crate::{NtBirthTicks, actions::ActionError, nt};

    #[test]
    fn unreadable_module_fields_mark_partial_without_losing_the_row() {
        use super::{Entry, emit_module};
        for (size, path, partial) in [
            (Some(4096), Some("module.dll"), false),
            (None, Some("module.dll"), true),
            (Some(4096), None, true),
        ] {
            let mut events = Vec::new();
            assert!(emit_module(
                Entry::Module {
                    base: 0x1000,
                    size,
                    path: path.map(str::to_owned)
                },
                &mut |event| {
                    events.push(event);
                    true
                }
            ));
            assert_eq!(
                events.iter().any(|event| matches!(event, Event::Partial)),
                partial
            );
            assert!(matches!(
                events.last(),
                Some(Event::Entry(Entry::Module { base: 0x1000, .. }))
            ));
        }
    }

    #[test]
    fn failed_text_queries_are_partial_but_unnamed_objects_are_complete() {
        use super::{Entry, emit_resolved};
        for (kind, name, partial) in [
            (Some("Event"), Some(""), false),
            (Some("Event"), None, true),
            (None, Some("known"), true),
        ] {
            let mut events = Vec::new();
            assert!(emit_resolved(
                Some(Entry::Handle {
                    value: 1,
                    object_type: kind.map(str::to_owned),
                    name: name.map(str::to_owned),
                    access: 2
                }),
                &mut |event| {
                    events.push(event);
                    true
                }
            ));
            assert_eq!(
                events.iter().any(|event| matches!(event, Event::Partial)),
                partial
            );
            assert!(matches!(events.last(), Some(Event::Resolved(_))));
        }
    }

    #[test]
    fn registration_type_is_available_before_any_target_handle_is_duplicated() {
        use super::{ETW_REGISTRATION, Entry};
        use windows::Win32::System::Diagnostics::Etw::{EventRegister, EventUnregister, REGHANDLE};
        use windows::core::GUID;

        let provider = GUID::from_u128(0x1518a1ef_f893_4ccf_8096_1175a1067c64);
        let mut registration = REGHANDLE::default();
        assert_eq!(
            unsafe { EventRegister(&provider, None, None, &mut registration) },
            0
        );
        let mut found = false;
        let result = scan(current(Kind::Handles), |event| {
            if let Event::Entry(Entry::Handle {
                object_type: Some(name),
                ..
            }) = &event
            {
                found |= name == ETW_REGISTRATION;
            }
            !matches!(event, Event::Progress(_))
        });
        unsafe { EventUnregister(registration) };
        result.unwrap();
        assert!(found);
    }

    #[test]
    fn known_job_entries_are_skipped_before_duplication() {
        use super::CreateJobObjectW;
        use crate::util::OwnedHandle;
        let job = OwnedHandle(unsafe { CreateJobObjectW(None, None) }.unwrap());
        let mut events = Vec::new();
        super::scan_after(current(Kind::Handles), Some(job.0.0 as u64 - 1), |event| {
            events.push(event);
            false
        })
        .unwrap();
        // Progress is emitted immediately before duplication for eligible
        // entries. Job entries instead report an intentional partial result.
        assert!(matches!(events.first(), Some(Event::Partial)));
        assert!(
            !events
                .iter()
                .any(|event| matches!(event, Event::Progress(_)))
        );
    }

    #[test]
    fn resolved_access_comes_from_the_retained_duplicate() {
        use crate::util::OwnedHandle;
        use windows::Win32::Foundation::{DuplicateHandle, HANDLE};
        use windows::Win32::System::Threading::{
            CreateEventW, EVENT_MODIFY_STATE, GetCurrentProcess,
        };
        let event = OwnedHandle(unsafe { CreateEventW(None, false, false, None) }.unwrap());
        let mut limited = HANDLE::default();
        unsafe {
            DuplicateHandle(
                GetCurrentProcess(),
                event.0,
                GetCurrentProcess(),
                &mut limited,
                EVENT_MODIFY_STATE.0,
                false,
                Default::default(),
            )
        }
        .unwrap();
        let limited = OwnedHandle(limited);
        assert!(
            matches!(super::resolved_handle(128, limited.0), Some(super::Entry::Handle { value:128, access, .. }) if access == EVENT_MODIFY_STATE.0)
        );
    }

    fn current(kind: Kind) -> Request {
        let pid = std::process::id();
        let create_time = nt::with_system_processes(|mut rows| {
            NtBirthTicks(
                rows.find(|p| p.info.unique_process_id.0 as usize == pid as usize)
                    .unwrap()
                    .info
                    .create_time,
            )
            .to_birth_ms()
        })
        .unwrap();
        Request {
            pid,
            create_time,
            kind,
        }
    }

    #[test]
    fn own_threads_and_modules_are_readable() {
        for kind in [Kind::Threads, Kind::Modules] {
            let mut count = 0;
            scan(current(kind), |e| {
                if matches!(e, Event::Entry(_)) {
                    count += 1;
                }
                true
            })
            .unwrap();
            assert!(count > 0);
        }
    }

    #[test]
    fn reused_pid_is_rejected() {
        for kind in Kind::ALL {
            let mut request = current(kind);
            request.create_time.0 -= 1;
            assert_eq!(
                scan(request, |_| panic!("stale process emitted data")),
                Err(ActionError::NotFound)
            );
        }
    }
}
