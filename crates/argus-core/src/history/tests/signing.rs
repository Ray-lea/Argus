//! End-to-end signing: a chunk whose signature packet no longer matches its
//! body is flagged as untrusted through both the full scan and the `.idx`
//! checkpoint path, and the flagged span reaches the series output.

use super::*;

const DAY: i64 = 20_761;

/// Recomputes the CRC-32C of the packet at `pos` after its payload was edited.
fn fix_crc(bytes: &mut [u8], pos: usize, total: usize, crc_len: usize) {
    let crc_at = pos + total - crc_len;
    let crc = crate::history::quant::crc32c(&bytes[pos..crc_at]);
    bytes[crc_at..crc_at + crc_len].copy_from_slice(&crc.to_le_bytes()[..crc_len]);
}

/// Flips a byte in the first signature packet's stored hash so it disagrees
/// with the chunk body while keeping the packet framing intact.
fn tamper_first_signature(path: &Path) {
    let mut bytes = fs::read(path).unwrap();
    let mut pos = 5usize;
    loop {
        let (tag, payload_len, total) = {
            let (tag, p, total) = v5::next_v5_packet(&bytes[pos..]).expect("valid packet");
            (tag, p.len(), total)
        };
        let crc_len = if tag == v5::V5_STD_DELTA { 2 } else { 4 };
        let hdr_len = total - payload_len - crc_len;
        if tag == crate::history::signing::V5_CHUNK_SIGNATURE {
            let payload_start = pos + hdr_len;
            // Flip the first byte of the stored body hash (payload offset 96).
            bytes[payload_start + 96] ^= 0xff;
            fix_crc(&mut bytes, pos, total, crc_len);
            fs::write(path, bytes).unwrap();
            return;
        }
        pos += total;
    }
}

#[test]
fn edited_chunk_is_untrusted_in_full_scan_and_checkpoint_load() {
    let dir = temp_dir("signing-e2e");
    let base = DAY * DAY_MS + 60_000;
    let frames = 300i64;
    {
        let mut rec = HistoryRecorder::new(dir.clone());
        for f in 0..frames {
            let procs: Vec<_> = (0..8u32)
                .map(|k| {
                    proc(
                        100 + k,
                        &format!("Contoso{k}.exe"),
                        1.0 + k as f32,
                        (1 + u64::from(k)) << 20,
                    )
                })
                .collect();
            rec.record(&snapshot(base + f * FRAME_MS, 10.0 + (f % 5) as f32, procs));
        }
        rec.stop(false);
    }
    let path = day_path(&dir, DAY);
    let bytes = fs::read(&path).unwrap();
    let idx_len = fs::metadata(path.with_extension("idx")).unwrap().len();
    assert!(idx_len > 5, ".idx must hold committed blocks");

    // Baseline: clean chunks verify and yield no untrusted span, whether read
    // by a full scan or from the checkpoints.
    let mut clean = Index {
        day: DAY,
        version: VERSION,
        valid: 5,
        ..Default::default()
    };
    clean.scan_v5(&bytes[5..], u64::MAX, None);
    assert!(clean.untrusted_ranges(DAY).is_empty());
    let mut clean_cp = Index {
        day: DAY,
        version: VERSION,
        valid: 5,
        ..Default::default()
    };
    clean_cp.load_v5_checkpoints(&path, bytes.len() as u64);
    assert_eq!(clean_cp.valid, bytes.len());
    assert!(clean_cp.untrusted_ranges(DAY).is_empty());

    // Edit the first chunk's signature; the chunk body no longer matches.
    tamper_first_signature(&path);

    let tampered = fs::read(&path).unwrap();
    let mut full = Index {
        day: DAY,
        version: VERSION,
        valid: 5,
        ..Default::default()
    };
    full.scan_v5(&tampered[5..], u64::MAX, None);
    let full_ranges = full.untrusted_ranges(DAY);
    assert!(
        full_ranges.first().is_some_and(|&(from, _)| from == base),
        "the edited chunk must be flagged from its start: {full_ranges:?}"
    );

    // A scan resuming mid-file (e.g. the incremental tail after a checkpoint
    // prefix) must convert offsets with the slice's own base, not the file
    // header size.
    let slice_base = full.v5_chunks[0].hist_offset as usize;
    let mut tail = Index {
        day: DAY,
        version: VERSION,
        valid: slice_base,
        ..Default::default()
    };
    tail.scan_v5(&tampered[slice_base..], u64::MAX, None);
    assert_eq!(
        tail.v5_chunks.first().map(|c| c.attestation),
        Some(crate::history::signing::ChunkAttestation::Untrusted),
        "mid-file slice scan must still verify the chunk signature"
    );

    // The checkpoint path rebuilds descriptors from `.idx` but must still
    // verify each chunk against its `.hist` signature packet.
    let mut cp = Index {
        day: DAY,
        version: VERSION,
        valid: 5,
        ..Default::default()
    };
    cp.load_v5_checkpoints(&path, tampered.len() as u64);
    assert_eq!(cp.valid, tampered.len());
    assert_eq!(
        cp.untrusted_ranges(DAY),
        full_ranges,
        "checkpoint load must flag the same span as the full scan"
    );

    // The series output carries the span to the view model.
    forget(&dir);
    let from = base;
    let to = base + frames * FRAME_MS;
    let keys: Vec<String> = channels(&dir, from, to)
        .into_iter()
        .map(|c| c.key)
        .collect();
    let out = series(&dir, from, to, FRAME_MS, from, &keys);
    assert_eq!(
        out.untrusted, full_ranges,
        "series must expose the untrusted span"
    );

    // Merging the tampered v5 day into v6 must carry the untrusted span over:
    // v6 has no chunk descriptors or signatures left to re-check.
    minute::merge(&dir, DAY, 20).expect("merge_day_v6 must succeed");
    assert!(
        fs::read(&path).unwrap().starts_with(b"ARGH\x06"),
        "day file must be merged to v6"
    );
    forget(&dir);
    let merged = series(&dir, from, to, FRAME_MS, from, &keys);
    assert_eq!(
        merged.untrusted, full_ranges,
        "merged v6 day must keep the untrusted span"
    );
}
