//! A day begun in the 0.8.0 format (`ARGH\x03`) is continued in it until midnight. Its frames
//! are written directly, each with its process rows and summaries.
use super::*;
use std::collections::hash_map::Entry;

pub(in crate::history) struct V3DayWriter {
    pub(super) out: BufWriter<File>,
    pub(super) checkpoints: Option<Checkpoints>,
    pub(super) presence: Vec<u8>,
    pub(super) system: SystemRoll,
    pub(super) roll: Roll,
    pub(super) roll_network: bool,
    pub(super) roll_file: BufWriter<File>,
    pub(super) proc: BufWriter<File>,
    pub(super) hist_path: PathBuf,
    pub(super) proc_path: PathBuf,
    pub(super) roll_path: PathBuf,
    pub(super) last_err_path: Option<PathBuf>,
    pub(super) pos: u64,
    pub(super) catalog: Catalog,
    pub(super) ids: HashMap<Identity, u32>,
    pub(super) next_id: u32,
    /// Program ids by lower-case name (`PROGRAM`).
    pub(super) program_ids: HashMap<String, u32>,
}

impl V3DayWriter {
    pub(super) fn frame(
        &mut self,
        catalog: &Catalog,
        w: &Window,
        picked: &[&ProcAcc],
        groups: RecordGroups,
    ) -> io::Result<u64> {
        self.last_err_path = None;
        let mut metadata = Vec::new();
        let mut summary_bytes = 0;
        let index_before = self.checkpoints.as_ref().map_or(0, |c| c.written);
        if self.system.count > 0
            && self.system.start.div_euclid(ROLL_MS) != w.start.div_euclid(ROLL_MS)
        {
            self.system.finish(&mut metadata)?;
        }
        let mut values = vec![f64::NEG_INFINITY; self.catalog.rows.len()];
        // The file's channel numbers for the recorder's, for the GPU shares.
        let mut in_file: Vec<Option<u16>> = vec![None; catalog.rows.len()];
        for (i, c) in catalog
            .rows
            .iter()
            .enumerate()
            .filter(|(i, _)| w.present.get(*i) == Some(&true))
        {
            let known = self.catalog.by_key.get(&c.key).copied();
            let changed = known.is_none_or(|j| self.catalog.rows[j].label != c.label);
            let Some(j) = self.catalog.register(
                &c.key,
                &c.unit,
                &c.group,
                &c.label,
                c.device.as_deref(),
                w.start,
            ) else {
                continue;
            };
            in_file[i] = u16::try_from(j).ok();
            if changed {
                let mut row = self.catalog.rows[j].clone();
                row.first = w.start;
                row.last = w.start;
                packet(&mut metadata, CHANNEL, &serde_json::to_vec(&(j, row))?)?;
            }
            values.resize(self.catalog.rows.len(), f64::NEG_INFINITY);
            values[j] = if c.key == "cpuPeak" {
                w.cpu_peak as f64
            } else {
                w.values[i].get().unwrap_or(f64::NAN)
            };
        }
        if self.roll.recorded > 0
            && (self.roll_network != groups.process_network
                || self.roll.first.div_euclid(PROCESS_ROLL_MS)
                    != w.start.div_euclid(PROCESS_ROLL_MS))
        {
            summary_bytes = self
                .roll
                .write(&mut self.roll_file)
                .inspect_err(|_| self.last_err_path = Some(self.roll_path.clone()))?;
        }
        if self.roll.recorded == 0 {
            self.roll.first = w.start;
            self.roll_network = groups.process_network;
        }
        let mut rows = Vec::new();
        for p in picked {
            let ident = Identity {
                name: p.name.clone(),
                pid: p.pid,
                created: p.create_time.raw(),
            };
            let next = self.next_id;
            let id = match self.ids.entry(ident) {
                Entry::Occupied(e) => *e.get(),
                Entry::Vacant(_) if next as usize >= MAX_INSTANCES => continue,
                Entry::Vacant(e) => {
                    packet(
                        &mut metadata,
                        INSTANCE,
                        &serde_json::to_vec(&(next, e.key()))?,
                    )?;
                    self.next_id += 1;
                    *e.insert(next)
                }
            };
            encode_v3_row(&mut rows, id, p, w, groups, &in_file);
        }
        let mut counted = Vec::new();
        for (name, count) in &w.programs {
            let key = name.to_lowercase();
            let id = match self.program_ids.get(&key) {
                Some(&id) => id,
                None if self.program_ids.len() >= usize::from(u16::MAX) => continue,
                None => {
                    let id = self.program_ids.len() as u32;
                    packet(&mut metadata, PROGRAM, &serde_json::to_vec(&(id, &**name))?)?;
                    self.program_ids.insert(key, id);
                    id
                }
            };
            counted.push((id, *count));
        }
        let mut frame = Vec::with_capacity(FRAME_PREFIX + values.len() * 4);
        frame.extend(w.start.to_le_bytes());
        frame.extend(w.awake.to_le_bytes());
        frame.extend((w.span() as u32).to_le_bytes());
        frame.extend(self.pos.to_le_bytes());
        frame.extend((rows.len() as u32).to_le_bytes());
        for (v, c) in values.iter_mut().zip(&self.catalog.rows) {
            if c.unit != "bytes" {
                *v = (*v as f32) as f64;
            }
        }
        let mut presence = vec![0; values.len().div_ceil(8)];
        for (i, &v) in values.iter().enumerate() {
            if v != f64::NEG_INFINITY {
                presence[i / 8] |= 1 << (i % 8);
            }
        }
        if presence != self.presence {
            packet(&mut metadata, PRESENCE, &presence)?;
            self.presence = presence;
        }
        self.system.add(w.start, &values, w.cpu_peak);
        for (v, c) in values.into_iter().zip(&self.catalog.rows) {
            if c.unit == "bytes" {
                frame.extend(v.to_le_bytes());
            } else {
                frame.extend((v as f32).to_le_bytes());
            }
        }
        packet(&mut metadata, FRAME, &frame)?;
        let mut programs = [0u8; PROGRAMS_LEN];
        let small = |v: u32| u16::try_from(v).unwrap_or(u16::MAX).to_le_bytes();
        programs[..2].copy_from_slice(&small(w.program_count));
        for (slot, (id, count)) in counted.into_iter().enumerate() {
            programs[2 + slot * 4..4 + slot * 4].copy_from_slice(&small(id));
            programs[4 + slot * 4..6 + slot * 4].copy_from_slice(&small(count));
        }
        packet(&mut metadata, PROGRAMS, &programs)?;
        if (w.start + w.span()).rem_euclid(ROLL_MS) == 0 {
            self.system.finish(&mut metadata)?;
        }
        self.proc
            .write_all(&rows)
            .and_then(|()| self.proc.flush())
            .inspect_err(|_| self.last_err_path = Some(self.proc_path.clone()))?;
        self.write_hist(&metadata)?;
        self.pos += rows.len() as u64;
        self.roll.recorded += w.span();
        self.roll.end = w.start + w.span();
        decode_rows(&rows, |id, m| {
            self.roll
                .rows
                .entry(id)
                .or_default()
                .merge(Totals::observation(m, w.start, w.span()))
        });
        let index_bytes = self
            .checkpoints
            .as_ref()
            .map_or(0, |c| c.written.saturating_sub(index_before));
        Ok((metadata.len() + rows.len()) as u64 + index_bytes + summary_bytes)
    }

