//! The Shell may stop pumping messages. Keep one latest tray state on a
//! dedicated worker so neither sampling nor the interface waits for Explorer.
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Default)]
pub(super) struct Update {
    pub title: String,
    pub badge: bool,
    pub generation: u64,
    pub closed: bool,
    /// The icon is taken off the tray (`tray_visible` off) while Argus runs on.
    pub hidden: bool,
    /// What the icon shows (`tray_icon`).
    pub look: crate::settings::TrayIcon,
    /// The runner's frame, wrapped into `tray_icon::FRAMES`.
    pub frame: u8,
    /// The latest CPU load in percent, for a live icon.
    pub load: Option<u8>,
    /// The recent loads, oldest first, ending with `load`: the columns of the
    /// live icon that shows them.
    pub recent: [Option<u8>; super::tray_icon::RECENT],
    /// How `load` stands against the CPU's limits: 0 normal, 1 high, 2
    /// critical (`tray_icon::Spec::level`).
    pub level: u8,
    /// Memory in use in percent; the runner's colour.
    pub memory: Option<u8>,
    /// The taskbar is light (`SystemUsesLightTheme`).
    pub light: bool,
    /// The system tooltip shows on hover; off, the hover card does.
    pub tip: bool,
    /// The latest notification from the icon; the icon shows each one once.
    pub notification: Option<Notification>,
}

/// A Windows notification from the tray icon (`NIF_INFO`).
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Notification {
    /// Counts up from 1: a notification the icon has shown is not shown again
    /// when the state is written for something else.
    pub number: u64,
    pub title: String,
    pub text: String,
}

struct State {
    update: Update,
    standby: bool,
    revision: u64,
    runner_epoch: u64,
    /// True once `write` accepted `revision` without a newer change queued.
    synced: bool,
    done: bool,
}

/// How long the runner holds a frame at `load` percent: RunCat365's pace,
/// `500 / max(1, load / 5)` ms, which tops out at 40 frames a second. Only
/// the runner animates, and only while it shows; every other look waits for
/// a new sample.
fn frame_interval(update: &Update) -> Option<Duration> {
    if update.look != crate::settings::TrayIcon::Runner || update.hidden {
        return None;
    }
    let rate = (f32::from(update.load.unwrap_or(0).min(100)) / 5.).max(1.);
    Some(Duration::from_millis((500. / rate).round() as u64))
}

pub(super) struct Worker {
    shared: Arc<(Mutex<State>, Condvar)>,
}

impl Worker {
    pub fn spawn(
        initial: Update,
        mut write: impl FnMut(Update) -> bool + Send + 'static,
    ) -> std::io::Result<Self> {
        let shared = Arc::new((
            Mutex::new(State {
                update: initial,
                standby: argus_core::standby::active().is_none(),
                revision: 1,
                runner_epoch: 1,
                synced: false,
                done: false,
            }),
            Condvar::new(),
        ));
        let worker = shared.clone();
        std::thread::Builder::new()
            .name("argus-tray".into())
            .spawn(move || {
                argus_core::privilege::lower_current_thread_priority();
                let mut applied = 0;
                let mut seen_epoch = 0;
                let mut last_step = Instant::now();
                loop {
                    let mut state = worker.0.lock().unwrap();
                    while !state.update.closed {
                        if state.standby {
                            state = worker.1.wait(state).unwrap();
                            continue;
                        }
                        if state.revision != applied {
                            break;
                        }
                        let Some(interval) = frame_interval(&state.update) else {
                            state = worker.1.wait(state).unwrap();
                            continue;
                        };
                        if seen_epoch != state.runner_epoch {
                            seen_epoch = state.runner_epoch;
                            last_step = Instant::now();
                        }
                        let due = last_step + interval;
                        let now = Instant::now();
                        if now >= due {
                            state.update.frame =
                                (state.update.frame + 1) % super::tray_icon::FRAMES as u8;
                            state.revision = state.revision.wrapping_add(1);
                            state.synced = false;
                            last_step = now;
                            break;
                        }
                        state = worker.1.wait_timeout(state, due - now).unwrap().0;
                    }
                    if !state.update.closed
                        && let Some(interval) = frame_interval(&state.update)
                    {
                        if seen_epoch != state.runner_epoch {
                            seen_epoch = state.runner_epoch;
                            last_step = Instant::now();
                        } else {
                            let now = Instant::now();
                            if now >= last_step + interval {
                                state.update.frame =
                                    (state.update.frame + 1) % super::tray_icon::FRAMES as u8;
                                last_step = now;
                            }
                        }
                    }
                    applied = state.revision;
                    let update = state.update.clone();
                    let closed = update.closed;
                    drop(state);
                    let ok = write(update);
                    if closed {
                        break;
                    }
                    let mut state = worker.0.lock().unwrap();
                    if state.revision == applied {
                        state.synced = ok;
                    }
                }
                drop(write);
                worker.0.lock().unwrap().done = true;
                worker.1.notify_all();
            })?;
        Ok(Self { shared })
    }

