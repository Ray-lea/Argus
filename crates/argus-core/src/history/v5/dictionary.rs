//! Dictionary records: channel definitions, program names and process identities.

use super::*;

const KNOWN_UNITS: &[&str] = &[
    "percent",
    "bytes",
    "bytesPerSecond",
    "celsius",
    "watts",
    "milliwatts",
    "volts",
    "megahertz",
    "rpm",
    "count",
    "milliseconds",
];

const KNOWN_GROUPS: &[&str] = &[
    "cpu", "memory", "disk", "network", "gpu", "power", "system", "",
];

fn encode_one_channel_inner(out: &mut Vec<u8>, idx: usize, row: &HistoryChannel) {
    put_uvar(out, idx as u64);
    let flags = u8::from(row.service) | (u8::from(row.device.is_some()) << 1);
    out.push(flags);
    out.extend_from_slice(&row.first.to_le_bytes());
    let u_code = KNOWN_UNITS
        .iter()
        .position(|&u| u == row.unit)
        .map_or(15u8, |i| i as u8);
    let g_code = KNOWN_GROUPS
        .iter()
        .position(|&g| g == row.group)
        .map_or(15u8, |i| i as u8);
    out.push((u_code << 4) | g_code);
    put_str(out, &row.key);
    if u_code == 15 {
        put_str(out, &row.unit);
    }
    if g_code == 15 {
        put_str(out, &row.group);
    }
    put_str(out, &row.label);
    if let Some(dev) = &row.device {
        put_str(out, dev);
    }
}

fn decode_one_channel_inner(raw: &mut &[u8]) -> Option<(usize, HistoryChannel)> {
    let idx = usize::try_from(get_uvar(raw)?).ok()?;
    let (&flags, rest) = raw.split_first()?;
    *raw = rest;
    if flags & !3 != 0 {
        return None;
    }
    let (ts_b, rest) = raw.split_at_checked(8)?;
    *raw = rest;
    let first = i64::from_le_bytes(ts_b.try_into().ok()?);
    let (&ug, rest) = raw.split_first()?;
    *raw = rest;
    let u_code = usize::from(ug >> 4);
    let g_code = usize::from(ug & 0x0f);
    let key = get_str(raw, MAX_METADATA_BYTES)?.to_owned();
    let unit = if u_code < KNOWN_UNITS.len() {
        KNOWN_UNITS[u_code].to_owned()
    } else if u_code == 15 {
        get_str(raw, MAX_METADATA_BYTES)?.to_owned()
    } else {
        return None;
    };
    let group = if g_code < KNOWN_GROUPS.len() {
        KNOWN_GROUPS[g_code].to_owned()
    } else if g_code == 15 {
        get_str(raw, MAX_METADATA_BYTES)?.to_owned()
    } else {
        return None;
    };
    let label = get_str(raw, MAX_METADATA_BYTES)?.to_owned();
    let device = if flags & 2 != 0 {
        Some(get_str(raw, MAX_METADATA_BYTES)?.to_owned())
    } else {
        None
    };
    Some((
        idx,
        HistoryChannel {
            key,
            unit,
            group,
            label,
            device,
            service: flags & 1 != 0,
            first,
            last: first,
        },
    ))
}

/// Writes channel definitions as `V5_CHANNEL` packets, as many to a packet as fit in
/// `MAX_METADATA_BYTES` (at most 128), each Deflated (`0xff` head) when that is smaller.
pub(in crate::history) fn write_v5_channel_batch(
    out: &mut Vec<u8>,
    items: &[(usize, HistoryChannel)],
) {
    write_v5_channel_batch_with(out, items, true);
}

/// `write_v5_channel_batch`, Deflating packets only if `compress`.
pub(in crate::history) fn write_v5_channel_batch_with(
    out: &mut Vec<u8>,
    items: &[(usize, HistoryChannel)],
    compress: bool,
) {
    if items.is_empty() {
        return;
    }
    let mut cur = Vec::with_capacity(items.len() * 32);
    let mut count = 0usize;
    let flush = |dst: &mut Vec<u8>, body: &mut Vec<u8>, n: &mut usize| {
        if *n == 0 {
            return;
        }
        let mut plain = Vec::with_capacity(4 + body.len());
        if *n == 1 && body.first().copied() != Some(0xff) {
            plain.extend_from_slice(body);
        } else {
            plain.push(0xfe);
            put_uvar(&mut plain, *n as u64);
            plain.extend_from_slice(body);
        }
        let deflated = (compress && plain.len() >= 64)
            .then(|| deflate_compress_vec(&plain, 3))
            .filter(|comp| 5 + comp.len() < plain.len())
            .map(|comp| {
                let mut wrapped = Vec::with_capacity(5 + comp.len());
                wrapped.push(0xff);
                put_uvar(&mut wrapped, plain.len() as u64);
                wrapped.extend_from_slice(&comp);
                wrapped
            })
            .filter(|wrapped| wrapped.len() <= MAX_METADATA_BYTES);
        write_v5_packet(dst, V5_CHANNEL, deflated.as_deref().unwrap_or(&plain));
        body.clear();
        *n = 0;
    };

    let mut single = Vec::with_capacity(64);
    for (idx, row) in items {
        single.clear();
        encode_one_channel_inner(&mut single, *idx, row);
        if count > 0 && (count >= 128 || cur.len() + single.len() + 8 > MAX_METADATA_BYTES) {
            flush(out, &mut cur, &mut count);
        }
        cur.extend_from_slice(&single);
        count += 1;
    }
    flush(out, &mut cur, &mut count);
}

