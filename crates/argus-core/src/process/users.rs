//! The optional user name column. WTS returns primary-token SIDs in one
//! enumeration, including processes that do not run as the session user.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::time::{Duration, Instant};
use windows::Win32::Security::{GetLengthSid, IsValidSid};
use windows::Win32::System::RemoteDesktop::{WTSEnumerateProcessesW, WTSFreeMemory};

/// PID and session. The sampler checks the NT creation time on both sides
/// of the whole read, including a possible service round trip.
pub type Key = (u32, u32);

#[derive(Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Account {
    pub name: String,
    pub domain: String,
}

pub type Entry = (Key, Arc<Account>);
pub type Lookup = fn(&[Key]) -> Vec<Entry>;
type Accounts = HashMap<Key, Arc<Account>>;
type Names = HashMap<Key, Arc<str>>;

/// Keep the short Task Manager spelling unless two accounts share a name.
fn display_names(processes: &Accounts) -> Names {
    let accounts: HashSet<_> = processes.values().map(Arc::as_ref).collect();
    let mut counts = HashMap::new();
    for account in &accounts {
        *counts.entry(account.name.to_lowercase()).or_insert(0) += 1;
    }
    let names: HashMap<_, Arc<str>> = accounts
        .into_iter()
        .map(|account| {
            let Account { name, domain } = account;
            let text = if !domain.is_empty() && counts[&name.to_lowercase()] > 1 {
                Arc::from(format!(r"{domain}\{name}"))
            } else {
                Arc::from(name.as_str())
            };
            (account, text)
        })
        .collect();
    processes
        .iter()
        .map(|(&key, account)| (key, names[account.as_ref()].clone()))
        .collect()
}

/// Only resolve accounts for the requested processes. The service uses
/// this same WTS read under its own identity, without opening any tokens.
pub fn query(keys: &[Key]) -> Option<Vec<Entry>> {
    let wanted = keys.iter().copied().collect::<HashSet<_>>();
    enumerate(|key| wanted.contains(&key)).map(|accounts| accounts.into_iter().collect())
}

fn enumerate(include: impl Fn(Key) -> bool) -> Option<Accounts> {
    let mut list = std::ptr::null_mut();
    let mut count = 0;
    unsafe { WTSEnumerateProcessesW(None, 0, 1, &mut list, &mut count) }.ok()?;
    if list.is_null() {
        return None;
    }
    let mut processes = HashMap::new();
    // The SID bytes are borrowed only while the WTS buffer is alive. Resolve
    // each distinct SID once, including those a domain controller can't map.
    let mut accounts = HashMap::new();
    for info in unsafe { std::slice::from_raw_parts(list, count as usize) } {
        let key = (info.ProcessId, info.SessionId);
        if key.0 == 0 || !include(key) {
            continue;
        }
        let sid = info.pUserSid;
        if sid.0.is_null() || !unsafe { IsValidSid(sid) }.as_bool() {
            continue;
        }
        let bytes =
            unsafe { std::slice::from_raw_parts(sid.0.cast::<u8>(), GetLengthSid(sid) as usize) };
        let account = accounts.entry(bytes).or_insert_with(|| {
            let (name, domain) = unsafe { crate::details::account_parts(sid) }?;
            (!name.is_empty()).then(|| Arc::new(Account { name, domain }))
        });
        if let Some(account) = account {
            processes.insert(key, account.clone());
        }
    }
    unsafe { WTSFreeMemory(list.cast()) };
    Some(processes)
}

fn fill_missing(
    local: &mut Accounts,
    mut keys: Vec<Key>,
    lookup: impl FnOnce(&[Key]) -> Vec<Entry>,
) {
    keys.retain(|key| !local.contains_key(key));
    if keys.is_empty() {
        return;
    }
    keys.sort_unstable();
    keys.dedup();
    for (key, account) in lookup(&keys) {
        if !account.name.is_empty() && keys.binary_search(&key).is_ok() {
            local.entry(key).or_insert(account);
        }
    }
}

struct Reading {
    started: Instant,
    finished: Instant,
    names: Names,
}

pub(super) struct Reader {
    ask: SyncSender<Vec<Key>>,
    replies: Receiver<Option<Reading>>,
    asked: Instant,
    pending: bool,
    changed: bool,
    next: Option<Reading>,
    latest: Option<Reading>,
}

impl Reader {
    pub(super) fn new(fallback: Option<Lookup>, initial: Vec<Key>) -> Option<Self> {
        let (ask, requests) = mpsc::sync_channel(1);
        let (reply, replies) = mpsc::sync_channel(1);
        std::thread::Builder::new()
            .name("argus-process-users".into())
            .spawn(move || {
                crate::privilege::lower_current_thread_priority();
                for keys in requests {
                    let started = Instant::now();
                    let local = enumerate(|_| true);
                    let available = local.is_some();
                    let mut accounts = local.unwrap_or_default();
                    if let Some(lookup) = fallback {
                        fill_missing(&mut accounts, keys, lookup);
                    }
                    let reading = (available || !accounts.is_empty()).then(|| Reading {
                        started,
                        finished: Instant::now(),
                        names: display_names(&accounts),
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
        ask.try_send(initial).ok()?;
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

    pub(super) fn refresh(&mut self, background: bool, keys: impl Iterator<Item = Key>) {
        if background || self.pending || self.next.is_some() {
            return;
        }
        // Coalesce launches. Recheck a stable list occasionally for account
        // renames and transient lookup failures, not every sampling tick.
        let interval = if self.changed { 2 } else { 60 };
        if self.asked.elapsed() >= Duration::from_secs(interval)
            && self.ask.try_send(keys.collect()).is_ok()
        {
            self.asked = Instant::now();
            self.pending = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn account(name: &str, domain: &str) -> Arc<Account> {
        Arc::new(Account {
            name: name.into(),
            domain: domain.into(),
        })
    }

    #[test]
    fn only_missing_accounts_are_requested_and_domains_cover_both_sources() {
        let mut local = Accounts::from([
            ((10, 1), account("Alex", "Contoso")),
            ((20, 1), account("Morgan", "Contoso")),
        ]);
        fill_missing(&mut local, vec![(20, 1), (10, 1)], |_| {
            panic!("already complete")
        });
        fill_missing(
            &mut local,
            vec![(30, 2), (4, 0), (10, 1), (30, 2)],
            |keys| {
                assert_eq!(keys, &[(4, 0), (30, 2)]);
                vec![
                    ((4, 0), account("Morgan", "Contoso")),
                    ((30, 2), account("alex", "Fabrikam")),
                    ((10, 1), account("Wrong", "Contoso")),
                    ((30, 1), account("Wrong", "Contoso")),
                ]
            },
        );
        let names = display_names(&local);
        assert_eq!(names.len(), 4);
        assert_eq!(&*names[&(10, 1)], r"Contoso\Alex");
        assert_eq!(&*names[&(30, 2)], r"Fabrikam\alex");
        assert_eq!(&*names[&(20, 1)], "Morgan");
        assert!(Arc::ptr_eq(&names[&(20, 1)], &names[&(4, 0)]));
    }

    #[test]
    fn an_unavailable_service_leaves_local_names_intact() {
        let mut local = Accounts::from([((8, 2), account("Morgan", "Contoso"))]);
        let before = local.clone();
        fill_missing(&mut local, vec![(4, 0), (8, 2)], |_| Vec::new());
        assert_eq!(local, before);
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