    pub(super) fn marker(&mut self, kind: u8, ts: i64, boot: i64, awake: i64) -> io::Result<u64> {
        let mut bytes = Vec::with_capacity(36);
        write_marker(&mut bytes, kind, ts, boot, awake)?;
        self.write_hist(&bytes)?;
        Ok(bytes.len() as u64)
    }

    /// Appends records to `.hist` and indexes them.
    fn write_hist(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.out
            .write_all(bytes)
            .and_then(|()| self.out.flush())
            .inspect_err(|_| self.last_err_path = Some(self.hist_path.clone()))?;
        if let Some(cp) = &mut self.checkpoints
            && let Err(e) = cp.capture(bytes)
        {
            crate::diagnostics::file_failure("history index append", &cp.path, &e);
            self.checkpoints = None;
        }
        Ok(())
    }
}

/// Appends the `.proc` row of process `p` (day id `id`).
fn encode_v3_row(
    rows: &mut Vec<u8>,
    id: u32,
    p: &ProcAcc,
    w: &Window,
    groups: RecordGroups,
    in_file: &[Option<u16>],
) {
    let n = p.divisor(w.samples);
    let vals = [(p.cpu / n) as f32, (p.gpu / n) as f32];
    // The same slots hold NPU readings, including a measured zero. A process
    // can use the NPU while the GPU is idle.
    let shares = if p.total_gpu_untold() == 0. {
        let mut means = GpuShares::default();
        p.gpu_adapter_iter()
            .try_for_each(|(channel, sum)| {
                let channel = in_file.get(usize::from(channel)).copied().flatten()?;
                means.add(channel, f64::from((sum / n) as f32));
                Some(())
            })
            .and_then(|()| means.told(f64::from(vals[1])).then_some(means))
    } else {
        None
    };
    let encoded_id = id as u64
        + MAX_INSTANCES as u64
            * (u64::from(!groups.process_network)
                | (u64::from(!groups.process_gpu) << 1)
                | if shares.is_some() {
                    SHARES_FLAG as u64
                } else {
                    0
                });
    var(rows, encoded_id);
    let mut rates = [
        (p.io, n),
        (p.net, n),
        (p.disk_read.sum, f64::from(p.disk_read.n)),
        (p.disk_write.sum, f64::from(p.disk_write.n)),
    ];
    let mut fractions = 0u8;
    for (i, (rate, count)) in rates.iter_mut().enumerate() {
        if *count > 0.0 {
            if *rate % *count == 0. {
                *rate /= *count;
            } else {
                fractions |= 1 << i;
            }
        }
    }
    let flags = u8::from(vals[0] != 0.)
        | u8::from(vals[1] != 0.) << 1
        | u8::from(p.disk_read.n > 0) << 2
        | u8::from(p.disk_write.n > 0) << 3
        | u8::from(p.gpu_mem.is_some()) << 4
        | u8::from(p.power.n > 0) << 5
        | u8::from(p.power.get().is_some_and(|v| v != 0.)) << 6
        | u8::from(fractions != 0) << 7;
    rows.push(flags);
    for v in vals {
        if v != 0. {
            rows.extend(v.to_le_bytes());
        }
    }
    put_memory(rows, p.mem);
    var(rows, rates[0].0 as u64);
    if groups.process_network {
        var(rows, rates[1].0 as u64);
    }
    if groups.process_gpu {
        var(rows, u64::from(p.threads));
        var(rows, u64::from(p.handles));
    }
    for &(value, count) in &rates[2..] {
        if count > 0. {
            var(rows, value as u64);
        }
    }
    if let Some(v) = p.gpu_mem {
        put_memory(rows, v);
    }
    if let Some(v) = p.power.get().filter(|&v| v != 0.) {
        rows.extend((v as f32).to_le_bytes());
    }
    if fractions != 0 {
        rows.push(fractions);
        for (i, (_, count)) in rates.iter().enumerate() {
            if fractions & (1 << i) != 0 {
                var(rows, *count as u64);
            }
        }
    }
    if let Some(shares) = &shares {
        shares.encode_row(vals[1], rows);
    }
}

impl Drop for V3DayWriter {
    fn drop(&mut self) {
        let _ = self.out.flush();
        if let Some(cp) = &mut self.checkpoints
            && let Err(e) = cp.commit()
        {
            crate::diagnostics::file_failure("history index close", &cp.path, &e);
        }
        if let Err(e) = self.roll.write(&mut self.roll_file) {
            crate::diagnostics::warn(
                "history process summary",
                format!("win32={:?}", e.raw_os_error()),
            );
        }
    }
}
