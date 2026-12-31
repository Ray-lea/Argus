//! CPU power calibration for firmware that reports a fraction of the real
//! power draw ("power spoofing"): measured processor power readings times a
//! user-chosen factor. Configured limits and readings from other sources
//! (discrete graphics cards, the battery) stay as sampled.

use super::{CpuMetricKind, GpuPowerSource, Hardware};

/// Multiplies the measured CPU power readings in `hardware` by `factor`.
///
/// The readings are the processor power domains (`Hardware::power`), the
/// kernel sensors' package, rail, domain and per-core watts, and an
/// integrated GPU's board power when it comes from the processor's own power
/// interface (RAPL). The PPT usage percentage, which the service derives from
/// the uncalibrated PPT watts and limit, scales with the watts so the three
/// agree. Limits (PL1, PL2, TDP, the PPT limits and GPU power caps) and the
/// percentages of current limits (TDC, EDC) keep their values. A factor of
/// one, or one that is not a positive finite number, changes nothing.
pub fn calibrate_cpu_power(hardware: &mut Hardware, factor: f32) {
    if factor == 1.0 || !factor.is_finite() || factor <= 0.0 {
        return;
    }
    fn scale(reading: &mut Option<f32>, factor: f32) {
        if let Some(watts) = reading.as_mut() {
            *watts *= factor;
        }
    }
    scale(&mut hardware.power.package, factor);
    scale(&mut hardware.power.cores, factor);
    scale(&mut hardware.power.graphics, factor);
    scale(&mut hardware.power.memory, factor);
    for gpu in &mut hardware.gpus {
        if matches!(
            gpu.power_source,
            Some(GpuPowerSource::Rapl | GpuPowerSource::RaplMsr)
        ) {
            scale(&mut gpu.board_power, factor);
        }
    }
    let Some(sensors) = hardware.cpu_sensors.as_mut() else {
        return;
    };
    scale(&mut sensors.package_watts, factor);
    for metric in &mut sensors.metrics {
        // PPT usage is derived from the uncalibrated PPT watts and the limit,
        // so it scales with the watts to keep the three consistent.
        if metric.kind.is_measured_power() || metric.kind == CpuMetricKind::PptPercent {
            metric.value *= factor;
        }
    }
    for core in &mut sensors.cores {
        scale(&mut core.watts, factor);
    }
}

#[cfg(test)]
mod tests {
    use super::super::{
        CpuCoreSensors, CpuMetric, CpuMetricKind, CpuPower, CpuSensors, GpuPowerSource, GpuStats,
        Hardware,
    };
    use super::calibrate_cpu_power;

    fn reading(kind: CpuMetricKind, value: f32) -> CpuMetric {
        CpuMetric {
            kind,
            value,
            ..CpuMetric::default()
        }
    }

    fn hardware() -> Hardware {
        let integrated = GpuStats {
            board_power: Some(3.0),
            power_source: Some(GpuPowerSource::Rapl),
            ..GpuStats::default()
        };
        let discrete = GpuStats {
            board_power: Some(60.0),
            board_power_limit: Some(115.0),
            power_source: Some(GpuPowerSource::Nvml),
            ..GpuStats::default()
        };
        let sensors = CpuSensors {
            package_watts: Some(28.0),
            metrics: vec![
                reading(CpuMetricKind::CoreRailWatts, 15.0),
                reading(CpuMetricKind::GraphicsWatts, 4.0),
                reading(CpuMetricKind::PptWatts, 50.0),
                reading(CpuMetricKind::PptFastWatts, 70.0),
                reading(CpuMetricKind::PptPercent, 40.0),
                reading(CpuMetricKind::TdcPercent, 20.0),
                reading(CpuMetricKind::EdcPercent, 30.0),
                reading(CpuMetricKind::Pl1Watts, 45.0),
                reading(CpuMetricKind::Pl2Watts, 65.0),
                reading(CpuMetricKind::TdpWatts, 45.0),
                reading(CpuMetricKind::PptLimitWatts, 65.0),
                reading(CpuMetricKind::PptFastLimitWatts, 90.0),
            ],
            cores: vec![
                CpuCoreSensors {
                    watts: Some(1.5),
                    ..Default::default()
                },
                CpuCoreSensors {
                    watts: None,
                    ..Default::default()
                },
            ],
            ..CpuSensors::default()
        };
        Hardware {
            power: CpuPower {
                package: Some(30.0),
                cores: Some(20.0),
                graphics: Some(5.0),
                memory: Some(2.0),
            },
            cpu_sensors: Some(sensors),
            gpus: vec![integrated, discrete],
            ..Hardware::default()
        }
    }

