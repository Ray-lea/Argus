//! In-app updates from GitHub Releases.
//!
//! A background thread checks a minute after start and then daily. An update
//! is downloaded right away but installed only when the user asks, because
//! installing exits Argus. Each channel has a manifest attached to the latest
//! stable release (`latest.json`, `beta.json`, written by the release
//! workflow), fetched from GitHub, the official mirror, or a GitHub proxy. The
//! installer must carry a signature from the key in resources/app.json that also
//! covers its version (the trusted comment's `version:`), so a proxy can
//! withhold an update but not alter or downgrade one. Builds that list
//! post-quantum keys also check the ML-DSA signature beside it
//! (update_signature.rs). The release notes the update dialog shows are signed
//! the same way; notes that fail the check are not shown. From 0.9.0 the
//! checks read `latest-v2.json` (`beta-v2.json`), which lists the notes by
//! language instead of carrying them: once a newer release is found, the file
//! of the interface's language (`release-notes.<locale>.json`) is downloaded
//! from that release. latest.json stays for earlier copies, which take 512 KiB
//! of notes at most, and for sources without the new manifest.
//!
//! A downloaded installer is kept in the app's local data folder together
//! with what the dialog shows about it, so it survives a restart. It is
//! checked again when Argus starts and right before it runs, and removed once
//! its version is installed.
//!
//! The sources of a release are in `updater/sources.rs`, its signed notes in
//! `updater/notes.rs`, and the hold on an installer about to start in
//! `updater/held.rs`; the checks, the kept installer's record and the
//! installation are here.

mod held;
mod notes;
mod routing;
mod sources;

use std::borrow::Cow;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::native_runtime::{Host, HostEvent};
use crate::update_signature::{Signatures, TrustedKeys, verify_update};
use crate::update_state::{Inner, Ready};
pub use crate::update_state::{InstallError, ReleaseEntry, UpdatePhase, UpdateStatus, Updates};
use crate::update_transport::{Partial, Policy, Update};
use argus_core::tr;
use argus_update_signature::{Arch, Artifact};
use serde::{Deserialize, Serialize};

use crate::settings::{UpdateChannel, UpdateRoute};
use futures_util::future::{Either, select};
use held::Held;
#[cfg(test)]
pub(crate) use notes::fuzz_manifest;
pub(crate) use notes::{MAX_NOTES_FILE_BYTES, open_notes, signed_notes, signed_notes_in};
use notes::{
    SPLIT_NOTES, SignedNotes, SplitNotes, listed_locales, notes_for, notes_language,
    notes_to_relocalize, pick_locale, split_notes, split_notes_in,
};
pub(crate) use sources::REPO;
#[cfg(test)]
pub(crate) use sources::fuzz_text;
use sources::{Failed, ReleaseSource, file_name, join, signature_error, sources};
pub use sources::{PROXY_PRESETS, normalize_proxy};

/// Passed to the app the installer relaunches.
pub const UPDATED_ARG: &str = "--updated";
/// Left by an update started while the window was hidden: the relaunched app
/// stays in the tray.
const RELAUNCH_HIDDEN: &str = "relaunch-hidden";
/// The kept installer and what is known about it, in the app's local data folder.
const UPDATES_DIR: &str = "updates";
const PENDING: &str = "pending.json";

const FIRST_CHECK: Duration = Duration::from_secs(60);

/// Whether a check the user did not ask for may run: the daily one, or one
/// after a channel change. Only once the user has been through onboarding at
/// least once (finished or skipped) and left automatic checks on. Any
/// finished onboarding counts, not only the current version: a later
/// onboarding version must not stop the checks of a user who stays in the
/// tray and does not open the window to see it. "Check now" does not use
/// this, so it still runs during onboarding and with automatic checks off.
pub(crate) fn unasked_checks_allowed(update_check: bool, onboarding_completed: u32) -> bool {
    update_check && onboarding_completed > 0
}

/// A background check runs when checks unasked for may, and its time has come.
fn background_check_due(
    update_check: bool,
    onboarding_completed: u32,
    now_ms: i64,
    next_check_ms: i64,
) -> bool {
    unasked_checks_allowed(update_check, onboarding_completed) && now_ms >= next_check_ms
}

const TICK: Duration = Duration::from_secs(3600);
const CHECK_EVERY_MS: i64 = 24 * 3600 * 1000;
const RETRY_AFTER_MS: i64 = 6 * 3600 * 1000;
const MANIFEST_TIMEOUT: Duration = Duration::from_secs(15);
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(300);
const PROGRESS_EVERY: Duration = Duration::from_millis(250);

/// A downloaded installer kept for later, saved as `pending.json`.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Pending {
    version: String,
    channel: UpdateChannel,
    /// The installer's file name in the updates folder.
    file: String,
    signature: String,
    /// Kept by releases that check post-quantum signatures; older records have none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pq_signature: Option<String>,
    date: Option<i64>,
    signed_notes: Option<SignedNotes>,
    source: Option<String>,
    /// When `signed_notes` came from a language's file: the languages the
    /// release has files for. Records before 0.9 have none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    notes_locales: Option<Vec<String>>,
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

/// What this machine's installer is signed as.
const INSTALLER: Artifact = Artifact::Installer(Arch::current());

/// Whether this image is a portable download rather than the installation:
/// the installed argus.exe, or a copy made from it (an administrator start's,
/// or the Task Manager replacement's), neither of which has the uninstaller
/// beside it. A portable download stays portable wherever it runs, even beside
/// another installation's uninstaller, and so does the Task Manager copy of
/// one when Argus is not installed.
fn is_portable(id: &str) -> bool {
    let Ok(exe) = std::env::current_exe() else {
        return true;
    };
    let installed = crate::autostart::installed(argus_app::config::product_name());
    let admin_source = argus_service::admin::is_copy(&exe, id)
        .then(|| argus_service::admin::source(id))
        .flatten();
    !installed_image(
        &exe,
        installed.as_deref(),
        admin_source.as_deref(),
        argus_service::taskmgr::is_interface_copy(&exe),
    )
}

/// `exe` is the installed image, an administrator copy of it, or a Task
/// Manager interface copy while Argus is installed. A portable download sets
/// the replacement up too: with no installation, the copy is the portable
/// download's, and its installer would put a second Argus in Program Files
/// while the portable download stays as it was.
fn installed_image(
    exe: &Path,
    installed: Option<&Path>,
    admin_source: Option<&Path>,
    task_manager_copy: bool,
) -> bool {
    let same = |a: &Path, b: &Path| {
        let full = |p: &Path| fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
        full(a)
            .to_string_lossy()
            .eq_ignore_ascii_case(&full(b).to_string_lossy())
    };
    installed.is_some_and(|installed| {
        task_manager_copy
            || same(exe, installed)
            || admin_source.is_some_and(|source| same(source, installed))
    })
}

/// Read-only package check, before single-instance routing or a window.
/// Exit 0 means an installed image, 1 a portable one.
pub fn run_mode() -> Option<i32> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    args.first()
        .is_some_and(|a| a == "--argus-updater-check")
        .then(|| {
            if args.len() == 1 {
                i32::from(is_portable(argus_app::config::identifier()))
            } else {
                87
            }
        })
}

/// The updates of this run, and whether they are checked for (`start`).
/// `settings_unread`: the saved settings could not be read at start
/// (`SettingsStore::unread`).
pub fn init_updates(identifier: &str, settings_unread: bool) -> (Updates, bool) {
    let portable = is_portable(identifier);
    let key_empty = argus_app::config::manifest()["updater"]["pubkey"]
        .as_str()
        .unwrap_or_default()
        .is_empty();
    let disabled = disabled_reason(cfg!(debug_assertions), key_empty, settings_unread);
    let status = UpdateStatus {
        state: if disabled.is_some() {
            UpdatePhase::Disabled
        } else {
            UpdatePhase::Idle
        },
        error: disabled.clone(),
        portable,
        ..Default::default()
    };
    // Only an installation that checks for updates has a kept installer to
    // read back first (`start`).
    let restored = tokio::sync::watch::Sender::new(disabled.is_some() || portable);
    (
        Updates(Mutex::new(Inner::new(status)), restored),
        disabled.is_none(),
    )
}

