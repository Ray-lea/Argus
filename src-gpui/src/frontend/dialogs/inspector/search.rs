//! One search per inspector opening. No process inventory on a typing event.
use super::*;
use argus_core::inspector::Entry;
use argus_view_logic::inspector::search::{Filter, matches_process};
use std::sync::atomic::{AtomicBool, Ordering};

const MAX_RESULTS: usize = 5000;
const MAX_TEXT: usize = 8 * 1024 * 1024;

pub(super) struct Hit {
    pub process: Arc<str>,
    pub request: Request,
    pub entry: Entry,
}

#[derive(Default)]
pub(in crate::frontend) struct Search {
    pub(super) visible: usize,
    pub(super) object_type: Option<String>,
    pub(super) types: Vec<(String, usize)>,
    pub(super) locate: Option<Entry>,
    pub(super) stale: bool,
    subscriptions: Vec<Subscription>,
    pub(super) scope: usize,
    pub(super) mode: usize,
    pub(super) applied: Filter,
    pub(super) hits: Vec<Hit>,
    pub(super) selected: Option<usize>,
    pub(super) sort: Option<(usize, bool)>,
    pub(super) scroll: UniformListScrollHandle,
    pub(super) done: usize,
    pub(super) total: usize,
    pub(super) partial: usize,
    pub(super) denied: usize,
    pub(super) ran: bool,
    pub(super) truncated: bool,
    pub(super) stopped: bool,
    pub(super) running: Option<Arc<AtomicBool>>,
}

impl Drop for Search {
    fn drop(&mut self) {
        self.stop();
    }
}

impl Search {
    pub(super) fn invalidate(&mut self) {
        if self.running.is_none() {
            self.ran = false;
            self.hits.clear();
            self.selected = None;
            self.truncated = false;
            self.stopped = false;
        }
    }

    pub(super) fn stop(&mut self) {
        if let Some(token) = self.running.take() {
            token.store(true, Ordering::Release);
            self.stopped = true;
        }
    }
}

fn field(modal: &Modal) -> &'static str {
    if boolean(&modal.args, "global") {
        "objectQuery"
    } else {
        serde_json::from_value::<Kind>(modal.args["tab"].clone())
            .unwrap_or_default()
            .key()
    }
}

impl Desktop {
    pub(in crate::frontend::dialogs) fn init_inspection_search(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(modal) = self.overlay.modal.as_ref() else {
            return;
        };
        let global = boolean(&modal.args, "global");
        let kind = serde_json::from_value::<Kind>(modal.args["tab"].clone()).unwrap_or_default();
        self.overlay.inspection_search = Search::default();
        // Dialog focus is outside the page root's key dispatch path. Intercept
        // only for the lifetime of this opening and only in its own window.
        let owner = cx.weak_entity();
        let host = window.window_handle();
        self.overlay
            .inspection_search
            .subscriptions
            .push(cx.intercept_keystrokes(move |event, window, cx| {
                if window.window_handle() == host
                    && owner
                        .update(cx, |this, cx| {
                            this.inspection_key(&event.keystroke, window, cx)
                        })
                        .unwrap_or(false)
                {
                    cx.stop_propagation();
                }
            }));
        let fields = if global {
            vec!["objectQuery", "processQuery"]
        } else {
            Kind::ALL.map(Kind::key).to_vec()
        };
        for key in fields {
            self.form(key, "", window, cx);
            let input = self.overlay.forms[key].clone();
            self.overlay
                .inspection_search
                .subscriptions
                .push(cx.subscribe_in(
                    &input,
                    window,
                    move |this, _, event, window, cx| match event {
                        InputEvent::Change => {
                            if global {
                                this.overlay.inspection_search.invalidate();
                            }
                            window.refresh();
                            cx.notify();
                        }
                        InputEvent::PressEnter { .. } if global => {
                            this.start_object_search(window, cx)
                        }
                        _ => {}
                    },
                ));
        }
        if global {
            self.overlay.forms["objectQuery"].update(cx, |s, cx| s.focus(window, cx));
        } else {
            self.read_inspector(kind, window, cx);
        }
    }

