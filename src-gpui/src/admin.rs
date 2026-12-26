//! Host integration for the per-account administrator startup grant
//! (`argus_service::admin`).
use crate::help::Guided;
use crate::native_runtime::Host;
use argus_service::AdminError;
use std::sync::{Mutex, OnceLock};

static START_ARGS: OnceLock<Vec<String>> = OnceLock::new();
static DEFERRED: Mutex<Option<bool>> = Mutex::new(None);
static FAILURE: OnceLock<AdminError> = OnceLock::new();

/// Before single-instance ownership and before any window: relaunches through
/// the grant when it is enabled and starts this program
/// (`argus_service::admin::routes_this`). Returns whether this process should
/// end.
pub fn route(id: &str, args: &[String]) -> bool {
    let _ = START_ARGS.set(args.to_vec());
    if !argus_service::admin::supported() {
        return false;
    }
    if args.iter().any(|a| a == argus_service::admin::FALLBACK) {
        let _ = FAILURE.set(AdminError::Fallback);
        return false;
    }
    if args
        .iter()
        .any(|a| a == argus_service::admin::STANDARD_ONCE)
    {
        return false;
    }
    if argus_core::privilege::is_elevated()
        || !argus_service::admin::enabled(id)
        || !argus_service::admin::routes_this(id)
    {
        return false;
    }
    match argus_service::admin::prepare(id, args, true).and_then(|p| p.commit()) {
        Ok(()) => true,
        Err(error) => {
            let _ = FAILURE.set(AdminError::Service { issue: error });
            false
        }
    }
}

/// Whether this start may change where the account's shortcuts and sign-in
/// entry lead. They are the installation's: a portable copy (a build run from
/// the source tree is one too) has the installed identifier, and with it the
/// same administrator startup folder, but leaves them alone, as a test does.
/// What they start goes on working until then. `supported`: debug builds have
/// no administrator start (`argus_service::admin::supported`).
fn may_follow_layout(supported: bool, test: bool, portable: bool) -> bool {
    supported && !test && !portable
}

/// At the start, off the window's thread: when an installer running as
/// another account moved this account's administrator startup folder, its
/// shortcuts and sign-in entry follow the launcher there
/// (`argus_service::admin::follow_layout`).
pub fn follow_layout(app: &Host, test: bool) {
    let portable = crate::updater::status(app).portable;
    if !may_follow_layout(argus_service::admin::supported(), test, portable) {
        return;
    }
    let id = app.config().identifier.clone();
    let spawned = std::thread::Builder::new()
        .name("argus-admin-layout".into())
        .spawn(move || argus_service::admin::follow_layout(&id));
    if let Err(error) = spawned {
        argus_core::diagnostics::warn(
            "administrator shortcut move thread",
            argus_core::diagnostics::io(&error),
        );
    }
}

/// The interface shows its first data: the start that got here succeeded.
pub fn painted() {
    if let Some(args) = START_ARGS.get() {
        argus_service::admin::acknowledge(args);
    }
}

pub fn status(app: &Host) -> argus_service::admin::Status {
    let mut status = argus_service::admin::status(&app.config().identifier);
    if status.enabled && status.error.is_none() {
        status.error = FAILURE.get().cloned();
    }
    status
}

/// Turns the administrator start on or off. Unless `defer`red to the next
/// `apply_mode`, the switch restarts Argus at once with the new privileges.
pub fn set_mode(
    app: &Host,
    enabled: bool,
    defer: bool,
    repair: Option<bool>,
) -> Result<argus_service::admin::Status, Guided> {
    let id = &app.config().identifier;
    let old_source = argus_service::admin::source(id);
    let restart = enabled
        || argus_service::admin::can_drop_elevation()
            .map_err(|issue| crate::errors::service_failure(&issue))?;
    let pending = if !enabled && restart && !defer {
        Some(argus_service::admin::prepare(id, &restart_args(app), false))
    } else {
        None
    };
    let current = argus_service::admin::status(id);
    let mut status = if enabled && current.ready && !repair.unwrap_or(false) {
        current
    } else {
        argus_service::admin::manage(id, enabled)
            .map_err(|error| crate::errors::admin_failure(&error))?
    };
    if status.enabled != enabled || (enabled && !status.ready) {
        return Err(status
            .error
            .as_ref()
            .map(crate::errors::admin_failure)
            .unwrap_or_else(|| argus_core::tr!("admin.notReady").into()));
    }
    // Keep the existing Startup Apps toggle; only its target follows the policy.
    crate::autostart::follow_admin(app, old_source.as_deref());
    if defer {
        *DEFERRED.lock().unwrap() = Some(enabled);
    } else if restart {
        let prepared = match pending {
            Some(prepared) => prepared,
            None => argus_service::admin::prepare(id, &restart_args(app), enabled),
        };
        if let Err(error) = prepared.and_then(|prepared| prepared.commit()) {
            if enabled {
                return Err(crate::errors::service_failure(&error));
            }
            // Revocation remains effective when a damaged runtime prevents
            // preparing a standard-user window. Keep this window available.
            status.error = Some(AdminError::RevokedRestartFailed);
            argus_core::diagnostics::warn(
                "administrator grant revoked; standard restart failed",
                error.diagnostic(),
            );
            return Ok(status);
        }
        app.exit(0);
    }
    Ok(status)
}

/// A restart keeps a hidden window hidden.
fn restart_args(app: &Host) -> Vec<String> {
    let hidden = app
        .get_window("main")
        .is_some_and(|w| !w.is_visible().unwrap_or(false));
    if hidden {
        vec!["--hidden".into()]
    } else {
        Vec::new()
    }
}

/// Applies a change `set_mode` deferred (onboarding finishes first).
pub fn apply_mode(app: &Host) -> Result<(), Guided> {
    let desired = DEFERRED.lock().unwrap().take();
    if let Some(enabled) = desired
        && (enabled
            || argus_service::admin::can_drop_elevation()
                .map_err(|issue| crate::errors::service_failure(&issue))?)
    {
        argus_service::admin::prepare(&app.config().identifier, &restart_args(app), enabled)
            .map_err(|issue| crate::errors::service_failure(&issue))?
            .commit()
            .map_err(|issue| crate::errors::service_failure(&issue))?;
        app.exit(0);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::may_follow_layout;

    #[test]
    fn only_the_installation_moves_the_shortcuts_and_the_sign_in_entry() {
        assert!(may_follow_layout(true, false, false));
        assert!(!may_follow_layout(true, false, true), "a portable copy");
        assert!(!may_follow_layout(true, true, false), "a test instance");
        assert!(!may_follow_layout(false, false, false), "a debug build");
    }
}
