//! Network analysis extensions: optional Wireshark/tshark integration,
//! offline pcap/pcapng parsing and local `pktmon` capture planning.
//!
//! The module is dependency-free and performs no privileged operations by
//! itself: detection and parsing are read-only, while capture execution stays
//! with the privileged service/host layer and is validated in disposable VMs.

pub mod pcap;
pub mod pktmon;
pub mod wireshark;

pub use pcap::{
    CaptureError, CaptureSummary, ConversationStat as CaptureConversation, PacketRecord,
    parse_capture,
};
pub use pktmon::{
    CaptureFileInfo, PktmonStartSpec, capture_stem, etl2pcap_args, plan_prune, prune_capture_dir,
    start_args as pktmon_start_args, stop_args as pktmon_stop_args,
};
pub use wireshark::{
    TsharkConversation, WiresharkInstall, detect_wireshark, display_filter, gui_args,
    parse_tshark_conversations, tshark_stats_args,
};
