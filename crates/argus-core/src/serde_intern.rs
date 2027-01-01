//! Static string interning helpers for deserializing `&'static str` fields
//! from JSON fixtures without leaking memory on known values or repeated runs.

use std::collections::HashSet;
use std::sync::{Mutex, OnceLock};

static EXTRA_POOL: OnceLock<Mutex<HashSet<&'static str>>> = OnceLock::new();

pub(crate) fn intern(s: &str, known: &[&'static str]) -> &'static str {
    if let Some(&hit) = known.iter().find(|&&candidate| candidate == s) {
        return hit;
    }
    let mut pool = EXTRA_POOL
        .get_or_init(|| Mutex::new(HashSet::new()))
        .lock()
        .unwrap();
    if let Some(&hit) = pool.get(s) {
        return hit;
    }
    let leaked: &'static str = Box::leak(s.to_owned().into_boxed_str());
    pool.insert(leaked);
    leaked
}

pub(crate) const ARCHITECTURES: &[&str] = &["x64", "x86", "arm64", "arm"];
pub(crate) const BATTERY_STATES: &[&str] = &["charging", "discharging", "full", "idle"];
pub(crate) const CPU_INSTRUCTIONS: &[&str] = &[
    "SSE",
    "SSE2",
    "SSE3",
    "SSSE3",
    "SSE4.1",
    "SSE4.2",
    "AVX",
    "FMA",
    "AES",
    "F16C",
    "POPCNT",
    "PCLMULQDQ",
    "AVX2",
    "BMI1",
    "BMI2",
    "ADX",
    "SHA",
    "AVX-512F",
    "AVX-512DQ",
    "AVX-512CD",
    "AVX-512BW",
    "AVX-512VL",
    "AVX-512VNNI",
    "VAES",
    "VPCLMULQDQ",
    "AVX-512FP16",
    "AMX-TILE",
    "AMX-BF16",
    "AMX-INT8",
    "AVX-VNNI",
    "AVX-512BF16",
    "LZCNT",
    "SSE4a",
    "ARMv8",
    "NEON",
    "CRC32",
    "LSE",
    "DotProd",
    "JSCVT",
    "LRCPC",
    "SVE",
    "SVE2",
    "LSE2",
    "SHA3",
    "SHA512",
    "FP16",
    "BF16",
    "EBF16",
    "I8MM",
];
pub(crate) const CPU_BASE_SOURCES: &[&str] = &["windows", "cpuid"];
pub(crate) const DISK_BUSES: &[&str] = &[
    "scsi", "iscsi", "ata", "usb", "raid", "sas", "sata", "sd", "mmc", "virtual", "spaces", "nvme",
    "other",
];
pub(crate) const NIC_KINDS: &[&str] = &["ethernet", "wifi", "virtual", "other"];
pub(crate) const SERVICE_STATES: &[&str] = &[
    "stopped",
    "startPending",
    "stopPending",
    "running",
    "continuePending",
    "pausePending",
    "paused",
];
pub(crate) const SERVICE_START_TYPES: &[&str] = &[
    "boot",
    "system",
    "auto",
    "autoDelayed",
    "manual",
    "disabled",
];
pub(crate) const STARTUP_LOCATIONS: &[&str] = &[
    "hkcuRun",
    "hklmRun",
    "hklmRun32",
    "userFolder",
    "commonFolder",
    "package",
    "userTask",
    "commonTask",
    "systemTask",
    "otherTask",
];
pub(crate) const STARTUP_BLOCKED: &[&str] = &["managed", "unavailable"];
pub(crate) const STARTUP_TRIGGERS: &[&str] =
    &["boot", "logon", "time", "daily", "weekly", "monthly"];
pub(crate) const CONNECTION_PROTOCOLS: &[&str] = &["tcp", "udp"];
pub(crate) const CONNECTION_STATES: &[&str] = &[
    "closed",
    "listen",
    "synSent",
    "synReceived",
    "established",
    "finWait1",
    "finWait2",
    "closeWait",
    "closing",
    "lastAck",
    "timeWait",
];

use serde::de::{self, Deserializer, Visitor};
use std::fmt;

struct FlexU64;
impl<'de> Visitor<'de> for FlexU64 {
    type Value = u64;
    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a non-negative integer or finite float")
    }
    fn visit_u64<E: de::Error>(self, v: u64) -> Result<u64, E> {
        Ok(v)
    }
    fn visit_i64<E: de::Error>(self, v: i64) -> Result<u64, E> {
        u64::try_from(v).map_err(|_| E::custom(format!("negative u64: {v}")))
    }
    fn visit_f64<E: de::Error>(self, v: f64) -> Result<u64, E> {
        if v.is_finite() && v >= 0.0 {
            Ok(v.round().min(u64::MAX as f64) as u64)
        } else {
            Err(E::custom(format!("invalid u64 float: {v}")))
        }
    }
}

pub(crate) fn flex_u64<'de, D: Deserializer<'de>>(d: D) -> Result<u64, D::Error> {
    d.deserialize_any(FlexU64)
}

pub(crate) fn flex_opt_u64<'de, D: Deserializer<'de>>(d: D) -> Result<Option<u64>, D::Error> {
    struct Opt;
    impl<'de> Visitor<'de> for Opt {
        type Value = Option<u64>;
        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("null or u64")
        }
        fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_some<D: Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> {
            flex_u64(d).map(Some)
        }
        fn visit_u64<E: de::Error>(self, v: u64) -> Result<Self::Value, E> {
            Ok(Some(v))
        }
        fn visit_i64<E: de::Error>(self, v: i64) -> Result<Self::Value, E> {
            FlexU64.visit_i64(v).map(Some)
        }
        fn visit_f64<E: de::Error>(self, v: f64) -> Result<Self::Value, E> {
            FlexU64.visit_f64(v).map(Some)
        }
    }
    d.deserialize_option(Opt)
}

pub(crate) fn flex_u32<'de, D: Deserializer<'de>>(d: D) -> Result<u32, D::Error> {
    flex_u64(d).map(|v| v.min(u32::MAX as u64) as u32)
}

pub(crate) fn flex_opt_u32<'de, D: Deserializer<'de>>(d: D) -> Result<Option<u32>, D::Error> {
    flex_opt_u64(d).map(|o| o.map(|v| v.min(u32::MAX as u64) as u32))
}

struct FlexI64;
impl<'de> Visitor<'de> for FlexI64 {
    type Value = i64;
    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("an integer or finite float")
    }
    fn visit_i64<E: de::Error>(self, v: i64) -> Result<i64, E> {
        Ok(v)
    }
    fn visit_u64<E: de::Error>(self, v: u64) -> Result<i64, E> {
        i64::try_from(v).map_err(|_| E::custom(format!("i64 overflow: {v}")))
    }
    fn visit_f64<E: de::Error>(self, v: f64) -> Result<i64, E> {
        if v.is_finite() {
            Ok(v.round().clamp(i64::MIN as f64, i64::MAX as f64) as i64)
        } else {
            Err(E::custom(format!("invalid i64 float: {v}")))
        }
    }
}

pub(crate) fn flex_i64<'de, D: Deserializer<'de>>(d: D) -> Result<i64, D::Error> {
    d.deserialize_any(FlexI64)
}
