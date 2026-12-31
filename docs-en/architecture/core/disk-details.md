# Disk details API

This page describes the file responsibilities, call flow, and returned fields of the disk details API, NVMe, ATA, SCSI, and USB bridge queries, health status evaluation, and supported models, counter units, and mapping references for ATA health data.

Disk details is a one-shot read-only query keyed by physical disk number, triggered only by an explicit frontend request and separate from periodic sampling. Disk temperature and active time continue to be maintained by periodic sampling.

Local reads retrieve basic identity, sectors, TRIM, NVMe controller identity and health log, PCIe link, and Windows failure prediction. The existing privileged service supplements ATA/SAT identity, SMART attributes, SCSI health logs, as well as NVMe identity and health logs read through USB bridges.

## File responsibilities

The responsibilities of `hardware/disk_details.rs` and the files under `hardware/disk_details/` are:

| File | Responsibility |
| --- | --- |
| `disk_details.rs` | Return structures and entry points: `query` performs local reads only; `query_privileged` adds fixed queries via the privileged service |
| `io.rs` | Executes local queries with a zero-access handle: storage properties, NVMe protocol queries, and PCIe link; `HealthLog` lets periodic sampling read the health-log temperature instead (see [Disk counters and temperature](hardware.md#disk-counters-and-temperature)) |
| `nvme.rs` | Parses NVMe Identify Controller and health log (02h) |
| `pcie.rs` | Reads PnP link properties of the matching disk controller (without reading PCI registers) and returns the controller's driver service name |
| `legacy.rs` | Fixed read-only health queries: Windows failure prediction and ATA, SAT, and SCSI commands; orders USB bridge queries according to the USB device model table |
| `usb.rs` | Locates the USB device hosting the disk in the PnP device tree: speed negotiated on the hub port, plus vendor ID, product ID, and revision from hardware IDs |
| `usb_bridge.rs` | USB bridge model table, Realtek / JMicron / ASMedia vendor command construction and response validation, and per-connection outcome tracking; see [USB bridges](#usb-bridges) |
| `ata.rs` | Parses ATA IDENTIFY and SMART sectors, preserving vendor raw bytes as-is |
| `scsi.rs` | Parses length-bounded SCSI INQUIRY and LOG SENSE responses |
| `ata_health.rs`, `ata_health/` | A shared decoder summarizes SMART attributes. `ssd.rs` selects the SSD layout and `hdd.rs` handles HDDs; see [ATA health data](#ata-health-data) |

## Call flow

The host command `AppCommand::DiskDetails { index }` calls `commands::disk_details(index)`, which runs `argus_service::disk_details(index)` under the disk-read guard marker. It returns `DiskDetails` for the given `PhysicalDrive` index; if the previous session ended abnormally after a read, automatic reads are paused—see [Native host](../host.md).

Reading first calls `hardware::disk_details::query(index)` using a local zero-access handle. ATA, SATA, USB, SCSI, SAS, and RAID devices then fetch supplemental data through the running privileged service. Each request reads a fresh copy of SMART data and closes the handle when done.

Devices are opened with zero access and queried via Windows storage property IOCTLs. PCIe parameters are retrieved from the PnP device tree matching the physical disk number, using only properties from the nearest PCI controller node. Queries use existing system permissions and report the corresponding status when denied by the device or driver.

NVMe controllers connected over Thunderbolt or USB4 are identified via the PCI bus driver's `DEVPKEY_PciDevice_IsTunneledDevice` property, which is set under both Intel Thunderbolt drivers and the Windows USB4 Connection Manager. When that property is absent, Argus walks up the device tree: if another downstream port of the same PCIe switch hosts a Thunderbolt or USB4 host interface, the drive is treated as tunneled; root ports are excluded from this check. Host interfaces are identified by driver service `nhi`, `TbtBusDrv`, or `Usb4HostRouter`, or class code `0C0340`.

USB link speed queries the hub port's connection info and SuperSpeed / SuperSpeedPlus flags first. When operating at SuperSpeedPlus, Argus queries `IOCTL_USB_GET_NODE_CONNECTION_SUPERSPEEDPLUS_INFORMATION` and takes the lower per-lane speed and lane count across the receive and transmit directions.

## Return fields

The fields returned in `DiskDetails` are:

| Field | Contents and units |
| --- | --- |
| `identity`, `capacityBytes`, `volumes` | Model, firmware, serial number, bus and raw bus number, removable flag, capacity in bytes, and drive letters |
| `solidState`, `logicalSectorBytes`, `physicalSectorBytes`, `trimEnabled` | Media type, logical/physical sector sizes in bytes, and TRIM support in the Windows storage stack |
| `pcieLink` | Current and controller-maximum PCIe generation and lane width; missing fields are `null`, maximum uses controller endpoint capability; `tunneled` indicates a Thunderbolt/USB4 tunneled connection |
| `usbLink` | Speed negotiated between the USB disk and hub port, whether the device supports SuperSpeed and SuperSpeedPlus; SuperSpeedPlus links also report per-lane speed and lane count |
| `usbDevice` | Vendor ID, product ID, and device revision (`bcdDevice`) of the USB device hosting the USB disk, used to select bridge commands |
| `nvmeIdentity` | NVMe version, firmware and identity, volatile write cache support, Dataset Management support, and warning/critical temperature thresholds |
| `nvmeHealth` | NVMe health log readings; see details below |
| `ataIdentity` | ATA IDENTIFY identity readings; see details below |
| `scsiIdentity` | SCSI VPD 80h unit serial number |
| `smartHealth` | Windows/ATA/SAT/SCSI source, device failure prediction, ATA current/worst/threshold/6-byte raw values, and SCSI temperature and error counters |
| `viaService` | Whether supplemented via the privileged service |
| `ataHealth` | Health readings for recognized ATA/SATA drives; see details below |
| `queriedAt` | Unix millisecond timestamp when the request started |
| `queries` | Per-query status (`ready`, `unsupported`, `accessDenied`, `unavailable`, `invalidData`) and raw Win32 error code |

The three larger fields contain:

- `nvmeHealth`: raw critical warning bits, available spare and threshold, percentage used, estimated remaining life, cumulative read/write data units and commands, busy minutes, power cycles and power-on hours, unsafe shutdowns, media errors, error log entries, over-temperature minutes, and eight temperature sensors. NVMe 1.3 and later also include thermal management transition counts and durations in seconds.
- `ataIdentity`: ATA vendor model, serial number, firmware, SMART support and enabled state, device-reported rotation speed and media type, ATA standard, current and maximum SATA speed, current and maximum PATA UDMA mode, write cache, and NCQ support.
- `ataHealth`: temperature and runtime counters for recognized ATA/SATA drives; for SSDs, remaining life, cumulative reads/writes, unsafe shutdowns, uncorrectable errors, and available spare; for HDDs, start/stop count, load cycles, reallocated/pending/offline uncorrectable sectors, and interface CRC count. Also returns media category and the source attribute ID for each reading. All readings are derived from existing attributes without extra device queries.

The UI prefers NVMe, ATA, and SCSI identity in that order before falling back to the generic storage descriptor, preserving valid leading zeros in vendor serial numbers. Serial numbers appear only in explicitly requested detail results and are never written to diagnostic logs or periodic snapshots.

## NVMe queries

NVMe uses standard Identify Controller and health log queries, covering drives from any vendor that exposes the interface. When the NVMe query succeeds, ATA/SCSI health supplementation is skipped.

Query scope depends on the device:

- Native NVMe drives (controller driver `stornvme`) prefer controller-level properties and fall back to device-level properties on failure or invalid data.
- Devices on USB storage drivers presenting as SCSI/USB buses that are not confirmed HDDs, as well as confirmed SSDs on unknown buses, attempt device-level properties only so the query stays bound to the target physical disk.
- Disks on other storage drivers do not receive NVMe protocol queries; see [Storage driver restrictions](hardware.md#storage-driver-restrictions).

The returned `scope` is `controller` or `device`, or `bridge` when read through a USB bridge; multiple namespaces on the same controller may share counters.

128-bit cumulative counters are serialized as decimal strings to preserve full precision. NVMe read/write data units are converted at 512,000 bytes per unit while also returning the raw count; on multiplication overflow the converted value is `null`. Temperatures keep their raw Kelvin values alongside Celsius values, preserving slots for unreported sensors.

Estimated life is `max(0, 100 - percentageUsed)`, independent of critical warnings. Critical warnings are returned as the raw byte (`criticalWarning`), preserving bits defined by newer revisions. The UI lists each set warning bit individually, displaying undefined bits as "Other critical warning" separately from the life estimate.

For interface specifications, see [Working with NVMe devices](https://learn.microsoft.com/en-us/windows/win32/fileio/working-with-nvme-devices), [NVME_HEALTH_INFO_LOG](https://learn.microsoft.com/en-us/windows/win32/api/nvme/ns-nvme-nvme_health_info_log), and [NVME_IDENTIFY_CONTROLLER_DATA](https://learn.microsoft.com/en-us/windows/win32/api/nvme/ns-nvme-nvme_identify_controller_data).

## ATA and SCSI queries

Under standard permissions, Argus first queries `IOCTL_STORAGE_PREDICT_FAILURE`; only valid SMART sectors from ATA/SATA buses are parsed with the ATA layout.

The privileged service issues fixed ATA IDENTIFY and SMART READ DATA / READ THRESHOLDS / RETURN STATUS commands via ATA pass-through or SAT 16/12-byte commands. When ATA identify does not succeed, it tries SCSI VPD 80h and LOG SENSE 2Fh / 0Dh / 03h / 02h.

Among SAT commands, only SMART RETURN STATUS sets `CK_COND` to request ATA register return, reading the returned registers from either descriptor-format or fixed-format sense data.

Data-reading commands leave this bit clear, matching smartmontools and CrystalDiskInfo. Setting it causes even successful commands to complete with `CHECK CONDITION`, which can cause USB bridges and storage drivers to drop data or sense data.

Each pass-through command times out after 2 seconds, and no further commands are issued once the 20-second budget is exhausted. Only one disk details query may run in the service at a time. Queries never enable SMART, trigger self-tests, write to storage media, or alter device settings; the only command that sends data to the device is the JMicron bridge command block, see [USB bridges](#usb-bridges).

ATA IDENTIFY also parses ATA standard, current and maximum SATA speed, write cache, and NCQ support; new identity fields absent from older service versions remain unknown.

ATA sectors validate length, checksum, and duplicate attribute IDs; thresholds are matched by attribute ID and raw attribute bytes are preserved. SCSI pages validate page code, parameter length, and duplicate IDs, preserving ASC/ASCQ.

## USB bridges

NVMe drives inside USB enclosures connect through a USB-to-PCIe bridge chip. Windows USB storage drivers (`UASPStor`, `USBSTOR`) return `ERROR_INVALID_FUNCTION` for NVMe protocol queries and failure prediction, and SAT commands work only on USB-to-SATA bridges. `usb_bridge.rs` instead issues bridge-specific SCSI pass-through commands, sending only two NVMe Admin commands—Identify Controller (CNS 1, 4,096 bytes) and Health Information log 02h (512 bytes)—matching the layout in [smartmontools (`scsinvme.cpp`)](https://github.com/smartmontools/smartmontools/blob/main/lib/scsinvme.cpp):

| Bridge | Command | Data direction |
| --- | --- | --- |
| Realtek RTL92xx | 16-byte CDB `E4h` carrying transfer length, opcode, and low byte of CDW10 | Data-in |
| ASMedia ASM236x/2464 | 16-byte CDB `E6h` carrying opcode and CDW10 | Data-in |
| JMicron JMS58x | Three-phase 12-byte CDB `A1h`: send a 512-byte command block bearing the `NVME` signature, read data in, then read back a 512-byte reply and verify signature and NVMe status | Phase 1 data-out, remaining phases data-in |

The command block is consumed by the bridge chip and translated into an NVMe Admin command without writing to storage media. Throughout JMicron's three-phase sequence, Argus holds the global mutex `Global\Access_JMicron_SMART`—shared with CrystalDiskInfo, SIV, and similar tools—to prevent command interleaving across processes; if the mutex cannot be acquired within 2 seconds, the read is skipped.

The health log transfer is capped at 512 bytes: reading a longer log resets JMicron bridges and causes Realtek bridges to return leftover bytes from the previous command. Responses with an empty Identify model or an all-`00h` or all-`FFh` health log are rejected as invalid. Valid results populate `nvmeIdentity` and `nvmeHealth` with `scope` set to `bridge` and query statuses recorded under `usbBridgeIdentity` and `usbBridgeHealth`.

### Model table

Bridge commands are sent only to USB devices listed in the model table, matched by vendor ID, product ID, and device revision from hardware IDs using first-match order. Because the same SCSI opcode means different things to different bridge chips, blind probing causes hardware faults (see smartmontools' [drivedb.h](https://github.com/smartmontools/smartmontools/blob/main/drivedb/drivedb.h)):

- JMS583's default IDs are also reused by USB-to-SATA adapters. JMicron's `A1h` opcode is SAT `ATA PASS-THROUGH(12)`, which acts as an ATA hardware reset on such adapters and hangs USB-to-mSATA adapters until timeout. Accordingly, `152d:0583` and `152d:a583` use JMicron NVMe commands only when the device revision matches known NVMe bridge firmware.
- Samsung SD card readers and T9 portable SSDs share `04e8:61fd`, and the card reader disconnects upon receiving an ASMedia command. Devices with revision `0005` receive no pass-through commands at all.
- Sending NVMe commands first to JMS581 (`152d:0581`) can hang until timeout, so SAT is tried first; dual-protocol bridges such as RTL9211/9220 and JMS581 `a581`/`b581` (which can host either NVMe or SATA drives) try the bridge NVMe command first and fall back to SAT if rejected.

USB devices outside the model table receive only SAT and SCSI commands. Argus flags an unsupported bridge when a device with nonremovable media explicitly rejects ATA identification and provides no other health information. Access denial, timeouts and skipped queries leave support undetermined.

### Failure tracking

The privileged service tracks per-connection outcomes in memory keyed by USB device instance and most recent arrival timestamp, resetting when a device is unplugged and reconnected:

- **Rejected**: once the bridge or drive rejects a bridge command, no further bridge commands are sent for that connection, falling back to SAT when available.
- **Timed out**: if a command times out or takes 2 seconds or longer, bridge commands are suppressed for 30 minutes.
- **Disconnected**: if a command returns a device-removed error, or if the hosting USB device is no longer present afterward, all pass-through commands are disabled for devices sharing that vendor ID, product ID, and revision for the remainder of the service run, and a single diagnostic log line is written containing only those three IDs and the bridge type.

Tracking state clears when the service restarts. System crashes or hangs triggered by disk reads continue to be guarded by the host's [Disk-Read Marker](../host.md#disk-read-marker).

## Health status evaluation

Only valid thresholds on pre-fail attributes participate in failure evaluation. USB bridges frequently drop the registers returned by SMART RETURN STATUS, leaving failure prediction unavailable.

When failure prediction is unavailable, the UI (`argus-view-logic::disk_health_sheet`) evaluates attributes the same way as smartmontools: if any pre-fail attribute reaches its threshold, failure is predicted; otherwise it passes. If attributes have no thresholds and no parsed anomaly indicators, health status is shown as "Unknown".

## ATA health data

`ata_health` parses remaining life, temperature, cumulative host reads/writes, power-on hours, power cycles, unsafe shutdowns, and uncorrectable errors from raw attributes by model and firmware; recognized Intel models also provide available spare percentage and threshold.

Unrecognized models retain their raw attributes. Remaining life and cumulative read and write totals stay unknown. For SSDs, `DiskDetails::unsupported` also identifies the missing support. See [Adding a SATA SSD](../../development/hardware-support.md#adding-a-sata-ssd). The client runs the same parser on raw attributes from older services. The [roadmap](../../roadmap.md) covers vendor-specific USB and RAID commands and other model mappings.

### Supported scope and conversion rules

`ata_health/ssd.rs` normalizes spaces and letter case in the model name, then matches vendors and controllers in order. A `Profile` specifies the attribute IDs, the life calculation and the host read and write unit. For each reading, `ata_health.rs` uses the first available attribute in the list and passes its ID to the UI. Raw counts are kept when the unit is unknown.

- **SSD families**: covers Samsung, Crucial/Micron, Intel/Solidigm, Kingston, WD/SanDisk, SMI controllers, Plextor, Toshiba/Kioxia, Seagate, and SK hynix (life only). Models using the SMI mapping (ADATA, HP, and select Crucial drives) must report attributes 160, 161, and 169 together to prevent misidentifying drives that switched controllers under the same product name.
- **Brands sharing controllers**: `ssd/oem.rs` recognizes Maxio and Phison, and `ssd/smi.rs` recognizes Silicon Motion (SMI). For the match conditions, see [Brands sharing controllers](#brands-sharing-controllers).
- **Host read/write units and life**: host reads and writes are converted in 512-byte, 32 MiB or GiB units by vendor or controller. Remaining life uses the normalized value or a specified raw byte. Zero life stays 0%, and missing or invalid fields stay `null`. For the rules of each model, see the [SSD support directory](../../../crates/argus-core/src/hardware/disk_details/ata_health/ssd).
- **HDD families**: covers Seagate ST, WD/HGST/Ultrastar, Toshiba, and select legacy Samsung/Maxtor/Fujitsu/Hitachi ATA series, displaying runtime and sector counts. Displays "Caution" when reallocated, pending, or offline uncorrectable sectors are present; for model-specific time, temperature, and sector conversions on legacy drives, see `ata_health/hdd.rs`.

### Brands sharing controllers

Some ZHITAI, Fanxiang, SPCC and PNY models share a controller. Manufacturers can also change controllers without changing the model name. `ssd/oem.rs` requires both a model match and matching controller-specific attribute IDs. Generic model names such as “SPCC Solid State Disk” also require a firmware match. The Maxio and Phison rules are skipped if either SMI attribute 160 or 161 is present.

| Controller | Remaining life | Host read and write unit |
| --- | --- | --- |
| Maxio, ZHITAI SC001 with attribute 167 | Normalized attribute 231 | 512 bytes |
| Maxio, most MAS0902 and MAS1102 models | Normalized attribute 231 | GiB |
| Maxio, Lexar NS100 | Unavailable | 32 MiB |
| Phison S10 and S11 | Raw attribute 231 | GiB |
| SMI, rebranded drives with a listed model and firmware | Raw attribute 169, in the range 0–100 | 32 MiB |

When smartmontools and CrystalDiskInfo disagree on units, totals stay unknown. This includes Phison models with firmware starting with `S9`. Rebranded drives that use the SMI attribute layout must match a model and firmware in the table below and provide attributes 160, 161, 163–169, 241 and 242. For the Great Wall GW500 240GB, the order of the first 20 attributes must also match. All other models must also provide attribute 245.

### Model and firmware exceptions

In this table, host writes and reads come from attributes 241 and 242 respectively. The controller determines the meaning of attribute 245. SMI controllers record NAND writes there. SanDisk CloudSpeed drives record remaining life.

| Model | Match conditions | Basis for life and read/write totals |
| --- | --- | --- |
| Samsung PM851a mSATA 1 TB | Attributes 177, 241 and 242 | Normalized attribute 177 and 512-byte counts in [report 979](https://github.com/Ray-lea/Argus/issues/979) |
| SanDisk SSD PLUS 240 GB | Firmware `UF4304RL` and the Marvell attribute set | In [report 1010](https://github.com/Ray-lea/Argus/issues/1010), byte 2 of raw attribute 230 is the percentage used, and counts are in GiB |
| SanDisk Ultra Plus SDSSDHP128G | Firmware `X2306RL` and the Marvell attribute set | In [report 1093](https://github.com/Ray-lea/Argus/issues/1093), byte 2 of raw attribute 230 is the percentage used. Power-on hours use the low 24 bits of attribute 9. Host reads and writes are in GiB |
| SanDisk CloudSpeed Gen II SDLF1CRR-019T-1HA1 | Firmware `ZR08RPA1` and the CloudSpeed attribute set | Normalized attribute 245 in [report 1064](https://github.com/Ray-lea/Argus/issues/1064). Reads and writes are in decimal GB |
| HPE MK0800GCTZB | Firmware `5DV1HPG4` and eight characteristic attributes | In [report 1099](https://github.com/Ray-lea/Argus/issues/1099), normalized attribute 173 matches the remaining life in HWiNFO, and its raw value is 0. This attribute set has no host read or write counts |
| Phison SSO512GTLC9-SBC-4 | Firmware `SBFM61.3` and the Phison attribute set | In [report 1100](https://github.com/Ray-lea/Argus/issues/1100), raw attribute 231 and the host writes in attribute 241 (GiB) both match CrystalDiskInfo |
| ZHITAI SC001 XT 2 TB | Firmware `ZTA02001`, no attribute 167, and attributes such as erase counts 206–208 | Normalized attribute 231 in [report 1063](https://github.com/Ray-lea/Argus/issues/1063). Read and write totals keep their raw values |
| SSD 1TB | Firmware `HPS2227P` and the SMI attribute set | Life and host reads and writes compared with HWiNFO in [report 974](https://github.com/Ray-lea/Argus/issues/974) |
| ROMSIA A400128G | Firmware `T0910A0` and the SMI attribute set | SMI attribute layout in [report 1007](https://github.com/Ray-lea/Argus/issues/1007) |
| SATA SSD | Firmware `U0409A0` and the SMI attribute set | SMI attribute layout in [report 1020](https://github.com/Ray-lea/Argus/issues/1020) |
| tigo SSD 120GB | Firmware `R0724A0` and the SMI attribute set | In [report 1094](https://github.com/Ray-lea/Argus/issues/1094), raw attribute 169 is the remaining life, and host reads and writes are in 32 MiB units |
| Great Wall GW500 240GB | Firmware `HP3C09B3`, and the first 20 attributes in the [CrystalDiskInfo attribute order](https://github.com/hiyohiyo/CrystalDiskInfo/blob/99f885efb57bd98ccce8c2c24188f93c81383cec/AtaSmart.cpp#L5937-L5956) | Attribute 245 is absent in [report 1121](https://github.com/Ray-lea/Argus/issues/1121). Life uses raw attribute 169, and host reads and writes are in 32 MiB units |

Rebranded SMI drives follow the [controller detection](https://github.com/hiyohiyo/CrystalDiskInfo/blob/99f885efb57bd98ccce8c2c24188f93c81383cec/AtaSmart.cpp#L5933), [life value](https://github.com/hiyohiyo/CrystalDiskInfo/blob/99f885efb57bd98ccce8c2c24188f93c81383cec/AtaSmart.cpp#L4879) and [write conversion](https://github.com/hiyohiyo/CrystalDiskInfo/blob/99f885efb57bd98ccce8c2c24188f93c81383cec/AtaSmart.cpp#L4598) of CrystalDiskInfo. For the SanDisk units, see the [Marvell entry in smartmontools](https://github.com/smartmontools/smartmontools/blob/6771be608a569b939ac1be09d794b16a1f8889e0/drivedb/drivedb.h#L2383).

The [SMART attribute definitions](https://github.com/smartmontools/smartmontools/blob/6771be608a569b939ac1be09d794b16a1f8889e0/drivedb/drivedb.h#L2477-L2505) for CloudSpeed use attribute 13 for uncorrectable errors, and attributes 191 and 192 for normal and unexpected shutdowns respectively. Power-on time uses the low 24 bits of raw attribute 9. The [SMART counts](https://github.com/linuxhw/EnterpriseDrive/blob/66faf203c101ca6b6bb96b5eb84610374b37e7ad/SSD/SanDisk/SDLF1/SDLF1CRR-019T-1HA1/21ACBC18CB6B#L77-L80) and [ATA device statistics](https://github.com/linuxhw/EnterpriseDrive/blob/66faf203c101ca6b6bb96b5eb84610374b37e7ad/SSD/SanDisk/SDLF1/SDLF1CRR-019T-1HA1/21ACBC18CB6B#L233-L238) of a drive of the same model show that host read and write totals increase in steps of 64 GB. The raw value multiplied by 1 billion gives the number of bytes.

### Mapping references

Model mappings are based on the following sources:

- [smartmontools drive database](https://github.com/smartmontools/smartmontools/blob/main/drivedb/drivedb.h)
- [CrystalDiskInfo vendor parsing](https://github.com/hiyohiyo/CrystalDiskInfo/blob/master/AtaSmart.cpp)
- [Intel 730 specification](https://www.intel.com/content/dam/www/public/us/en/documents/product-specifications/ssd-730-series-spec.pdf)
- [Kingston UV400 SMART](https://media.kingston.com/support/downloads/UV400-SMART-attribute.pdf)
- [Kingston KC600 SMART](https://media.kingston.com/support/downloads/KC600-SMART-attribute.pdf)
- [ATA IDENTIFY fields](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/ata/ns-ata-_identify_device_data)
