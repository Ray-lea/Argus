//! The optional user name column. WTS returns primary-token SIDs in one
//! enumeration, including processes that do not run as the session user.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::time::{Duration, Instant};
use windows::Win32::Security::{GetLengthSid, IsValidSid};
use windows::Win32::System::RemoteDesktop::{WTSEnumerateProcessesW, WTSFreeMemory};

type Names = HashMap<(u32, u32), Arc<str>>;

/// Keep the short Task Manager spelling unless two accounts share a name.
fn display_names(accounts: Vec<(String, String)>) -> Vec<Arc<str>> {
    let mut counts = HashMap::new();
    for (name, _) in &accounts {
        *counts.entry(name.to_lowercase()).or_insert(0) += 1;
    }
    accounts
        .into_iter()
        .map(|(name, domain)| {
            if !domain.is_empty() && counts[&name.to_lowercase()] > 1 {
                format!(r"{domain}\{name}").into()
            } else {
                name.into()
            }
        })
        .collect()
}

fn enumerate() -> Option<Names> {
    let mut list = std::ptr::null_mut();
    let mut count = 0;
    unsafe { WTSEnumerateProcessesW(None, 0, 1, &mut list, &mut count) }.ok()?;
    if list.is_null() {
        return None;
    }
    let mut accounts = Vec::new();
    let mut processes = Vec::with_capacity(count as usize);
    // The SID bytes are borrowed only while the WTS buffer is alive. Resolve
    // each distinct SID once, including those a domain controller can't map.
    let mut indices = HashMap::new();
    for info in unsafe { std::slice::from_raw_parts(list, count as usize) } {
        let sid = info.pUserSid;
        if sid.0.is_null() || !unsafe { IsValidSid(sid) }.as_bool() {
            continue;
        }
        let bytes =
            unsafe { std::slice::from_raw_parts(sid.0.cast::<u8>(), GetLengthSid(sid) as usize) };
        let index = indices.entry(bytes).or_insert_with(|| {
            let account = unsafe { crate::details::account_parts(sid) }?;
            if account.0.is_empty() {
                return None;
            }
            accounts.push(account);
            Some(accounts.len() - 1)
        });
        if let Some(index) = *index {
            processes.push(((info.ProcessId, info.SessionId), index));
        }
    }
    unsafe { WTSFreeMemory(list.cast()) };
    let names = display_names(accounts);
    Some(
        processes
            .into_iter()
            .map(|(key, index)| (key, names[index].clone()))
            .collect(),
    )
}

struct Reading {
    started: Instant,
    finished: Instant,
    names: Names,
}

pub(super) struct Reader {
    ask: SyncSender<()>,
    replies: Receiver<Option<Reading>>,
    asked: Instant,
    pending: bool,
    changed: bool,
    next: Option<Reading>,
    latest: Option<Reading>,
}

impl Reader {
    pub(super) fn new() -> Option<Self> {
        let (ask, requests) = mpsc::sync_channel(1);
        let (reply, replies) = mpsc::sync_channel(1);
        std::thread::Builder::new()
            .name("argus-process-users".into())
            .spawn(move || {
                crate::privilege::lower_current_thread_priority();
                for () in requests {
                    let started = Instant::now();
                    let reading = enumerate().map(|names| Reading {
                        started,
                        finished: Instant::now(),
                        names,
                    });
                    if reply.send(reading).is_err() {
                        break;
                    }
                }
            })
            .inspect_err(|e| {
                crate::diagnostics::warn("process user worker", crate::diagnostics::io(e))
            })
            .ok()?;
        ask.try_send(()).ok()?;
        Some(Self {
            ask,
            replies,
            asked: Instant::now(),
            pending: true,
            changed: false,
            next: None,
            latest: None,
        })
    }

    pub(super) fn poll(&mut self, snapshot: Instant) {
        self.changed = false;
        if self.pending
            && let Ok(reply) = self.replies.try_recv()
        {
            self.pending = false;
            self.next = reply;
        }
        // WTS supplies no creation time. Keep the previous reading until the
        // native snapshot *started* after this WTS call, even with prefetch.
        if self.next.as_ref().is_some_and(|r| r.finished <= snapshot) {
            self.latest = self.next.take();
        }
    }

    pub(super) fn name(&mut self, pid: u32, session: u32, first_seen: Instant) -> Option<Arc<str>> {
        // The same (PID, NT birth ticks) must also have been seen before
        // the enumeration. A new instance never inherits the old name.
        let Some(reading) = self.latest.as_ref().filter(|r| first_seen <= r.started) else {
            self.changed = true;
            return None;
        };
        reading.names.get(&(pid, session)).cloned()
    }

    pub(super) fn refresh(&mut self, background: bool) {
        if background || self.pending || self.next.is_some() {
            return;
        }
        // Coalesce launches. Recheck a stable list occasionally for account
        // renames and transient lookup failures, not every sampling tick.
        let interval = if self.changed { 2 } else { 60 };
        if self.asked.elapsed() >= Duration::from_secs(interval) && self.ask.try_send(()).is_ok() {
            self.asked = Instant::now();
            self.pending = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_ambiguous_account_names_need_a_domain() {
        let names = display_names(vec![
            ("Alex".into(), "Contoso".into()),
            ("alex".into(), "Fabrikam".into()),
            ("Morgan".into(), "Contoso".into()),
        ]);
        assert_eq!(&*names[0], r"Contoso\Alex");
        assert_eq!(&*names[1], r"Fabrikam\alex");
        assert_eq!(&*names[2], "Morgan");
    }

    #[test]
    fn a_reading_must_fall_between_observations_of_the_same_instance() {
        let (ask, _requests) = mpsc::sync_channel(1);
        let (reply, replies) = mpsc::sync_channel(1);
        let started = Instant::now();
        let finished = started + Duration::from_millis(10);
        let mut reader = Reader {
            ask,
            replies,
            asked: started,
            pending: true,
            changed: false,
            next: None,
            latest: None,
        };
        reply
            .send(Some(Reading {
                started,
                finished,
                names: HashMap::from([((42, 1), "Alex".into())]),
            }))
            .unwrap();
        reader.poll(started);
        assert!(reader.name(42, 1, started).is_none());
        reader.poll(finished);
        assert_eq!(reader.name(42, 1, started).as_deref(), Some("Alex"));
        assert!(reader.name(42, 2, started).is_none());
        assert!(reader.name(43, 1, started).is_none());
        assert!(!reader.changed);
        assert!(reader.name(42, 1, finished).is_none());
        assert!(reader.changed);
    }
}
