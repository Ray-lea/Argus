# Adding support for new hardware

This guide explains how to use [hardware support reports](../guide/hardware-support.md) to add support for CPUs, motherboards, memory, SSDs, and USB enclosures. It also describes the evidence needed before merging a change.

## Report format

`crates/argus-view-logic/src/hardware_report.rs` generates a summary and a JSON object with the following main fields.

| Field | Contents |
| --- | --- |
| `format` | Format version. Increment it when a field changes meaning. |
| `cpu`, `board`, `memory` | Hardware model information |
| `primary`, `items` | Identifier of the primary issue, and all items. Support reasons come from `SupportGap::reason`. A single incorrect reading uses `reading`. |
| `reading` | The reading the user selected, with its device, metric, value, unit, source and state |
| `disks` | Unsupported drives, described below |
| `sampleState`, `sampleFailure`, `lastAttempts` | Result of the latest attempt, sensor error and status of each read |
| `samples` | First and latest successful samples, each containing one to three frames about 500 ms apart. A failed attempt preserves earlier successful samples. |

### Primary issue and single readings

Support data submitted from a device page lists only the problems of that device. Opening the report from **About** includes all unsupported items. The primary issue comes first, and the title and form use its identifier. For older reports without `primary`, the first item is used.

For each drive, `smart` lists each SMART attribute's ID, flags, current value, worst value, threshold, and six raw bytes, in that order. Flags and raw values are hexadecimal. The raw bytes retain device order. The `logicalSectorBytes` field gives the logical sector size. The `usb` field holds the enclosure's vendor ID, product ID, and revision. The `queries` field gives the status of each query.

**Report incorrect readings** uses the snapshot and drive details available when the window opened. The form is `data_reading.yml`, and the title contains a `reading:` identifier. `disks` and `samples` in the report are empty. Values are stored as decimal strings to keep the precision of 128-bit totals. `queriedAt` of a drive is the Unix timestamp in milliseconds when the query started. Counters that the firmware explicitly omits are marked `notProvided`. Readings that are temporarily missing are marked `unavailable` or with a specific sensor state.

When Windows supplies the clock of a core, `reading.source` is `windows`, `reading.state` tells whether that clock is available, and `reading.sensorState` gives the state of the kernel sensors separately. For example, a virtual machine can provide a clock of 2,400 MHz and return `sensorState: noData`. Missing package power stays empty.

### SMU samples

Each frame's `table` contains the Base64-encoded SMU table. Decode it as little-endian 32-bit floating-point values limited to the first 4 KiB page. The `readings` field contains reference readings from other sensors. The `unverified` field contains values computed using a candidate layout.

Entries in `coreIds` match the per-core power and clock arrays, and entries in `ccdIds` match the CCD temperatures. `smuSlots` is added only when the known topology determines the physical slots. Match by ID when checking, and keep missing positions. Older reports without IDs can still be used to view raw data and check package readings.

`receivedMs` of each sample set is the time in milliseconds from the first request until the set was received. It restarts when the samples are cleared. `attempts` records in order whether a read succeeded (`read`), failed (`failed`), returned all zeros (`empty`) or found the bus busy (`busBusy`). Only successful reads produce frames. When a retry fails, the top-level `lastAttempts` shows its result.

The `ms` field measures milliseconds from the start of the sample set to completion of the frame read. The `referenceOffsetMs` field gives the reference completion time minus the frame completion time in milliseconds. A negative value means the reference came first. The `packageIntervalMs` field measures milliseconds between the energy counts used to calculate package power. Older reports may omit these optional timing fields. Treat missing timing information as unknown.

