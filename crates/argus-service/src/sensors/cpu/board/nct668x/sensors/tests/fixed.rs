use super::*;

fn unlisted() -> Ec {
    let mut io = Ec::new(0x1631);
    // Deliberately not in the slots used by the MSI profiles. Include
    // external VINs, a thermistor and an invalid source on either side.
    io.data[0x1a0..=0x1a5].copy_from_slice(&[0xe4, 0xe6, 0x09, 0x60, 0xff, 0xb1]);
    io.data[0x1b5] = 0xe1;
    io.data[0x1bf] = 0x62;
    io.data[0x100] = 201;
    io.data[0x106] = 210;
    io.data[0x10a..=0x10b].copy_from_slice(&[44, 0x80]);
    io.data[0x12a] = 211;
    io.data[0x13e] = 209;
    io
}

#[test]
fn unique_internal_inputs_work_without_a_board_entry_or_a_fan() {
    let io = unlisted();
    let profile = io.probe(0xd441, "ASRock", "Contoso");
    assert!(profile.missing_fans().is_some());
    assert!(!profile.has_wiring());
    io.reads.borrow_mut().clear();
    let result = profile.read(&io).unwrap();
    assert_eq!(result.metrics.len(), 5);
    check(
        &result.metrics,
        [
            None,
            None,
            Some(3.36),
            Some(3.376),
            Some(3.216),
            None,
            None,
            Some(44.5),
        ],
    );
    assert_eq!(value(&result.metrics, Kind::AvsbVolts), Some(3.344));
    // Only five selectors are checked again, with four voltage bytes and
    // one temperature word. No external input, no tachometer and no rescan.
    assert_eq!(
        *io.reads.borrow(),
        [
            0x602, 0x603, 0x1a3, 0x106, 0x1b5, 0x12a, 0x1bf, 0x13e, 0x1a0, 0x100, 0x1a5, 0x10a,
            0x10b,
        ]
    );
}

#[test]
fn changed_sources_duplicates_and_sentinels_never_become_rails() {
    let mut io = unlisted();
    io.data[0x1a8..=0x1a9].copy_from_slice(&[0xe0, 0x60]);
    let profile = io.probe(0xd441, "ASRock", "Contoso");
    io.reads.borrow_mut().clear();
    io.data[0x1b5] = 0xe7;
    io.data[0x100] = 0xff;
    io.data[0x13e] = 0;
    io.data[0x10a] = 0xff;
    assert!(profile.read(&io).unwrap().metrics.is_empty());
    assert!(
        !io.reads
            .borrow()
            .iter()
            .any(|r| matches!(r, 0x106 | 0x110 | 0x112 | 0x12a))
    );
}

#[test]
fn an_incomplete_source_scan_does_not_affect_known_tachometers() {
    let mut io = unlisted();
    io.data[0x1c0] = 0x81;
    io.data[0x140..=0x141].copy_from_slice(&912u16.to_be_bytes());
    io.fail = Some(0x1bf);
    let chip = io.probe(0xd441, "ASRock", "Contoso");
    let result = chip.read(&io).unwrap();
    assert!(result.metrics.is_empty());
    assert_eq!(result.fans[0], Some(912.));
}
