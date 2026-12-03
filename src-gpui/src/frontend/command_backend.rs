//! Live and `--fixture` command execution backends for the GPUI frontend.

use gpui_kit::gpui::{App, Task};
use serde_json::{Value, json};

use crate::app_command::{AppCommand, AppReply, HostActionError, RequestMeta};
use crate::commands::execute;
use crate::native_runtime::Host;

pub(in crate::frontend) enum DispatchOutcome {
    Handled,
    Immediate(Result<AppReply, HostActionError>),
    Deferred(Task<Result<AppReply, HostActionError>>),
}

/// What a fixture needs of the interface to stand in for a command: the live
/// backend looks at none of it.
pub(in crate::frontend) struct Standing<'a> {
    /// Whether the answer the command would give is already held.
    pub cached: bool,
    /// Where a command that is not carried out is noted, with its arguments.
    pub skipped: &'a mut Option<Value>,
}

pub(in crate::frontend) trait CommandBackend {
    fn dispatch(
        &self,
        command: AppCommand,
        meta: &RequestMeta,
        standing: Standing<'_>,
        cx: &App,
    ) -> DispatchOutcome;
}

pub(in crate::frontend) struct LiveCommandBackend {
    pub(in crate::frontend) host: Host,
}

impl CommandBackend for LiveCommandBackend {
    fn dispatch(
        &self,
        command: AppCommand,
        _meta: &RequestMeta,
        _standing: Standing<'_>,
        cx: &App,
    ) -> DispatchOutcome {
        if command.is_main_thread() {
            return DispatchOutcome::Immediate(execute(&self.host, command));
        }
        let host = self.host.clone();
        if matches!(command, AppCommand::PickPath { .. }) {
            // `rfd::FileDialog` requires a COM STA apartment; spawn a dedicated
            // STA thread instead of running on GPUI's background pool.
            let (tx, rx) = smol::channel::bounded(1);
            let _ = std::thread::Builder::new()
                .name("argus-pick-path".into())
                .spawn(move || {
                    let _ = tx.send_blocking(execute(&host, command));
                });
            let task = cx.foreground_executor().spawn(async move {
                rx.recv().await.unwrap_or_else(|_| {
                    Err(HostActionError::Message(argus_core::tr!(
                        "app.invalidRequest"
                    )))
                })
            });
            return DispatchOutcome::Deferred(task);
        }
        let task = cx
            .background_executor()
            .spawn(async move { execute(&host, command) });
        DispatchOutcome::Deferred(task)
    }
}

pub(in crate::frontend) struct FixtureCommandBackend {
    pub(in crate::frontend) live: LiveCommandBackend,
}

impl CommandBackend for FixtureCommandBackend {
    fn dispatch(
        &self,
        command: AppCommand,
        meta: &RequestMeta,
        standing: Standing<'_>,
        cx: &App,
    ) -> DispatchOutcome {
        if !command.is_setter() && standing.cached {
            return DispatchOutcome::Handled;
        }
        if !command.is_fixture_allowed() {
            if !command.is_fixture_polled_skip() {
                *standing.skipped = Some(json!({
                    "command": command.command_name(),
                    "args": command.skipped_args(meta),
                }));
            }
            return DispatchOutcome::Handled;
        }
        self.live.dispatch(command, meta, standing, cx)
    }
}
