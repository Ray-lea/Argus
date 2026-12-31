# 适配新硬件

本页面向贡献者，说明如何根据用户提交的硬件适配报告增加处理器、主板、内存、固态硬盘与 USB 硬盘盒的支持，以及合并前需要的依据。用户提交报告的方法见[硬件适配](../guide/hardware-support.md)。

## 报告的格式

报告由摘要与一段 JSON 组成，由 `crates/argus-view-logic/src/hardware_report.rs` 生成。JSON 的主要字段如下：

| 字段 | 内容 |
| --- | --- |
| `format` | 格式版本，字段含义改变时递增 |
| `cpu`、`board`、`memory` | 硬件的型号信息 |
| `primary`、`items` | 主问题特征码及全部项目。适配原因取自 `SupportGap::reason`，单项异常读数使用 `reading` |
| `reading` | 用户选中的单项读数，包含设备、指标、数值、单位、来源和状态 |
| `disks` | 未适配的磁盘，字段见表后 |
| `sampleState`、`sampleFailure`、`lastAttempts` | 最近一次采样的结果、传感器错误和各次读取状态 |
| `samples` | 首次与最近一次成功采样，每组 1 至 3 帧，间隔约 500 ms。最近一次尝试失败时保留已有的成功样本 |

### 主问题与单项读数

从设备页提交适配数据时只列出该设备的问题，从**关于**页打开时包含全部未适配项目。主问题排在首位，标题和表单使用该项的特征码。旧报告缺少 `primary` 时取首项。

磁盘的 `smart` 逐条列出 SMART 属性，依次为编号、标志、当前值、最差值、阈值与六字节原始值。标志与原始值为十六进制，原始值保持设备返回的字节顺序。`logicalSectorBytes` 表示逻辑扇区大小，`usb` 列出硬盘盒的厂商 ID、产品 ID 与版本号，`queries` 记录各项查询的状态。

**反馈读数异常**使用打开窗口时已有的快照和磁盘详情。表单为 `data_reading.yml`，标题含 `reading:` 特征码。报告的 `disks` 和 `samples` 为空。数值用十进制字符串保存，避免丢失 128 位累计量的精度。磁盘的 `queriedAt` 是发起查询时的 Unix 毫秒时间戳。固件明确省略的计数器标为 `notProvided`，暂缺的读数标为 `unavailable` 或具体的传感器状态。

每核频率由 Windows 补充时，`reading.source` 为 `windows`，`reading.state` 表示该频率是否可用，`reading.sensorState` 单列内核传感器的状态。例如虚拟机可以提供 2,400 MHz 的频率，同时返回 `sensorState: noData`。缺失的封装功耗仍保留空值。

### SMU 采样数据

每帧的 `table` 是 SMU 表的 Base64，解码后为小端序的 32 位浮点数，长度不超过首个 4 KiB 页面。`readings` 是其他传感器的对照读数，`unverified` 是按候选布局试算的数值。

`coreIds` 与每核功耗、频率数组逐项对应，`ccdIds` 与 CCD 温度逐项对应。仅在已有拓扑能确定物理槽位时附加 `smuSlots`。核对时按编号匹配，保留缺失位置。旧报告缺少编号时仍可查看原始数据并核对封装级读数。

每组的 `receivedMs` 是首次请求至接收该组的毫秒数，清空采样后重新计时。`attempts` 按顺序记录读取成功（`read`）、读取失败（`failed`）、全零（`empty`）和总线繁忙（`busBusy`）。只有读取成功才写入帧。重试失败时可对照顶层的 `lastAttempts` 查看本次结果。

`ms` 是从本组开始采样到读完该帧的毫秒数。`referenceOffsetMs` 是对照读数完成时刻减去该帧读完时刻的毫秒数，负值表示对照读数较早。`packageIntervalMs` 是封装功耗所用的两次能量计数之间的毫秒数。旧报告缺少这两个可选字段时，时间关系标为未知。

