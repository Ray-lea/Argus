//! Fixed, read-only Windows/ATA/SAT/SCSI health queries. No command bytes or
//! device paths come from IPC; callers supply only a PhysicalDrive number.
#[cfg(any(windows, test))]
use std::mem::{offset_of, size_of};
#[cfg(windows)]
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
#[cfg(windows)]
use windows::Win32::Foundation::{GENERIC_READ, GENERIC_WRITE, HANDLE};
#[cfg(windows)]
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
#[cfg(windows)]
use windows::Win32::System::IO::DeviceIoControl;
#[cfg(windows)]
use windows::core::PCWSTR;

#[cfg(windows)]
use super::io::record;
use super::{AtaAttribute, ScsiCounter};
#[cfg(any(windows, test))]
use super::{DiskResult, Failure};

#[cfg(any(windows, test))]
type Result<T> = DiskResult<T>;
#[cfg(all(test, not(windows)))]
use super::DiskQueryState;
#[cfg(windows)]
use super::usb::UsbDevice;
#[cfg(windows)]
use super::usb_bridge::{self, Bridge, Outcome, Plan};
#[cfg(windows)]
use super::{DiskDetails, DiskQuery, DiskQueryState, ata, scsi};
#[cfg(windows)]
use crate::util::{OwnedHandle, wide};

#[cfg(windows)]
const PREDICT_FAILURE: u32 = 0x002d1100;
#[cfg(windows)]
const ATA_PASS_THROUGH: u32 = 0x0004d02c;
#[cfg(windows)]
const SCSI_PASS_THROUGH: u32 = 0x0004d004;
#[cfg(windows)]
const SENSE_SIZE: usize = 64;
#[cfg(windows)]
const BUDGET: Duration = Duration::from_secs(20);
/// Each pass-through command's timeout: one that takes this long timed out.
#[cfg(windows)]
const COMMAND_LIMIT: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SmartSource {
    Windows,
    Ata,
    Sat,
    Scsi,
}

