//! NVMe health through USB bridges that do not translate NVMe for Windows:
//! the vendor SCSI commands of Realtek, JMicron and ASMedia chips, laid out
//! as smartmontools sends them (`scsinvme.cpp`). Only Identify Controller
//! and the SMART / Health log 02h are sent.
//!
//! Which commands a device gets is chosen by its USB IDs, never by trying
//! them in turn. The opcodes mean other things to other chips: JMicron's is
//! SAT ATA PASS-THROUGH(12), where its first byte reads as a hardware reset
//! on a USB-SATA adapter that shares the JMS583's default IDs, and a Samsung
//! card reader disconnects on ASMedia's. The IDs come from the smartmontools
//! drive database (`drivedb.h`), which records these cases.
//!
//! JMicron sends its NVMe command in a 512-byte block: the one data-out
//! transfer, taken by the bridge and not written to the medium.
#![cfg_attr(not(windows), allow(dead_code))]

#[cfg(windows)]
use std::sync::Mutex;
#[cfg(windows)]
use std::time::{Duration, Instant};

#[cfg(windows)]
use windows::Win32::Foundation::{HANDLE, HLOCAL, LocalFree, WAIT_ABANDONED, WAIT_OBJECT_0};
#[cfg(windows)]
use windows::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
#[cfg(windows)]
use windows::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
#[cfg(windows)]
use windows::Win32::System::Threading::{
    CreateMutexW, MUTEX_MODIFY_STATE, OpenMutexW, ReleaseMutex, SYNCHRONIZATION_SYNCHRONIZE,
    WaitForSingleObject,
};
#[cfg(windows)]
use windows::core::PCWSTR;

#[cfg(windows)]
use super::legacy::{Data, scsi};
use super::usb::UsbDevice;
#[cfg(windows)]
use super::{DiskQueryState, DiskResult, Failure, NvmeHealth, NvmeIdentity, nvme};
#[cfg(windows)]
use crate::util::{OwnedHandle, wide};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Bridge {
    Realtek,
    Jmicron,
    Asmedia,
}

/// What a known USB device gets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Plan {
    /// The bridge's NVMe commands only: it holds an NVMe drive.
    Nvme(Bridge),
    /// NVMe first, then SAT where the bridge refuses: a chip for either drive.
    NvmeThenSat(Bridge),
    /// SAT first: asked NVMe first, the chip can hang until Identify times out.
    SatThenNvme(Bridge),
    /// No pass-through at all.
    Nothing,
}

struct Row {
    vendor: u16,
    products: &'static [u16],
    /// bcdDevice, where the same IDs name another chip.
    revision: Option<u16>,
    plan: Plan,
}

const fn row(vendor: u16, products: &'static [u16], revision: Option<u16>, plan: Plan) -> Row {
    Row {
        vendor,
        products,
        revision,
        plan,
    }
}

use Bridge::{Asmedia, Jmicron, Realtek};
use Plan::{Nothing, Nvme, NvmeThenSat, SatThenNvme};