pub(in crate::history) fn decode_v5_channels(
    raw_in: &[u8],
) -> Option<Vec<(usize, HistoryChannel)>> {
    let &first_b = raw_in.first()?;
    let owned: Vec<u8>;
    let mut raw: &[u8] = if first_b == 0xff {
        let mut r = &raw_in[1..];
        let raw_len = usize::try_from(get_uvar(&mut r)?).ok()?;
        if raw_len == 0 || raw_len > MAX_METADATA_BYTES * 2 {
            return None;
        }
        owned = deflate_decompress_bounded(r, raw_len)?;
        if owned.len() != raw_len {
            return None;
        }
        &owned
    } else {
        raw_in
    };
    if raw.first().copied() == Some(0xfe) {
        raw = &raw[1..];
        let count = usize::try_from(get_uvar(&mut raw)?).ok()?;
        if count == 0 || count > MAX_CHANNELS {
            return None;
        }
        let mut list = Vec::with_capacity(count);
        for _ in 0..count {
            list.push(decode_one_channel_inner(&mut raw)?);
        }
        raw.is_empty().then_some(list)
    } else {
        let item = decode_one_channel_inner(&mut raw)?;
        raw.is_empty().then_some(vec![item])
    }
}

/// `s` cut to at most `limit` bytes, at a character boundary: names are stored within
/// `MAX_METADATA_BYTES`, however long they come.
pub(in crate::history) fn clamp_utf8(s: &str, limit: usize) -> &str {
    if s.len() <= limit {
        return s;
    }
    let mut end = limit;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

/// Writes `items`, numbered from `first_id`, as packets of `tag` holding at most 256 of
/// them and about `MAX_METADATA_BYTES` by the estimate `cost`; `encode` makes the payload
/// of one batch.
fn write_batches<T>(
    out: &mut Vec<u8>,
    tag: u8,
    first_id: u32,
    items: &[T],
    cost: impl Fn(&T) -> usize,
    encode: impl Fn(u32, &[T]) -> Vec<u8>,
) {
    let mut start = 0usize;
    while start < items.len() {
        let mut end = start;
        let mut byte_est = 8usize;
        while end < items.len() && end - start < 256 {
            let add = cost(&items[end]);
            if end > start && byte_est + add > MAX_METADATA_BYTES - 128 {
                break;
            }
            byte_est += add;
            end += 1;
        }
        let payload = encode(first_id + (start as u32), &items[start..end]);
        write_v5_packet(out, tag, &payload);
        start = end;
    }
}

/// The payload of a program or instance batch: the first id (low bit: Deflated) and
/// `body`, Deflated when that is smaller and still fits `MAX_METADATA_BYTES`.
fn batch_payload(first_id: u32, body: Vec<u8>, compress: bool) -> Vec<u8> {
    if compress && body.len() >= 56 {
        let comp = deflate_compress_vec(&body, 9);
        if 4 + comp.len() < body.len() {
            let mut out = Vec::with_capacity(8 + comp.len());
            put_uvar(&mut out, (u64::from(first_id) << 1) | 1);
            put_uvar(&mut out, body.len() as u64);
            out.extend_from_slice(&comp);
            if out.len() <= MAX_METADATA_BYTES {
                return out;
            }
        }
    }
    let mut out = Vec::with_capacity(4 + body.len());
    put_uvar(&mut out, u64::from(first_id) << 1);
    out.extend_from_slice(&body);
    out
}

/// The first id, the entry count and the entries of a program or instance batch, inflated
/// into `scratch` if they were Deflated. `None` if the first id is not `expect_first_id`.
fn batch_entries<'a>(
    raw_in: &'a [u8],
    scratch: &'a mut Vec<u8>,
    expect_first_id: Option<usize>,
) -> Option<(usize, usize, &'a [u8])> {
    let mut r = raw_in;
    let head = get_uvar(&mut r)?;
    let first_id = usize::try_from(head >> 1).ok()?;
    if expect_first_id.is_some_and(|exp| exp != first_id) {
        return None;
    }
    let mut raw: &[u8] = if head & 1 != 0 {
        let raw_len = usize::try_from(get_uvar(&mut r)?).ok()?;
        if raw_len == 0 || raw_len > MAX_METADATA_BYTES * 2 {
            return None;
        }
        if !lz::deflate_decompress_into_bounded(r, raw_len, scratch) || scratch.len() != raw_len {
            return None;
        }
        scratch.as_slice()
    } else {
        r
    };
    let count = usize::try_from(get_uvar(&mut raw)?).ok()?;
    if count == 0 || count > 256 {
        return None;
    }
    Some((first_id, count, raw))
}

