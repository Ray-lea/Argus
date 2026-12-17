//! The open chunk: frames staged on the sampler until the worker seals them.
use super::*;

pub(super) enum StagedMetaItem {
    Raw(Vec<u8>),
    Channels(Vec<(usize, HistoryChannel)>),
}

/// The frames of one 15-minute `V5_SEALED_CHUNK` before it is sealed, with the dictionary and
/// metadata packets they bring. Each frame is kept as the bytes it was written to the `.tail`
/// with (`tail_lz` over `[uvar(sys_len), sys_raw, proc_raw]`): several times smaller than the
/// raw rows. The worker unpacks them in two streaming passes when it seals the chunk.
#[derive(Default)]
pub(super) struct StagedChunk {
    pub(super) meta: Vec<StagedMetaItem>,
    pub(super) progs: Vec<(u32, Arc<str>)>,
    pub(super) insts: Vec<(u32, Identity, Option<u32>)>,
    pub(super) clocks: Vec<(i64, i64, i64)>,
    pub(super) sys_raw_bytes: usize,
    pub(super) proc_raw_bytes: usize,
    pub(super) lz_arena: Vec<u8>,
    pub(super) lz_offs: Vec<u32>,
}

impl StagedChunk {
    #[inline]
    pub(super) fn is_empty(&self) -> bool {
        self.clocks.is_empty()
            && self.meta.is_empty()
            && self.progs.is_empty()
            && self.insts.is_empty()
    }

    /// Uncompressed bytes of the staged frames' system and process rows.
    #[inline]
    pub(super) fn raw_bytes(&self) -> usize {
        self.sys_raw_bytes.saturating_add(self.proc_raw_bytes)
    }

    #[inline]
    pub(super) fn push_lz_frame(
        &mut self,
        clock: (i64, i64, i64),
        sys_raw_len: usize,
        proc_raw_len: usize,
        lz_frame: &[u8],
    ) {
        if self.clocks.len() == self.clocks.capacity() {
            self.clocks.reserve_exact(
                V5_SEAL_FRAMES
                    .saturating_sub(self.clocks.capacity())
                    .max(16),
            );
        }
        self.clocks.push(clock);
        self.sys_raw_bytes = self.sys_raw_bytes.saturating_add(sys_raw_len);
        self.proc_raw_bytes = self.proc_raw_bytes.saturating_add(proc_raw_len);

        if self.lz_offs.is_empty() {
            self.lz_offs.reserve_exact(V5_SEAL_FRAMES + 1);
            self.lz_offs.push(0);
        } else if self.lz_offs.len() == self.lz_offs.capacity() {
            self.lz_offs.reserve_exact(16);
        }
        let need = self.lz_arena.len() + lz_frame.len();
        if need > self.lz_arena.capacity() {
            // Room for one frame at a time copied the whole arena every frame or two, a copy that
            // grows through the chunk. Grow by a quarter instead, but by no more than the frames
            // still to come are likely to need, so that little room is left over when the chunk
            // is sealed.
            let frames = self.clocks.len().max(1);
            let ahead = need / frames * V5_SEAL_FRAMES.saturating_sub(frames);
            let extra = (need / 4).min(ahead).max(4_096);
            self.lz_arena.reserve_exact(lz_frame.len() + extra);
        }
        self.lz_arena.extend_from_slice(lz_frame);
        self.lz_offs.push(self.lz_arena.len() as u32);
    }

    /// Heap the chunk holds, roughly (the worker backlog's cap).
    #[inline]
    pub(super) fn approx_bytes(&self) -> usize {
        self.lz_arena.len()
            + self.clocks.len() * 24
            + self.progs.len() * 32
            + self.insts.len() * 48
            + self
                .meta
                .iter()
                .map(|m| match m {
                    StagedMetaItem::Raw(b) => b.len(),
                    StagedMetaItem::Channels(c) => c.len() * 128,
                })
                .sum::<usize>()
    }
}
