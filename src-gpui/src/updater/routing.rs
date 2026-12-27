//! Pick a first-party source before trying any third-party proxy.
use super::{Failed, ReleaseSource, Update, UpdateChannel, find, now_ms};
use crate::update_transport::Policy;
use futures_util::future::{Either, select};
use serde::{Deserialize, Serialize};
use std::future::Future;
use std::path::Path;
use std::time::{Duration, Instant};

const RECENT_MS: i64 = 7 * 24 * 60 * 60 * 1000;
const HEAD_START: Duration = Duration::from_secs(2);

pub(super) fn policy(order: &[ReleaseSource]) -> Policy {
    Policy {
        mirror_only: matches!(order, [ReleaseSource::Official]),
        automatic: order.len() > 1,
    }
}

#[derive(Default, Serialize, Deserialize)]
pub(super) struct History {
    manifest: Option<Success>,
    installer: Option<Success>,
}

#[derive(Serialize, Deserialize)]
struct Success {
    mirror: bool,
    at: i64,
    elapsed_ms: u64,
}

impl Success {
    fn new(source: &ReleaseSource, started: Instant) -> Option<Self> {
        let mirror = match source {
            ReleaseSource::GitHub => false,
            ReleaseSource::Official => true,
            ReleaseSource::Proxy(_) => return None,
        };
        Some(Self {
            mirror,
            at: now_ms(),
            elapsed_ms: started.elapsed().as_millis() as u64,
        })
    }
}

impl History {
    pub(super) fn load(path: Option<&Path>) -> Self {
        path.and_then(|p| {
            let info = p.symlink_metadata().ok()?;
            if !info.is_file() || info.len() > 1024 {
                return None;
            }
            serde_json::from_slice(&std::fs::read(p).ok()?).ok()
        })
        .unwrap_or_default()
    }

    fn save(&self, path: Option<&Path>) {
        if let Some(path) = path
            && let Some(parent) = path.parent()
            && std::fs::create_dir_all(parent).is_ok()
            && let Ok(mut f) = tempfile::NamedTempFile::new_in(parent)
            && serde_json::to_writer(&mut f, self).is_ok()
        {
            let _ = f.persist(path);
        }
    }

    pub(super) fn remember(
        &mut self,
        path: Option<&Path>,
        source: &ReleaseSource,
        started: Instant,
        installer: bool,
    ) {
        if path.is_none() {
            return;
        }
        if let Some(s) = Success::new(source, started) {
            if installer {
                self.installer = Some(s);
            } else {
                self.manifest = Some(s);
            }
            self.save(path);
        }
    }

    pub(super) fn prefer(&self, order: &mut [ReleaseSource], installer: bool, now: i64) {
        let preferred = if installer {
            &self.installer
        } else {
            &self.manifest
        };
        if let Some(success) = preferred
            && (0..RECENT_MS).contains(&now.saturating_sub(success.at))
            && let [a, b, ..] = order
            && matches!(
                (&*a, &*b),
                (ReleaseSource::Official, ReleaseSource::GitHub)
                    | (ReleaseSource::GitHub, ReleaseSource::Official)
            )
            && matches!(a, ReleaseSource::Official) != success.mirror
        {
            std::mem::swap(a, b);
        }
    }
}

// Give the preferred origin a head start. Failure wakes the other immediately.
// Drop a losing request, but keep waiting for a slow success after a fast error.
async fn first<T, E>(
    a: impl Future<Output = Result<T, E>>,
    b: impl Future<Output = Result<T, E>>,
    delay: Duration,
) -> Result<(usize, T), [E; 2]> {
    let mut a = std::pin::pin!(a);
    let mut b = std::pin::pin!(b);
    let timer = std::pin::pin!(tokio::time::sleep(delay));
    if let Either::Left((result, _)) = select(&mut a, timer).await {
        return match result {
            Ok(value) => Ok((0, value)),
            Err(e) => b.await.map(|value| (1, value)).map_err(|other| [e, other]),
        };
    }
    match select(&mut a, &mut b).await {
        Either::Left((Ok(value), _)) => Ok((0, value)),
        Either::Right((Ok(value), _)) => Ok((1, value)),
        Either::Left((Err(e), other)) => other
            .await
            .map(|value| (1, value))
            .map_err(|other| [e, other]),
        Either::Right((Err(e), other)) => other
            .await
            .map(|value| (0, value))
            .map_err(|other| [other, e]),
    }
}

