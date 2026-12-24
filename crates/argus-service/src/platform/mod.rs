//! Public hardware protocol decoders and cross-monitor bus locks, independent
//! of the transport that reads the registers:
//!
//! - [`dimm`]: JEDEC DDR4 TSOD (JC42.4) and DDR5 SPD5118 (JESD300-5)
//!   temperature decoders.
//! - [`locks`]: RAII guards for the named global hardware bus mutexes.

pub mod dimm;
pub mod locks;