    #[test]
    fn measured_power_is_scaled_and_limits_keep_their_values() {
        let mut hw = hardware();
        calibrate_cpu_power(&mut hw, 2.0);
        assert_eq!(hw.power.package, Some(60.0));
        assert_eq!(hw.power.cores, Some(40.0));
        assert_eq!(hw.power.graphics, Some(10.0));
        assert_eq!(hw.power.memory, Some(4.0));
        let sensors = hw.cpu_sensors.as_ref().unwrap();
        assert_eq!(sensors.package_watts, Some(56.0));
        let value = |kind| {
            sensors
                .metrics
                .iter()
                .find(|m| m.kind == kind)
                .map(|m| m.value)
        };
        assert_eq!(value(CpuMetricKind::CoreRailWatts), Some(30.0));
        assert_eq!(value(CpuMetricKind::GraphicsWatts), Some(8.0));
        assert_eq!(value(CpuMetricKind::PptWatts), Some(100.0));
        assert_eq!(value(CpuMetricKind::PptFastWatts), Some(140.0));
        // Usage of the (uncalibrated) limit scales with the watts it is
        // derived from; current-limit usage does not.
        assert_eq!(value(CpuMetricKind::PptPercent), Some(80.0));
        assert_eq!(value(CpuMetricKind::TdcPercent), Some(20.0));
        assert_eq!(value(CpuMetricKind::EdcPercent), Some(30.0));
        assert_eq!(value(CpuMetricKind::Pl1Watts), Some(45.0));
        assert_eq!(value(CpuMetricKind::Pl2Watts), Some(65.0));
        assert_eq!(value(CpuMetricKind::TdpWatts), Some(45.0));
        assert_eq!(value(CpuMetricKind::PptLimitWatts), Some(65.0));
        assert_eq!(value(CpuMetricKind::PptFastLimitWatts), Some(90.0));
        assert_eq!(sensors.cores[0].watts, Some(3.0));
        assert_eq!(sensors.cores[1].watts, None);
        // The integrated GPU's power is the processor's reading; the
        // discrete card's comes from its own driver and is left alone.
        assert_eq!(hw.gpus[0].board_power, Some(6.0));
        assert_eq!(hw.gpus[1].board_power, Some(60.0));
        assert_eq!(hw.gpus[1].board_power_limit, Some(115.0));
    }

    #[test]
    fn a_factor_of_one_or_an_unusable_one_changes_nothing() {
        for factor in [1.0, 0.0, -2.0, f32::NAN, f32::INFINITY] {
            let mut hw = hardware();
            calibrate_cpu_power(&mut hw, factor);
            assert_eq!(hw.power.package, Some(30.0));
            assert_eq!(hw.power.cores, Some(20.0));
            assert_eq!(hw.power.graphics, Some(5.0));
            assert_eq!(hw.power.memory, Some(2.0));
            let sensors = hw.cpu_sensors.as_ref().unwrap();
            assert_eq!(sensors.package_watts, Some(28.0));
            assert_eq!(sensors.metrics[0].value, 15.0);
            assert_eq!(sensors.cores[0].watts, Some(1.5));
            assert_eq!(hw.gpus[0].board_power, Some(3.0));
        }
    }
}