/// Writes program names, numbered from `first_id`, as `V5_PROGRAM` packets.
pub(in crate::history) fn write_v5_program_batches(
    out: &mut Vec<u8>,
    first_id: u32,
    names: &[&str],
) {
    write_v5_program_batches_with(out, first_id, names, true);
}

/// `write_v5_program_batches`, Deflating packets only if `compress`.
pub(in crate::history) fn write_v5_program_batches_with(
    out: &mut Vec<u8>,
    first_id: u32,
    names: &[&str],
    compress: bool,
) {
    let cost = |name: &&str| 3 + clamp_utf8(name, MAX_METADATA_BYTES / 2).len();
    write_batches(out, V5_PROGRAM, first_id, names, cost, |fid, names| {
        let mut body = Vec::with_capacity(4 + names.len() * 16);
        put_uvar(&mut body, names.len() as u64);
        for &name in names {
            put_str(&mut body, clamp_utf8(name, MAX_METADATA_BYTES / 2));
        }
        batch_payload(fid, body, compress)
    });
}

pub(in crate::history) fn decode_v5_program_batch(raw_in: &[u8]) -> Option<(usize, Vec<String>)> {
    let mut scratch = Vec::new();
    let mut programs = Vec::new();
    let mut arcs = Vec::new();
    let first_id = decode_v5_program_batch_into(raw_in, &mut scratch, &mut programs, &mut arcs)?;
    Some((first_id, programs))
}

/// Appends the names of a program batch to `programs` and `program_arcs`; on `None`
/// neither is changed.
pub(in crate::history) fn decode_v5_program_batch_into(
    raw_in: &[u8],
    scratch: &mut Vec<u8>,
    programs: &mut Vec<String>,
    program_arcs: &mut Vec<Arc<str>>,
) -> Option<usize> {
    let (first_id, count, mut raw) = batch_entries(raw_in, scratch, None)?;
    let orig_len = programs.len();
    programs.reserve(count);
    program_arcs.reserve(count);
    let parsed = (|| {
        for _ in 0..count {
            let s = get_str(&mut raw, MAX_METADATA_BYTES)?;
            program_arcs.push(Arc::from(s));
            programs.push(s.to_owned());
        }
        raw.is_empty().then_some(())
    })();
    if parsed.is_none() {
        programs.truncate(orig_len);
        program_arcs.truncate(orig_len);
        return None;
    }
    Some(first_id)
}

/// Writes process identities, numbered from `first_id`, as `V5_INSTANCE` packets. An
/// identity whose name is a known program refers to it by id.
pub(in crate::history) fn write_v5_instance_batches(
    out: &mut Vec<u8>,
    first_id: u32,
    base_ts: i64,
    items: &[(&Identity, Option<u32>)],
) {
    write_v5_instance_batches_with(out, first_id, base_ts, items, true);
}

/// `write_v5_instance_batches`, Deflating packets only if `compress`.
pub(in crate::history) fn write_v5_instance_batches_with(
    out: &mut Vec<u8>,
    first_id: u32,
    base_ts: i64,
    items: &[(&Identity, Option<u32>)],
    compress: bool,
) {
    let cost = |&(ident, mp): &(&Identity, Option<u32>)| match mp {
        Some(_) => 3 + 16,
        None => 3 + ident.name.len().min(MAX_METADATA_BYTES / 2) + 16,
    };
    write_batches(out, V5_INSTANCE, first_id, items, cost, |fid, items| {
        batch_payload(fid, encode_instances(base_ts, items), compress)
    });
}

