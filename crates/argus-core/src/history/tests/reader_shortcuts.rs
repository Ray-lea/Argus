//! The reader's shortcuts give what the plain computations they stand for
//! give: metrics carried over from a process's previous state, predictions
//! from those metrics, table observations folded in place, and the channels
//! series queries keep of decoded chunks.

use super::*;

/// A small deterministic generator (xorshift64*).
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
    fn chance(&mut self, percent: u64) -> bool {
        self.below(100) < percent
    }
    /// A code, `NONE_U32` now and then when `optional`.
    fn code(&mut self, max: u64, optional: bool) -> u32 {
        if optional && self.chance(20) {
            return v5::NONE_U32;
        }
        match self.below(4) {
            0 => 0,
            1 => self.below(16) as u32,
            _ => self.below(max) as u32,
        }
    }
    fn shares(&mut self) -> Option<Box<v5::GpuSharesQ>> {
        if self.chance(50) {
            return None;
        }
        let mut s = v5::GpuSharesQ {
            told: self.chance(70),
            len: self.below(SHARE_ADAPTERS as u64 + 1) as u8,
            ..Default::default()
        };
        for item in &mut s.items[..usize::from(s.len)] {
            *item = (self.below(6) as u16, self.code(20_000, true));
        }
        Some(Box::new(s))
    }
    fn state(&mut self) -> v5::ProcState {
        v5::ProcState {
            cpu_q: self.code(20_000, false),
            gpu_q: self.code(20_000, false),
            mem_q: self.code(3_000_000, false),
            io_q: self.code(200_000, false),
            net_q: self.code(200_000, true),
            threads: self.code(5_000, true),
            handles: self.code(50_000, true),
            disk_read_q: self.code(200_000, true),
            disk_write_q: self.code(200_000, true),
            gpu_mem_q: self.code(3_000_000, true),
            power_q: self.code(60_000, true),
            gpu_shares: self.shares(),
        }
    }
    /// `old` with some of its codes changed.
    fn step(&mut self, old: &v5::ProcState) -> v5::ProcState {
        let fresh = self.state();
        let mut pick = |a: u32, b: u32| if self.chance(40) { b } else { a };
        let mut s = v5::ProcState {
            cpu_q: pick(old.cpu_q, fresh.cpu_q),
            gpu_q: pick(old.gpu_q, fresh.gpu_q),
            mem_q: pick(old.mem_q, fresh.mem_q),
            io_q: pick(old.io_q, fresh.io_q),
            net_q: pick(old.net_q, fresh.net_q),
            threads: pick(old.threads, fresh.threads),
            handles: pick(old.handles, fresh.handles),
            disk_read_q: pick(old.disk_read_q, fresh.disk_read_q),
            disk_write_q: pick(old.disk_write_q, fresh.disk_write_q),
            gpu_mem_q: pick(old.gpu_mem_q, fresh.gpu_mem_q),
            power_q: pick(old.power_q, fresh.power_q),
            gpu_shares: old.gpu_shares.clone(),
        };
        if self.chance(30) {
            s.gpu_shares = fresh.gpu_shares;
        }
        s
    }
}

fn f64_bits(v: Option<f64>) -> Option<u64> {
    v.map(f64::to_bits)
}

fn shares_bits(s: &GpuShares) -> Vec<u64> {
    let mut out = vec![s.untold.to_bits()];
    for (adapter, v) in s.iter() {
        out.extend([u64::from(adapter), v.to_bits()]);
    }
    out
}

fn metrics_bits(m: &Metrics) -> (Vec<Option<u64>>, Vec<u64>) {
    (
        vec![
            Some(m.cpu.to_bits()),
            Some(m.gpu.to_bits()),
            Some(m.mem),
            Some(m.io.to_bits()),
            Some(m.net.to_bits()),
            m.threads.map(u64::from),
            m.handles.map(u64::from),
            f64_bits(m.disk_read),
            f64_bits(m.disk_write),
            m.gpu_mem,
            f64_bits(m.power),
        ],
        shares_bits(&m.gpu_shares),
    )
}

