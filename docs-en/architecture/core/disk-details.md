# Disk details API

This page describes the file responsibilities, call flow, and returned fields of the disk details API, NVMe, ATA, and SCSI queries, health status evaluation, and ATA health data mappings, units, and references.

Disk details is a one-shot read-only query keyed by physical disk number, triggered only by an explicit frontend request and separate from periodic sampling. Disk temperature and active time continue to be maintained by periodic sampling.

Local reads retrieve basic identity, sectors, TRIM, NVMe controller identity and health log, PCIe link, and Windows failure prediction. The existing privileged service supplements ATA/SAT identity, SMART attributes, and SCSI health logs.

## File responsibilities

The responsibilities of `hardware/disk_details.rs` and the files under `hardware/disk_details/` are:

| File | Responsibility |
| --- | --- |
| `disk_details.rs` | Return structures and entry points: `query` performs local reads only; `query_privileged` adds fixed queries via the privileged service |
| `io.rs` | Executes local queries with a zero-access handle: storage properties, NVMe protocol queries, and PCIe link |
| `nvme.rs` | Parses NVMe Identify Controller and health log (02h) |
| `pcie.rs` | Reads PnP link properties of the matching disk controller (without reading PCI registers) and returns the controller's driver service name |
| `legacy.rs` | Fixed read-only health queries: Windows failure prediction and ATA, SAT, and SCSI commands |
| `ata.rs` | Parses ATA IDENTIFY and SMART sectors, preserving vendor raw bytes as-is |
| `scsi.rs` | Parses length-bounded SCSI INQUIRY and LOG SENSE responses |
| `ata_health.rs`, `ata_health/hdd.rs` | Interprets existing SMART attributes by drive model, with separate handling for HDDs; see [ATA health data](#ata-health-data) |

## Call flow

The host command `AppCommand::DiskDetails { index }` calls `commands::disk_details(index)`, which runs `argus_service::disk_details(index)` under the disk-read guard marker. It returns `DiskDetails` for the given `PhysicalDrive` index; if the previous session ended abnormally after a read, automatic reads are paused—see [Native host](../host.md).

Reading first calls `hardware::disk_details::query(index)` using a local zero-access handle. ATA, SATA, USB, SCSI, SAS, and RAID devices then fetch supplemental data through the running privileged service. Each request reads a fresh copy of SMART data and closes the handle when done.

Devices are opened with zero access and queried via Windows storage property IOCTLs. PCIe parameters are retrieved from the PnP device tree matching the physical disk number, using only properties from the nearest PCI controller node. Queries use existing system permissions and report the corresponding status when denied by the device or driver.

## Return fields

The fields returned in `DiskDetails` are:

| Field | Contents and units |
| --- | --- |
| `identity`, `capacityBytes`, `volumes` | Model, firmware, serial number, bus and raw bus number, removable flag, capacity in bytes, and drive letters |
| `solidState`, `logicalSectorBytes`, `physicalSectorBytes`, `trimEnabled` | Media type, logical/physical sector sizes in bytes, and TRIM support in the Windows storage stack |
| `pcieLink` | Current and controller-maximum PCIe generation and lane width; missing fields are `null`, maximum uses controller endpoint capability |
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

The returned `scope` is `controller` or `device`; multiple namespaces on the same controller may share counters.

128-bit cumulative counters are serialized as decimal strings to preserve full precision. NVMe read/write data units are converted at 512,000 bytes per unit while also returning the raw count; on multiplication overflow the converted value is `null`. Temperatures keep their raw Kelvin values alongside Celsius values, preserving slots for unreported sensors.

Estimated life is `max(0, 100 - percentageUsed)`, independent of critical warnings. Critical warnings are returned as the raw byte (`criticalWarning`), preserving bits defined by newer revisions. The UI lists each set warning bit individually, displaying undefined bits as "Other critical warning" separately from the life estimate.

For interface specifications, see [Working with NVMe devices](https://learn.microsoft.com/en-us/windows/win32/fileio/working-with-nvme-devices), [NVME_HEALTH_INFO_LOG](https://learn.microsoft.com/en-us/windows/win32/api/nvme/ns-nvme-nvme_health_info_log), and [NVME_IDENTIFY_CONTROLLER_DATA](https://learn.microsoft.com/en-us/windows/win32/api/nvme/ns-nvme-nvme_identify_controller_data).

## ATA and SCSI queries

Under standard permissions, Argus first queries `IOCTL_STORAGE_PREDICT_FAILURE`; only valid SMART sectors from ATA/SATA buses are parsed with the ATA layout.

The privileged service issues fixed ATA IDENTIFY and SMART READ DATA / READ THRESHOLDS / RETURN STATUS commands via ATA pass-through or SAT 16/12-byte commands. When ATA identify does not succeed, it tries SCSI VPD 80h and LOG SENSE 2Fh / 0Dh / 03h / 02h.

Among SAT commands, only SMART RETURN STATUS sets `CK_COND` to request ATA register return, reading the returned registers from either descriptor-format or fixed-format sense data.

Data-reading commands leave this bit clear, matching smartmontools and CrystalDiskInfo. Setting it causes even successful commands to complete with `CHECK CONDITION`, which can cause USB bridges and storage drivers to drop data or sense data.

Each pass-through command times out after 2 seconds, and no further commands are issued once the 20-second budget is exhausted. Only one disk details query may run in the service at a time. Queries never enable SMART, trigger self-tests, or send write commands.

ATA IDENTIFY also parses ATA standard, current and maximum SATA speed, write cache, and NCQ support; new identity fields absent from older service versions remain unknown.

ATA sectors validate length, checksum, and duplicate attribute IDs; thresholds are matched by attribute ID and raw attribute bytes are preserved. SCSI pages validate page code, parameter length, and duplicate IDs, preserving ASC/ASCQ.

## Health status evaluation

Only valid thresholds on pre-fail attributes participate in failure evaluation. USB bridges frequently drop the registers returned by SMART RETURN STATUS, leaving failure prediction unavailable.

When failure prediction is unavailable, the UI (`argus-view-logic::disk_health_sheet`) evaluates attributes the same way as smartmontools: if any pre-fail attribute reaches its threshold, failure is predicted; otherwise it passes. If attributes have no thresholds and no parsed anomaly indicators, health status is shown as "Unknown".

## ATA health data

`ata_health` parses remaining life, temperature, cumulative host reads/writes, power-on hours, power cycles, unsafe shutdowns, and uncorrectable errors from raw attributes by model and firmware; recognized Intel models also provide available spare percentage and threshold.

Unrecognized models keep their raw attributes while life and cumulative reads/writes remain unknown. The client runs the same parser when receiving raw attributes from an older service. Vendor-specific USB/RAID commands and mappings for additional models are tracked in the [Roadmap](../../roadmap.md).

### Recognized SSDs

The following SSD families use dedicated mappings:

| Vendor | Series |
| --- | --- |
| Samsung | 750/830/840/850/860/870 and select OEMs; PM/SM863, PM/SM883, PM893, and other enterprise series |
| Crucial | MX100/200/300/500, BX300/500, M500/M550, BX100/BX200 |
| Micron | 1100/1300/M600, 5100/5200/5210/5300/5400 |
| Intel, Solidigm | Recognized Intel SATA series, Intel/Solidigm S45x0/S46x0, Intel X25/320/540/545 series |
| Kingston | A400/UV400/UV500/KC600, KC310/KC400/HyperX Savage/DC500 |
| WD, SanDisk | WD Blue/Red/Green SATA, SanDisk Ultra 3D, Ultra II |
| ADATA | SP550, SU630/635/650/655/800/900 |
| HP | S700 |
| Plextor | M3/M5/M6/M7VC/M8VC/S2G |
| Toshiba, Kioxia | Toshiba TR150/TR200/TL100 and select OEMs, Kioxia EXCERIA SATA |
| Seagate | BarraCuda/120, IronWolf 125/Pro |
| SK hynix | Gold S31, SC311/SC401 |

Some families in the table share a mapping or parse only a subset of readings:

- **Micron mapping**: Crucial MX100/200/300/500, BX300/500, M500/M550, and the Micron series listed above.
- **SMI mapping**: Silicon Motion (SMI) controller drives including ADATA SP550, SU630/635/650/655/800/900, HP S700, and Crucial BX100/BX200.
- **SK hynix**: Gold S31 and SC311/SC401 parse life only. Because host counter units vary across generations, host reads and writes keep their raw attributes without byte conversion.

Models using the SMI mapping must report attributes 160, 161, and 169 together. Drives sold under the same name may switch controllers, and only the SMI attribute layout confirms the 32 MiB counter unit and the life meaning of attribute 169; if any of the three is missing, the drive is treated as unrecognized.

### Counter units and life

Host read/write counter units for recognized models are:

- **512 bytes**: Samsung host reads and writes, and Micron-mapped host writes. Micron-mapped models do not report total host reads.
- **32 MiB**: Intel and Solidigm, Kingston KC600, and recognized SMI-mapped, Plextor, and Toshiba/Kioxia models.
- **GiB**: Kingston A400/UV400/UV500, KC310/KC400/HyperX Savage/DC500, and recognized WD/SanDisk and Seagate models.

Remaining life uses either the normalized value or raw bytes of the designated attribute:

- Kingston A400 firmware `03070009` uses normalized life; other recognized firmwares use raw life.
- Samsung enterprise series prefer attribute E9 for life.
- Toshiba/Kioxia subtract 100 from the normalized value of attribute AD to obtain remaining life.
- Seagate BarraCuda/120 and related models use the raw life field of attribute E7.
- SK hynix Gold S31 uses normalized life; SC311/SC401 use raw life.

Zero remaining life is preserved as 0%, while missing or invalid fields remain `null`.

### Hard disk drives

HDD mappings cover the following series:

- Seagate BarraCuda / IronWolf / Exos and other ST series
- WD, HGST/Hitachi, and WD Ultrastar
- Toshiba DT/HD/MG/MD/MQ/MK series
- Recognized legacy ATA series from Samsung SpinPoint, Maxtor, Fujitsu, and Hitachi DK

HDDs display runtime and sector counts, showing "Caution" when reallocated, pending, or offline uncorrectable sectors are present.

Certain models require unit conversions:

- **Power-on time**: converted to hours from minutes on select Maxtor and Hitachi DK drives, half-minutes on older Samsung drives, and seconds on older Fujitsu drives.
- **Temperature**: converted from tenths of a degree Celsius on SV0412H/SV1204H.
- **Read/write totals**: F1/F2 on Seagate 512-byte logical-sector drives are converted in 512-byte units; other sector formats retain raw values.

### Mapping references

Model mappings are based on the following sources:

- [smartmontools drive database](https://github.com/smartmontools/smartmontools/blob/main/drivedb/drivedb.h)
- [CrystalDiskInfo vendor parsing](https://github.com/hiyohiyo/CrystalDiskInfo/blob/master/AtaSmart.cpp)
- [Intel 730 specification](https://www.intel.com/content/dam/www/public/us/en/documents/product-specifications/ssd-730-series-spec.pdf)
- [Kingston UV400 SMART](https://media.kingston.com/support/downloads/UV400-SMART-attribute.pdf)
- [Kingston KC600 SMART](https://media.kingston.com/support/downloads/KC600-SMART-attribute.pdf)
- [ATA IDENTIFY fields](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/ata/ns-ata-_identify_device_data)
