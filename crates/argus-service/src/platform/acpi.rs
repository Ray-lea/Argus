//! ACPI Specification path normalization, Microsoft WDK `ACPI_EVAL_OUTPUT_BUFFER`
//! decoding, and Windows `ACPI_HAL\PNP0C08` device-node PDO discovery.
//!
//! Output arguments follow the published WDK `acpiioct.h` `ACPI_METHOD_ARGUMENT`
//! encoding (`0` integer, `1` string, `2` buffer, `3` package).

use std::mem::size_of;

use windows::Win32::Devices::DeviceAndDriverInstallation::{
    CM_GETIDLIST_DONOTGENERATE, CM_GETIDLIST_FILTER_ENUMERATOR, CM_GETIDLIST_FILTER_PRESENT,
    CM_Get_DevNode_PropertyW, CM_Get_Device_ID_List_SizeW, CM_Get_Device_ID_ListW,
    CM_LOCATE_DEVNODE_NORMAL, CM_Locate_DevNodeW, CM_MapCrToWin32Err, CONFIGRET, CR_BUFFER_SMALL,
    CR_SUCCESS,
};
use windows::Win32::Devices::Properties::{
    DEVPKEY_Device_PDOName, DEVPROP_TYPE_STRING, DEVPROPTYPE,
};
use windows::Win32::Foundation::{
    ERROR_BAD_FORMAT, ERROR_FILE_NOT_FOUND, ERROR_INVALID_PARAMETER,
};
use windows::Win32::System::SystemInformation::{FIRMWARE_TABLE_PROVIDER, GetSystemFirmwareTable};
use windows::core::{PCWSTR, w};

use crate::util::Result;

const ACPI_PROVIDER: FIRMWARE_TABLE_PROVIDER =
    FIRMWARE_TABLE_PROVIDER(u32::from_be_bytes(*b"ACPI"));

/// Maximum normalized ACPI path length accepted by [`normalize_path`].
pub const PATH_MAX: usize = 255;

/// WDK `ACPI_EVAL_OUTPUT_BUFFER_SIGNATURE` (`"AeoB"`).
pub const OUTPUT_SIGNATURE: u32 = 0x426F_6541;

// Windows WDK `acpiioct.h` ACPI_METHOD_ARGUMENT_* type codes.
const ARGUMENT_INTEGER: u16 = 0;
const ARGUMENT_STRING: u16 = 1;
const ARGUMENT_BUFFER: u16 = 2;
const ARGUMENT_PACKAGE: u16 = 3;

/// One decoded argument of a Windows WDK `ACPI_EVAL_OUTPUT_BUFFER`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    /// An integer argument (`ACPI_METHOD_ARGUMENT_INTEGER`, type `0`).
    Integer(u64),
    /// A NUL-terminated string argument (`ACPI_METHOD_ARGUMENT_STRING`, type `1`).
    Text(String),
    /// A raw byte buffer argument (`ACPI_METHOD_ARGUMENT_BUFFER`, type `2`).
    Bytes(Vec<u8>),
    /// A package argument (`ACPI_METHOD_ARGUMENT_PACKAGE`, type `3`) as raw bytes.
    Package(Vec<u8>),
    /// An unrecognized argument type preserved with its raw payload.
    Other(u16, Vec<u8>),
}

/// Normalizes an ACPI namespace path per ACPI Specification §5.3: strips an
/// optional leading `\`, splits on `.`, uppercases each 1..=4 byte ASCII
/// `NameSeg`, and right-pads shorter segments with `_`.
pub fn normalize_path(path: &str) -> Result<String> {
    let trimmed = path.strip_prefix('\\').unwrap_or(path);
    if trimmed.is_empty() {
        return Err(ERROR_INVALID_PARAMETER.0);
    }
    let mut normalized = String::new();
    for (index, segment) in trimmed.split('.').enumerate() {
        if segment.is_empty()
            || segment.len() > 4
            || !segment
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_')
        {
            return Err(ERROR_INVALID_PARAMETER.0);
        }
        if index > 0 {
            normalized.push('.');
        }
        for byte in segment.bytes() {
            normalized.push((byte as char).to_ascii_uppercase());
        }
        for _ in segment.len()..4 {
            normalized.push('_');
        }
    }
    if normalized.len() > PATH_MAX {
        return Err(ERROR_INVALID_PARAMETER.0);
    }
    Ok(normalized)
}