/// Why this run looks for no update, as the updates card says it; None when
/// it does. Settings that could not be read say whether to look, where from
/// and through what: neither the checks nor the restoring of an installer
/// an update kept (`restore`) go by the defaults, but wait for a later
/// start to read them.
fn disabled_reason(dev_build: bool, key_empty: bool, settings_unread: bool) -> Option<String> {
    if settings_unread {
        Some(tr!("app.settingsUnread"))
    } else if dev_build {
        Some(tr!("updater.devBuild"))
    } else if key_empty {
        Some(tr!("updater.noPublicKey"))
    } else {
        None
    }
}

pub fn start(app: &Host) {
    let portable = app.updates().0.lock().unwrap().status.portable;
    let host = app.clone();
    spawn_worker(
        std::thread::Builder::new().name("argus-updates".into()),
        app.updates(),
        move || {
            let app = host;
            if !portable {
                restore(&app);
                app.updates().1.send_replace(true);
            }
            std::thread::sleep(FIRST_CHECK);
            loop {
                let settings = app.settings().get();
                let next_check = app.updates().0.lock().unwrap().next_check;
                let due = background_check_due(
                    settings.update_check,
                    settings.onboarding,
                    now_ms(),
                    next_check,
                );
                if due {
                    crate::async_runtime::block_on(check(&app));
                }
                std::thread::sleep(TICK);
            }
        },
    );
}

/// Runs `work` on a thread from `builder`. Without that thread nothing reads
/// the installer kept from the last run back (`restore`), so checks must not
/// wait for it (`restored`).
fn spawn_worker(
    builder: std::thread::Builder,
    updates: &Updates,
    work: impl FnOnce() + Send + 'static,
) {
    if builder.spawn(work).is_err() {
        updates.1.send_replace(true);
    }
}

pub fn status(app: &Host) -> UpdateStatus {
    app.updates().0.lock().unwrap().told()
}

/// Tells the interface and the tray icon where the updates stand.
fn publish(app: &Host) {
    tell(app.updates(), |status| {
        app.emit(HostEvent::UpdateStatus(status.clone()));
        let offered = status
            .version
            .as_deref()
            .filter(|_| matches!(status.state, UpdatePhase::Ready | UpdatePhase::Available));
        crate::shell::set_tray_update(app, offered);
    });
}

/// Hands on the status as it is now, one caller at a time. Two threads (a
/// check and an installation) that change it one after the other reach this in
/// either order: each hands on what holds by then, so that the last one told
/// is the current one. Not to be called with the updates locked.
fn tell(updates: &Updates, hand_on: impl FnOnce(&UpdateStatus)) {
    static TURN: Mutex<()> = Mutex::new(());
    let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    let status = updates.0.lock().unwrap().told();
    hand_on(&status);
}

fn update_status(app: &Host, f: impl FnOnce(&mut Inner)) {
    f(&mut app.updates().0.lock().unwrap());
    publish(app);
}

/// Applies what a check of `generation` found, unless that no longer applies
/// (`Inner::current`). Returns whether it did.
fn update_found(app: &Host, generation: u64, f: impl FnOnce(&mut Inner)) -> bool {
    {
        let mut inner = app.updates().0.lock().unwrap();
        if !inner.current(generation) {
            return false;
        }
        f(&mut inner);
    }
    publish(app);
    true
}

/// Forgets a downloaded update, e.g. after switching channels; a check under
/// way drops what it finds, and looks again only if a check is asked for
/// meanwhile (`Inner::begin_check`).
pub fn reset(app: &Host) {
    let mut forgot = false;
    update_status(app, |inner| forgot = inner.reset());
    if forgot {
        discard(app);
    }
}

pub fn reroute(app: &Host) {
    app.updates().0.lock().unwrap().reroute.send_replace(());
}

/// Downloads the offered release's notes again in the new interface language
/// (`crate::catalog::set_locale`). The dialog keeps the notes it has until
/// those pass, and keeps them when they do not.
pub fn language_changed(app: &Host) {
    let offered = status(app).version;
    let interface = argus_core::i18n::locale().tag();
    let wanted = notes_to_relocalize(
        SPLIT_NOTES.lock().unwrap().as_ref(),
        offered.as_deref(),
        interface,
    );
    let Some((version, listed)) = wanted else {
        return;
    };
    let handle = app.clone();
    crate::async_runtime::spawn(async move { relocalize(&handle, version, listed).await });
}

async fn relocalize(app: &Host, version: String, listed: Vec<String>) {
    let mut changed = app.updates().0.lock().unwrap().reroute.subscribe();
    let settings = app.settings().get();
    let mut order = sources(settings.update_route, &settings.update_proxy);
    let history = history_path(app, settings.update_route);
    routing::History::load(history.as_deref()).prefer(&mut order, false, now_ms());
    let cancel = std::pin::pin!(changed.changed());
    let fetch = std::pin::pin!(split_notes_in(listed.clone(), &version, &order));
    let Either::Right((Some((signed, releases, locale)), _)) = select(cancel, fetch).await else {
        return;
    };
    // Switched again meanwhile: that switch asks for its own language.
    if pick_locale(&listed, argus_core::i18n::locale().tag()).as_deref() != Some(&locale) {
        return;
    }
    let mut kept = false;
    update_status(app, |inner| {
        if inner.status.version.as_deref() != Some(version.as_str()) {
            return;
        }
        inner.status.releases = Some(releases);
        kept = inner.ready.as_ref().is_some_and(|r| r.version == version);
    });
    if kept {
        renote(app, &version, signed);
    }
}

/// Puts `signed` in place of the notes kept with the downloaded installer of
/// `version`, so that the next start shows them too.
fn renote(app: &Host, version: &str, signed: SignedNotes) {
    if let Some(dir) = updates_dir(app) {
        renote_in(&dir, version, signed);
    }
}

fn renote_in(dir: &Path, version: &str, signed: SignedNotes) {
    let _folder = updates_folder();
    let record = dir.join(PENDING);
    let Some(mut pending) = fs::read_to_string(&record)
        .ok()
        .and_then(|text| serde_json::from_str::<Pending>(&text).ok())
        .filter(|p| p.version == version && p.notes_locales.is_some())
    else {
        return;
    };
    pending.signed_notes = Some(signed);
    if let Ok(bytes) = serde_json::to_vec(&pending) {
        let _ = write_new(&record, &bytes);
    }
}

/// The release `source` offers in `channel`: from the manifest that lists
/// the notes by language, or, where the source has none (a release before
/// 0.9.0, a mirror not yet updated), from the one that carries them. A
/// prerelease the stable channel's manifest names fails the source
/// (`Error::Prerelease`): the next one is asked, and an installer kept
/// meanwhile stays.
async fn find(
    channel: UpdateChannel,
    source: &ReleaseSource,
    policy: Policy,
) -> Result<Option<Update>, Failed> {
    let keys = TrustedKeys::embedded();
    let ask = |split: bool| -> Result<_, Failed> {
        Ok(crate::update_transport::check(
            source.manifest(channel, split).map_err(Failed::address)?,
            &keys,
            MANIFEST_TIMEOUT,
            channel == UpdateChannel::Beta,
            policy,
        ))
    };
    match ask(true)?.await {
        Err(e) if crate::update_transport::not_found(&e) => ask(false)?.await,
        found => found,
    }
    .map_err(|e| Failed::of(&e))
}

/// Whether `channel` offers `version`: the stable channel releases alone,
/// the beta channel prereleases as well.
fn offers(channel: UpdateChannel, version: &str) -> bool {
    channel == UpdateChannel::Beta
        || semver::Version::parse(version).is_ok_and(|version| version.pre.is_empty())
}

