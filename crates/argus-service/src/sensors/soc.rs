//! ARM64 Qualcomm processor temperature through exact ACPI thermal-zone objects.
//!
//! Only PnP devices whose hardware ID is in [`SAFE_THERMAL_HIDS`] are asked
//! for. In particular this never touches `ACPI\ThermalZone` devices: some
//! firmware leaves low `_PSV` trip points there, and evaluating `_TMP` on
//! those can latch passive throttling until reboot (issue #218). Each WMI
//! read names one exact object path; the thermal-zone class is never
//! enumerated and no filter or query is sent for any other zone.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[cfg(target_arch = "aarch64")]
use super::Closed;
use argus_core::hardware::{
    CpuCoreSensors, CpuInfo, CpuMetricKind, CpuSensorSource, CpuSensors, SensorState,
    UnsupportedCpu,
};

/// Qualcomm ACPI thermal-zone hardware IDs verified to have safe `_PSV`
/// trip points (zero, or high enough not to be triggered by reading `_TMP`).
/// Never add `ACPI\ThermalZone` or an unverified ID: reading `_TMP` on a
/// dormant zone with a low `_PSV` can start passive throttling until reboot.
/// Other Qualcomm IDs seen on ASUS X2 systems (`QCOM0F5A`, `QCOM0F59`,
/// `QCOM0FE7`) are deliberately not listed until their `_PSV` values and
/// zone roles are verified on hardware.
const SAFE_THERMAL_HIDS: &[&str] = &["QCOM0C5A"];
const WMI_CLASS: &str = "MSAcpi_ThermalZoneTemperature";
const MAX_ZONES: usize = 16;
const MAX_DEVICE_LIST_CHARS: usize = 64 * 1024;
/// Below this, a passive or critical trip point is outside the supported
/// thermal-protection range (Intel's own MSR validation uses 50–125 °C).
const MIN_TRIP_CELSIUS: f32 = 60.0;
/// Passive trip points below this can trigger firmware throttling from a
/// single `_TMP` read (issue #218 uses 323 K = 49.85 °C). Such a zone is
/// blacklisted at runtime after the first read instead of polled again.
const MIN_SAFE_PASSIVE_CELSIUS: f32 = 70.0;
const MAX_TRIP_CELSIUS: f32 = 125.0;
const MAX_BLOCKED_ZONES: usize = MAX_ZONES * 4;
const RETRY: Duration = Duration::from_secs(30);

#[derive(Clone, Copy, Debug, PartialEq)]
struct ZoneReading {
    current_celsius: f32,
    /// A valid `_PSV` or `_CRT` marks a thermal-protection zone. A zone with
    /// neither (such as `_SB.TZ98`, the SoC fan-control zone on `QCOM0C5A`)
    /// is auxiliary and never supplies the package temperature limit.
    thermal_protection: bool,
    critical_celsius: Option<f32>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum ZoneParse {
    Reading(ZoneReading),
    /// A non-zero `_PSV` below the safe lower bound (70 °C): stop polling
    /// this zone. High sentinels above 125 °C are not blocked.
    UnsafePassive(f32),
    /// Missing/invalid current temperature, inactive zone, or no usable data.
    Ignored,
}

/// A zone's role, learned from its trip points and kept across rounds so an
/// unavailable reading cannot change a protection zone into a fan-control one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ZoneRole {
    Protection,
    Auxiliary,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Aggregated {
    package_celsius: Option<f32>,
    soc_celsius: Option<f32>,
    critical_celsius: Option<f32>,
}

/// The WMI instance name for a safe PnP thermal device, or `None` for any
/// device outside the verified ACPI Qualcomm whitelist.
fn safe_zone_from_device_id(device_id: &str) -> Option<String> {
    let (enumerator, rest) = device_id.split_once('\\')?;
    if !enumerator.eq_ignore_ascii_case("ACPI") {
        return None;
    }
    let (hid, uid) = rest.split_once('\\')?;
    if !SAFE_THERMAL_HIDS
        .iter()
        .any(|safe| hid.eq_ignore_ascii_case(safe))
    {
        return None;
    }
    if uid.is_empty() || uid.len() > 32 || !uid.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return None;
    }
    Some(format!("ACPI\\{}\\{uid}_0", hid.to_ascii_uppercase()))
}

/// Keep only known-safe Qualcomm instances, sorted and bounded.
fn select_safe_zones<'a>(ids: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let mut zones: Vec<_> = ids
        .into_iter()
        .filter_map(safe_zone_from_device_id)
        .collect();
    zones.sort_unstable();
    zones.dedup();
    zones.truncate(MAX_ZONES);
    zones
}

fn device_list_fits(chars: u32) -> bool {
    chars > 0 && chars as usize <= MAX_DEVICE_LIST_CHARS
}

/// Decode the double-NUL-terminated UTF-16 device-ID list returned by
/// `CM_Get_Device_ID_ListW`.
fn parse_multi_string(ids: &[u16]) -> Vec<String> {
    let mut out = Vec::new();
    let mut start = 0;
    while start < ids.len() && ids[start] != 0 {
        let Some(len) = ids[start..].iter().position(|&c| c == 0) else {
            break;
        };
        if let Ok(text) = String::from_utf16(&ids[start..start + len]) {
            out.push(text);
        }
        start += len + 1;
    }
    out
}

/// Reconnect backoff for a WMI transport that stopped answering.
#[derive(Default)]
struct ReconnectBackoff {
    last_attempt: Option<Instant>,
}

impl ReconnectBackoff {
    fn due(&mut self, now: Instant) -> bool {
        if self
            .last_attempt
            .is_none_or(|at| now.saturating_duration_since(at) >= RETRY)
        {
            self.last_attempt = Some(now);
            true
        } else {
            false
        }
    }

    fn reset(&mut self) {
        self.last_attempt = None;
    }
}

/// The exact WMI object path for one thermal-zone instance.
fn object_path(instance_name: &str) -> String {
    let escaped = instance_name.replace('\\', "\\\\").replace('"', "\\\"");
    format!("{WMI_CLASS}.InstanceName=\"{escaped}\"")
}

fn tenths_kelvin_to_celsius(raw: u32) -> Option<f32> {
    if raw == 0 || raw == u32::MAX {
        return None;
    }
    let celsius = raw as f64 / 10.0 - 273.15;
    (celsius.is_finite() && (-20.0..=150.0).contains(&celsius)).then_some(celsius as f32)
}