报告的字段逐项列出，不整体写入快照。新增字段时，更新[报告的内容](../guide/hardware-support.md#报告的内容)与 `PRIVACY.md`，并补充隐私测试。快照的字段用 `nothing_private_of_the_snapshot_gets_in`，磁盘的字段用 `a_disk_brings_its_attributes_and_nothing_of_its_owner`。

## 核对报告

`scripts/hardware-report.mjs` 逐份检查 Issue 或文件中的报告。若报告用连续 3 个或更多 `@` 遮住了 `microcode` 的数值，工具将微码版本视为未知。遇到其他格式错误时，工具会指出来源，继续核对其他报告，最后以退出码 1 结束并暂停导出。

```powershell
node scripts/hardware-report.mjs 123                   # 读取 Issue 的正文与评论，需登录 gh
node scripts/hardware-report.mjs report.md             # 读取保存的报告
node scripts/hardware-report.mjs 123 --fixtures <目录>  # 另把采样写成测试数据
node scripts/hardware-report.mjs 123 456 report.md --list
node scripts/hardware-report.mjs 123 456 --index
node scripts/hardware-report.mjs 123 456 --code superio:D592
node scripts/hardware-report.mjs 123 --report 1 --group 2 --fixtures samples
node scripts/hardware-report.mjs 123 --report all --fixtures all-samples
```

`--list` 列出报告编号、来源、处理器、特征码、表版本、帧数和可核对的功耗范围。报告与组的编号均从 1 开始。按完整 JSON 内容去重，忽略对象键的顺序，保留每个来源与数据块编号。

`--index` 输出 JSON，按 `items` 的全部特征码建立索引。`--code` 也匹配非主问题。Issue 归并使用主问题，避免把同一台电脑上互不相关的设备归为同一问题。

### 核对读数

SMU 表按本地的布局或候选布局解码，逐字段列出参与核对的各帧数值与结论。

| 结论 | 含义 |
| --- | --- |
| 相符 | 与独立的读数一致：内存频率对照内存速率，供电轨的功耗之和对照封装功耗 |
| 不符 | 与独立的读数不一致，偏移可能有误 |
| 超出范围 | 该位置不是这一字段 |
| 无对照 | 数值合理，但报告中没有可对照的读数，需用其他工具的截图核对 |
| 此型号待核对 | 布局仅在其他处理器型号上核对过，列出的数值供试算 |

对照时间差的绝对值超过 250 ms 或未知时，跳过该帧的同期对照，仍可查看表内字段。封装功耗的计量间隔须为 1 至 1,000 ms，超出范围时仍可核对温度等读数。`powerSkip` 标记跳过功耗对照的原因。

表版本 `0x00540208` 出现已核实的供电字段重复特征时，`anomaly` 标为 `repeatedRails`。保留原始帧，跳过该帧的布局核对与位置搜索。脚本根据原始表与时间字段重新判断，旧报告也适用。

脚本另在整张表中查找随其他传感器同步变化的位置，例如封装功耗、每核功耗与频率。结果只是确定偏移的线索，仍需对照其他资料。读数在各帧之间变化太小时无法判断，应请报告者在高负载时重新采样。

磁盘列出 SMART 属性，末列为原始值换算的十进制数。

### 导出测试数据

`--fixtures` 默认导出最后出现的匹配报告。可用 `--report N` 选定一份报告，用 `--group N` 选定其中一组。`--report all` 导出全部匹配报告，文件名以报告编号区分。

每组选取最后一帧未命中异常特征的数据（`.bin`）与对照读数（`.json`），整组异常时停止导出。读数文件另含处理器的家族、型号与核心数、内存速率和相对时间。特征码、处理器型号、表版本、本地大小和实际帧长都须匹配。任一目标文件已存在时停止写入。

## 增加 SMU 表布局

`crates/argus-service/vendor/cpu-layouts/` 中有两份布局：

- `amd-smu.json`：已核对的布局，用于界面显示。
- `amd-smu-candidates.json`：公开资料给出的表大小与少量偏移，只用于限定采样长度和生成 `unverified`，不用于界面显示。

当公开资料只确认了功耗与电流表头时，按 [Ryzen AI 9 HX 470](../architecture/privileged-service/sensors.md#ryzen-ai-9-hx-470) 的布局填写 `power_header`。六个偏移均以字节计，单精度浮点数的索引需乘以 4。`bytes` 仍填完整表长。服务按最后一个字段的末尾向上对齐到 8 字节读取，报告核对脚本按完整表长检查采样。

一个版本从候选变为正式支持的步骤如下：

1. 用[核对脚本](#核对报告)对照报告中的空闲与负载两组数据，确认各字段与同一时刻的读数相符。
2. 对照 HWiNFO 等工具的截图，确认单位与供电轨的名称。
3. 把布局写入 `amd-smu.json`，只写已确认的字段。同一版本用于多个处理器型号时，用 `processor` 中的 `family`、`first` 和 `last` 限定家族与型号范围，含首尾两个型号。服务和核对脚本共用此条件。
4. 从 `amd-smu-candidates.json` 删除该版本，更新 `manifest.json` 中的校验值与来源。
5. 用 `--fixtures` 写出的数据增加测试，不写入报告者的其他信息。
6. 在同型号的硬件上测试开发构建，确认读数后再合并。

候选布局不直接作为正式布局使用。公开项目之间的偏移可能不一致，同一版本在不同型号上的字段也可能不同。

候选中没有的版本不读取表的内容，报告的 `sampleState` 为 `sizeUnknown`。先从可靠来源确认表的大小，写入候选后发布，再请报告者采样。

## 核对上游布局

`scripts/smu-upstream.mjs` 比较上游项目与本地的 SMU 表布局，用于在用户反馈之前备好候选布局与表的大小。发布准备时手动运行：

```powershell
node scripts/smu-upstream.mjs        # 列出差异
node scripts/smu-upstream.mjs --all  # 同时列出已接受的差异与原因
node scripts/smu-upstream.mjs --json # 以 JSON 输出
```

脚本读取各项目默认分支的最新提交，并输出提交号。ZenStates-Core 提供表的大小与偏移，RyzenAdj 与 ryzen_smu 只用于核对大小。报告分为以下几类：

| 类别 | 处理方法 |
| --- | --- |
| 本地没有的表版本 | 确认大小不是占位值后，写入 `amd-smu-candidates.json` |
| 表大小与上游不同 | 改为各来源中的最小值；另有依据时保留，并写明原因 |
| 候选布局的偏移与上游不同 | 按上游更新候选 |
| 已适配布局的偏移与上游不同 | 对照实测数据，确认本地的偏移是否有误 |
| 上游之间表大小不一致 | 确认本地取的是最小值，然后记为已接受的差异 |
| ZenStates-Core 中已没有的版本 | 查看上游移除的原因 |

脚本只输出报告，不修改布局。更新布局后，同时更新 `manifest.json` 中的校验值与来源。

确认无需处理的差异记入 `scripts/smu-upstream.json`：从 `--json` 输出的 `open` 中复制该项，去掉 `changed`，并用 `reason` 写明原因。此后只有上游或本地的数值再次变化时，脚本才重新列出该项。

网络请求失败或上游的格式无法解析时，脚本指出对应的项目与位置，以退出码 1 结束，不输出比较结果。上游的格式变化后，更新 `scripts/lib/smu-upstream.mjs` 中的解析。仅存在差异时，退出码为 0。

## 核对 smartmontools 数据库

`scripts/drivedb-upstream.mjs` 比较 smartmontools 的磁盘数据库（`drivedb.h`）与本地的型号，发布准备时手动运行：

```powershell
node scripts/drivedb-upstream.mjs        # 列出差异
node scripts/drivedb-upstream.mjs --all  # 同时列出已接受的差异与原因
node scripts/drivedb-upstream.mjs --model "<型号>" --firmware "<固件版本>"  # 查询一块磁盘
```

比较的内容分为两部分：

- **USB-NVMe 桥接**：与 `usb_bridge.rs` 的型号表逐项比较。无需增加的设备记入 `scripts/drivedb-upstream.json` 的 `bridges`，并写明原因。
- **磁盘系列**：列出上次核对以来上游增加、修改与删除的系列。处理完毕后，把脚本输出的提交号写入同一文件的 `commit`。

`--model` 列出匹配该型号的系列、限定的固件与属性名称，`*` 标出 smartctl 采用的一项。同一型号匹配多个系列时，说明它使用过不同的主控。

网络请求失败或上游的格式无法解析时，脚本以退出码 1 结束；仅存在差异时，退出码为 0。

## 增加主板传感器芯片

特征码 `superio:` 后为芯片 ID。未知芯片的原因为 `chipId`。NCT668x 探测还区分固件不匹配（`boardFirmware`）、没有启用的风扇输入（`noFanInputs`）和读取失败（`boardReadFailed`）。已识别的芯片在间隔至少 30 秒的两次采样中连续读取失败也会报 `boardReadFailed`，读取恢复后清除。

NCT668x 适配项的 `ecCustomerId` 是可选的固件客户编号，对应 [Linux nct6683 的编号表](https://github.com/torvalds/linux/blob/ec4bfec84a86f7dc056c3d44d7bf27e394e2c2d7/drivers/hwmon/nct6683.c#L209-L226)。排查时连同芯片 ID 和完整板型一起核对。报告省略寄存器转储。品牌机可请报告者补充整机型号、机箱规格和原厂工具的风扇分区与转速。

增加芯片时，以数据手册或 Linux 内核的 hwmon 驱动为依据，确认进入配置模式的方法、监测基址与寄存器。访问规则见[SMU 与主板传感器](../architecture/privileged-service/sensors.md#smu-与主板传感器)。主板电压的分压与接线因型号而异，未确认的不显示。

主板适配集中在 [board 目录](../../crates/argus-service/src/sensors/cpu/board)。`board.rs` 统一处理总线锁、探测保护、失败重试与风扇通道编号。按芯片的访问方式选择修改位置。

| 改动 | 文件 | 需要核对的内容 |
| --- | --- | --- |
| 复用现有计数器 | `ite.rs` 或 `nct67xx.rs` | 精确 ID、通道数、启用位、计数换算和停转值 |
| 读取 NCT668x 系列 | `nct668x.rs` | EC 客户 ID、输入使能位和转速字节序 |
| 增加访问协议 | `config.rs` 和独立的芯片模块 | 逻辑设备、基址、端口范围、退出和恢复顺序 |
| 增加主板接线 | `wiring.rs` 与 `wiring/` 下的板型文件 | 同时匹配芯片、厂商和型号，核对分压及温度来源 |

在芯片模块中用 `MonitorIo` 模拟读数，覆盖停转、未启用通道和读取中断。配置模式的测试放在 `config/tests.rs`，确认失败后仍恢复原状态。核对实机时保留硬件通道编号，分别对照风扇转动与停转时的读数。

## 核对技嘉主板接线

用 `scripts/gigabyte-upstream.mjs` 对照 [LibreHardwareMonitor](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor) 的本地仓库。脚本从该仓库的同一次 HEAD 提交读取 `Identification.cs` 与 `SuperIOHardware.cs`，输出提交号以及新增、移除和接线有变化的型号。每行依次列出型号、原配置和上游配置。配置的四列为芯片、+3.3 V 分压电阻比、供电和芯片组温度的通道索引。

```powershell
node scripts/gigabyte-upstream.mjs <上游仓库目录>
node scripts/gigabyte-upstream.mjs <上游仓库目录> --output <新文件>
```

脚本只选取有明确芯片型号、分压和温度来源的接线。同组型号共用接线时，各型号分别核对芯片。B450M S2H 和 B550M AORUS ELITE 的芯片分别见[报告 1128](https://github.com/Ray-lea/Argus/issues/1128) 和[报告 1145](https://github.com/Ray-lea/Argus/issues/1145)，这两个报告只适用于其中的完整型号。

`--output` 只写新文件。复核差异时还须对照 `IT87XX.cs` 的量程和寄存器组。确认后更新 `crates/argus-service/vendor/cpu-layouts/gigabyte-ite.json`、同目录 `manifest.json` 的来源与校验值，运行 `node scripts/notices.mjs` 并补充接线测试。

## 增加处理器系列

处理器的支持范围由 `crates/argus-service/src/sensors/cpu.rs` 的 `module_for` 决定。新系列需要已签名的 PawnIO 模块支持，并确认温度与能量寄存器的含义。Argus 只读取模块开放的寄存器，不自行编写或签名驱动模块。

海光处理器（`HygonGenuine`）沿用 AMD 的架构，但 PawnIO 的 `AMDFamily17` 模块只接受厂商为 AMD 的处理器。支持海光需要上游先放开这一限制并重新签名，提交适配数据没有帮助，因此界面只说明原因，不提供提交入口（`SupportGap::reportable`）。

## 增加内存控制器

特征码 `memory:` 后为处理器的厂商、家族与型号，以及内存类型。支持范围由 `crates/argus-service/src/sensors/cpu/memory/` 下的 `intel.rs` 与 `amd.rs` 按这三项共同决定。

以处理器数据手册或 Linux 内核的 EDAC 驱动为依据，确认时序寄存器的偏移与位段，再与报告者提供的时序截图核对。服务器平台有多个内存控制器节点，不套用客户端平台的偏移。

## 增加 SATA 固态硬盘

特征码 `disk:` 后为型号，空格等字符改为连字符。[ATA 健康数据目录](../../crates/argus-core/src/hardware/disk_details/ata_health)中的 `ssd.rs` 规定匹配顺序，`ssd/` 按厂商或主控返回 `Profile`。已有型号与单位见[ATA 健康数据](../architecture/core/disk-details.md#ata-健康数据)。

1. 查找该型号所属的产品系列与主控。厂商文档或 smartmontools 的 `drivedb.h` 有说明时，以其为依据，后者可用[核对脚本](#核对-smartmontools-数据库)查询。
2. 用报告中 `smart` 的原始值，与厂商工具显示的剩余寿命和累计读写核对，确定属性编号与单位。
3. 按厂商选用 `ssd/samsung.rs`、`ssd/wd_sandisk.rs` 或 `ssd/retail.rs`。多品牌共用的慧荣主控放在 `ssd/smi.rs`，联芸和群联放在 `ssd/oem.rs`。同名型号混用主控时，另以固件和特有属性限定范围。
4. 在同一个 `Profile` 中指定属性编号、寿命算法和读写单位。属性编号按优先顺序排列，空列表跳过该项。单位未知时将 `unit` 设为 `None`。
5. 在 `tests/reports.rs` 用报告中的型号、固件和属性值增加测试。覆盖同名不同固件、特征属性缺失与无效数值。省略报告者的其他信息。

无法确认单位的属性不解析，界面仍显示原始属性表。

## 增加 USB 桥接芯片

特征码 `usb-bridge:` 后为厂商 ID 与产品 ID。型号表在 `crates/argus-core/src/hardware/disk_details/usb_bridge.rs` 的 `TABLE` 中，匹配规则见[USB 桥接](../architecture/core/disk-details.md#usb-桥接)。

只增加芯片型号已确认的设备，以 smartmontools 的 `drivedb.h` 或厂商资料为依据。不请报告者逐个尝试专用命令：同一命令在不同芯片上含义不同，可能使设备复位或断开。同一 ID 用于多种芯片时，另以报告中的 `revision` 限定版本号。

## 适用于所有适配的要求

- 只增加只读操作。需要写入寄存器、新的驱动模块或更高权限时，先在 Issue 中讨论。
- 写明每个字段的来源，例如数据手册、内核驱动或报告编号。
- 无法确认的字段保留缺失，界面显示“—”。
- 在新增设备支持的 `feat` 提交中一并更新[支持的硬件](../guide/hardware-support/supported.md)，按产品系列填写，省略 SMU 表版本号、偏移与设备 ID。发布脚本据此将该项归入[更新日志](release.md#更新日志的内容)的“设备适配”。
