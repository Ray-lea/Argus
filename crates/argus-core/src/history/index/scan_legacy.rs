//! Indexing the days 0.8.0 wrote: raw v3 (`ARGH\x03`) and sealed v4
//! (`ARGH\x04`) files.
use super::*;

impl Index {
    /// Scans v3 or v4 packets. In a checkpoint, runs of frame addresses
    /// expand back to main-file byte positions; every address and the block
    /// end must agree with the catalog's frame width.
    pub(in crate::history) fn scan(
        &mut self,
        bytes: &[u8],
        proc_limit: u64,
        checkpoint_end: Option<usize>,
    ) -> usize {
        packets(bytes, 0, |_, tag, p| {
            let at = self.valid;
            let Some(end) = at.checked_add(5 + p.len()) else {
                return false;
            };
            let limit = checkpoint_end.unwrap_or(MAX_FILE_BYTES);
            if tag == FRAME_RUN || tag == FRAME_RUN_COUNTED {
                return checkpoint_end.is_some()
                    && self.address_run(p, limit, tag == FRAME_RUN_COUNTED);
            }
            if end > limit
                || self
                    .record(at, tag, p, proc_limit, checkpoint_end.is_some())
                    .is_none()
            {
                return false;
            }
            self.valid = end;
            true
        })
    }

    fn record(
        &mut self,
        at: usize,
        tag: u8,
        p: &[u8],
        proc_limit: u64,
        checkpoint: bool,
    ) -> Option<()> {
        let capped = match tag {
            CHANNEL => p.len() > MAX_METADATA_BYTES || self.labels.len() >= MAX_FRAMES,
            INSTANCE => p.len() > MAX_METADATA_BYTES || self.ids.len() >= MAX_INSTANCES,
            PROGRAM => p.len() > MAX_METADATA_BYTES || self.programs.len() >= MAX_INSTANCES,
            minute::MINUTE if self.version == V4_VERSION => self.frames.len() >= 1440,
            minute::GAP if self.version == V4_VERSION => self.gaps.len() >= MAX_FRAMES,
            FRAME => self.frames.len() >= MAX_FRAMES,
            PRESENCE => self.masks.len() >= MAX_FRAMES,
            _ => false,
        };
        if capped {
            self.limited = true;
            return None;
        }
        match tag {
            CHANNEL => {
                let (i, c) = serde_json::from_slice::<(usize, HistoryChannel)>(p).ok()?;
                self.register_channel(i, c)?;
            }
            INSTANCE => {
                let (i, id) = serde_json::from_slice::<(usize, Identity)>(p).ok()?;
                if i != self.ids.len() {
                    return None;
                }
                self.ids.push(id);
                self.process_bytes += (5 + p.len()) as u64;
            }
            PROGRAM => {
                let (i, name) = serde_json::from_slice::<(usize, String)>(p).ok()?;
                if i != self.programs.len() {
                    return None;
                }
                self.program_arcs.push(Arc::from(name.as_str()));
                self.programs.push(name);
                self.process_bytes += (5 + p.len()) as u64;
            }
            // Read with the frame before it.
            PROGRAMS if p.len() == PROGRAMS_LEN => self.process_bytes += (5 + p.len()) as u64,
            MARKER if p.len() == 25 => match p[0] {
                1 => self.boot = i64::from_le_bytes(field(p, 9)?),
                2 | 3 => {
                    if let Some(s) = &mut self.last {
                        s.stop = p[0];
                    }
                }
                _ => return None,
            },
            PRESENCE if p.len() == self.catalog.rows.len().div_ceil(8) => {
                self.masks.push((self.frames.len(), p.to_vec()));
            }
            SYSTEM_ROLL => {
                if !self.disordered
                    && let Some(r) = RollRef::parse(p, self)
                {
                    self.summaries.push(r);
                }
            }
            minute::MINUTE if self.version == V4_VERSION => {
                let minute = Minute::parse(p, self.day)?;
                if self.last.is_some_and(|s| s.ts >= minute.ts) {
                    return None;
                }
                let stamp = Stamp {
                    ts: minute.ts,
                    span: MINUTE_MS,
                    ..Default::default()
                };
                self.first.get_or_insert(stamp);
                self.last = Some(stamp);
                self.frames
                    .push((stamp.ts.rem_euclid(DAY_MS) as u32, at as u32));
                self.process_bytes += minute.process_bytes();
            }
            minute::EDGES if self.version == V4_VERSION && p.len() <= 512 => {
                let edges: [Stamp; 2] = serde_json::from_slice(p).ok()?;
                if edges[1].ts < edges[0].ts
                    || edges.iter().any(|s| {
                        s.ts.div_euclid(DAY_MS) != self.day
                            || !(1..=FRAME_MS).contains(&s.span)
                            || s.stop > 3
                    })
                {
                    return None;
                }
                self.edges = Some(edges);
            }
            minute::SEALED if self.version == V4_VERSION && p == minute::SEAL => (),
            minute::GAP if self.version == V4_VERSION => {
                let g = minute::parse_gap(p, self.day)?;
                if self.gaps.last().is_some_and(|prev| prev.to > g.from) {
                    return None;
                }
                self.gaps.push(g);
            }
            FRAME if self.version == V3_VERSION && !checkpoint => {
                let f = Stored::parse(p)?;
                let end = f.offset.checked_add(f.len as u64)?;
                if f.offset != self.proc_end
                    || end > proc_limit
                    || f.values.len() != self.catalog.bytes
                    || f.ts.div_euclid(DAY_MS) != self.day
                {
                    return None;
                }
                self.proc_end = end;
                // Keep physical offsets for the following records, but expose
                // the first pass through a repeated wall-clock interval.
                if self.last.is_some_and(|s| f.ts <= s.ts) {
                    self.disordered = true;
                    self.summaries.clear();
                    return Some(());
                }
                self.stamp(
                    Stamp {
                        ts: f.ts,
                        span: f.span,
                        boot: self.boot,
                        awake: f.awake,
                        stop: 0,
                    },
                    at,
                );
            }
            _ => return None,
        }
        Some(())
    }
}