fn raw_trip_celsius(raw: Option<u32>) -> Option<f32> {
    raw.filter(|raw| *raw != 0 && *raw != u32::MAX)
        .map(|raw| (raw as f64 / 10.0 - 273.15) as f32)
        .filter(|c| c.is_finite())
}

fn valid_trip(raw: Option<u32>) -> Option<f32> {
    raw_trip_celsius(raw).filter(|c| (MIN_TRIP_CELSIUS..=MAX_TRIP_CELSIUS).contains(c))
}

fn parse_zone(
    current: Option<u32>,
    passive: Option<u32>,
    critical: Option<u32>,
    active: Option<bool>,
) -> ZoneParse {
    // Block a low passive trip point before considering the current
    // temperature or Active flag, so an unsafe instance is never polled again
    // even if its current temperature is missing or it reports inactive.
    // High sentinel values (> 125 °C, such as 0xFFFF) mean a disabled trip
    // point, not a low-PSV hazard, and only make the passive threshold unused.
    let passive_raw = raw_trip_celsius(passive);
    if let Some(passive_celsius) = passive_raw
        && passive_celsius < MIN_SAFE_PASSIVE_CELSIUS
    {
        return ZoneParse::UnsafePassive(passive_celsius);
    }
    let Some(current_celsius) = current.and_then(tenths_kelvin_to_celsius) else {
        return ZoneParse::Ignored;
    };
    // An explicit inactive flag (the WMI `Active` boolean) means this zone is
    // not a live source; missing Active is tolerated for compatibility.
    if active == Some(false) {
        return ZoneParse::Ignored;
    }
    let passive_ok =
        passive_raw.is_some_and(|c| (MIN_SAFE_PASSIVE_CELSIUS..=MAX_TRIP_CELSIUS).contains(&c));
    let critical_celsius = valid_trip(critical).filter(|c| *c >= current_celsius);
    // A critical trip below the current temperature is not a valid protection
    // threshold, so it must not mark the zone as thermal protection either.
    let thermal_protection = passive_ok || critical_celsius.is_some();
    ZoneParse::Reading(ZoneReading {
        current_celsius,
        thermal_protection,
        critical_celsius,
    })
}

/// Protection zones supply the package temperature, and only their lowest
/// critical trip point is the ACPI critical limit. A fan-control zone with no
/// protection trip points is exposed separately as the SoC temperature. Only
/// a device confirmed to have no protection zone at all may use the auxiliary
/// zone as the package reading; a failed or unknown protection zone leaves the
/// package reading missing and keeps the auxiliary value as SoC temperature.
fn aggregate(readings: &[ZoneReading], allow_auxiliary_fallback: bool) -> Aggregated {
    let mut package = None::<f32>;
    let mut auxiliary = None::<f32>;
    let mut critical = None::<f32>;
    for reading in readings {
        if !reading.current_celsius.is_finite() {
            continue;
        }
        if reading.thermal_protection {
            package =
                Some(package.map_or(reading.current_celsius, |v| v.max(reading.current_celsius)));
            if let Some(limit) = reading.critical_celsius.filter(|v| v.is_finite()) {
                critical = Some(critical.map_or(limit, |v| v.min(limit)));
            }
        } else {
            auxiliary =
                Some(auxiliary.map_or(reading.current_celsius, |v| v.max(reading.current_celsius)));
        }
    }
    let (package_celsius, soc_celsius) = if package.is_some() {
        (package, auxiliary)
    } else if allow_auxiliary_fallback {
        (auxiliary, None)
    } else {
        (None, auxiliary)
    };
    Aggregated {
        package_celsius,
        soc_celsius,
        critical_celsius: critical,
    }
}

/// Runtime set of instances that must never be polled again in this service
/// process, shared across `QcomReader` reconnects and 65-second idle leases.
#[derive(Clone, Default)]
pub(super) struct BlockedZones(Arc<Mutex<BTreeSet<String>>>);

impl BlockedZones {
    pub(super) fn contains(&self, zone: &str) -> bool {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains(zone)
    }

    pub(super) fn insert(&self, zone: &str) -> bool {
        let mut zones = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if zones.contains(zone) || zones.len() >= MAX_BLOCKED_ZONES {
            return false;
        }
        zones.insert(zone.to_owned())
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).len()
    }
}

struct ZoneRound {
    readings: Vec<ZoneReading>,
    first_error: Option<u32>,
    newly_blocked: Vec<(String, f32)>,
    /// Every configured zone was read and classified in this round.
    complete: bool,
}

/// One polling round over the discovered instances. Blocked ones are never
/// read again; low-PSV ones are added to the shared blocked set.
fn collect_zone_round(
    zones: &[String],
    blocked: &BlockedZones,
    roles: &mut BTreeMap<String, ZoneRole>,
    mut read: impl FnMut(&str) -> Result<ZoneParse, u32>,
) -> ZoneRound {
    let mut round = ZoneRound {
        readings: Vec::with_capacity(zones.len()),
        first_error: None,
        newly_blocked: Vec::new(),
        complete: true,
    };
    for zone in zones {
        if blocked.contains(zone) {
            roles.insert(zone.clone(), ZoneRole::Protection);
            round.complete = false;
            continue;
        }
        match read(zone) {
            Ok(ZoneParse::Reading(reading)) => {
                let role = if reading.thermal_protection {
                    ZoneRole::Protection
                } else {
                    ZoneRole::Auxiliary
                };
                let known = roles.entry(zone.clone()).or_insert(role);
                if role == ZoneRole::Protection {
                    *known = ZoneRole::Protection;
                }
                round.readings.push(reading);
            }
            Ok(ZoneParse::UnsafePassive(passive)) => {
                roles.insert(zone.clone(), ZoneRole::Protection);
                round.complete = false;
                if blocked.insert(zone) {
                    round.newly_blocked.push((zone.clone(), passive));
                }
            }
            Ok(ZoneParse::Ignored) => round.complete = false,
            Err(code) => {
                round.complete = false;
                round.first_error = round.first_error.or(Some(code));
            }
        }
    }
    round
}

