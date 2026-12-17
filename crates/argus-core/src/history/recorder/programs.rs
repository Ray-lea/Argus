//! The programs a frame counts: how many processes each executable name runs.
use super::*;

/// How many processes each program runs, a program being an executable name
/// with case set aside (spelled as first seen): the most first, then by
/// name, as many as `PROGRAMS_KEPT`; and how many programs there are.
pub(super) fn programs_of(
    scratch: &mut ProgramScratch,
    procs: &[ProcAcc],
    cur_sample_seq: u32,
) -> (Vec<(Arc<str>, u32)>, u32) {
    use std::hash::Hasher;
    let ProgramScratch {
        by_hash,
        entries,
        lower,
    } = scratch;
    by_hash.clear();
    entries.clear();
    lower.clear();
    for (i, p) in procs.iter().enumerate() {
        if p.last_sample_seq != cur_sample_seq || p.last_sample_hits == 0 {
            continue;
        }
        let hits = u32::from(p.last_sample_hits);
        // The name with case set aside goes to the end of `lower`, where it stays for a new
        // program only.
        let at = lower.len();
        if p.name.is_ascii() {
            lower.extend_from_slice(p.name.as_bytes());
            lower[at..].make_ascii_lowercase();
        } else {
            lower.extend_from_slice(p.name.to_lowercase().as_bytes());
        }
        let key = &lower[at..];
        let mut h = quant::FastHasher::default();
        h.write(key);
        let hash = h.finish();
        let mut found = by_hash.get(&hash).copied();
        let mut chain_end = None;
        while let Some(e) = found {
            let entry = &entries[e as usize];
            if entry.name(lower) == key {
                break;
            }
            chain_end = Some(e);
            found = (entry.next != u32::MAX).then_some(entry.next);
        }
        match found {
            Some(e) => {
                entries[e as usize].count += hits;
                lower.truncate(at);
            }
            None => {
                let new = entries.len() as u32;
                entries.push(ProgramEntry {
                    proc: i as u32,
                    count: hits,
                    next: u32::MAX,
                    at: at as u32,
                    len: (lower.len() - at) as u32,
                });
                match chain_end {
                    Some(end) => entries[end as usize].next = new,
                    None => {
                        by_hash.insert(hash, new);
                    }
                }
            }
        }
    }
    let total = entries.len() as u32;
    let lower = &*lower;
    let order = |a: &ProgramEntry, b: &ProgramEntry| {
        b.count
            .cmp(&a.count)
            .then_with(|| a.name(lower).cmp(b.name(lower)))
    };
    // The names differ, so the order is total: the kept ones are those a full sort keeps.
    if entries.len() > PROGRAMS_KEPT {
        entries.select_nth_unstable_by(PROGRAMS_KEPT - 1, order);
        entries.truncate(PROGRAMS_KEPT);
    }
    entries.sort_unstable_by(order);
    (
        entries
            .iter()
            .map(|e| (Arc::clone(&procs[e.proc as usize].name), e.count))
            .collect(),
        total,
    )
}

/// `programs_of`'s buffers, kept from frame to frame: once grown, counting the programs of a
/// frame allocates nothing but its result.
#[derive(Default)]
pub(super) struct ProgramScratch {
    /// Hash of a name with case set aside -> the first program in `entries` with that hash.
    by_hash: quant::FastMap<u64, u32>,
    entries: Vec<ProgramEntry>,
    /// The programs' names with case set aside, one after the other.
    lower: Vec<u8>,
}

#[derive(Clone, Copy)]
struct ProgramEntry {
    /// The first process with the name (its spelling is the program's).
    proc: u32,
    count: u32,
    /// The next program whose name has the same hash (`u32::MAX`: none).
    next: u32,
    /// The name with case set aside, in `ProgramScratch::lower`.
    at: u32,
    len: u32,
}

impl ProgramEntry {
    fn name<'a>(&self, lower: &'a [u8]) -> &'a [u8] {
        &lower[self.at as usize..(self.at + self.len) as usize]
    }
}
