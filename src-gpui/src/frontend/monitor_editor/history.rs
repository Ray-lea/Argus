//! Undoing in the monitors' editor: every change to the monitor edited, from
//! wherever it came, can be taken back and made again while the window is
//! open. The editor notes how the monitors are as it draws; what changed
//! since is a step. Whether a monitor shows and where the desktop's window
//! lies are no part of one: neither is the editor's to put back.
use super::*;
use crate::frontend::widgets::ButtonExt;
use crate::settings::{DesktopMonitor, TaskbarMonitor};

/// How many steps are kept.
const STEPS: usize = 60;
/// Changes to the same settings within this time of one another are one
/// step: a name being typed, an arrow key held on a slider.
const TOGETHER: Duration = Duration::from_millis(900);

/// A monitor as it was.
#[derive(Clone, Debug, PartialEq)]
enum Look {
    Desktop(Box<DesktopMonitor>),
    Taskbar(Box<TaskbarMonitor>),
}

impl Look {
    fn of(monitor: Monitor, settings: &crate::settings::Settings) -> Self {
        match monitor {
            Monitor::Desktop => Self::Desktop(Box::new(DesktopMonitor {
                enabled: false,
                position: None,
                ..settings.desktop_monitor.clone()
            })),
            Monitor::Taskbar => {
                let mut bar = TaskbarMonitor {
                    enabled: false,
                    ..settings.taskbar_monitor.clone()
                };
                // One left to the taskbar goes back to where that has it.
                bar.place = Some(crate::shell::taskbar_place(&bar));
                Self::Taskbar(Box::new(bar))
            }
        }
    }

    /// The names of the settings it and `other` differ in.
    fn differs(&self, other: &Self) -> Vec<String> {
        let fields = |look: &Self| match look {
            Self::Desktop(monitor) => serde_json::to_value(monitor),
            Self::Taskbar(monitor) => serde_json::to_value(monitor),
        };
        let (Ok(Value::Object(mine)), Ok(Value::Object(theirs))) = (fields(self), fields(other))
        else {
            return Vec::new();
        };
        mine.into_iter()
            .filter(|(name, value)| theirs.get(name) != Some(value))
            .map(|(name, _)| name)
            .collect()
    }

    /// What puts `settings` back to it.
    fn patch(&self, settings: &crate::settings::Settings) -> MonitorPatch {
        match self {
            Self::Desktop(then) => MonitorPatch::Desktop(DesktopMonitorPatch::restoring(
                &settings.desktop_monitor,
                then,
            )),
            Self::Taskbar(then) => MonitorPatch::Taskbar(TaskbarMonitorPatch::restoring(
                &settings.taskbar_monitor,
                then,
            )),
        }
    }
}

/// The steps of one monitor.
#[derive(Default)]
struct Track {
    /// As it was when the editor last drew.
    seen: Option<Look>,
    undo: Vec<Look>,
    redo: Vec<Look>,
    /// When the last step was changed, and what it changes.
    last: Option<(Instant, Vec<String>)>,
}

impl Track {
    /// Notes that the monitor is `now`, and says whether it was otherwise;
    /// `held` while something is dragged, whose changes are one step.
    fn note(&mut self, now: Look, held: bool, at: Instant) -> bool {
        let Some(before) = self.seen.replace(now.clone()) else {
            return false;
        };
        if before == now {
            return false;
        }
        let changed = before.differs(&now);
        let same_step = self.last.as_ref().is_some_and(|(then, fields)| {
            *fields == changed && (held || at.duration_since(*then) < TOGETHER)
        });
        if !same_step {
            self.undo.push(before);
            if self.undo.len() > STEPS {
                self.undo.remove(0);
            }
        }
        self.redo.clear();
        self.last = Some((at, changed));
        true
    }

    /// Takes the last step back, or makes the one taken back again: how the
    /// monitor is to be.
    fn step(&mut self, back: bool) -> Option<Look> {
        let (from, to) = if back {
            (&mut self.undo, &mut self.redo)
        } else {
            (&mut self.redo, &mut self.undo)
        };
        let then = from.pop()?;
        to.extend(self.seen.replace(then.clone()));
        self.last = None;
        Some(then)
    }
}

/// The steps of either monitor, each by itself.
#[derive(Default)]
pub(super) struct History {
    desktop: Track,
    taskbar: Track,
}

impl History {
    fn track(&self, monitor: Monitor) -> &Track {
        match monitor {
            Monitor::Desktop => &self.desktop,
            Monitor::Taskbar => &self.taskbar,
        }
    }

    fn track_mut(&mut self, monitor: Monitor) -> &mut Track {
        match monitor {
            Monitor::Desktop => &mut self.desktop,
            Monitor::Taskbar => &mut self.taskbar,
        }
    }

    /// Whether there is a step to take back, and one to make again.
    pub fn ways(&self, monitor: Monitor) -> [bool; 2] {
        let track = self.track(monitor);
        [!track.undo.is_empty(), !track.redo.is_empty()]
    }
}