/// The auxiliary-as-package fallback is valid only when every currently
/// configured zone is confirmed auxiliary in this round and no protection zone
/// has ever been observed or blocked.
fn auxiliary_fallback_allowed(
    zones: &[String],
    roles: &BTreeMap<String, ZoneRole>,
    round: &ZoneRound,
) -> bool {
    !zones.is_empty()
        && round.complete
        && zones
            .iter()
            .all(|zone| roles.get(zone) == Some(&ZoneRole::Auxiliary))
        && roles.values().all(|role| *role == ZoneRole::Auxiliary)
}

fn round_needs_reconnect(round: &ZoneRound, backoff: &mut ReconnectBackoff, now: Instant) -> bool {
    round.readings.is_empty() && round.first_error.is_some() && backoff.due(now)
}

/// Why an ARM64 processor without a verified thermal zone is unsupported.
/// Qualcomm is a supported vendor with unverified models (Family); other ARM
/// vendors (MediaTek, ARM, Apple, virtual machines) are unsupported vendors,
/// matching x64's Intel/AMD family vs other-vendor semantics.
fn unsupported_arm_reason(vendor: &str) -> UnsupportedCpu {
    if vendor.to_ascii_lowercase().contains("qualcomm") {
        UnsupportedCpu::Family
    } else {
        UnsupportedCpu::Vendor
    }
}

/// One placeholder per physical core, matching the client-side topology so
/// the existing Windows clock and idle columns can fill in without inventing
/// any per-core sensor reading.
fn core_placeholders(cpu: &CpuInfo) -> Vec<CpuCoreSensors> {
    let mut cores = BTreeMap::<u32, CpuCoreSensors>::new();
    for thread in &cpu.threads {
        cores.entry(thread.core).or_insert_with(|| CpuCoreSensors {
            core: thread.core,
            group: thread.group,
            processor: thread.processor,
            efficient: thread.efficient,
            ..Default::default()
        });
    }
    cores.into_values().collect()
}

fn acpi_unavailable(state: SensorState) -> CpuSensors {
    CpuSensors {
        package_source: Some(CpuSensorSource::Acpi),
        ..CpuSensors::unavailable(state)
    }
}

fn frame_from_readings(
    readings: &[ZoneReading],
    cores: &[CpuCoreSensors],
    allow_auxiliary_fallback: bool,
) -> CpuSensors {
    let summary = aggregate(readings, allow_auxiliary_fallback);
    if summary.package_celsius.is_none() && summary.soc_celsius.is_none() {
        return acpi_unavailable(SensorState::NoData);
    }
    let mut frame = CpuSensors {
        state: SensorState::Ready,
        package_celsius: summary.package_celsius,
        package_source: Some(CpuSensorSource::Acpi),
        cores: cores.to_vec(),
        ..Default::default()
    };
    if let Some(soc) = summary.soc_celsius {
        frame.metric(CpuMetricKind::SocCelsius, Some(soc), CpuSensorSource::Acpi);
    }
    if let Some(limit) = summary.critical_celsius {
        frame.metric(
            CpuMetricKind::CriticalTripCelsius,
            Some(limit),
            CpuSensorSource::Acpi,
        );
    }
    frame
}

