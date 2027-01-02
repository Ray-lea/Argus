//! A day's index: where its frames are, its catalog, identities, summaries
//! and gaps. Indexes are read from `.hist` and the write-ahead tails
//! (`load`), kept between queries (`cache`), and keep the system values of
//! the chunks queries decoded (`decoded_sys`).
use super::*;

mod cache;
mod decoded_sys;
mod edge;
mod load;
mod scan_legacy;
mod scan_v5;
mod scan_v6;
mod tails;

#[cfg(test)]
pub(super) use cache::{INDEX_IDLE_TTL, record_dir_generation_in, sweep_index_cache_in_at};
pub(super) use cache::{
    INDEXES, evict_cached_day, forget, read_or_cached_hist_slice, try_load_warm_sealed_days,
};
pub use cache::{index_memory, release_indexes_before, sweep_index_cache};
#[cfg(test)]
pub(super) use decoded_sys::MAX_CACHED_SYS_COLUMNS;
pub(super) use decoded_sys::{
    CachedDecodedSys, SysRowScratch, V5DecodedSysChunk, V5SysChunkSlot, V6SysBlockSlot,
    cached_sys_chunk, cached_sys_columns,
};
pub(super) use edge::Edge;
pub(super) use load::{index, index_entry, indexes_in, load_day_entries};
#[cfg(test)]
pub(super) use {load::HIST_FULL_READS, tails::set_test_before_tail_read};

#[derive(Clone, Copy, Default, Serialize, serde::Deserialize)]
pub(super) struct Stamp {
    pub(super) ts: i64,
    pub(super) span: i64,
    pub(super) boot: i64,
    pub(super) awake: i64,
    pub(super) stop: u8,
}
impl Stamp {
    /// A rollover opens the day at the sample time, at or after its aligned
    /// frame start. Only an earlier marker distinguishes a new session.
    /// Keep that marker on the first edge alone, including after minute merge.
    pub(super) fn first_edge(mut self, opened_at: Option<i64>) -> Self {
        if opened_at.is_some_and(|ts| ts < self.ts) {
            self.stop = 1;
        }
        self
    }
}
#[derive(Debug, Clone, Copy, Serialize, PartialEq)]
pub struct Gap {
    pub from: i64,
    pub to: i64,
    pub reason: &'static str,
}
/// Every reason a gap is told with: the recorder's (`gap`, `minute`), a
/// range with recording switched off (`series`) and an observation's missing
/// samples (`watch::series`).
const GAP_REASONS: &[&str] = &[
    "off",
    "unknown",
    "shutdown",
    "sleep",
    "notRunning",
    "missing",
];
/// Read back as told: a reason no gap is told with is refused.
impl<'de> serde::Deserialize<'de> for Gap {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(serde::Deserialize)]
        struct Told {
            from: i64,
            to: i64,
            reason: String,
        }
        let told = Told::deserialize(deserializer)?;
        let reason = GAP_REASONS
            .iter()
            .copied()
            .find(|known| *known == told.reason)
            .ok_or_else(|| serde::de::Error::unknown_variant(&told.reason, GAP_REASONS))?;
        Ok(Self {
            from: told.from,
            to: told.to,
            reason,
        })
    }
}
/// The day containing the last sample owns the gap, including across midnight.
pub(super) fn gap((a, version): (Stamp, u8), b: Stamp) -> Option<Gap> {
    let from = a.ts.checked_add(a.span)?;
    if b.ts <= from {
        return None;
    }
    let reason = if a.stop == 2 {
        "off"
    } else if a.boot == 0 || b.boot == 0 {
        "unknown"
    } else if a.boot.abs_diff(b.boot) > 2000 {
        "shutdown"
    } else if a.awake >= 0
        && b.awake >= a.awake
        && i128::from(b.ts) - i128::from(a.ts) - i128::from(b.awake - a.awake) > 2000
    {
        "sleep"
    } else if a.stop == 3 {
        "notRunning"
    } else {
        // A frame never spans more than five seconds, even on a 10 s or
        // 30 s schedule. The recorder keeps the same boot stamp throughout
        // a run and starts subsequent frames on the slot grid. An explicit
        // stop, sleep or reboot always takes precedence over this inference.
        let elapsed = b.ts.saturating_sub(a.ts);
        let aligned = b.ts.rem_euclid(FRAME_MS) == 0;
        let continuous = a.boot == b.boot
            && a.awake >= 0
            && b.awake >= a.awake
            && (b.awake - a.awake).abs_diff(elapsed) <= 2_000;
        let sparse = [10_000_i64, 30_000]
            .iter()
            .any(|&period| elapsed.abs_diff(period) <= FRAME_MS as u64);
        if aligned && continuous && sparse {
            return None;
        }
        // On Modern Standby machines the display can stay off for minutes
        // while the recorder is alive and the awake clock keeps advancing.
        let paused =
            matches!(version, VERSION | MINUTE_VERSION) && a.stop == 0 && b.stop != 1 && continuous;
        if elapsed <= MAX_CADENCE_MS || paused {
            "unknown"
        } else {
            "notRunning"
        }
    };
    Some(Gap {
        from,
        to: b.ts,
        reason,
    })
}

