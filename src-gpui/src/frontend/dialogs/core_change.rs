//! Keeping processes to cores: the request, and the notice of what came of
//! it, from which it can be taken back.
use super::super::cores;
use super::*;
use crate::app_command::{
    AppCommand, CoreEdit, CoreReply, CoreRequest, HostActionError, RequestMeta,
};
use argus_core::actions::{CoreChange, CoreLimits, Processors};
use argus_view_logic::cores::{Layout, Settled, undo};

/// A notice with a button stays long enough to reach it.
const UNDO_MS: u64 = 8000;

/// `change` for a process kept to `limits`, as far as those are known: an
/// affinity that limits nothing is left alone. Lifting it takes more rights
/// than CPU Sets do, and some processes would refuse the whole change.
fn for_process(change: &CoreChange, limits: Option<&CoreLimits>) -> CoreChange {
    let mut change = change.clone();
    if change.sets.is_some()
        && change.affinity.as_ref().is_some_and(Processors::is_empty)
        && limits.is_some_and(|limits| limits.affinity.is_empty())
    {
        change.affinity = None;
    }
    change
}

/// What takes the changes that were made back, for the processes where that
/// is known and would change something.
fn taken_back(reply: &CoreReply) -> Vec<CoreEdit> {
    reply
        .request
        .edits
        .iter()
        .zip(&reply.results)
        .filter_map(|(edit, result)| {
            let now = result.as_ref().ok()?;
            let back = edit.back.clone().filter(|back| !back.fulfilled_by(now))?;
            Some(CoreEdit {
                change: back,
                back: None,
                ..edit.clone()
            })
        })
        .collect()
}

/// The notice when every process took the change: whether all went as asked,
/// and the text's key below `actions.cores`, with the cores it names.
fn outcome(reply: &CoreReply, layout: &Layout) -> (bool, &'static str, Option<Vec<usize>>) {
    let mut settled: Vec<Settled> = reply
        .request
        .edits
        .iter()
        .zip(&reply.results)
        .filter_map(|(edit, result)| Some(layout.settled(&edit.change, result.as_ref().ok()?)))
        .collect();
    // One that did not go as asked is told of before those that did.
    settled.sort_by_key(|settled| match settled {
        Settled::Held(_) => 0,
        Settled::Confined(_) => 1,
        Settled::Kept(_) | Settled::Free => 2,
    });
    match settled.into_iter().next() {
        Some(Settled::Held(cores)) => (false, "held", Some(cores)),
        Some(Settled::Confined(_)) => (false, "confined", None),
        _ if reply.request.undo => (true, "undone", None),
        Some(Settled::Kept(cores)) => (true, "done", Some(cores)),
        Some(Settled::Free) | None => (true, "lifted", None),
    }
}

impl Desktop {
    /// Keeps the processes of `args` (`members`, `name`, `picked`) to what
    /// its `change` says.
    pub(super) fn set_cores(&mut self, args: &Value, window: &mut Window, cx: &mut Context<Self>) {
        let Ok(change) = serde_json::from_value::<CoreChange>(args["change"].clone()) else {
            return;
        };
        let members = values(&args["members"]);
        if members
            .iter()
            .any(|member| number(member, "createTime") < 0.)
        {
            self.notify_toast(ToastKind::Info, label("processes.identityPending"));
            return;
        }
        if members.is_empty() {
            self.notify_toast(ToastKind::Error, label("actions.staleProcess"));
            return;
        }
        let edits = members
            .iter()
            .map(|member| {
                let pid = member["pid"].as_u64().unwrap_or(0) as u32;
                let create_time = member["createTime"].as_i64().unwrap_or(0);
                let limits = self.core_limits(pid, create_time);
                let change = for_process(&change, limits);
                CoreEdit {
                    pid,
                    create_time,
                    back: limits.map(|limits| undo(&change, limits)),
                    change,
                }
            })
            .collect();
        let request = CoreRequest {
            name: text(args, "name").to_owned(),
            picked: args["picked"].is_u64(),
            undo: false,
            edits,
        };
        self.request_cores(request, window, cx);
    }

    fn request_cores(&mut self, request: CoreRequest, window: &mut Window, cx: &mut Context<Self>) {
        // A fixture's processes are not there to change.
        if self.options.fixture.is_some() {
            return;
        }
        self.request(
            AppCommand::SetCores(request),
            None,
            RequestMeta::default(),
            window,
            cx,
        );
    }