#[cfg(target_arch = "aarch64")]
mod platform {
    use super::*;
    use windows::Win32::Devices::DeviceAndDriverInstallation::{
        CM_GETIDLIST_DONOTGENERATE, CM_GETIDLIST_FILTER_ENUMERATOR, CM_GETIDLIST_FILTER_PRESENT,
        CM_Get_Device_ID_List_SizeW, CM_Get_Device_ID_ListW, CR_BUFFER_SMALL, CR_SUCCESS,
    };
    use windows::Win32::Foundation::RPC_E_CHANGED_MODE;
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
        CoInitializeSecurity, CoSetProxyBlanket, CoUninitialize, EOAC_NONE,
        RPC_C_AUTHN_LEVEL_PKT_PRIVACY, RPC_C_IMP_LEVEL_IMPERSONATE,
    };
    use windows::Win32::System::Variant::{
        VARIANT, VT_BOOL, VT_I1, VT_I2, VT_I4, VT_I8, VT_INT, VT_UI1, VT_UI2, VT_UI4, VT_UI8,
        VT_UINT, VariantClear,
    };
    use windows::Win32::System::Wmi::{
        IWbemClassObject, IWbemContext, IWbemLocator, IWbemServices,
        WBEM_FLAG_CONNECT_USE_MAX_WAIT, WBEM_FLAG_RETURN_WBEM_COMPLETE,
    };
    use windows::core::{BSTR, GUID, PCWSTR, w};

    const CLSID_WBEM_LOCATOR: GUID = GUID::from_u128(0x4590f811_1d3a_11d0_891f_00aa004b2e24);

    fn win_code(error: windows::core::Error) -> u32 {
        error.code().0 as u32
    }

    struct Com {
        owned: bool,
    }
    impl Com {
        fn init() -> Result<Self, u32> {
            let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            if hr.is_ok() {
                Ok(Self { owned: true })
            } else if hr == RPC_E_CHANGED_MODE {
                Ok(Self { owned: false })
            } else {
                Err(hr.0 as u32)
            }
        }
    }
    impl Drop for Com {
        fn drop(&mut self) {
            if self.owned {
                unsafe { CoUninitialize() };
            }
        }
    }

    pub(super) fn discover_zones() -> Vec<String> {
        const FLAGS: u32 = CM_GETIDLIST_FILTER_ENUMERATOR
            | CM_GETIDLIST_FILTER_PRESENT
            | CM_GETIDLIST_DONOTGENERATE;
        // Without CM_GETIDLIST_FILTER_ENUMERATOR the filter is ignored and
        // Windows returns every PnP device on the machine. With it, "ACPI"
        // limits the list to ACPI devices, and select_safe_zones then applies
        // the exact QCOM0C5A hardware-ID whitelist.
        for _ in 0..3 {
            let mut size = 0;
            if unsafe { CM_Get_Device_ID_List_SizeW(&mut size, w!("ACPI"), FLAGS) } != CR_SUCCESS {
                return Vec::new();
            }
            if !device_list_fits(size) {
                return Vec::new();
            }
            let mut ids = vec![0u16; size as usize];
            let result = unsafe { CM_Get_Device_ID_ListW(w!("ACPI"), &mut ids, FLAGS) };
            if result == CR_BUFFER_SMALL {
                continue;
            }
            if result != CR_SUCCESS {
                return Vec::new();
            }
            let names = parse_multi_string(&ids);
            return select_safe_zones(names.iter().map(String::as_str));
        }
        Vec::new()
    }

    fn property_number(object: &IWbemClassObject, name: PCWSTR) -> Option<u32> {
        let mut value = VARIANT::default();
        let result = unsafe { object.Get(name, 0, &mut value, None, None) };
        let number = if result.is_ok() {
            let vt = unsafe { value.Anonymous.Anonymous.vt };
            match vt {
                VT_UI4 => Some(unsafe { value.Anonymous.Anonymous.Anonymous.ulVal }),
                VT_I4 => u32::try_from(unsafe { value.Anonymous.Anonymous.Anonymous.lVal }).ok(),
                VT_UI2 => Some(u32::from(unsafe {
                    value.Anonymous.Anonymous.Anonymous.uiVal
                })),
                VT_I2 => u32::try_from(unsafe { value.Anonymous.Anonymous.Anonymous.iVal }).ok(),
                VT_UI1 => Some(u32::from(unsafe {
                    value.Anonymous.Anonymous.Anonymous.bVal
                })),
                VT_I1 => u32::try_from(unsafe { value.Anonymous.Anonymous.Anonymous.cVal }).ok(),
                VT_UI8 => u32::try_from(unsafe { value.Anonymous.Anonymous.Anonymous.ullVal }).ok(),
                VT_I8 => u32::try_from(unsafe { value.Anonymous.Anonymous.Anonymous.llVal }).ok(),
                VT_INT => u32::try_from(unsafe { value.Anonymous.Anonymous.Anonymous.intVal }).ok(),
                VT_UINT => Some(unsafe { value.Anonymous.Anonymous.Anonymous.uintVal }),
                _ => None,
            }
        } else {
            None
        };
        let _ = unsafe { VariantClear(&mut value) };
        number
    }

    fn property_bool(object: &IWbemClassObject, name: PCWSTR) -> Option<bool> {
        let mut value = VARIANT::default();
        let result = unsafe { object.Get(name, 0, &mut value, None, None) };
        let answer = if result.is_ok() {
            let vt = unsafe { value.Anonymous.Anonymous.vt };
            match vt {
                VT_BOOL => Some(unsafe { value.Anonymous.Anonymous.Anonymous.boolVal.0 != 0 }),
                _ => None,
            }
        } else {
            None
        };
        let _ = unsafe { VariantClear(&mut value) };
        answer
    }

    pub(super) struct WmiZones {
        // Release the COM interfaces before the apartment on drop.
        services: IWbemServices,
        _com: Com,
    }
    impl WmiZones {
        pub(super) fn open() -> Result<Self, u32> {
            let com = Com::init()?;
            if let Err(error) = unsafe {
                CoInitializeSecurity(
                    None,
                    -1,
                    None,
                    None,
                    RPC_C_AUTHN_LEVEL_PKT_PRIVACY,
                    RPC_C_IMP_LEVEL_IMPERSONATE,
                    None,
                    EOAC_NONE,
                    None,
                )
            } {
                // 0x80010119: COM security was already initialized in this process.
                let code = win_code(error);
                if code != 0x8001_0119 {
                    return Err(code);
                }
            }
            let locator: IWbemLocator =
                unsafe { CoCreateInstance(&CLSID_WBEM_LOCATOR, None, CLSCTX_INPROC_SERVER) }
                    .map_err(win_code)?;
            let services = unsafe {
                locator.ConnectServer(
                    &BSTR::from("ROOT\\WMI"),
                    &BSTR::default(),
                    &BSTR::default(),
                    &BSTR::default(),
                    WBEM_FLAG_CONNECT_USE_MAX_WAIT.0,
                    &BSTR::default(),
                    None::<&IWbemContext>,
                )
            }
            .map_err(win_code)?;
            unsafe {
                CoSetProxyBlanket(
                    &services,
                    10, // RPC_C_AUTHN_WINNT
                    0,  // RPC_C_AUTHZ_NONE
                    PCWSTR::null(),
                    RPC_C_AUTHN_LEVEL_PKT_PRIVACY,
                    RPC_C_IMP_LEVEL_IMPERSONATE,
                    None,
                    EOAC_NONE,
                )
            }
            .map_err(win_code)?;
            Ok(Self {
                services,
                _com: com,
            })
        }

        /// Reads one exact instance. `ZoneParse::Ignored` means the object
        /// existed but was inactive or carried no valid temperature.
        pub(super) fn read(&self, instance_name: &str) -> Result<ZoneParse, u32> {
            let path = object_path(instance_name);
            let mut object: Option<IWbemClassObject> = None;
            unsafe {
                self.services.GetObject(
                    &BSTR::from(path),
                    WBEM_FLAG_RETURN_WBEM_COMPLETE,
                    None::<&IWbemContext>,
                    Some(&mut object as *mut _),
                    None,
                )
            }
            .map_err(win_code)?;
            let Some(object) = object else {
                return Ok(ZoneParse::Ignored);
            };
            let current = property_number(&object, w!("CurrentTemperature"));
            let passive = property_number(&object, w!("PassiveTripPoint"));
            let critical = property_number(&object, w!("CriticalTripPoint"));
            let active = property_bool(&object, w!("Active"));
            Ok(parse_zone(current, passive, critical, active))
        }
    }

    pub(in crate::sensors) struct QcomReader {
        zones: Vec<String>,
        blocked: BlockedZones,
        roles: BTreeMap<String, ZoneRole>,
        wmi: WmiZones,
        cores: Vec<CpuCoreSensors>,
        last_discovery: Instant,
        last_error: Option<u32>,
        reconnect: ReconnectBackoff,
    }

    impl QcomReader {
        pub fn open(blocked: BlockedZones) -> Result<Self, Closed> {
            let cpu = argus_core::hardware::cpu_info();
            let zones = discover_zones();
            if zones.is_empty() {
                return Err(unsupported_arm_reason(&cpu.vendor).into());
            }
            let cores = core_placeholders(&cpu);
            let wmi = match WmiZones::open() {
                Ok(wmi) => wmi,
                Err(code) => {
                    argus_core::diagnostics::warn(
                        "qcom thermal WMI",
                        format!(
                            "stage=connect; result={}",
                            argus_core::diagnostics::code(code)
                        ),
                    );
                    return Err(SensorState::NoData.into());
                }
            };
            Ok(Self {
                zones,
                blocked,
                roles: BTreeMap::new(),
                wmi,
                cores,
                last_discovery: Instant::now(),
                last_error: None,
                reconnect: ReconnectBackoff::default(),
            })
        }

        pub fn sample(&mut self) -> CpuSensors {
            if self.last_discovery.elapsed() >= RETRY {
                self.last_discovery = Instant::now();
                let zones = discover_zones();
                if !zones.is_empty() {
                    self.zones = zones;
                }
            }
            let now = Instant::now();
            let round = collect_zone_round(&self.zones, &self.blocked, &mut self.roles, |zone| {
                self.wmi.read(zone)
            });
            for (zone, passive) in &round.newly_blocked {
                argus_core::diagnostics::warn(
                    "qcom thermal zone blocked",
                    format!("reason=unsafe_passive; passive_celsius={passive:.1}; zone={zone}"),
                );
            }
            if round.readings.is_empty() {
                if let Some(code) = round.first_error {
                    if self.last_error != Some(code) {
                        self.last_error = Some(code);
                        argus_core::diagnostics::warn(
                            "qcom thermal WMI",
                            format!(
                                "stage=read; result={}; zones={}",
                                argus_core::diagnostics::code(code),
                                self.zones.len()
                            ),
                        );
                    }
                    // A whole round of transport errors (for example after
                    // Winmgmt restarts or resume) cannot recover on the old
                    // COM proxy. Reconnect on a bounded backoff.
                    if round_needs_reconnect(&round, &mut self.reconnect, now) {
                        match WmiZones::open() {
                            Ok(wmi) => {
                                self.wmi = wmi;
                                self.last_error = None;
                            }
                            Err(code) => {
                                if self.last_error != Some(code) {
                                    self.last_error = Some(code);
                                    argus_core::diagnostics::warn(
                                        "qcom thermal WMI",
                                        format!(
                                            "stage=reconnect; result={}",
                                            argus_core::diagnostics::code(code)
                                        ),
                                    );
                                }
                            }
                        }
                    }
                }
                return acpi_unavailable(SensorState::NoData);
            }
            self.last_error = None;
            self.reconnect.reset();
            let allow_auxiliary = auxiliary_fallback_allowed(&self.zones, &self.roles, &round);
            frame_from_readings(&round.readings, &self.cores, allow_auxiliary)
        }
    }
}

