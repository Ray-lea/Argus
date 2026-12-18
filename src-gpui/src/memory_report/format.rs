//! Only counters, byte sizes and closed sets of state labels reach the log.
use super::{Estimate, HostStats, MIB, UI, allocator, memory, memory_stats, native, state};
use std::fmt::{Display, Write};

#[derive(Default)]
pub(super) struct Totals {
    gpu: memory_stats::Stats,
    samples: u64,
}

pub(super) struct Record {
    process: Option<native::Process>,
    rust: Option<allocator::Live>,
    resources: native::Resources,
    heap: Option<(usize, usize)>,
    regions: native::Regions,
    video: native::Segments,
    state: state::State,
    displays: i32,
    taskbar: Option<u8>,
    sample: argus_app::sampler::Activity,
    pub totals: Totals,
    caches: String,
}

fn mib(bytes: usize) -> f64 {
    bytes as f64 / MIB as f64
}

fn value(n: Option<impl Display>) -> String {
    n.map_or_else(|| "n/a".into(), |v| v.to_string())
}

impl Display for state::State {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "page={} window={} locked={} session={} screen={} power={}",
            self.page, self.window, self.locked, self.session, self.screen, self.power
        )
    }
}

fn suppression(out: &mut String, suppressed: u64) {
    if suppressed != 0 {
        let _ = write!(out, " suppressed_events={suppressed}");
    }
}

pub(super) fn event(
    reason: &str,
    uptime: u64,
    suppressed: u64,
    process: Option<&native::Process>,
    rust: Option<&allocator::Live>,
    state: state::State,
    (draws, presents, occluded): (u64, u64, u64),
) -> String {
    let mut out = String::with_capacity(280);
    let _ = write!(out, "memory: event reason={reason} uptime_s={uptime}");
    if let Some(p) = process {
        let _ = write!(out, " commit={:.1}", mib(p.commit));
        if let Some(private) = p.private_ws {
            let _ = write!(out, " private_ws={:.1}", mib(private));
        }
    } else {
        out.push_str(" commit=n/a");
    }
    if let Some(live) = rust {
        let _ = write!(out, " rust={:.1}", mib(live.bytes));
        if let Some(p) = process {
            let _ = write!(out, " gap={:.1}", mib(p.commit) - mib(live.bytes));
        } else {
            out.push_str(" gap=n/a");
        }
    } else {
        out.push_str(" rust=unavailable gap=n/a");
    }
    let _ = write!(
        out,
        " handles={} {state} draws={draws} presents={presents} occluded={occluded}",
        value(native::handles())
    );
    suppression(&mut out, suppressed);
    out
}

fn size(out: &mut String, key: &str, estimate: Option<Estimate>) {
    if let Some(e) = estimate {
        let _ = write!(out, " {key}={}/{:.1}", e.count, mib(e.bytes));
    } else {
        let _ = write!(out, " {key}=n/a");
    }
}

pub(super) fn caches(host: HostStats) -> String {
    use argus_core::history;
    let mut out = String::with_capacity(640);
    for (key, gauge) in [
        ("etw_batch", &memory::ETW_BATCH),
        ("etw_totals", &memory::ETW_TOTALS),
        ("etw_ids", &memory::ETW_IDS),
        ("etw_rates", &memory::ETW_RATES),
        ("net_frame", &memory::NET_FRAME),
        ("net_ids", &memory::NET_IDS),
        ("net_rates", &memory::NET_RATES),
        ("net_old", &memory::NET_OLD),
        ("net_current", &memory::NET_CURRENT),
        ("instances", &memory::INSTANCES),
        ("query_handles", &memory::HANDLE_SLOTS),
        ("facts", &memory::FACTS),
        ("paths", &memory::CANDIDATES),
        ("last_rows", &memory::ROWS),
        ("gpu_counters", &memory::GPU_COUNTERS),
        ("leaks", &memory::LEAKS),
        ("history_window", &memory::HISTORY_WINDOW),
        ("history_queue", &memory::HISTORY_QUEUE),
        ("watch_instances", &memory::WATCH_INSTANCES),
    ] {
        size(&mut out, key, gauge.read());
    }
    let watch = argus_core::watch::memory();
    for (key, estimate) in [
        ("meta", host.metadata.map(|m| m[0])),
        ("png", host.metadata.map(|m| m[1])),
        ("services", host.services),
        ("recent", Some(history::recent_size())),
        ("watch", watch.map(|m| m[0])),
        ("watch_recent", watch.map(|m| m[1])),
        ("days", history::index_memory()),
    ] {
        size(&mut out, key, estimate);
    }
    let ui = UI.try_lock().ok().and_then(|guard| *guard);
    if let Some((when, values)) = ui {
        let _ = write!(out, " ui_age_s={}", when.elapsed().as_secs());
        for (key, estimate) in values {
            size(&mut out, key, estimate);
        }
    } else {
        out.push_str(" ui=n/a");
    }
    out
}