    pub(in crate::frontend) fn clear_inspection_search(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(modal) = self
            .overlay
            .modal
            .as_ref()
            .filter(|m| m.kind == ModalKind::Inspector)
        else {
            return false;
        };
        if self.overlay.inspection_search.running.is_some() {
            self.overlay.inspection_search.stop();
        } else if let Some(input) = self
            .overlay
            .forms
            .get(field(modal))
            .filter(|s| !s.read(cx).value().is_empty())
        {
            input.update(cx, |s, cx| s.set_value("", window, cx));
            if boolean(&modal.args, "global") {
                self.overlay.inspection_search.invalidate();
            }
        } else if field(modal) == Kind::Handles.key()
            && self.overlay.inspection_search.object_type.is_some()
        {
            self.overlay.inspection_search.object_type = None;
        } else {
            return false;
        }
        window.refresh();
        cx.notify();
        true
    }

    fn inspection_key(
        &mut self,
        stroke: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let m = stroke.modifiers;
        let key = stroke.key.as_str();
        let find = key == "f" && m.control && !m.alt && !m.platform;
        let Some(modal) = self
            .overlay
            .modal
            .as_ref()
            .filter(|m| m.kind == ModalKind::Inspector)
        else {
            return false;
        };
        if self.select_in(window) {
            return false;
        }
        if find {
            if let Some(input) = self.overlay.forms.get(field(modal)) {
                Self::focus_search_input(input, window, cx);
            }
        } else if key == "c"
            && m.control
            && !m.alt
            && !m.platform
            && !boolean(&modal.args, "global")
        {
            if !m.shift
                && self.overlay.forms[field(modal)]
                    .read(cx)
                    .focus_handle(cx)
                    .is_focused(window)
            {
                return false;
            }
            self.copy_inspection_rows(m.shift, cx);
        } else if key == "escape" {
            return self.clear_inspection_search(window, cx);
        } else if key == "f5" {
            if boolean(&modal.args, "global") {
                self.start_object_search(window, cx);
            } else {
                self.read_inspector(
                    serde_json::from_value(modal.args["tab"].clone()).unwrap_or_default(),
                    window,
                    cx,
                );
            }
        } else {
            return false;
        }
        true
    }

