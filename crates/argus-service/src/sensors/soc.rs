//! ARM64 Qualcomm processor temperature through exact ACPI thermal-zone objects.
//!
//! Only PnP devices whose hardware ID is in [`SAFE_THERMAL_HIDS`] are asked
//! for. In particular this never touches `ACPI\ThermalZone` devices: some
//! firmware leaves low `_PSV` trip points there, and evaluating `_TMP` on
//! those can latch passive throttling until reboot (issue #218). Each WMI
//! read names one exact object path; the thermal-zone class is never
//! enumerated and no filter or query is sent for any other zone.

use std::collections::BTreeMap;

use argus_core::hardware::{
    CpuCoreSensors, CpuInfo, CpuMetricKind, CpuSensorSource, CpuSensors, SensorState,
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
const MIN_TRIP_CELSIUS: f32 = 20.0;
const MAX_TRIP_CELSIUS: f32 = 125.0;

#[derive(Clone, Copy, Debug, PartialEq)]
struct ZoneReading {
    current_celsius: f32,
    /// A valid `_PSV` or `_CRT` marks a thermal-protection zone. A zone with
    /// neither (such as `_SB.TZ98`, the SoC fan-control zone on `QCOM0C5A`)
    /// is auxiliary and never supplies the package temperature limit.
    thermal_protection: bool,
    critical_celsius: Option<f32>,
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

fn valid_trip(raw: Option<u32>) -> Option<f32> {
    raw.and_then(tenths_kelvin_to_celsius)
        .filter(|c| (MIN_TRIP_CELSIUS..=MAX_TRIP_CELSIUS).contains(c))
}

fn parse_zone(
    current: Option<u32>,
    passive: Option<u32>,
    critical: Option<u32>,
) -> Option<ZoneReading> {
    let current_celsius = tenths_kelvin_to_celsius(current?)?;
    let passive_celsius = valid_trip(passive);
    let raw_critical = valid_trip(critical);
    // A protection zone can expose either threshold; `_PSV` alone is enough.
    let thermal_protection = passive_celsius.is_some() || raw_critical.is_some();
    let critical_celsius = raw_critical.filter(|c| *c >= current_celsius);
    Some(ZoneReading {
        current_celsius,
        thermal_protection,
        critical_celsius,
    })
}

/// Protection zones supply the package temperature, and only their lowest
/// critical trip point is the ACPI critical limit. A fan-control zone with no
/// protection trip points is exposed separately as the SoC temperature. If a
/// device exposes no protection zone, the auxiliary zone may stand in for the
/// package reading but is never duplicated into the SoC metric.
fn aggregate(readings: &[ZoneReading]) -> Aggregated {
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
    } else {
        (auxiliary, None)
    };
    Aggregated {
        package_celsius,
        soc_celsius,
        critical_celsius: critical,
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

fn frame_from_readings(readings: &[ZoneReading], cores: &[CpuCoreSensors]) -> CpuSensors {
    let summary = aggregate(readings);
    let Some(current) = summary.package_celsius else {
        return CpuSensors::unavailable(SensorState::NoData);
    };
    let mut frame = CpuSensors {
        state: SensorState::Ready,
        package_celsius: Some(current),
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
    use std::time::{Duration, Instant};
    use windows::Win32::Devices::DeviceAndDriverInstallation::{
        CM_GETIDLIST_DONOTGENERATE, CM_GETIDLIST_FILTER_PRESENT, CM_Get_Device_ID_List_SizeW,
        CM_Get_Device_ID_ListW, CR_BUFFER_SMALL, CR_SUCCESS,
    };
    use windows::Win32::Foundation::RPC_E_CHANGED_MODE;
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
        CoInitializeSecurity, CoSetProxyBlanket, CoUninitialize, EOAC_NONE,
        RPC_C_AUTHN_LEVEL_DEFAULT, RPC_C_IMP_LEVEL_IMPERSONATE,
    };
    use windows::Win32::System::Variant::{
        VARIANT, VT_I1, VT_I2, VT_I4, VT_I8, VT_INT, VT_UI1, VT_UI2, VT_UI4, VT_UI8, VT_UINT,
        VariantClear,
    };
    use windows::Win32::System::Wmi::{
        IWbemClassObject, IWbemContext, IWbemLocator, IWbemServices, WBEM_FLAG_RETURN_WBEM_COMPLETE,
    };
    use windows::core::{BSTR, GUID, PCWSTR, w};

    const RETRY: Duration = Duration::from_secs(30);
    const MAX_DEVICE_LIST_BYTES: usize = 64 * 1024;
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

    pub(super) fn discover_zones() -> Vec<String> {
        const FLAGS: u32 = CM_GETIDLIST_FILTER_PRESENT | CM_GETIDLIST_DONOTGENERATE;
        for _ in 0..3 {
            let mut size = 0;
            if unsafe { CM_Get_Device_ID_List_SizeW(&mut size, w!("ACPI"), FLAGS) } != CR_SUCCESS {
                return Vec::new();
            }
            if size == 0 || size as usize > MAX_DEVICE_LIST_BYTES {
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
                    RPC_C_AUTHN_LEVEL_DEFAULT,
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
                    0,
                    &BSTR::default(),
                    None::<&IWbemContext>,
                )
            }
            .map_err(win_code)?;
            let _ = unsafe {
                CoSetProxyBlanket(
                    &services,
                    10, // RPC_C_AUTHN_WINNT
                    0,  // RPC_C_AUTHZ_NONE
                    PCWSTR::null(),
                    RPC_C_AUTHN_LEVEL_DEFAULT,
                    RPC_C_IMP_LEVEL_IMPERSONATE,
                    None,
                    EOAC_NONE,
                )
            };
            Ok(Self {
                services,
                _com: com,
            })
        }

        /// Reads one exact instance; Ok(None) means the object existed but
        /// carried no valid temperature.
        pub(super) fn read(&self, instance_name: &str) -> Result<Option<ZoneReading>, u32> {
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
                return Ok(None);
            };
            let current = property_number(&object, w!("CurrentTemperature"));
            let passive = property_number(&object, w!("PassiveTripPoint"));
            let critical = property_number(&object, w!("CriticalTripPoint"));
            Ok(parse_zone(current, passive, critical))
        }
    }

    pub(in crate::sensors) struct QcomReader {
        zones: Vec<String>,
        wmi: WmiZones,
        cores: Vec<CpuCoreSensors>,
        last_discovery: Instant,
        last_error: Option<u32>,
    }

    impl QcomReader {
        pub fn open() -> Result<Self, SensorState> {
            let zones = discover_zones();
            if zones.is_empty() {
                return Err(SensorState::Unsupported);
            }
            let cpu = argus_core::hardware::cpu_info();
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
                    return Err(SensorState::NoData);
                }
            };
            Ok(Self {
                zones,
                wmi,
                cores,
                last_discovery: Instant::now(),
                last_error: None,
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
            let mut readings = Vec::with_capacity(self.zones.len());
            let mut first_error = None;
            for zone in &self.zones {
                match self.wmi.read(zone) {
                    Ok(Some(reading)) => readings.push(reading),
                    Ok(None) => {}
                    Err(code) => {
                        first_error = first_error.or(Some(code));
                    }
                }
            }
            if readings.is_empty() {
                if let Some(code) = first_error
                    && self.last_error != Some(code)
                {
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
                return CpuSensors::unavailable(SensorState::NoData);
            }
            self.last_error = None;
            frame_from_readings(&readings, &self.cores)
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

    #[test]
    fn zone_values_use_tenths_kelvin_and_reject_sentinels() {
        let reading = parse_zone(Some(3000), Some(0), Some(0)).unwrap();
        close(reading.current_celsius, 26.85);
        assert_eq!(reading.critical_celsius, None);
        assert!(!reading.thermal_protection);

        // QCOM0C5A TZ99: _PSV = 378K, _CRT = 388K.
        let reading = parse_zone(Some(3500), Some(3780), Some(3880)).unwrap();
        close(reading.current_celsius, 76.85);
        close(reading.critical_celsius.unwrap(), 114.85);
        assert!(reading.thermal_protection);

        // A valid passive trip point alone still marks a protection zone.
        let reading = parse_zone(Some(3500), Some(3780), Some(0)).unwrap();
        assert!(reading.thermal_protection);
        assert_eq!(reading.critical_celsius, None);

        for (current, passive, critical) in [
            (None, Some(0), Some(3880)),
            (Some(0), Some(0), Some(3880)),
            (Some(u32::MAX), Some(0), Some(3880)),
            (Some(500), Some(0), Some(3880)),
            (Some(5000), Some(0), Some(3880)),
        ] {
            assert_eq!(
                parse_zone(current, passive, critical),
                None,
                "{current:?}/{passive:?}/{critical:?}"
            );
        }
        let reading = parse_zone(Some(3000), Some(3000), Some(3500)).unwrap();
        close(reading.critical_celsius.unwrap(), 76.85);
        for (current, passive, critical) in [
            (Some(3000), Some(0), Some(2500)),
            (Some(3900), Some(0), Some(3500)),
            (Some(3000), Some(0), Some(1500)),
        ] {
            let reading = parse_zone(current, passive, critical).unwrap();
            assert_eq!(
                reading.critical_celsius, None,
                "{current:?}/{passive:?}/{critical:?}"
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
            aggregate(&readings),
            Aggregated {
                package_celsius: Some(61.25),
                soc_celsius: Some(58.5),
                critical_celsius: Some(105.0),
            }
        );
        // A lone protection zone does not duplicate its value as SoC.
        assert_eq!(
            aggregate(&[reading(55.0, true, Some(115.0))]),
            Aggregated {
                package_celsius: Some(55.0),
                soc_celsius: None,
                critical_celsius: Some(115.0),
            }
        );
        // A lone fan-control zone can stand in for package, but never limit.
        assert_eq!(
            aggregate(&[reading(40.0, false, None)]),
            Aggregated {
                package_celsius: Some(40.0),
                soc_celsius: None,
                critical_celsius: None,
            }
        );
        assert_eq!(aggregate(&[]), Aggregated::default());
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
        let frame = frame_from_readings(&readings, &cores);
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
        let single = frame_from_readings(&[reading(55.0, true, Some(115.0))], &cores);
        assert_eq!(single.package_celsius, Some(55.0));
        assert_eq!(single.value(CpuMetricKind::SocCelsius), None);
        assert_eq!(
            single.value(CpuMetricKind::CriticalTripCelsius),
            Some(115.0)
        );

        let fan_only = frame_from_readings(&[reading(40.0, false, None)], &cores);
        assert_eq!(fan_only.package_celsius, Some(40.0));
        assert_eq!(fan_only.value(CpuMetricKind::SocCelsius), None);
        assert_eq!(fan_only.value(CpuMetricKind::CriticalTripCelsius), None);

        let empty = frame_from_readings(&[], &cores);
        assert_eq!(empty.state, SensorState::NoData);
        assert_eq!(empty.package_celsius, None);
        assert_eq!(empty.package_source, None);
        assert!(empty.metrics.is_empty());
    }

    #[test]
    fn parse_zone_fan_control_tz98_and_protection_tz99_match_documented_layout() {
        // TZ98: SoCTj fan-control zone, _PSV = 0, _AC0 = 323K. The active
        // trip point is not a protection limit and must not mark the zone.
        let fan = parse_zone(Some(3300), Some(0), Some(0)).unwrap();
        assert!(!fan.thermal_protection);
        assert_eq!(fan.critical_celsius, None);

        // TZ99: _PSV = 378K, _CRT = 388K, _TC1 = 4, _TC2 = 3.
        let protection = parse_zone(Some(3500), Some(3780), Some(3880)).unwrap();
        assert!(protection.thermal_protection);
        close(protection.critical_celsius.unwrap(), 114.85);

        let frame = frame_from_readings(&[fan, protection], &[]);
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
