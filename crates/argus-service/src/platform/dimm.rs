//! JEDEC memory module temperature decoders: DDR4 TSOD (JC42.4 / TSE2004av)
//! and DDR5 SPD5118 hub thermal sensor (JESD300-5).
//!
//! All functions are pure decoders of raw SMBus/I2C register values read
//! through PawnIO's `SmbusI801` and `SmbusPIIX4` modules.

/// Standard 7-bit SMBus base address for DDR4 TSOD sensors (`0x18..=0x1F`).
pub const DDR4_TSOD_ADDR_BASE: u8 = 0x18;
/// Standard 7-bit SMBus base address for DDR5 SPD5118 hubs (`0x50..=0x57`).
pub const DDR5_SPD5118_ADDR_BASE: u8 = 0x50;

/// DDR4 JC42.4 ambient temperature register index.
pub const DDR4_TSOD_REG_TEMP: u8 = 0x05;
/// DDR5 SPD5118 MR49 (temperature LSB) and MR50 (temperature MSB) registers.
pub const DDR5_SPD5118_REG_TEMP_LSB: u8 = 0x31;
pub const DDR5_SPD5118_REG_TEMP_MSB: u8 = 0x32;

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
    (-40.0..=150.0).contains(&celsius).then_some(Ddr4Thermal {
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
}