#[cfg(target_arch = "aarch64")]
pub(in crate::sensors) use platform::QcomReader;

#[cfg(test)]
mod tests {
    use super::*;
    use argus_core::hardware::CpuThread;

    fn close(a: f32, b: f32) {
        assert!((a - b).abs() < 0.001, "{a} vs {b}");
    }

    #[test]
    fn only_whitelisted_qcom_devices_become_exact_wmi_instances() {
        assert_eq!(
            safe_zone_from_device_id(r"ACPI\QCOM0C5A\1").as_deref(),
            Some(r"ACPI\QCOM0C5A\1_0")
        );
        assert_eq!(
            safe_zone_from_device_id(r"acpi\qcom0c5a\64").as_deref(),
            Some(r"ACPI\QCOM0C5A\64_0")
        );
        for rejected in [
            r"ACPI\ThermalZone\TZ43",
            r"ACPI\THERMALZONE\TZ39",
            r"ACPI\QCOM0C5A",
            r"ACPI\QCOM0C5A\",
            r"ACPI\QCOM0C5A\1\extra",
            r"ACPI\QCOM0C5A\1_0",
            r#"ACPI\QCOM0C5A\1" OR 1=1"#,
            r"ACPI\QCOM0C99\1",
            // Unverified Qualcomm IDs reported on ASUS X2 systems stay excluded.
            r"ACPI\QCOM0F5A\0",
            r"ACPI\QCOM0F59\0",
            r"ACPI\QCOM0FE7\0",
            r"PCI\VEN_17CB&DEV_0101\1",
        ] {
            assert_eq!(safe_zone_from_device_id(rejected), None, "{rejected}");
        }
    }

    #[test]
    fn region_selection_drops_unrelated_devices_and_is_bounded() {
        let zones = select_safe_zones([
            r"ACPI\ThermalZone\TZ43",
            r"ACPI\QCOM0C5A\64",
            r"ACPI\VEN_QCOM&DEV_0C5A\0",
            r"ACPI\QCOM0C5A\1",
            r"ACPI\QCOM0C5A\64",
        ]);
        assert_eq!(zones, [r"ACPI\QCOM0C5A\1_0", r"ACPI\QCOM0C5A\64_0"]);
        let many: Vec<String> = (0..40).map(|n| format!(r"ACPI\QCOM0C5A\{n}")).collect();
        assert_eq!(
            select_safe_zones(many.iter().map(String::as_str)).len(),
            MAX_ZONES
        );
    }

