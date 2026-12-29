//! Folding a raw day's frames into minutes while merging.
use super::canonical::{
    canonicalize_v6_sys_band, round_byte_rate, round_net_rate, round_pct, round_power,
    safe_band_mean,
};
use super::*;

/// A finished minute waiting to be written in its block.
#[derive(Default)]
pub(super) struct PendingMinute {
    pub(super) ts: i64,
    pub(super) coverage: Vec<(i64, i64)>,
    pub(super) bands: Vec<Band>,
    /// Band sums before `canonicalize_v6_sys_band` (sums of the raw frame
    /// values) for the quarter roll's mean; `NaN` where the roll keeps the
    /// stored sum (peak channel, unquantized units).
    pub(super) mean_sums: Vec<f64>,
    pub(super) present: Vec<u8>,
    pub(super) programs: Option<(u32, Vec<(u16, u16)>)>,
    pub(super) rows: Vec<(usize, V6MinuteProcess)>,
}

/// The minute being folded, with a slot per instance so that adding a
/// process's frame is one lookup.
pub(super) struct FastMinuteAgg {
    pub(super) ts: i64,
    pub(super) coverage: Vec<(i64, i64)>,
    pub(super) bands: Vec<Band>,
    pub(super) present: Vec<u8>,
    pub(super) programs: Option<(u32, Vec<(u16, u16)>)>,
    slot_of_id: Vec<u32>,
    npu_ch: Option<u16>,
    active: Vec<(usize, V6MinuteProcess)>,
}

impl FastMinuteAgg {
    pub(super) fn new(catalog: &Catalog, n_ids: usize) -> Self {
        let n_ch = catalog.rows.len();
        Self {
            ts: 0,
            coverage: Vec::with_capacity(2),
            bands: vec![Band::default(); n_ch],
            present: vec![0; n_ch.div_ceil(8)],
            programs: None,
            slot_of_id: vec![u32::MAX; n_ids],
            npu_ch: catalog
                .by_key
                .get("npu")
                .and_then(|&c| u16::try_from(c).ok()),
            active: Vec::with_capacity(n_ids.min(512)),
        }
    }

    #[inline]
    pub(super) fn add_proc(&mut self, id: usize, m: Metrics, ts: i64, span: i64) -> io::Result<()> {
        if !m.cpu.is_finite() || !m.gpu.is_finite() {
            return Err(invalid());
        }
        let slot = match self.slot_of_id[id] {
            u32::MAX => {
                let slot = self.active.len();
                self.slot_of_id[id] = slot as u32;
                self.active.push((
                    id,
                    V6MinuteProcess {
                        totals: Totals::observation(m, ts, span),
                        read_ms: 0,
                        write_ms: 0,
                    },
                ));
                slot
            }
            slot => {
                let mp = &mut self.active[slot as usize].1;
                if mp.totals.seen > 0 && mp.totals.last >= ts {
                    return Err(invalid());
                }
                // A later frame can be the first to carry NPU use. Reserve
                // its channel before merging GPU adapters, even if the earlier
                // frames already filled the minute's slots.
                let shares = &mut mp.totals.gpu_shares;
                if let Some(npu) = self.npu_ch
                    && m.gpu_shares.value(Some(npu)).is_some()
                    && shares.value(Some(npu)).is_none()
                {
                    if shares.iter().count() == SHARE_ADAPTERS {
                        *shares = GpuShares::untold(mp.totals.gpu);
                    }
                    shares.add(npu, 0.);
                }
                mp.totals.merge(Totals::observation(m, ts, span));
                slot as usize
            }
        };
        let mp = &mut self.active[slot].1;
        if m.disk_read.is_some() {
            mp.read_ms += span;
        }
        if m.disk_write.is_some() {
            mp.write_ms += span;
        }
        Ok(())
    }

