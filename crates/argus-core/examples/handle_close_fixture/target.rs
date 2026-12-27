//! A cooperative target with only synthetic events and a file in its own sandbox.

use super::{Result, ensure, native, owned};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::BTreeMap;
use std::io::BufReader;
use std::os::windows::io::IntoRawHandle;
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Threading::{
    CreateEventW, CreateMutexW, CreateSemaphoreW, CreateWaitableTimerW, GetCurrentProcess,
};
use windows::core::PCWSTR;

#[derive(Debug, Deserialize, Serialize)]
pub struct Slot {
    pub key: String,
    pub value: u64,
    pub valid: bool,
}

pub fn slots(reply: &serde_json::Value) -> Result<Vec<Slot>> {
    Ok(serde_json::from_value(reply["slots"].clone())?)
}

pub fn slot(reply: &serde_json::Value, key: &str) -> Result<Slot> {
    slots(reply)?
        .into_iter()
        .find(|slot| slot.key == key)
        .ok_or_else(|| "missing fixture slot".into())
}

fn event(name: Option<&str>) -> Result<u64> {
    let name = name.map(|name| name.encode_utf16().chain(Some(0)).collect::<Vec<_>>());
    Ok(native::value(unsafe {
        CreateEventW(
            None,
            true,
            false,
            name.as_ref()
                .map_or(PCWSTR::null(), |name| PCWSTR(name.as_ptr())),
        )
    }?))
}

fn snapshot(handles: &BTreeMap<String, u64>) -> serde_json::Value {
    json!({"slots": handles.iter().map(|(key, &value)| Slot {
        key: key.clone(), value, valid: native::valid(native::handle(value)),
    }).collect::<Vec<_>>()})
}