/// Checks the chosen channel and downloads a newer release. Does nothing while
/// another check, download or install is under way. With an update already
/// downloaded the check runs quietly: that update stays offered unless a
/// newer one replaces it. What it finds after a reset (another channel) is
/// dropped; it looks again only if a check was asked for since
/// (`Inner::begin_check`). Nothing it finds changes a starting install.
pub async fn check(app: &Host) {
    restored(app.updates()).await;
    // A quiet check leaves the state as it is, so the state alone cannot keep
    // two checks from running at once. Release builds abort on a panic, so
    // `checking` needs no guard against unwinding.
    let (begun, queued) = {
        let mut inner = app.updates().0.lock().unwrap();
        let before = inner.status.state;
        let begun = inner.begin_check();
        // Behind a check of the channel before, which looks again once it
        // ends: the state says checking.
        (begun, inner.status.state != before)
    };
    if queued {
        publish(app);
    }
    let Some(mut generation) = begun else {
        return;
    };
    loop {
        let (mut changed, previous) = {
            let inner = app.updates().0.lock().unwrap();
            (
                inner.reroute.subscribe(),
                inner.ready.as_ref().map(|_| inner.status.clone()),
            )
        };
        let interrupted = {
            let cancel = std::pin::pin!(changed.changed());
            let pass = std::pin::pin!(check_once(app, generation));
            matches!(select(cancel, pass).await, Either::Left(_))
        };
        if interrupted {
            let mut inner = app.updates().0.lock().unwrap();
            if inner.current(generation) {
                if let Some(status) = previous
                    && inner.ready.is_some()
                {
                    inner.status = status;
                }
                continue;
            }
        }
        // Told even when nothing else changed: a check asked for knows by
        // the count that it has ended (`UpdateStatus::checks_ended`).
        let mut again = None;
        update_status(app, |inner| again = inner.end_check(generation));
        match again {
            Some(next) => generation = next,
            None => break,
        }
    }
}

/// Waits until the installer kept from the last run has been read back
/// (`start`). What a check finds decides about that installer: a check
/// before it would not see it, so could not withdraw it, and `restore`,
/// finding that check under way, would leave it on disk to be offered at
/// the next start.
async fn restored(updates: &Updates) {
    // The sender lives as long as `updates`.
    let _ = updates.1.subscribe().wait_for(|done| *done).await;
}

async fn check_once(app: &Host, generation: u64) {
    let mut busy = false;
    let mut quiet = false;
    update_status(app, |inner| {
        // `checking` (asked for during the last pass) and `downloading` are
        // this check's own: `begin_check` lets only one run. After a reset
        // since this pass began (another channel) there is nothing to look
        // for, nor may the state say checking: nothing would end that.
        busy = inner.status.state == UpdatePhase::Disabled || !inner.current(generation);
        quiet = inner.ready.is_some();
        if !busy && !quiet {
            inner.status = UpdateStatus {
                state: UpdatePhase::Checking,
                portable: inner.status.portable,
                checked_at: inner.status.checked_at,
                ..Default::default()
            };
        }
    });
    if busy {
        return;
    }

    let settings = app.settings().get();
    let mut sources = sources(settings.update_route, &settings.update_proxy);
    let path = history_path(app, settings.update_route);
    let mut history = routing::History::load(path.as_deref());
    history.prefer(&mut sources, false, now_ms());
    // What each source said: for the dialog, and (`causes`) for the log.
    let mut failures = Vec::new();
    let mut causes = Vec::new();
    let found = routing::lookup(settings.update_channel, &sources).await;
    let now = now_ms();
    let (index, update, started) = match found {
        Ok(found) => found,
        Err(errors) => {
            for (source, e) in sources.iter().zip(errors) {
                failures.push(tr!(
                    "updater.sourceFailed",
                    source = source.label(),
                    error = e.shown
                ));
                causes.push(e.logged);
            }
            log::warn!("update check failed: {}", causes.join("; "));
            update_found(app, generation, |inner| {
                inner.next_check = now + RETRY_AFTER_MS;
                // A downloaded update can still be installed.
                if inner.ready.is_none() {
                    inner.status.state = UpdatePhase::Error;
                    inner.status.error = Some(join(&failures));
                    inner.status.checked_at = Some(now);
                }
            });
            return;
        }
    };
    history.remember(path.as_deref(), &sources[index], started, false);
    let source = sources[index].label();
    let Some(update) = update else {
        // Nothing newer than this version: a kept installer is no longer
        // offered (a withdrawn release).
        let mut had = false;
        update_found(app, generation, |inner| {
            had = inner.ready.take().is_some();
            inner.next_check = now + CHECK_EVERY_MS;
            inner.status = UpdateStatus {
                state: UpdatePhase::UpToDate,
                checked_at: Some(now),
                source: Some(source),
                portable: inner.status.portable,
                ..Default::default()
            };
        });
        clear_partial(app);
        if had {
            discard(app);
        }
        return;
    };

    log::info!("update available");
    // Keep the first-party pair ahead of proxies. A proxy that had to
    // answer after both failed is tried first for this offer.
    let mut order = sources;
    order[..=index].rotate_right(1);
    let (signed, releases) = match signed_notes(&update.raw_json) {
        Some(signed) => {
            let releases = notes_for(Some(&signed), &TrustedKeys::embedded(), &update.version);
            (Some(signed), releases)
        }
        None => match split_notes(&update.raw_json, &update.version, &order).await {
            Some((signed, releases)) => (Some(signed), Some(releases)),
            None => (None, None),
        },
    };
    let date = update.date.map(|d| d.unix_timestamp() * 1000);
    let found = UpdateStatus {
        version: Some(update.version.clone()),
        releases: releases.clone(),
        date,
        checked_at: Some(now),
        source: Some(source),
        ..Default::default()
    };
    let mut taken = None;
    update_found(app, generation, |inner| {
        inner.next_check = now + CHECK_EVERY_MS;
        taken = Some(take_up(inner, found, &update.signature));
    });
    let Some(TakenUp {
        download,
        previous,
        withdrawn,
    }) = taken
    else {
        return;
    };
    // Gone before the download, so that a restart cannot offer it again.
    if withdrawn {
        discard(app);
    }
    if !download {
        clear_partial(app);
        return;
    }

    history.prefer(&mut order, true, now_ms());
    let policy = routing::policy(&order);
    let mut part = Partial::open(
        partial_path(app),
        &update,
        settings.update_channel == UpdateChannel::Beta,
    );
    let original = &update.download_url;
    failures.clear();
    causes.clear();
    for source in order {
        let mut attempt = update.clone();
        attempt.download_url = match source.artifact(original, &update.version) {
            Ok(url) => url,
            Err(e) => {
                let e = Failed::address(e);
                failures.push(e.shown);
                causes.push(e.logged);
                continue;
            }
        };
        attempt.timeout = Some(DOWNLOAD_TIMEOUT);
        let start = Instant::now();
        let mut last = None::<Instant>;
        let label = source.label();
        let result = attempt
            .download(&mut part, policy, |received, total| {
                if last.is_none_or(|at| at.elapsed() >= PROGRESS_EVERY) {
                    last = Some(Instant::now());
                    update_found(app, generation, |inner| {
                        inner.status.source = Some(label.clone());
                        inner.status.received = received;
                        inner.status.total = total;
                    });
                }
            })
            .await;
        match result {
            Ok(bytes) => {
                history.remember(path.as_deref(), &source, start, true);
                let host = source.label();
                let pending = Pending {
                    version: update.version.clone(),
                    channel: settings.update_channel,
                    file: String::new(),
                    signature: update.signature.clone(),
                    pq_signature: update.pq_signature.clone(),
                    date,
                    signed_notes: signed.clone().filter(|_| releases.is_some()),
                    source: Some(host.clone()),
                    // Notes from a language's file: the manifest carries none.
                    notes_locales: listed_locales(&update.raw_json)
                        .filter(|_| releases.is_some() && update.raw_json.get("argus").is_none()),
                };
                match keep(app, pending, &bytes) {
                    Ok(ready) => {
                        part.clear();
                        let kept = update_found(app, generation, |inner| {
                            inner.ready = Some(ready);
                            inner.status.state = UpdatePhase::Ready;
                            inner.status.received = bytes.len() as u64;
                            inner.status.total = Some(bytes.len() as u64);
                            inner.status.source = Some(host);
                        });
                        if kept {
                            log::info!("update downloaded");
                        } else if app.updates().0.lock().unwrap().generation != generation {
                            // Of the channel before a reset, which removed
                            // the folder already; only this check wrote it
                            // since, and a pass for the new channel, if
                            // any, starts only after this one (`check`).
                            discard(app);
                        }
                        return;
                    }
                    Err(e) => {
                        // An io error keeps its code in any language.
                        causes.push(
                            format!("not kept: {}", argus_core::diagnostics::failure(&e)).into(),
                        );
                        failures.push(tr!("updater.saveFailed", error = e));
                        break;
                    }
                }
            }
            Err(e) => {
                let failed = Failed::of(&e);
                failures.push(tr!(
                    "updater.sourceFailed",
                    source = source.label(),
                    error = failed.shown
                ));
                causes.push(failed.logged);
                // A bad artifact is bad from every source.
                if signature_error(&e) {
                    break;
                }
            }
        }
    }
    log::warn!("update download failed: {}", causes.join("; "));
    let error = tr!("updater.downloadFailed", error = join(&failures));
    update_found(app, generation, |inner| {
        inner.next_check = now + RETRY_AFTER_MS;
        download_failed(inner, previous, error);
    });
}

