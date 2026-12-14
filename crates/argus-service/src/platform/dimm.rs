//! JEDEC memory module telemetry decoders: DDR4 TSOD (JC42.4 / TSE2004av),
//! DDR5 SPD5118 hub thermal sensor (JESD300-5), and DDR5 PMIC5000/5100 rail
//! power/current registers (JESD301-1).
//!
//! All functions are pure decoders of raw SMBus/I2C register values, ready to
//! pair with open-source SMBus transports such as PawnIO's `SmbusI801` and
//! `SmbusPIIX4` modules.

/// Standard 7-bit SMBus base address for DDR4 TSOD sensors (`0x18..=0x1F`).
pub const DDR4_TSOD_ADDR_BASE: u8 = 0x18;
/// Standard 7-bit SMBus base address for DDR5 SPD5118 hubs (`0x50..=0x57`).
pub const DDR5_SPD5118_ADDR_BASE: u8 = 0x50;
/// Standard 7-bit SMBus base address for DDR5 PMIC5000/5100 (`0x48..=0x4F`).
pub const DDR5_PMIC_ADDR_BASE: u8 = 0x48;

/// DDR4 JC42.4 ambient temperature register index.
pub const DDR4_TSOD_REG_TEMP: u8 = 0x05;
/// DDR5 SPD5118 MR49 (temperature LSB) and MR50 (temperature MSB) registers.
pub const DDR5_SPD5118_REG_TEMP_LSB: u8 = 0x31;
pub const DDR5_SPD5118_REG_TEMP_MSB: u8 = 0x32;

/// DDR5 PMIC5000/5100 telemetry register offsets (JESD301-1).
pub const DDR5_PMIC_REG_SWA_CURRENT: u8 = 0x0C;
pub const DDR5_PMIC_REG_SWB_CURRENT: u8 = 0x0D;
pub const DDR5_PMIC_REG_SWC_CURRENT: u8 = 0x0E;
pub const DDR5_PMIC_REG_TOTAL_POWER: u8 = 0x0C;
pub const DDR5_PMIC_REG_ADC_VALUE: u8 = 0x31;

/// Decoded DDR4 JC42.4 / TSE2004av temperature reading and thermal trip flags.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ddr4Thermal {
    /// Temperature in degrees Celsius (`0.0625 °C` resolution).
    pub celsius: f32,
    /// Bit 15: temperature is at or above `T_crit`.
    pub above_critical: bool,
    /// Bit 14: temperature is above `T_upper`.
    pub above_upper: bool,
    /// Bit 13: temperature is below `T_lower`.
    pub below_lower: bool,
}

/// Decodes the big-endian 16-bit ambient temperature register (`0x05`) of a
/// JEDEC JC42.4 / TSE2004av DDR4 DIMM thermal sensor.
///
/// Pass the value in logical register order (`(msb << 8) | lsb` where `msb` is
/// the first byte returned on SMBus).
pub fn decode_ddr4_tsod(be_register: u16) -> Option<Ddr4Thermal> {
    if be_register == 0xFFFF {
        return None;
    }
    let above_critical = be_register & (1 << 15) != 0;
    let above_upper = be_register & (1 << 14) != 0;
    let below_lower = be_register & (1 << 13) != 0;
    // Bits 12..=0 are a 13-bit two's-complement signed fixed-point number in 1/16 °C.
    let raw_signed = ((be_register as i16) << 3) >> 3;
    let celsius = f32::from(raw_signed) * 0.0625;
    (-40.0..=150.0)
        .contains(&celsius)
        .then_some(Ddr4Thermal {
            celsius,
            above_critical,
            above_upper,
            below_lower,
        })
}