/// First match wins. Devices not listed keep the standard SAT and SCSI
/// queries. Flash drives whose controllers only emulate parts of NVMe are
/// left out.
const TABLE: &[Row] = &[
    // Samsung's SD card reader shares the T9's IDs and disconnects on
    // ASMedia's command.
    row(0x04e8, &[0x61fd], Some(0x0005), Nothing),
    row(0x04e8, &[0x61fd], Some(0x0100), Nvme(Asmedia)), // Portable SSD T9
    row(0x04e8, &[0x4001, 0x61fb], None, Nvme(Asmedia)), // Portable SSD T7, T7 Shield
    row(0x0411, &[0x039d], None, Nvme(Asmedia)),         // Buffalo SSD-PSTA/N
    row(0x0634, &[0x5603, 0x5607], None, Nvme(Asmedia)), // Crucial X9 Pro, X10
    row(0x0781, &[0x55ae, 0x55af, 0x55bb], None, Nvme(Asmedia)), // SanDisk portable SSDs
    row(0x0b05, &[0x1932], None, Nvme(Asmedia)),         // Asus ROG Strix Arion
    row(0x0bc2, &[0xaa1a], None, Nvme(Asmedia)),         // Seagate FireCuda Gaming SSD
    row(0x1058, &[0x266e], None, Nvme(Asmedia)),         // WD Elements SE SSD
    row(0x14b0, &[0x020b], None, Nvme(Asmedia)),         // StarTech ASM2464PD enclosure
    row(0x174c, &[0x2362, 0x2364, 0x2463], None, Nvme(Asmedia)), // ASM2362, ASM2364, ASM2464PD
    row(0x1e91, &[0xde79], None, Nvme(Asmedia)),         // OWC Express 1M2
    row(0x0bda, &[0x9210], None, Nvme(Realtek)),         // RTL9210
    row(0x0dd8, &[0x9210], None, Nvme(Realtek)),         // Netac RTL9210
    row(0x1de1, &[0xe101], None, Nvme(Realtek)),         // Actions AM8180, an RTL9210
    row(0x2174, &[0x7010], None, Nvme(Realtek)),         // Transcend TS-CM10G
    row(0x21c4, &[0xb083], None, Nvme(Realtek)),         // Lexar E300
    row(0x2d01, &[0xd709], None, Nvme(Realtek)),         // #1293: SHARGE Disk, RTL9210
    row(0x0bda, &[0x9211, 0x9220], None, NvmeThenSat(Realtek)), // RTL9211, RTL9220
    row(0x2eb9, &[0x9211], None, NvmeThenSat(Realtek)),  // Sabrent RTL9211
    // The JMS583's default IDs also name USB-SATA adapters: only the
    // releases seen on NVMe bridges get its commands.
    row(0x152d, &[0x0583], Some(0x0213), Nvme(Jmicron)), // JMS583
    row(0x152d, &[0xa583], Some(0x0214), Nvme(Jmicron)), // JMS583
    row(0x152d, &[0x0581], None, SatThenNvme(Jmicron)),  // JMS581
    row(0x152d, &[0xa581, 0xb581], None, NvmeThenSat(Jmicron)), // JMS581
    row(0x21c4, &[0x0003, 0x0030, 0xb06a], None, Nvme(Jmicron)), // Lexar portable SSDs
    row(0x30de, &[0x1000], None, Nvme(Jmicron)),         // KIOXIA EXCERIA PLUS
];

pub(super) fn plan(device: UsbDevice) -> Option<Plan> {
    TABLE
        .iter()
        .find(|row| {
            row.vendor == device.vendor_id
                && row.products.contains(&device.product_id)
                && row
                    .revision
                    .is_none_or(|revision| device.revision == Some(revision))
        })
        .map(|row| row.plan)
}

/// An NVMe admin command as the bridges take it.
#[derive(Debug, Clone, Copy)]
pub(super) struct Command {
    opcode: u8,
    nsid: u32,
    cdw10: u32,
    pub length: usize,
}

/// Identify Controller (CNS 1).
pub(super) const IDENTIFY: Command = Command {
    opcode: 0x06,
    nsid: 0,
    cdw10: 1,
    length: 4096,
};
/// Get Log Page 02h for all namespaces: 512 bytes, 128 dwords. A JMicron
/// bridge resets on longer logs, a Realtek one returns stale data.
pub(super) const HEALTH: Command = Command {
    opcode: 0x02,
    nsid: u32::MAX,
    cdw10: 0x02 | (127 << 16),
    length: 512,
};

pub(super) fn realtek_cdb(command: Command) -> [u8; 16] {
    let mut cdb = [0; 16];
    cdb[0] = 0xe4;
    cdb[1..3].copy_from_slice(&(command.length as u16).to_le_bytes());
    cdb[3] = command.opcode;
    cdb[4] = command.cdw10 as u8;
    cdb
}