    /// Says what a request came to.
    pub(super) fn cores_done(&mut self, reply: &CoreReply) {
        let request = &reply.request;
        let total = reply.results.len();
        let failed: Vec<_> = request
            .edits
            .iter()
            .zip(&reply.results)
            .filter_map(|(edit, result)| Some((edit.pid, result.as_ref().err()?)))
            .collect();
        let scope = if request.picked {
            "actions.selection.cores"
        } else {
            "actions.cores"
        };
        let back = taken_back(reply);
        if let Some((pid, error)) = failed.first() {
            // One of several names the process that failed.
            let name = if total > 1 || request.picked {
                self.listed_name(*pid)
                    .unwrap_or_else(|| format!("PID {pid}"))
            } else {
                request.name.clone()
            };
            let meta = RequestMeta {
                target_name: Some(name),
                ..Default::default()
            };
            let error = self.action_cause("set_cores", Some(*pid), &meta, error);
            let text = if failed.len() == total {
                argus_core::i18n::format(
                    &format!("{scope}.failed"),
                    &[("name", &request.name), ("error", &error)],
                )
            } else {
                tr!(
                    "actions.cores.partial",
                    count = total - failed.len(),
                    failed = failed.len(),
                    error = error
                )
            };
            // Denied while the service needs an update: the notice leads to
            // its card.
            let outdated = failed
                .iter()
                .any(|(_, error)| matches!(error, HostActionError::ServiceOutdated));
            let mut actions = self.undo_action(request, back);
            if outdated {
                actions.push((
                    label("settings.privilege.update"),
                    Rc::new(
                        |this: &mut Desktop, window: &mut Window, cx: &mut Context<Desktop>| {
                            this.locate_setting("privilege", "privilegedService", window, cx)
                        },
                    ),
                ));
            }
            let ms = if actions.is_empty() { 5000 } else { 10000 };
            self.toast_with(ToastKind::Error, text, ms, actions);
            return;
        }
        let Some(layout) = self.processor_layout() else {
            return;
        };
        let (as_asked, key, numbers) = outcome(reply, &layout);
        if !as_asked
            && let Some((pid, requested, actual)) = request
                .edits
                .iter()
                .zip(&reply.results)
                .find_map(|(edit, result)| {
                    let wanted = edit
                        .change
                        .affinity
                        .as_ref()
                        .filter(|mask| !mask.is_empty())?;
                    let now = result.as_ref().ok()?;
                    (*wanted != now.affinity || layout.numbers(wanted) != layout.effective(now))
                        .then_some((edit.pid, wanted, now))
                })
        {
            let describe = |mask| argus_view_logic::cores::ranges(&layout.numbers(mask));
            let text = tr!(
                "actions.cores.affinityMismatch",
                pid = pid,
                requested = describe(requested),
                affinity = describe(&actual.affinity),
                sets = describe(&actual.sets),
                effective = argus_view_logic::cores::ranges(&layout.effective(actual))
            );
            let actions = self.undo_action(request, back);
            self.toast_with(ToastKind::Error, text, 10000, actions);
            return;
        }
        let cores = numbers.map_or_else(String::new, |numbers| cores::named(&layout, &numbers));
        let text = argus_core::i18n::format(
            &format!("{scope}.{key}"),
            &[
                ("name", &request.name),
                ("count", &total),
                ("cores", &cores),
            ],
        );
        let kind = if as_asked {
            ToastKind::Success
        } else {
            ToastKind::Info
        };
        let actions = self.undo_action(request, back);
        let ms = match (actions.is_empty(), as_asked) {
            (false, _) => UNDO_MS,
            (true, true) => 2500,
            (true, false) => 5000,
        };
        self.toast_with(kind, text, ms, actions);
    }

    /// The button that takes a request back; none where nothing was changed,
    /// or it was itself one that did.
    fn undo_action(&self, request: &CoreRequest, edits: Vec<CoreEdit>) -> Vec<(String, Handler)> {
        if request.undo || edits.is_empty() {
            return Vec::new();
        }
        let request = CoreRequest {
            undo: true,
            edits,
            ..request.clone()
        };
        vec![(
            label("processes.leak.undo"),
            Rc::new(
                move |this: &mut Desktop, window: &mut Window, cx: &mut Context<Desktop>| {
                    this.request_cores(request.clone(), window, cx)
                },
            ),
        )]
    }
}

