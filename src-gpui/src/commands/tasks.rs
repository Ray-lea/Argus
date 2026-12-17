//! Host commands for task timelines. Mutations are serialized through the
//! same mutex as sampling and persisted before the UI reports success.

use argus_app::tasks_timeline::{
    ProcessInstance, TaskKind, TaskOverview, TaskSeriesView, TaskTimeline, now_ms,
};

use crate::app_command::HostActionError;
use crate::native_runtime::Host;

fn now() -> i64 {
    now_ms()
}

fn overview(timeline: &TaskTimeline) -> TaskOverview {
    timeline.overview(now())
}

fn lock(host: &Host) -> Result<std::sync::MutexGuard<'_, TaskTimeline>, HostActionError> {
    host.tasks()
        .lock()
        .map_err(|_| HostActionError::Message(argus_core::tr!("tasksTimeline.error.busy")))
}

fn finish(timeline: &mut TaskTimeline, changed: bool) -> Result<TaskOverview, HostActionError> {
    if changed {
        timeline
            .save_now()
            .map_err(|error| HostActionError::Message(argus_core::os_message::io_error(&error)))?;
    }
    Ok(overview(timeline))
}

pub fn status(host: &Host) -> Result<TaskOverview, HostActionError> {
    let timeline = lock(host)?;
    Ok(overview(&timeline))
}

pub fn series(host: &Host, start_ms: i64, end_ms: i64) -> Result<TaskSeriesView, HostActionError> {
    let timeline = lock(host)?;
    Ok(timeline.series(start_ms, end_ms))
}

pub fn start(
    host: &Host,
    title: Option<String>,
    kind: TaskKind,
    roots: Vec<ProcessInstance>,
) -> Result<TaskOverview, HostActionError> {
    let mut timeline = lock(host)?;
    timeline.start(
        title,
        &argus_core::tr!("tasksTimeline.defaultTitle"),
        &argus_core::tr!("tasksTimeline.defaultPhase"),
        kind,
        roots,
        now(),
    );
    finish(&mut timeline, true)
}

pub fn attach(
    host: &Host,
    task_id: u64,
    process: ProcessInstance,
) -> Result<TaskOverview, HostActionError> {
    let mut timeline = lock(host)?;
    let changed = timeline.attach(task_id, process, now());
    if !changed {
        return Err(HostActionError::Message(argus_core::tr!(
            "tasksTimeline.error.attach"
        )));
    }
    finish(&mut timeline, true)
}

pub fn phase(
    host: &Host,
    task_id: u64,
    name: Option<String>,
) -> Result<TaskOverview, HostActionError> {
    let mut timeline = lock(host)?;
    let changed = timeline.next_phase(
        task_id,
        name,
        &argus_core::tr!("tasksTimeline.phase"),
        now(),
    );
    if !changed {
        return Err(HostActionError::Message(argus_core::tr!(
            "tasksTimeline.error.inactive"
        )));
    }
    finish(&mut timeline, true)
}

pub fn end(host: &Host, task_id: u64) -> Result<TaskOverview, HostActionError> {
    let mut timeline = lock(host)?;
    let changed = timeline.end(task_id, now());
    if !changed {
        return Err(HostActionError::Message(argus_core::tr!(
            "tasksTimeline.error.inactive"
        )));
    }
    finish(&mut timeline, true)
}

pub fn set_automation(host: &Host, enabled: bool) -> Result<TaskOverview, HostActionError> {
    let mut timeline = lock(host)?;
    let changed = timeline.set_automatic_recording(enabled, now());
    finish(&mut timeline, changed)
}

pub fn add_program(host: &Host, rule: String) -> Result<TaskOverview, HostActionError> {
    let mut timeline = lock(host)?;
    let changed = timeline
        .add_custom_program(&rule)
        .map_err(HostActionError::Message)?;
    finish(&mut timeline, changed)
}

pub fn remove_program(host: &Host, rule: String) -> Result<TaskOverview, HostActionError> {
    let mut timeline = lock(host)?;
    let changed = timeline.remove_custom_program(&rule);
    finish(&mut timeline, changed)
}

pub fn remove(host: &Host, task_id: u64) -> Result<TaskOverview, HostActionError> {
    let mut timeline = lock(host)?;
    let changed = timeline.remove(task_id);
    if !changed {
        return Err(HostActionError::Message(argus_core::tr!(
            "tasksTimeline.error.missing"
        )));
    }
    finish(&mut timeline, true)
}
