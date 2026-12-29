//! Read-only complement to the host's WTS account lookup.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use argus_core::actions::ActionError;
use argus_core::process::users::{self, Entry, Key};

use crate::protocol::{MAX_PROCESS_USERS, ProcessUsersOp, Reply};

pub(crate) fn read(keys: &[Key]) -> Reply {
    // A slow domain lookup must not occupy the entire pipe worker pool.
    static READING: Mutex<()> = Mutex::new(());
    let Ok(_guard) = READING.try_lock() else {
        return Reply::Error(ActionError::Refused);
    };
    match users::query(keys) {
        Some(accounts) => Reply::ProcessUsers(accounts),
        None => Reply::Error(ActionError::Failed),
    }
}

/// Called on the host's account reader, with sorted, unique PID/session
/// pairs. The entire refresh shares one deadline, even on large machines.
pub fn process_user_names(keys: &[Key]) -> Vec<Entry> {
    batches(keys, |batch, timeout| {
        crate::service()
            .call(crate::PIPE_NAME, ProcessUsersOp(batch.to_vec()), timeout)
            .ok()
            .flatten()
    })
}

fn batches(
    keys: &[Key],
    mut request: impl FnMut(&[Key], Duration) -> Option<Vec<Entry>>,
) -> Vec<Entry> {
    let deadline = Instant::now() + Duration::from_secs(2);
    let mut result = Vec::new();
    for batch in keys.chunks(MAX_PROCESS_USERS) {
        let Some(timeout) = deadline.checked_duration_since(Instant::now()) else {
            break;
        };
        let Some(entries) = request(batch, timeout) else {
            break;
        };
        result.extend(
            entries
                .into_iter()
                .filter(|(key, _)| batch.binary_search(key).is_ok()),
        );
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{MAX_FRAME, MAX_REPLY, Operation, Request, RpcOperation};
    use std::sync::Arc;

    fn entry(key: Key) -> Entry {
        (
            key,
            Arc::new(users::Account {
                name: "Alex".into(),
                domain: "Contoso".into(),
            }),
        )
    }

    #[test]
    fn batches_keep_only_requested_answers_and_stop_on_failure() {
        let keys = (1..=MAX_PROCESS_USERS as u32 * 3)
            .map(|pid| (pid, 0))
            .collect::<Vec<_>>();
        let mut calls = 0;
        let got = batches(&keys, |batch, timeout| {
            assert!(timeout <= Duration::from_secs(2));
            assert_eq!(batch.len(), MAX_PROCESS_USERS);
            calls += 1;
            (calls == 1).then(|| {
                vec![
                    entry(batch[0]),
                    entry((1, 2)),
                    entry(keys[MAX_PROCESS_USERS]),
                ]
            })
        });
        assert_eq!(calls, 2);
        assert_eq!(got, vec![entry((1, 0))]);
        assert!(batches(&[], |_, _| panic!("empty request")).is_empty());
        assert!(batches(&keys, |_, _| None).is_empty());
    }

    #[test]
    fn both_frames_are_bounded_and_invalid_requests_are_refused() {
        for keys in [
            vec![],
            vec![(0, 0)],
            vec![(1, 1); 2],
            vec![(7, 1), (4, 0)],
            (1..=MAX_PROCESS_USERS as u32 + 1)
                .map(|pid| (pid, 0))
                .collect(),
        ] {
            assert!(Operation::ProcessUsers { keys }.validate().is_err());
        }
        assert!(
            serde_json::from_str::<Operation>(
                r#"{"op":"processUsers","keys":[[4,0]],"extra":true}"#
            )
            .is_err()
        );
        let keys: Vec<_> = (0..MAX_PROCESS_USERS as u32)
            .rev()
            .map(|i| (u32::MAX - i, u32::MAX))
            .collect();
        let operation = ProcessUsersOp(keys.clone()).into_operation();
        assert!(operation.validate().is_ok());
        let frame = serde_json::to_vec(&Request {
            protocol: crate::PROTOCOL,
            operation,
        })
        .unwrap();
        assert!(frame.len() <= MAX_FRAME);
        let account = Arc::new(users::Account {
            name: "\u{1}".repeat(256),
            domain: "\u{1}".repeat(256),
        });
        let reply =
            Reply::ProcessUsers(keys.into_iter().map(|key| (key, account.clone())).collect());
        let bytes = serde_json::to_vec(&reply).unwrap();
        assert!(bytes.len() <= MAX_REPLY);
        let decoded = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(
            ProcessUsersOp::parse_reply(decoded).unwrap().len(),
            MAX_PROCESS_USERS
        );
        assert!(ProcessUsersOp::parse_reply(Reply::Done).is_err());
    }
}