pub fn run() -> Result<()> {
    let mut input = BufReader::new(std::io::stdin().lock());
    let init = owned::read_line(&mut input)?.ok_or("no target gate")?;
    let namespace = init["namespace"].as_str().ok_or("no fixture namespace")?;
    ensure(
        namespace
            .strip_prefix("Local\\Argus.HandleFixture.")
            .is_some_and(|suffix| {
                !suffix.is_empty()
                    && suffix
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '-')
            }),
        "invalid fixture namespace",
    )?;
    let target_name = format!("{namespace}.target");
    let mut handles = BTreeMap::new();
    handles.insert("target".to_owned(), event(Some(&target_name))?);
    handles.insert(
        "other".to_owned(),
        event(Some(&format!("{namespace}.other")))?,
    );
    handles.insert(
        "prefix".to_owned(),
        event(Some(&format!("{target_name}.extra")))?,
    );
    handles.insert("unnamed".to_owned(), event(None)?);
    handles.insert(
        "mutex".to_owned(),
        native::value(unsafe { CreateMutexW(None, false, None) }?),
    );
    handles.insert(
        "timer".to_owned(),
        native::value(unsafe { CreateWaitableTimerW(None, true, None) }?),
    );
    let semaphore_name: Vec<u16> = format!("{namespace}.semaphore")
        .encode_utf16()
        .chain(Some(0))
        .collect();
    handles.insert(
        "semaphore".to_owned(),
        native::value(unsafe { CreateSemaphoreW(None, 0, 1, PCWSTR(semaphore_name.as_ptr())) }?),
    );
    let file = std::env::current_exe()?
        .parent()
        .ok_or("missing target directory")?
        .join(format!("fixture-data-{}.bin", std::process::id()));
    for key in ["file_a", "file_b"] {
        let opened = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(&file)?;
        handles.insert(
            key.to_owned(),
            native::value(windows::Win32::Foundation::HANDLE(opened.into_raw_handle())),
        );
    }
    let unique_file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(file.with_extension("unique.bin"))?;
    handles.insert(
        "file_unique".into(),
        native::value(windows::Win32::Foundation::HANDLE(
            unique_file.into_raw_handle(),
        )),
    );
    let identity = native::identity(unsafe { GetCurrentProcess() })?;
    owned::reply(json!({"ready":true,"elevated":identity.elevated}))?;
    // These raw values live only in this disposable target. Process exit owns
    // their cleanup; a remote close must not leave an RAII double-close behind.
    let mut retained = Vec::new();
    while let Some(command) = owned::read_line(&mut input)? {
        match command["op"].as_str() {
            Some("appear") => {
                handles.insert("late".into(), event(Some(&format!("{namespace}.late")))?);
                owned::reply(snapshot(&handles))?;
            }
            Some("replaceTarget") => {
                let old = handles["target"];
                if native::valid(native::handle(old)) {
                    unsafe { CloseHandle(native::handle(old)) }?;
                }
                let mut filled = false;
                for _ in 0..8192 {
                    let value = event(None)?;
                    retained.push(value);
                    if value == old {
                        filled = true;
                        break;
                    }
                }
                ensure(filled, "old fixture slot not filled")?;
                handles.insert("target".into(), event(Some(&target_name))?);
                owned::reply(snapshot(&handles))?;
            }
            Some("snapshot") => owned::reply(snapshot(&handles))?,
            Some("namedSnapshot") => {
                // A live numeric slot can now refer to a different fixture object.
                // Read the object actually there without creating another reference.
                let mut result = snapshot(&handles);
                for key in ["target", "prefix", "other", "semaphore"] {
                    let Some(&value) = handles.get(key) else {
                        continue;
                    };
                    let handle = native::handle(value);
                    if native::valid(handle) {
                        result["objects"][key] = json!(native::object(handle)?);
                    }
                }
                owned::reply(result)?;
            }
            Some("alias") => {
                let duplicate =
                    native::duplicate(unsafe { GetCurrentProcess() }, handles["target"])?;
                handles.insert("alias".into(), native::value(duplicate.0));
                std::mem::forget(duplicate);
                owned::reply(snapshot(&handles))?;
            }
            Some("reopen") => {
                let old = handles["target"];
                ensure(
                    native::valid(native::handle(old)),
                    "fixture target was already closed",
                )?;
                unsafe { CloseHandle(native::handle(old)) }?;
                let same = command["sameObject"]
                    .as_bool()
                    .ok_or("missing reopen mode")?;
                let mut replacement = 0;
                let mut attempts = 0;
                // Retaining nonmatching slots bounds work and permits the
                // allocator to reach the freed slot rather than guessing it.
                for _ in 0..8192 {
                    attempts += 1;
                    let candidate = event(same.then_some(target_name.as_str()))?;
                    if candidate == old {
                        replacement = candidate;
                        break;
                    }
                    retained.push(candidate);
                }
                if replacement == 0 {
                    handles.remove("target");
                } else {
                    handles.insert("target".into(), replacement);
                }
                owned::reply(
                    json!({"reused":replacement == old,"attempts":attempts,"old":old,"new":replacement}),
                )?;
            }
            Some("reopenFile") => {
                let unique = command["unique"] == true;
                let key = if unique { "file_unique" } else { "file_a" };
                let path = if unique {
                    file.with_extension("unique.bin")
                } else {
                    file.clone()
                };
                let old = handles[key];
                unsafe { CloseHandle(native::handle(old)) }?;
                let mut replacement = 0;
                let start = retained.len();
                for _ in 0..8192 {
                    let opened = std::fs::OpenOptions::new()
                        .read(true)
                        .write(true)
                        .open(&path)?;
                    let candidate =
                        native::value(windows::Win32::Foundation::HANDLE(opened.into_raw_handle()));
                    if candidate == old {
                        replacement = candidate;
                        break;
                    }
                    retained.push(candidate);
                }
                if unique {
                    // Keep only the replacement File at the time of recheck.
                    for extra in retained.drain(start..) {
                        unsafe { CloseHandle(native::handle(extra)) }?;
                    }
                }
                if replacement == 0 {
                    handles.remove(key);
                } else {
                    handles.insert(key.into(), replacement);
                }
                owned::reply(json!({"reused":replacement == old,"old":old,"new":replacement}))?;
            }
            _ => return Err("unknown fixture-only target command".into()),
        }
    }
    Ok(())
}
