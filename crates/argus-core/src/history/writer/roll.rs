//! Process summaries in `.roll`, written by the worker: one packet per quarter hour, and the
//! packets of a finished hour merged into one hour packet when that is smaller.
use super::*;

/// The day's `.roll` as the worker appends to it.
pub(super) struct RollFile {
    pub(super) file: Option<File>,
    /// Where the 15-minute packets of `hour` begin: the group an hour packet would replace.
    pub(super) hour_start: u64,
    pub(super) hour: Option<i64>,
    pub(super) hour_packets: u8,
    /// End of the file as last counted in the committed bytes.
    pub(super) reported_end: u64,
}

impl RollFile {
    /// A `.roll` holding only its header (or not created yet).
    pub(super) fn empty(file: Option<File>) -> Self {
        Self {
            file,
            hour_start: 5,
            hour: None,
            hour_packets: 0,
            reported_end: 5,
        }
    }

    /// The next packet starts a new hour group at the end of the file.
    fn start_hour(&mut self, hour: Option<i64>) -> io::Result<()> {
        let rf = self.file.as_mut().ok_or_else(invalid)?;
        rf.flush()?;
        self.hour_start = rf.stream_position()?;
        self.hour = hour;
        self.hour_packets = 0;
        Ok(())
    }
}

impl V5DayWorkerState {
    fn ensure_roll_open(&mut self) -> io::Result<&mut File> {
        if self.roll.file.is_none() {
            let mut rf = open_writable(&self.roll_path).inspect_err(|e| {
                self.shared.record_error(
                    "history process summary",
                    io_err_clone(e),
                    self.roll_path.clone(),
                )
            })?;
            if rf.metadata().map_or(0, |m| m.len()) < 5 {
                rf.set_len(0)?;
                rf.rewind()?;
                rf.write_all(v5::V5_ROLL_MAGIC)?;
                self.roll = RollFile::empty(None);
            } else {
                rf.seek(SeekFrom::End(0))?;
            }
            self.roll.file = Some(rf);
        }
        Ok(self.roll.file.as_mut().unwrap())
    }

    fn compact_hour_roll_if_beneficial(&mut self, max_ids: usize) -> io::Result<()> {
        worker_phase_set(WORKER_HOUR_COMPACTION);
        let res = self.compact_hour_roll(max_ids);
        worker_phase_set(WORKER_ROLL_FLUSH);
        if let Some(rf) = self.roll.file.as_mut() {
            let _ = rf.seek(SeekFrom::End(0));
        }
        res
    }

    /// Replaces the 15-minute packets of the current hour group with one hour packet when that
    /// is smaller. The group is left as it is when any packet in it cannot be read back, falls
    /// outside the hour, or when some packets recorded network rates and others did not.
    fn compact_hour_roll(&mut self, max_ids: usize) -> io::Result<()> {
        if self.roll.hour_packets < 2 {
            return Ok(());
        }
        let Some(target_hour) = self.roll.hour else {
            return Ok(());
        };
        let start_pos = self.roll.hour_start;
        let rf = self.ensure_roll_open()?;
        rf.flush()?;
        let cur_end = rf.stream_position()?;
        if cur_end <= start_pos || cur_end - start_pos > (MAX_FILE_BYTES as u64) {
            return Ok(());
        }
        let span_len = (cur_end - start_pos) as usize;
        let mut tail_bytes = vec![0u8; span_len];
        rf.seek(SeekFrom::Start(start_pos))?;
        rf.read_exact(&mut tail_bytes)?;
        rf.seek(SeekFrom::End(0))?;

        let mut merged = DenseRoll::default();
        let mut slice = tail_bytes.as_slice();
        let mut lz_buf = Vec::new();
        let mut pkts_seen = 0u8;
        let mut saw_net_finite = false;
        let mut saw_net_nan = false;
        let max_ids = max_ids.max(1);

        while !slice.is_empty() {
            let Some((tag, p, total)) = v5::next_v5_packet(slice) else {
                return Ok(());
            };
            if tag != 1 || p.len() < 24 {
                return Ok(());
            }
            let first = i64::from_le_bytes(p[0..8].try_into().unwrap());
            let end = i64::from_le_bytes(p[8..16].try_into().unwrap());
            let rec = i64::from_le_bytes(p[16..24].try_into().unwrap());
            if first.div_euclid(HOUR_ROLL_MS) != target_hour
                || (end - 1).div_euclid(HOUR_ROLL_MS) != target_hour
                || rec <= 0
            {
                return Ok(());
            }
            if pkts_seen == 0 {
                merged.first = first;
            }
            merged.end = merged.end.max(end);
            merged.recorded += rec;
            if v5::visit_v5_roll_rows_buf(
                first,
                end,
                rec,
                &p[24..],
                max_ids,
                &mut lz_buf,
                |id, t| {
                    if t.net.is_nan() {
                        saw_net_nan = true;
                    } else {
                        saw_net_finite = true;
                    }
                    merged.merge_obs(id, t);
                },
            )
            .is_none()
            {
                return Ok(());
            }
            pkts_seen += 1;
            slice = &slice[total..];
        }
        drop(tail_bytes);
        drop(lz_buf);
        if pkts_seen < 2 || (saw_net_finite && saw_net_nan) {
            return Ok(());
        }
        let rf = self.roll.file.as_mut().unwrap();
        rf.seek(SeekFrom::Start(start_pos))?;
        let mut new_buf = Vec::with_capacity(span_len);
        let new_len = merged.write_v5(2, &mut new_buf)?;
        if (new_len as usize) < span_len {
            rf.write_all(&new_buf)?;
            rf.flush()?;
            let new_end = start_pos + new_len;
            rf.set_len(new_end)?;
            rf.seek(SeekFrom::End(0))?;
            self.roll.hour_start = new_end;
            diag_add(Diag::HourCompactions, 1);
        } else {
            rf.seek(SeekFrom::End(0))?;
            self.roll.hour_start = cur_end;
        }
        self.roll.hour_packets = 0;
        self.roll.hour = None;
        Ok(())
    }

