//! ACPI Embedded Controller (EC) register definitions per ACPI Specification
//! §12.2–12.3.
//!
//! Pure protocol constants and status-register decoding for use with
//! open-source EC port transports such as PawnIO's `LpcACPIEC` module. Callers
//! accessing EC ports should hold [`super::locks::Bus::EmbeddedController`].

/// Standard ACPI EC command byte: Read Embedded Controller (`RD_EC`).
pub const CMD_READ: u8 = 0x80;
/// Standard ACPI EC command byte: Write Embedded Controller (`WR_EC`).
pub const CMD_WRITE: u8 = 0x81;
/// Standard ACPI EC command byte: Burst Enable (`BE_EC`).
pub const CMD_BURST_ENABLE: u8 = 0x82;
/// Standard ACPI EC command byte: Burst Disable (`BD_EC`).
pub const CMD_BURST_DISABLE: u8 = 0x83;
/// Standard ACPI EC command byte: Query Embedded Controller (`QR_EC`).
pub const CMD_QUERY: u8 = 0x84;

/// I/O port pair of an ACPI Embedded Controller.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ports {
    /// Command / status port (`EC_SC`).
    pub status: u16,
    /// Data port (`EC_DATA`).
    pub data: u16,
}

impl Ports {
    /// Primary ACPI Embedded Controller port pair (`0x66`/`0x62`).
    pub const STANDARD: Self = Self {
        status: 0x66,
        data: 0x62,
    };

    /// Secondary ACPI Embedded Controller port pair (`0x6C`/`0x68`).
    pub const SECONDARY: Self = Self {
        status: 0x6C,
        data: 0x68,
    };
}

/// Decoded ACPI Embedded Controller status register (`EC_SC`, ACPI Spec §12.2.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Status(pub u8);

impl Status {
    /// Bit 0 (`OBF`): output buffer full (data byte ready to read from `EC_DATA`).
    pub const fn output_full(self) -> bool {
        self.0 & (1 << 0) != 0
    }

    /// Bit 1 (`IBF`): input buffer full (host must wait before writing).
    pub const fn input_full(self) -> bool {
        self.0 & (1 << 1) != 0
    }

    /// Bit 3 (`CMD`): last write to the EC was a command byte rather than data.
    pub const fn last_was_command(self) -> bool {
        self.0 & (1 << 3) != 0
    }

    /// Bit 4 (`BURST`): EC is currently in burst mode.
    pub const fn burst(self) -> bool {
        self.0 & (1 << 4) != 0
    }

    /// Bit 5 (`SCI_EVT`): an SCI event is pending for `QR_EC`.
    pub const fn sci_event(self) -> bool {
        self.0 & (1 << 5) != 0
    }

    /// Bit 6 (`SMI_EVT`): an SMI event is pending.
    pub const fn smi_event(self) -> bool {
        self.0 & (1 << 6) != 0
    }

    /// True when the EC is ready to accept a host write (`IBF == 0`).
    pub const fn ready_to_write(self) -> bool {
        !self.input_full()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_bits_follow_acpi_ec_specification() {
        let ready = Status(0x01);
        assert!(ready.output_full());
        assert!(!ready.input_full());
        assert!(ready.ready_to_write());

        let busy = Status(0x02 | 0x10 | 0x20);
        assert!(!busy.output_full());
        assert!(busy.input_full());
        assert!(!busy.ready_to_write());
        assert!(busy.burst());
        assert!(busy.sci_event());
        assert!(!busy.smi_event());
        assert_eq!(
            Ports::STANDARD,
            Ports {
                status: 0x66,
                data: 0x62
            }
        );
    }
}