impl Desktop {
    /// Notes what changed of the monitors since the editor last drew.
    pub(super) fn note_monitors(&mut self) {
        let held = self.editor_dragging();
        let settings = &self.held.settings.settings;
        for monitor in [Monitor::Desktop, Monitor::Taskbar] {
            let now = Look::of(monitor, settings);
            let track = self.editor.history.track_mut(monitor);
            if track.note(now, held, Instant::now()) {
                // What the stage says was done is no longer the last.
                self.editor.said = None;
            }
        }
    }

    /// Takes the last change to the monitor edited back, or makes it again.
    pub(super) fn step_monitor(&mut self, back: bool, window: &mut Window, cx: &mut Context<Self>) {
        // Letting go of what is dragged puts the monitor as it was laid out
        // when that was taken, over whatever a step made of it.
        if self.dragged().is_some() {
            return;
        }
        // A change made since the last frame is a step of its own.
        self.note_monitors();
        let monitor = self.editor.subject;
        let Some(then) = self.editor.history.track_mut(monitor).step(back) else {
            return;
        };
        self.editor.said = None;
        self.editor.card = None;
        let patch = then.patch(&self.held.settings.settings);
        self.change_monitor(patch, window, cx);
        self.notify_editor(cx);
    }

    /// ↶ and ↷ in the window's title.
    pub(super) fn history_buttons(&self, cx: &Context<Self>) -> [AnyElement; 2] {
        let ways = self.editor.history.ways(self.editor.subject);
        [("undo", "UndoIcon", ways[0]), ("redo", "RedoIcon", ways[1])].map(
            |(name, glyph, there)| {
                let id = SharedString::from(format!("editor-{name}"));
                let tip = label(&format!("components.editor.{name}"));
                self.btn_small(id.clone(), "", Some(glyph), Tone::Ghost)
                    .inert_dimmed(!there)
                    .accessibility_label(tip.clone())
                    .tooltip(move |window, cx| widgets::tooltip(tip.clone(), window, cx))
                    .children(self.editor_anchor(id))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.step_monitor(name == "undo", window, cx);
                    }))
                    .into_any_element()
            },
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{Look, TOGETHER, Track};
    use crate::settings::{DesktopMonitor, TaskbarMonitor};
    use std::time::{Duration, Instant};

    fn zoomed(zoom: u8) -> Look {
        Look::Desktop(Box::new(DesktopMonitor {
            zoom,
            ..Default::default()
        }))
    }

    fn at_opacity(opacity: u8) -> Look {
        Look::Desktop(Box::new(DesktopMonitor {
            opacity,
            ..Default::default()
        }))
    }

    #[test]
    fn a_step_goes_back_and_forth() {
        let start = Instant::now();
        let mut track = Track::default();
        track.note(zoomed(100), false, start);
        assert!(track.undo.is_empty());
        track.note(zoomed(100), false, start);
        assert!(track.undo.is_empty());
        track.note(zoomed(120), false, start);
        let later = start + 2 * TOGETHER;
        track.note(zoomed(140), false, later);
        assert_eq!(track.step(true), Some(zoomed(120)));
        // Put back, it is no step of its own.
        track.note(zoomed(120), false, later);
        assert_eq!(track.step(true), Some(zoomed(100)));
        assert_eq!(track.step(true), None);
        assert_eq!(track.step(false), Some(zoomed(120)));
        assert_eq!(track.step(false), Some(zoomed(140)));
        assert_eq!(track.step(false), None);
        // Another change leaves nothing to make again.
        track.step(true);
        track.note(at_opacity(80), false, later);
        assert!(track.redo.is_empty());
    }

    #[test]
    fn changes_of_the_same_settings_in_a_row_are_one_step() {
        let start = Instant::now();
        let moment = Duration::from_millis(50);
        let mut track = Track::default();
        track.note(zoomed(100), false, start);
        for step in 1..=5u8 {
            track.note(zoomed(100 + step), false, start + moment * u32::from(step));
        }
        // Dragged, however long it is held still.
        track.note(zoomed(120), true, start + 9 * TOGETHER);
        assert_eq!(track.undo, [zoomed(100)]);
        // Other settings are a step apart even right after.
        track.note(at_opacity(80), false, start + 9 * TOGETHER);
        assert_eq!(track.undo.len(), 2);
    }

    #[test]
    fn a_look_names_what_another_differs_in() {
        assert_eq!(zoomed(100).differs(&zoomed(120)), ["zoom"]);
        let usual = Look::Taskbar(Box::default());
        let one_row = Look::Taskbar(Box::new(TaskbarMonitor {
            rows: 1,
            ..Default::default()
        }));
        assert_eq!(usual.differs(&one_row), ["rows"]);
        assert!(usual.differs(&usual).is_empty());
    }
}