/// Decodes every argument from a raw Windows WDK `ACPI_EVAL_OUTPUT_BUFFER`.
pub fn parse_output_buffer(buffer: &[u8]) -> Result<Vec<Answer>> {
    if buffer.len() < 0x10 {
        return Err(ERROR_BAD_FORMAT.0);
    }
    let signature = u32::from_le_bytes(buffer[0..4].try_into().unwrap());
    if signature != OUTPUT_SIGNATURE {
        return Err(ERROR_BAD_FORMAT.0);
    }
    let length = u32::from_le_bytes(buffer[4..8].try_into().unwrap()) as usize;
    let count = u32::from_le_bytes(buffer[8..12].try_into().unwrap()) as usize;
    if count == 0 || length < 0x10 || length > buffer.len() {
        return Err(ERROR_BAD_FORMAT.0);
    }
    let mut cursor = 0x0C;
    let mut answers = Vec::with_capacity(count.min(32));
    for _ in 0..count {
        if cursor + 4 > length {
            return Err(ERROR_BAD_FORMAT.0);
        }
        let kind = u16::from_le_bytes(buffer[cursor..cursor + 2].try_into().unwrap());
        let data_len = u16::from_le_bytes(buffer[cursor + 2..cursor + 4].try_into().unwrap()) as usize;
        let data = cursor + 4;
        let end = data.checked_add(data_len).ok_or(ERROR_BAD_FORMAT.0)?;
        if end > length {
            return Err(ERROR_BAD_FORMAT.0);
        }
        let raw = &buffer[data..end];
        let answer = match kind {
            ARGUMENT_INTEGER => {
                let mut value = 0u64;
                for (index, byte) in raw.iter().take(size_of::<u64>()).enumerate() {
                    value |= (*byte as u64) << (index * 8);
                }
                Answer::Integer(value)
            }
            ARGUMENT_STRING => {
                let text = raw.split(|byte| *byte == 0).next().unwrap_or(&[]);
                Answer::Text(String::from_utf8_lossy(text).into_owned())
            }
            ARGUMENT_BUFFER => Answer::Bytes(raw.to_vec()),
            ARGUMENT_PACKAGE => Answer::Package(raw.to_vec()),
            other => Answer::Other(other, raw.to_vec()),
        };
        answers.push(answer);
        // WDK ACPI_METHOD_ARGUMENT_LENGTH(DataLength) = 4 + max(4, DataLength).
        let stride = 4 + data_len.max(4);
        cursor = cursor.checked_add(stride).ok_or(ERROR_BAD_FORMAT.0)?;
    }
    Ok(answers)
}

/// Decodes the first argument from a raw Windows WDK `ACPI_EVAL_OUTPUT_BUFFER`.
pub fn parse_first(buffer: &[u8]) -> Result<Answer> {
    parse_output_buffer(buffer)?
        .into_iter()
        .next()
        .ok_or(ERROR_BAD_FORMAT.0)
}

fn checked(code: CONFIGRET) -> Result<()> {
    if code == CR_SUCCESS {
        Ok(())
    } else {
        Err(unsafe { CM_MapCrToWin32Err(code, 31) })
    }
}

