# Supported hardware

This page lists supported consumer hardware, available readings, and exceptions. For unlisted hardware, Argus still shows data from Windows and drivers. To request additional readings, [submit hardware data](../hardware-support.md#submit-hardware-data).

## Requirements

Argus targets consumer products released since 2010. Detection and available readings depend on the device.

| Device | Requirement | For unlisted models |
| --- | --- | --- |
| Processor | [Kernel sensors](../settings/kernel-sensors.md) | Windows usage and frequency, without temperature or voltage |
| Motherboard sensor chip | Kernel sensors | No motherboard fan speeds |
| Memory controller | Kernel sensors | Firmware module specifications without live timings |
| SATA drive | Privileged service | For SSDs, raw SMART attributes without remaining life or total reads and writes |
| USB enclosure | Privileged service | Standard commands, which some enclosures cannot use for health data |
| NVMe drive | Windows inbox NVMe driver | Standard interface across models |
| GPU | Graphics driver | Fields exposed by the driver |

Kernel sensors support single-socket x64 PCs and the dual-socket Xeon platforms listed below. ARM64 PCs use the privileged service to read whitelisted (currently `QCOM0C5A`) Qualcomm ACPI protection zones and provide optional SoC temperature and the ACPI critical trip point; other Qualcomm HIDs are not supported yet. ARM64 uses Windows data for clocks and power. For sources and calculations, see [Hardware data sources and limits](../hardware-data.md).

## Processors

Argus selects a method by processor generation. Unsupported readings show “—”.

### Intel processors

Dual-socket Xeon E5-2600 v3 and v4 systems, and dual-socket Xeon Scalable processors of model 55h such as the Gold 6242R, show per-socket package temperatures, per-core readings, and the combined package power of both processors. Windows must report a complete mapping of cores to sockets. On dual-socket systems, Argus does not collect ring readings, per-package power limits, or motherboard and memory sensors.

On single-socket systems, support covers Family 6 Core, Pentium, Celeron, Atom, and Xeon processors with the same architecture.

| Reading | Coverage |
| --- | --- |
| Core and package temperatures, thermal status, power | All, subject to available hardware meters |
| Requested voltage (VID) | Verified models from 2nd-generation Core through Core Ultra 200, excluding Atom |
| Ring frequency and multiplier | Verified models from 4th-generation Core onward |
| Performance limit reasons | 6th- through 14th-generation Core |

Argus uses DTS and package temperatures and reads power from RAPL MSRs. It checks temperature validity bits and temperature targets. Some Atom generations use different energy units.

For 6th- through 14th-generation Core, Argus reads core performance limit register `0x64F`. It uses the Intel SDM bit definitions for PL1, PL2, turbo ratio limits, turbo transition attenuation, VR thermal alerts, current (VR TDC), running average thermal limits, residency state regulation, and other limits. PL1 and PL2 replace the generic package thermal power-limit flag. Models with unverified bit definitions show thermal status only.

Argus does not estimate ring or graphics domain limit reasons, hardware core or package C-state counters, laptop EC fan speeds, or voltage regulator telemetry.

### Early AMD processors

Family 10h–16h includes Phenom II, Athlon, FX, A-series, and early APUs. These processors use the corresponding module's PCI/SMU temperature interface and COFVID. Legacy Tctl appears as “Control temperature (Tctl)” to reflect its purpose.

### AMD Ryzen and Threadripper

Family 17h–1Ah provides SMN temperatures, per-core and package energy, and APERF/MPERF. Extended readings such as power limits, supply rails, and memory clocks use SMU tables for these families.

| Family | Code names or coverage |
| --- | --- |
| Ryzen 2000G and 3000G APUs and mobile counterparts | Raven Ridge, Picasso, Dali |
| Ryzen 3000 desktop, Threadripper 3000 | Matisse, Castle Peak |
| Ryzen 4000 APUs and some 5000 mobile processors | Renoir, Lucienne |
| Ryzen 5000 desktop, Threadripper PRO 5000 | Vermeer, Chagall |
| Ryzen 5000 APUs | Cezanne |
| Ryzen 6000 and 7035 mobile | Rembrandt |
| Ryzen 7000 desktop | Raphael, selected table versions |
| Ryzen 7045HX and 8040HX mobile | Dragon Range. Some table versions provide package readings and per-core temperature, power, and C-state residency |
| Ryzen 8000G | Phoenix desktop |
| Ryzen 9000 desktop, including Ryzen 9 9950X | Granite Ridge |
| Ryzen AI 300 | Strix Point |
| Ryzen AI 9 HX 470 | PPT, TDC, and EDC limits and current values on some firmware versions |
| Threadripper 7000 and 9000 | Storm Peak, Shimada Peak |

A BIOS update may change the SMU table version on the same processor. Argus requires an exact match. Unknown versions retain basic MSR/SMN readings and skip extended fields.

Extended readings are unavailable for the following families.

- Ryzen 1000 and 2000 desktop and Threadripper 1000 and 2000.
- Common table versions on Ryzen 7040 and 8040 mobile processors.
- Ryzen AI Max and the Krackan Point models in Ryzen AI 300.
- Van Gogh handheld processors.

Zen 4 and Zen 5 supply voltages come from SVI3 telemetry. On models with disabled cores, such as some 6-core and 12-core configurations, Argus skips disabled slots to avoid false per-core readings. For exact versions and the bitmap, see [SMU and motherboard sensors](../../architecture/privileged-service/sensors.md#smu-and-motherboard-sensors).

Hygon temperatures and voltages are unavailable due to a PawnIO module limitation. See [Unsupported hardware notices](../hardware-support.md#unsupported-hardware-notices).

## Motherboard sensor chips

Argus displays fan speeds by hardware channel number on these chips.

| Vendor | Fan channels | Chips |
| --- | --- | --- |
| Nuvoton | 5 | NCT6779D |
| Nuvoton | 6 | NCT6791D, NCT6792D, NCT6792DA, NCT6793D, NCT6795D, NCT6796D |
| Nuvoton | 7 | NCT6701D, NCT6796DR, NCT6797D, NCT6798D, NCT6799D |
| Nuvoton | Up to 16 | NCT6687D and NCT6687D-R on MSI motherboards, limited to the channels that the firmware enables |
| ITE | 2 | IT8638E |
| ITE | Up to 4 | IT8613E, shown under hardware channel numbers 2 through 5 |
| ITE | 5 | IT8728F |
| ITE | 6 | IT8689E, IT8696E |

Motherboard voltages and temperatures require model-specific support. Only the ASUS ROG STRIX X670E-A GAMING WIFI is currently supported. Intel platforms also show chipset temperature. See [Motherboard sensors](../hardware-data.md#motherboard-sensors).

Laptop fans controlled by an embedded controller are outside the scope of this feature.

## Memory controllers

Live timings come from the memory controller for the following processor and memory combinations.

| Processor | Memory |
| --- | --- |
| Intel 2nd- through 5th-generation Core | DDR3 |
| Intel 6th- through 9th-generation Core and 10th-generation Core (Comet Lake) | DDR3, DDR4 |
| Intel Core mobile processors based on Kaby Lake-U, such as the i7-8550U, and Comet Lake-U, such as the i7-10710U | LPDDR3 |
| Intel 11th-generation Core | DDR4, plus LPDDR4 on Tiger Lake |
| Intel 12th- through 14th-generation Core | DDR4, DDR5, LPDDR4, LPDDR5 |
| Intel Core Ultra 100 and 200 | DDR5, LPDDR5 |
| AMD Ryzen 1000 through 5000 | DDR4 |
| AMD Ryzen 6000 through 9000 and Ryzen AI 300 | DDR5 |
| Controllers of the same model as in the AMD Ryzen 7 6800HS and Ryzen AI 9 HX 370 | LPDDR5 |

Exceptions include 10th-generation Ice Lake, Intel HEDT platforms such as X99 and X299, Intel server platforms, Threadripper 3000 and later, and AMD LPDDR combinations not listed above. For register layouts and sources, see [Memory controller](../../architecture/core/hardware.md#memory-controller).

Temperature readings require DDR4 or DDR5 modules with sensors and exclude soldered memory. These readings are unavailable on Intel server and HEDT platforms. See [Memory module parameters](../hardware-data.md#memory-module-parameters).

## Drives

NVMe drives use a standard interface. SATA drives and USB enclosures use model-specific detection.

### SATA SSDs

These families support decoding of remaining life, cumulative reads and writes, and power-on statistics, subject to the exceptions below.

| Brand | Supported families |
| --- | --- |
| Samsung | 750, 830 through 870, 883 DCT, PM863, PM883, PM893, SM863, SM883, PM851a mSATA 1 TB, selected OEM models |
| Crucial | MX100, MX200, MX300, MX500, BX100, BX200, BX300, BX500, M500, M550 |
| Micron | 1100, 1300, M600, 5100, 5200, 5210, 5300, 5400 |
| Intel / Solidigm | X25-M, 320, 330, 335, 510, 520, 525, 530, 535, 545s, 730, DC S3500 through S4620 |
| Kingston | A400, KC310, KC400, KC600, UV400, UV500, DC500, HyperX Savage |
| Western Digital | WD Blue, Green, and Red SATA models |
| SanDisk | Ultra Plus 128 GB, Ultra II, Ultra 3D, some versions of SSD PLUS 240 GB |
| SanDisk CloudSpeed Gen II | SDLF1CRR-019T-1HA1 with matching firmware and SMART attributes |
| Seagate | BarraCuda SSD, IronWolf 110, IronWolf 125, IronWolf Pro 125 |
| Toshiba / Kioxia | TR150, TR200, TL100, EXCERIA SATA, THNSNC, THNSNJ, THNSNK, KSG60 |
| SK hynix | Gold S31, SC311, SC313, SC401 |
| Plextor | M3, M5, M6, M7V, M8V, S2G |
| ADATA | SP550, SU630, SU635, SU650, SU655, SU800, SU900 |
| ZHITAI | SC001 Active, SC001 XT |
| Lexar | NS100, NQ100 |
| PNY | CS900, CS1311, CS2211, Elite portable SSD |
| Patriot | Blast, Blaze, Burst, Burst Elite, Flare, Ignite |
| Goodram | CX400, Iridium Pro, IRDM |
| HP | S600, S700 |
| HPE | MK0800GCTZB 800 GB |
| tigo | SSD 120GB |
| Great Wall | GW500 240GB with firmware `HP3C09B3` |
| Phison | SSO512GTLC9-SBC-4 |
| ROMSIA | A400128G |
| Generic models | Some Silicon Motion-based drives labeled “SSD 1TB” or “SATA SSD” |
| Other brands | Fanxiang S101, Hikvision E100, Acer SA100, MSI S270, Verbatim Vi550 and Vi560, Corsair Force LE, and others |

The same model can ship with different controllers. ADATA, HP, ZHITAI, Lexar, PNY, Patriot, Goodram, the other brands listed above, and Crucial BX100 and BX200 require a matching SMART attribute set or firmware version. A mismatch leaves that model unsupported.

The PM851a mSATA must also provide the attributes for life and total reads and writes. The SanDisk Ultra Plus and SSD PLUS, the HPE, tigo, Great Wall, Phison, and ROMSIA models, and the generic models above require both a matching firmware version and matching SMART attributes. For drives connected over USB, Argus uses the ATA model that the drive reports.

Some drives lack individual readings.

- SK hynix models omit total reads and writes.
- Lexar NS100 omits remaining life.
- Phison-based models with firmware starting with `S9` omit total reads and writes.
- HPE MK0800GCTZB shows remaining life, temperature, and power-on hours. The SMART attributes of the supported firmware lack total reads and writes.
- Phison SSO512GTLC9-SBC-4 provides total writes but not total reads.
- Some versions of the ZHITAI SC001 XT 2 TB provide remaining life, temperature, and power-on statistics. The SMART table shows raw values for total reads and writes.

For controllers, units, and sources, see [ATA health data](../../architecture/core/disk-details.md#ata-health-data).

### Mechanical drives

These families show power-on statistics, start/stop cycles, head load counts, sector errors, and interface CRC counts.

| Brand | Supported families |
| --- | --- |
| Seagate | ST-prefixed BarraCuda, IronWolf, Exos, and others, including total reads and writes |
| Western Digital / HGST | WD-prefixed models, Ultrastar, Hitachi Deskstar and Travelstar |
| Toshiba | DT, HDW, MD, MG, MK, MQ, and others |
| Older brands | Selected Samsung SpinPoint, Maxtor, and Fujitsu models |

### USB enclosures

Argus reads health data from NVMe enclosures and portable SSDs through commands specific to these USB bridge chips.

| Bridge | Supported products |
| --- | --- |
| Realtek RTL9210, RTL9211, RTL9220 | Lexar E300, Transcend TS-CM10G, selected Netac and Sabrent enclosures |
| JMicron JMS581, JMS583 | Kioxia EXCERIA PLUS and selected Lexar portable SSDs |
| ASMedia ASM2362, ASM2364, ASM2464PD | Samsung T7, T7 Shield, T9, Crucial X9 Pro, X10, selected SanDisk portable SSDs |

ASMedia products also include Western Digital Elements SE, Seagate FireCuda Gaming SSD, ASUS ROG Strix Arion, OWC Express 1M2, StarTech enclosures, and Buffalo SSD-PSTA/N.

Some JMS583 revisions are shared with USB-to-SATA adapters. Only confirmed NVMe revisions receive special commands. SATA enclosures use standard SAT commands and rarely need model-specific support. See [USB bridges](../../architecture/core/disk-details.md#usb-bridges) for models and matching rules.

## Graphics cards

GPU drivers supply telemetry. Argus accepts any model and shows “—” for fields the driver omits.

### NVIDIA GPUs

Argus uses the driver's NVML for temperature, clocks, board power, power limits, and clock policies. NVML does not expose voltage.

### AMD GPUs

AMD cards use ADL2 PMLog. Discrete cards can use Overdrive 6 for chip power. Integrated GPUs use the PMLog graphics-core readings. Overdrive 5 supplements temperature, clocks, and voltage. Older drivers or models without these APIs retain D3DKMT readings.

### Intel GPUs

Intel HD, UHD, Iris, and Arc use D3DKMT. On supported devices, IGCL supplements temperature, clocks, voltage, and power according to field availability. IGCL excludes 10th-generation Core.

IGCL telemetry such as temperature works without a power domain. Argus keeps multiple unlabeled power domains separate. Missing integrated GPU fields stay unavailable even when CPU temperature or package power is available.

On an integrated GPU, IGCL chip energy covers the entire processor package including CPU cores. On 13th-generation Core it matches RAPL package energy, and power domain labels omit the scope. Argus therefore skips IGCL power for integrated GPUs. Single-socket Intel systems use RAPL PP1, read directly when kernel sensors are enabled or via Windows Energy Meter otherwise. If neither source is available, the reading stays blank.

### Comet Lake integrated graphics

On single-socket 10th-generation Core (Comet Lake S/H, such as UHD 630), enabling kernel sensors allows IntelMCHBAR to read GT temperature, frequency, requested voltage (VID), GT and media activity, and performance limit status. Integrated GPU power uses RAPL PP1 with a fallback to Windows counters.

In RC6 sleep or with slices powered down, the current clock can be a valid 0 MHz. Minimum and maximum clocks reflect hardware limits. The DDR transfer rate is about twice the shared memory clock. For register definitions and conversions, see [Comet Lake integrated GPU registers](../../architecture/privileged-service/sensors.md#comet-lake-integrated-gpu-registers).