    /// The minute folded so far, its processes cut to the `cap` that rank
    /// highest (0: all), and the aggregator emptied for the next.
    pub(super) fn take_minute(
        &mut self,
        ids: &[Identity],
        cap: u32,
        catalog: &Catalog,
        peak_ch: Option<usize>,
    ) -> Option<PendingMinute> {
        if self.coverage.is_empty() {
            return None;
        }
        let recorded = self.coverage.iter().map(|(a, b)| b - a).sum::<i64>() as f64;
        let mut rows: Vec<(usize, V6MinuteProcess)> =
            if cap == 0 || self.active.len() <= cap as usize {
                self.active.clone()
            } else {
                // Each process's six ranking scores, computed once for the
                // partitions of `select`.
                let scores: Vec<[f64; 6]> =
                    self.active
                        .iter()
                        .map(|&(_, acc)| {
                            let dr = acc.totals.read.map_or(0.0, |v| v / acc.read_ms as f64);
                            let dw = acc.totals.write.map_or(0.0, |v| v / acc.write_ms as f64);
                            [
                                acc.totals.cpu / recorded,
                                acc.totals.mem as f64,
                                acc.totals.io / recorded,
                                // The busier of the two, as the recorder ranks a frame.
                                acc.totals.gpu.max(
                                    acc.totals.gpu_shares.value(self.npu_ch).unwrap_or_default(),
                                ) / recorded,
                                finite(acc.totals.net).unwrap_or_default() / recorded,
                                dr + dw,
                            ]
                        })
                        .collect();
                let indices: Vec<usize> = (0..self.active.len()).collect();
                select(
                    indices,
                    cap,
                    |slot, metric| scores[slot][metric],
                    |slot| {
                        let id = self.active[slot].0;
                        (ids[id].pid, ids[id].created)
                    },
                )
                .into_iter()
                .map(|slot| self.active[slot])
                .collect()
            };
        for &(id, _) in &self.active {
            self.slot_of_id[id] = u32::MAX;
        }
        self.active.clear();
        rows.sort_unstable_by_key(|&(id, _)| id);
        diffuse_idle_rows(&mut rows, ids);

        let coverage = std::mem::take(&mut self.coverage);
        let mem_total_ch = catalog.by_key.get("memTotal").copied();
        let mem_used_ch = catalog.by_key.get("memUsed").copied();
        let mem_total_raw_and_q = mem_total_ch.and_then(|tc| {
            let tb = self.bands.get(tc)?;
            if tb.n == 0 {
                return None;
            }
            let raw_tot = safe_band_mean(*tb);
            let q_tot = canonicalize(UnitKind::ExactF64, raw_tot);
            (raw_tot > 0.0 && q_tot > 0.0).then_some((raw_tot, q_tot))
        });
        let mut bands = self.bands.clone();
        let mut mean_sums = vec![f64::NAN; bands.len()];
        for (c, b) in bands.iter_mut().enumerate() {
            if b.n > 0 {
                let kind = UnitKind::of_channel(&catalog.rows[c].unit, &catalog.rows[c].key);
                let mem_tot_pair = (mem_used_ch == Some(c))
                    .then_some(mem_total_raw_and_q)
                    .flatten();
                let is_peak = peak_ch == Some(c);
                if !is_peak && !matches!(kind, UnitKind::RawF32 | UnitKind::ExactF64) {
                    mean_sums[c] = b.sum;
                }
                *b = canonicalize_v6_sys_band(kind, is_peak, mem_tot_pair, *b);
            }
        }
        let present = self.present.clone();
        self.bands.fill(Band::default());
        self.present.fill(0);
        let programs = self.programs.take();

        Some(PendingMinute {
            ts: self.ts,
            coverage,
            bands,
            mean_sums,
            present,
            programs,
            rows,
        })
    }
}

/// Small values that round to zero in the merged format are carried over
/// between the processes of the same program instead, so that their sum
/// survives rounding.
fn diffuse_idle_rows(rows: &mut [(usize, V6MinuteProcess)], ids: &[Identity]) {
    let mut idle_res: FastMap<String, IdleResidualAcc> = FastMap::default();
    for &mut (id, ref mut mp) in rows {
        let key = ids[id].name.to_lowercase();
        let acc = idle_res.entry(key).or_default();
        let t = &mut mp.totals;
        // `v`, a total over `ms`, diffused as a rate.
        let diffuse = |v: f64, ms: f64, res: &mut f64, threshold: f64, round: fn(f64) -> f64| {
            diffuse_idle_val(v / ms, res, threshold, round) * ms
        };
        if t.seen > 0 {
            let sf = t.seen as f64;
            t.cpu = diffuse(t.cpu, sf, &mut acc.cpu, 0.01, round_pct);
            t.gpu = diffuse(t.gpu, sf, &mut acc.gpu, 0.01, round_pct);
            t.io = diffuse(t.io, sf, &mut acc.io, 0.1, round_byte_rate);
        }
        if t.power_ms > 0 {
            let pf = t.power_ms as f64;
            t.power = diffuse(t.power, pf, &mut acc.power, 0.01, round_power);
        }
        if let Some(rv) = t.read
            && mp.read_ms > 0
        {
            t.read = Some(diffuse(
                rv,
                mp.read_ms as f64,
                &mut acc.read,
                0.1,
                round_byte_rate,
            ));
        }
        if let Some(wv) = t.write
            && mp.write_ms > 0
        {
            t.write = Some(diffuse(
                wv,
                mp.write_ms as f64,
                &mut acc.write,
                0.1,
                round_byte_rate,
            ));
        }
        if t.net.is_finite() && t.net_ms > 0 {
            let nf = t.net_ms as f64;
            t.net = diffuse(t.net, nf, &mut acc.net, 0.0125, round_net_rate);
        }
    }
}
