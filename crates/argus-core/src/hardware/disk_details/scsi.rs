//! Bounded SCSI INQUIRY and LOG SENSE responses. ATA sectors never enter here.
use serde::{Deserialize, Serialize};

use super::DiskIdentity;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScsiIdentity {
    pub serial_number: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScsiCounter {
    pub write: bool,
    pub parameter: u16,
    pub value: u64,
}

#[cfg(any(windows, test))]
pub(super) fn serial(data: &[u8]) -> Option<ScsiIdentity> {
    if data.get(1) != Some(&0x80) {
        return None;
    }
    let len = u16::from_be_bytes(data.get(2..4)?.try_into().ok()?) as usize;
    Some(ScsiIdentity {
        serial_number: super::nvme::text(data.get(4..4 + len)?),
    })
}

#[cfg(any(windows, test))]
fn parameters(data: &[u8], page: u8) -> Option<Vec<(u16, &[u8])>> {
    if data.first()? & 0x7f != page || *data.get(1)? != 0 {
        return None;
    }
    let len = u16::from_be_bytes(data.get(2..4)?.try_into().ok()?) as usize;
    let mut rest = data.get(4..4 + len)?;
    let mut result = Vec::new();
    while !rest.is_empty() {
        let code = u16::from_be_bytes(rest.get(..2)?.try_into().ok()?);
        let len = *rest.get(3)? as usize;
        if result.iter().any(|(prior, _)| *prior == code) {
            return None;
        }
        result.push((code, rest.get(4..4 + len)?));
        rest = rest.get(4 + len..)?;
    }
    Some(result)
}

#[cfg(any(windows, test))]
pub(super) fn health(data: &[u8]) -> Option<(u8, u8, Option<f32>)> {
    let parameters = parameters(data, 0x2f)?;
    let (_, value) = parameters.iter().find(|(code, _)| *code == 0)?;
    Some((
        *value.first()?,
        *value.get(1)?,
        value.get(2).and_then(|t| temperature(*t)),
    ))
}

#[cfg(any(windows, test))]
pub(super) fn temperatures(data: &[u8]) -> Option<(Option<f32>, Option<f32>)> {
    let parameters = parameters(data, 0x0d)?;
    let reading = |code| {
        parameters
            .iter()
            .find(|(id, _)| *id == code)
            .and_then(|(_, value)| value.get(1))
            .and_then(|t| temperature(*t))
    };
    Some((reading(0), reading(1)))
}

#[cfg(any(windows, test))]
fn temperature(value: u8) -> Option<f32> {
    (value != 255).then_some(value as f32)
}

/// A dedicated temperature page takes precedence over the informational
/// exceptions page. In #989 both drives returned 1 C over VMD while their
/// NVMe logs read 53 C and 35 C. One degree is valid on other SCSI devices.
pub(super) fn current_temperature(
    identity: Option<&DiskIdentity>,
    driver: Option<&str>,
    dedicated: Option<f32>,
    exceptions: Option<f32>,
) -> Option<f32> {
    const MODELS: [&str; 2] = [
        "NVMe WDC PC SN530 SDBPNPZ-512G-1114",
        "NVMe SAMSUNG MZVLW256HEHP-000L2",
    ];
    let model = identity
        .filter(|i| i.bus == "raid")
        .and_then(|i| i.model.as_deref());
    if driver.is_some_and(|d| d.eq_ignore_ascii_case("iaStorVD"))
        && model.is_some_and(|m| MODELS.iter().any(|known| m.eq_ignore_ascii_case(known)))
    {
        let valid = |&t: &f32| t != 1.;
        return dedicated.filter(valid).or(exceptions.filter(valid));
    }
    dedicated.or(exceptions)
}

#[cfg(any(windows, test))]
pub(super) fn counters(data: &[u8], write: bool) -> Option<Vec<ScsiCounter>> {
    let mut result = Vec::new();
    for (parameter, value) in parameters(data, if write { 2 } else { 3 })? {
        if parameter <= 6 && !value.is_empty() && value.len() <= 8 {
            result.push(ScsiCounter {
                write,
                parameter,
                value: value
                    .iter()
                    .fold(0u64, |sum, byte| (sum << 8) | *byte as u64),
            });
        }
    }
    Some(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hardware::disk_details::{DiskDetails, SmartSource};

    const WD: &str = "NVMe WDC PC SN530 SDBPNPZ-512G-1114";
    const SAMSUNG: &str = "NVMe SAMSUNG MZVLW256HEHP-000L2";

    #[test]
    fn vmd_temperature_uses_the_other_page_only_when_it_is_usable() {
        for model in [WD, SAMSUNG] {
            let identity = DiskIdentity {
                model: Some(model.to_ascii_lowercase()),
                bus: "raid".into(),
                ..Default::default()
            };
            let read = |page, fallback| {
                current_temperature(Some(&identity), Some("IASTORVD"), page, fallback)
            };
            assert_eq!(read(Some(1.), Some(1.)), None);
            assert_eq!(read(Some(1.), None), None);
            assert_eq!(read(None, Some(1.)), None);
            assert_eq!(read(Some(1.), Some(35.)), Some(35.));
            assert_eq!(read(Some(53.), Some(1.)), Some(53.));
            assert_eq!(read(Some(0.), Some(53.)), Some(0.));
            assert_eq!(read(Some(35.), Some(53.)), Some(35.));
        }
    }

    #[test]
    fn vmd_exception_requires_the_full_identity_and_preserves_other_health_fields() {
        let reply = |model: &str, bus: &str, driver: Option<&str>, source: SmartSource| {
            let mut details: DiskDetails = serde_json::from_value(serde_json::json!({
                "identity": {"model": model, "bus": bus},
                "driver": driver,
                "smartHealth": {
                    "source": source, "predictFailure": true, "attributes": [],
                    "scsiAsc": 93, "scsiAscq": 1,
                    "temperatureCelsius": 1, "temperatureLimitCelsius": 60,
                    "counters": [{"write": true, "parameter": 6, "value": 12}]
                }
            }))
            .unwrap();
            details.refresh_legacy_health();
            details.refresh_legacy_health();
            let health = details.smart_health.unwrap();
            assert_eq!(health.temperature_limit_celsius, Some(60.));
            assert_eq!(health.predict_failure, Some(true));
            assert_eq!((health.scsi_asc, health.scsi_ascq), (Some(93), Some(1)));
            assert_eq!(health.counters[0].value, 12);
            health.temperature_celsius
        };
        let vmd = Some("iaStorVD");
        let scsi = SmartSource::Scsi;
        assert_eq!(reply(WD, "raid", vmd, scsi), None);
        assert_eq!(reply(SAMSUNG, "raid", vmd, scsi), None);
        for (model, bus, driver, source) in [
            ("NVMe WDC PC SN530 SDBPNPZ-512G-1115", "raid", vmd, scsi),
            ("NVMe SAMSUNG MZVLW256HEHP-000L2A", "raid", vmd, scsi),
            ("Contoso SATA", "raid", vmd, scsi),
            (WD, "scsi", vmd, scsi),
            (WD, "raid", Some("iaStorAC"), scsi),
            (WD, "raid", None, scsi),
            (SAMSUNG, "raid", vmd, SmartSource::Ata),
        ] {
            assert_eq!(reply(model, bus, driver, source), Some(1.));
        }
        assert_eq!(current_temperature(None, vmd, None, Some(1.)), Some(1.));
    }

    #[test]
    fn scsi_pages_keep_unknown_temperatures_and_reject_truncation() {
        let health_page = [0x2f, 0, 0, 7, 0, 0, 0, 3, 0x5d, 1, 255];
        assert_eq!(health(&health_page), Some((0x5d, 1, None)));
        for len in 0..health_page.len() {
            assert!(health(&health_page[..len]).is_none());
        }
        assert!(health(&[0; 16]).is_none());
        let temp = [0x0d, 0, 0, 12, 0, 0, 0, 2, 0, 0, 0, 1, 0, 2, 0, 60];
        assert_eq!(temperatures(&temp), Some((Some(0.), Some(60.))));
        let read = [3, 0, 0, 12, 0, 6, 0, 8, 1, 0, 0, 0, 0, 0, 0, 1];
        assert_eq!(counters(&read, false).unwrap()[0].value, (1u64 << 56) | 1);
        assert!(counters(&read, true).is_none());
    }
}