pub(super) fn asmedia_cdb(command: Command) -> [u8; 16] {
    let mut cdb = [0; 16];
    cdb[0] = 0xe6;
    cdb[1] = command.opcode;
    cdb[3] = command.cdw10 as u8;
    cdb[6..8].copy_from_slice(&((command.cdw10 >> 16) as u16).to_be_bytes());
    cdb
}

/// 'NVME' as a little-endian dword.
const JMICRON_SIGNATURE: u32 = 0x454d_564e;
const JMICRON_BLOCK: usize = 512;

/// The three phases' CDBs: the command block out, the data in, the reply in.
pub(super) fn jmicron_cdb(phase: u8, length: usize) -> [u8; 12] {
    let mut cdb = [0; 12];
    cdb[0] = 0xa1;
    // Admin command; protocol 0 sends the block, 2 reads DMA data, 15 the reply.
    cdb[1] = 0x80 | phase;
    cdb[3..6].copy_from_slice(&(length as u32).to_be_bytes()[1..]);
    cdb
}

pub(super) fn jmicron_block(command: Command) -> [u8; JMICRON_BLOCK] {
    let mut block = [0; JMICRON_BLOCK];
    for (dword, value) in [
        (0, JMICRON_SIGNATURE),
        (2, u32::from(command.opcode)),
        (3, command.nsid),
        (12, command.cdw10),
    ] {
        block[dword * 4..dword * 4 + 4].copy_from_slice(&value.to_le_bytes());
    }
    block
}

/// The reply's NVMe status: zero when the command completed, none when the
/// reply does not carry the bridge's signature.
pub(super) fn jmicron_status(reply: &[u8]) -> Option<u32> {
    let dword = |at: usize| {
        Some(u32::from_le_bytes(
            reply.get(at * 4..at * 4 + 4)?.try_into().ok()?,
        ))
    };
    (dword(0)? == JMICRON_SIGNATURE).then_some(dword(5)? >> 17)
}

/// A JMicron bridge interleaves the phases of two programs' commands, so
/// they share the lock CrystalDiskInfo and SIV take. A program that holds it
/// longer than a command takes costs this read, nothing more.
#[cfg(windows)]
struct JmicronLock(OwnedHandle);

#[cfg(windows)]
impl JmicronLock {
    fn acquire() -> Option<Self> {
        let name = wide(r"Global\Access_JMicron_SMART");
        // SYSTEM and administrators own it; others may only take and release it.
        let sddl = wide("D:(A;;0x1F0001;;;SY)(A;;0x1F0001;;;BA)(A;;0x100001;;;WD)");
        let mut descriptor = PSECURITY_DESCRIPTOR::default();
        let described = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                PCWSTR(sddl.as_ptr()),
                SDDL_REVISION_1,
                &mut descriptor,
                None,
            )
        }
        .is_ok();
        let attributes = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: descriptor.0,
            bInheritHandle: false.into(),
        };
        let created = unsafe {
            CreateMutexW(
                described.then_some(&attributes as *const _),
                false,
                PCWSTR(name.as_ptr()),
            )
        };
        if described {
            let _ = unsafe { LocalFree(Some(HLOCAL(descriptor.0))) };
        }
        let handle = created
            .or_else(|_| unsafe {
                OpenMutexW(
                    SYNCHRONIZATION_SYNCHRONIZE | MUTEX_MODIFY_STATE,
                    false,
                    PCWSTR(name.as_ptr()),
                )
            })
            .ok()
            .map(OwnedHandle)?;
        let waited = unsafe { WaitForSingleObject(handle.0, 2000) };
        (waited == WAIT_OBJECT_0 || waited == WAIT_ABANDONED).then(|| Self(handle))
    }
}

#[cfg(windows)]
impl Drop for JmicronLock {
    fn drop(&mut self) {
        let _ = unsafe { ReleaseMutex(self.0.0) };
    }
}

