# Roadmap

This page lists planned work grouped by platform and hardware, interface and interaction, and dependency maintenance. See the [User guide](guide/README.md) for current features and usage, and the [Changelog](../changelog/en-US.md) for released changes.

## Platform and hardware

- [ ] **macOS support**: Platform decoupling for the `argus-core` domain models, `argus-view-logic`, and `argus-app` is complete and passes `aarch64-apple-darwin` compilation checks. Next steps are reusing the GPUI interface and application-layer services while adapting data collection, process control, system tray, shortcuts, permissions, and distribution for macOS.
- [ ] **More disk protocols**: Current support covers NVMe controller/device-level query fallback, ATA/SATA, USB-SAT, SCSI/SAS, and USB-to-NVMe bridge queries, mainstream SATA SSD mappings, and runtime and sector statistics for SATA/PATA HDDs. Future work extends SMART attribute interpretation for additional models and firmware, verifies unconfirmed host counter units, expands the USB bridge model table as hardware is tested, and adds support for RAID controllers and USB RAID enclosures that require vendor-specific commands.
- [ ] **Disks managed by vendor storage drivers**: Disks managed by Intel RST/VMD, vendor NVMe, or RAID drivers do not currently query temperature or NVMe health logs. Support will be enabled for specific drivers and versions once queries are verified to return reliably.
- [ ] **Older Intel integrated GPUs**: Building on existing Comet Lake S/H support, expand register layouts per model and verify sources for driver frequencies and measured reference clocks.
- [ ] **Granite Ridge and Raphael integrated GPU power**: Verify the graphics power-domain sensors and units, validate readings under workloads applied separately to the CPU and integrated GPU, and then expose wattage for PCI devices `1002:13C0` (Granite Ridge) and `1002:164E` (Raphael).
- [ ] **ARM64 kernel sensors**: The privileged service now reads CPU/SoC temperature and the ACPI critical trip point from whitelisted Qualcomm ACPI thermal zones (currently `QCOM0C5A`) without installing PawnIO. Other Qualcomm HIDs such as `QCOM0F5A`, `QCOM0F59`, and `QCOM0FE7`, along with per-core temperature, clocks, voltage, or power from internal sensors, remain gated on verification or officially signed modules:
  - PawnIO provides an ARM64 driver. The [signed modules](architecture/privileged-service/sensors.md#pawnio-modules) embedded in Argus load only on x64.
  - As of PawnIO.Modules 0.2.12, the only official ARM64 module, ARMMSR, only allows reading the processor identification register `MIDR_EL1` and does not provide temperature, frequency, or power readings.
- [ ] **Memory controller and temperature**: Add timing layouts for more processors beyond the [current coverage](architecture/core/hardware.md#memory-controller). Map temperature sensors to memory slots when motherboards provide a reliable mapping.
- [ ] **Other consumer hardware**. Extend coverage of models released since 2010 as interfaces and sensor layouts are confirmed. Check [Supported hardware](guide/hardware-support/supported.md) for current coverage or [submit a hardware report](guide/hardware-support.md).

## Interface and interaction

- [ ] **Extended global shortcuts**: Evaluate input approaches that distinguish left and right modifier keys, support modifier-only shortcuts, and allow dual-primary-key combinations, and verify behavior when an elevated window is in the foreground as well as global input latency. See [Global shortcuts](design/hotkey.md) for current rules.

## Dependency maintenance

- [ ] **Migrate unmaintained indirect dependencies**: Address `paste` and `ttf-parser` while preserving existing GPUI behavior and re-verifying fonts, icons, interaction, and performance. See [Dependencies and security maintenance](development/security.md#migrating-unmaintained-dependencies) for current dependency paths and candidate replacements.