/// The frames of a raw day's tails, re-encoded as `.hist` and `.proc`
/// records that continue the day's files at `hist_base` and `proc_base`.
#[derive(Clone, Default)]
pub(super) struct V5TailOverlay {
    pub(super) hist_base: usize,
    pub(super) proc_base: u64,
    pub(super) hist_bytes: Arc<Vec<u8>>,
    pub(super) hist_len: usize,
    pub(super) proc_bytes: Arc<Vec<u8>>,
    pub(super) proc_len: usize,
}

impl V5TailOverlay {
    #[inline]
    pub(super) fn hist_slice(&self) -> &[u8] {
        &self.hist_bytes[..self.hist_len.min(self.hist_bytes.len())]
    }

    #[inline]
    pub(super) fn proc_slice(&self) -> &[u8] {
        &self.proc_bytes[..self.proc_len.min(self.proc_bytes.len())]
    }

    #[inline]
    pub(super) fn heap_cost(&self) -> usize {
        self.hist_bytes.capacity() + self.proc_bytes.capacity()
    }
}

#[derive(Clone, Default)]
pub(super) struct Index {
    pub(super) day: i64,
    pub(super) version: u8,
    pub(super) valid: usize,
    pub(super) limited: bool,
    pub(super) disordered: bool,
    pub(super) catalog: Catalog,
    pub(super) ids: Vec<Identity>,
    /// Program names by id (`PROGRAM`).
    pub(super) programs: Vec<String>,
    /// The same names, shared by the identities that run them.
    pub(super) program_arcs: Vec<Arc<str>>,
    pub(super) frames: Vec<(u32, u32)>,
    pub(super) v5_chunks: Vec<v5::V5ChunkRef>,
    pub(super) v5_frame_count: u32,
    pub(super) v5_chunk_prev_ts: i64,
    pub(super) v5_chunk_prev_awake: i64,
    pub(super) v6_blocks: Vec<minute_v6::V6BlockRef>,
    pub(super) summaries: Vec<RollRef>,
    pub(super) masks: Vec<(usize, Vec<u8>)>,
    pub(super) labels: Vec<(i64, usize, String)>,
    pub(super) gaps: Vec<Gap>,
    pub(super) first: Option<Stamp>,
    pub(super) last: Option<Stamp>,
    /// The markers before the first frame and after the last one (v5).
    pub(super) head_marks: Vec<Stamp>,
    pub(super) tail_marks: Vec<Stamp>,
    pub(super) v5_start_marker: Option<i64>,
    pub(super) boot: i64,
    pub(super) proc_end: u64,
    pub(super) process_bytes: u64,
    pub(super) edges: Option<[Stamp; 2]>,
    pub(super) raw_hist: Option<Arc<[u8]>>,
    pub(super) tail_overlay: Option<V5TailOverlay>,
    pub(super) v5_sys_cache: Vec<V5SysChunkSlot>,
    pub(super) v6_sys_cache: Vec<V6SysBlockSlot>,
}
impl Index {
    #[inline]
    pub(super) fn is_sealed(&self) -> bool {
        matches!(self.version, MINUTE_VERSION | V4_VERSION)
    }