    pub fn title(&self, title: &str) {
        self.update(|state, _, synced| {
            // An unchanged reading still retries an Explorer endpoint that had failed.
            if state.title == title && synced {
                return false;
            }
            if state.title != title {
                state.title = title.to_owned();
            }
            true
        });
    }

    /// A new sample: the tooltip, the load a live icon shows and how it
    /// stands against its limits (`level`), and the memory use that colours
    /// the runner. Skips waking the worker and calling `Shell_NotifyIconW`
    /// when the shell has already accepted an identical tooltip and visual
    /// icon state.
    pub fn reading(&self, title: &str, load: u8, level: u8, memory: u8) {
        let mut state = self.shared.0.lock().unwrap();
        if state.update.closed {
            return;
        }
        let before_load = state.update.load;
        let before_recent = state.update.recent;
        let before_level = state.update.level;
        let before_tier = super::tray_icon::memory_tier(state.update.memory);
        let before_interval = frame_interval(&state.update);

        let title_changed = state.update.title != title;
        if title_changed {
            state.update.title = title.to_owned();
        }
        state.update.load = Some(load);
        state.update.level = level;
        state.update.memory = Some(memory);
        state.update.recent.rotate_left(1);
        *state.update.recent.last_mut().unwrap() = Some(load);
        // A hidden icon keeps the readings for when it shows again, without
        // waking the worker.
        if state.update.hidden {
            return;
        }

        let icon_changed = match state.update.look {
            crate::settings::TrayIcon::Logo => false,
            crate::settings::TrayIcon::Load => {
                state.update.recent != before_recent || level != before_level
            }
            crate::settings::TrayIcon::Share | crate::settings::TrayIcon::Number => {
                state.update.load != before_load || level != before_level
            }
            crate::settings::TrayIcon::Runner => {
                super::tray_icon::memory_tier(state.update.memory) != before_tier
            }
        };
        if title_changed || icon_changed || !state.synced {
            state.synced = false;
            state.revision = state.revision.wrapping_add(1);
            self.shared.1.notify_one();
        } else if frame_interval(&state.update) < before_interval {
            // Shorten the runner's current wait without forcing an out-of-turn write.
            self.shared.1.notify_one();
        }
    }

    /// Whether the icon shows, its look and whether the system tooltip shows.
    pub fn style(&self, visible: bool, look: crate::settings::TrayIcon, tip: bool) {
        self.update(|state, epoch, _| {
            if state.hidden != visible && state.look == look && state.tip == tip {
                return false;
            }
            if state.hidden == visible {
                state.hidden = !visible;
                // The runner shown again starts its pace afresh.
                *epoch = epoch.wrapping_add(1);
            }
            // A newly chosen runner starts from its first frame.
            if state.look != look {
                state.frame = 0;
                if look == crate::settings::TrayIcon::Runner {
                    *epoch = epoch.wrapping_add(1);
                }
            }
            state.look = look;
            state.tip = tip;
            true
        });
    }

    /// The taskbar's theme, which a live icon's glyph follows.
    pub fn taskbar(&self, light: bool) {
        self.update(|state, _, _| {
            if state.light == light {
                return false;
            }
            state.light = light;
            true
        });
    }

    /// Shows a Windows notification from the icon, once. A hidden icon
    /// shows none, nor keeps it for when it shows again.
    pub fn notify(&self, title: &str, text: &str) {
        self.update(|state, _, _| {
            if state.hidden {
                return false;
            }
            let number = state.notification.as_ref().map_or(0, |n| n.number) + 1;
            state.notification = Some(Notification {
                number,
                title: title.to_owned(),
                text: text.to_owned(),
            });
            true
        });
    }

    pub fn badge(&self, badge: bool) {
        self.update(|state, _, _| {
            if state.badge == badge {
                return false;
            }
            state.badge = badge;
            true
        });
    }