fn totals_bits(t: &Totals) -> (Vec<Option<u64>>, Vec<u64>) {
    (
        vec![
            Some(t.first as u64),
            Some(t.last as u64),
            Some(t.seen as u64),
            Some(t.cpu.to_bits()),
            Some(t.gpu.to_bits()),
            Some(t.cpu_max.to_bits()),
            Some(t.mem),
            Some(t.mem_sum.to_bits()),
            Some(t.io.to_bits()),
            Some(t.net.to_bits()),
            Some(t.net_ms as u64),
            f64_bits(t.read),
            f64_bits(t.write),
            Some(t.disk.to_bits()),
            Some(t.disk_ms as u64),
            t.gpu_mem,
            Some(t.power.to_bits()),
            Some(t.power_ms as u64),
            t.threads.map(u64::from),
            t.handles.map(u64::from),
        ],
        shares_bits(&t.gpu_shares),
    )
}

#[test]
fn metrics_carried_from_the_previous_state_equal_metrics_worked_out_afresh() {
    let mut rng = Rng(0x5eed_0001_a11c_e5ed);
    for _ in 0..20_000 {
        let old = rng.state();
        let new = rng.step(&old);
        let old_m = old.to_metrics();
        let expected = metrics_bits(&new.to_metrics());
        // Told unchanged shares may still be flagged as changed.
        let changed = old.gpu_shares != new.gpu_shares;
        for shares_changed in [changed, true] {
            let got = new.metrics_since(&old_m, &old, shares_changed);
            assert_eq!(metrics_bits(&got), expected, "{old:?} -> {new:?}");
        }
    }
}

#[test]
fn predictions_from_kept_metrics_equal_predictions_from_codes() {
    let mut rng = Rng(0x5eed_0002_b0b0_cafe);
    for _ in 0..20_000 {
        let prev = rng.state();
        let new = rng.step(&prev);
        let prev_m = prev.to_metrics();
        let first_seen = rng.chance(10);
        assert_eq!(
            v5::predict_power_q_with(
                Some(&prev_m),
                first_seen,
                prev.cpu_q,
                prev.power_q,
                new.cpu_q
            ),
            v5::predict_power_q(first_seen, prev.cpu_q, prev.power_q, new.cpu_q),
            "{prev:?} -> {new:?}"
        );
        let (has_disk, disk_ch) = (rng.chance(80), rng.chance(70));
        assert_eq!(
            v5::predict_io_from_disk_with(
                Some(&prev_m),
                has_disk,
                first_seen,
                disk_ch,
                new.disk_read_q,
                new.disk_write_q,
                prev.disk_read_q,
                prev.disk_write_q,
                prev.io_q,
            ),
            v5::predict_io_from_disk(
                has_disk,
                first_seen,
                disk_ch,
                new.disk_read_q,
                new.disk_write_q,
                prev.disk_read_q,
                prev.disk_write_q,
                prev.io_q,
            ),
            "{prev:?} -> {new:?}"
        );
    }
}

fn random_metrics(rng: &mut Rng) -> Metrics {
    let value = |rng: &mut Rng| match rng.below(5) {
        0 => 0.0,
        1 => rng.below(100) as f64 * 0.125,
        _ => rng.below(1 << 40) as f64 / 1024.0,
    };
    let gpu = value(rng);
    let mut gpu_shares = GpuShares::untold(gpu);
    if rng.chance(15) {
        gpu_shares = GpuShares::default();
        gpu_shares.add(rng.below(3) as u16, gpu);
    }
    Metrics {
        cpu: value(rng),
        gpu,
        gpu_shares,
        mem: rng.below(1 << 36),
        io: value(rng),
        net: if rng.chance(25) { f64::NAN } else { value(rng) },
        threads: rng.chance(80).then(|| rng.below(500) as u32),
        handles: rng.chance(80).then(|| rng.below(5000) as u32),
        disk_read: rng.chance(70).then(|| value(rng)),
        disk_write: rng.chance(70).then(|| value(rng)),
        gpu_mem: rng.chance(60).then(|| rng.below(1 << 34)),
        power: rng.chance(60).then(|| value(rng)),
    }
}

