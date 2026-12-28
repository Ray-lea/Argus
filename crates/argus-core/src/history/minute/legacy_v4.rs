//! Writing v4 merged days as 0.8.0 did, for tests that check they still
//! read the same.
use super::*;
use miniz_oxide::deflate::compress_to_vec_zlib;

#[derive(Default)]
struct Aggregate {
    /// The program counts of the minute's last frame that had them.
    programs: Option<Vec<u8>>,
    ts: i64,
    coverage: Vec<(i64, i64)>,
    bands: Vec<Band>,
    present: Vec<u8>,
    rows: HashMap<usize, V6MinuteProcess>,
}

impl Aggregate {
    fn add(&mut self, id: usize, m: Metrics, ts: i64, span: i64) -> io::Result<()> {
        let p = self.rows.entry(id).or_default();
        if (p.totals.seen > 0 && p.totals.last >= ts) || !m.cpu.is_finite() || !m.gpu.is_finite() {
            return Err(invalid());
        }
        p.totals.merge(Totals::observation(m, ts, span));
        if m.disk_read.is_some() {
            p.read_ms += span;
        }
        if m.disk_write.is_some() {
            p.write_ms += span;
        }
        Ok(())
    }

    fn write(
        &mut self,
        out: &mut impl Write,
        ids: &[Identity],
        cap: u32,
        peak: Option<usize>,
        prev_mask: &mut Vec<u8>,
    ) -> io::Result<()> {
        if self.coverage.is_empty() {
            return Ok(());
        }
        let mut system = Vec::new();
        for (i, b) in self.bands.iter().enumerate() {
            let present = self.present[i / 8] & (1 << (i % 8)) != 0;
            let sum = if peak == Some(i) && b.n > 0 {
                b.high * f64::from(b.n)
            } else {
                b.sum
            };
            system.extend(b.n.to_le_bytes());
            system.extend(sum.to_le_bytes());
            system.extend((if present { b.low } else { f64::NEG_INFINITY }).to_le_bytes());
            system.extend(b.high.to_le_bytes());
        }
        let system = compress_to_vec_zlib(&system, 6);
        let mut data = self.ts.to_le_bytes().to_vec();
        data.extend((self.coverage.len() as u16).to_le_bytes());
        data.extend((system.len() as u32).to_le_bytes());
        for &(a, b) in &self.coverage {
            data.extend(((a - self.ts) as u16).to_le_bytes());
            data.extend(((b - self.ts) as u16).to_le_bytes());
        }
        data.extend(system);
        let recorded = self.coverage.iter().map(|(a, b)| b - a).sum::<i64>() as f64;
        let mut picked = select(
            self.rows.keys().copied().collect(),
            cap,
            |id, metric| {
                let acc = self.rows[&id];
                let p = acc.metrics();
                match metric {
                    0 => acc.totals.cpu / recorded,
                    1 => p.mem as f64,
                    2 => acc.totals.io / recorded,
                    3 => acc.totals.gpu / recorded,
                    4 => finite(acc.totals.net).unwrap_or_default() / recorded,
                    _ => p.disk_read.unwrap_or_default() + p.disk_write.unwrap_or_default(),
                }
            },
            |id| (ids[id].pid, ids[id].created),
        );
        picked.sort_unstable();
        let mut rows = Vec::new();
        for id in picked {
            let p = &self.rows[&id];
            let told = put_row_id(&mut rows, id, &p.totals);
            let mut totals = p.totals;
            totals.first -= self.ts;
            totals.last -= self.ts;
            totals.encode(&mut rows);
            var(&mut rows, p.read_ms as u64);
            var(&mut rows, p.write_ms as u64);
            var(&mut rows, p.totals.net_ms as u64);
            if told {
                p.totals.gpu_shares.encode_sums(&mut rows);
            }
        }
        data.extend(compress_to_vec_zlib(&rows, 6));
        if self.present != *prev_mask {
            packet(out, PRESENCE, &self.present)?;
            prev_mask.clone_from(&self.present);
        }
        packet(out, MINUTE, &data)?;
        if let Some(programs) = self.programs.take() {
            packet(out, PROGRAMS, &programs)?;
        }
        self.coverage.clear();
        self.rows.clear();
        self.bands.fill(Band::default());
        self.present.fill(0);
        Ok(())
    }
}