    pub fn recreate(&self) {
        self.update(|state, _, _| {
            state.generation = state.generation.wrapping_add(1);
            true
        });
    }

    /// Keep the latest readings and Explorer restarts queued. On wake, retry
    /// even an unchanged icon and start a fresh animation interval.
    pub fn set_standby(&self, paused: bool) {
        let mut state = self.shared.0.lock().unwrap();
        if state.standby != paused {
            state.standby = paused;
            state.runner_epoch = state.runner_epoch.wrapping_add(1);
            state.revision = state.revision.wrapping_add(1);
            state.synced = false;
            self.shared.1.notify_one();
        }
    }

    fn update(&self, update: impl FnOnce(&mut Update, &mut u64, bool) -> bool) {
        let mut state = self.shared.0.lock().unwrap();
        if state.update.closed {
            return;
        }
        let synced = state.synced;
        let State {
            update: current,
            runner_epoch,
            ..
        } = &mut *state;
        if !update(current, runner_epoch, synced) {
            return;
        }
        state.synced = false;
        state.revision = state.revision.wrapping_add(1);
        self.shared.1.notify_one();
    }

    pub fn shutdown(&self, budget: Duration) {
        let until = Instant::now() + budget;
        let mut state = self.shared.0.lock().unwrap();
        state.update.closed = true;
        self.shared.1.notify_all();
        while !state.done && Instant::now() < until {
            state = self
                .shared
                .1
                .wait_timeout(state, until.saturating_duration_since(Instant::now()))
                .unwrap()
                .0;
        }
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.shutdown(Duration::ZERO);
    }
}

#[cfg(test)]
mod tests {
    use super::{Update, Worker};
    use crate::settings::TrayIcon;
    use crate::shell::tray_icon::FRAMES;
    use std::{
        sync::mpsc,
        time::{Duration, Instant},
    };

    /// How long the worker may take to get its turn on a busy machine: it runs
    /// at a lower priority. Only a hang reaches it.
    const PATIENCE: Duration = Duration::from_secs(60);

    fn initial() -> Update {
        Update {
            title: "initial".into(),
            ..Update::default()
        }
    }

    #[test]
    fn standby_holds_animation_and_recreation_but_allows_shutdown() {
        let (tx, rx) = mpsc::channel();
        let worker = Worker::spawn(initial(), move |update| tx.send(update).is_ok()).unwrap();
        let wait = PATIENCE;
        let first = rx.recv_timeout(wait).unwrap();
        worker.set_standby(true);
        worker.style(true, TrayIcon::Runner, true);
        worker.reading("latest", 100, 1, 50);
        worker.recreate();
        assert!(rx.recv_timeout(Duration::from_millis(100)).is_err());
        worker.style(true, TrayIcon::Number, true);
        worker.set_standby(false);
        let resumed = rx.recv_timeout(wait).unwrap();
        assert_ne!(resumed.generation, first.generation);
        assert_eq!(resumed.load, Some(100));
        assert_eq!(resumed.look, TrayIcon::Number);
        worker.set_standby(true);
        worker.shutdown(wait);
        assert!(rx.recv_timeout(wait).unwrap().closed);
    }

    #[test]
    fn a_hung_shell_does_not_block_updates_and_only_the_latest_state_is_sent() {
        let (entered, waiting) = mpsc::channel();
        let (release, gate) = mpsc::channel();
        let (seen, results) = mpsc::channel();
        let mut first = true;
        let worker = Worker::spawn(initial(), move |update| {
            if first {
                first = false;
                entered.send(()).unwrap();
                let _ = gate.recv_timeout(PATIENCE);
            }
            seen.send(update).unwrap();
            true
        })
        .unwrap();
        waiting.recv_timeout(PATIENCE).unwrap();
        let started = Instant::now();
        for i in 0..20_000 {
            worker.title(&i.to_string());
        }
        for load in 0..=100 {
            worker.reading("19999", load, 0, load);
        }
        worker.style(true, TrayIcon::Number, true);
        worker.taskbar(true);
        worker.badge(true);
        worker.notify("first", "text");
        worker.notify("second", "text");
        worker.recreate();
        // Long before the shell answers by itself.
        assert!(started.elapsed() < PATIENCE / 2);
        release.send(()).unwrap();
        assert_eq!(results.recv_timeout(PATIENCE).unwrap().title, "initial");
        let last = results.recv_timeout(PATIENCE).unwrap();
        assert_eq!(last.title, "19999");
        assert!(last.badge && last.generation == 1);
        assert_eq!(last.load, Some(100));
        assert_eq!(last.memory, Some(100));
        // Readings sent while the shell was busy still reach the columns.
        assert_eq!(last.recent, [95, 96, 97, 98, 99, 100].map(Some));
        assert!(last.look == TrayIcon::Number && last.tip && last.light);
        // Only the latest notification is left to show.
        let notification = last.notification.expect("a notification");
        assert_eq!(
            (notification.number, notification.title.as_str()),
            (2, "second")
        );
        worker.shutdown(PATIENCE);
        assert!(results.recv_timeout(PATIENCE).unwrap().closed);
    }

