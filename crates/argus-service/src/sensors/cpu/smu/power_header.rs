//! Header-only mobile SMU layouts. Byte offsets in amd-smu.json follow
//! SMUDebugTool's PowerLimitMap (float indices times four).
use super::{CpuSensors, Kind, Source, at, known_smu};
use serde::Deserialize;

// The foreground poller waits one second *after* the previous request.
// Allow the same 250 ms of slack as the SMU-to-MSR freshness check.
const MAX_ENERGY_INTERVAL_MS: u32 = 1_250;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct PowerHeader {
    ppt_limit: i32,
    ppt: i32,
    tdc_limit: i32,
    tdc: i32,
    edc_limit: i32,
    edc: i32,
}

impl PowerHeader {
    pub(super) fn bytes(&self) -> usize {
        let last = [
            self.ppt_limit,
            self.ppt,
            self.tdc_limit,
            self.tdc,
            self.edc_limit,
            self.edc,
        ]
        .into_iter()
        .max()
        .unwrap();
        (last as usize) + size_of::<f32>()
    }

    pub(super) fn valid(&self, table: &[f32]) -> bool {
        size_of_val(table) >= self.bytes()
            && [self.ppt_limit, self.tdc_limit, self.edc_limit]
                .into_iter()
                .any(|offset| at(table, offset, 1., 2000.).is_some())
    }

    pub(super) fn decode(&self, table: &[f32], frame: &mut CpuSensors) {
        if !self.valid(table) {
            return;
        }
        frame.metric(
            Kind::PptLimitWatts,
            at(table, self.ppt_limit, 1., 2000.),
            Source::Smu,
        );
        for (limit, value, limit_kind, value_kind) in [
            (self.tdc_limit, self.tdc, Kind::TdcLimitAmps, Kind::TdcAmps),
            (self.edc_limit, self.edc, Kind::EdcLimitAmps, Kind::EdcAmps),
        ] {
            if let Some(amps) = at(table, limit, 1., 2000.) {
                frame.metric(limit_kind, Some(amps), Source::Smu);
                frame.metric(value_kind, at(table, value, 0., 2000.), Source::Smu);
            }
        }
        known_smu::percentages(frame);
    }