    #[inline]
    pub(super) fn is_raw(&self) -> bool {
        matches!(self.version, VERSION | V3_VERSION)
    }

    #[inline]
    pub(super) fn frame_len(&self) -> usize {
        if self.version == VERSION {
            self.v5_frame_count as usize
        } else {
            self.frames.len()
        }
    }

    /// Finds `(chunk_idx, local_frame_idx)` for monotonic frame `i` on a v5 day.
    pub(super) fn v5_chunk_of_frame(&self, i: usize) -> Option<(usize, usize)> {
        if i >= self.v5_frame_count as usize {
            return None;
        }
        let c_idx = self
            .v5_chunks
            .partition_point(|c| (c.first_frame as usize) + usize::from(c.count) <= i);
        let c = self.v5_chunks.get(c_idx)?;
        if c.count == 0 || i < c.first_frame as usize {
            return None;
        }
        let local = i - c.first_frame as usize;
        (local < usize::from(c.count)).then_some((c_idx, local))
    }

    /// The block and the minute within it of minute `i` on a v6 day.
    #[inline]
    pub(super) fn v6_minute(&self, i: usize) -> Option<(usize, usize)> {
        let &(_, packed) = self.frames.get(i)?;
        Some(((packed >> 6) as usize, (packed & 63) as usize))
    }

    pub(super) fn frame_day_ms(&self, i: usize) -> Option<u32> {
        if self.version == VERSION {
            let (c_idx, local) = self.v5_chunk_of_frame(i)?;
            Some(self.v5_chunks[c_idx].frame_ms(local))
        } else {
            self.frames.get(i).map(|&(ms, _)| ms)
        }
    }

    pub(super) fn count_frames_before_ms(&self, target_ms: u32) -> usize {
        if target_ms == 0 {
            return 0;
        }
        if self.version == VERSION {
            let c_idx = self.v5_chunks.partition_point(|c| c.last_ms() < target_ms);
            let Some(c) = self.v5_chunks.get(c_idx) else {
                return self.v5_frame_count as usize;
            };
            if target_ms <= c.first_ms {
                return c.first_frame as usize;
            }
            let local = match &c.custom_ms {
                Some(list) => list.partition_point(|&ms| ms < target_ms),
                None => ((target_ms - c.first_ms).div_ceil(FRAME_MS as u32) as usize)
                    .min(usize::from(c.count)),
            };
            c.first_frame as usize + local
        } else {
            self.frames.partition_point(|&(t, _)| t < target_ms)
        }
    }

    pub(super) fn contains_frame_ms(&self, ms: u32) -> bool {
        let pos = self.count_frames_before_ms(ms);
        self.frame_day_ms(pos) == Some(ms)
    }

    pub(super) fn contains_frame_ms_in(&self, range: std::ops::Range<usize>, ms: u32) -> bool {
        let pos = self.count_frames_before_ms(ms);
        range.contains(&pos) && self.frame_day_ms(pos) == Some(ms)
    }

    pub(super) fn gap_start(&self) -> Option<Stamp> {
        self.edges.map(|e| e[0]).or(self.first)
    }

    /// Takes `s` as the day's next frame, noting the gap before it.
    pub(super) fn push_stamp(&mut self, s: Stamp) {
        if let Some(last) = self.last {
            if self.tail_marks.is_empty() {
                self.gaps.extend(gap((last, self.version), s));
            } else {
                let edge = Edge {
                    last,
                    version: self.version,
                    marks: std::mem::take(&mut self.tail_marks),
                };
                self.gaps.extend(edge.gaps(Some(s)).0);
            }
        }
        self.first
            .get_or_insert_with(|| s.first_edge(self.v5_start_marker));
        self.last = Some(s);
    }