impl Record {
    pub fn collect(
        process: Option<native::Process>,
        rust: Option<allocator::Live>,
        mut state: state::State,
        video: &mut native::Video,
        host: HostStats,
    ) -> Self {
        use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CMONITORS};
        let gpu = memory_stats::snapshot();
        let sample = argus_app::sampler::activity();
        if state.locked == "n/a" || state.session == "n/a" {
            let (locked, session) = state::session_info();
            if state.locked == "n/a" {
                state.locked = locked;
            }
            if state.session == "n/a" {
                state.session = session;
            }
        }
        Self {
            process,
            rust,
            resources: native::resources(),
            heap: native::default_heap(),
            regions: native::regions(),
            video: video.query(gpu.adapter_luid),
            state,
            displays: unsafe { GetSystemMetrics(SM_CMONITORS) },
            taskbar: host.taskbar,
            sample,
            totals: Totals {
                gpu,
                samples: sample.samples,
            },
            caches: caches(host),
        }
    }

    fn process_line(&self, tag: &str) -> String {
        let mut out = format!("memory: process {tag} unit=MiB");
        if let Some(p) = &self.process {
            let _ = write!(
                out,
                " commit={:.1} ws={:.1} peak_ws={:.1} peak_commit={:.1}",
                mib(p.commit),
                mib(p.working),
                mib(p.peak_ws),
                mib(p.peak_commit)
            );
            if let Some(private) = p.private_ws {
                let _ = write!(out, " private_ws={:.1}", mib(private));
            }
        } else {
            out.push_str(" commit=n/a ws=n/a peak_ws=n/a peak_commit=n/a");
        }
        let r = &self.resources;
        let _ = write!(
            out,
            " handles={} threads={} gdi={} user={} heaps={}",
            value(r.handles),
            value(self.sample.threads),
            r.gdi,
            r.user,
            r.heaps
        );
        if let Some(live) = &self.rust {
            let _ = write!(
                out,
                " rust={:.1} blocks={} rust_peak={:.1}",
                mib(live.bytes),
                live.blocks,
                mib(live.peak)
            );
            if let Some(p) = &self.process {
                let _ = write!(out, " gap={:.1}", mib(p.commit) - mib(live.bytes));
            }
        } else {
            out.push_str(" rust=unavailable blocks=unavailable rust_peak=unavailable");
        }
        if let Some((committed, allocated)) = self.heap {
            let _ = write!(
                out,
                " heap_commit={:.1} heap_alloc={:.1}",
                mib(committed),
                mib(allocated)
            );
        } else {
            out.push_str(" heap_commit=n/a heap_alloc=n/a");
        }
        let v = &self.regions;
        let _ = write!(
            out,
            " private={:.1} mapped={:.1} image={:.1} regions={} largest={:.1}",
            mib(v.private),
            mib(v.mapped),
            mib(v.image),
            v.count,
            mib(v.largest)
        );
        for (key, segment) in ["local", "nonlocal"].into_iter().zip(self.video) {
            if let Some((used, budget)) = segment {
                let _ = write!(
                    out,
                    " {key}={:.1}/{:.1}",
                    used as f64 / MIB as f64,
                    budget as f64 / MIB as f64
                );
            }
        }
        out
    }

    fn activity(&self, tag: &str, previous: &Totals) -> String {
        let s = &self.state;
        let g = &self.totals.gpu;
        let old = &previous.gpu;
        let main = u64::from(s.window != "n/a" && g.windows > 0);
        let popup = g.windows.saturating_sub(main + u64::from(s.desk_windows));
        use argus_app::sampler::WindowState;
        let pace = match self.sample.state {
            Some(WindowState::Shown) => "foreground",
            Some(WindowState::Minimized) => "minimized",
            Some(WindowState::Hidden) => "tray",
            None => "n/a",
        };
        let mut out = format!(
            "memory: activity {tag} {s} displays={} desktop={} taskbar={} main={} popup={} desk_windows={} taskbar_windows={} pace={pace} paused={} sample_age_s={} interval_ms={} samples={} draws={} presents={} non_ok={} occluded={} losses={} layers={}",
            self.displays,
            s.desktop,
            s.taskbar,
            main,
            popup,
            s.desk_windows,
            value(self.taskbar),
            value(self.sample.state.map(|_| self.sample.paused as u8)),
            value(self.sample.at.map(|at| at.elapsed().as_secs())),
            value(self.sample.state.map(|_| self.sample.interval_ms)),
            self.totals.samples.saturating_sub(previous.samples),
            g.draws.saturating_sub(old.draws),
            g.presents.saturating_sub(old.presents),
            g.non_ok.saturating_sub(old.non_ok),
            g.occluded.saturating_sub(old.occluded),
            g.losses.saturating_sub(old.losses),
            g.layers,
        );
        for (key, (count, bytes)) in ["mono", "color", "subpixel", "spares"]
            .into_iter()
            .zip(g.pages)
        {
            let _ = write!(out, " {key}={count}/{:.1}", bytes as f64 / MIB as f64);
        }
        out
    }

    pub fn lines(
        &self,
        reason: &str,
        uptime: u64,
        previous: &Totals,
        suppressed: u64,
    ) -> [String; 3] {
        let tag = format!("reason={reason} uptime_s={uptime}");
        let mut process = self.process_line(&tag);
        suppression(&mut process, suppressed);
        [
            process,
            self.activity(&tag, previous),
            format!("memory: app {tag}{}", self.caches),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Estimate, HostStats, MIB, Record, Totals, allocator, memory_stats, native, size, state,
    };

    #[test]
    fn format_sizes_deltas_and_optional_counters() {
        let mut caches = String::new();
        size(&mut caches, "icons", Some(Estimate::new(3, MIB + MIB / 2)));
        size(&mut caches, "cells", None);
        let mut r = Record {
            process: Some(native::Process {
                commit: 512 * MIB,
                working: 420 * MIB,
                private_ws: None,
                peak_ws: 455 * MIB,
                peak_commit: 530 * MIB,
            }),
            rust: None,
            resources: native::Resources {
                handles: Some(750),
                user: 42,
                gdi: 55,
                heaps: 18,
            },
            heap: Some((200 * MIB, 180 * MIB)),
            regions: native::Regions {
                private: 495 * MIB,
                mapped: 90 * MIB,
                image: 140 * MIB,
                count: 3120,
                largest: 32 * MIB,
            },
            video: [None; 2],
            state: state::State {
                page: "processes",
                window: "shown",
                locked: "1",
                session: "console",
                screen: "off",
                power: "awake",
                desktop: 0,
                desk_windows: 0,
                taskbar: 1,
            },
            displays: 2,
            taskbar: Some(1),
            sample: argus_app::sampler::Activity {
                threads: Some(40),
                interval_ms: 1000,
                samples: 3610,
                state: Some(argus_app::sampler::WindowState::Shown),
                at: Some(std::time::Instant::now()),
                paused: false,
            },
            totals: Totals {
                samples: 3610,
                gpu: memory_stats::Stats {
                    windows: 2,
                    draws: 250,
                    presents: 181,
                    non_ok: 11,
                    occluded: 9,
                    layers: 2,
                    pages: [(2, 2 << 20), (1, 4 << 20), (1, 4 << 20), (0, 0)],
                    ..Default::default()
                },
            },
            caches,
        };
        let prev = Totals {
            samples: 10,
            gpu: memory_stats::Stats {
                draws: 20,
                presents: 10,
                ..Default::default()
            },
        };
        let [process, activity, app] = r.lines("hourly", 3660, &prev, 3);
        assert!(process.contains("suppressed_events=3"));
        assert!(activity.contains("session=console"));
        assert!(
            process.contains("rust=unavailable")
                && !process.contains("private_ws=")
                && !process.contains("local=")
        );
        assert!(activity.contains("draws=230 presents=171"));
        assert!(app.contains("icons=3/1.5 cells=n/a"));
        r.rust = Some(allocator::Live {
            bytes: 160 * MIB,
            blocks: 90000,
            peak: 170 * MIB,
        });
        r.process.as_mut().unwrap().private_ws = Some(380 * MIB);
        r.video = [Some((96 << 20, 4096 << 20)), Some((0, 0))];
        r.caches = super::caches(HostStats::default());
        let g = &r.totals.gpu;
        let short = super::event(
            "lock+screen_off",
            3600,
            2,
            r.process.as_ref(),
            r.rust.as_ref(),
            r.state,
            (g.draws, g.presents, g.occluded),
        );
        assert!(short.starts_with("memory: event reason=lock+screen_off uptime_s=3600 "));
        assert!(short.contains("commit=512.0 private_ws=380.0 rust=160.0 gap=352.0"));
        assert!(short.contains("draws=250 presents=181 occluded=9 suppressed_events=2"));
        assert!(!short.contains(['\r', '\n']) && short.len() < 300);
        println!("{short}");
        let lines = r.lines("hourly", 3660, &prev, 0);
        assert!(lines.iter().all(|line| !line.contains("suppressed_events")));
        assert!(lines[0].contains("gap=352.0") && lines[0].contains("private_ws=380.0"));
        assert!(lines.iter().all(
            |line| line.contains("reason=hourly uptime_s=3660") && !line.contains(['\r', '\n'])
        ));
        assert!(lines.iter().map(String::len).sum::<usize>() < 1800);
        for line in lines {
            println!("{line}");
        }
    }
}