/// What offering a release a check found leaves to do.
struct TakenUp {
    /// Download its installer: not the one kept already, and this is an
    /// installation.
    download: bool,
    /// The offer a failed download falls back to: the installer kept for an
    /// older release.
    previous: Option<UpdateStatus>,
    /// The installer kept was of a newer release, withdrawn since: it is no
    /// longer offered, and its files go.
    withdrawn: bool,
}

/// Offers the release a check found: `found` has its version, notes and
/// source, `signature` is its installer's.
fn take_up(inner: &mut Inner, found: UpdateStatus, signature: &str) -> TakenUp {
    let withdrawn = inner.ready.as_ref().is_some_and(|r| {
        found
            .version
            .as_deref()
            .is_some_and(|version| ranks_above(&r.version, version))
    });
    if withdrawn {
        inner.ready = None;
    }
    let kept = inner.ready.as_ref().is_some_and(|r| {
        found.version.as_deref() == Some(r.version.as_str()) && r.signature == signature
    });
    let previous = (inner.ready.is_some() && !kept && inner.status.state == UpdatePhase::Ready)
        .then(|| inner.status.clone());
    let size = if kept { inner.status.total } else { None };
    let portable = inner.status.portable;
    inner.status = UpdateStatus {
        state: if kept {
            UpdatePhase::Ready
        } else if portable {
            UpdatePhase::Available
        } else {
            UpdatePhase::Downloading
        },
        received: size.unwrap_or_default(),
        total: size,
        portable,
        ..found
    };
    TakenUp {
        download: !kept && !portable,
        previous,
        withdrawn,
    }
}

/// The found release's installer did not download: the installer kept for an
/// older release stays offered, or the check failed with `error`.
fn download_failed(inner: &mut Inner, previous: Option<UpdateStatus>, error: String) {
    match previous.filter(|_| inner.ready.is_some()) {
        Some(offer) => inner.status = offer,
        None => {
            inner.status.state = UpdatePhase::Error;
            inner.status.error = Some(error);
        }
    }
}

fn updates_dir(app: &Host) -> Option<PathBuf> {
    app.path()
        .app_local_data_dir()
        .ok()
        .map(|dir| dir.join(UPDATES_DIR))
}

fn history_path(app: &Host, route: UpdateRoute) -> Option<PathBuf> {
    if route != UpdateRoute::Auto {
        return None;
    }
    updates_dir(app).map(|dir| dir.with_file_name("update-routes.json"))
}

// Kept apart from pending.json: a partial installer is never an install offer.
fn partial_path(app: &Host) -> Option<PathBuf> {
    updates_dir(app).map(|dir| dir.with_file_name("update-download.part"))
}

fn clear_partial(app: &Host) {
    if let Some(path) = partial_path(app) {
        let _ = fs::remove_file(path);
    }
}

/// Taken by whatever changes the updates folder. New notes for the record
/// (`renote`) arrive beside a check that may just then keep or remove an
/// installer: the record they read must still be the one they replace.
fn updates_folder() -> std::sync::MutexGuard<'static, ()> {
    static FOLDER: Mutex<()> = Mutex::new(());
    FOLDER.lock().unwrap_or_else(|e| e.into_inner())
}

/// Saves a verified installer for later. An older one stays until the new one
/// and its record are written, so a failure leaves the older offer intact.
fn keep(app: &Host, mut pending: Pending, bytes: &[u8]) -> Result<Ready, String> {
    let dir = updates_dir(app).ok_or_else(|| tr!("updater.noDataFolder"))?;
    let name = file_name(&pending.version).ok_or_else(|| tr!("updater.invalidVersion"))?;
    let _folder = updates_folder();
    fs::create_dir_all(&dir).map_err(|e| {
        argus_core::diagnostics::file_failure("update cache directory creation", &dir, &e);
        argus_core::os_message::io_error(&e)
    })?;
    let path = dir.join(&name);
    write_new(&path, bytes)?;
    pending.file = name.clone();
    let record = serde_json::to_vec(&pending).map_err(|e| e.to_string())?;
    if let Err(e) = write_new(&dir.join(PENDING), &record) {
        let _ = fs::remove_file(&path);
        return Err(e);
    }
    for entry in fs::read_dir(&dir).into_iter().flatten().flatten() {
        let other = entry.file_name();
        if other != name.as_str() && other != PENDING {
            let _ = fs::remove_file(entry.path());
        }
    }
    Ok(Ready {
        version: pending.version,
        path,
        signature: pending.signature,
        pq_signature: pending.pq_signature,
    })
}

/// Writes through a temporary name, so a crash leaves no half file behind.
fn write_new(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let partial = path.with_extension("partial");
    let mut stage = "update cache write temporary file";
    fs::write(&partial, bytes)
        .and_then(|_| {
            stage = "update cache replace file";
            fs::rename(&partial, path)
        })
        .map_err(|e| {
            argus_core::diagnostics::warn(
                stage,
                format!(
                    "{}; temporary_path={}; destination_path={}",
                    argus_core::diagnostics::io(&e),
                    argus_core::diagnostics::path(&partial),
                    argus_core::diagnostics::path(path)
                ),
            );
            let _ = fs::remove_file(&partial);
            argus_core::os_message::io_error(&e)
        })
}

/// Removes the kept installer. Right after an update the old installer may
/// still be running for a moment; the next start tries again.
fn discard(app: &Host) {
    clear_partial(app);
    let _folder = updates_folder();
    if let Some(dir) = updates_dir(app)
        && let Err(error) = fs::remove_dir_all(&dir)
        && error.kind() != std::io::ErrorKind::NotFound
    {
        argus_core::diagnostics::file_failure("update cache cleanup", &dir, &error);
    }
}

fn newer(version: &str, than: &str) -> bool {
    match (
        semver::Version::parse(version),
        semver::Version::parse(than),
    ) {
        (Ok(a), Ok(b)) => a > b,
        _ => false,
    }
}

/// Whether release `version` ranks above `than` by SemVer precedence, which
/// leaves build metadata out: of two builds of one release, neither was
/// withdrawn for the other.
fn ranks_above(version: &str, than: &str) -> bool {
    match (
        semver::Version::parse(version),
        semver::Version::parse(than),
    ) {
        (Ok(a), Ok(b)) => a.cmp_precedence(&b).is_gt(),
        _ => false,
    }
}

/// Whether an installer kept from an earlier run may still be offered in
/// `channel`, once it passes its signatures again.
fn restorable(pending: &Pending, channel: UpdateChannel) -> bool {
    pending.channel == channel
        && offers(channel, &pending.version)
        && newer(&pending.version, env!("CARGO_PKG_VERSION"))
        && file_name(&pending.version).as_deref() == Some(pending.file.as_str())
}

