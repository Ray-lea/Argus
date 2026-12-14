//! The value and packet codecs of the day files: sidecars begin with their magic, the delta
//! codecs give back extreme readings bit for bit, lossless floats read non-finite values back
//! as zero, and instance batches keep creation times near the limits of `i64`.

use super::*;
use crate::history::quant::{
    FrameUnitKind, UnitKind, canonicalize, canonicalize_frame, get_channel_delta,
    get_frame_channel_delta, get_lossless_f64, put_channel_delta, put_frame_channel_delta,
    put_lossless_f64,
};

/// Midnight at the start of a day the instance batches are written for.
const DAY_START: i64 = 20_740 * DAY_MS;

#[test]
fn sidecar_files_begin_with_their_magic() {
    assert_eq!(v5::V5_IDX_MAGIC, b"ARGI\x01");
    assert_eq!(v5::V5_ROLL_MAGIC, b"ARGR\x01");
    assert_eq!(v5::V5_TAIL_MAGIC, b"ARGT\x01");
}

#[test]
fn extreme_readings_round_trip_through_the_delta_codecs() {
    let units = [
        "bytes",
        "bytesPerSecond",
        "percent",
        "celsius",
        "watts",
        "milliwatts",
        "volts",
        "megahertz",
        "rpm",
        "count",
        "milliseconds",
        "custom",
    ];
    let seq = [
        0.0,
        f64::from(f32::MAX),
        -f64::from(f32::MAX),
        1e30,
        (1u64 << 63) as f64,
        42.5,
    ];
    for unit in units {
        let kind = UnitKind::of(unit);
        let fkind = FrameUnitKind::of_channel(unit, "ch");
        let mut buf = Vec::new();
        let mut fbuf = Vec::new();
        let mut prev = f64::NAN;
        let mut fprev = f64::NAN;
        let mut expected = Vec::new();
        let mut fexpected = Vec::new();
        for &v in &seq {
            let c = canonicalize(kind, v);
            put_channel_delta(&mut buf, kind, c, prev);
            prev = c;
            expected.push(c);

            let fc = canonicalize_frame(fkind, v);
            put_frame_channel_delta(&mut fbuf, fkind, fc, fprev);
            fprev = fc;
            fexpected.push(fc);
        }
        let mut r = buf.as_slice();
        let mut dp = f64::NAN;
        for exp in expected {
            let got = get_channel_delta(&mut r, kind, dp).unwrap();
            assert_eq!(got.to_bits(), exp.to_bits(), "UnitKind {unit} desynced");
            dp = got;
        }
        assert!(r.is_empty(), "trailing unread bytes in UnitKind {unit}");

        let mut fr = fbuf.as_slice();
        let mut fdp = f64::NAN;
        for exp in fexpected {
            let got = get_frame_channel_delta(&mut fr, fkind, fdp).unwrap();
            assert_eq!(
                got.to_bits(),
                exp.to_bits(),
                "FrameUnitKind {unit} desynced"
            );
            fdp = got;
        }
        assert!(
            fr.is_empty(),
            "trailing unread bytes in FrameUnitKind {unit}"
        );
    }
}

#[test]
fn non_finite_lossless_floats_read_back_as_zero() {
    let mut buf = Vec::new();
    for special in [
        0.0,
        -0.0,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NAN,
        123.456,
    ] {
        put_lossless_f64(&mut buf, special);
    }
    let mut slice = buf.as_slice();
    for special in [
        0.0,
        -0.0,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NAN,
        123.456,
    ] {
        let got = get_lossless_f64(&mut slice).unwrap();
        if special.is_finite() {
            assert_eq!(got, special);
        } else {
            assert_eq!(got, 0.0);
        }
    }
    assert!(slice.is_empty());
}

#[test]
fn instance_batches_keep_creation_times_near_the_limits_of_i64() {
    let extreme_ids = [
        Identity {
            name: "high_pos.exe".into(),
            pid: 101,
            created: i64::MAX - 19,
        },
        Identity {
            name: "high_neg.exe".into(),
            pid: 102,
            created: i64::MIN + 19,
        },
    ];
    let items: Vec<(&Identity, Option<u32>)> = extreme_ids.iter().map(|id| (id, None)).collect();
    let mut pkt = Vec::new();
    v5::write_v5_instance_batches(&mut pkt, 0, DAY_START, &items);
    let mut slice = pkt.as_slice();
    let mut decoded_ids = Vec::new();
    while let Some((tag, payload, total)) = v5::next_v5_packet(slice) {
        assert_eq!(tag, v5::V5_INSTANCE);
        let (_, batch) = v5::decode_v5_instance_batch_shared(payload, DAY_START, &[]).unwrap();
        decoded_ids.extend(batch);
        slice = &slice[total..];
    }
    assert_eq!(decoded_ids[0].created, i64::MAX - 19);
    assert_eq!(decoded_ids[1].created, i64::MIN + 19);
}