#[cfg(test)]
mod tests {
    use super::{for_process, outcome, taken_back};
    use crate::app_command::{CoreEdit, CoreReply, CoreRequest, HostActionError};
    use argus_core::actions::{ActionError, CoreChange, CoreLimits, Processors};
    use argus_core::hardware::{CpuInfo, CpuThread};
    use argus_view_logic::cores::Layout;

    fn layout() -> Layout {
        let mut cpu = CpuInfo::default();
        cpu.threads = (0..8)
            .map(|processor| CpuThread {
                processor,
                core: processor.into(),
                ..Default::default()
            })
            .collect();
        Layout::of(&cpu).unwrap()
    }

    fn sets(mask: u64) -> CoreChange {
        CoreChange {
            sets: Some(of(mask)),
            affinity: None,
        }
    }

    fn of(mask: u64) -> Processors {
        match mask {
            0 => Processors::default(),
            mask => Processors::of_group(0, mask),
        }
    }

    fn limits(sets: u64, affinity: u64) -> CoreLimits {
        CoreLimits {
            sets: of(sets),
            affinity: of(affinity),
        }
    }

    fn reply(
        undo: bool,
        items: Vec<(
            CoreChange,
            Option<CoreChange>,
            Result<CoreLimits, HostActionError>,
        )>,
    ) -> CoreReply {
        let mut reply = CoreReply {
            request: CoreRequest {
                undo,
                ..Default::default()
            },
            results: Vec::new(),
        };
        for (change, back, result) in items {
            reply.request.edits.push(CoreEdit {
                pid: 4,
                create_time: 1,
                change,
                back,
            });
            reply.results.push(result);
        }
        reply
    }

    #[test]
    fn an_affinity_that_limits_nothing_is_not_lifted_along_with_cpu_sets() {
        let both = CoreChange {
            affinity: Some(of(0)),
            ..sets(0)
        };
        assert_eq!(for_process(&both, Some(&limits(3, 0))), sets(0));
        // Set, or not known: lifted as asked.
        assert_eq!(for_process(&both, Some(&limits(3, 1))), both);
        assert_eq!(for_process(&both, None), both);
        // Asked for alone, or set to something, it is what is asked for.
        let affinity = CoreChange {
            sets: None,
            affinity: Some(of(0)),
        };
        assert_eq!(for_process(&affinity, Some(&limits(3, 0))), affinity);
    }

    #[test]
    fn only_changes_that_were_made_can_be_taken_back() {
        let denied = || HostActionError::Action(ActionError::AccessDenied);
        let reply = reply(
            false,
            vec![
                (sets(3), Some(sets(0)), Ok(limits(3, 0))),
                (sets(3), Some(sets(3)), Ok(limits(3, 0))),
                (sets(3), None, Ok(limits(3, 0))),
                (sets(3), Some(sets(0)), Err(denied())),
            ],
        );
        let back = taken_back(&reply);
        assert_eq!(back.len(), 1);
        assert_eq!((&back[0].change, &back[0].back), (&sets(0), &None));
    }

    #[test]
    fn the_notice_tells_what_the_processes_are_kept_to() {
        let layout = layout();
        let told = |undo, change: CoreChange, now| {
            outcome(&reply(undo, vec![(change, None, Ok(now))]), &layout)
        };
        assert_eq!(
            told(false, sets(3), limits(3, 0)),
            (true, "done", Some(vec![0, 1]))
        );
        assert_eq!(told(false, sets(0), limits(0, 0)), (true, "lifted", None));
        assert_eq!(told(true, sets(3), limits(3, 0)), (true, "undone", None));
        // A limit that is still there is told, also after taking one back.
        for undo in [false, true] {
            assert_eq!(
                told(undo, sets(3), limits(3, 2)),
                (false, "held", Some(vec![1]))
            );
        }
        // One of several is enough.
        let several = reply(
            false,
            vec![
                (sets(3), None, Ok(limits(3, 0))),
                (sets(3), None, Ok(limits(3, 2))),
            ],
        );
        assert!(!outcome(&several, &layout).0);
    }
}