/// Discovers the NT physical device object name (for example `\Device\0000003c`)
/// of the present `ACPI_HAL\PNP0C08` device node via Configuration Manager.
pub fn discover_hal_pdo() -> Result<String> {
    const FLAGS: u32 = CM_GETIDLIST_FILTER_ENUMERATOR
        | CM_GETIDLIST_FILTER_PRESENT
        | CM_GETIDLIST_DONOTGENERATE;
    for _ in 0..3 {
        let mut size = 0u32;
        checked(unsafe { CM_Get_Device_ID_List_SizeW(&mut size, w!("ACPI_HAL"), FLAGS) })?;
        if size == 0 || size > 32 * 1024 {
            return Err(ERROR_FILE_NOT_FOUND.0);
        }
        let mut ids = vec![0u16; size as usize];
        let result = unsafe { CM_Get_Device_ID_ListW(w!("ACPI_HAL"), &mut ids, FLAGS) };
        if result == CR_BUFFER_SMALL {
            continue;
        }
        checked(result)?;
        let mut offset = 0;
        while offset < ids.len() && ids[offset] != 0 {
            let len = ids[offset..]
                .iter()
                .position(|&c| c == 0)
                .ok_or(ERROR_FILE_NOT_FOUND.0)?;
            let instance = String::from_utf16_lossy(&ids[offset..offset + len]);
            if instance
                .get(..16)
                .is_some_and(|prefix| prefix.eq_ignore_ascii_case(r"ACPI_HAL\PNP0C08"))
            {
                let mut node = 0u32;
                checked(unsafe {
                    CM_Locate_DevNodeW(
                        &mut node,
                        PCWSTR(ids[offset..].as_ptr()),
                        CM_LOCATE_DEVNODE_NORMAL,
                    )
                })?;
                return read_pdo_name(node);
            }
            offset += len + 1;
        }
        return Err(ERROR_FILE_NOT_FOUND.0);
    }
    Err(ERROR_FILE_NOT_FOUND.0)
}

fn read_pdo_name(node: u32) -> Result<String> {
    let mut wide = [0u16; 260];
    let mut size = (wide.len() * size_of::<u16>()) as u32;
    let mut kind = DEVPROPTYPE::default();
    checked(unsafe {
        CM_Get_DevNode_PropertyW(
            node,
            &DEVPKEY_Device_PDOName,
            &mut kind,
            Some(wide.as_mut_ptr().cast()),
            &mut size,
            0,
        )
    })?;
    if kind != DEVPROP_TYPE_STRING || size < 2 {
        return Err(ERROR_BAD_FORMAT.0);
    }
    let units = (size as usize / size_of::<u16>()).min(wide.len());
    let len = wide[..units]
        .iter()
        .position(|&c| c == 0)
        .unwrap_or(units);
    Ok(String::from_utf16_lossy(&wide[..len]))
}

/// One PCIe ECAM allocation entry decoded from the ACPI `MCFG` table
/// (PCI Firmware Specification §4.1.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct McfgAllocation {
    /// Physical base address of the enhanced configuration space (`ECAM`).
    pub base_address: u64,
    /// PCI segment group number (`0` on single-segment systems).
    pub segment: u16,
    /// First bus number covered by this range.
    pub start_bus: u8,
    /// Last bus number (inclusive) covered by this range.
    pub end_bus: u8,
}

/// Preferred platform power profile reported by ACPI `FACP` (`FADT` byte 45).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PmProfile {
    Unspecified,
    Desktop,
    Mobile,
    Workstation,
    EnterpriseServer,
    SohoServer,
    AppliancePc,
    PerformanceServer,
    Tablet,
    Other(u8),
}

impl PmProfile {
    pub const fn from_raw(raw: u8) -> Self {
        match raw {
            0 => Self::Unspecified,
            1 => Self::Desktop,
            2 => Self::Mobile,
            3 => Self::Workstation,
            4 => Self::EnterpriseServer,
            5 => Self::SohoServer,
            6 => Self::AppliancePc,
            7 => Self::PerformanceServer,
            8 => Self::Tablet,
            other => Self::Other(other),
        }
    }
}