/// Offers an installer kept from an earlier run after checking it again, or
/// removes it once its version is installed or no longer belongs to the
/// chosen channel.
fn restore(app: &Host) {
    let Some(dir) = updates_dir(app) else { return };
    let generation = app.updates().0.lock().unwrap().generation;
    let Ok(text) = fs::read_to_string(dir.join(PENDING)) else {
        if dir.exists() {
            discard(app);
        }
        return;
    };
    let channel = app.settings().get().update_channel;
    let kept = serde_json::from_str::<Pending>(&text)
        .ok()
        .filter(|p| restorable(p, channel));
    let Some(pending) = kept else {
        discard(app);
        return;
    };
    let path = dir.join(&pending.file);
    let keys = TrustedKeys::embedded();
    let signatures = Signatures {
        minisign: &pending.signature,
        pq: pending.pq_signature.as_deref(),
    };
    let size = match fs::read(&path)
        .map_err(|e| {
            argus_core::diagnostics::file_failure("kept update read", &path, &e);
            Cow::Owned(argus_core::diagnostics::io(&e))
        })
        .and_then(|bytes| {
            verify_update(&bytes, signatures, &keys, INSTALLER, &pending.version)
                .map(|_| bytes.len() as u64)
                .map_err(Cow::from)
        }) {
        Ok(size) => size,
        Err(e) => {
            log::warn!("kept update dropped: {e}");
            discard(app);
            return;
        }
    };
    let releases = notes_for(pending.signed_notes.as_ref(), &keys, &pending.version);
    // Notes from a language's file: known, so that another language's file is
    // downloaded once the interface language changes.
    if let (Some(listed), Some(signed), Some(releases)) =
        (&pending.notes_locales, &pending.signed_notes, &releases)
        && let Some(locale) = notes_language(signed)
    {
        SPLIT_NOTES
            .lock()
            .unwrap()
            .get_or_insert_with(|| SplitNotes {
                version: pending.version.clone(),
                locale,
                listed: listed.clone(),
                signed: signed.clone(),
                releases: releases.clone(),
            });
    }
    update_status(app, |inner| {
        // No check runs before this (`restored`); a reset (another channel)
        // meanwhile removed the installer.
        if inner.status.state != UpdatePhase::Idle || inner.generation != generation {
            return;
        }
        inner.ready = Some(Ready {
            version: pending.version.clone(),
            path,
            signature: pending.signature.clone(),
            pq_signature: pending.pq_signature.clone(),
        });
        inner.status = UpdateStatus {
            state: UpdatePhase::Ready,
            version: Some(pending.version),
            releases,
            date: pending.date,
            received: size,
            total: Some(size),
            source: pending.source,
            portable: inner.status.portable,
            ..Default::default()
        };
    });
}

/// Starts the downloaded installer, which exits Argus and relaunches it.
/// Returns only when it did not start. Must not run on the main thread.
pub fn install(app: &Host) -> Result<(), InstallError> {
    let ready = app
        .updates()
        .0
        .lock()
        .unwrap()
        .start_install()
        .ok_or_else(|| InstallError::failed(tr!("updater.nothingReady")))?;
    publish(app);

    let marker = app
        .path()
        .app_local_data_dir()
        .map(|dir| dir.join(RELAUNCH_HIDDEN));
    let hidden = app
        .get_window("main")
        .is_some_and(|w| !w.is_visible().unwrap_or(true));
    if hidden && let Ok(marker) = &marker {
        if let Some(dir) = marker.parent() {
            let _ = fs::create_dir_all(dir);
        }
        let _ = fs::write(marker, b"");
    }

    log::info!("installing update");
    let failure = launch(app, &ready);
    if let Ok(marker) = &marker {
        let _ = fs::remove_file(marker);
    }
    let error = match &failure {
        Failure::Cancelled => {
            log::info!("update installation cancelled at the administrator prompt");
            InstallError {
                cancelled: true,
                message: tr!("updater.cancelled"),
            }
        }
        Failure::Changed => {
            log::warn!("kept update changed on disk; downloading it again");
            InstallError::failed(tr!("updater.keptChanged"))
        }
        Failure::Other { shown, logged } => {
            log::error!("could not start the update installer: {logged}");
            InstallError::failed(tr!("updater.installerFailed", error = shown))
        }
    };
    let changed = matches!(failure, Failure::Changed);
    update_status(app, |inner| {
        inner.install_failed(changed, (!error.cancelled).then(|| error.message.clone()))
    });
    if changed {
        discard(app);
        let handle = app.clone();
        crate::async_runtime::spawn(async move { check(&handle).await });
    }
    Err(error)
}

/// Why the installer did not start.
enum Failure {
    /// The administrator prompt was declined.
    Cancelled,
    /// The kept installer no longer passes the signature.
    Changed,
    /// What the dialog says, and what the log records.
    Other {
        shown: String,
        logged: Cow<'static, str>,
    },
}

impl Failure {
    /// Rust's text for an io error carries its code ("(os error 5)") in any
    /// language. What it shows is looked up in the interface language where Windows has
    /// it; what it logs keeps only the code.
    fn io(e: &std::io::Error) -> Self {
        Self::Other {
            logged: argus_core::diagnostics::failure(&e.to_string()),
            shown: argus_core::os_message::io_error(e),
        }
    }

    /// A Windows error's message is in the system's language; its code is not.
    fn system(e: &windows::core::Error) -> Self {
        let code = e.code().0 as u32;
        Self::Other {
            shown: argus_core::os_message::hresult_text(code),
            logged: argus_core::diagnostics::failure(&format!("{:#010x}", e.code().0 as u32)),
        }
    }
}

/// Checks the kept installer once more and runs it as earlier releases did:
/// passive, in update mode, relaunching Argus as the user with our own
/// arguments (the current ones may carry a one-time task manager handshake).
/// Exits the process when the installer started.
fn launch(app: &Host, ready: &Ready) -> Failure {
    use std::io::Read;
    use std::os::windows::fs::OpenOptionsExt;
    use windows::Win32::Foundation::ERROR_CANCELLED;
    use windows::Win32::Storage::FileSystem::FILE_SHARE_READ;
    use windows::Win32::UI::Shell::{
        SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW, ShellExecuteExW,
    };
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use windows::core::{HSTRING, PCWSTR, w};

    // The folder belongs to the user: hold the file against changes from the
    // check until the installer has started.
    let mut file = match fs::OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ.0)
        .open(&ready.path)
    {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Failure::Changed,
        Err(e) => {
            argus_core::diagnostics::file_failure("update installer open", &ready.path, &e);
            return Failure::io(&e);
        }
    };
    let mut bytes = Vec::new();
    if let Err(e) = file.read_to_end(&mut bytes) {
        argus_core::diagnostics::file_failure("update installer read", &ready.path, &e);
        return Failure::io(&e);
    }
    let signatures = Signatures {
        minisign: &ready.signature,
        pq: ready.pq_signature.as_deref(),
    };
    let keys = TrustedKeys::embedded();
    if verify_update(&bytes, signatures, &keys, INSTALLER, &ready.version).is_err() {
        return Failure::Changed;
    }
    drop(bytes);
    let held = match Held::new(file, &ready.path) {
        Ok(held) => held,
        Err(e) => {
            argus_core::diagnostics::file_failure("update installer path", &ready.path, &e);
            return Failure::io(&e);
        }
    };

    let path = HSTRING::from(held.path.as_os_str());
    let parameters = HSTRING::from(format!("/P /UPDATE /R /ARGS {UPDATED_ARG}"));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        lpVerb: w!("open"),
        lpFile: PCWSTR(path.as_ptr()),
        lpParameters: PCWSTR(parameters.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    if let Err(e) = unsafe { ShellExecuteExW(&mut info) } {
        return if e.code() == ERROR_CANCELLED.to_hresult() {
            Failure::Cancelled
        } else {
            argus_core::diagnostics::warn(
                "update installer ShellExecuteExW",
                format!(
                    "{}; path={}",
                    argus_core::diagnostics::code(e.code().0 as u32),
                    // The cache path, which the filter redacts; the real
                    // one may hold an account name it does not know.
                    argus_core::diagnostics::path(&ready.path)
                ),
            );
            Failure::system(&e)
        };
    }
    drop(held);
    crate::exit_now(app)
}

/// Whether the app was relaunched by an update started from the tray; clears the marker.
pub fn take_relaunch_hidden(app: &Host) -> bool {
    app.path()
        .app_local_data_dir()
        .map(|dir| fs::remove_file(dir.join(RELAUNCH_HIDDEN)).is_ok())
        .unwrap_or(false)
}

/// Opens the release page of `version` (the standalone exe updates by hand).
pub fn open_release_page(version: &str, mirror_download: bool) -> Result<(), String> {
    if !version
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '+'))
    {
        return Err(tr!("updater.invalidVersion"));
    }
    if mirror_download {
        let arch = crate::platform::INSTALLER_ARCH;
        let file = format!("Argus_{version}_{arch}.exe");
        let url = ReleaseSource::Official.release_file(version, &file)?;
        return crate::shell::open_url(url.as_str());
    }
    crate::shell::open_url(&format!("{REPO}/releases/tag/v{version}"))
}