/// One NVMe admin command through the bridge, with its data.
#[cfg(windows)]
fn command(handle: HANDLE, bridge: Bridge, command: Command) -> DiskResult<Vec<u8>> {
    let data = match bridge {
        Bridge::Realtek => {
            scsi(
                handle,
                &realtek_cdb(command),
                Data::In(command.length),
                false,
            )?
            .data
        }
        Bridge::Asmedia => {
            scsi(
                handle,
                &asmedia_cdb(command),
                Data::In(command.length),
                false,
            )?
            .data
        }
        Bridge::Jmicron => {
            let _lock = JmicronLock::acquire().ok_or(Failure {
                state: DiskQueryState::Unavailable,
                code: None,
            })?;
            let block = jmicron_block(command);
            scsi(
                handle,
                &jmicron_cdb(0, JMICRON_BLOCK),
                Data::Out(&block),
                false,
            )?;
            let data = scsi(
                handle,
                &jmicron_cdb(2, command.length),
                Data::In(command.length),
                false,
            )?
            .data;
            let reply = scsi(
                handle,
                &jmicron_cdb(15, JMICRON_BLOCK),
                Data::In(JMICRON_BLOCK),
                false,
            )?
            .data;
            match jmicron_status(&reply) {
                Some(0) => {}
                // The drive refused the command.
                Some(_) => {
                    return Err(Failure {
                        state: DiskQueryState::Unsupported,
                        code: None,
                    });
                }
                None => return Err(Failure::invalid()),
            }
            data
        }
    };
    if data.len() < command.length {
        return Err(Failure::invalid());
    }
    Ok(data)
}

#[cfg(windows)]
pub(super) struct Reading {
    pub identity: DiskResult<NvmeIdentity>,
    /// None when the Identify failed and the log was not asked for.
    pub health: Option<DiskResult<NvmeHealth>>,
    /// The longest a single command took.
    pub slowest: Duration,
}

/// Identify, then the health log. The log is only asked for once the
/// Identify proves the bridge speaks these commands.
#[cfg(windows)]
pub(super) fn read(handle: HANDLE, bridge: Bridge) -> Reading {
    let mut slowest = Duration::ZERO;
    let mut timed = |next: Command| {
        let start = Instant::now();
        let result = command(handle, bridge, next);
        slowest = slowest.max(start.elapsed());
        result
    };
    let identity = timed(IDENTIFY).and_then(|data| {
        // A bridge that answers but holds no drive returns an empty identity.
        nvme::identify(&data)
            .filter(|identity| identity.model.is_some())
            .ok_or_else(Failure::invalid)
    });
    let health = identity.as_ref().ok().map(|identity| {
        timed(HEALTH).and_then(|data| {
            let mut health = nvme::health(&data, identity.version).ok_or_else(Failure::invalid)?;
            health.scope = "bridge".into();
            Ok(health)
        })
    });
    Reading {
        identity,
        health,
        slowest,
    }
}

/// How the last bridge read of one connection ended.
#[cfg(windows)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Outcome {
    Read,
    /// The bridge or drive refused: not asked again while it stays plugged in.
    Refused,
    /// A command timed out or took over 2 seconds: wait before asking again.
    Slow(Instant),
}

#[cfg(windows)]
const COOLDOWN: Duration = Duration::from_secs(30 * 60);
#[cfg(windows)]
const REMEMBERED: usize = 32;

/// Kept for the life of the service: outcomes per connection (instance ID
/// and arrival time, so a replug starts afresh), and the devices that
/// dropped off the bus after a bridge command, for good.
#[cfg(windows)]
#[derive(Default)]
struct Memory {
    outcomes: Vec<(String, Outcome)>,
    dropped: Vec<UsbDevice>,
}

#[cfg(windows)]
static MEMORY: Mutex<Memory> = Mutex::new(Memory {
    outcomes: Vec::new(),
    dropped: Vec::new(),
});