/// Merges the v3 raw day `day` into a v4 merged day.
pub(in crate::history) fn merge_legacy_v4(dir: &Path, day: i64, cap: u32) -> io::Result<()> {
    let path = day_path(dir, day);
    let tmp = path.with_extension("merge-tmp");
    let mut primary = fs::File::open(&path)?;
    let source_meta = primary.metadata()?;
    let len = usize::try_from(source_meta.len()).map_err(|_| invalid())?;
    if !(5..=MAX_FILE_BYTES).contains(&len) {
        return Err(invalid());
    }
    let mut magic = [0; 5];
    primary.read_exact(&mut magic)?;
    let mut idx = Index {
        day,
        version: magic[4],
        valid: 5,
        ..Default::default()
    };
    if &magic != V3_MAGIC {
        return Err(invalid());
    }
    let mut bytes = Vec::new();
    (&mut primary).take(len as u64).read_to_end(&mut bytes)?;
    idx.scan(
        &bytes,
        fs::metadata(path.with_extension("proc"))?.len(),
        None,
    );
    drop(primary);
    if idx.valid != len || idx.limited || idx.frames.is_empty() {
        return Err(invalid());
    }
    let idx = Arc::new(idx);
    let result = (|| {
        let mut out = BufWriter::new(fs::File::create_new(&tmp)?);
        out.write_all(V4_MAGIC)?;
        if idx.labels.is_empty() {
            for (i, c) in idx.catalog.rows.iter().enumerate() {
                packet(&mut out, CHANNEL, &serde_json::to_vec(&(i, c))?)?;
            }
        } else {
            for (ts, i, label) in &idx.labels {
                let mut c = idx.catalog.rows[*i].clone();
                c.first = align(*ts, 0, MINUTE_MS);
                c.label.clone_from(label);
                packet(&mut out, CHANNEL, &serde_json::to_vec(&(i, c))?)?;
            }
        }
        let ids = idx.ids.clone();
        for (i, id) in ids.iter().enumerate() {
            packet(&mut out, INSTANCE, &serde_json::to_vec(&(i, id))?)?;
        }
        for (i, name) in idx.programs.iter().enumerate() {
            packet(&mut out, PROGRAM, &serde_json::to_vec(&(i, name))?)?;
        }
        let mut agg = Aggregate {
            bands: vec![Band::default(); idx.catalog.rows.len()],
            present: vec![0; idx.catalog.rows.len().div_ceil(8)],
            ..Default::default()
        };
        let peak = idx.catalog.by_key.get("cpuPeak").copied();
        let mut mask = Vec::new();
        for start in (0..idx.frames.len()).step_by(128) {
            let d = DayRead::by_frames(
                &path,
                idx.clone(),
                start..(start + 128).min(idx.frames.len()),
                true,
            )
            .ok_or_else(invalid)?;
            for i in d.range.clone() {
                let row = d.row(i).ok_or_else(invalid)?;
                let ts = row.ts();
                let day_end = (day + 1) * DAY_MS;
                let next = idx
                    .frames
                    .get(i + 1)
                    .map_or(day_end, |f| day * DAY_MS + i64::from(f.0));
                if next < ts {
                    return Err(invalid());
                }
                let frame_end = (ts + row.span()).min(next);
                let Reading::New(f, _) = &row else {
                    return Err(invalid());
                };
                let rows = d.metrics(f).ok_or_else(invalid)?;
                // A sample without processes counted none: the minute keeps
                // the counts of a frame that had some.
                let programs = d
                    .programs_packet(i)
                    .filter(|p| p.get(..2) != Some(&[0, 0][..]))
                    .map(<[u8]>::to_vec);
                let mut ts = ts;
                while ts < frame_end {
                    let slot = align(ts, 0, MINUTE_MS);
                    let end = frame_end.min(slot + MINUTE_MS);
                    if slot != agg.ts {
                        agg.write(&mut out, &ids, cap, peak, &mut mask)?;
                        agg.ts = slot;
                        if out.stream_position()? > MAX_FILE_BYTES as u64 {
                            return Err(invalid());
                        }
                    }
                    if programs.is_some() {
                        agg.programs.clone_from(&programs);
                    }
                    if let Some(last) = agg.coverage.last_mut().filter(|v| v.1 == ts) {
                        last.1 = end;
                    } else {
                        agg.coverage.push((ts, end));
                    }
                    for (j, b) in agg.bands.iter_mut().enumerate() {
                        let v = row.get(j);
                        if v != f64::NEG_INFINITY {
                            agg.present[j / 8] |= 1 << (j % 8);
                        }
                        b.add(v);
                        if !b.sum.is_finite() {
                            return Err(invalid());
                        }
                    }
                    for &(id, metrics) in &rows {
                        agg.add(id, metrics, ts, end - ts)?;
                    }
                    ts = end;
                }
            }
        }
        agg.write(&mut out, &ids, cap, peak, &mut mask)?;
        for g in &idx.gaps {
            let mut data = g.from.to_le_bytes().to_vec();
            data.extend(g.to.to_le_bytes());
            data.push(match g.reason {
                "off" => 0,
                "shutdown" => 2,
                "sleep" => 3,
                "notRunning" => 4,
                _ => 1,
            });
            packet(&mut out, GAP, &data)?;
        }
        packet(
            &mut out,
            EDGES,
            &serde_json::to_vec(&[
                idx.first.ok_or_else(invalid)?,
                idx.last.ok_or_else(invalid)?,
            ])?,
        )?;
        packet(&mut out, SEALED, SEAL)?;
        out.flush()?;
        if out.get_ref().metadata()?.len() > MAX_FILE_BYTES as u64 {
            return Err(invalid());
        }
        out.get_ref().sync_all()?;
        drop(out);
        let _publish = publication::PUBLICATION
            .write()
            .unwrap_or_else(|e| e.into_inner());
        let current = fs::metadata(&path)?;
        if current.len() != source_meta.len()
            || current.modified()? != source_meta.modified()?
            || current.created()? != source_meta.created()?
        {
            return Err(invalid());
        }
        publication::rename_file(&tmp, &path, publication::RenameMode::Replace)?;
        forget(dir);
        publication::remove_sidecars(&path)
    })();
    if result.is_err() {
        let _ = publication::remove_if_exists(&tmp);
    }
    result
}