#[cfg(test)]
mod tests {
    use super::sources::cause;
    use super::*;
    use crate::update_signature::SIGNATURE;
    use crate::update_transport::Error;

    /// The first automatic check waits until onboarding is finished, and a
    /// user who turned checks off never gets one. A manual check does not
    /// use this.
    #[test]
    fn automatic_checks_wait_for_onboarding_and_the_users_answer() {
        assert!(!background_check_due(true, 0, 1_000, 0));
        assert!(background_check_due(true, 1, 1_000, 0));
        assert!(!background_check_due(false, 1, 1_000, 0));
        assert!(!background_check_due(true, 1, 1_000, 2_000));
    }

    /// A newer onboarding version does not hold back the checks of someone
    /// who already went through an earlier one.
    #[test]
    fn an_earlier_onboarding_still_allows_automatic_checks() {
        assert!(background_check_due(true, 1, 1_000, 0));
        assert!(background_check_due(true, 3, 1_000, 0));
    }

    /// Changing the channel looks now only where the daily check would run:
    /// automatic checks on, and onboarding finished or skipped. Not while
    /// onboarding first shows, though checks are on by default there.
    #[test]
    fn a_channel_change_looks_only_where_automatic_checks_may_run() {
        assert!(!unasked_checks_allowed(true, 0), "during first onboarding");
        assert!(!unasked_checks_allowed(false, 1), "automatic checks off");
        assert!(!unasked_checks_allowed(false, 0));
        assert!(unasked_checks_allowed(true, 1));
        assert!(unasked_checks_allowed(true, 3));
    }

    #[test]
    fn copies_of_the_installation_update_through_the_installer() {
        let installed = Path::new(r"C:Program FilesArgusargus.exe");
        let portable = Path::new(r"C:Downloadsargus.exe");
        let copy = Path::new(r"C:UsersaAppDataLocaladminargus-admin-1.exe");
        assert!(installed_image(installed, Some(installed), None, false));
        assert!(installed_image(
            Path::new(r"c:program filesargusARGUS.EXE"),
            Some(installed),
            None,
            false
        ));
        assert!(!installed_image(portable, Some(installed), None, false));
        assert!(!installed_image(portable, None, None, false));
        assert!(installed_image(
            copy,
            Some(installed),
            Some(installed),
            false
        ));
        assert!(!installed_image(
            copy,
            Some(installed),
            Some(portable),
            false
        ));
        let interface = Path::new(r"C:\Program Files\Argus Privileged\argus-taskmgr-ui.exe");
        assert!(installed_image(interface, Some(installed), None, true));
    }

    /// A portable download sets the Task Manager replacement up as well. With
    /// no installation, its copy is told to download the new version rather
    /// than run an installer that would put another Argus in Program Files.
    #[test]
    fn the_task_manager_copy_of_a_portable_download_stays_portable() {
        let interface = Path::new(r"C:\Program Files\Argus Privileged\argus-taskmgr-ui.exe");
        assert!(!installed_image(interface, None, None, true));
    }

    /// Settings that could not be read at start keep a release build from
    /// looking for updates this run, and say so before any other reason.
    #[test]
    fn settings_unread_hold_back_the_update_checks() {
        assert!(disabled_reason(false, false, false).is_none());
        assert!(disabled_reason(false, false, true).is_some());
        assert_eq!(
            disabled_reason(true, true, true),
            disabled_reason(false, false, true)
        );
        assert_ne!(
            disabled_reason(true, false, false),
            disabled_reason(false, false, true)
        );
    }

    // Signed with throwaway keys, never a release key.
    use crate::update_signature::tests::{DATA, DATA_SIG, TEST_KEY, keys};
    use crate::update_signature::verify_signed;
    /// `DATA`, signed without a version.
    const DATA_SIG_UNVERSIONED: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IHNpZ25hdHVyZSBmcm9tIHRhdXJpIHNlY3JldCBrZXkKUlVRUTFnZVdheU5zTEUvbURUZlN0SGlaRGdENVVoNkhHR0N2WDhFeTNQTXc4d2w1YWowTER1QmpvL0pNck51L3YxTmkwOUtid0ZWa0tmL1JxRFA2MlFXR3pBU3IwNGhXUWd3PQp0cnVzdGVkIGNvbW1lbnQ6IHRpbWVzdGFtcDoxNzkyMTg2NDgwCWZpbGU6ZGF0YS5iaW4KMW56UFRSTUlyNC9wcFI5aS8wd09xcVZPemp5K2c2VFVwU09CMWRpelpEMlFlSG0yc1ZEMnoxanNYcmROUUd4VFhKeTM2YkxhRTRyMjQyOUFuM0lHRGc9PQo=";
    pub(super) const NOTES: &str = r####"{"version":"1.2.3","releases":[{"version":"1.2.3","date":"2026-10-20","notes":"### Fixes\n\n- A fix"},{"version":"1.2.2","date":"2026-10-01","notes":"- Older"}]}"####;
    /// `NOTES`, signed for version 1.2.3.
    pub(super) const NOTES_SIG: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IHNpZ25hdHVyZSBmcm9tIHRhdXJpIHNlY3JldCBrZXkKUlVRUTFnZVdheU5zTE5IZ3o5cVhFN0RzaEV0U2dYM0ZsMXlQMHZodjhlNThjdG9NT2Fnb1JDSEVROWpTRG9CWWwrY0RZd1hkeWhZOHlYVmJnUklaaFRXZjFJcEt2UHZLbXdVPQp0cnVzdGVkIGNvbW1lbnQ6IHRpbWVzdGFtcDoxNzkyMTg2NDkxCWZpbGU6bm90ZXMuanNvbgl2ZXJzaW9uOjEuMi4zCjlrWXp3SUNUazB3MGJ2ZmI5L1psVUtKUkhHMjFRQ1Z3SzhJOVlUT05rUWl5Zmg2Z2VHaU52aFE3YXY3RG9TYm5yNEYxWHJiQWhONUxJc21oMWkrSEFnPT0K";

    #[test]
    fn signatures_cover_the_data_and_the_version() {
        assert!(verify_signed(DATA, DATA_SIG, TEST_KEY, "1.2.3").is_ok());
        assert!(verify_signed(DATA, DATA_SIG, TEST_KEY, "v1.2.3").is_ok());
        assert!(verify_signed(b"argus signed datA", DATA_SIG, TEST_KEY, "1.2.3").is_err());
        // Another version's signature cannot vouch for this one.
        assert!(verify_signed(DATA, DATA_SIG, TEST_KEY, "1.2.4").is_err());
        assert!(verify_signed(DATA, DATA_SIG_UNVERSIONED, TEST_KEY, "1.2.3").is_err());
        assert!(verify_signed(DATA, "not base64", TEST_KEY, "1.2.3").is_err());
    }

    pub(super) fn notes(text: &str, pq_signature: Option<String>) -> SignedNotes {
        SignedNotes {
            release_notes: text.into(),
            signature: NOTES_SIG.into(),
            pq_signature,
        }
    }

    #[test]
    fn kept_installer_records_keep_their_signatures() {
        // Written by a release before post-quantum signatures: still read.
        let old: Pending = serde_json::from_str(
            r#"{"version":"1.2.3","channel":"stable","file":"Argus_1.2.3_x64-setup.exe","signature":"s","date":null,"signedNotes":null,"source":null}"#,
        )
        .unwrap();
        assert_eq!(old.pq_signature, None);
        assert!(!serde_json::to_string(&old).unwrap().contains("pqSignature"));
        let kept = Pending {
            pq_signature: Some("pq".into()),
            signed_notes: Some(notes(NOTES, Some("notes pq".into()))),
            ..old
        };
        let again: Pending = serde_json::from_str(&serde_json::to_string(&kept).unwrap()).unwrap();
        assert_eq!(again.pq_signature.as_deref(), Some("pq"));
        assert_eq!(again.notes_locales, None);
        // Notes from a language's file keep the languages the release has.
        let split = Pending {
            notes_locales: Some(vec!["zh-CN".into(), "de-DE".into()]),
            ..again
        };
        let again: Pending = serde_json::from_str(&serde_json::to_string(&split).unwrap()).unwrap();
        assert_eq!(
            again.notes_locales.as_deref(),
            Some(&["zh-CN".to_owned(), "de-DE".to_owned()][..])
        );
        assert_eq!(
            again.signed_notes.unwrap().pq_signature.as_deref(),
            Some("notes pq")
        );
    }