/// Summary fields extracted from the ACPI Fixed ACPI Description Table (`FACP`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FadtSummary {
    pub revision: u8,
    pub preferred_pm_profile: PmProfile,
    pub smi_cmd_port: u32,
    pub pm_timer_port: u32,
    pub flags: u32,
}

/// Reads an ACPI firmware table by 4-byte ASCII signature (for example `*b"MCFG"`
/// or `*b"FACP"`) using unprivileged Windows `GetSystemFirmwareTable`.
pub fn read_firmware_table(signature: [u8; 4]) -> Result<Vec<u8>> {
    let table_id = u32::from_le_bytes(signature);
    let size = unsafe { GetSystemFirmwareTable(ACPI_PROVIDER, table_id, None) };
    if !(36..=4 * 1024 * 1024).contains(&size) {
        return Err(ERROR_FILE_NOT_FOUND.0);
    }
    let mut buf = vec![0u8; size as usize];
    let written = unsafe { GetSystemFirmwareTable(ACPI_PROVIDER, table_id, Some(&mut buf)) };
    if written < 36 {
        return Err(ERROR_FILE_NOT_FOUND.0);
    }
    buf.truncate(written as usize);
    Ok(buf)
}

/// Parses PCIe ECAM allocation entries from a raw ACPI `MCFG` table.
pub fn parse_mcfg(table: &[u8]) -> Result<Vec<McfgAllocation>> {
    if table.len() < 44 || &table[0..4] != b"MCFG" {
        return Err(ERROR_BAD_FORMAT.0);
    }
    let declared = u32::from_le_bytes(table[4..8].try_into().unwrap()) as usize;
    let end = declared.min(table.len());
    if end < 44 {
        return Err(ERROR_BAD_FORMAT.0);
    }
    let entries = &table[44..end];
    let mut out = Vec::with_capacity(entries.len() / 16);
    for chunk in entries.as_chunks::<16>().0 {
        out.push(McfgAllocation {
            base_address: u64::from_le_bytes(chunk[0..8].try_into().unwrap()),
            segment: u16::from_le_bytes(chunk[8..10].try_into().unwrap()),
            start_bus: chunk[10],
            end_bus: chunk[11],
        });
    }
    Ok(out)
}

/// Reads and parses the host's ACPI `MCFG` table (PCIe ECAM ranges) without a driver.
pub fn read_mcfg() -> Result<Vec<McfgAllocation>> {
    parse_mcfg(&read_firmware_table(*b"MCFG")?)
}

/// Parses summary fields from a raw ACPI `FACP` (`FADT`) table.
pub fn parse_fadt(table: &[u8]) -> Result<FadtSummary> {
    if table.len() < 116 || &table[0..4] != b"FACP" {
        return Err(ERROR_BAD_FORMAT.0);
    }
    Ok(FadtSummary {
        revision: table[8],
        preferred_pm_profile: PmProfile::from_raw(table[45]),
        smi_cmd_port: u32::from_le_bytes(table[48..52].try_into().unwrap()),
        pm_timer_port: u32::from_le_bytes(table[76..80].try_into().unwrap()),
        flags: u32::from_le_bytes(table[112..116].try_into().unwrap()),
    })
}