    /// Appends a quarter's process summary to `.roll`; `next_ts` (the frame after it, if
    /// known) tells whether its hour is complete and may be compacted now.
    pub(super) fn execute_flush_roll(
        &mut self,
        epoch: u64,
        roll: RawRoll,
        next_ts: Option<i64>,
        max_ids: usize,
    ) -> io::Result<u64> {
        if roll.is_empty() {
            return Ok(0);
        }
        let tr0 = DiagClock::start();
        worker_phase_set(WORKER_ROLL_FLUSH);
        let res = (|| -> io::Result<u64> {
            let _ = self.ensure_roll_open()?;
            let roll_hour = roll.first.div_euclid(HOUR_ROLL_MS);
            if self.roll.hour != Some(roll_hour) {
                if self.roll.hour.is_some() {
                    let _ = self.compact_hour_roll_if_beneficial(max_ids);
                }
                self.roll.start_hour(Some(roll_hour))?;
            }

            worker_phase_set(WORKER_ROLL_PACKET);
            let written = roll.write_v5(1, self.roll.file.as_mut().unwrap())?;
            worker_phase_set(WORKER_ROLL_DONE);
            if written == 0 {
                // Frames without a packet (a row a packet cannot store): the table reads them.
                // An hour packet merged across them would cover them without their totals, so
                // the packets before them are compacted now and the next one starts a group.
                let _ = self.compact_hour_roll_if_beneficial(max_ids);
                self.roll.hour = None;
                self.roll.hour_packets = 0;
            } else {
                diag_add(Diag::RollsWritten, 1);
                self.roll.hour_packets = self.roll.hour_packets.saturating_add(1);
                let next_crosses_hour =
                    next_ts.is_none_or(|ts| ts.div_euclid(HOUR_ROLL_MS) != roll_hour);
                if self.roll.hour_packets >= 4 || (next_crosses_hour && self.roll.hour_packets >= 2)
                {
                    let _ = self.compact_hour_roll_if_beneficial(max_ids);
                }
            }
            let rf = self.roll.file.as_mut().unwrap();
            rf.flush()?;
            let pos_now = rf.stream_position()?;
            let delta = pos_now.saturating_sub(self.roll.reported_end);
            self.roll.reported_end = pos_now;
            self.shared.add_committed(epoch, delta);
            Ok(delta)
        })();
        diag_add(Diag::RollCompactNs, tr0.ns());
        if let Err(e) = &res {
            self.shared.record_error(
                "history process summary",
                io_err_clone(e),
                self.roll_path.clone(),
            );
        }
        res
    }
}
