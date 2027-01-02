# 硬件采集

`hardware/` 读取性能页的设备数据。本页说明各模块的职责，以及 CPU、传感器、磁盘、显卡与 NPU 的采集方式和查询限制。

面向用户的来源与限制说明见[硬件数据的来源与限制](../../guide/hardware-data.md)。下表按子模块列出各部分职责，机制见各行链接的章节。

| 子模块 | 职责 | 详见 |
| --- | --- | --- |
| `mod.rs`、`registry.rs`、`query.rs`、`startup_probe.rs` | 汇总设备读数 `Hardware`、注册表辅助、可选驱动查询退避与启动探针 | [内核传感器](#内核传感器)、[启动诊断](../../development/README.md#启动诊断) |
| `cpu.rs`、`clock.rs`、`sensors.rs`、`kernel_sensors.rs` | CPU 拓扑与虚拟化、PCW/PDH 频率与功耗采集、特权服务内核传感器快照合并 | [CPU 拓扑与虚拟化](#cpu-拓扑与虚拟化)、[CPU 频率](#cpu-频率)、[温度与功耗](#温度与功耗) |
| `memory.rs`、`battery.rs`、`net.rs` | SMBIOS 内存条参数、电池 IOCTL 与 `GetIfTable2`/`GetAdaptersAddresses` 网络接口 | [内存控制器](#内存控制器) |
| `disk.rs`、`disk/` | 零 I/O 磁盘发现、单盘后台工作线程、PnP 移除通知、卷层计数与控制器驱动白名单 | [磁盘的计数与温度](#磁盘的计数与温度)、[存储驱动的限定](#存储驱动的限定) |
| `disk_details.rs`、`disk_details/` | 按物理磁盘编号的单次只读详情与 SMART/NVMe/SCSI 健康解析 | [磁盘详情接口](disk-details.md) |
| `gpu.rs`、`gpu/`、`smooth_motion.rs`、`npu.rs` | D3DKMT 显卡/NPU 节点计时与显存、PnP 元数据、D3 电源门控与 Smooth Motion 探测 | [显卡](#显卡)、[显卡的电源状态](#显卡的电源状态)、[NPU](#npu) |
| `vendor_gpu/`、`nvml/`、`gpu_details.rs` | AMD ADL2、Intel IGCL 与 NVIDIA NVML 厂商遥测、电源域与设备详情 | [显卡厂商库](#显卡厂商库) |

## CPU 拓扑与虚拟化

`cpu.rs` 读取型号、拓扑、缓存与虚拟化状态。拓扑记录每个逻辑处理器属于哪个核心，以及该核心是性能核、能效核还是低功耗能效核。

核心类型优先取自 `GetLogicalProcessorInformationEx` 的 `EfficiencyClass`。若 Windows 仅报告一种类别，而 Intel 处理器带有 Hybrid 标志，采集器改读 CPUID。枚举拓扑时，独立线程按处理器组绑定到每个物理核心，读取 `CPUID.1A.0:EAX[31:24]`。

该字段为 `0x40` 时是性能核，为 `0x20` 时是能效核。全部物理核心的类型均已识别时才采用这组结果，同核的逻辑处理器共用类型。依据见 [Intel 混合架构开发指南](https://www.intel.com/content/www/us/en/developer/articles/guide/12th-gen-intel-core-processor-gamedev-guide.html)。

Intel 的能效核与低功耗能效核（LP E-core）可属于同一效率类别。采集器使用 Windows 报告的三级缓存拓扑，在性能核有三级缓存时，将三级缓存覆盖范围之外的 Intel 能效核标为低功耗能效核。该判断沿用 Intel 对 Meteor Lake 的说明，其他厂商的紧凑核心按能效核显示。依据见 [Intel 对 LP E-core 的说明](https://community.intel.com/t/detecting-lp-e-cores-on-meteor-lake-in-software/121766)。

`cpu/caches.rs` 记录每个逻辑处理器所属的三级缓存，并判断一组共用缓存的核心是否恰好为一个 AMD CCD。判断依据是 CPUID 报告的芯粒编号：每个芯粒只含一组三级缓存时标为 CCD；处理器不提供该编号时，仅对已知每个 CCD 只有一组三级缓存的 Zen 3 作同样标记。Zen 2 等一个 CCD 含两组缓存的处理器，以及无法判断的处理器，界面显示为“缓存组”。

CPU 虚拟化状态优先使用 Windows 的可用标志。Hyper-V 或 VBS 占用虚拟化扩展时，结合 `Hv#1` 接口的 `CreatePartitions` 权限识别宿主；普通虚拟机客体继续按其可用的虚拟化扩展判断。权限位定义见 [Hyper-V 分区权限](https://learn.microsoft.com/en-us/virtualization/hyper-v-on-windows/tlfs/datatypes/hv_partition_privilege_mask)。

## CPU 频率

CPU 频率按精度与可用性依次采用内核传感器、Hyper-V 周期计数与 Windows 性能计数，休眠恢复或异常读数自动回退到下一级来源。

### 内核传感器与 Hyper-V 周期计数

Intel 混合架构处理器收到就绪的内核传感器帧后，`sensors/hybrid.rs` 按处理器组、组内编号、物理核心与类型核对读数。物理核心以有效频率除以 C0 活跃比例得到工作频率，同核线程共用；低于 0.5% 或无效时改用同帧 `IA32_PERF_STATUS`。整体速度按活跃比例加权，全部空闲时取线程平均。

仅含封装数据的空核心帧直接保留原有路径，不记录回退警告；读数缺失或拓扑不符时回退并限频记录 `hybrid clocks fallback`。首次取得含活跃核心的对照时，日志按核心类型记录两种来源的平均频率。

在启用了 Hyper-V 或 VBS 的 x64 宿主（`Hv#1` 根分区）上，若 Intel 或 AMD Family 17h 及以上处理器具备不变 TSC，`sensors/hv_clock.rs` 会在标准权限下启用周期频率采集。该模块在独立后台线程（`argus-hv-clock`）读取 PDH 的 `\Hyper-V Hypervisor Logical Processor(*)` 原始计数，并与 PCW 及其他 PDH 查询并行轮询。

采样读取 `Root Vp Index`、`Global TSC Count`、`Reference Cycle Count 0`、`Actual Cycle Count 0` 与 `Counter Refresh Reference Time`。这些计数反映未乘以标称频率的硬件 `APERF`/`MPERF` 增量，首次生效时在诊断日志中记录一次与 PCW 的对照。

逻辑处理器按 `Root Vp Index` 跨处理器组映射到 `CpuInfo::threads`，忽略 `_Total` 与未绑定实例；重复映射时丢弃整帧。TSC 频率优先取自 `CPUID.15H`，缺失时由有效逻辑处理器的 `ΔGlobal TSC / ΔRefresh` 中位数推导并校验一致性。

各线程工作频率按 `TSC × ΔActual / ΔReference` 计算，整体速度按活跃参考周期加权；空闲线程保留为 0，不混入 Windows 性能百分比估算。挂起恢复后按唤醒纪元重置基线，间隔超过 65 秒、计数回退或比例越界时自动回退 Windows PCW。

### Windows 性能计数与基准速度

`clock.rs` 在标准权限下通过 Windows PCW 读取 CPU 整体和各逻辑处理器的原始频率计数。它按实例配对连续样本，并处理 32 位基数回绕及实例替换。`sensors.rs` 合并这些频率读数，PCW 与 PDH 查询相互独立。已启用内核传感器时，可用物理核心时钟补齐对应线程。通过任务管理器入口冷启动时，首份快照照常使用 PCW 频率。若后台的 PDH 查询尚未就绪，依赖该查询的频率、空闲驻留时间和功耗读数在后续采样中补齐。

ARM64 上 Windows 的 `Processor Information` 第 33、34 号原始计数器基本停留在标称频率附近。`sensors.rs` 在该架构不打开 PCW 原始查询，改为通过 PDH 读取 `\Processor Information(*)\Actual Frequency`。缺失项先用 `% Processor Performance` 与标称频率换算；只有性能百分比也不可用时，才以 `\Processor Information(*)\Processor Frequency` 的静态基频兜底。

Windows 10 22H2 的 `Processor Information` 提供第 33、34 号计数器，其英文名称目录缺少 `Actual Frequency`。该版本的任务管理器按编号查询 PCW，取两次采样的 `Δ33 / Δ34` 得到 MHz。Argus 使用相同的来源和算法，优先采用 `_Total` 的整体读数。

逻辑处理器实例名中的两个数字分别为 NUMA 节点编号和节点内序号，通过缓存的节点亲和掩码映射到核心拓扑。机制见 [Windows PCW 机制](https://learn.microsoft.com/en-us/windows-hardware/drivers/devtest/kernel-mode-performance-monitoring)与 [Windows NUMA 拓扑接口](https://learn.microsoft.com/en-us/windows/win32/api/sysinfoapi/nf-sysinfoapi-getlogicalprocessorinformationex)。

打开 PCW 查询失败时，可使用 PDH 的具名直接读数。缺失项还可按逻辑处理器的标称频率和 `% Processor Performance` 换算：

- 标称 MHz 来自 `PowerInternalProcessorBrandedFrequency` 或 `PROCESSOR_POWER_INFORMATION.MaxMhz`。单路同类核心还可使用 CPU 基准速度。
- 采样通过 `PDH_FMT_NOCAP100` 保留睿频比例。
- 所有换算基准一致时可使用系统总百分比，基准不同时对完整的逻辑处理器 MHz 读数求均值。

CPU 基准速度经 `NtPowerInformation` 读取各活跃处理器组的 `MaxMhz`，取有效范围内的最大值。电源接口无有效读数时，采集器回退至 `CPUID.16H`。移动与混合架构处理器在 `CPUID.16H` 中常报告参考频率，与额定基准频率不同。

结构定义见 [phnt 性能域查询结构](https://github.com/winsiderss/systeminformer/blob/952a0e7a4efb45b5e1acc4c733916684a7803406/phnt/include/ntpoapi.h#L3052-L3085)与 [Windows 处理器电源信息](https://learn.microsoft.com/en-us/windows/win32/power/processor-power-information-str)。

## 温度与功耗

`sensors.rs` 使用 PDH 采集空闲驻留时间和功耗，不查询 `\Thermal Zone Information(*)`。部分笔记本固件在默认不轮询的 ACPI 热区中保留了较低的参考阈值（如 `_PSV = 323K`、`_CRT = 363K`）；用户态读取会触发 `_TMP` 求值，唤醒内核被动限频循环直至重启。CPU 温度仅由[内核传感器](#内核传感器)提供。功耗按域合计多个封装的有效读数，保留有效零值，过滤缺失、负数和非有限值。

ARM64 上特权服务只读取白名单（当前 `QCOM0C5A`）内的 Qualcomm ACPI 热区，按精确 WMI 对象路径读取，不枚举热区类，也不触碰 `ACPI\ThermalZone`。保护热区（有效 `_PSV`/`_CRT`，如 `TZ99`）取最高温度作为封装温度、最低 `_CRT` 作为 `CriticalTripCelsius`；风扇控制热区（如 `TZ98`）只作为 `SocCelsius`。确认无保护热区时，风扇控制热区才代作封装温度且不写入 `SocCelsius`。保护热区失败或未知时封装温度缺测。每核温度、电压、有效频率等缺测。

能量计量的 PDH 查询在后台线程执行，每次采样至多等候 50 ms，未及时返回的读数留给下一次采样取走。提供程序迟缓期间，界面沿用最近一次读数，自读数取得起最长 10 秒。历史按请求发起时刻确定所属的 5 秒帧，只接纳在该帧首次交付的读数。跨帧晚到或重复显示的 CPU 功耗和计量器核显功耗在历史中记为缺测。内核传感器补上的功耗照常记录。

系统挂起时，宿主[暂停周期采样](../host.md#采样调度)。支持现代待机的设备还会在控制台显示器关闭时暂停，调暗亮度不触发暂停，远程桌面连接期间也不因控制台熄屏而暂停。已发出的调用在原线程返回。恢复后，能量计量工作线程重建查询，首轮建立基线，丢弃暂停前的缓存和迟到结果。

核心功耗及平台供电轨的来源按以下规则选择：

- 存在 RAPL 封装或核心计量时，只用 RAPL；ARM64 的 EMI 模式只把以 `RAPL_` 开头的轨道视为 RAPL 计量。存在 RAPL `PP1` 或 `DRAM` 计量时，同样不与 EMI 轨道混用。
- ARM64 上没有对应 RAPL 计量时，按 Microsoft 的 EMI 计量命名规范不区分大小写匹配。`CPU`、`GPU`、`NPU`、`MEMORY` 与 `SOC` 各自优先取同名轨道，缺失时合计对应 `*_` 子轨道；`SYSTEM` 优先于 `SYS` 写入整机功耗。
- 全部有效非 `_Total` 的 EMI 轨道按原始名称保留在有界映射（最多 64 项）与诊断日志中，不归入 CPU 封装功耗。映射包括 `CPU`、`GPU`、`NPU`、`MEMORY`、`SOC`、`SYSTEM`/`SYS` 等已映射域，以及 `PSU_USB`、`USBC_TOTAL`、`INFRA`、`MULTIMEDIA`、`ROP` 等其余轨道；RAPL 轨道按对应域处理，不写入该映射。
- x64 不用上述 EMI 规则：缺少 Windows RAPL 计量时，由内核传感器的 RAPL MSR 补齐，两种来源不混用。

每个进程在第二次读到 PDH 数据时记录一行 `sensor sources`，列出全部能量计量的名称和原始读数；当时没有列出计量器、之后才出现的，出现时再记一行。

能量计量查询遇到未实现的接口或无效的固定计数器路径时结束。查询暂时无法打开、计数器尚未注册、收集失败、取不到实例列表，或列表中除 `_Total` 外没有计量实例时，该次功耗缺测。下次尝试推迟 1 秒，连续失败时逐次加倍，最长 60 秒，等待期间不调用 PDH。计量实例出现后恢复每次采样读取，读数尚无效的实例也计入。

## 内核传感器

`kernel_sensors.rs` 定义与特权服务共享的固定 CPU 传感器快照，宿主按开关异步补充。快照包含以下读数：

- 枚举定义的功耗、电压、电流、时钟和限制
- 每个物理核心的读数
- SMU 状态
- 主板风扇、电源轨和温度
- 可选的核显温度、频率与 VID

ARM64 的快照包含封装温度、可选的 SoC 温度、ACPI 临界温度与物理核心占位（供宿主填入 Windows 频率与空闲类别）；不包含每核温度、电压、有效频率或内部频率读数。

核显字段、PP1 功耗与 ARM64 EMI 显卡／NPU 功耗仅在 `SnapshotBuilder::seal` 封口阶段合并一次。单插槽 Intel 系统映射到 PCI `0:2:0` 上唯一的 Intel 适配器。单插槽 ARM64 系统将 EMI `GPU` 轨道映射到唯一的核显／SoC 显卡（`GpuPowerSource::EnergyMeter`），将 EMI `NPU` 轨道映射到唯一的 NPU（`NpuPowerSource::EnergyMeter`）。驱动原生功耗读数始终优先，多设备歧义时不归属，历史记录沿用同帧去重规则。

## 内存控制器

`memory.rs` 按 [SMBIOS 3.9 的类型 17 定义](https://www.dmtf.org/sites/default/files/standards/documents/DSP0134_3.9.0.pdf#page=104)分别解析外形规格和内存类型。SMBIOS 2.1 的记录长 21 字节，从速率起的字段按实际长度读取。空插槽只参与插槽总数统计。HBM 与其他内存并存时，概览优先取其他内存的类型与外形，测温沿用这一组合。

内核传感器开启后，采样器通过 [MemorySnapshot](../privileged-service/sensors.md#内存传感器) 定期获取当前时序与温度，内存详情直接显示最近的有效快照。控制器的硬件编号、温度传感器的总线地址和 SMBIOS 插槽名称分别保留。单插槽 x64 平台按处理器家族、型号和固件报告的内存代际选择布局。具体组合见 [Intel 适配表](../../../crates/argus-service/src/sensors/cpu/memory/intel.rs)和 [AMD 适配表](../../../crates/argus-service/src/sensors/cpu/memory/amd.rs)。

### 实时时序

各代控制器的读取位置和字段如下。

| 控制器 | 读取方式与字段 |
| --- | --- |
| Intel Sandy Bridge、Ivy Bridge、Haswell、Broadwell 客户端 DDR3 | 先检查通道的 DIMM 容量，再按代际解析行、列和刷新时序。布局参照 coreboot 的 [Sandy Bridge](https://github.com/coreboot/coreboot/blob/7127e87c0c2dddbf3359dfeedca52c0f22137564/src/northbridge/intel/sandybridge/raminit_common.h) 与 [Haswell](https://github.com/coreboot/coreboot/blob/7127e87c0c2dddbf3359dfeedca52c0f22137564/src/northbridge/intel/haswell/native_raminit/reg_structs.h) 定义。 |
| Intel Skylake 至 Comet Lake 的部分型号、Rocket Lake、Tiger Lake | 区分 32 位与 64 位预充电寄存器，按布局处理共用的 tRP 与 tRCD。参照 [Intel 第 10 代数据手册卷二](https://cdrdv2-public.intel.com/615212/615212-003.pdf#page=147)。 |
| Intel Ice Lake U／Y | 字段与 Rocket Lake 相同，并核对 `0x5000` 的低 3 位：DDR4 为 0，LPDDR4 为 3。参照 [Intel 341078 卷二](https://cdrdv2-public.intel.com/341078/341078_004.pdf#page=101)。 |
| Intel Alder Lake、Raptor Lake 与部分 Core Ultra | 分别读取两个控制器，按代际区分激活、预充电和刷新字段。参照 [Intel 第 12 代数据手册卷二](https://cdrdv2-public.intel.com/742459/742459-001.pdf#page=81)及 [CoreFreq 的控制器布局](https://github.com/cyring/CoreFreq/blob/94e1fb699b44a31a44a1cb480eaa5982c0e20d0a/x86_64/intel_reg.h)。 |
| AMD Family 17h、19h、1Ah 的部分 Ryzen 客户端型号 | 在节点 0 检查两个 UMC 的禁用位和片选。参照 [CoreFreq 的 UMC 定义](https://github.com/cyring/CoreFreq/blob/94e1fb699b44a31a44a1cb480eaa5982c0e20d0a/x86_64/amd_reg.h)、[ZenStates 的 DDR4 定义](https://github.com/irusanov/ZenStates-Core/blob/aeeabc00b48456e0bf4013667a542c2352ffec58/Dictionaries/DDR4Dictionary.cs)和 [DDR5 状态选择](https://github.com/irusanov/ZenStates-Core/blob/aeeabc00b48456e0bf4013667a542c2352ffec58/Hardware/DRAM/Ddr5Timings.cs)。 |

Intel 在读数前后核对通道容量与预充电寄存器。AMD 按内存性能状态选择时序组，读后复核状态及主要时序。刷新参数按已启用的片选读取，多个值不一致时省略 tRFC。字段越界或读取中发生切换时舍弃对应读数。未知布局保留缺测。读取与时间开销控制见[内存传感器](../privileged-service/sensors.md#内存传感器)。

Family 6 的 Kaby Lake-U（8Eh，含 i7-8550U）和 Comet Lake-U（A6h）支持 LPDDR3。按 [Linux 的内存类型定义](https://github.com/torvalds/linux/blob/ec4bfec84a86f7dc056c3d44d7bf27e394e2c2d7/include/drm/intel/mchbar_regs.h#L135-L140)核对 `0x5000` 的低 2 位为 2。按 Intel [第 8 代](https://cdrdv2-public.intel.com/337345/8th-gen-core-family-datasheet-vol-2.pdf#page=163)和[第 10 代](https://cdrdv2-public.intel.com/615212/615212-003.pdf#page=148)数据手册卷二，tRCD 和 tRPpb 共用低 6 位，第 6、7 位是全存储体预充电的额外延迟。界面将同组激活间隔显示为 tRRD。

AMD 的 LPDDR5 时序限定在 Family 19h Model 44h、74h、75h 与 Family 1Ah Model 24h、70h。按 [ZenStates-Core 的通道枚举](https://github.com/irusanov/ZenStates-Core/blob/66af5ae4871a478e492cef1f65db83c0ce2c41f6/Hardware/DRAM/MemoryConfig.cs#L946)在节点 0 检查最多 4 个 UMC。固件类型为 LPDDR5 时，另按 [zensmu 的类型识别](https://github.com/brauliobo/zensmu/blob/fcd3de4d42fdd683957270088903a93608862113/crates/zensmu-core/src/ops/memory/umc.rs#L237)核对 `0x50100` 的低 3 位，并确认当前时序组的 WCK 与 CK 之比为 2∶1 或 4∶1。

[Ryzen 7 H 260](https://github.com/Ray-lea/Argus/issues/1193) 的 75h 与 74h 使用同一套通道检查。[Ryzen AI Max+ 395](https://github.com/Ray-lea/Argus/issues/1185) 对应的 [Strix Halo 四通道样本](https://github.com/brauliobo/zensmu/issues/48)中，类型码为 6，时钟为 1,000 MHz，tREFI 和 tRFC 分别为 3,906 和 280 个周期。

[报告 1127](https://github.com/Ray-lea/Argus/issues/1127) 的 Ryzen 7 7840HS 搭配 LPDDR5-6400。[同型号的 UMC 数据](https://github.com/irusanov/ZenTimings/issues/43#issuecomment-1871368776)中，通道 0 与 2 的时钟均为 800 MHz，WCK 与 CK 之比为 4∶1。两个通道的 tCL、tRCDRD、tRCDWR、tRPpb 和 tRAS 分别为 17、15、7、15 和 34 个周期。

内存性能状态取自 [DebugMisc 的低 3 位](https://github.com/irusanov/ZenStates-Core/blob/66af5ae4871a478e492cef1f65db83c0ce2c41f6/Hardware/DRAM/Ddr5Timings.cs#L253)。时序组间隔为 `0x100`，按 [DDR5 时序位段](https://github.com/irusanov/ZenStates-Core/blob/66af5ae4871a478e492cef1f65db83c0ce2c41f6/Dictionaries/DDR5Dictionary.cs#L48)解析。LPDDR5 的 tRPpb 使用 `0x50208` 的第 24–29 位。读完复核性能状态、时钟配置及两组主时序寄存器。

### 内存条温度

DDR4 的 TSE2004 类器件按大端温度字和 1/16 °C 步长解码。DDR5 SPD5118 按 MR49、MR50 和 1/4 °C 步长解码。设备类型、能力和工作状态检查参照 [STTS2004 手册](https://www.st.com/resource/en/datasheet/stts2004.pdf)及 Linux 的 [JC42](https://github.com/torvalds/linux/blob/master/drivers/hwmon/jc42.c) 和 [SPD5118](https://github.com/torvalds/linux/blob/master/drivers/hwmon/spd5118.c) 驱动。

DDR5 CUDIMM、CSODIMM 和 CAMM 沿用 DIMM 与 SODIMM 的 SPD5118 探测，模组类型见[澜起科技 M88SPD5118 说明](https://www.montage-tech.com/Memory_Interface/DDR5_Server/M88SPD5118)。设备 ID、厂商、测温能力与修订号均须通过校验。LPDDR 和板载内存跳过探测。

## 磁盘的计数与温度

`disk.rs` 与 `disk/worker.rs` 以 `FILE_ANY_ACCESS` 的存储 IOCTL 查询型号、容量、介质、卷及温度。活动时间、传输速率和响应时间通过 `IOCTL_DISK_PERFORMANCE` 计算。温度只向由 `stornvme`、`storahci`、`atapi` 管理的 NVMe、SATA 与 ATA 磁盘查询，原因见[存储驱动的限定](#存储驱动的限定)。

### 磁盘发现与型号补全

每块物理磁盘在独立后台工作线程（`disk/worker.rs`）中完成打开句柄、几何查询与周期采样，避免单块异常或无响应的磁盘阻塞采样线程、延迟首帧或连累其余健康磁盘。拓扑变化由 `disk/discovery.rs` 的零 I/O SetupDi 枚举、`QueryDosDeviceW` 与 `GUID_DEVINTERFACE_DISK` PnP 接口通知驱动。已存活且信息完整的磁盘不再周期重开句柄或重复发送 `IOCTL_DISK_GET_DRIVE_GEOMETRY_EX`。

部分 NVMe 驱动按 [SCSI 的 16 字节产品字段](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/scsi/ns-scsi-_inquirydata)截短型号，见[报告 1061](https://github.com/Ray-lea/Argus/issues/1061)。`disk/model.rs` 在读取描述符时检查去掉总线前缀后长 15 或 16 字节的产品名，按磁盘接口定位当前设备实例，依次核对[总线报告的描述](https://learn.microsoft.com/en-us/windows-hardware/drivers/install/devpkey-device-busreporteddevicedesc)和[设备名称](https://learn.microsoft.com/en-us/windows-hardware/drivers/install/devpkey-device-friendlyname)。候选名称须延续原前缀，长度在 [NVMe 型号字段](https://learn.microsoft.com/en-us/windows/win32/api/nvme/ns-nvme-nvme_identify_controller_data)的 40 字节以内，且末尾标有 GB 或 TB 容量。已知容量时，容许与标称容量相差 2%。监控项和历史记录的设备键仍用原描述符或原设备路径。

启动初始化与首轮预热共享 400 ms 有界预算（与显卡和电池初始化重叠），稳态每拍至多等待 50 ms。超时未返回的磁盘进入延迟状态：10 秒内沿用上次读数，超过 10 秒清空实时速率与温度但保留磁盘条目，并在延迟调用最终返回时重置计数基线。发生 `ERROR_SEM_TIMEOUT`、2 秒以上的慢失败或 10 秒以上的严重阻塞时，该磁盘进入 30 s、60 s、120 s 指数退避；PnP 到达事件或未超时的成功读取会重置冷却。

初次识别和重新枚举时，几何查询先检查设备电源状态。低功耗设备保留型号和性能计数，容量暂时未知。仅有待补容量的磁盘每隔至少 5 秒检查一次电源状态，确认唤醒后才补查容量。首次查询电源状态失败时沿用原有的容量读取方式。

### 温度查询与重试

温度查询发送前按磁盘的状态判断：

- `GetDevicePowerState` 报告磁盘不在工作状态时，不发送，并清除读数；磁盘恢复工作后查询一次。
- 机械硬盘只在 `IOCTL_DISK_PERFORMANCE` 的读写次数较上次查询有变化时发送，空闲时保留上次读数。
- 磁盘拒绝查询后每 60 秒重试一次。句柄打开以来从未成功的磁盘，拒绝 3 次后不再查询，直到句柄重新打开，并在诊断日志中记录一次。部分 NVMe 固盘会为每次不支持的请求增加一条错误日志（[#593](https://github.com/Ray-lea/Argus/issues/593)）。

温度先以 `StorageDeviceTemperatureProperty` 查询。`stornvme` 之上的 NVMe 磁盘拒绝该查询（报错或读数无效）时，当即改读 NVMe 健康日志（02h）的综合温度；警告温度取 Identify Controller 的 WCTEMP，每次打开句柄只读一次。两者都按开尔文减 273 取整，与该属性的读数一致。

健康日志应答后，直到句柄重新打开都只读健康日志。Kingston KC3000 等固盘对该属性返回 `ERROR_IO_DEVICE`（1117），却能应答健康日志；每次被拒的属性查询还会在盘内错误日志中增加一条，读健康日志则不会（[#738](https://github.com/Ray-lea/Argus/issues/738)）。健康日志沿用同一个零访问权限句柄、电源状态判断与重试规则。两者都拒绝才计为一次拒绝，下次仍先查询该属性。改读成功时在诊断日志中记录一次该属性的错误。

## 存储驱动的限定

温度查询与 NVMe 协议查询只发给几种 Windows 自带存储驱动之上的磁盘。这两类请求由存储控制器的驱动处理，厂商的存储驱动在其上出过整机停止响应与蓝屏的故障。

磁盘的型号、介质、容量、卷映射与性能计数由 Windows 的类驱动、分区管理器和 Storport 应答。温度查询（`StorageDeviceTemperatureProperty`）与 NVMe 协议查询则交给存储控制器的微型端口驱动处理：请求没有超时，发出后用户态无法取消。

厂商的存储驱动（Intel RST、VMD 及厂商 NVMe、RAID 驱动）通常同时管理系统盘，在这两类请求上出过两种故障：

- **请求不返回**：[Intel RST 17.5 上已有该温度查询不返回、Windows 随之停止响应直至断电重启的报告](https://github.com/boykopovar/AnyPS5/pull/16061)。Intel 在 [RST 18.6.1.1016 的已解决问题](https://downloadmirror.intel.com/773229/Release_Notes_18_7_6_1010_3_enduser_PV.pdf)中列有“NVMe IOCTL 在 D3 状态下发送后不完成”。
- **内核内存被写坏**：Intel RST VMD 20.1 与 20.2（`iaStorVD`）处理设备级 NVMe 协议查询时，写到 Storport 交给它的缓冲区之外，破坏内核池。系统在数秒到数十秒内以 `0x139`（参数 1 为 `0x1D`）蓝屏，故障模块每次不同。[其他厂商的后台程序发出同一查询时也有相同调用栈的报告](https://learn.microsoft.com/en-us/answers/questions/5957604/kernel-security-check-failure-139)。

磁盘报告的总线类型不能区分这类磁盘：RST VMD 直通的 NVMe 磁盘报告的就是 NVMe 总线。因此，`disk/controller.rs` 从 PnP 设备树读取磁盘父设备的驱动服务名，按驱动决定是否发送：

- **温度查询**：只发给 `stornvme`、`storahci` 与 `atapi` 之上的 NVMe、SATA、ATA 磁盘。
- **NVMe 协议查询**：只发给 `stornvme` 之上的磁盘，以及 USB 存储驱动（`USBSTOR`、`UASPStor`）之上的桥接设备。

其他驱动之上或读不到驱动名的磁盘，温度与 NVMe 健康信息保持未知。每块磁盘的总线、驱动名和是否查询温度，在首次发现时写入诊断日志。驱动名另随磁盘信息返回（`driver`），用于诊断信息。NVMe 或 RAID 总线的磁盘因此缺少健康信息时，详情页注明驱动名与原因（`DiskDetails::unasked_driver`）。

## 设备移除

`disk/access.rs` 为周期采样缓存的设备句柄，通过 [CM_Register_Notification](https://learn.microsoft.com/en-us/windows/win32/api/cfgmgr32/nf-cfgmgr32-cm_register_notification) 注册 PnP 移除事件，并维护无锁阶段镜像供协调器读取。通知不可用时，只在查询期间使用临时句柄。

收到弹出请求时，回调等待当前查询或重开操作完成，关闭句柄、暂停访问，然后返回成功；协调器据此暂停新的拓扑与卷探测。取消弹出只更新状态，由该盘的工作线程重新打开设备、重置计数基线，并变更采样代次。

通知的注销在拥有句柄的工作线程执行，等待回调退出后释放上下文，遵循 [CM_Unregister_Notification](https://learn.microsoft.com/en-us/windows/win32/api/cfgmgr32/nf-cfgmgr32-cm_unregister_notification) 的生命周期要求。

## 卷层计数

物理计数接口不支持时，`disk/volumes.rs` 改读卷层计数。单卷时提供活动时间；多卷时合计速率，并给出加权响应时间。各卷按提供者与设备编号去重，并独立维护基线。

卷层回退沿用零访问权限句柄。每次读取先在同一卷句柄上以 `IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS` 核对唯一的物理磁盘，再查询计数。结果按提供者区分：

- `PARTMGR`／`PhysDisk` 的物理结果还须匹配磁盘编号。
- 卷结果接受 Windows 的 `VOLMGR`／`FTDISK`／`DMIO`／`LogiDisk` 提供者。

范围依据 [DISK_PERFORMANCE](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/ntdddisk/ns-ntdddisk-_disk_performance) 的提供者和设备身份判断。

临时卷句柄在父磁盘的查询保护期间打开并关闭，移除应答会等待其结束。卷层回退不持有额外的长期卷句柄，不调用 diskperf，也不改写计数器的注册表配置。

## 盘符的归属

`disk/volume_probe.rs` 按 `IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS` 将盘符归入物理磁盘，只查询类型为本地固定或可移动的盘符，并全程使用不注册 PnP 移除通知的临时句柄。含长度为零的区段的卷不归入任何磁盘。

`VolumeMapper` 通过 `GetLogicalDrives` 与零 I/O 的 `QueryDosDeviceW` 跟踪盘符的内核目标变化，仅为新增、变更或重试到期的盘符启动独立短生命周期探测线程，并将结果异步合并到各磁盘。按需的磁盘详情接口（`disk_details/io.rs`）通过 `volume_map_bounded` 在 500 ms 预算内并发收集健康盘符，避免无关故障卷阻塞查询。

没有盘符、只挂载到文件夹的卷由 `disk/folder_mounts.rs` 列出：从挂载管理器取得全部卷及其挂载路径，仅打开没有盘符的卷查询所在磁盘，每个卷取一个文件夹。读取在单独的短生命周期线程上进行，同一时刻至多一次；启动时、磁盘接入或移除约 10 秒后各读取一次，此外每 5 分钟一次（挂载到文件夹不产生设备通知）。结果写入 `DiskInfo::folders`，不参与卷层计数器回退，也不写入日志。

显示为本地磁盘的虚拟驱动器也应答这一查询。Dokan（Google Drive 的盘符）只报告一个区段，其余字段不填，读出来是磁盘 0 上长度为零的区段。

## 显卡

`gpu.rs` 通过 D3DKMT 查询节点计时、显存和性能数据。计时基线逐节点维护，查询失败或计数重置后重建。适配器与 3D 节点的性能数据是可选查询，失败后 5 秒内不再发送，之后重试（`hardware/query.rs`），一次失败不会永久停用这些读数。性能数据由显卡驱动回答，每次采样是否查询由 `gpu/power.rs` 决定，见[显卡的电源状态](#显卡的电源状态)。

枚举时记下不列出的适配器（软件渲染、仅显示、仅计算）。`D3DKMTEnumAdapters2` 按到达逆序返回适配器：带 `DEVPKEY_Device_LocationInfo` 的硬件适配器倒序排在前，无位置信息的适配器按原序排在后，编号顺序与系统任务管理器一致。重新枚举时，仍存在的适配器保留句柄与计时基线；枚举失败则保持原列表。

占用率结合有效的进程引擎读数与 NVIDIA 核心利用率，并注明来源。适配器最高温度同时识别十分之一摄氏度与整摄氏度口径，风扇转速过滤 `0xFFFF` 等未接线哨兵值。PCI 地址用于匹配厂商设备。

### 显卡名称

`gpu/metadata.rs` 在枚举时读取驱动版本、INF 驱动日期和用于排序的 PnP 位置标志。PnP 属性与 DXGI 适配器均按完整 LUID 匹配。显卡名称取自 D3DKMT 的 `AdapterString`。若 AMD 显卡仅报告“AMD Radeon(TM) Graphics”等通用名称，且唯一匹配到一个设备，Argus 依次检查设备描述、设备名称和驱动描述。找到 Radeon PRO 系列型号时采用首个匹配的名称，否则保留原名。名称和驱动信息保存在共享的 `GpuInfo` 中，供周期采样复用。

Qualcomm 显卡若报告 “Adreno 741” 等纯数字内部代号，Argus 会读取设备属性中的正式名称并原样采用，与任务管理器一致，例如 `Qualcomm(R) Adreno(TM) X1-85 GPU`，不清洗 `(R)`、`(TM)` 或末尾 `GPU`。

不同型号按实际设备名称显示，例如 `Qualcomm(R) Adreno(TM) X1-45 GPU`；缺少可用正式名称时保留原代号。原始 `AdapterString` 保存在 `GpuInfo.reported_name` 中，供已保存的设备键继续匹配。

### DirectX 与 Smooth Motion

启动时，采集器在首份快照之后首次读取显卡驱动时查询 DirectX 能力。独立显卡持续休眠时，DirectX 版本一行保持未知，等显卡唤醒后再查询，避免为读取版本而唤醒显卡。查询使用 Direct3D 12 的空设备输出探测最高功能级别，失败时查询 Direct3D 11。结果保存在 `GpuInfo` 中，缺失字段保持未知。

NVIDIA 插帧模块可能在 Direct3D 初始化期间终止进程（[#357](https://github.com/Ray-lea/Argus/issues/357)）。首次遇到 NVIDIA 适配器时，`smooth_motion.rs` 通过 [NVAPI 驱动配置接口](https://docs.nvidia.com/nvapi/group__drsapi.html)按当前可执行文件的完整路径查找应用配置，应用没有单独配置时读取当前全局配置。

找到应用配置时，诊断日志记一行 `NVIDIA application profile`：驱动预置的配置记下名称，用户自建的配置不记名称；另记匹配规则写的是完整路径还是只有文件名。驱动预置的“GOM - Optical Measuring Techniques”只按文件名匹配 `argus.exe`，NVIDIA App 因此把 Argus 视为游戏（[#572](https://github.com/Ray-lea/Argus/issues/572)），这一行可据此确认。

窗口与采集线程共用本次进程的查询结果。检测到 Smooth Motion 对 Direct3D 11 或 12 生效时，采集线程跳过 NVIDIA 适配器的两项能力查询，即使窗口已使用软件渲染也如此。其他显卡与周期采样保持原有行为。

## 显卡的电源状态

`gpu/power.rs` 决定每次采样是否访问显卡驱动。由驱动回答的查询（D3DKMT 适配器与节点性能数据、NVML、ADL、IGCL）会唤醒已断电的适配器，持续发送则使它无法断电。节点计时与显存统计由图形内核维护，不受下述限制。

适配器类型带 `HybridDiscrete` 或 `RuntimePowerManagement` 标志，或曾处于 D0 以外的电源状态时，按设备的状态决定是否查询：

- 设备不在 D0 时不查询，驱动读数缺省并置 `low_power`，只有 3D 引擎的最高频率沿用最近一次读到的值；设备回到 D0 后先读取一次，再进入空闲间隔。
- 节点计时或每进程引擎计数（`BusyGpuSet`）显示本次间隔内有工作量，或驱动上次报告的核心利用率不为零时，每次采样查询。
- 通电但空闲时每 20 秒查询一次，其间沿用上次读数。
- 驱动连续两次报告不低于 5% 的核心利用率，而节点计时与每进程引擎计数均为零时，自最后一次此类读数起继续逐次查询 30 秒。部分笔记本的引擎计数不含 CUDA 计算，间歇负载的间隔期看似空闲，若恢复为 20 秒一次，下一段负载会读作 0。设备断电后不再继续。代价是此类负载结束后，显卡最多推迟 30 秒断电。

这类适配器的电源状态在每次采样时先读取，再决定是否查询，与采样间隔和节点计时是否显示工作量无关：工作量只说明间隔内某一时刻设备醒着，设备可能在采样前已经断电。每块这类适配器每次采样读取一次，约 0.2–0.3 ms。已断电而这次读不到电源状态时仍按断电处理，不因间隔内的工作量恢复查询。

3D 引擎的最高频率即节点性能数据的 `MaxFrequency`，是适配器的能力上限；查询失败时同样沿用最近一次读到的值。

其余适配器每次采样查询，每 5 秒核对一次电源状态。电源状态取自 PnP 设备节点的 `DEVPKEY_Device_PowerData`，读取不经过设备，每次约 0.2 ms（i5-13500HX、RTX 4060 Laptop GPU）。

## 显卡厂商库

`vendor_gpu/` 读取 AMD ADL2 PMLog / Overdrive 与 Intel IGCL 的电源域及设备遥测。独立线程从 System32 加载这些库并读取数据，每轮只查询采样线程按 `gpu/power.rs` 的判断指定的适配器。请求队列的容量为 2；同一适配器 500 ms 内只读取一次，另一块适配器的查询不占用它的读取。

采样线程按适配器保存厂商读数（`VendorSlot`），空闲适配器在两次查询之间沿用上次读数。答复按所答的请求排序，较早请求的答复不覆盖较新的读数；答复中缺测的项立即生效。再次查询后超过采样间隔的三倍（间隔按 1–30 秒计）仍无答复，或适配器断电、重新枚举时，清除读数。答复是否过期按驱动实际读取的时刻判断：启动与重新枚举时，请求要等厂商库加载完成才被读取。

### AMD 与 Intel

ADL 枚举时保留标为存在（`iExist`）或已连接显示（`iPresent`）的 AMD 适配器：显示器关闭或经远程桌面连接时，ADL 把一块显卡的全部索引都标为未连接显示，PMLog 仍可读取。同一块显卡有多个索引时，优先取已连接显示的索引。

ADL 按 `ADL2_Adapter_ASICFamilyType_Get` 区分独显与核显，只有确认为独显时才采用板卡或整芯片功耗；查询失败时不记住结果，下次重新查询。Granite Ridge（PCI 设备 ID `13C0`）与 Raphael（`164E`）的 Radeon 610M 核显在空闲时 ADL 图形核心读数仍可达数十瓦且测量范围未确认，采集器跳过其瓦数读数，仅保留 Windows TDP 百分比。

> [!WARNING]
> `ControlLib.dll` 加载后固定在进程中直至退出，不能卸载：它注册的 ETW 提供程序不随 `ctlClose` 和卸载注销。卸载后一旦有跟踪会话启用该提供程序，系统就会调用已卸载的回调，进程随之崩溃。

IGCL 的温度、频率、电压及芯片能量不依赖电源域枚举。各项逐一校验支持标记、单位、类型与范围，保留有效零值，失败后间隔 5 秒重试。

[Intel 显卡风扇](https://github.com/Ray-lea/Argus/issues/1180)沿用同一份 [IGCL 遥测](https://github.com/intel/drivers.gpu.control-library/blob/master/include/igcl_api.h#L6785)。当 D3DKMT 转速缺失或为零时，在最多 5 路 `fanSpeed` 中取最高有效值。每路须标为支持、单位为 RPM 且在 0–20,000 范围内。首次检测到转动后才显示零转速。

### NVIDIA 显卡的温度

NVIDIA 显卡的温度依次取自 D3DKMT、NVML 和 NVAPI。[GeForce 940M](https://github.com/Ray-lea/Argus/issues/1338) 的驱动不向 Windows 报告温度。[Quadro K600](https://github.com/Ray-lea/Argus/issues/787) 的 NVML 返回 0 °C，同一驱动的 NVAPI 提供实际温度。同一显卡连续两次读取均缺少温度后，厂商库线程才从 System32 加载 `nvapi64.dll`，按 PCI 位置匹配显卡，读取 GPU 核心传感器，有效范围为 1–150 °C。显卡休眠或 NVML 已停用时不查询 NVAPI。

### NVIDIA 与按需采集

`nvml.rs` 读取 NVIDIA 板卡功耗、功耗上限及可选的 GPU 核心利用率。它只从 System32 加载驱动附带的 `nvml.dll`，按 PCI 位置匹配，不支持或无效的读数不参与补充。

驱动报告零转速、且该显卡的风扇在本次运行中尚未转动过时，采集器经 NVML 查询板卡的风扇数量，以区分停转与缺测。驱动答复后不再查询，数量为零或“不支持”都表示板卡没有风扇；其他失败间隔 5 秒重试。

GPU 详情直接使用常规采样结果，切换页面时继续更新。AMD 与 Intel 复用现有遥测响应。显卡电源状态允许读取时，NVML 将显存温度、平均功耗和瞬时功耗合并为一次查询，同一轮读取频率策略、链路代际、宽度和重放次数。各字段单独校验返回码与值类型。

PCIe 收发查询会等待驱动的观测窗口。每块显卡按需建立独立线程，最多同时处理一个请求，发起间隔至少 2 秒，读取前复核设备仍处于 D0。采样线程只取已经到达的结果，超过 6 秒的读数失效，断电或重新枚举时丢弃旧请求和缓存。

NVML 的初始化会唤醒全部 NVIDIA 适配器，因此推迟到首个 NVIDIA 适配器允许查询时加载。核心利用率用于覆盖部分驱动原生节点计时遗漏的 CUDA 等负载，不替代单独的 Windows 引擎曲线，首次读到后在引擎列表末尾追加 `NVIDIA_CORE`。此后某次查询失败时，该引擎的读数缺失（`GpuStats::engines` 中为 `None`），曲线随之中断，不以 0 代替；显卡断电期间记为 0。

核心利用率不为零时，再查询各进程的核心占用（`nvml/compute.rs`）。NVML 按采样时刻正在运行的程序分摊占用：在同时驱动桌面的 RTX 4060 Laptop 上，约 40% 的恒定 CUDA 负载读作 8%–35%，其余记到只绘制画面的程序上。因此只采用不在图形进程列表中的进程，图形列表查询失败时全部放弃。采集器把结果并入已有的进程计数，节点编号为 `NVIDIA_CORE_NODE`，不参与整卡占用的汇总。

### NVML 的停用条件与内存占用

为避开唤醒时的访问冲突，枚举和重新枚举适配器时检查 NVIDIA 驱动版本 32.0.15.6624，首次加载前另查 System32 中 NVML 的文件版本 8.17.15.6624。任一命中时保留 Windows 原生读数，跳过 NVML 初始化和后续查询。驱动版本检查也包括缺少 PCI 地址的适配器。采集器一旦识别到该驱动，就保持停用 NVML，以免设备暂时消失时重新初始化。

运行期间列出此前没有的 NVIDIA 适配器时（接入外置显卡，或驱动重新启动后 LUID 改变），采集器同样停用 NVML，直到 Argus 重新启动。接入后的数秒至数十秒内，NVML 可能在自身代码中发生访问冲突，与此前是否已加载无关；该错误没有返回码，进程内无法恢复。

驱动存储中的 `nvml.dll` 有一个 20 MiB 的数据节，初始化时被整体写入，其中只有约 0.3 MiB 不是零；此后的功耗与利用率查询只用到其中几十 KiB。初始化完成后，`nvml.rs` 把 NVML 映像的可写页移出工作集，进程的私有工作集因此少约 20 MiB。再次访问的页由 Windows 换回。

## NPU

`npu.rs` 从 System32 加载 `dxcore.dll`，按 `DXCORE_HARDWARE_TYPE_ATTRIBUTE_NPU` 枚举硬件 NPU 适配器。枚举排除软件与 GPU 适配器，并从 `gpu.rs` 的显卡列表中扣除同一 LUID 的设备。

枚举时从 DXCore 读取共享系统内存、设备专用内存与专用系统内存容量。采集器按完整 LUID 匹配计算加速器类的 PnP 节点。仅在匹配唯一时采用该设备的驱动版本、INF 日期和物理位置。容量和设备信息保存在共享的 `NpuInfo` 中。

`npu/memory.rs` 按 D3DKMT 报告的分段数查询各段的 `BytesResident`。共享用量只计入 `Aperture` 非零的段，总用量计入全部段。任一分段查询失败时，本轮两项用量均缺测，5 秒后重试。内存与节点计时独立采样。

利用率取最忙的节点，由 D3DKMT 节点累计运行时间的增量计算，最高为 100%。累计时间是持续递增的有符号 64 位计数，部分 AMD NPU 报告的计数为负，因此只取两次采样之差，不按正负取舍。计数回退、节点计时查询失败、采样间隔为零或超过 35 秒时，采集器重新建立基线。

重新枚举时，`npu/sampling.rs` 为同一 LUID 的有效设备保留采样状态。若拓扑查询失败，采集器继续读取已知节点的计时，5 秒后重试拓扑查询。确认节点数变化后才重建各节点的计时基线。内存分段数未变时，重新枚举不会提前或推迟内存查询的重试时间。
