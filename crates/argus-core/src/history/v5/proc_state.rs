//! Quantized per-process state carried from frame to frame, and its conversion to and from
//! `ProcessMetrics`.

use super::*;

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub(in crate::history) struct GpuSharesQ {
    pub(in crate::history) told: bool,
    pub(in crate::history) len: u8,
    pub(in crate::history) items: [(u16, u32); SHARE_ADAPTERS],
}

/// Compact 56-byte integer-coded process state maintained per active `proc_id`
/// in an open 15-minute chunk (`NONE_U32` encodes `None` / `NaN`; `gpu_shares` is boxed only
/// when `>= 2` adapters are told, saving 24 B/row across `ChunkPredictor` and `rows_state_buf`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::history) struct ProcState {
    pub(in crate::history) cpu_q: u32,
    pub(in crate::history) gpu_q: u32,
    pub(in crate::history) mem_q: u32,
    pub(in crate::history) io_q: u32,
    pub(in crate::history) net_q: u32,
    pub(in crate::history) threads: u32,
    pub(in crate::history) handles: u32,
    pub(in crate::history) disk_read_q: u32,
    pub(in crate::history) disk_write_q: u32,
    pub(in crate::history) gpu_mem_q: u32,
    pub(in crate::history) power_q: u32,
    pub(in crate::history) gpu_shares: Option<Box<GpuSharesQ>>,
}

impl Default for ProcState {
    fn default() -> Self {
        Self {
            cpu_q: 0,
            gpu_q: 0,
            mem_q: 0,
            io_q: 0,
            net_q: NONE_U32,
            threads: NONE_U32,
            handles: NONE_U32,
            disk_read_q: NONE_U32,
            disk_write_q: NONE_U32,
            gpu_mem_q: NONE_U32,
            power_q: NONE_U32,
            gpu_shares: None,
        }
    }
}

/// The values `ProcState::to_metrics` gives each code. `metrics_since`
/// reuses them, so both always agree.
#[inline]
fn mem_value(q: u32) -> u64 {
    dequantize_mem_u64(q).unwrap_or(0)
}

#[inline]
pub(super) fn byte_rate_value(q: u32) -> f64 {
    dequantize_proc_byte_rate_u32(q).unwrap_or(0.0)
}

#[inline]
fn net_value(q: u32) -> f64 {
    if q == NONE_U32 {
        f64::NAN
    } else {
        dequantize_proc_net_rate_u32(q).unwrap_or(0.0)
    }
}

#[inline]
fn count_value(q: u32) -> Option<u32> {
    (q != NONE_U32).then_some(q)
}

#[inline]
fn optional_byte_rate_value(q: u32) -> Option<f64> {
    (q != NONE_U32).then(|| byte_rate_value(q))
}

#[inline]
fn optional_mem_value(q: u32) -> Option<u64> {
    (q != NONE_U32).then(|| mem_value(q))
}

#[inline]
fn power_value(q: u32) -> Option<f64> {
    if q == NONE_U32 {
        None
    } else {
        dequantize_proc_power(q)
    }
}

impl ProcState {
    /// The GPU shares of the metrics, given `gpu`, the use `gpu_q` stands for.
    #[inline]
    fn gpu_shares_value(&self, gpu: f64) -> GpuShares {
        if let Some(gs) = self.gpu_shares.as_deref().filter(|g| g.told) {
            let mut s = GpuShares::default();
            for &(adapter, q) in &gs.items[..usize::from(gs.len)] {
                let sq = if q == NONE_U32 { self.gpu_q } else { q };
                s.add(adapter, dequantize_pct(sq));
            }
            s
        } else {
            GpuShares::untold(gpu)
        }
    }

    pub(in crate::history) fn to_metrics(&self) -> Metrics {
        let cpu = dequantize_pct(self.cpu_q);
        let gpu = dequantize_pct(self.gpu_q);
        Metrics {
            cpu,
            gpu,
            gpu_shares: self.gpu_shares_value(gpu),
            mem: mem_value(self.mem_q),
            io: byte_rate_value(self.io_q),
            net: net_value(self.net_q),
            threads: count_value(self.threads),
            handles: count_value(self.handles),
            disk_read: optional_byte_rate_value(self.disk_read_q),
            disk_write: optional_byte_rate_value(self.disk_write_q),
            gpu_mem: optional_mem_value(self.gpu_mem_q),
            power: power_value(self.power_q),
        }
    }