/// The entries of an instance batch.
fn encode_instances(base_ts: i64, items: &[(&Identity, Option<u32>)]) -> Vec<u8> {
    debug_assert!(!items.is_empty());
    let mut body = Vec::with_capacity(4 + items.len() * 8);
    put_uvar(&mut body, items.len() as u64);
    let mut prev_created = base_ts;
    for &(ident, matched_prog) in items {
        match matched_prog {
            Some(prog_id) => put_uvar(&mut body, u64::from(prog_id) << 1),
            None => {
                put_uvar(&mut body, 1);
                put_str(&mut body, clamp_utf8(&ident.name, MAX_METADATA_BYTES / 2));
            }
        }
        put_uvar(&mut body, u64::from(ident.pid));
        // The low two bits of the creation time's code say how it is stored, so that no
        // value overflows the 64-bit code:
        // - `0b00`: positive, zigzag delta from the previous positive one, `<< 2`
        // - `0b01`: zero or negative, zigzag of the value, `<< 2`
        // - `0b10`: positive, 8 bytes little-endian follow
        // - `0b11`: zero or negative, 8 bytes little-endian follow
        const MAX_Z62: u64 = (1u64 << 62) - 1;
        if ident.created <= 0 {
            let z = zigzag_encode(ident.created);
            if z <= MAX_Z62 {
                put_uvar(&mut body, (z << 2) | 1);
            } else {
                put_uvar(&mut body, 3);
                body.extend_from_slice(&ident.created.to_le_bytes());
            }
        } else {
            match ident.created.checked_sub(prev_created).map(zigzag_encode) {
                Some(z) if z <= MAX_Z62 => put_uvar(&mut body, z << 2),
                _ => {
                    put_uvar(&mut body, 2);
                    body.extend_from_slice(&ident.created.to_le_bytes());
                }
            }
            prev_created = ident.created;
        }
    }
    body
}

pub(in crate::history) fn decode_v5_instance_batch_shared(
    raw_in: &[u8],
    base_ts: i64,
    program_arcs: &[Arc<str>],
) -> Option<(usize, Vec<Identity>)> {
    let mut scratch = Vec::new();
    let mut out = Vec::new();
    let first_id =
        decode_v5_instance_batch_into(raw_in, base_ts, program_arcs, &mut scratch, &mut out, None)?;
    Some((first_id, out))
}

/// Appends the identities of an instance batch to `ids_out`; on `None` it is not changed.
pub(in crate::history) fn decode_v5_instance_batch_into(
    raw_in: &[u8],
    base_ts: i64,
    program_arcs: &[Arc<str>],
    scratch: &mut Vec<u8>,
    ids_out: &mut Vec<Identity>,
    expect_first_id: Option<usize>,
) -> Option<usize> {
    let (first_id, count, mut raw) = batch_entries(raw_in, scratch, expect_first_id)?;
    let orig_len = ids_out.len();
    ids_out.reserve(count);
    let mut prev_created = base_ts;
    let parse = (|| -> Option<()> {
        for _ in 0..count {
            let name_ref = get_uvar(&mut raw)?;
            let name: Arc<str> = if name_ref & 1 == 0 {
                let prog_id = usize::try_from(name_ref >> 1).ok()?;
                program_arcs.get(prog_id)?.clone()
            } else if name_ref == 1 {
                get_str(&mut raw, MAX_METADATA_BYTES)?.into()
            } else {
                return None;
            };
            let pid = u32::try_from(get_uvar(&mut raw)?).ok()?;
            let cre_code = get_uvar(&mut raw)?;
            let created = match cre_code & 3 {
                0 => {
                    let c = prev_created.checked_add(zigzag_decode(cre_code >> 2))?;
                    if c <= 0 {
                        return None;
                    }
                    prev_created = c;
                    c
                }
                1 => {
                    let c = zigzag_decode(cre_code >> 2);
                    if c > 0 {
                        return None;
                    }
                    c
                }
                2 if cre_code == 2 => {
                    let (b, r) = raw.split_at_checked(8)?;
                    raw = r;
                    let c = i64::from_le_bytes(b.try_into().ok()?);
                    if c <= 0 {
                        return None;
                    }
                    prev_created = c;
                    c
                }
                3 if cre_code == 3 => {
                    let (b, r) = raw.split_at_checked(8)?;
                    raw = r;
                    let c = i64::from_le_bytes(b.try_into().ok()?);
                    if c > 0 {
                        return None;
                    }
                    c
                }
                _ => return None,
            };
            ids_out.push(Identity { name, pid, created });
        }
        raw.is_empty().then_some(())
    })();
    if parse.is_none() {
        ids_out.truncate(orig_len);
        return None;
    }
    Some(first_id)
}
