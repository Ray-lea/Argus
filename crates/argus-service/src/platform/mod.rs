//! Public hardware protocol decoders, standard Windows firmware-table readers,
//! and cross-monitor bus synchronization locks.
//!
//! Everything in this module implements published hardware specifications and
//! standard Windows APIs with no dependency on any third-party or proprietary
//! kernel driver:
//!
//! - [`acpi`]: ACPI Specification `NameSeg` path normalization, Microsoft WDK
//!   `ACPI_EVAL_OUTPUT_BUFFER` parser, `ACPI_HAL\PNP0C08` PDO discovery, and
//!   unprivileged `GetSystemFirmwareTable('ACPI', ...)` `MCFG` / `FACP` readers.
//! - [`dimm`]: JEDEC DDR4 TSOD (JC42.4), DDR5 SPD5118 thermal (JESD300-5), and
//!   DDR5 PMIC5000/5100 power/current/voltage (JESD301-1) decoders.
//! - [`ec`]: ACPI Specification §12 Embedded Controller port and status definitions.
//! - [`locks`]: RAII guards for community-standard global hardware bus mutexes.
//! - [`pcie`]: PCIe Base Specification configuration-space decoders (standard
//!   capabilities, negotiated link speed/width, AER error status, Resizable BAR,
//!   L1 PM Substates, and VSEC/DVSEC headers).
//! - [`tpmi`]: Intel TPMI PM Feature Structure (PFS) parser, Intel SDM
//!   Architectural Performance Limit Reasons (`0x64F`/`0x650`/`0x690`) decoder,
//!   and Intel PCH `PWRMBASE` thermal register decoder.

pub mod acpi;
pub mod dimm;
pub mod ec;
pub mod locks;
pub mod pcie;
pub mod tpmi;