impl SmartSource {
    /// The source's name, as it is serialized.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Windows => "windows",
            Self::Ata => "ata",
            Self::Sat => "sat",
            Self::Scsi => "scsi",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SmartHealth {
    pub source: SmartSource,
    pub predict_failure: Option<bool>,
    pub temperature_celsius: Option<f32>,
    pub temperature_limit_celsius: Option<f32>,
    pub attributes: Vec<AtaAttribute>,
    pub counters: Vec<ScsiCounter>,
    pub scsi_asc: Option<u8>,
    pub scsi_ascq: Option<u8>,
}

#[cfg(windows)]
impl SmartHealth {
    fn new(source: SmartSource) -> Self {
        Self {
            source,
            predict_failure: None,
            temperature_celsius: None,
            temperature_limit_celsius: None,
            attributes: Vec::new(),
            counters: Vec::new(),
            scsi_asc: None,
            scsi_ascq: None,
        }
    }
    fn prediction(&mut self, prediction: bool) {
        self.predict_failure = Some(self.predict_failure.unwrap_or(false) || prediction);
    }
}

#[cfg(windows)]
pub(super) fn prediction(handle: HANDLE, details: &mut DiskDetails) {
    let value = super::io::control(handle, PREDICT_FAILURE, &[], 516).and_then(|data| {
        if data.len() < 516 {
            return Err(Failure::invalid());
        }
        let mut health = SmartHealth::new(SmartSource::Windows);
        health.prediction(u32::from_le_bytes(data[..4].try_into().unwrap()) != 0);
        // SCSI vendor-specific bytes do not have the ATA attribute layout.
        if details
            .identity
            .as_ref()
            .is_some_and(|i| matches!(i.bus.as_str(), "ata" | "sata"))
        {
            health.attributes = ata::attributes(&data[4..]).unwrap_or_default();
        }
        Ok(health)
    });
    details.smart_health = record(details, DiskQuery::FailurePrediction, value);
}

#[cfg(windows)]
pub(super) fn supplement(details: &mut DiskDetails) {
    if !details.needs_smart_supplement() {
        return;
    }
    // A disk on a USB device: its IDs decide which pass-through it gets.
    let usb = super::usb::device(details.index);
    if let Some((device, _)) = &usb {
        details.usb_device.get_or_insert(*device);
    }
    let plan = usb
        .as_ref()
        .and_then(|(device, _)| usb_bridge::plan(*device));
    if plan == Some(Plan::Nothing)
        || usb
            .as_ref()
            .is_some_and(|(device, _)| usb_bridge::is_dropped(*device))
    {
        record::<()>(details, DiskQuery::UsbBridgeIdentity, Err(unsupported()));
        return;
    }
    let path = wide(&format!(r"\\.\PhysicalDrive{}", details.index));
    let opened = unsafe {
        CreateFileW(
            PCWSTR(path.as_ptr()),
            GENERIC_READ.0 | GENERIC_WRITE.0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            FILE_FLAGS_AND_ATTRIBUTES(0),
            None,
        )
    }
    .map(OwnedHandle)
    .map_err(Failure::native);
    // Closed when this returns.
    let Some(owned) = record(details, DiskQuery::SmartAccess, opened) else {
        return;
    };
    let start = Instant::now();
    let handle = owned.0;
    let bridge = |details: &mut DiskDetails, bridge| {
        let (device, connection) = usb.as_ref().expect("a plan comes from a USB device");
        read_bridge(details, handle, *device, connection, bridge, start)
    };
    match plan {
        Some(Plan::Nvme(chip)) => {
            bridge(details, chip);
        }
        Some(Plan::NvmeThenSat(chip)) => {
            if !bridge(details, chip) && !ata(details, handle, start) {
                scsi_health(details, handle, start);
            }
        }
        Some(Plan::SatThenNvme(chip)) => {
            if !ata(details, handle, start) && !bridge(details, chip) {
                scsi_health(details, handle, start);
            }
        }
        Some(Plan::Nothing) | None => {
            if !ata(details, handle, start) {
                scsi_health(details, handle, start);
            }
        }
    }
}

/// NVMe Identify and health log through the bridge. True when they were
/// read, or when the device dropped off the bus: nothing more is sent then.
#[cfg(windows)]
fn read_bridge(
    details: &mut DiskDetails,
    handle: HANDLE,
    device: UsbDevice,
    connection: &str,
    bridge: Bridge,
    start: Instant,
) -> bool {
    if start.elapsed() >= BUDGET || !usb_bridge::may_read(device, connection) {
        record::<()>(details, DiskQuery::UsbBridgeIdentity, Err(unavailable()));
        return false;
    }
    let reading = usb_bridge::read(handle, bridge);
    let failure = reading.identity.as_ref().err().or_else(|| {
        reading
            .health
            .as_ref()
            .and_then(|health| health.as_ref().err())
    });
    let gone = failure.is_some_and(|failure| {
        usb_bridge::gone(failure)
            || super::usb::device(details.index)
                .map(|(_, key)| key)
                .as_deref()
                != Some(connection)
    });
    let slow = reading.slowest >= COMMAND_LIMIT || failure.is_some_and(usb_bridge::timed_out);
    let read = reading.identity.is_ok();
    if gone {
        usb_bridge::dropped(device, bridge);
    } else {
        usb_bridge::remember(
            connection,
            if slow {
                Outcome::Slow(Instant::now())
            } else if read {
                Outcome::Read
            } else {
                Outcome::Refused
            },
        );
    }
    details.nvme_identity = record(details, DiskQuery::UsbBridgeIdentity, reading.identity);
    if let Some(health) = reading.health {
        details.nvme_health = record(details, DiskQuery::UsbBridgeHealth, health);
    }
    if read {
        details.solid_state = Some(true);
    }
    read || gone
}

/// ATA IDENTIFY through ATA or SAT pass-through, then SMART. False when no
/// transport identified the drive.
#[cfg(windows)]
fn ata(details: &mut DiskDetails, handle: HANDLE, start: Instant) -> bool {
    let bus = details
        .identity
        .as_ref()
        .map(|i| i.bus.as_str())
        .unwrap_or("");
    let transports: &[Transport] = if matches!(bus, "ata" | "sata") {
        &[Transport::Ata, Transport::Sat16, Transport::Sat12]
    } else {
        &[Transport::Sat16, Transport::Sat12]
    };
    let mut identified = Err(unsupported());
    let mut selected = None;
    let mut gpl = false;
    for transport in transports {
        if start.elapsed() >= BUDGET {
            break;
        }
        identified = ata_command(handle, *transport, AtaRead::Identify).and_then(|reply| {
            let id = ata::identify(&reply.data).ok_or_else(Failure::invalid)?;
            gpl = super::ata_statistics::supported(&reply.data);
            Ok(id)
        });
        if identified.is_ok() {
            selected = Some(*transport);
            break;
        }
    }
    details.ata_identity = record(details, DiskQuery::AtaIdentity, identified);
    if let Some(transport) = selected {
        let identity = details.ata_identity.as_ref().unwrap();
        if let Some(ssd) = identity.solid_state {
            details.solid_state = Some(ssd);
        }
        // Reading must not implicitly enable SMART on a disabled drive.
        if identity.smart_supported == Some(false) || identity.smart_enabled == Some(false) {
            record::<()>(details, DiskQuery::AtaAttributes, Err(unsupported()));
            return true;
        }
        let mut health = details
            .smart_health
            .take()
            .unwrap_or_else(|| SmartHealth::new(SmartSource::Ata));
        health.source = if matches!(transport, Transport::Ata) {
            SmartSource::Ata
        } else {
            SmartSource::Sat
        };
        let read = |command| {
            if start.elapsed() >= BUDGET {
                Err(unavailable())
            } else {
                ata_command(handle, transport, command)
            }
        };
        let attributes = read(AtaRead::Attributes)
            .and_then(|reply| ata::attributes(&reply.data).ok_or_else(Failure::invalid));
        if let Some(attributes) = record(details, DiskQuery::AtaAttributes, attributes) {
            health.attributes = attributes;
            let thresholds = read(AtaRead::Thresholds).and_then(|reply| {
                ata::thresholds(&reply.data, &mut health.attributes).ok_or_else(Failure::invalid)
            });
            record(details, DiskQuery::AtaThresholds, thresholds);
        } else {
            // Earlier Windows prediction data may still be in health.
            // Never use that fallback to authorize another command.
            gpl = false;
        }
        let status = read(AtaRead::Status).and_then(|reply| {
            let registers = reply.registers.ok_or_else(Failure::invalid)?;
            match (registers[3], registers[4]) {
                (0x4f, 0xc2) => Ok(false),
                (0xf4, 0x2c) => Ok(true),
                _ => Err(Failure::invalid()),
            }
        });
        if let Some(failed) = record(details, DiskQuery::AtaStatus, status) {
            health.prediction(failed);
        }
        if health.attributes.iter().any(|attribute| attribute.failing) {
            health.prediction(true);
        }
        if health.predict_failure.is_some() || !health.attributes.is_empty() {
            details.smart_health = Some(health);
        }
        if gpl && matches!(transport, Transport::Ata) && super::ata_statistics::eligible(details) {
            details.ata_statistics = read(AtaRead::Statistics)
                .ok()
                .and_then(|reply| super::AtaStatistics::parse(&reply.data));
        }
        return true;
    }
    false
}

/// SCSI unit serial number and log pages, for drives no ATA transport reaches.
#[cfg(windows)]
fn scsi_health(details: &mut DiskDetails, handle: HANDLE, start: Instant) {
    if start.elapsed() >= BUDGET {
        return;
    }
    let serial = scsi_read(handle, &[0x12, 1, 0x80, 0, 252, 0], 252)
        .and_then(|reply| scsi::serial(&reply.data).ok_or_else(Failure::invalid));
    details.scsi_identity = record(details, DiskQuery::ScsiIdentity, serial);
    let mut health = details
        .smart_health
        .take()
        .unwrap_or_else(|| SmartHealth::new(SmartSource::Scsi));
    let mut read_any = false;
    let mut dedicated = None;
    let mut exceptions = None;
    for (page, query) in [
        (0x2f, DiskQuery::ScsiHealth),
        (0x0d, DiskQuery::ScsiTemperature),
        (3, DiskQuery::ScsiReadErrors),
        (2, DiskQuery::ScsiWriteErrors),
    ] {
        if start.elapsed() >= BUDGET {
            break;
        }
        let answer = scsi_read(handle, &[0x4d, 0, 0x40 | page, 0, 0, 0, 0, 2, 0, 0], 512).and_then(
            |reply| {
                match page {
                    0x2f => {
                        let (asc, ascq, temp) =
                            scsi::health(&reply.data).ok_or_else(Failure::invalid)?;
                        health.scsi_asc = Some(asc);
                        health.scsi_ascq = Some(ascq);
                        // Nonzero ASC is surfaced, not classified as a quiet healthy drive.
                        health.prediction(asc != 0);
                        exceptions = temp;
                    }
                    0x0d => {
                        let (temp, limit) =
                            scsi::temperatures(&reply.data).ok_or_else(Failure::invalid)?;
                        dedicated = temp;
                        health.temperature_limit_celsius = limit;
                    }
                    _ => health.counters.extend(
                        scsi::counters(&reply.data, page == 2).ok_or_else(Failure::invalid)?,
                    ),
                }
                Ok(())
            },
        );
        read_any |= record(details, query, answer).is_some();
    }
    if read_any {
        health.source = SmartSource::Scsi;
        health.temperature_celsius = scsi::current_temperature(
            details.identity.as_ref(),
            details.driver.as_deref(),
            dedicated,
            exceptions,
        );
    }
    if read_any || health.predict_failure.is_some() {
        details.smart_health = Some(health);
    }
}

#[cfg(any(windows, test))]
fn unsupported() -> Failure {
    Failure {
        state: DiskQueryState::Unsupported,
        code: None,
    }
}
#[cfg(any(windows, test))]
fn unavailable() -> Failure {
    Failure {
        state: DiskQueryState::Unavailable,
        code: None,
    }
}

#[cfg_attr(not(windows), allow(dead_code))]
#[derive(Clone, Copy)]
enum Transport {
    Ata,
    Sat16,
    Sat12,
}
#[cfg_attr(not(windows), allow(dead_code))]
#[derive(Clone, Copy)]
enum AtaRead {
    Identify,
    Attributes,
    Thresholds,
    Status,
    Statistics,
}
impl AtaRead {
    #[cfg_attr(not(windows), allow(dead_code))]
    fn task_file(self) -> [u8; 8] {
        match self {
            Self::Identify => [0, 1, 0, 0, 0, 0, 0xec, 0],
            Self::Attributes => [0xd0, 1, 0, 0x4f, 0xc2, 0, 0xb0, 0],
            Self::Thresholds => [0xd1, 1, 0, 0x4f, 0xc2, 0, 0xb0, 0],
            Self::Status => [0xda, 0, 0, 0x4f, 0xc2, 0, 0xb0, 0],
            // READ LOG EXT: one sector, Device Statistics (04h), General (01h).
            Self::Statistics => [0, 1, 4, 1, 0, 0x40, 0x2f, 0],
        }
    }
    #[cfg_attr(not(windows), allow(dead_code))]
    fn length(self) -> usize {
        if matches!(self, Self::Status) { 0 } else { 512 }
    }