    pub(super) fn confirm_ppt(&self, table: &[f32], frame: &mut CpuSensors) {
        // On earlier Strix revisions word 7 can be a zero APU-only value.
        // Check the named cell against an independent, short MSR interval.
        // Never substitute package power or an adjacent table's offset.
        if frame.value(Kind::PptLimitWatts).is_some()
            && matches!(frame.package_interval_ms, Some(1..=MAX_ENERGY_INTERVAL_MS))
            && let Some(package) = frame.package_watts.filter(|p| p.is_finite() && *p > 0.)
            && let Some(ppt) = at(table, self.ppt, 0., 2000.)
            && ppt > 0.
            && (ppt - package).abs() <= (package * 0.05).max(0.5)
        {
            frame.metric(Kind::PptWatts, Some(ppt), Source::Smu);
            known_smu::percentages(frame);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{CachedTable, Identity, Smu, decode, layout_for, table_bytes};
    use super::*;
    use std::time::{Duration, Instant};

    const VERSION: u32 = 0x5d000c;
    const HX470: Identity = Identity {
        intel: false,
        family: 0x1a,
        model: 0x24,
        thermal: 0,
    };

    #[test]
    fn hx470_matches_only_its_version_and_processor_and_reads_through_word_35() {
        let layout = layout_for(VERSION, HX470).unwrap();
        assert_eq!(table_bytes(VERSION), Some(0xd68));
        assert_eq!(layout.sample_cells(), 18);
        assert!(layout_for(VERSION + 1, HX470).is_err());
        for cpu in [
            Identity {
                intel: true,
                ..HX470
            },
            Identity {
                family: 0x19,
                ..HX470
            },
            Identity {
                model: 0x20,
                ..HX470
            },
            Identity {
                model: 0x25,
                ..HX470
            },
        ] {
            assert!(layout_for(VERSION, cpu).is_err());
        }
        let previous = layout_for(VERSION - 1, HX470).unwrap();
        assert!(previous.power_header.is_none());
        assert_eq!(previous.sample_cells(), 3412_usize.div_ceil(8));
    }

    #[test]
    fn hx470_power_header_uses_the_reported_limit_for_each_sample() {
        let layout = layout_for(VERSION, HX470).unwrap();
        for (limit, watts, tdc, edc, interval, percentages) in [
            // Synthetic words reproducing the ratios in #1073's screenshots.
            (70., 15.648, 9.648, 92., 1016, [22.4, 13.8, 65.7]),
            (70., 70.023, 61.271, 75.5, 1250, [100., 87.5, 53.9]),
            // The author specified 65 W. Exercise the same current readings
            // with a different PPT limit, leaving both current limits intact.
            (65., 15.648, 9.648, 92., 1016, [24.1, 13.8, 65.7]),
        ] {
            let mut table = vec![0.; layout.sample_cells() * 2];
            for (word, value) in [
                (2, limit),
                (7, watts),
                (14, 70.),
                (15, tdc),
                (30, 140.),
                (35, edc),
            ] {
                table[word] = value;
            }
            let mut frame = CpuSensors {
                package_watts: Some(watts + 0.1),
                package_interval_ms: Some(interval),
                smu_table_version: Some(VERSION),
                ..Default::default()
            };
            decode(layout, &table, &mut frame, &[]);
            assert_eq!(frame.value(Kind::PptWatts), None);
            let at = Instant::now();
            let smu = Smu {
                version: Some(VERSION),
                cached: Some(CachedTable {
                    at,
                    layout,
                    values: table,
                }),
                ..Default::default()
            };
            smu.confirm_ppt(&mut frame, at);
            for (kind, expected) in [
                (Kind::PptLimitWatts, limit),
                (Kind::PptWatts, watts),
                (Kind::TdcLimitAmps, 70.),
                (Kind::TdcAmps, tdc),
                (Kind::EdcLimitAmps, 140.),
                (Kind::EdcAmps, edc),
            ] {
                assert_eq!(frame.value(kind), Some(expected));
            }
            for (kind, expected) in [Kind::PptPercent, Kind::TdcPercent, Kind::EdcPercent]
                .into_iter()
                .zip(percentages)
            {
                assert!((frame.value(kind).unwrap() - expected).abs() < 0.06);
            }
            assert_eq!(frame.metrics.len(), 9);
        }
    }

    #[test]
    fn corrupt_missing_or_stale_cells_never_become_power_readings() {
        let layout = layout_for(VERSION, HX470).unwrap();
        let header = layout.power_header.as_ref().unwrap();
        let mut table = [0.; 36];
        assert!(!header.valid(&table));
        table[2] = 70.;
        table[3] = 15.;
        table[7] = 15.;
        table[14] = f32::NAN;
        table[15] = 22.;
        table[30] = 140.;
        table[35] = f32::INFINITY;
        assert!(!header.valid(&table[..35]));
        let at = Instant::now();
        let mut smu = Smu {
            version: Some(VERSION),
            cached: Some(CachedTable {
                at,
                layout,
                values: table.to_vec(),
            }),
            ..Default::default()
        };
        let mut frame = CpuSensors {
            package_watts: Some(15.),
            package_interval_ms: Some(500),
            ..Default::default()
        };
        assert!(smu.apply_cached(&mut frame, &[]));
        smu.confirm_ppt(&mut frame, at + Duration::from_millis(1));
        assert_eq!(frame.value(Kind::PptWatts), None);
        assert_eq!(frame.value(Kind::TdcAmps), None);
        assert_eq!(frame.value(Kind::EdcLimitAmps), Some(140.));
        assert_eq!(frame.value(Kind::EdcPercent), None);
        let stale = at - Duration::from_millis(251);
        smu.cached.as_mut().unwrap().at = stale;
        smu.confirm_ppt(&mut frame, stale);
        assert_eq!(frame.value(Kind::PptWatts), None);
        for (word, reference, interval) in [
            (0., Some(0.1), Some(500)),
            (65., Some(15.), Some(500)),
            (f32::NAN, Some(15.), Some(500)),
            (15., None, Some(500)),
            (15., Some(15.), None),
            (15., Some(15.), Some(0)),
            (15., Some(15.), Some(1251)),
        ] {
            table[7] = word;
            frame.package_watts = reference;
            frame.package_interval_ms = interval;
            header.confirm_ppt(&table, &mut frame);
            assert_eq!(frame.value(Kind::PptWatts), None);
            assert_eq!(frame.value(Kind::PptPercent), None);
        }
        smu.version = Some(VERSION + 1);
        assert!(!smu.apply_cached(&mut frame, &[]));
    }
}