    #[test]
    fn the_log_gets_fixed_words_in_any_interface_language() {
        // The dialog's text (`describe`) is in the interface language; the log
        // classifies the error itself.
        for (error, logged) in [
            (Error::MissingSignedVersion, SIGNATURE),
            (Error::Minisign, SIGNATURE),
            (Error::ReleaseNotFound, "not found"),
            (Error::Prerelease, "a prerelease for the stable channel"),
        ] {
            assert_eq!(cause(&error), logged);
        }
        assert_eq!(
            verify_signed(DATA, DATA_SIG, TEST_KEY, "1.2.4"),
            Err(SIGNATURE)
        );
        let altered = notes(&NOTES.replace("A fix", "A fiX"), None);
        assert_eq!(
            open_notes(&altered, &keys(None, false), "1.2.3", None).err(),
            Some(SIGNATURE)
        );

        // An installer that did not start: its error code, never the system's
        // message around it.
        let Failure::Other { logged, .. } = Failure::io(&std::io::Error::from_raw_os_error(5))
        else {
            panic!("an io error is another failure");
        };
        assert_eq!(logged, "access denied (os error 5)");
        let e = windows::core::Error::from_hresult(windows::core::HRESULT(0x8007_0002_u32 as i32));
        let Failure::Other { logged, .. } = Failure::system(&e) else {
            panic!("a Windows error is another failure");
        };
        assert_eq!(logged, "not found (os error 2)");
    }

    fn ready(version: &str) -> Inner {
        let mut inner = Inner::new(UpdateStatus {
            state: UpdatePhase::Ready,
            version: Some(version.into()),
            ..Default::default()
        });
        inner.ready = Some(Ready {
            version: version.into(),
            path: PathBuf::from(version),
            signature: String::new(),
            pq_signature: None,
        });
        inner
    }

    /// Switching channels while a check fetches, with a check of the new
    /// channel asked for (automatic checks on, or "Check now"): the check
    /// drops what it found for the old channel and looks again.
    #[test]
    fn a_check_drops_what_it_finds_after_a_channel_switch_and_looks_again() {
        let mut inner = ready("0.2.0");
        let first = inner.begin_check().unwrap();
        assert_eq!(inner.begin_check(), None, "one check at a time");
        assert_eq!(inner.status.state, UpdatePhase::Ready, "answered by it");
        // The kept update goes, and the check's result for the old channel
        // no longer applies.
        assert!(inner.reset());
        assert!(inner.ready.is_none());
        assert_eq!(inner.status.state, UpdatePhase::Idle);
        assert!(!inner.current(first));
        // The new channel is asked for: it follows the running check.
        assert_eq!(inner.begin_check(), None);
        assert_eq!(inner.status.state, UpdatePhase::Checking);
        assert_eq!(inner.begin_check(), None, "asked for once");
        // It runs again for the new channel, then ends.
        let second = inner.end_check(first).unwrap();
        assert!(inner.current(second));
        assert_eq!(inner.end_check(second), None);
        assert_eq!(inner.begin_check(), Some(second));
        assert_eq!(inner.end_check(second), None);
        // With no check running, a reset just goes idle.
        assert!(inner.reset());
        assert_eq!(inner.status.state, UpdatePhase::Idle);
    }

    /// Switching channels while a check fetches, with nothing asked for
    /// since (automatic checks off, or onboarding not yet behind): the
    /// check drops what it found for the old channel and ends there, with
    /// no second request.
    #[test]
    fn a_channel_switch_unasked_for_ends_the_check_under_way() {
        let mut inner = Inner::new(UpdateStatus::default());
        let first = inner.begin_check().unwrap();
        inner.status.state = UpdatePhase::Checking;
        assert!(inner.reset());
        assert_eq!(inner.status.state, UpdatePhase::Idle);
        assert!(!inner.current(first));
        assert_eq!(inner.end_check(first), None, "no check of the new channel");
        assert_eq!(inner.status.state, UpdatePhase::Idle);
        // "Check now" afterwards checks the new channel.
        let second = inner.begin_check().unwrap();
        assert_ne!(second, first);
        assert!(inner.current(second));
        assert_eq!(inner.end_check(second), None);

        // Asked for, then switched again with nothing asked for: the request
        // was for a channel left behind too.
        let third = inner.begin_check().unwrap();
        assert!(inner.reset());
        assert_eq!(inner.begin_check(), None);
        assert_eq!(inner.status.state, UpdatePhase::Checking);
        assert!(inner.reset());
        assert_eq!(inner.status.state, UpdatePhase::Idle);
        assert_eq!(inner.end_check(third), None);
        assert!(inner.begin_check().is_some(), "none running");
    }

    /// A check asked for while one of the same channel runs is answered by
    /// that one: it neither says anything new nor runs twice.
    #[test]
    fn a_check_asked_for_during_one_of_its_channel_is_answered_by_it() {
        let mut inner = Inner::new(UpdateStatus::default());
        let first = inner.begin_check().unwrap();
        inner.status.state = UpdatePhase::Checking;
        assert_eq!(inner.begin_check(), None);
        assert_eq!(inner.status.state, UpdatePhase::Checking);
        assert_eq!(inner.end_check(first), None);
    }

    #[test]
    fn checks_and_resets_leave_a_starting_installer_alone() {
        let mut inner = ready("0.2.0");
        let generation = inner.begin_check().unwrap();
        let installing = inner.start_install().unwrap();
        assert_eq!(installing.version, "0.2.0");
        assert_eq!(inner.status.state, UpdatePhase::Installing);
        assert!(inner.start_install().is_none(), "installing already");
        // A newer release found by the quiet check meanwhile is not applied,
        // nor taken as the offer to fall back to.
        assert!(!inner.current(generation));
        assert!(!inner.reset());
        assert_eq!(inner.end_check(generation), None);
        // The administrator prompt declined: the same update offered again.
        inner.install_failed(false, None);
        assert_eq!(inner.status.state, UpdatePhase::Ready);
        assert_eq!(inner.status.version.as_deref(), Some("0.2.0"));
        assert_eq!(inner.ready.as_ref().unwrap().version, "0.2.0");
        // Only an installing state is ended by the install.
        inner.install_failed(true, Some("changed".into()));
        assert_eq!(inner.status.state, UpdatePhase::Ready);
        inner.start_install().unwrap();
        inner.install_failed(true, Some("changed".into()));
        assert_eq!(inner.status.state, UpdatePhase::Error);
        assert!(inner.ready.is_none());
    }

    /// A check that finds an older release than the installer kept, still
    /// newer than this copy (the manifest went back: the kept release was
    /// withdrawn), offers the kept one no more, even when the older release
    /// then fails to download. A newer release's failed download leaves the
    /// kept one offered.
    #[test]
    fn a_withdrawn_release_is_not_offered_again() {
        let found = |version: &str| UpdateStatus {
            version: Some(version.into()),
            ..Default::default()
        };
        let mut inner = ready("0.9.0");
        let taken = take_up(&mut inner, found("0.8.0"), "");
        assert!(taken.download);
        assert!(taken.withdrawn, "its files go too");
        download_failed(&mut inner, taken.previous, "failed".into());
        assert_eq!(
            (inner.status.state, inner.status.version.as_deref()),
            (UpdatePhase::Error, Some("0.8.0"))
        );
        assert!(inner.ready.is_none());
        assert!(inner.start_install().is_none());

        let mut inner = ready("0.8.0");
        let taken = take_up(&mut inner, found("0.9.0"), "");
        assert!(taken.download);
        assert!(!taken.withdrawn);
        download_failed(&mut inner, taken.previous, "failed".into());
        assert_eq!(
            (inner.status.state, inner.status.version.as_deref()),
            (UpdatePhase::Ready, Some("0.8.0"))
        );
        assert_eq!(inner.start_install().unwrap().version, "0.8.0");

        // The kept release found again: nothing to download.
        let mut inner = ready("0.8.0");
        let taken = take_up(&mut inner, found("0.8.0"), "");
        assert!(!taken.download && !taken.withdrawn);
        assert_eq!(inner.status.state, UpdatePhase::Ready);

        // Another build of the kept release, which ranks the same: not a
        // withdrawal, so the kept one stays offered should it fail.
        let mut inner = ready("0.9.0+2");
        let taken = take_up(&mut inner, found("0.9.0+1"), "");
        assert!(taken.download);
        assert!(!taken.withdrawn);
        download_failed(&mut inner, taken.previous, "failed".into());
        assert_eq!(
            (inner.status.state, inner.status.version.as_deref()),
            (UpdatePhase::Ready, Some("0.9.0+2"))
        );
    }