The report selects individual fields from the snapshot. For new fields, update [Report contents](../guide/hardware-support.md#report-contents) and `PRIVACY.md`. Extend the privacy tests `nothing_private_of_the_snapshot_gets_in` for snapshot fields and `a_disk_brings_its_attributes_and_nothing_of_its_owner` for drive fields.

## Check a report

`scripts/hardware-report.mjs` checks each report in a GitHub issue or a file. If a report hides the value of `microcode` with three or more consecutive `@` characters, the script treats the microcode version as unknown. For other format errors, it identifies the source, checks the remaining reports, skips export, and exits with code 1.

```powershell
node scripts/hardware-report.mjs 123                    # Read the issue and comments. Sign in with gh first.
node scripts/hardware-report.mjs report.md              # Read a saved report.
node scripts/hardware-report.mjs 123 --fixtures <dir>   # Also export samples for tests.
node scripts/hardware-report.mjs 123 456 report.md --list
node scripts/hardware-report.mjs 123 456 --index
node scripts/hardware-report.mjs 123 456 --code superio:D592
node scripts/hardware-report.mjs 123 --report 1 --group 2 --fixtures samples
node scripts/hardware-report.mjs 123 --report all --fixtures all-samples
```

`--list` shows report numbers, sources, CPUs, identifiers, table versions, frame counts and the package power range available for checking. Report and group numbers start at 1. Duplicates are found by the full JSON content, ignoring the order of object keys. The number of each source and data block is kept.

`--index` outputs JSON indexed by all identifiers in `items`. `--code` also matches items other than the primary issue. GitHub issues are grouped by their primary issue, so unrelated devices in one computer are not treated as the same problem.

### Check readings

The script decodes each SMU table using a local or candidate layout and reports the value and assessment of each field in the frames being checked.

| Assessment | Meaning |
| --- | --- |
| Match | The value agrees with an independent reading. Compare memory clock with transfer rate and the sum of rail powers with package power. |
| Mismatch | The independent reading differs. Check the offset. |
| Out of range | The position holds a different field |
| No reference | The value looks plausible. Use a screenshot from another tool to check it. |
| Model needs verification | The layout has been verified only on other CPUs. Treat these values as estimates. |

If the absolute time offset exceeds 250 ms or is unknown, the script skips the comparison for that frame and still shows the table fields. The package power interval must be 1 to 1,000 ms. Outside this range, temperatures and similar readings can still be checked. `powerSkip` gives the reason for skipping a power comparison.

When table version `0x00540208` shows the confirmed pattern of duplicated rail fields, `anomaly` is `repeatedRails`. The script keeps the raw frame and leaves it out of the layout check and the position search. It evaluates the raw table and timing fields again, so older reports are covered too.

The script also searches the table for positions that change with independent readings such as package power, per-core power, and clock speeds. Confirm these candidate offsets against other sources. If readings vary too little between frames, ask the reporter for another sample under load.

For drives, the last column of the SMART attribute list shows the raw value in decimal.

### Export test data

By default, `--fixtures` exports the last matching report. Use `--report N` to select a report and `--group N` to select one of its sample sets. `--report all` exports every matching report, with the report number in the file names.

For each sample set, the last frame without an anomaly is written as a `.bin` file and its reference readings as a `.json` file. Export stops if every frame in a set has an anomaly. The readings file also includes CPU family, model, core count, memory speed, and relative timing. The identifier, CPU model, table version, local size, and actual frame length must agree. Export stops if any destination already exists.

## Add an SMU table layout

Two files in `crates/argus-service/vendor/cpu-layouts/` describe layouts.

- `amd-smu.json` holds verified layouts for display in the UI.
- `amd-smu-candidates.json` holds table sizes and selected offsets from public sources. These limit sample length and supply `unverified` values for reports only.

When public sources confirm only the header with power and current values, fill in `power_header` as for the [Ryzen AI 9 HX 470](../architecture/privileged-service/sensors.md#ryzen-ai-9-hx-470). All six offsets are in bytes, so multiply single-precision indexes by 4. `bytes` still holds the full table length. The service reads up to the end of the last field, rounded up to 8 bytes. The report checker validates samples against the full table length.

To promote a candidate to a supported layout, follow these steps.

1. Use the [report checker](#check-a-report) to compare idle and load samples with independent readings taken at the same time.
2. Verify units and power rail names against screenshots from tools such as HWiNFO.
3. Write only verified fields to `amd-smu.json`. For a version shared by multiple CPUs, set `processor.family`, `processor.first`, and `processor.last` to restrict the family and inclusive model range. The service and checker use the same condition.
4. Remove the version from `amd-smu-candidates.json` and update the checksums and sources in `manifest.json`.
5. Add tests based on the data exported by `--fixtures`. Omit other details about the reporter.
6. Test a development build on the same hardware model. Confirm the readings before merging.

Verify candidate layouts independently. Public projects can disagree on offsets, and CPU models sharing a table version can still use different fields.

When a version has no candidate, Argus leaves the table unread and reports `sizeUnknown` in `sampleState`. Confirm the size from a reliable source, release the candidate layout, and then ask the reporter for a sample.

## Check upstream layouts

`scripts/smu-upstream.mjs` compares upstream SMU layouts with local ones to identify candidate layouts and table sizes before reports arrive. Run it manually during release preparation.

```powershell
node scripts/smu-upstream.mjs        # List differences.
node scripts/smu-upstream.mjs --all  # Include accepted differences and reasons.
node scripts/smu-upstream.mjs --json # Output JSON.
```

The script reads and reports the latest commit on each project's default branch. ZenStates-Core supplies table sizes and offsets. RyzenAdj and ryzen_smu provide additional size checks.

| Finding | Action |
| --- | --- |
| Missing local table version | Confirm the size is genuine, then add it to `amd-smu-candidates.json` |
| Size differs from upstream | Use the smallest size reported by any source. Document the evidence for any exception. |
| Candidate offsets differ | Update the candidate from upstream |
| Supported offsets differ | Check local offsets against measurements |
| Upstream sizes disagree | Verify that the local value is the smallest and record the accepted difference |
| Version removed from ZenStates-Core | Check why upstream removed it |

The script reports differences without modifying layouts. After editing layouts, update the checksums and sources in `manifest.json`.

Record accepted differences in `scripts/smu-upstream.json`. Copy the entry from `open` in the `--json` output, remove `changed`, and add a `reason`. The script reports that entry again only when a local or upstream value changes.

If a network request or parser fails, the script reports the project and location, omits comparison results, and exits with code 1. Adapt the parser in `scripts/lib/smu-upstream.mjs` when upstream formats change. Differences alone produce exit code 0.

## Check the smartmontools database

`scripts/drivedb-upstream.mjs` compares the smartmontools drive database (`drivedb.h`) with local models. Run it manually during release preparation.

```powershell
node scripts/drivedb-upstream.mjs        # List differences.
node scripts/drivedb-upstream.mjs --all  # Include accepted differences and reasons.
node scripts/drivedb-upstream.mjs --model "<model>" --firmware "<firmware>"  # Look up one drive.
```

The comparison covers two groups.

- USB-to-NVMe bridges are compared against the model table in `usb_bridge.rs`. Record devices to skip and the reasons in `bridges` in `scripts/drivedb-upstream.json`.
- Drive families added, modified, or removed upstream since the previous check are listed separately. After review, copy the reported commit ID into `commit` in the same file.

`--model` lists matching families, firmware constraints, and attribute names. An asterisk (`*`) identifies the entry smartctl uses. Multiple matches for one model indicate that it has shipped with different controllers.

The script exits with code 1 if a network request or parser fails. Differences alone produce exit code 0.

## Add a motherboard sensor chip

The identifier after `superio:` is the chip ID. For unknown chips, the reason is `chipId`. NCT6687 probing also distinguishes a firmware mismatch (`boardFirmware`), no enabled fan inputs (`noFanInputs`) and a failed read (`boardReadFailed`). The report omits register contents. For brand-name computers, ask the reporter for the system model, the case size, and the fan zones and speeds shown by the manufacturer's tool.

Use a datasheet or the Linux hwmon driver to confirm how to enter configuration mode, the monitoring base address, and the registers. See [SMU and motherboard sensors](../architecture/privileged-service/sensors.md#smu-and-motherboard-sensors) for access rules. Voltage dividers and wiring vary by motherboard model. Display only verified voltages.

Motherboard support lives in the [board directory](../../crates/argus-service/src/sensors/cpu/board). `board.rs` handles the bus lock, probe safeguards, retries after failures and fan channel numbers. Choose where to make a change by how the chip is accessed.

| Change | File | What to verify |
| --- | --- | --- |
| Reuse existing counters | `ite.rs` or `nct67xx.rs` | Exact ID, channel count, enable bits, count conversion and stopped value |
| Read the NCT6687 family | `nct6687.rs` | EC customer ID, input enable bits and byte order of the speeds |
| Add an access protocol | `config.rs` and a separate chip module | Logical device, base address, port range, and the order of leaving and restoring |
| Add motherboard wiring | `wiring.rs` and the board files under `wiring/` | Match chip, vendor and model together. Check voltage dividers and temperature sources |

In the chip module, use `MonitorIo` to simulate readings. Cover stopped fans, channels that are not enabled and interrupted reads. Put configuration mode tests in `config/tests.rs` and confirm that the original state is restored after a failure. When checking on real hardware, keep the hardware channel numbers and compare the readings with fans spinning and stopped.

## Add a CPU family

`module_for` in `crates/argus-service/src/sensors/cpu.rs` determines CPU support. A new family requires a signed PawnIO module and verified temperature and energy register definitions. Argus reads only registers exposed by these modules. Driver module development and signing are handled upstream.

Hygon processors (`HygonGenuine`) use AMD architecture, but PawnIO's `AMDFamily17` module accepts only AMD CPUs. Support requires upstream to lift that restriction and sign the module again. The UI explains this dependency and omits the report action (`SupportGap::reportable`).

## Add a memory controller

The identifier after `memory:` contains the CPU vendor, family, and model, followed by the memory type. Support depends on the processor identity and memory type, as defined in `intel.rs` and `amd.rs` under `crates/argus-service/src/sensors/cpu/memory/`.

Verify timing register offsets and bit fields against the CPU datasheet or Linux EDAC driver, then compare the results with the reporter's timing screenshot. Server platforms have multiple memory controller nodes and require their own offsets.

## Adding a SATA SSD

The identifier after `disk:` is the model with spaces and similar characters replaced by hyphens. In the [ATA health data directory](../../crates/argus-core/src/hardware/disk_details/ata_health), `ssd.rs` defines the matching order, and the files in `ssd/` return a `Profile` by vendor or controller. See [ATA health data](../architecture/core/disk-details.md#ata-health-data) for existing models and units.

1. Identify the product family and controller. Consult manufacturer documentation or use the [database checker](#check-the-smartmontools-database) to query `drivedb.h` from smartmontools.
2. Compare raw `smart` values with remaining life and cumulative reads and writes in the manufacturer's utility to establish attribute IDs and units.
3. Choose `ssd/samsung.rs`, `ssd/wd_sandisk.rs` or `ssd/retail.rs` by vendor. For controllers shared by several brands, use `ssd/smi.rs` for Silicon Motion, and `ssd/oem.rs` for Maxio and Phison. If the same model uses different controllers, narrow the match by firmware and distinctive attributes.
4. Specify the attribute IDs, life calculation and read/write unit in one `Profile`. List attribute IDs in order of preference. An empty list skips the item. Set `unit` to `None` when the unit is unknown.
5. In `tests/reports.rs`, add tests with the model, firmware and attribute values from the report. Cover the same name with different firmware, missing characteristic attributes and invalid values. Omit other details about the reporter.

Leave attributes with unknown units undecoded. The UI still displays the raw attribute table.

## Add a USB bridge chip

The identifier after `usb-bridge:` contains the vendor and product IDs. The `TABLE` constant in `crates/argus-core/src/hardware/disk_details/usb_bridge.rs` lists models. For matching rules, see [USB bridges](../architecture/core/disk-details.md#usb-bridges).

Add only devices whose bridge chip is confirmed by `drivedb.h` or manufacturer information. Avoid asking reporters to try vendor-specific commands in sequence. The same command can have different meanings on different chips and may reset or disconnect a device. When several chips share an ID, use the report's `revision` to narrow the match.

## Requirements for all hardware changes

Apply these rules to every addition.

- Add only read operations. Discuss register writes, new driver modules, or higher privileges in an issue first.
- Identify each field's source, such as a datasheet, kernel driver, or report number.
- Leave unverified fields missing. The interface shows “—”.
- Update [Supported hardware](../guide/hardware-support/supported.md) in the same `feat` commit that adds the device support. List product families and omit SMU table versions, offsets, and device IDs. The release script uses this to place the entry under Device support in the [changelog](release.md#changelog-content).
