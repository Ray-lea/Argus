# Adding support for new hardware

This guide explains how to use [hardware support reports](../guide/hardware-support.md) to add support for CPUs, motherboards, memory, SSDs, and USB enclosures. It also describes the evidence needed before merging a change.

## Report format

`crates/argus-view-logic/src/hardware_report.rs` generates a summary and a JSON object with the following main fields.

| Field | Contents |
| --- | --- |
| `format` | Format version. Increment it when a field changes meaning. |
| `cpu`, `board`, `memory` | Hardware model information |
| `items` | Identifiers and reasons from `SupportGap::reason` |
| `disks` | Unsupported drives, described below |
| `sampleState` | Result of the latest attempt, such as `sampled` or `sizeUnknown` |
| `samples` | First and latest successful samples, each containing one to three frames about 500 ms apart. A failed attempt preserves earlier successful samples. |

The report covers the hardware on the page that opened it. Opening it from **About** includes all hardware. For each drive, `smart` lists each SMART attribute's ID, flags, current value, worst value, threshold, and six raw bytes, in that order. Flags and raw values are hexadecimal. The raw bytes retain device order. The `usb` field holds the enclosure's vendor ID, product ID, and revision. The `queries` field gives the status of each query.

Each frame's `table` contains the Base64-encoded SMU table. Decode it as little-endian 32-bit floating-point values limited to the first 4 KiB page. The `readings` field contains reference readings from other sensors. The `unverified` field contains values computed using a candidate layout.

The `ms` field measures milliseconds from the start of the sample set to completion of the frame read. The `referenceOffsetMs` field gives the reference completion time minus the frame completion time in milliseconds. A negative value means the reference came first. The `packageIntervalMs` field measures milliseconds between the energy counts used to calculate package power. Older reports may omit these optional timing fields. Treat missing timing information as unknown.

The report selects individual fields from the snapshot. For new fields, update [Report contents](../guide/hardware-support.md#report-contents) and `PRIVACY.md`. Extend the privacy tests `nothing_private_of_the_snapshot_gets_in` for snapshot fields and `a_disk_brings_its_attributes_and_nothing_of_its_owner` for drive fields.

## Check a report

`scripts/hardware-report.mjs` checks each report in a GitHub issue or a file. If a report has a format error, the script identifies its source, checks the remaining reports, skips export, and exits with code 1.

```powershell
node scripts/hardware-report.mjs 123                    # Read the issue and comments. Sign in with gh first.
node scripts/hardware-report.mjs report.md              # Read a saved report.
node scripts/hardware-report.mjs 123 --fixtures <dir>   # Also export samples for tests.
```

The script decodes each SMU table using a local or candidate layout and reports the value and assessment of each field in each frame.

| Assessment | Meaning |
| --- | --- |
| Match | The value agrees with an independent reading. Compare memory clock with transfer rate and the sum of rail powers with package power. |
| Mismatch | The independent reading differs. Check the offset. |
| Out of range | The position holds a different field |
| No reference | The value looks plausible. Use a screenshot from another tool to check it. |
| Model needs verification | The layout has been verified only on other CPUs. Treat these values as estimates. |

If the absolute time offset exceeds 250 ms or is unknown, the script skips the comparison for that frame and still shows the table fields. It skips power comparisons if the package interval exceeds 1 second or is unknown. Before comparing idle and load samples, check the frame count and the status of the latest attempt.

The script also searches the table for positions that change with independent readings such as package power, per-core power, and clock speeds. Confirm these candidate offsets against other sources. If readings vary too little between frames, ask the reporter for another sample under load.

For drives, the last column of the SMART attribute list shows the raw value in decimal.

`--fixtures` exports the last frame of each sample set in the final report as a `.bin` file and reference readings as a `.json` file. The latter includes CPU family, model, core count, memory speed, and relative timing. It omits the reporter's personal information. The identifier, CPU model, table version, local size, and actual frame length must agree. Export stops if any destination already exists.

## Add an SMU table layout

Two files in `crates/argus-service/vendor/cpu-layouts/` describe layouts.

- `amd-smu.json` holds verified layouts for display in the UI.
- `amd-smu-candidates.json` holds table sizes and selected offsets from public sources. These limit sample length and supply `unverified` values for reports only.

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

The identifier after `superio:` is the chip ID. The report omits register contents because reading an unknown chip's registers may change its state.

Use a datasheet or the Linux hwmon driver to confirm how to enter configuration mode, the monitoring base address, and the registers. See [SMU and motherboard sensors](../architecture/privileged-service/sensors.md#smu-and-motherboard-sensors) for access rules. Voltage dividers and wiring vary by motherboard model. Display only verified voltages.

## Add a CPU family

`module_for` in `crates/argus-service/src/sensors/cpu.rs` determines CPU support. A new family requires a signed PawnIO module and verified temperature and energy register definitions. Argus reads only registers exposed by these modules. Driver module development and signing are handled upstream.

Hygon processors (`HygonGenuine`) use AMD architecture, but PawnIO's `AMDFamily17` module accepts only AMD CPUs. Support requires upstream to lift that restriction and sign the module again. The UI explains this dependency and omits the report action (`SupportGap::reportable`).

## Add a memory controller

The identifier after `memory:` contains the CPU vendor, family, and model, followed by the memory type. Support depends on the processor identity and memory type, as defined in `intel.rs` and `amd.rs` under `crates/argus-service/src/sensors/cpu/memory/`.

Verify timing register offsets and bit fields against the CPU datasheet or Linux EDAC driver, then compare the results with the reporter's timing screenshot. Server platforms have multiple memory controller nodes and require their own offsets.

## Adding a SATA SSD

The identifier after `disk:` is the model with spaces and similar characters replaced by hyphens. The `profile` function in `crates/argus-core/src/hardware/disk_details/ata_health.rs` maps models to SMART attributes. See [ATA health data](../architecture/core/disk-details.md#ata-health-data) for supported models and units.

1. Identify the product family and controller. Consult manufacturer documentation or use the [database checker](#check-the-smartmontools-database) to query `drivedb.h` from smartmontools.
2. Compare raw `smart` values with remaining life and cumulative reads and writes in the manufacturer's utility to establish attribute IDs and units.
3. If the same model uses different controllers, narrow the match by firmware or distinctive attribute IDs. Put models that share a controller across brands in `ata_health/oem.rs` and check model, firmware, and attribute IDs together.
4. Add tests using the reported attribute values. Omit other details about the reporter.

Leave attributes with unknown units undecoded. The UI still displays the raw attribute table.

## Add a USB bridge chip

The identifier after `usb-bridge:` contains the vendor and product IDs. The `TABLE` constant in `crates/argus-core/src/hardware/disk_details/usb_bridge.rs` lists models. For matching rules, see [USB bridges](../architecture/core/disk-details.md#usb-bridges).

Add only devices whose bridge chip is confirmed by `drivedb.h` or manufacturer information. Avoid asking reporters to try vendor-specific commands in sequence. The same command can have different meanings on different chips and may reset or disconnect a device. When several chips share an ID, use the report's `revision` to narrow the match.

## Requirements for all hardware changes

Apply these rules to every addition.

- Add only read operations. Discuss register writes, new driver modules, or higher privileges in an issue first.
- Identify each field's source, such as a datasheet, kernel driver, or report number.
- Leave unverified fields missing. The interface shows “—”.
- Update [Supported hardware](../guide/hardware-support/supported.md) in the same commit. List product families and omit SMU table versions, offsets, and device IDs.
