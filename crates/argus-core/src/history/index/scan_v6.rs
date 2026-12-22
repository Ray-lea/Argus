//! Indexing a merged day (`ARGH\x06`): its blocks of minutes and the
//! dictionary, gap and summary packets between them.
use super::*;

impl Index {
    /// Scans v6 (`ARGH\x06`) sealed minute day packets.
    pub(in crate::history) fn scan_v6(&mut self, mut bytes: &[u8]) -> usize {
        let start_len = bytes.len();
        let mut scratch = Vec::new();
        while let Some((tag, p, hdr_total)) = v5::next_v5_packet(bytes) {
            let at = self.valid;
            if tag == minute_v6::V6_BLOCK {
                let Some(step) = self.record_v6_block(at, p, hdr_total, bytes.len()) else {
                    break;
                };
                bytes = &bytes[step..];
                continue;
            }
            let Some(end) = at.checked_add(hdr_total) else {
                break;
            };
            if end > MAX_FILE_BYTES
                || self
                    .record_v6_meta(tag, p, hdr_total, &mut scratch)
                    .is_none()
            {
                break;
            }
            self.valid = end;
            bytes = &bytes[hdr_total..];
        }
        start_len - bytes.len()
    }

    /// Records the block at `at` whose header `p` takes `hdr_total` of the
    /// `left` bytes from `at`, returning the bytes header and planes take.
    fn record_v6_block(
        &mut self,
        at: usize,
        p: &[u8],
        hdr_total: usize,
        left: usize,
    ) -> Option<usize> {
        let (start_ms, mask, sys_len, proc_len) = minute_v6::parse_v6_block_header(p)?;
        let blobs_len = (sys_len as usize).checked_add(proc_len as usize)?;
        let step = hdr_total.checked_add(blobs_len)?;
        let end = at.checked_add(step)?;
        if end > MAX_FILE_BYTES || step > left {
            return None;
        }
        let n_mins = mask.count_ones() as usize;
        if self.frames.len() + n_mins > 1440 {
            self.limited = true;
            return None;
        }
        let block_idx = self.v6_blocks.len() as u32;
        let mut sub = 0u32;
        for bit in 0..15u32 {
            if mask & (1u16 << bit) == 0 {
                continue;
            }
            let ms = start_ms + bit * (MINUTE_MS as u32);
            let ts = self.day * DAY_MS + i64::from(ms);
            if self.last.is_some_and(|s| s.ts >= ts) || i64::from(ms) >= DAY_MS {
                return None;
            }
            let stamp = Stamp {
                ts,
                span: MINUTE_MS,
                ..Default::default()
            };
            self.first.get_or_insert(stamp);
            self.last = Some(stamp);
            self.frames.push((ms, (block_idx << 6) | sub));
            sub += 1;
        }
        self.v6_blocks.push(minute_v6::V6BlockRef {
            sys_offset: (at + hdr_total) as u32,
            sys_len,
            proc_len,
            start_ms,
            minute_mask: mask,
        });
        self.process_bytes += u64::from(proc_len);
        self.valid = end;
        Some(step)
    }

    fn record_v6_meta(
        &mut self,
        tag: u8,
        p: &[u8],
        total: usize,
        scratch: &mut Vec<u8>,
    ) -> Option<()> {
        match tag {
            v5::V5_CHANNEL | v5::V5_PROGRAM | v5::V5_INSTANCE | v5::V5_PRESENCE => {
                let frame = self.frames.len();
                return self.record_dictionary(tag, p, total, frame, scratch);
            }
            minute_v6::V6_SYS_ROLL => {
                if self.summaries.len() < v5::MAX_DAY_SUMMARIES
                    && let Some(r) = minute_v6::parse_v6_sys_roll(p, self)
                {
                    self.summaries.push(r);
                }
            }
            minute_v6::V6_GAP => {
                if self.gaps.len() >= MAX_FRAMES {
                    self.limited = true;
                    return None;
                }
                let g = minute::parse_gap(p, self.day)?;
                if self.gaps.last().is_some_and(|prev| prev.to > g.from) {
                    return None;
                }
                self.gaps.push(g);
            }
            minute_v6::V6_EDGES => {
                self.edges = Some(minute_v6::decode_v6_edges(p, self.day)?);
            }
            minute_v6::V6_UNTRUSTED => {
                if p.is_empty() || !p.len().is_multiple_of(16) {
                    return None;
                }
                if self.untrusted.len() + p.len() / 16 > MAX_FRAMES {
                    self.limited = true;
                    return None;
                }
                let day_ms = self.day * DAY_MS;
                let mut i = 0;
                while i < p.len() {
                    let from = i64::from_le_bytes(p[i..i + 8].try_into().ok()?);
                    let to = i64::from_le_bytes(p[i + 8..i + 16].try_into().ok()?);
                    if from < day_ms || to > day_ms + DAY_MS || from >= to {
                        return None;
                    }
                    self.untrusted.push((from, to));
                    i += 16;
                }
            }
            minute_v6::V6_SEALED if p == minute_v6::V6_SEAL => (),
            _ => return None,
        }
        Some(())
    }
}