#[test]
fn a_table_observation_folded_in_place_equals_one_merged_as_totals() {
    let mut rng = Rng(0x5eed_0003_d00d_f00d);
    let keys = ["cpu", "mem", "disk", "net", "gpu", "power"];
    for _ in 0..2_000 {
        let mut ts = 1_700_000_000_000 + rng.below(1 << 30) as i64;
        let span = 1 + rng.below(10_000) as i64;
        let mut folded = Totals::observation(random_metrics(&mut rng), ts, span);
        let mut merged = folded;
        // Unseen totals take an observation as it is: not folded in place.
        let mut unseen = Totals::default();
        assert!(merge_observation(&mut unseen, &random_metrics(&mut rng), ts, span).is_none());
        assert_eq!(totals_bits(&unseen), totals_bits(&Totals::default()));
        for _ in 0..30 {
            ts += 1 + rng.below(20_000) as i64;
            let span = 1 + rng.below(10_000) as i64;
            let m = random_metrics(&mut rng);
            let observation = Totals::observation(m, ts, span);
            let before = totals_bits(&folded);
            match merge_observation(&mut folded, &m, ts, span) {
                Some(o) => {
                    for key in keys {
                        let (a, b) = TrendKey::of(key).of_observed(&o, span);
                        let (c, d) = observation.trend(key);
                        assert_eq!((a.to_bits(), b), (c.to_bits(), d), "trend {key}");
                    }
                }
                None => {
                    // Use told by adapter: left to `merge`.
                    assert!(!m.gpu_shares.is_empty());
                    assert_eq!(totals_bits(&folded), before);
                    folded.merge(observation);
                }
            }
            merged.merge(observation);
            assert_eq!(totals_bits(&folded), totals_bits(&merged));
        }
    }
}

const SERIES_DAY: i64 = 20_771;

fn key_list(keys: &[&str]) -> Vec<String> {
    keys.iter().map(|k| (*k).to_owned()).collect()
}

#[test]
fn series_answer_the_same_whichever_channels_decoded_chunks_keep() {
    let dir = temp_dir("reader-shortcuts-series");
    let base = SERIES_DAY * DAY_MS + 3_600_000;
    let frames = 400i64;
    let mut rec = HistoryRecorder::new(dir.clone());
    for f in 0..frames {
        rec.record(&snapshot(
            base + f * FRAME_MS,
            10.0 + (f % 37) as f32,
            vec![
                proc(
                    501,
                    "ContosoApp.exe",
                    (f % 11) as f32,
                    (64 + (f % 5) as u64) << 20,
                ),
                proc(502, "Fabrikam.exe", 1.5, 16 << 20),
            ],
        ));
    }
    drop(rec);
    forget(&dir);

    let (from, to) = (base, base + frames * FRAME_MS);
    let all: Vec<String> = channels(&dir, from, to)
        .into_iter()
        .map(|c| c.key)
        .collect();
    let others: Vec<&str> = all
        .iter()
        .map(String::as_str)
        .filter(|k| !["cpu", "cpuPeak", "memUsed"].contains(k))
        .take(2)
        .collect();
    let narrow = key_list(&["cpu", "memUsed"]);
    let lacking = key_list(&["memUsed", "noSuchChannel", "cpu"]);
    let more: Vec<String> = key_list(&others)
        .into_iter()
        .chain(narrow.clone())
        .collect();
    let query = |keys: &[String]| format!("{:?}", series(&dir, from, to, 10_000, base, keys));
    // What a day read afresh answers for each set of channels.
    let fresh = |keys: &[String]| {
        forget(&dir);
        query(keys)
    };
    let expected: Vec<String> = [&narrow, &lacking, &all, &more]
        .iter()
        .map(|k| fresh(k))
        .collect();

    forget(&dir);
    for (step, (keys, want)) in [
        (&narrow, &expected[0]),
        (&narrow, &expected[0]),
        (&lacking, &expected[1]),
        (&all, &expected[2]),
        (&more, &expected[3]),
        (&narrow, &expected[0]),
        (&more, &expected[3]),
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(&query(keys), want, "query {step}: {keys:?}");
    }

    // At most the narrow and the extra channels plus the peak are kept,
    // never every channel the wide query read.
    let kept = 3 + others.len();
    assert!(all.len() > kept.max(MAX_CACHED_SYS_COLUMNS), "{all:?}");
    let chunks = 3;
    let bound = frames as usize * (1 + kept) * 8 + chunks * (kept * 8 + 64);
    let cached = Index::cached_decoded_sys_bytes_for_dir(&dir);
    assert!(
        cached <= bound,
        "{cached} B kept, at most {bound} B expected"
    );

    let _ = fs::remove_dir_all(&dir);
}