    #[test]
    fn object_path_escapes_separators_and_names_the_class() {
        assert_eq!(
            object_path(r"ACPI\QCOM0C5A\1_0"),
            r#"MSAcpi_ThermalZoneTemperature.InstanceName="ACPI\\QCOM0C5A\\1_0""#
        );
        assert_eq!(
            object_path(r#"ACPI\QCOM0C5A\1" OR x="y"#),
            r#"MSAcpi_ThermalZoneTemperature.InstanceName="ACPI\\QCOM0C5A\\1\" OR x=\"y""#
        );
    }

    fn parsed(current: Option<u32>, passive: Option<u32>, critical: Option<u32>) -> ZoneParse {
        parse_zone(current, passive, critical, Some(true))
    }

    fn zone(current: Option<u32>, passive: Option<u32>, critical: Option<u32>) -> ZoneReading {
        match parsed(current, passive, critical) {
            ZoneParse::Reading(reading) => reading,
            other => panic!("expected a reading, got {other:?}"),
        }
    }

    #[test]
    fn zone_values_use_tenths_kelvin_and_reject_sentinels() {
        let reading = zone(Some(3000), Some(0), Some(0));
        close(reading.current_celsius, 26.85);
        assert_eq!(reading.critical_celsius, None);
        assert!(!reading.thermal_protection);

        // QCOM0C5A TZ99: _PSV = 378K, _CRT = 388K.
        let reading = zone(Some(3500), Some(3780), Some(3880));
        close(reading.current_celsius, 76.85);
        close(reading.critical_celsius.unwrap(), 114.85);
        assert!(reading.thermal_protection);

        // A valid passive trip point alone still marks a protection zone.
        let reading = zone(Some(3500), Some(3780), Some(0));
        assert!(reading.thermal_protection);
        assert_eq!(reading.critical_celsius, None);

        // Missing Active is tolerated; an explicit false marks the zone inactive.
        assert!(matches!(
            parse_zone(Some(3000), Some(3780), Some(3880), None),
            ZoneParse::Reading(_)
        ));
        assert_eq!(
            parse_zone(Some(3000), Some(3780), Some(3880), Some(false)),
            ZoneParse::Ignored
        );

        // Low non-zero _PSV is unsafe and must be blocked from polling.
        match parse_zone(Some(3000), Some(3230), Some(3880), Some(true)) {
            ZoneParse::UnsafePassive(value) => close(value, 49.85),
            other => panic!("expected unsafe passive, got {other:?}"),
        }
        match parse_zone(Some(3000), Some(3400), Some(3880), Some(true)) {
            ZoneParse::UnsafePassive(value) => close(value, 66.85),
            other => panic!("expected unsafe passive, got {other:?}"),
        }
        // Even an inactive or temperature-less object with a low _PSV is
        // blocked from future polling.
        assert!(matches!(
            parsed(Some(3000), Some(500), Some(3880)),
            ZoneParse::UnsafePassive(_)
        ));
        assert!(matches!(
            parsed(None, Some(3230), Some(3880)),
            ZoneParse::UnsafePassive(_)
        ));
        // High sentinel/disabled values (> 125 °C, e.g. 0xFFFF) are not a
        // low-PSV hazard: they are ignored as passive thresholds, not blocked.
        let reading = zone(Some(3000), Some(0xFFFF), Some(0));
        assert_eq!(reading.critical_celsius, None);
        assert!(!reading.thermal_protection);
        let reading = zone(Some(3000), Some(4000), Some(0));
        assert!(!reading.thermal_protection);
        let reading = zone(Some(3000), Some(0xFFFF), Some(3780));
        assert!(reading.thermal_protection);
        close(reading.critical_celsius.unwrap(), 104.85);

        for (current, passive, critical) in [
            (None, Some(0), Some(3880)),
            (Some(0), Some(0), Some(3880)),
            (Some(u32::MAX), Some(0), Some(3880)),
            (Some(500), Some(0), Some(3880)),
            (Some(5000), Some(0), Some(3880)),
        ] {
            assert_eq!(
                parsed(current, passive, critical),
                ZoneParse::Ignored,
                "{current:?}/{passive:?}/{critical:?}"
            );
        }
        let reading = zone(Some(3000), Some(3780), Some(3500));
        close(reading.critical_celsius.unwrap(), 76.85);
        // An invalid critical trip point must not mark the zone as protection.
        for (current, passive, critical) in [
            (Some(3000), Some(0), Some(2500)),
            (Some(3900), Some(0), Some(3500)),
            (Some(3000), Some(0), Some(1500)),
        ] {
            let reading = zone(current, passive, critical);
            assert_eq!(
                reading.critical_celsius, None,
                "{current:?}/{passive:?}/{critical:?}"
            );
            assert!(!reading.thermal_protection);
        }
    }

    #[test]
    fn device_id_list_parsing_and_bounds_are_platform_independent() {
        let utf16 = |items: &[&str]| -> Vec<u16> {
            let mut out = Vec::new();
            for item in items {
                out.extend(item.encode_utf16());
                out.push(0);
            }
            out.push(0);
            out
        };
        assert_eq!(
            parse_multi_string(&utf16(&[r"ACPI\QCOM0C5A\1", r"ACPI\QCOM0C5A\64"])),
            [r"ACPI\QCOM0C5A\1", r"ACPI\QCOM0C5A\64"]
        );
        assert!(parse_multi_string(&[0, 0]).is_empty());
        assert!(parse_multi_string(&[]).is_empty());
        // A truncated last string without a terminator is ignored.
        let truncated = [b'A' as u16, b'C' as u16];
        assert!(parse_multi_string(&truncated).is_empty());

        assert!(!device_list_fits(0));
        assert!(device_list_fits(1));
        assert!(device_list_fits(MAX_DEVICE_LIST_CHARS as u32));
        assert!(!device_list_fits(MAX_DEVICE_LIST_CHARS as u32 + 1));
    }

    #[test]
    fn reconnect_backoff_waits_a_full_retry_window_and_resets_after_success() {
        let mut backoff = ReconnectBackoff::default();
        let start = Instant::now();
        assert!(backoff.due(start));
        assert!(!backoff.due(start + RETRY / 2));
        assert!(!backoff.due(start + RETRY - Duration::from_millis(1)));
        assert!(backoff.due(start + RETRY));
        assert!(!backoff.due(start + RETRY + Duration::from_secs(1)));
        backoff.reset();
        assert!(backoff.due(start + RETRY));
    }

    #[test]
    fn blocked_zones_are_shared_across_clones_and_bounded() {
        let blocked = BlockedZones::default();
        assert!(blocked.insert(r"ACPI\QCOM0C5A\1_0"));
        let clone = blocked.clone();
        assert!(clone.contains(r"ACPI\QCOM0C5A\1_0"));
        assert!(!clone.insert(r"ACPI\QCOM0C5A\1_0"));
        for index in 0..MAX_BLOCKED_ZONES + 8 {
            clone.insert(&format!("zone-{index}"));
        }
        assert_eq!(blocked.len(), MAX_BLOCKED_ZONES);
        assert!(blocked.contains(r"ACPI\QCOM0C5A\1_0"));
    }

    #[test]
    fn round_skips_blocked_zones_blocks_low_psv_and_waits_before_reconnect() {
        let blocked = BlockedZones::default();
        assert!(blocked.insert("already-blocked"));
        let zones = vec![
            "thermal".to_owned(),
            "already-blocked".to_owned(),
            "unsafe".to_owned(),
        ];
        let mut calls = Vec::new();
        let mut roles = BTreeMap::new();
        let round = collect_zone_round(&zones, &blocked, &mut roles, |id| {
            calls.push(id.to_owned());
            match id {
                "thermal" => Ok(ZoneParse::Reading(zone(Some(3500), Some(3780), Some(3880)))),
                "unsafe" => Ok(ZoneParse::UnsafePassive(49.85)),
                other => panic!("blocked zone was read: {other}"),
            }
        });
        assert_eq!(calls, ["thermal", "unsafe"]);
        assert_eq!(round.readings.len(), 1);
        assert_eq!(round.first_error, None);
        assert_eq!(round.newly_blocked.len(), 1);
        assert_eq!(round.newly_blocked[0].0, "unsafe");
        assert!(blocked.contains("unsafe"));
        assert!(!round.complete);
        assert_eq!(roles["unsafe"], ZoneRole::Protection);
        assert_eq!(roles["already-blocked"], ZoneRole::Protection);
        // Next round skips both blocked zones and only reads the live one.
        calls.clear();
        let next = collect_zone_round(&zones, &blocked, &mut roles, |id| {
            calls.push(id.to_owned());
            match id {
                "thermal" => Ok(ZoneParse::Reading(zone(Some(3500), Some(3780), Some(3880)))),
                other => panic!("blocked zone was read: {other}"),
            }
        });
        assert_eq!(calls, ["thermal"]);
        assert_eq!(next.readings.len(), 1);

        let error_round = ZoneRound {
            readings: Vec::new(),
            first_error: Some(0x8004_1015),
            newly_blocked: Vec::new(),
            complete: false,
        };
        let mut backoff = ReconnectBackoff::default();
        let now = Instant::now();
        assert!(round_needs_reconnect(&error_round, &mut backoff, now));
        assert!(!round_needs_reconnect(
            &error_round,
            &mut backoff,
            now + Duration::from_secs(1)
        ));
        assert!(round_needs_reconnect(
            &error_round,
            &mut backoff,
            now + RETRY
        ));
        let successful = ZoneRound {
            readings: round.readings,
            first_error: Some(0x8004_1015),
            newly_blocked: Vec::new(),
            complete: true,
        };
        let mut fresh = ReconnectBackoff::default();
        assert!(!round_needs_reconnect(&successful, &mut fresh, now));
        let no_error = ZoneRound {
            readings: Vec::new(),
            first_error: None,
            newly_blocked: Vec::new(),
            complete: false,
        };
        let mut fresh = ReconnectBackoff::default();
        assert!(!round_needs_reconnect(&no_error, &mut fresh, now));
    }

    #[test]
    fn arm64_unsupported_reason_distinguishes_qualcomm_family_from_vendor() {
        assert_eq!(
            unsupported_arm_reason("Qualcomm Technologies Inc"),
            UnsupportedCpu::Family
        );
        assert_eq!(unsupported_arm_reason("qualcomm"), UnsupportedCpu::Family);
        for vendor in ["ARM", "MediaTek", "Apple", "Microsoft Hv", "KVMKVMKVM"] {
            assert_eq!(
                unsupported_arm_reason(vendor),
                UnsupportedCpu::Vendor,
                "{vendor}"
            );
        }
    }

    fn reading(current: f32, thermal_protection: bool, critical: Option<f32>) -> ZoneReading {
        ZoneReading {
            current_celsius: current,
            thermal_protection,
            critical_celsius: critical,
        }
    }

    #[test]
    fn aggregate_separates_protection_and_fan_control_zones() {
        let readings = [
            // Fan-control zone: no protection trip points.
            reading(58.5, false, None),
            // Protection zones: highest current is the package temperature.
            reading(61.25, true, Some(105.0)),
            reading(59.0, true, Some(115.0)),
            reading(f32::NAN, true, Some(90.0)),
        ];
        assert_eq!(
            aggregate(&readings, true),
            Aggregated {
                package_celsius: Some(61.25),
                soc_celsius: Some(58.5),
                critical_celsius: Some(105.0),
            }
        );
        // A lone protection zone does not duplicate its value as SoC.
        assert_eq!(
            aggregate(&[reading(55.0, true, Some(115.0))], true),
            Aggregated {
                package_celsius: Some(55.0),
                soc_celsius: None,
                critical_celsius: Some(115.0),
            }
        );
        // A lone fan-control zone can stand in for package only when the device
        // has been confirmed to have no protection zone.
        assert_eq!(
            aggregate(&[reading(40.0, false, None)], true),
            Aggregated {
                package_celsius: Some(40.0),
                soc_celsius: None,
                critical_celsius: None,
            }
        );
        assert_eq!(
            aggregate(&[reading(40.0, false, None)], false),
            Aggregated {
                package_celsius: None,
                soc_celsius: Some(40.0),
                critical_celsius: None,
            }
        );
        assert_eq!(aggregate(&[], true), Aggregated::default());
    }

    #[test]
    fn failed_or_unknown_protection_zone_never_promotes_fan_zone_to_package() {
        let zones = vec!["fan".to_owned(), "protected".to_owned()];
        let blocked = BlockedZones::default();
        let mut roles = BTreeMap::new();
        let fan = || Ok(ZoneParse::Reading(zone(Some(3000), Some(0), Some(0))));
        let protected = || Ok(ZoneParse::Reading(zone(Some(3500), Some(3780), Some(3880))));

        // Protection reading succeeds: fan value stays SoC only.
        let both = collect_zone_round(&zones, &blocked, &mut roles, |id| {
            if id == "fan" { fan() } else { protected() }
        });
        assert!(!auxiliary_fallback_allowed(&zones, &roles, &both));
        let frame = frame_from_readings(
            &both.readings,
            &[],
            auxiliary_fallback_allowed(&zones, &roles, &both),
        );
        assert_eq!(frame.package_celsius, Some(76.85));
        assert_eq!(frame.value(CpuMetricKind::SocCelsius), Some(26.85));

        // The protection zone fails on a later round: its package reading
        // stays missing and the fan value remains SoC temperature.
        let failed = collect_zone_round(&zones, &blocked, &mut roles, |id| {
            if id == "fan" { fan() } else { Err(0x8004_1015) }
        });
        assert!(failed.readings.len() == 1);
        assert!(!auxiliary_fallback_allowed(&zones, &roles, &failed));
        let frame = frame_from_readings(
            &failed.readings,
            &[],
            auxiliary_fallback_allowed(&zones, &roles, &failed),
        );
        assert_eq!(frame.package_celsius, None);
        assert_eq!(frame.value(CpuMetricKind::SocCelsius), Some(26.85));
        assert_eq!(frame.value(CpuMetricKind::CriticalTripCelsius), None);

        // An unknown protection zone on the first round also withholds fallback.
        let mut unknown_roles = BTreeMap::new();
        let unknown = collect_zone_round(&zones, &blocked, &mut unknown_roles, |id| {
            if id == "fan" {
                fan()
            } else {
                Ok(ZoneParse::Ignored)
            }
        });
        assert!(!auxiliary_fallback_allowed(
            &zones,
            &unknown_roles,
            &unknown
        ));
        assert_eq!(
            frame_from_readings(&unknown.readings, &[], false).package_celsius,
            None
        );

        // A device exposing only fan-control zones can still use the fallback.
        let fan_only_zones = vec!["fan".to_owned()];
        let mut fan_roles = BTreeMap::new();
        let fan_only = collect_zone_round(&fan_only_zones, &blocked, &mut fan_roles, |_| fan());
        assert!(auxiliary_fallback_allowed(
            &fan_only_zones,
            &fan_roles,
            &fan_only
        ));
        let frame = frame_from_readings(
            &fan_only.readings,
            &[],
            auxiliary_fallback_allowed(&fan_only_zones, &fan_roles, &fan_only),
        );
        assert_eq!(frame.package_celsius, Some(26.85));
        assert_eq!(frame.value(CpuMetricKind::SocCelsius), None);
        assert_eq!(frame.value(CpuMetricKind::CriticalTripCelsius), None);
    }

    #[test]
    fn frame_maps_package_soc_and_critical_trip_without_fake_cores() {
        let cores = vec![CpuCoreSensors {
            core: 0,
            group: 0,
            processor: 0,
            efficient: false,
            ..Default::default()
        }];
        // TZ98 fan-control reading and TZ99 protection reading together.
        let readings = [reading(42.0, false, None), reading(55.0, true, Some(115.0))];
        let frame = frame_from_readings(&readings, &cores, false);
        assert_eq!(frame.state, SensorState::Ready);
        assert_eq!(frame.package_celsius, Some(55.0));
        assert_eq!(frame.package_source, Some(CpuSensorSource::Acpi));
        assert_eq!(frame.value(CpuMetricKind::SocCelsius), Some(42.0));
        assert_eq!(frame.value(CpuMetricKind::CriticalTripCelsius), Some(115.0));
        assert_eq!(frame.value(CpuMetricKind::ThermalLimitCelsius), None);
        assert_eq!(frame.cores.len(), 1);
        assert_eq!(frame.cores[0].clock_mhz, None);
        assert_eq!(frame.cores[0].celsius, None);
        assert!(frame.core_temperatures.is_empty());
        assert_eq!(frame.package_watts, None);

        // A single zone is never copied into both temperature fields.
        let single = frame_from_readings(&[reading(55.0, true, Some(115.0))], &cores, false);
        assert_eq!(single.package_celsius, Some(55.0));
        assert_eq!(single.value(CpuMetricKind::SocCelsius), None);
        assert_eq!(
            single.value(CpuMetricKind::CriticalTripCelsius),
            Some(115.0)
        );

        let fan_only = frame_from_readings(&[reading(40.0, false, None)], &cores, true);
        assert_eq!(fan_only.package_celsius, Some(40.0));
        assert_eq!(fan_only.value(CpuMetricKind::SocCelsius), None);
        assert_eq!(fan_only.value(CpuMetricKind::CriticalTripCelsius), None);

        let empty = frame_from_readings(&[], &cores, true);
        assert_eq!(empty.state, SensorState::NoData);
        assert_eq!(empty.package_celsius, None);
        assert_eq!(empty.package_source, Some(CpuSensorSource::Acpi));
        assert!(empty.metrics.is_empty());
    }

    #[test]
    fn parse_zone_fan_control_tz98_and_protection_tz99_match_documented_layout() {
        // TZ98: SoCTj fan-control zone, _PSV = 0, _AC0 = 323K. The active
        // trip point is not a protection limit and must not mark the zone.
        let fan = zone(Some(3300), Some(0), Some(0));
        assert!(!fan.thermal_protection);
        assert_eq!(fan.critical_celsius, None);

        // TZ99: _PSV = 378K, _CRT = 388K, _TC1 = 4, _TC2 = 3.
        let protection = zone(Some(3500), Some(3780), Some(3880));
        assert!(protection.thermal_protection);
        close(protection.critical_celsius.unwrap(), 114.85);

        let frame = frame_from_readings(&[fan, protection], &[], false);
        close(frame.package_celsius.unwrap(), 76.85);
        close(frame.value(CpuMetricKind::SocCelsius).unwrap(), 56.85);
        close(
            frame.value(CpuMetricKind::CriticalTripCelsius).unwrap(),
            114.85,
        );
        assert_eq!(frame.value(CpuMetricKind::ThermalLimitCelsius), None);
    }

    #[test]
    fn core_placeholders_keep_one_row_per_physical_core_and_efficiency() {
        let mut cpu = CpuInfo::default();
        cpu.logical = 3;
        cpu.cores = 2;
        cpu.threads = vec![
            CpuThread {
                group: 0,
                processor: 4,
                core: 1,
                ..Default::default()
            },
            CpuThread {
                group: 0,
                processor: 0,
                core: 0,
                efficient: true,
                ..Default::default()
            },
            CpuThread {
                group: 0,
                processor: 1,
                core: 0,
                efficient: true,
                ..Default::default()
            },
        ];
        let cores = core_placeholders(&cpu);
        assert_eq!(cores.len(), 2);
        assert_eq!(cores[0].core, 0);
        assert_eq!(cores[0].processor, 0);
        assert!(cores[0].efficient);
        assert_eq!(cores[1].core, 1);
        assert_eq!(cores[1].processor, 4);
        assert!(
            cores
                .iter()
                .all(|c| c.clock_mhz.is_none() && c.celsius.is_none())
        );
    }

    #[cfg(target_arch = "aarch64")]
    #[test]
    #[ignore = "targeted local WMI probe; needs LocalSystem for readings"]
    fn live_qcom_thermal_probe() {
        let zones = platform::discover_zones();
        println!("safe zones: {zones:?}");
        let wmi = platform::WmiZones::open();
        match wmi {
            Ok(wmi) => {
                for zone in &zones {
                    println!("{zone}: {:?}", wmi.read(zone));
                }
            }
            Err(code) => println!("WMI open failed: {:#010x}", code),
        }
    }
}