    pub(in crate::frontend) fn start_object_search(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(modal) = self
            .overlay
            .modal
            .as_ref()
            .filter(|m| m.kind == ModalKind::Inspector && boolean(&m.args, "global"))
        else {
            return;
        };
        let opening = modal.id;
        let query = self.overlay.forms["objectQuery"]
            .read(cx)
            .value()
            .trim()
            .to_owned();
        let process = self.overlay.forms["processQuery"]
            .read(cx)
            .value()
            .trim()
            .to_owned();
        let search = &mut self.overlay.inspection_search;
        if query.is_empty() || search.running.is_some() {
            return;
        }
        let filter = Filter {
            query,
            exact: search.mode & 1 != 0,
            case_sensitive: search.mode & 2 != 0,
            object_type: None,
        };
        let kinds: &[Kind] = match search.scope {
            1 => &[Kind::Handles],
            2 => &[Kind::Modules],
            3 => &[Kind::Files],
            _ => &[Kind::Modules, Kind::Handles],
        };
        let mut jobs = Vec::new();
        let fixture = self.options.fixture.is_some();
        let preload = fixture.then(|| self.held.inspector.clone()).flatten();
        if fixture {
            // Fixture windows must never issue live inspection commands.
            if let Some(report) = &preload
                && kinds.contains(&report.request.kind)
            {
                let name = self
                    .snapshot
                    .as_ref()
                    .and_then(|s| {
                        s.processes.iter().find(|p| {
                            p.pid == report.request.pid
                                && p.create_time == report.request.create_time
                        })
                    })
                    .map(|p| p.name.clone())
                    .unwrap_or_else(|| Arc::from(report.request.pid.to_string()));
                if matches_process(&name, report.request.pid, &process) {
                    jobs.push((name, report.request));
                }
            }
        } else if let Some(snapshot) = &self.snapshot {
            for kind in kinds {
                for p in &snapshot.processes {
                    if p.pid == 0
                        || p.create_time.is_pending()
                        || !matches_process(&p.name, p.pid, &process)
                    {
                        continue;
                    }
                    jobs.push((
                        p.name.clone(),
                        Request {
                            pid: p.pid,
                            create_time: p.create_time,
                            kind: *kind,
                        },
                    ));
                }
            }
        }
        search.applied = filter.clone();
        search.ran = true;
        search.sort = None;
        search.hits.clear();
        search.scroll = UniformListScrollHandle::default();
        search.selected = None;
        search.done = 0;
        search.total = jobs.len();
        search.denied = 0;
        search.partial = 0;
        search.stopped = false;
        search.truncated = false;
        window.refresh();
        cx.notify();
        if jobs.is_empty() {
            return;
        }
        let token = Arc::new(AtomicBool::new(false));
        search.running = Some(token.clone());
        let filter = Arc::new(filter);
        cx.spawn_in(window, async move |this, cx| {
            let mut remaining = MAX_RESULTS;
            let mut bytes = MAX_TEXT;
            for (process, request) in jobs {
                if token.load(Ordering::Acquire) {
                    break;
                }
                let cancel = token.clone();
                let filter = filter.clone();
                let existing = preload.clone();
                let (hits, partial, denied, limited, remaining_bytes) = cx
                    .background_executor()
                    .spawn(async move {
                        let report = existing.unwrap_or_else(|| {
                            Arc::new(argus_service::inspector::query_until_cancelled(
                                request,
                                || cancel.load(Ordering::Acquire),
                            ))
                        });
                        let mut batch = Vec::new();
                        let mut limited = false;
                        for i in filter.rows(&report) {
                            let entry = &report.entries[i];
                            let len = argus_view_logic::inspector::cells(entry)
                                .iter()
                                .map(String::len)
                                .sum::<usize>();
                            if batch.len() >= remaining || len > bytes {
                                limited = true;
                                break;
                            }
                            bytes -= len;
                            batch.push(Hit {
                                process: process.clone(),
                                request,
                                entry: entry.clone(),
                            });
                        }
                        (
                            batch,
                            report.incomplete || report.error.is_some(),
                            matches!(
                                report.error,
                                Some(argus_core::actions::ActionError::AccessDenied)
                            ),
                            limited,
                            bytes,
                        )
                    })
                    .await;
                bytes = remaining_bytes;
                remaining -= hits.len();
                if token.load(Ordering::Acquire) {
                    break;
                }
                let more = this
                    .update_in(cx, |this, window, cx| {
                        if !this
                            .overlay
                            .modal
                            .iter()
                            .chain(&this.overlay.below)
                            .any(|m| m.id == opening)
                        {
                            return false;
                        }
                        let search = &mut this.overlay.inspection_search;
                        if !search
                            .running
                            .as_ref()
                            .is_some_and(|active| Arc::ptr_eq(active, &token))
                        {
                            return false;
                        }
                        search.hits.extend(hits);
                        search.done += 1;
                        search.partial += usize::from(partial);
                        search.denied += usize::from(denied);
                        search.truncated =
                            limited || (remaining == 0 && search.done < search.total);
                        if search.truncated || search.done == search.total {
                            search.running = None;
                        }
                        window.refresh();
                        cx.notify();
                        search.running.is_some()
                    })
                    .unwrap_or(false);
                if !more {
                    break;
                }
            }
        })
        .detach();
    }
}
