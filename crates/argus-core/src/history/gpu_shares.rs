//! A process's GPU use on each adapter, beside its use over all of them.
//!
//! A process's `gpu` reading is its busiest engine of any adapter. Where a
//! day records two or more adapters, the busiest engine on each is kept as
//! well, so that an adapter's lane can name the processes that used that
//! adapter rather than those busiest on any. Adapters are numbered by the
//! index of their `gpu.<id>.util` channel in a catalog (the recorder's, or
//! a file's), and by a query's own list where days of different catalogs
//! meet (`TableQuery`).
//!
//! What was recorded without the adapters (on one adapter, or past
//! `SHARE_ADAPTERS` of them) is `untold`: a row, summary or table row
//! carries how much of its use no adapter is known for, and readers show
//! the use over all adapters there instead.
use super::*;

/// The most adapters one process row, summary or table row keeps apart.
/// Use on adapters past them is untold.
pub(super) const SHARE_ADAPTERS: usize = 4;

/// Added, times `MAX_INSTANCES`, to the identity number of a process row
/// (`.proc`, `.roll` and v4 minutes) that tells its GPU use by adapter.
pub(super) const SHARES_FLAG: usize = 4;

#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub(super) struct GpuShares {
    len: u8,
    items: [(u16, f64); SHARE_ADAPTERS],
    /// Use that no adapter is known for, in the items' unit.
    pub(super) untold: f64,
}

impl GpuShares {
    /// Use none of which is told by adapter.
    pub(super) fn untold(gpu: f64) -> Self {
        Self {
            untold: gpu,
            ..Self::default()
        }
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = (u16, f64)> + '_ {
        self.items[..usize::from(self.len)].iter().copied()
    }

    pub(super) fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Extra accelerator readings must never overflow into unattributed GPU time.
    pub(super) fn add_if_room(&mut self, slot: u16, value: f64) {
        if usize::from(self.len) < SHARE_ADAPTERS || self.iter().any(|(s, _)| s == slot) {
            self.add(slot, value);
        }
    }

    pub(super) fn value(&self, index: Option<u16>) -> Option<f64> {
        let slot = index?;
        self.iter().find_map(|(i, v)| (i == slot).then_some(v))
    }

    pub(super) fn add(&mut self, adapter: u16, value: f64) {
        let len = usize::from(self.len);
        if let Some(item) = self.items[..len].iter_mut().find(|i| i.0 == adapter) {
            item.1 += value;
        } else if len < SHARE_ADAPTERS {
            self.items[len] = (adapter, value);
            self.len += 1;
        } else {
            self.untold += value;
        }
    }

    pub(super) fn merge(&mut self, other: &Self) {
        for (adapter, value) in other.iter() {
            self.add(adapter, value);
        }
        self.untold += other.untold;
    }

    pub(super) fn scale(&mut self, factor: f64) {
        for item in &mut self.items[..usize::from(self.len)] {
            item.1 *= factor;
        }
        self.untold *= factor;
    }

    /// The same use with the adapters numbered by `to`; use on an adapter it
    /// has no number for is untold.
    pub(super) fn renumber(&self, mut to: impl FnMut(u16) -> Option<u16>) -> Self {
        let mut out = Self::untold(self.untold);
        for (adapter, value) in self.iter() {
            match to(adapter) {
                Some(number) => out.add(number, value),
                None => out.untold += value,
            }
        }
        out
    }

    /// Whether a summary of `gpu` total use must carry the shares: read
    /// without them, all of it is untold.
    pub(super) fn told(&self, gpu: f64) -> bool {
        !(self.is_empty() && self.untold == gpu)
    }

    /// A summary's sums (`Totals`): how many adapters, each adapter's
    /// number and sum, then the untold sum.
    pub(super) fn encode_sums(&self, out: &mut Vec<u8>) {
        var(out, u64::from(self.len));
        for (adapter, value) in self.iter() {
            var(out, u64::from(adapter));
            out.extend(value.to_le_bytes());
        }
        out.extend(self.untold.to_le_bytes());
    }

    pub(super) fn decode_sums(raw: &mut &[u8]) -> Option<Self> {
        let len = usize::try_from(take_var(raw)?).ok()?;
        if len > SHARE_ADAPTERS {
            return None;
        }
        fn sum(raw: &mut &[u8]) -> Option<f64> {
            let (v, r) = raw.split_at_checked(8)?;
            *raw = r;
            finite(f64::from_le_bytes(v.try_into().ok()?)).filter(|v| *v >= 0.)
        }
        let mut out = Self::default();
        for _ in 0..len {
            let adapter = u16::try_from(take_var(raw)?).ok()?;
            let value = sum(raw)?;
            if out.iter().any(|(known, _)| known == adapter) {
                return None;
            }
            out.add(adapter, value);
        }
        out.untold = sum(raw)?;
        Some(out)
    }

    /// A frame row's means (`.proc`): the count of adapters shifted left
    /// once, with the low bit set when their means follow; the adapters;
    /// then the means as f32. A row whose one adapter has all of the row's
    /// GPU use (`gpu`, as stored) leaves its mean out.
    pub(super) fn encode_row(&self, gpu: f32, out: &mut Vec<u8>) {
        let explicit = self.len != 1 || self.items[0].1 as f32 != gpu;
        var(out, u64::from(self.len) << 1 | u64::from(explicit));
        for (adapter, _) in self.iter() {
            var(out, u64::from(adapter));
        }
        if explicit {
            for (_, value) in self.iter() {
                out.extend((value as f32).to_le_bytes());
            }
        }
    }

