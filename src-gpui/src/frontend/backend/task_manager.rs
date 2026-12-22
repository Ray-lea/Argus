//! Keep the launcher handshake off the window thread. A success for a real
//! activation also needs a visible window that is still processing frames.
use super::{Context, Desktop, Window};
use crate::{
    startup_timeline::{self, Step},
    task_manager_start,
};
use argus_service::taskmgr::ready;

/// The preference that fades the window in for a Task Manager entry too
/// (Settings, Motion); off by default, the window shows at once.
pub(in crate::frontend) const TASK_MANAGER_FADE: &str = "motion.taskManager";

#[derive(Default)]
pub(in crate::frontend) struct TaskManagerActivation {
    pub(super) pending: bool,
    checking: bool,
}

impl Desktop {
    pub(super) fn task_manager_requested(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // A forwarded request can arrive before the cold start has any data.
        // Coalesce arrivals while the previous batch is authenticating.
        self.task_manager.pending = true;
        if !self.first_frame || self.task_manager.checking {
            return;
        }
        self.task_manager.pending = false;
        self.task_manager.checking = true;
        cx.spawn_in(window, async move |this, cx| {
            let completed = smol::unblock(|| {
                crate::ui_stall::checking(|| ready::complete(startup_timeline::handshake))
            })
            .await;
            let _ = this.update_in(cx, |this, window, cx| {
                let _stage =
                    gpui_windows::ui_activity::enter(gpui_windows::ui_activity::Stage::Ready);
                this.task_manager.checking = false;
                if this.host.exit_code().is_some() {
                    return;
                }
                let mut visible = Vec::new();
                for completion in completed {
                    if completion.should_show() {
                        visible.push(completion);
                    } else {
                        // Probes do not show a window. An expired parent cannot
                        // use the acknowledgement or take the foreground.
                        if completion.initial_probe() {
                            task_manager_start::acknowledge_probe(|| completion.acknowledge());
                        } else {
                            completion.acknowledge();
                        }
                    }
                }
                if !visible.is_empty() {
                    this.show_task_manager(visible, window);
                }
                let pending = this.task_manager.pending || ready::has_pending();
                if let Some(action) = task_manager_start::finish_probe(pending) {
                    if action == task_manager_start::AfterProbe::Exit {
                        // Stop discovery while this thread still pumps messages.
                        // Keep the mutex until settings and history are closed.
                        crate::instance::shutdown(&this.host);
                        this.host.exit(0);
                    }
                    startup_timeline::finish(false);
                } else if pending {
                    this.task_manager_requested(window, cx);
                }
            });
        })
        .detach();
    }

    fn show_task_manager(&self, requests: Vec<ready::Completion>, window: &mut Window) {
        if !requests.iter().any(ready::Completion::should_show) {
            return;
        }
        crate::platform::promote_probe(&self.host, self.options.test);
        // A fade in still shows the window at once (transparent), so the
        // check below sees it visible; the fade ends opaque on its own.
        crate::shell::show_task_manager(
            &self.host,
            self.prefs.get::<bool>(TASK_MANAGER_FADE, false),
        );
        startup_timeline::mark(Step::Shown);
        let host = self.host.clone();
        // A callback runs before drawing. Wait through a full redraw before
        // reporting success. If the UI wedges, the independent launcher still
        // owns the timeout and opens Windows Task Manager.
        window.on_next_frame(move |window, _| {
            window.on_next_frame(move |_, _| {
                if host.exit_code().is_none()
                    && host.get_window("main").is_some_and(|w| {
                        w.is_visible().unwrap_or(false) && !w.is_minimized().unwrap_or(true)
                    })
                {
                    let mut finished = false;
                    for request in requests {
                        finished |= task_manager_start::acknowledge_show(|| request.acknowledge());
                    }
                    if finished {
                        startup_timeline::finish(false);
                    }
                }
            });
            window.refresh();
        });
        window.refresh();
    }
}