/// Whether a bridge read may go ahead now on this connection.
#[cfg(windows)]
pub(super) fn may_read(device: UsbDevice, connection: &str) -> bool {
    let memory = MEMORY.lock().unwrap_or_else(|e| e.into_inner());
    if memory.dropped.contains(&device) {
        return false;
    }
    match memory
        .outcomes
        .iter()
        .find(|(key, _)| key == connection)
        .map(|(_, outcome)| *outcome)
    {
        Some(Outcome::Refused) => false,
        Some(Outcome::Slow(at)) => at.elapsed() >= COOLDOWN,
        Some(Outcome::Read) | None => true,
    }
}

#[cfg(windows)]
pub(super) fn remember(connection: &str, outcome: Outcome) {
    let mut memory = MEMORY.lock().unwrap_or_else(|e| e.into_inner());
    memory.outcomes.retain(|(key, _)| key != connection);
    if memory.outcomes.len() >= REMEMBERED {
        memory.outcomes.remove(0);
    }
    memory.outcomes.push((connection.to_owned(), outcome));
}

/// The device left the bus after a bridge command: no bridge command, nor
/// any other pass-through, reaches devices with these IDs again.
#[cfg(windows)]
pub(super) fn dropped(device: UsbDevice, bridge: Bridge) {
    let mut memory = MEMORY.lock().unwrap_or_else(|e| e.into_inner());
    if !memory.dropped.contains(&device) && memory.dropped.len() < 64 {
        memory.dropped.push(device);
    }
    drop(memory);
    crate::diagnostics::warn(
        "disk.usb_bridge",
        format_args!(
            "{:04x}:{:04x} rev {}; {bridge:?}; device dropped off after a bridge command",
            device.vendor_id,
            device.product_id,
            device
                .revision
                .map_or_else(|| "?".into(), |rev| format!("{rev:04x}")),
        ),
    );
}

#[cfg(windows)]
pub(super) fn is_dropped(device: UsbDevice) -> bool {
    MEMORY
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .dropped
        .contains(&device)
}

/// Errors that say the device itself went away.
#[cfg(windows)]
pub(super) fn gone(failure: &Failure) -> bool {
    // ERROR_NO_SUCH_DEVICE, ERROR_DEVICE_NOT_CONNECTED, ERROR_DEVICE_REMOVED.
    matches!(failure.code, Some(433 | 1167 | 1617))
}