    pub(super) fn decode_row(raw: &mut &[u8], gpu: f64) -> Option<Self> {
        let head = take_var(raw)?;
        let len = usize::try_from(head >> 1).ok()?;
        let explicit = head & 1 != 0;
        if len > SHARE_ADAPTERS || (!explicit && len != 1) {
            return None;
        }
        let mut adapters = [0u16; SHARE_ADAPTERS];
        for i in 0..len {
            adapters[i] = u16::try_from(take_var(raw)?).ok()?;
            if adapters[..i].contains(&adapters[i]) {
                return None;
            }
        }
        let mut out = Self::default();
        for &adapter in &adapters[..len] {
            let value = if explicit {
                let (v, r) = raw.split_at_checked(4)?;
                *raw = r;
                finite(f64::from(f32::from_le_bytes(v.try_into().ok()?))).filter(|v| *v >= 0.)?
            } else {
                gpu
            };
            out.add(adapter, value);
        }
        Some(out)
    }
}

/// A process's GPU use on one adapter: the mean of its busiest engine there,
/// in percent.
#[derive(Debug, Clone, Default, PartialEq, Serialize, serde::Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct GpuAdapterUse {
    /// The adapter's id, as in its channels' keys (`gpu.<id>.util`).
    pub adapter: String,
    pub gpu: f64,
}

/// The adapter ids of a catalog's channels: its `gpu.<id>.util` channels'
/// ids by channel index, None for every other channel.
pub(super) fn adapter_ids(catalog: &Catalog) -> Vec<Option<&str>> {
    catalog
        .rows
        .iter()
        .map(|c| {
            if c.key == "gpu" && catalog.by_key.contains_key("npu") {
                return Some("gpu");
            }
            if c.key == "npu" {
                return Some("npu");
            }
            if let Some(device) = c
                .key
                .strip_suffix(".util")
                .filter(|id| id.starts_with("npu."))
            {
                return Some(device);
            }
            c.key
                .strip_prefix("gpu.")
                .and_then(|rest| rest.strip_suffix(".util"))
                .filter(|id| !id.is_empty() && c.device.as_deref() == Some(*id))
        })
        .collect()
}

/// The shares of a row or summary in a file, by adapter id: the told use,
/// with what the file names no adapter for added to the untold.
pub(super) fn by_id(
    shares: &GpuShares,
    ids: &[Option<&str>],
    scale: f64,
) -> (Vec<GpuAdapterUse>, f64, Option<f64>, Vec<GpuAdapterUse>) {
    let mut untold = shares.untold;
    let mut out = Vec::new();
    let mut npu = None;
    let mut neural = Vec::new();
    for (adapter, value) in shares.iter() {
        match ids.get(usize::from(adapter)).copied().flatten() {
            Some("gpu") => untold += value,
            Some("npu") => npu = Some(value * scale),
            Some(id) if id.starts_with("npu.") => neural.push(GpuAdapterUse {
                adapter: id[4..].to_owned(),
                gpu: value * scale,
            }),
            Some(id) => out.push(GpuAdapterUse {
                adapter: id.to_owned(),
                gpu: value * scale,
            }),
            None => untold += value,
        }
    }
    (out, untold * scale, npu, neural)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_leave_out_the_mean_of_the_one_adapter_with_all_the_use() {
        let mut one = GpuShares::default();
        one.add(7, 12.5);
        let mut bytes = Vec::new();
        one.encode_row(12.5, &mut bytes);
        assert_eq!(bytes, [2, 7]);
        assert_eq!(GpuShares::decode_row(&mut &bytes[..], 12.5), Some(one));

        let mut two = GpuShares::default();
        two.add(7, 30.);
        two.add(9, 4.);
        let mut bytes = Vec::new();
        two.encode_row(30., &mut bytes);
        let mut raw = &bytes[..];
        assert_eq!(GpuShares::decode_row(&mut raw, 30.), Some(two));
        assert!(raw.is_empty());
        // One adapter with only part of the row's use (the rest was on one
        // no lane is recorded for) keeps its mean.
        let mut part = GpuShares::default();
        part.add(7, 3.);
        let mut bytes = Vec::new();
        part.encode_row(5., &mut bytes);
        assert_eq!(GpuShares::decode_row(&mut &bytes[..], 5.), Some(part));
        // No implied mean without exactly one adapter, nor a repeated adapter.
        assert_eq!(GpuShares::decode_row(&mut &[4, 1, 2][..], 5.), None);
        assert_eq!(
            GpuShares::decode_row(&mut &[5, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0][..], 5.),
            None
        );
    }

    #[test]
    fn sums_round_trip_and_spill_past_the_kept_adapters() {
        let mut s = GpuShares::untold(2.);
        for adapter in 0..6 {
            s.add(adapter, 10.);
        }
        assert_eq!(s.iter().count(), SHARE_ADAPTERS);
        assert_eq!(s.untold, 22.);
        let mut bytes = Vec::new();
        s.encode_sums(&mut bytes);
        let mut raw = &bytes[..];
        assert_eq!(GpuShares::decode_sums(&mut raw), Some(s));
        assert!(raw.is_empty());
        assert!(!GpuShares::untold(3.).told(3.));
        assert!(GpuShares::untold(0.).told(3.));
        let renumbered = s.renumber(|a| (a % 2 == 0).then_some(a + 10));
        assert_eq!(
            renumbered.iter().collect::<Vec<_>>(),
            [(10, 10.), (12, 10.)]
        );
        assert_eq!(renumbered.untold, 42.);
    }
}