    /// Takes `s` as the day's next frame, recorded at `at` in `.hist` (v3).
    pub(super) fn stamp(&mut self, s: Stamp, at: usize) {
        self.push_stamp(s);
        self.frames
            .push((s.ts.rem_euclid(DAY_MS) as u32, at as u32));
    }

    pub(super) fn range(&self, day: i64, from: i64, to: i64) -> std::ops::Range<usize> {
        let start = day * DAY_MS;
        let len = self.frame_len();
        let lo = if from <= start {
            0
        } else if from >= start + DAY_MS {
            len
        } else {
            self.count_frames_before_ms((from - start) as u32)
        };
        let hi = if to < start {
            0
        } else if to >= start + DAY_MS - 1 {
            len
        } else {
            self.count_frames_before_ms((to - start + 1) as u32)
        };
        lo..hi.max(lo)
    }

    pub(super) fn shrink_buffers(&mut self) {
        self.frames.shrink_to_fit();
        for c in &mut self.v5_chunks {
            c.shrink();
        }
        self.v5_chunks.shrink_to_fit();
        self.v6_blocks.shrink_to_fit();
        self.summaries.shrink_to_fit();
        self.ids.shrink_to_fit();
        self.programs.shrink_to_fit();
        self.program_arcs.shrink_to_fit();
        self.masks.shrink_to_fit();
        self.labels.shrink_to_fit();
        self.gaps.shrink_to_fit();
        self.head_marks.shrink_to_fit();
        self.tail_marks.shrink_to_fit();
        self.catalog.rows.shrink_to_fit();
        self.catalog.offsets.shrink_to_fit();
        self.catalog.by_key.shrink_to_fit();
        self.fit_decoded_sys_slots();
    }

    pub(super) fn heap_cost(&self) -> usize {
        let shared_names = !self.program_arcs.is_empty();
        self.frames.capacity() * 8
            + self.v5_chunks.capacity() * std::mem::size_of::<v5::V5ChunkRef>()
            + self
                .v5_chunks
                .iter()
                .map(v5::V5ChunkRef::heap_cost)
                .sum::<usize>()
            + self.v6_blocks.capacity() * std::mem::size_of::<minute_v6::V6BlockRef>()
            + self
                .masks
                .iter()
                .map(|m| 32 + m.1.capacity())
                .sum::<usize>()
            + self.summaries.capacity() * std::mem::size_of::<RollRef>()
            + self
                .summaries
                .iter()
                .map(|r| r.bands.heap_cost())
                .sum::<usize>()
            + self.gaps.capacity() * std::mem::size_of::<Gap>()
            + (self.head_marks.capacity() + self.tail_marks.capacity())
                * std::mem::size_of::<Stamp>()
            + self
                .ids
                .iter()
                .map(|id| {
                    std::mem::size_of::<Identity>() + if shared_names { 0 } else { id.name.len() }
                })
                .sum::<usize>()
            + self
                .programs
                .iter()
                .map(|n| 48 + n.len() * 2)
                .sum::<usize>()
            + self
                .catalog
                .rows
                .iter()
                .map(|c| {
                    192 + c.key.len() * 2
                        + c.unit.len()
                        + c.label.len()
                        + c.group.len()
                        + c.device.as_ref().map_or(0, String::len)
                })
                .sum::<usize>()
            + self
                .labels
                .iter()
                .map(|(_, _, s)| 48 + s.len())
                .sum::<usize>()
            + self.raw_hist.as_ref().map_or(0, |b| b.len())
            + self
                .tail_overlay
                .as_ref()
                .map_or(0, V5TailOverlay::heap_cost)
            + self.v5_sys_cache.capacity() * std::mem::size_of::<V5SysChunkSlot>()
            + self.v6_sys_cache.capacity() * std::mem::size_of::<V6SysBlockSlot>()
    }
}