pub(super) async fn lookup(
    channel: UpdateChannel,
    order: &[ReleaseSource],
) -> Result<(usize, Option<Update>, Instant), Vec<Failed>> {
    let policy = policy(order);
    let mut failures = Vec::new();
    let ask = async |source: &ReleaseSource| {
        let start = Instant::now();
        find(channel, source, policy)
            .await
            .map(|value| (value, start))
    };
    if let [
        ReleaseSource::GitHub | ReleaseSource::Official,
        ReleaseSource::GitHub | ReleaseSource::Official,
        ..,
    ] = order
    {
        match first(ask(&order[0]), ask(&order[1]), HEAD_START).await {
            Ok((index, (update, started))) => return Ok((index, update, started)),
            Err(errors) => failures.extend(errors),
        }
    }
    for (index, source) in order.iter().enumerate().skip(failures.len()) {
        match ask(source).await {
            Ok((update, start)) => return Ok((index, update, start)),
            Err(e) => failures.push(e),
        }
    }
    Err(failures)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::UpdateRoute;
    use crate::updater::sources::sources;

    #[test]
    fn first_party_preferences_expire_are_separate_and_never_promote_a_proxy() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("routes");
        let mut history = History::default();
        history.remember(Some(&path), &ReleaseSource::Official, Instant::now(), false);
        history.remember(Some(&path), &ReleaseSource::GitHub, Instant::now(), true);
        history.remember(
            Some(&path),
            &ReleaseSource::Proxy("https://example.org/private/".into()),
            Instant::now(),
            false,
        );
        let history = History::load(Some(&path));
        let now = now_ms();
        let original = sources(UpdateRoute::Auto, "https://example.org/");
        let mut order = original.clone();
        history.prefer(&mut order, false, now);
        assert_eq!(order[0], ReleaseSource::Official);
        assert_eq!(&order[2..], &original[2..]);
        history.prefer(&mut order, true, now);
        assert_eq!(order, original);
        history.prefer(&mut order, false, now + RECENT_MS);
        assert_eq!(order, original);
        for route in [
            UpdateRoute::Direct,
            UpdateRoute::Official,
            UpdateRoute::Proxy,
        ] {
            let mut pick = sources(route, "https://example.org/");
            let old = pick.clone();
            history.prefer(&mut pick, false, now);
            history.prefer(&mut pick, true, now);
            assert_eq!(pick, old);
            assert_eq!(policy(&pick).mirror_only, route == UpdateRoute::Official);
            assert!(!policy(&pick).automatic);
        }
    }

    #[test]
    fn a_fast_answer_uses_one_origin_a_stall_races_and_an_error_never_beats_a_success() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async {
            let never = std::future::pending::<Result<u8, u8>>;
            let ok = || async { Ok::<u8, u8>(9) };
            let err = || async { Err::<u8, u8>(3) };
            let unused = async { panic!("fallback was polled") };
            assert_eq!(first(ok(), unused, HEAD_START).await, Ok((0, 9)));
            assert_eq!(first(err(), ok(), HEAD_START).await, Ok((1, 9)));
            assert_eq!(
                first(never(), ok(), Duration::from_millis(1)).await,
                Ok((1, 9))
            );
            let slow = async {
                tokio::time::sleep(Duration::from_millis(8)).await;
                Ok::<u8, u8>(7)
            };
            assert_eq!(
                first(slow, err(), Duration::from_millis(1)).await,
                Ok((0, 7))
            );
            assert_eq!(
                first(err(), async { Err::<u8, u8>(4) }, Duration::ZERO).await,
                Err([3, 4])
            );
        });
    }
}