/// Reads and parses the host's ACPI `FACP` (`FADT`) table without a driver.
pub fn read_fadt() -> Result<FadtSummary> {
    parse_fadt(&read_firmware_table(*b"FACP")?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encode_output(args: &[(u16, &[u8])]) -> Vec<u8> {
        let mut out = vec![0u8; 0x0C];
        out[0..4].copy_from_slice(&OUTPUT_SIGNATURE.to_le_bytes());
        out[8..12].copy_from_slice(&(args.len() as u32).to_le_bytes());
        for &(kind, data) in args {
            out.extend_from_slice(&kind.to_le_bytes());
            out.extend_from_slice(&(data.len() as u16).to_le_bytes());
            out.extend_from_slice(data);
            out.resize(out.len() + 4usize.saturating_sub(data.len()), 0);
        }
        let total = out.len() as u32;
        out[4..8].copy_from_slice(&total.to_le_bytes());
        out
    }

    #[test]
    fn path_normalization_uppercases_and_pads_namesegs() {
        assert_eq!(
            normalize_path(r"\_SB.PCI0.LPCB.EC0._TMP").unwrap(),
            "_SB_.PCI0.LPCB.EC0_._TMP"
        );
        assert_eq!(normalize_path("_TZ.TZ00._TMP").unwrap(), "_TZ_.TZ00._TMP");
        for bad in ["", "\\", "TOOLONG", "_SB.._TMP", "_SB.A-B"] {
            assert_eq!(normalize_path(bad), Err(ERROR_INVALID_PARAMETER.0));
        }
    }

    #[test]
    fn output_buffer_decodes_integer_string_buffer_and_package_arguments() {
        let raw = encode_output(&[
            (ARGUMENT_INTEGER, &3132u32.to_le_bytes()),
            (ARGUMENT_STRING, b"OK\0"),
            (ARGUMENT_BUFFER, &[0xDE, 0xAD, 0xBE, 0xEF]),
            (ARGUMENT_PACKAGE, &[1, 2, 3]),
        ]);
        assert_eq!(
            parse_output_buffer(&raw).unwrap(),
            vec![
                Answer::Integer(3132),
                Answer::Text("OK".to_string()),
                Answer::Bytes(vec![0xDE, 0xAD, 0xBE, 0xEF]),
                Answer::Package(vec![1, 2, 3]),
            ]
        );
        assert_eq!(parse_first(&raw).unwrap(), Answer::Integer(3132));
    }

    #[test]
    fn invalid_signature_or_truncated_output_buffer_is_rejected() {
        assert_eq!(parse_output_buffer(&[0u8; 8]), Err(ERROR_BAD_FORMAT.0));
        let mut bad = encode_output(&[(ARGUMENT_INTEGER, &1u32.to_le_bytes())]);
        bad[0] = 0;
        assert_eq!(parse_output_buffer(&bad), Err(ERROR_BAD_FORMAT.0));
    }

    #[test]
    fn mcfg_and_fadt_parsers_decode_standard_acpi_tables() {
        let mut mcfg = vec![0u8; 44 + 16];
        mcfg[0..4].copy_from_slice(b"MCFG");
        let mcfg_len = mcfg.len() as u32;
        mcfg[4..8].copy_from_slice(&mcfg_len.to_le_bytes());
        mcfg[44..52].copy_from_slice(&0xE000_0000u64.to_le_bytes());
        mcfg[52..54].copy_from_slice(&0u16.to_le_bytes());
        mcfg[54] = 0;
        mcfg[55] = 0xFF;
        assert_eq!(
            parse_mcfg(&mcfg).unwrap(),
            vec![McfgAllocation {
                base_address: 0xE000_0000,
                segment: 0,
                start_bus: 0,
                end_bus: 0xFF,
            }]
        );
        assert_eq!(parse_mcfg(&[0u8; 16]), Err(ERROR_BAD_FORMAT.0));

        let mut fadt = vec![0u8; 116];
        fadt[0..4].copy_from_slice(b"FACP");
        fadt[8] = 6;
        fadt[45] = 2; // Mobile
        fadt[48..52].copy_from_slice(&0xB2u32.to_le_bytes());
        fadt[76..80].copy_from_slice(&0x1808u32.to_le_bytes());
        fadt[112..116].copy_from_slice(&0x0020_0001u32.to_le_bytes());
        let parsed = parse_fadt(&fadt).unwrap();
        assert_eq!(parsed.revision, 6);
        assert_eq!(parsed.preferred_pm_profile, PmProfile::Mobile);
        assert_eq!(parsed.smi_cmd_port, 0xB2);
        assert_eq!(parsed.pm_timer_port, 0x1808);
        assert_eq!(parsed.flags, 0x0020_0001);
    }
}