    /// `to_metrics` from `old_m`, the metrics of `old`: the state this one
    /// changed from, whose codes it compares its own with (`old`'s GPU shares
    /// are not read: they are this state's unless `shares_changed`). Only the
    /// values of changed codes are worked out again.
    #[inline]
    pub(in crate::history) fn metrics_since(
        &self,
        old_m: &Metrics,
        old: &ProcState,
        shares_changed: bool,
    ) -> Metrics {
        let mut m = *old_m;
        if self.cpu_q != old.cpu_q {
            m.cpu = dequantize_pct(self.cpu_q);
        }
        if self.gpu_q != old.gpu_q {
            m.gpu = dequantize_pct(self.gpu_q);
        }
        if shares_changed || self.gpu_q != old.gpu_q {
            m.gpu_shares = self.gpu_shares_value(m.gpu);
        }
        if self.mem_q != old.mem_q {
            m.mem = mem_value(self.mem_q);
        }
        if self.io_q != old.io_q {
            m.io = byte_rate_value(self.io_q);
        }
        if self.net_q != old.net_q {
            m.net = net_value(self.net_q);
        }
        m.threads = count_value(self.threads);
        m.handles = count_value(self.handles);
        if self.disk_read_q != old.disk_read_q {
            m.disk_read = optional_byte_rate_value(self.disk_read_q);
        }
        if self.disk_write_q != old.disk_write_q {
            m.disk_write = optional_byte_rate_value(self.disk_write_q);
        }
        if self.gpu_mem_q != old.gpu_mem_q {
            m.gpu_mem = optional_mem_value(self.gpu_mem_q);
        }
        if self.power_q != old.power_q {
            m.power = power_value(self.power_q);
        }
        m
    }

    pub(in crate::history) fn from_metrics(m: &Metrics) -> Self {
        let cpu_q = quantize_pct(m.cpu);
        let gpu_q = quantize_pct(m.gpu);
        let told = m.gpu_shares.told(m.gpu) && gpu_q > 0 && m.gpu_shares.untold == 0.0;
        let gpu_shares = if told {
            let mut sq = GpuSharesQ {
                told: true,
                ..Default::default()
            };
            let mut max_adapter: Option<(u16, f64)> = None;
            for (adapter, val) in m.gpu_shares.iter() {
                if max_adapter.is_none_or(|(_, mv)| val > mv) {
                    max_adapter = Some((adapter, val));
                }
                let q = quantize_pct(val);
                if q > 0 && usize::from(sq.len) < SHARE_ADAPTERS {
                    sq.items[usize::from(sq.len)] = (adapter, q);
                    sq.len += 1;
                }
            }
            if sq.len == 0
                && let Some((best_ad, _)) = max_adapter
            {
                sq.items[0] = (best_ad, NONE_U32);
                sq.len = 1;
            } else if sq.len == 1 && sq.items[0].1 == gpu_q {
                sq.items[0].1 = NONE_U32;
            }
            Some(Box::new(sq))
        } else {
            None
        };
        Self {
            cpu_q,
            gpu_q,
            gpu_shares,
            mem_q: quantize_mem_u64(m.mem),
            io_q: quantize_proc_byte_rate_u32(m.io),
            net_q: if m.net.is_nan() {
                NONE_U32
            } else {
                quantize_proc_net_rate_u32(m.net)
            },
            threads: m.threads.map_or(NONE_U32, |v| v.min(NONE_U32 - 1)),
            handles: m.handles.map_or(NONE_U32, |v| v.min(NONE_U32 - 1)),
            disk_read_q: m.disk_read.map_or(NONE_U32, quantize_proc_byte_rate_u32),
            disk_write_q: m.disk_write.map_or(NONE_U32, quantize_proc_byte_rate_u32),
            gpu_mem_q: m.gpu_mem.map_or(NONE_U32, quantize_mem_u64),
            power_q: m.power.map_or(NONE_U32, quantize_proc_power),
        }
    }
}

#[derive(Clone, Copy)]
pub(in crate::history) struct ProcNzState {
    pub(in crate::history) cpu_q: u32,
    pub(in crate::history) gpu_q: u32,
    pub(in crate::history) mem_q: u32,
    pub(in crate::history) io_q: u32,
    pub(in crate::history) net_q: u32,
    pub(in crate::history) disk_read_q: u32,
    pub(in crate::history) disk_write_q: u32,
    pub(in crate::history) gpu_mem_q: u32,
    pub(in crate::history) power_q: u32,
}

impl Default for ProcNzState {
    fn default() -> Self {
        Self {
            cpu_q: 0,
            gpu_q: 0,
            mem_q: 0,
            io_q: 0,
            net_q: NONE_U32,
            disk_read_q: NONE_U32,
            disk_write_q: NONE_U32,
            gpu_mem_q: NONE_U32,
            power_q: NONE_U32,
        }
    }
}

#[inline]
pub(super) fn merge_nz_proc(nz: &mut ProcNzState, s: &ProcState) {
    if s.cpu_q != 0 {
        nz.cpu_q = s.cpu_q;
    }
    if s.gpu_q != 0 {
        nz.gpu_q = s.gpu_q;
    }
    if s.mem_q != 0 {
        nz.mem_q = s.mem_q;
    }
    if s.io_q != 0 {
        nz.io_q = s.io_q;
    }
    if s.net_q != 0 && s.net_q != NONE_U32 {
        nz.net_q = s.net_q;
    }
    if s.disk_read_q != 0 && s.disk_read_q != NONE_U32 {
        nz.disk_read_q = s.disk_read_q;
    }
    if s.disk_write_q != 0 && s.disk_write_q != NONE_U32 {
        nz.disk_write_q = s.disk_write_q;
    }
    if s.gpu_mem_q != 0 && s.gpu_mem_q != NONE_U32 {
        nz.gpu_mem_q = s.gpu_mem_q;
    }
    if s.power_q != 0 && s.power_q != NONE_U32 {
        nz.power_q = s.power_q;
    }
}
