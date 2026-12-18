//! Live and `--fixture` command execution backends for the GPUI frontend.

use gpui_kit::gpui::{App, Task};
use serde_json::{Value, json};

use crate::app_command::{AppCommand, AppReply, HostActionError, RequestMeta};
use crate::commands::{self, OnMain, execute};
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
            return self.dispatch_on_main(command, cx);
        }
        let host = self.host.clone();
        if matches!(
            command,
            AppCommand::PickPath { .. } | AppCommand::PickDriverInf
        ) {
            // `rfd::FileDialog` requires a COM STA apartment; spawn a dedicated
            // STA thread instead of running on GPUI's background pool.
            let (tx, rx) = smol::channel::bounded(1);
            let _ = std::thread::Builder::new()
                .name("argus-pick-path".into())
                .spawn(move || {
                    let _ = tx.send_blocking(execute(&host, command));
                });
            // No answer: the thread did not start, or the dialog panicked.
            let task = cx.foreground_executor().spawn(async move {
                rx.recv().await.unwrap_or_else(|_| {
                    Err(HostActionError::Message(argus_core::tr!("host.pickFailed")))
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

impl LiveCommandBackend {
    /// A command that acts on the interface thread: what it changes takes
    /// effect there at once, and the settings it changed are written on the
    /// background executor, as other settings commands write them. Theme
    /// and language answer at once (a request for the settings is never in
    /// flight for them); the hotkey answers once saved, as a failed save
    /// unregisters it again.
    fn dispatch_on_main(&self, command: AppCommand, cx: &App) -> DispatchOutcome {
        match commands::execute_on_main(&self.host, command) {
            OnMain::Done(result) => DispatchOutcome::Immediate(result),
            OnMain::Saving {
                reply,
                unsaved,
                command,
            } => {
                let host = self.host.clone();
                cx.background_executor()
                    .spawn(async move { commands::save_change(&host, &unsaved, command) })
                    .detach();
                DispatchOutcome::Immediate(reply)
            }
            OnMain::Hotkey(change) => {
                let host = self.host.clone();
                let background = cx.background_executor().clone();
                let unsaved = change.unsaved;
                let saved = background.spawn({
                    let host = host.clone();
                    async move { host.settings().save(&unsaved) }
                });
                let task = cx.foreground_executor().spawn(async move {
                    let (result, undo) = commands::finish_hotkey(&host, change.finish, saved.await);
                    if let Some(undo) = undo {
                        let host = host.clone();
                        background
                            .spawn(async move {
                                // A failure is logged where the file is written.
                                let _ = host.settings().save(&undo);
                            })
                            .detach();
                    }
                    Ok(AppReply::Settings(result?))
                });
                DispatchOutcome::Deferred(task)
            }
        }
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