    /// A check waits until the installer kept from the last run is read
    /// back (`start`), so that it can withdraw that installer as well.
    #[test]
    fn checks_wait_for_the_kept_installer() {
        use futures_util::FutureExt;
        let updates = Updates(
            Mutex::new(Inner::new(UpdateStatus::default())),
            tokio::sync::watch::Sender::new(false),
        );
        let mut waiting = Box::pin(restored(&updates));
        assert!(waiting.as_mut().now_or_never().is_none());
        *updates.0.lock().unwrap() = ready("0.9.0");
        updates.1.send_replace(true);
        assert!(waiting.now_or_never().is_some());
        let mut inner = updates.0.lock().unwrap();
        let found = UpdateStatus {
            version: Some("0.8.0".into()),
            ..Default::default()
        };
        assert!(take_up(&mut inner, found, "").withdrawn);
        drop(inner);
        // Later checks do not wait.
        assert!(Box::pin(restored(&updates)).now_or_never().is_some());
    }

    /// Without the updater's thread (none could be made), nothing reads the
    /// kept installer back, so checks do not wait for it.
    #[test]
    fn checks_do_not_wait_without_the_updater_thread() {
        use futures_util::FutureExt;
        let updates = Updates(
            Mutex::new(Inner::new(UpdateStatus::default())),
            tokio::sync::watch::Sender::new(false),
        );
        // No thread can reserve a stack this large.
        let builder = std::thread::Builder::new().stack_size(1 << 62);
        spawn_worker(builder, &updates, || {});
        assert!(Box::pin(restored(&updates)).now_or_never().is_some());
    }

    #[test]
    fn the_status_told_last_is_the_current_one() {
        let updates = Updates(
            Mutex::new(ready("0.9.0")),
            tokio::sync::watch::Sender::new(true),
        );
        let told = Mutex::new(Vec::new());
        let note = |status: &UpdateStatus| told.lock().unwrap().push(status.state);
        // A check has just found the update ready. Before it says so, the
        // user installs that update, and the installation is told first.
        updates.0.lock().unwrap().start_install().unwrap();
        tell(&updates, note);
        tell(&updates, note);
        assert_eq!(
            *told.lock().unwrap(),
            [UpdatePhase::Installing, UpdatePhase::Installing]
        );

        // Another status that is being told meanwhile waits for its turn: the
        // one told here, older by then, is not the last.
        told.lock().unwrap().clear();
        let (updates, note) = (&updates, &note);
        std::thread::scope(|scope| {
            let (done, wait) = std::sync::mpsc::channel();
            tell(updates, |status| {
                scope.spawn(move || {
                    updates.0.lock().unwrap().install_failed(false, None);
                    tell(updates, note);
                    done.send(()).unwrap();
                });
                // Without turns it is told here at once.
                assert!(wait.recv_timeout(Duration::from_millis(200)).is_err());
                note(status);
            });
            wait.recv().unwrap();
        });
        assert_eq!(
            *told.lock().unwrap(),
            [UpdatePhase::Installing, UpdatePhase::Ready]
        );
    }

    #[test]
    fn new_notes_do_not_bring_back_the_record_of_a_replaced_installer() {
        let scratch = Scratch::new("update-notes");
        let record = scratch.0.join(PENDING);
        let write = |version: &str| {
            let pending = serde_json::json!({
                "version": version,
                "channel": "stable",
                "file": file_name(version),
                "signature": "",
                "date": null,
                "signedNotes": null,
                "source": null,
                "notesLocales": ["en-US", "zh-CN"],
            });
            write_new(&record, pending.to_string().as_bytes()).unwrap();
        };
        let kept = || {
            let text = fs::read_to_string(&record).unwrap();
            let pending: Pending = serde_json::from_str(&text).unwrap();
            let notes = pending.signed_notes.map(|notes| notes.release_notes);
            (pending.version, notes)
        };
        let notes = || SignedNotes {
            release_notes: "new".into(),
            signature: String::new(),
            pq_signature: None,
        };
        write("0.9.0");
        renote_in(&scratch.0, "0.9.0", notes());
        assert_eq!(kept(), ("0.9.0".into(), Some("new".into())));

        // A check is keeping a newer installer as the notes arrive.
        let folder = updates_folder();
        let (done, wait) = std::sync::mpsc::channel();
        std::thread::scope(|scope| {
            scope.spawn(|| {
                renote_in(&scratch.0, "0.9.0", notes());
                done.send(()).unwrap();
            });
            assert!(wait.recv_timeout(Duration::from_millis(200)).is_err());
            write("0.9.1");
            drop(folder);
        });
        assert_eq!(kept(), ("0.9.1".into(), None));
    }

    #[test]
    fn versions_compare_as_semver() {
        assert!(newer("0.2.0", "0.1.0"));
        assert!(newer("0.2.0", "0.2.0-beta.2"));
        assert!(newer("0.2.0-beta.10", "0.2.0-beta.2"));
        assert!(!newer("0.1.0", "0.1.0"));
        assert!(!newer("0.1.0", "0.2.0"));
        assert!(!newer("x", "0.1.0"));
    }

    /// The stable channel offers releases alone: an installer kept for a
    /// prerelease is not offered there either (a manifest naming one fails
    /// its source, `update_transport`). The beta channel takes both.
    #[test]
    fn the_stable_channel_takes_no_prereleases() {
        let (stable, beta) = (UpdateChannel::Stable, UpdateChannel::Beta);
        assert!(offers(stable, "1.2.3"));
        assert!(offers(stable, "1.2.3+583.g4c638d7"));
        assert!(!offers(stable, "1.2.3-beta.1"));
        assert!(!offers(stable, "1.2.3-583"));
        assert!(offers(beta, "1.2.3-beta.1"));
        assert!(offers(beta, "1.2.3"));

        let kept = |version: &str, channel| Pending {
            version: version.into(),
            channel,
            file: file_name(version).unwrap(),
            signature: String::new(),
            pq_signature: None,
            date: None,
            signed_notes: None,
            source: None,
            notes_locales: None,
        };
        assert!(restorable(&kept("999.0.0", stable), stable));
        assert!(!restorable(&kept("999.0.0-beta.1", stable), stable));
        assert!(restorable(&kept("999.0.0-beta.1", beta), beta));
        assert!(restorable(&kept("999.0.0", beta), beta));
        // Kept in the other channel, or no newer than this copy.
        assert!(!restorable(&kept("999.0.0", beta), stable));
        assert!(!restorable(&kept("0.0.1", stable), stable));
    }

    /// A folder of its own for one test, removed with what is in it.
    pub(super) struct Scratch(pub(super) PathBuf);

    impl Scratch {
        pub(super) fn new(test: &str) -> Self {
            let root = std::env::temp_dir().join(format!("argus-{test}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&root);
            fs::create_dir_all(&root).unwrap();
            Self(root)
        }

        /// `<folder>\updates\<name>`, written with `content`.
        pub(super) fn installer(&self, folder: &str, name: &str, content: &[u8]) -> PathBuf {
            let updates = self.0.join(folder).join("updates");
            fs::create_dir_all(&updates).unwrap();
            let path = updates.join(name);
            fs::write(&path, content).unwrap();
            path
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            // Links are removed, never followed.
            let _ = fs::remove_dir_all(&self.0);
        }
    }
}