    #[test]
    fn shutdown_has_a_deadline_while_the_shell_is_unresponsive() {
        let (entered, waiting) = mpsc::channel();
        let (release, gate) = mpsc::channel();
        let mut first = true;
        let worker = Worker::spawn(initial(), move |_| {
            if first {
                first = false;
                entered.send(()).unwrap();
                let _ = gate.recv_timeout(PATIENCE);
            }
            true
        })
        .unwrap();
        waiting.recv_timeout(PATIENCE).unwrap();
        let started = Instant::now();
        worker.shutdown(Duration::from_millis(20));
        assert!(started.elapsed() < PATIENCE / 2);
        release.send(()).unwrap();
        worker.shutdown(PATIENCE);
    }

    #[test]
    fn the_runner_pace_follows_the_load_and_stops_at_forty_frames_a_second() {
        let at = |look: TrayIcon, load: Option<u8>| {
            super::frame_interval(&Update {
                look,
                load,
                ..Update::default()
            })
        };
        // RunCat365's pace: 500 / max(1, load / 5) ms.
        assert_eq!(
            at(TrayIcon::Runner, Some(100)),
            Some(Duration::from_millis(25))
        );
        assert_eq!(
            at(TrayIcon::Runner, Some(50)),
            Some(Duration::from_millis(50))
        );
        assert_eq!(
            at(TrayIcon::Runner, Some(25)),
            Some(Duration::from_millis(100))
        );
        assert_eq!(
            at(TrayIcon::Runner, Some(0)),
            Some(Duration::from_millis(500))
        );
        assert_eq!(at(TrayIcon::Runner, None), Some(Duration::from_millis(500)));
        // Every other look waits for the next sample.
        for look in [
            TrayIcon::Logo,
            TrayIcon::Load,
            TrayIcon::Share,
            TrayIcon::Number,
        ] {
            assert_eq!(at(look, Some(100)), None, "{look:?}");
        }
    }

    #[test]
    fn the_runner_advances_frames_without_new_samples() {
        let (seen, frames) = mpsc::channel();
        let worker = Worker::spawn(
            Update {
                look: TrayIcon::Runner,
                load: Some(100),
                ..Update::default()
            },
            move |update| {
                if !update.closed {
                    let _ = seen.send(update.frame);
                }
                true
            },
        )
        .unwrap();
        let mut drawn = Vec::new();
        while drawn.len() < 6 {
            drawn.push(frames.recv_timeout(PATIENCE).unwrap());
        }
        worker.shutdown(PATIENCE);
        assert_eq!(drawn[0], 0);
        for pair in drawn.windows(2) {
            assert_eq!(pair[1], (pair[0] + 1) % FRAMES as u8);
        }
    }

    #[test]
    fn samples_arriving_faster_than_a_frame_do_not_stall_the_runner() {
        let (seen, frames) = mpsc::channel();
        // 50 % load holds each frame for 50 ms; samples every 12 ms must not
        // push the deadline back on every reading.
        let worker = Worker::spawn(
            Update {
                look: TrayIcon::Runner,
                load: Some(50),
                ..Update::default()
            },
            move |update| {
                if !update.closed {
                    let _ = seen.send(update.frame);
                }
                true
            },
        )
        .unwrap();
        let deadline = Instant::now() + PATIENCE;
        let mut distinct: Vec<u8> = Vec::new();
        let mut tick = 0;
        while distinct.len() < 3 {
            assert!(Instant::now() < deadline, "frames seen: {distinct:?}");
            std::thread::sleep(Duration::from_millis(12));
            worker.reading(&format!("tick {tick}"), 50, 0, 40);
            tick += 1;
            for frame in frames.try_iter() {
                if distinct.last().copied() != Some(frame) {
                    distinct.push(frame);
                }
            }
        }
        worker.shutdown(PATIENCE);
        assert_eq!(distinct[0], 0);
        for pair in distinct.windows(2) {
            assert_eq!(pair[1], (pair[0] + 1) % FRAMES as u8);
        }
    }