/// Errors that say a command ran into its timeout.
#[cfg(windows)]
pub(super) fn timed_out(failure: &Failure) -> bool {
    matches!(failure.code, Some(121 | 1117 | 1460))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device(vendor_id: u16, product_id: u16, revision: Option<u16>) -> UsbDevice {
        UsbDevice {
            vendor_id,
            product_id,
            revision,
        }
    }

    #[test]
    fn the_ids_choose_the_bridge_and_unknown_devices_get_none() {
        assert_eq!(
            plan(device(0x0bda, 0x9210, Some(0xf001))),
            Some(Nvme(Realtek))
        );
        assert_eq!(
            plan(device(0x0bda, 0x9220, None)),
            Some(NvmeThenSat(Realtek))
        );
        assert_eq!(plan(device(0x174c, 0x2362, None)), Some(Nvme(Asmedia)));
        assert_eq!(plan(device(0x2d01, 0xd709, None)), Some(Nvme(Realtek)));
        assert_eq!(plan(device(0x2d01, 0xd708, None)), None);
        assert_eq!(plan(device(0x0bda, 0xd709, None)), None);
        assert_eq!(
            plan(device(0x152d, 0x0581, None)),
            Some(SatThenNvme(Jmicron))
        );
        assert_eq!(
            plan(device(0x152d, 0xb581, Some(0x4403))),
            Some(NvmeThenSat(Jmicron))
        );
        // Plain USB-SATA bridges and other devices keep the standard queries.
        assert_eq!(plan(device(0x174c, 0x55aa, None)), None);
        assert_eq!(plan(device(0x0bda, 0x0129, None)), None);
    }

    #[test]
    fn devices_sharing_a_bridges_ids_are_told_apart_by_release() {
        // JMS583 default IDs on USB-SATA and USB-mSATA adapters: the JMicron
        // command would be an ATA hardware reset or hang until timeout.
        for (product, revision) in [
            (0x0583, Some(0x0205)),
            (0x0583, Some(0x9128)),
            (0x0583, None),
            (0xa583, Some(0x6204)),
        ] {
            assert_eq!(plan(device(0x152d, product, revision)), None);
        }
        assert_eq!(
            plan(device(0x152d, 0x0583, Some(0x0213))),
            Some(Nvme(Jmicron))
        );
        // Samsung's card reader disconnects on the ASMedia command.
        assert_eq!(plan(device(0x04e8, 0x61fd, Some(0x0005))), Some(Nothing));
        assert_eq!(
            plan(device(0x04e8, 0x61fd, Some(0x0100))),
            Some(Nvme(Asmedia))
        );
        assert_eq!(plan(device(0x04e8, 0x61fd, None)), None);
    }

    #[test]
    fn realtek_and_asmedia_cdbs_match_smartmontools() {
        assert_eq!(realtek_cdb(IDENTIFY)[..5], [0xe4, 0x00, 0x10, 0x06, 0x01]);
        assert_eq!(realtek_cdb(HEALTH)[..5], [0xe4, 0x00, 0x02, 0x02, 0x02]);
        assert!(realtek_cdb(HEALTH)[5..].iter().all(|b| *b == 0));
        assert_eq!(
            asmedia_cdb(IDENTIFY)[..8],
            [0xe6, 0x06, 0, 0x01, 0, 0, 0, 0]
        );
        assert_eq!(
            asmedia_cdb(HEALTH)[..8],
            [0xe6, 0x02, 0, 0x02, 0, 0, 0, 0x7f]
        );
        assert!(asmedia_cdb(HEALTH)[8..].iter().all(|b| *b == 0));
    }

    #[test]
    fn jmicron_phases_and_command_block_match_smartmontools() {
        assert_eq!(
            jmicron_cdb(0, 512),
            [0xa1, 0x80, 0, 0, 0x02, 0, 0, 0, 0, 0, 0, 0]
        );
        assert_eq!(jmicron_cdb(2, 4096)[..6], [0xa1, 0x82, 0, 0, 0x10, 0]);
        assert_eq!(jmicron_cdb(15, 512)[..6], [0xa1, 0x8f, 0, 0, 0x02, 0]);
        // Protocol 0 with the admin bit, never a bare 0: SAT reads a zero
        // byte 1 as a hardware reset, which is why the IDs gate this bridge.
        assert_ne!(jmicron_cdb(0, 512)[1], 0);
        let block = jmicron_block(HEALTH);
        assert_eq!(&block[..4], b"NVME");
        assert_eq!(block[8], 0x02);
        assert_eq!(block[12..16], [0xff; 4]);
        assert_eq!(block[48..52], [0x02, 0, 0x7f, 0]);
        let identify = jmicron_block(IDENTIFY);
        assert_eq!((identify[8], identify[48]), (0x06, 0x01));
        assert_eq!(identify[12..16], [0; 4]);
    }

    #[test]
    fn jmicron_replies_need_the_signature_and_carry_the_status() {
        let mut reply = [0u8; 512];
        reply[..4].copy_from_slice(b"NVME");
        assert_eq!(jmicron_status(&reply), Some(0));
        reply[20..24].copy_from_slice(&(0x0002u32 << 17).to_le_bytes());
        assert_eq!(jmicron_status(&reply), Some(2));
        // The phase bit (bit 16) is not part of the status.
        reply[20..24].copy_from_slice(&(1u32 << 16).to_le_bytes());
        assert_eq!(jmicron_status(&reply), Some(0));
        reply[0] = b'X';
        assert_eq!(jmicron_status(&reply), None);
        assert_eq!(jmicron_status(&reply[..8]), None);
    }

    #[test]
    fn every_table_row_is_reachable() {
        for (at, row) in TABLE.iter().enumerate() {
            for &product in row.products {
                let found = plan(device(row.vendor, product, row.revision));
                assert_eq!(found, Some(row.plan), "row {at}");
            }
        }
    }
}