/// Decodes a JEDEC JESD300-5 DDR5 SPD5118 hub temperature from MR49 (`lsb`)
/// and MR50 (`msb`) in `0.25 °C` steps.
///
/// SPD5118 stores a signed 11-bit value in bits `12..=2` (`bit 12` = sign,
/// bits `11..=4` = integer °C, bits `3..=2` = `0.25 °C` fraction; bits `1..=0`
/// are reserved).
pub fn decode_ddr5_spd5118_temp(lsb: u8, msb: u8) -> Option<f32> {
    if lsb == 0xFF && msb == 0xFF {
        return None;
    }
    let word = u16::from_le_bytes([lsb, msb]);
    let signed_quarters = (((word as i16) << 3) >> 5) as f32;
    let celsius = signed_quarters * 0.25;
    (-40.0..=150.0).contains(&celsius).then_some(celsius)
}

/// Decodes a JEDEC JESD301-1 DDR5 PMIC5000/5100 rail power or total power
/// register (`125 mW` per LSB) into watts.
pub fn decode_ddr5_pmic_power_watts(raw: u8) -> f32 {
    f32::from(raw) * 0.125
}

/// Decodes a JEDEC JESD301-1 DDR5 PMIC5000/5100 rail current register
/// (`125 mA` per LSB) into amperes.
pub fn decode_ddr5_pmic_current_amps(raw: u8) -> f32 {
    f32::from(raw) * 0.125
}

/// Decodes a JEDEC JESD301-1 DDR5 PMIC5000/5100 ADC voltage reading (`R31`).
///
/// Standard rail outputs (`SWA`/`SWB`/`SWC` = VDD/VDDQ/VPP) use `15 mV/LSB`,
/// whereas `VIN_BULK` (`5 V` supply) uses `70 mV/LSB`.
pub fn decode_ddr5_pmic_adc_volts(raw: u8, vin_bulk: bool) -> f32 {
    let step_mv = if vin_bulk { 70.0 } else { 15.0 };
    f32::from(raw) * step_mv / 1000.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ddr4_tsod_decodes_positive_negative_fractional_and_trip_flags() {
        // +42.5 C = 680 * 0.0625 = 0x02A8, with T_upper set (bit 14).
        let warm = decode_ddr4_tsod(0x42A8).unwrap();
        assert!((warm.celsius - 42.5).abs() < 1e-6);
        assert!(warm.above_upper);
        assert!(!warm.above_critical);

        // -10.25 C = -164 * 0.0625 -> 13-bit two's complement = 0x1F5C.
        let cold = decode_ddr4_tsod(0x1F5C).unwrap();
        assert!((cold.celsius - (-10.25)).abs() < 1e-6);
        assert!(!cold.above_upper);

        // Unpopulated SMBus slot reads 0xFFFF.
        assert_eq!(decode_ddr4_tsod(0xFFFF), None);
    }

    #[test]
    fn ddr5_spd5118_decodes_quarter_degree_positive_and_negative_temperatures() {
        // +45.75 C = 183 quarters -> shifted left by 2 = 732 = 0x02DC (lsb=0xDC, msb=0x02).
        let warm = decode_ddr5_spd5118_temp(0xDC, 0x02).unwrap();
        assert!((warm - 45.75).abs() < 1e-6);

        // -5.5 C = -22 quarters -> 11-bit two's complement 0x7EA << 2 = 0x1FA8 (lsb=0xA8, msb=0x1F).
        let cold = decode_ddr5_spd5118_temp(0xA8, 0x1F).unwrap();
        assert!((cold - (-5.5)).abs() < 1e-6);

        assert_eq!(decode_ddr5_spd5118_temp(0xFF, 0xFF), None);
    }

    #[test]
    fn ddr5_pmic_decodes_power_current_and_adc_voltages() {
        assert!((decode_ddr5_pmic_power_watts(24) - 3.0).abs() < 1e-6);
        assert!((decode_ddr5_pmic_current_amps(16) - 2.0).abs() < 1e-6);
        // 1.110 V rail = 74 * 15 mV; 5.04 V VIN_BULK = 72 * 70 mV.
        assert!((decode_ddr5_pmic_adc_volts(74, false) - 1.11).abs() < 1e-6);
        assert!((decode_ddr5_pmic_adc_volts(72, true) - 5.04).abs() < 1e-6);
    }
}