    #[test]
    fn a_still_icon_does_not_repaint_without_a_new_sample() {
        let (seen, frames) = mpsc::channel();
        let worker = Worker::spawn(
            Update {
                look: TrayIcon::Load,
                load: Some(100),
                ..Update::default()
            },
            move |update| {
                if !update.closed {
                    let _ = seen.send(update.frame);
                }
                true
            },
        )
        .unwrap();
        frames.recv_timeout(PATIENCE).unwrap();
        // Well past the runner's fastest frame: a still icon stays put.
        assert!(frames.recv_timeout(Duration::from_millis(200)).is_err());
        worker.shutdown(Duration::from_secs(1));
    }

    #[test]
    fn a_hidden_icon_stays_still_drops_notifications_and_shows_the_latest_reading_again() {
        let (seen, writes) = mpsc::channel();
        let worker = Worker::spawn(
            Update {
                look: TrayIcon::Runner,
                load: Some(100),
                hidden: true,
                ..Update::default()
            },
            move |update| {
                if !update.closed {
                    let _ = seen.send(update);
                }
                true
            },
        )
        .unwrap();
        // The first write takes the icon off; the runner does not step.
        assert!(writes.recv_timeout(PATIENCE).unwrap().hidden);
        assert!(writes.recv_timeout(Duration::from_millis(150)).is_err());
        // Readings and notifications wake nothing while it is hidden.
        worker.reading("Argus\nCPU 7%", 7, 0, 30);
        worker.notify("update", "text");
        assert!(writes.recv_timeout(Duration::from_millis(120)).is_err());
        // Shown again: the latest reading, no notification from before.
        worker.style(true, TrayIcon::Number, false);
        let shown = writes.recv_timeout(PATIENCE).unwrap();
        assert!(!shown.hidden);
        assert_eq!(
            (shown.title.as_str(), shown.load),
            ("Argus\nCPU 7%", Some(7))
        );
        assert!(shown.notification.is_none());
        worker.shutdown(Duration::from_secs(1));
    }

    #[test]
    fn unchanged_background_readings_skip_shell_writes_unless_retrying_a_failure() {
        let (seen, writes) = mpsc::channel();
        // The shell refuses the first write and takes the later ones.
        let mut refused = false;
        let worker = Worker::spawn(
            Update {
                title: "Argus\nCPU 2% · Mem 45%".into(),
                look: TrayIcon::Logo,
                ..Update::default()
            },
            move |update| {
                if !update.closed {
                    let _ = seen.send(update.title.clone());
                }
                std::mem::replace(&mut refused, true)
            },
        )
        .unwrap();
        // The initial write fails, so an unchanged reading retries.
        assert_eq!(
            writes.recv_timeout(PATIENCE).unwrap(),
            "Argus\nCPU 2% · Mem 45%"
        );
        worker.reading("Argus\nCPU 2% · Mem 45%", 2, 0, 45);
        assert_eq!(
            writes.recv_timeout(PATIENCE).unwrap(),
            "Argus\nCPU 2% · Mem 45%"
        );
        // Once the worker has recorded that the shell took it, identical Logo
        // readings (even with varying CPU/memory) do not wake it.
        let deadline = Instant::now() + PATIENCE;
        while !worker.shared.0.lock().unwrap().synced {
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(1));
        }
        for (cpu, mem) in [(2, 45), (5, 46), (12, 47)] {
            worker.reading("Argus\nCPU 2% · Mem 45%", cpu, 0, mem);
        }
        worker.title("Argus\nCPU 2% · Mem 45%");
        assert!(writes.recv_timeout(Duration::from_millis(120)).is_err());
        // Changing the tooltip wakes it immediately.
        worker.reading("Argus\nCPU 3% · Mem 45%", 3, 0, 45);
        assert_eq!(
            writes.recv_timeout(PATIENCE).unwrap(),
            "Argus\nCPU 3% · Mem 45%"
        );
        worker.shutdown(Duration::from_secs(1));
    }
}