    #[cfg(any(windows, test))]
    fn flags(self) -> u16 {
        // DRDY_REQUIRED, DATA_IN, and for READ LOG EXT, 48BIT_COMMAND.
        match self {
            Self::Status => 1,
            Self::Statistics => 1 | 2 | 8,
            _ => 1 | 2,
        }
    }
}

// SDK layouts used only for checked offsets; bytes are initialized separately,
// so Rust padding is never copied into a device request.
#[cfg_attr(not(windows), allow(dead_code))]
#[repr(C)]
struct AtaHeader {
    length: u16,
    flags: u16,
    path: u8,
    target: u8,
    lun: u8,
    reserved: u8,
    transfer: u32,
    timeout: u32,
    reserved_long: u32,
    offset: usize,
    previous: [u8; 8],
    current: [u8; 8],
}
#[cfg_attr(not(windows), allow(dead_code))]
#[repr(C)]
struct ScsiHeader {
    length: u16,
    status: u8,
    path: u8,
    target: u8,
    lun: u8,
    cdb_length: u8,
    sense_length: u8,
    data_in: u8,
    transfer: u32,
    timeout: u32,
    offset: usize,
    sense_offset: u32,
    cdb: [u8; 16],
}
#[cfg(windows)]
pub(super) struct Answer {
    pub data: Vec<u8>,
    registers: Option<[u8; 8]>,
}

#[cfg(windows)]
fn ata_command(handle: HANDLE, transport: Transport, command: AtaRead) -> Result<Answer> {
    let task = command.task_file();
    let length = command.length();
    if !matches!(transport, Transport::Ata) {
        if matches!(command, AtaRead::Statistics) {
            return Err(unsupported());
        }
        return scsi_read(handle, &sat_cdb(transport, task, length), length);
    }
    let payload = 64usize;
    let mut buffer = vec![0; payload + length];
    buffer[..2].copy_from_slice(&(size_of::<AtaHeader>() as u16).to_le_bytes());
    buffer[2..4].copy_from_slice(&command.flags().to_le_bytes());
    put32(&mut buffer, offset_of!(AtaHeader, transfer), length as u32);
    put32(&mut buffer, offset_of!(AtaHeader, timeout), 2);
    put_size(
        &mut buffer,
        offset_of!(AtaHeader, offset),
        if length == 0 { 0 } else { payload },
    );
    let at = offset_of!(AtaHeader, current);
    buffer[at..at + 8].copy_from_slice(&task);
    let returned = exchange(
        handle,
        ATA_PASS_THROUGH,
        &mut buffer,
        size_of::<AtaHeader>(),
    )?;
    if returned < size_of::<AtaHeader>() || buffer[at + 6] & 0x21 != 0 {
        return Err(unavailable());
    }
    if length != 0
        && (returned < payload + length
            || get32(&buffer, offset_of!(AtaHeader, transfer)) < length as u32
            || get_size(&buffer, offset_of!(AtaHeader, offset)) != payload)
    {
        return Err(Failure::invalid());
    }
    Ok(Answer {
        data: buffer[payload..payload + length].to_vec(),
        registers: Some(buffer[at..at + 8].try_into().unwrap()),
    })
}

#[cfg_attr(not(windows), allow(dead_code))]
fn sat_cdb(transport: Transport, task: [u8; 8], length: usize) -> Vec<u8> {
    let mut cdb = vec![
        0;
        if matches!(transport, Transport::Sat12) {
            12
        } else {
            16
        }
    ];
    cdb[1] = if length == 0 { 3 << 1 } else { 4 << 1 };
    // CK_COND (0x20) only where the answer is in the ATA registers. With it a
    // SATL ends even a successful data-in command in CHECK CONDITION, and USB
    // bridges and storage drivers then lose the data or the sense data; both
    // smartmontools and CrystalDiskInfo read IDENTIFY and SMART data without
    // it. Data-in: T_DIR from device, BYTE_BLOCK, T_LENGTH in COUNT (0x0e).
    cdb[2] = if length == 0 { 0x20 } else { 0x0e };
    if cdb.len() == 12 {
        cdb[0] = 0xa1;
        cdb[3..10].copy_from_slice(&task[..7]);
    } else {
        cdb[0] = 0x85;
        for (at, value) in [4, 6, 8, 10, 12, 13, 14].into_iter().zip(task) {
            cdb[at] = value;
        }
    }
    cdb
}

#[cfg(windows)]
fn scsi_read(handle: HANDLE, cdb: &[u8], length: usize) -> Result<Answer> {
    let data = if length == 0 {
        Data::None
    } else {
        Data::In(length)
    };
    scsi(handle, cdb, data, matches!(cdb[0], 0x85 | 0xa1))
}

/// The data phase of a SCSI command.
#[cfg(windows)]
#[derive(Clone, Copy)]
pub(super) enum Data<'a> {
    None,
    In(usize),
    /// Bytes sent to the device: only a USB bridge's command block, never
    /// data for the medium (see `usb_bridge`).
    Out(&'a [u8]),
}

/// One SCSI pass-through command with a 2-second timeout. `sat` reads ATA
/// return registers from CHECK CONDITION sense data and requires the whole
/// transfer; data-in commands otherwise accept a short transfer.
#[cfg(windows)]
pub(super) fn scsi(handle: HANDLE, cdb: &[u8], data: Data, sat: bool) -> Result<Answer> {
    let sense_at = size_of::<ScsiHeader>();
    let payload = (sense_at + SENSE_SIZE).next_multiple_of(64);
    let (direction, length) = match data {
        // SCSI_IOCTL_DATA_UNSPECIFIED, _IN and _OUT.
        Data::None => (2, 0),
        Data::In(length) => (1, length),
        Data::Out(bytes) => (0, bytes.len()),
    };
    let mut buffer = vec![0; payload + length];
    buffer[..2].copy_from_slice(&(sense_at as u16).to_le_bytes());
    buffer[offset_of!(ScsiHeader, cdb_length)] = cdb.len() as u8;
    buffer[offset_of!(ScsiHeader, sense_length)] = SENSE_SIZE as u8;
    buffer[offset_of!(ScsiHeader, data_in)] = direction;
    put32(&mut buffer, offset_of!(ScsiHeader, transfer), length as u32);
    put32(&mut buffer, offset_of!(ScsiHeader, timeout), 2);
    put_size(
        &mut buffer,
        offset_of!(ScsiHeader, offset),
        if length == 0 { 0 } else { payload },
    );
    put32(
        &mut buffer,
        offset_of!(ScsiHeader, sense_offset),
        sense_at as u32,
    );
    let at = offset_of!(ScsiHeader, cdb);
    buffer[at..at + cdb.len()].copy_from_slice(cdb);
    if let Data::Out(bytes) = data {
        buffer[payload..].copy_from_slice(bytes);
    }
    // Data-out bytes travel in the input buffer; data-in needs only the header.
    let input = if direction == 0 {
        payload + length
    } else {
        payload
    };
    let returned = exchange(handle, SCSI_PASS_THROUGH, &mut buffer, input)?;
    if returned < sense_at {
        return Err(Failure::invalid());
    }
    let sense_len = (buffer[offset_of!(ScsiHeader, sense_length)] as usize).min(SENSE_SIZE);
    let sense = buffer
        .get(sense_at..(sense_at + sense_len).min(returned))
        .unwrap_or(&[]);
    let registers = scsi_status(buffer[offset_of!(ScsiHeader, status)], sense, sat)?;
    let transferred = get32(&buffer, offset_of!(ScsiHeader, transfer)) as usize;
    if transferred > length {
        return Err(Failure::invalid());
    }
    if let Data::Out(_) = data {
        // The whole command block must have reached the bridge.
        if transferred < length {
            return Err(Failure::invalid());
        }
        return Ok(Answer {
            data: Vec::new(),
            registers,
        });
    }
    if length > 0
        && (get_size(&buffer, offset_of!(ScsiHeader, offset)) != payload
            || returned < payload + transferred)
    {
        return Err(Failure::invalid());
    }
    if sat && transferred < length {
        return Err(Failure::invalid());
    }
    Ok(Answer {
        data: buffer[payload..payload + transferred].to_vec(),
        registers,
    })
}

#[cfg(any(windows, test))]
fn scsi_status(status: u8, sense: &[u8], sat: bool) -> DiskResult<Option<[u8; 8]>> {
    if status == 0 {
        return Ok(None);
    }
    if status != 2 {
        return Err(unavailable());
    }
    let response = sense.first().copied().unwrap_or(0) & 0x7f;
    let key = match response {
        0x70 | 0x71 => sense.get(2),
        0x72 | 0x73 => sense.get(1),
        _ => None,
    }
    .map(|key| key & 0x0f);
    if key == Some(5) {
        return Err(unsupported());
    }
    if !sat || !matches!(key, Some(0 | 1)) {
        return Err(unavailable());
    }
    let registers = if matches!(response, 0x72 | 0x73) {
        descriptor_registers(sense)?
    } else {
        fixed_registers(sense)?
    };
    // Status: device fault or error.
    if registers[6] & 0x21 != 0 {
        return Err(unavailable());
    }
    Ok(Some(registers))
}

/// Registers in task-file order (error, count, LBA low, mid, high, device,
/// status) from the ATA Status Return sense data descriptor (09h).
#[cfg(any(windows, test))]
fn descriptor_registers(sense: &[u8]) -> Result<[u8; 8]> {
    let end = 8 + *sense.get(7).ok_or_else(Failure::invalid)? as usize;
    let mut descriptors = sense.get(8..end).ok_or_else(Failure::invalid)?;
    while !descriptors.is_empty() {
        let length = *descriptors.get(1).ok_or_else(Failure::invalid)? as usize + 2;
        let descriptor = descriptors.get(..length).ok_or_else(Failure::invalid)?;
        if descriptor[0] == 9 {
            if length < 14 {
                return Err(Failure::invalid());
            }
            return Ok([
                descriptor[3],
                descriptor[5],
                descriptor[7],
                descriptor[9],
                descriptor[11],
                descriptor[12],
                descriptor[13],
                0,
            ]);
        }
        descriptors = &descriptors[length..];
    }
    Err(Failure::invalid())
}

/// SAT-3 returns the registers in fixed format sense data when the device
/// reports fixed format (D_SENSE 0, the usual case): under ATA PASS-THROUGH
/// INFORMATION AVAILABLE (00h/1Dh) the INFORMATION field holds ERROR, STATUS,
/// DEVICE and COUNT(7:0), the COMMAND-SPECIFIC INFORMATION field the LBA bytes.
/// A zero status means the SATL did not fill them (as smartmontools reads it).
#[cfg(any(windows, test))]
fn fixed_registers(sense: &[u8]) -> Result<[u8; 8]> {
    let end = 8 + *sense.get(7).ok_or_else(Failure::invalid)? as usize;
    match sense[..end.min(sense.len())].get(..14) {
        Some(sense) if sense[12] == 0 && sense[13] == 0x1d && sense[4] != 0 => Ok([
            sense[3], sense[6], sense[9], sense[10], sense[11], sense[5], sense[4], 0,
        ]),
        _ => Err(Failure::invalid()),
    }
}

#[cfg(windows)]
fn exchange(handle: HANDLE, code: u32, buffer: &mut [u8], input_length: usize) -> Result<usize> {
    let mut returned = 0;
    unsafe {
        DeviceIoControl(
            handle,
            code,
            Some(buffer.as_ptr().cast()),
            input_length as u32,
            Some(buffer.as_mut_ptr().cast()),
            buffer.len() as u32,
            Some(&mut returned),
            None,
        )
    }
    .map_err(Failure::native)?;
    if returned as usize > buffer.len() {
        return Err(Failure::invalid());
    }
    Ok(returned as usize)
}
#[cfg(windows)]
fn put32(data: &mut [u8], at: usize, value: u32) {
    data[at..at + 4].copy_from_slice(&value.to_le_bytes());
}
#[cfg(windows)]
fn get32(data: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(data[at..at + 4].try_into().unwrap())
}
#[cfg(windows)]
fn put_size(data: &mut [u8], at: usize, value: usize) {
    data[at..at + size_of::<usize>()].copy_from_slice(&value.to_le_bytes());
}
#[cfg(windows)]
fn get_size(data: &[u8], at: usize) -> usize {
    usize::from_le_bytes(data[at..at + size_of::<usize>()].try_into().unwrap())
}

#[cfg(test)]
pub(super) fn fuzz(status: u8, sense: &[u8]) {
    for sat in [false, true] {
        let _ = std::hint::black_box(scsi_status(status, sense, sat));
    }
    let _ = std::hint::black_box((descriptor_registers(sense), fixed_registers(sense)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transport_layouts_and_commands_are_read_only() {
        assert_eq!(AtaRead::Statistics.flags(), 0x0b);
        assert_eq!(AtaRead::Statistics.length(), 512);
        assert_eq!(
            AtaRead::Statistics.task_file(),
            [0, 1, 4, 1, 0, 0x40, 0x2f, 0]
        );
        assert_eq!(size_of::<AtaHeader>(), 48);
        assert_eq!(size_of::<ScsiHeader>(), 56);
        assert_eq!(offset_of!(AtaHeader, current), 40);
        for command in [
            AtaRead::Identify,
            AtaRead::Attributes,
            AtaRead::Thresholds,
            AtaRead::Status,
        ] {
            let task = command.task_file();
            assert!(task[6] == 0xec || (task[6] == 0xb0 && [0xd0, 0xd1, 0xda].contains(&task[0])));
            for transport in [Transport::Sat12, Transport::Sat16] {
                let cdb = sat_cdb(transport, task, command.length());
                // Only the non-data SMART RETURN STATUS asks for the registers:
                // data-in commands end in GOOD status, which USB bridges pass on.
                assert_eq!(cdb[2], if command.length() == 0 { 0x20 } else { 0x0e });
                assert_eq!(cdb[1], if command.length() == 0 { 6 } else { 8 });
                assert_eq!(cdb[if cdb.len() == 12 { 9 } else { 14 }], task[6]);
            }
        }
    }

    #[test]
    fn sat_registers_come_from_fixed_format_sense_data() {
        // RECOVERED ERROR, ATA PASS-THROUGH INFORMATION AVAILABLE; ERROR 0,
        // STATUS 50h, LBA 4Fh/C2h: SMART RETURN STATUS of a passing drive.
        let mut sense = [
            0xf0, 0, 1, 0, 0x50, 0, 0, 10, 0, 0, 0x4f, 0xc2, 0, 0x1d, 0, 0, 0, 0,
        ];
        let registers = scsi_status(2, &sense, true).unwrap().unwrap();
        assert_eq!(
            (registers[3], registers[4], registers[6]),
            (0x4f, 0xc2, 0x50)
        );
        assert!(scsi_status(2, &sense, false).is_err());
        for len in 0..14 {
            assert!(scsi_status(2, &sense[..len], true).is_err());
        }
        // The additional sense length must cover the ASC and ASCQ.
        sense[7] = 5;
        assert!(scsi_status(2, &sense, true).is_err());
        sense[7] = 10;
        for (at, value) in [(13, 0), (4, 0), (4, 0x51), (2, 4)] {
            let mut sense = sense;
            sense[at] = value;
            assert!(scsi_status(2, &sense, true).is_err(), "{at}");
        }
        // ILLEGAL REQUEST in either format: the bridge lacks the command.
        sense[2] = 5;
        assert_eq!(
            scsi_status(2, &sense, true).unwrap_err().state,
            DiskQueryState::Unsupported
        );
    }

    #[test]
    fn sat_check_condition_needs_valid_ata_return_registers() {
        let mut sense = [0; 22];
        sense[..8].copy_from_slice(&[0x72, 1, 0, 0x1d, 0, 0, 0, 14]);
        sense[8] = 9;
        sense[9] = 12;
        sense[17] = 0x4f;
        sense[19] = 0xc2;
        sense[21] = 0x50;
        let registers = scsi_status(2, &sense, true).unwrap().unwrap();
        assert_eq!((registers[3], registers[4]), (0x4f, 0xc2));
        assert!(scsi_status(2, &sense, false).is_err());
        for len in 0..sense.len() {
            assert!(scsi_status(2, &sense[..len], true).is_err());
        }
        sense[21] |= 1;
        assert!(scsi_status(2, &sense, true).is_err());
        assert!(scsi_status(8, &[], true).is_err());
    }
}
