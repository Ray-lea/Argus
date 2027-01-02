# 内核传感器的读取

本页说明特权服务如何通过固定的 PawnIO 模块读取处理器、核显、内存与主板传感器，以及 ARM64 上通过精确 ACPI 热区对象读取处理器温度，包括模块的范围、缓存与计数基线，以及对硬件探测的保护。已适配的型号见[支持的硬件](../../guide/hardware-support/supported.md)。

`SensorSnapshot {}` 使用相同的协议版本与令牌校验，拒绝额外字段。服务返回固定类型的温度、电压、电流、功耗、频率、限制状态、每核读数、风扇转速及主板传感器读数。模块、寄存器和 IOCTL 均由服务端固定。

## ARM64 处理器温度

ARM64 上没有内嵌的 PawnIO 处理器模块。特权服务通过精确的 WMI 对象路径读取 ACPI 热区类 `MSAcpi_ThermalZoneTemperature`，只接受 PnP 硬件 ID 在产品白名单（当前为 `QCOM0C5A`）中的设备。实例从当前在位的 PnP 设备动态发现，不硬编码实例编号。

服务不枚举该 WMI 类，不查询 `ACPI\ThermalZone` 设备，也不查询 PDH 的 `\Thermal Zone Information(*)`。部分固件在通用 ACPI 热区保留了低 `_PSV` 阈值，读取 `_TMP` 会触发内置被动限频循环（issue #218）。

每个实例单独读取当前温度、`PassiveTripPoint`、`CriticalTripPoint` 与 `Active`。有效 `_PSV` 要求在 70–125 °C，有效 `_CRT` 要求在 60–125 °C 且不低于当前温度；只有合法 `_PSV` 或通过校验的 `_CRT` 才把热区视为保护热区。`QCOM0C5A` 上 `_SB.TZ99`（`_PSV = 378K`、`_CRT = 388K`）属于此类。

保护热区的最高有效温度作为 `package_celsius`，最低有效 `_CRT` 作为 `CriticalTripCelsius`（“临界温度（ACPI）”），不与 Intel TjMax／AMD TjMax 的 `ThermalLimitCelsius` 混用。`Active` 明确为假的实例忽略；`_CRT` 低于当前温度时不计作有效保护阈值。

`_SB.TZ98`（SoCTj 风扇控制热区，`_PSV = 0`、`_CRT = 0`、`_AC0 ≈ 323K`）没有保护阈值，只将有效温度作为 `SocCelsius`，不参与封装温度上限。仅当确认设备没有任何保护热区时，风扇控制热区才在封装温度中显示，不复制到 `SocCelsius`，也不提供临界阈值；保护热区读取失败或角色尚未确认时，封装温度保持缺测，不会改用风扇控制热区读数。

读到非零且低于安全下限（70 °C）的 `_PSV` 时，服务记录诊断并将该实例加入运行时忽略集合，之后不再轮询。高于 125 °C 的高位哨兵值只视为未启用被动阈值，不拉黑。设备枚举只列出 ACPI 设备，并按白名单过滤精确硬件 ID。

每核温度、电压、有效频率等没有数据源的字段保持缺测。物理核心条目只作为占位，让宿主填入 Windows 频率与空闲类别。`CpuSensorSource` 的 `acpi` 标明该来源与 x64 的 MSR／SMN／SMU／SVI 区分；本轮没有有效温度时帧仍保留该标记，宿主不会按 MSR 展示缺失的封装读数。

白名单只包含已在实机核对 `_PSV` 与热区职责的设备。ASUS X2 等机型上出现的其他 Qualcomm HID（`QCOM0F5A`、`QCOM0F59`、`QCOM0FE7`）暂不读取；新增 HID 或改为动态支持前，必须先核对对应固件的 `_PSV`、`_CRT` 与热区职责。白名单按硬件 ID 生效，无法在首次读取前识别同 ID 不同固件版本的低 `_PSV` 变更；首次读取仍可能触发一次固件限频，之后才会被运行时熔断，这是保留的残余风险。

## PawnIO 模块

模块固定为 PawnIO.Modules 0.2.12，编译时嵌入 9 个签名二进制。Intel 处理器使用 IntelMSR、IntelMCHBAR 与 IntelPCHThermal；AMD 处理器使用 AMDFamily10、AMDFamily17 与 RyzenSMU。主板与内存使用 LpcIO、SmbusI801 与 SmbusPIIX4。[PawnIO 模块目录](../../../crates/argus-service/vendor/pawnio) 包含固定 SHA-256、上游版本、完整对应源码及 LGPL 许可证。许可生成脚本同时检查文件摘要。

CPU 调用仅包含寄存器读取及固定的 SMU 表定位、刷新和读取。IntelMSR 自 0.2.12 起允许写入温度目标、睿频与 Uncore 倍率上限等寄存器，服务只调用其读取入口。IntelPCHThermal 只读且没有输入，由模块按芯片组型号选择寄存器，服务按返回的寄存器类型换算。SMN 与 SMU 的访问通过 `Global\Access_PCI` 与其他监控工具协调，等待不超过 20 ms。模块本身具有的其他入口不向 IPC 开放。

AMD 的 SMN 温度按寄存器保留最近一次有效读数。等待 PCI 锁超时或本次读数无效时，服务可复用该值：不满 3 秒的读数照常复用；满 3 秒后，仅在连续第一次读取失败、且读数距今不满计数基线有效期（`COUNTER_GAP`，65 秒）时复用。托盘或最小化时宿主默认每 5 秒、最长每 30 秒请求一次传感器，上一读数通常已满 3 秒，单次与其他监控工具争用总线时仍显示上一读数。服务从控制温度减去对应型号的偏移量，得到封装温度。

## Comet Lake 核显的寄存器

IntelMCHBAR 的核显读取仅在单插槽 Comet Lake S/H（Family 6、Model A5h）使用 Intel 615212-003 定义的布局，固定读取以下寄存器：

| 寄存器 | 内容 |
| --- | --- |
| `5948h` | 频率与 VID |
| `5980h` | GT 温度 |
| `5998h` | 频率能力 |
| `5918h` | 共享内存时钟 |
| `5848h` | GT 活动计数 |
| `5858h` | 媒体活动计数 |
| `5900h` | 限制状态 |

服务不读取 CPU 温度来代替 GPU 温度，不写寄存器、清除锁存状态或主动唤醒 GPU。活动计数按第 9.8／9.9 节规定的 24 MHz 时基与采样时间差计算，失败、复位及过长间隔后重新建立基线。

核显字段作为 `CpuSensors.integratedGpu` 可选快照传回，旧服务缺少字段时按不可用处理，协议请求不变。宿主按 Intel 厂商 ID、PCI `0:2:0` 和唯一适配器匹配读数，不补充到独显或多插槽系统。

## Comet Lake 核显的频率与功耗

GPU 页区分当前频率字段与能力范围。频率字段为零时，核心频率与共享逻辑频率直接显示 0 MHz；RC6 休眠和切片关闭均可产生零频率。当前倍率按第 9.32 节的标称 16.666 MHz 步进换算，能力范围按第 9.38 节的 50 MHz 步进换算。

`5918h` 的 QCLK 比例为 `[6:0]`、参考选择为 bit 7。配置内存时钟按第 9.41 节的 `DCLK = QCLK / 2` 显示，DDR 传输率约为 DCLK 的两倍。此布局没有已确认的实测基准时钟来源，不读取 `5F60h`，也不套用其他代际的 `[9:2]`／bit 10 位域。

GT／媒体活动率不覆盖 Windows 引擎利用率。核显 RAPL 功耗优先采用服务直接读取的有效 PP1 能量差分，缺失时回退 Windows 计数器；Windows 报告零值时仍优先采用有效的直接读数，厂商原生读数保持原有优先级。

## Ice Lake 核显的寄存器

单插槽 Ice Lake U／Y（Family 6、Model 7Dh 与 7Eh）使用 [Intel 341078-004](https://cdrdv2-public.intel.com/341078/341078_004.pdf#page=163) 定义的布局，固定读取以下寄存器：

| 寄存器 | 内容 |
| --- | --- |
| `59C0h` | GT 温度状态：bit 31 为有效标志，`[22:16]` 为低于 TjMax 的度数 |
| `599Ch` | TjMax，位于 `[23:16]` |
| `5948h` | 频率：切片倍率 `[28:20]`，共享逻辑倍率 `[19:11]` |
| `5998h` | 频率能力，与 Comet Lake 相同 |

温度为 TjMax 减去 `59C0h` 的差值，有效标志未置位或 TjMax 超出 50–125 °C 时缺测。频率换算沿用 Comet Lake 的标称步进。该文档没有 `5980h` 的定义，其余寄存器的位定义也与 Comet Lake 不同，因此不读取。

## 读取与计数基线

**内核传感器**默认关闭。x64 上服务首次收到请求后打开已经安装的 PawnIO 设备，采集线程不安装或启动驱动；ARM64 上不访问 PawnIO，只读取白名单内的 Qualcomm ACPI 热区。x64 模块加载失败的重试间隔为 30 秒；检测到驱动出现或版本改变后立即重试，65 秒没有请求才释放模块。

能量、APERF／MPERF 与核显活动计数的差分基线，在两次读取相隔不超过 65 秒时继续使用。65 秒覆盖宿主最长的后台间隔（30 秒）错过一次再加请求抖动，因此最小化或隐藏到托盘时的读数同样有功耗与有效频率。间隔更长（如休眠后）时重新建立基线。

处理器工作时封装能量计数必然增加。两次读取的封装计数相同，说明固件已停止更新该计数，此时封装功耗按缺测处理，计数恢复变化后继续计算，见[报告 1322](https://github.com/Ray-lea/Argus/issues/1322)。核心与其他电源域可以完全断电，仍显示 0 W。

刷新期间复用有效期内的完整快照；无有效快照时返回 Pending，底层采集本身产生的 NoData 和错误状态保持原样。GUI 读取在独立线程进行，采样线程不等待 RPC。

## 内存传感器

第 14 版协议增加无参数的 `MemorySnapshot {}`，沿用账户与进程校验。CPU 快照中的 `memorySnapshotAvailable` 表明服务能处理该请求。缺少此标志的开发服务仍能返回原有数据，内存详情提示更新。内核传感器开启且 CPU 快照就绪后，客户端随常规采样请求内存读数，间隔至少 2 秒。切换页面时继续采集，最小化和进入托盘时遵循相应的后台采样间隔。

客户端独立线程收取结果。每次采样请求的结果在下一次采样时收取，缓存的有效期取 5 秒与三个采样间隔中的较长者；固定为 5 秒时，托盘默认的 5 秒间隔下约一半结果失效。服务端首次请求时创建独立读取线程，1.5 秒内复用快照，65 秒没有请求时才释放模块，与 CPU 传感器相同。因此 30 秒的后台间隔下，服务继续沿用已打开的模块、已找到的传感器和重试间隔，不必每次请求都重新打开模块、扫描总线。时序和测温分别返回状态，接口只接受固定请求，模块、控制器、寄存器和读写方向由服务限定。

### 内存时序

Intel 时序取自 IntelMCHBAR，AMD 时序取自 AMDFamily17 的 SMN 读取。访问 PCI 配置与 AMD 索引时持有 `Global\Access_PCI`。各代布局及来源见[内存控制器](../core/hardware.md#内存控制器)。

在 X99 平台上，至强 E5 v3（Haswell-EP，Family 6 Model 3Fh）的主时序存放在各通道的 PCI 扩展配置空间。[Memtest86+](https://github.com/memtest86plus/memtest86plus/blob/627b565ace0023512776915846e2620b793132dc/system/imc/x86/intel_ep.c#L149-L162) 和 [CoreFreq](https://github.com/cyring/CoreFreq/blob/fb9fdb59616e16fdf1722594035b2d0708a59a03/x86_64/corefreqk.c#L6193-L6198) 选定通道后都读取偏移 `0x200`。[IntelMCHBAR](https://github.com/namazso/PawnIO.Modules/blob/40a95f0c812b09f78e05b2d5aa4614cbcef67b0a/IntelMCHBAR.p#L177-L237) 识别该型号后，尝试通过 `00:00.0` 的 `0x48` 和 `0x4C` 寄存器定位 32 KiB 的内存映射窗口。读命令仅接受窗口内的偏移，无法选择通道对应的 PCI 功能。因此 Argus 将该平台的实时内存时序标记为未适配。

X299 平台的 [Core i9-7940X](https://github.com/Ray-lea/Argus/issues/1124)（Skylake-X，Family 6 Model 55h）也有此限制。[通道配置](https://github.com/torvalds/linux/blob/ec4bfec84a86f7dc056c3d44d7bf27e394e2c2d7/drivers/edac/skx_base.c#L78-L80)与[主时序](https://github.com/memtest86plus/memtest86plus/blob/627b565ace0023512776915846e2620b793132dc/system/imc/x86/intel_ep.c#L71-L74)分属不同的 PCI 功能。处理器封装温度和能量取自 MSR，独立于内存时序。

以下两份 CPU-Z 数据记录了两个平台的 DDR4 实时时序。主时序依次为 tCL、tRCD、tRP、tRAS，单位为时钟周期。

| 处理器 | 通道与容量 | DRAM 频率 | 主时序 | tRFC | 命令率 |
| --- | --- | --- | --- | --- | --- |
| [Xeon E5-2660 v3](https://github.com/Ray-lea/Argus/issues/1021#issuecomment-8220922959) | 双通道，64 GB | 1,064.2 MHz | 15-15-15-36 | 278 | 1T |
| [Core i9-7940X](https://github.com/Ray-lea/Argus/issues/1124#issuecomment-8220916045) | 四通道，64 GB | 1,598.3 MHz | 14-14-14-34 | 561 | 2T |

### 内存条测温

SmbusI801 与 SmbusPIIX4 的传输限于 DDR4、DDR5 传感器的身份、配置和温度寄存器。访问前等待 `Global\Access_SMBUS.HTP.Method` 最多 10 毫秒。AMD 仅读取主端口，其他端口跳过。驱动模块自行管理总线控制器的临时访问状态。服务不切换 SPD 页、不启用传感器、不写入内存条。

Intel 服务器与 HEDT 平台（X99、X299、W790 及对应的至强）不扫描内存条传感器：这些平台的内存条挂在处理器内存控制器自己的 SMBus 上，芯片组总线上找不到。

一次发现后只查询已识别地址，60 秒后复查并补充新识别的地址。完整扫描未识别任何传感器时，测温状态为 Unsupported。总线被占用、端口不在主端口或读取失败时，各地址沿用 10 秒内的上次读数；连续失败 10 秒后关闭总线，60 秒后重新发现。

## 处理器的覆盖范围

两种处理器单次最多读取 256 个逻辑处理器。AMD 的采集线程按处理器组逐个设置并恢复亲和性，循环预算为 500 ms；仅在单插槽配置读取节点 0，未知的 CCD / 电压布局不猜测。

单插槽 Intel 的封装温度、功耗、功耗限制及 Ring 指标由独立线程固定在组 0 的逻辑处理器 0 读取。每个逻辑处理器使用独立工作线程，在首次读取时绑定对应处理器，后续读取保持亲和性。各线程按请求刷新，65 秒无请求释放模块与亲和性，失效读数在 3 秒后清空。当后台采样间隔超过 3 秒缓存期时，服务并行唤醒已过期的空闲核心线程并在有界时间内等待完整每核读数，已在运行中停滞的线程直接跳过。

合并时按物理核心组织数据，SMT 有效频率与 C0 活动率仅在全部兄弟线程都有有效读数时求均值。某个线程的初次迁移或读取发生延迟时，其余核心与封装读数继续刷新。

## 双路至强

Family 6 的 Haswell-EP（3Fh）、Broadwell-EP（4Fh）和至强可扩展处理器（55h，如 [Gold 6242R](https://github.com/Ray-lea/Argus/issues/1120)）支持两个插槽。55h 的封装能量计数器见 [Linux turbostat](https://github.com/torvalds/linux/blob/ec4bfec84a86f7dc056c3d44d7bf27e394e2c2d7/tools/power/x86/turbostat/turbostat.c#L986-L999)。

`cpu/packages.rs` 读取 Windows [物理封装关系](https://learn.microsoft.com/windows/win32/api/winnt/ns-winnt-processor_relationship)的所有处理器组掩码，按首个逻辑处理器的组号和组内编号排序。每个逻辑处理器须恰好属于一个封装，同一物理核心的全部线程须属于同一封装。拓扑不完整时保留未适配状态。

`intel_packages.rs` 逐个绑定到各插槽的首个逻辑处理器，分别读取温度目标 `0x1A2` 和封装热状态 `0x1B1`。每核工作线程读取 `0x19C`。读数范围参照 [LibreHardwareMonitor 的处理器分组](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/blob/c511dc8cae1714c4f81bfb87f2997e5fd47acf51/LibreHardwareMonitorLib/Hardware/Cpu/CpuGroup.cs#L152)、[封装读取](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/blob/c511dc8cae1714c4f81bfb87f2997e5fd47acf51/LibreHardwareMonitorLib/Hardware/Cpu/IntelCpu.cs#L624)与 [Linux coretemp](https://github.com/torvalds/linux/blob/db6b008457e987e362b61ad7770d1bccda300904/drivers/hwmon/coretemp.c#L498)。单插槽的 Ring、封装限制和主板探测路径在双路系统上跳过。

[双路 E5-2696 v4 的实机反馈](https://github.com/Ray-lea/Argus/issues/953#issuecomment-8175512571)确认了两个插槽各自的 22 个物理核心。分别让单个插槽承担负载时，Argus 与 FanControl 记录的升温方向和插槽编号一致。

`CpuInfo.coreSockets` 按物理核心编号记录所属插槽，`CpuSensors.socketCelsius` 按插槽编号记录温度。旧快照缺少这两个字段时按空列表处理。封装温度摘要取最高有效值。两个插槽分别读取 RAPL 单位和能量，独立维护差分基线，两路有效时才合计功耗。

## 宿主的轮询

宿主传感器轮询按当前采样间隔独立运行，常规进程／设备采集的长耗时不会暂停服务请求；关闭**内核传感器**或客户端退出时停止轮询。

窗口回到前台的第一次采样即改按前台间隔轮询，并立即请求一次。这次采样仍按上一个后台间隔判断缓存是否过期，显示最近一次后台读数，下一次采样即为新读数。采样与缓存发布发生锁竞争时，沿用最近一次取得的快照及其原始接收时间，超时仍清空读数。

## SMU 与主板传感器

SMU 按表的精确版本匹配 [CPU 布局目录](../../../crates/argus-service/vendor/cpu-layouts)中的条目。未知版本不套用相邻版本。字段经有限值与单位范围校验，总线繁忙时最多复用 3 秒内读数，APU 暂态拒绝更新时短暂等待后重试一次。

周期读数只返回解析后的字段，完整表仅由[原始表采样](#原始表采样)返回。物理地址不进入 IPC。大型 Threadripper 表仅读取首个 4 KiB 页面。每核能量按物理核心计数，APERF／MPERF 按逻辑处理器采样后合并，SMT 共享功耗不重复相加。

Granite Ridge `0x00620205`（双 CCD 16 槽位）、`0x00620105`（单 CCD 8 槽位）、单 CCD Raphael `0x00540104`（8 槽位）与 6 核 Vermeer `0x00380905` 各自独立映射。`0x00620205` 不套用 `0x00621202` 头部与供电布局，不把 FIT 当实时频率，区分 SoC 设定电压与 SVI3 遥测电压，也不显示未经确认的 EDC/VRM/L3 候选。

含禁用核心的 CCD 通过现有 PawnIO 模块按 [ZenStates-Core 固定寄存器布局](https://github.com/irusanov/ZenStates-Core/blob/869b7e82572337e5a673e92230edc92bddf0e44b/Cpu.cs#L251) 读取禁用位图。服务逐 CCD 校验 CoreId 与槽位并跳过禁用槽位（零电压、100% CC6）；位图缺失或不一致时每核字段保留未知并重试，封装级读数照常显示。

### Ryzen AI 9 HX 470

[Ryzen AI 9 HX 470 的报告](https://github.com/Ray-lea/Argus/issues/1073)对应 Family 1Ah Model 24h 和表版本 `0x005D000C`。[OpenBlade](https://github.com/OpenBladeProject/openblade-core/blob/97c354cd011608706245dfd0966a97cbb6eb7769/src/OpenBlade.Protocol/CpuCurveNativeProfile.cs#L47-L59)列出的表长为 `0xD68`（3,432 字节）。常规采样经 [RyzenSMU 模块](https://github.com/namazso/PawnIO.Modules/blob/40a95f0c812b09f78e05b2d5aa4614cbcef67b0a/RyzenSMU.p#L735-L744)读取前 144 字节，覆盖 [SMUDebugTool](https://github.com/irusanov/SMUDebugTool/blob/63ffcf07f1ebc376e82aeb9b022691510c086d06/Utils/PowerLimitMap.cs#L142-L144)列出的六个单精度浮点数。

| 指标 | 上限偏移 | 当前值偏移 | 单位 |
| --- | --- | --- | --- |
| PPT | `0x08` | `0x1C` | W |
| TDC | `0x38` | `0x3C` | A |
| EDC | `0x78` | `0x8C` | A |

三项上限均取自当前采样。与 HWiNFO 核对时，分别记录 CPU PPT FAST、CPU PPT SLOW 和 APU STAPM 的项目名与电源模式。这三项的功耗上限可能不同。

[报告 1073 的对照截图](https://github.com/Ray-lea/Argus/issues/1073#issuecomment-8222324019)中，Argus 显示 PPT、TDC、EDC 上限分别为 125 W、70 A、150 A。高负载时 HWiNFO 的 CPU 封装功耗为 80.668 W，CPU PPT FAST 使用率为 64.6%，折算上限约 125 W。TDC 和 EDC 的电流与使用率也分别对应 70 A 和 150 A。

[前一版表的实测记录](https://github.com/dwdcth/mechrevo-xingyao14-linux-tweaks/blob/dd40f0f70a3074da05c37849c033e246f2f64df1/docs/notes/ryzen-smu-5d000b-pm-table.md#L16-L21)中，`0x1C` 处的值始终为 0。服务对本版的 PPT 当前值另作核对。读数须为正数，来自本轮采样，距核对时刻最多 250 ms。同期 MSR 封装能量的计量间隔须为 1 至 1,250 ms，涵盖默认的 1 秒轮询间隔及请求耗时。两者的功耗差在 0.5 W 或封装功耗的 5% 以内（取较大值）时，才显示 PPT 当前值和占比。

### Dragon Range

`0x00540108` 与 `0x00540208` 限定在 Family 19h Model 61h，分别读取 1,724 和 2,256 字节。[7745HX 的六帧采样](https://github.com/Ray-lea/Argus/issues/1023)与 [7945HX 的原始表](https://github.com/irusanov/ZenTimings/issues/57#issuecomment-2507152441)中，SVI3 从 `0xBC` 开始，FCLK、UCLK、MCLK 位于 `0x11C`、`0x12C`、`0x13C`。两台电脑均配置 DDR5-5600，MCLK 为 2,800 MHz。

[ZenStates-Core 的单 CCD 条目](https://github.com/irusanov/ZenStates-Core/blob/66af5ae4871a478e492cef1f65db83c0ce2c41f6/Hardware/PowerTable.cs#L323)在上述采样中的偏移提前了 4 字节，三个时钟均读作 0。VDDP 采用 `0x434`。功耗、电流和温度上限的字段另核对了 [RyzenAdj](https://github.com/FlyGoat/RyzenAdj/blob/44438e1ba2bd5882b7ce68b6d2cfae9599fcf2b8/lib/api.c#L1586)、[zensmu 的布局](https://github.com/brauliobo/zensmu/blob/fcd3de4d42fdd683957270088903a93608862113/crates/zensmu-core/src/ops/pm_table/layouts.rs#L239)及 [8940HX 实测](https://github.com/brauliobo/zensmu/issues/44)。

[8840HX 的首帧](https://github.com/Ray-lea/Argus/issues/1033#issuecomment-8175627510)出现重复数据。三路供电温度与处理器控制温度完全相同，SoC 和 Misc 电压相同，这两路的电流值又分别等于功耗值。服务在缓存前检查 `0x00540208` 的这组特征，全部吻合时舍弃该帧，沿用已有的短时缓存策略。

[8940HX 的低负载与高负载采样](https://github.com/Ray-lea/Argus/issues/1033#issuecomment-8181605556)及 [7945HX](https://github.com/Ray-lea/Argus/issues/1086)、[8840HX](https://github.com/Ray-lea/Argus/issues/1033#issuecomment-8175627510)、[7745HX](https://github.com/Ray-lea/Argus/issues/1023) 的对照数据给出了每核数组的位置。下表的索引从 0 开始，每个单精度浮点数占 4 字节。

| 表版本 | 槽位数 | 功耗 | 温度 | C0 | C1 | C6 |
| --- | --- | --- | --- | --- | --- | --- |
| `0x00540108` | 8 | 298 | 314 | 338 | 346 | 354 |
| `0x00540208` | 16 | 298 | 330 | 378 | 394 | 410 |

8840HX 样本中，禁用的第 2、3、10、12 号槽位仍有温度值。服务先核对核心映射。启用槽位须有有效电压，禁用槽位的功耗和电压须为 0，C0、C1、C6 驻留率须分别为 0%、0%、100%。映射不符时跳过每核数组，保留封装和 MSR 读数。

每核功耗优先采用 MSR 能量差分，缺失时才读表。三个驻留率均须在 0% 至 100% 之间，合计在 98% 至 102% 之间时一同显示。每核电压字段仅用于核对槽位，频率沿用原有计数器。

### 主板监测芯片

Nuvoton、ITE、Fintek 和 Winbond 共用 `Global\Access_ISABUS.HTP.Method`，等待不超过 20 ms。`board/config.rs` 负责配置模式、芯片识别和监测基址校验。芯片 ID 匹配后，经 PawnIO 的 LpcIO 模块核对 BAR，两次读取的基址须一致。服务退出配置模式前恢复原逻辑设备。接口不提供 PWM、风扇曲线或任意端口写入。

在匹配的华擎主板上，服务先确认 `2Eh` 端口的芯片与接线，再用独立的 LpcIO 会话核对 `4Eh` 端口。第二颗芯片须与[芯片组合表](../../../crates/argus-service/src/sensors/cpu/board/config/companion.rs)相符、监测逻辑设备已启用、基址与第一颗不同。已在配置模式中响应的端口原样保留。两颗芯片分别记录转动状态和读取失败后的 30 秒等待期。第一颗芯片占用通道 ID 0 至 15，第二颗占用 16 至 31。单独在 `4Eh` 检出的芯片仍从 0 编号。

技嘉主板的 `2Eh` 端口上是已适配的 ITE 芯片时，服务同样探测 `4Eh` 端口的 IT87952E，能直接读到芯片 ID 才继续，不发送进入序列。部分主板的这颗芯片接在 IT8883 桥之后，进入序列会使桥[遮住芯片](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/pull/2659)。如果探测前已有其他程序关闭配置模式，则不显示第二颗芯片的风扇。

不同监测芯片的识别条件和风扇读法见下表。

| 文件 | 识别条件 | 读取方法 |
| --- | --- | --- |
| `nct67xx.rs` | 厂商 ID 为 `0x5CA3` | 读 13 位或 16 位计数，恢复原寄存器组和临时调整的监测 I/O 门控 |
| `nct668x.rs` | 逻辑设备 11 已启用，EC 客户 ID 已知 | 按启用位读取最多 16 个大端序转速值 |
| `ite.rs` | 逻辑设备 4 已启用，寄存器 `58h` 为 `90h` | 读 8 位计数和分频或先读低字节再读高字节的 16 位计数 |
| `fintek.rs` | 厂商 ID 为 `1934h`，相应监测功能已启用 | 按高字节、低字节的顺序读转速计数 |
| `winbond.rs` | 逻辑设备 11 已启用、厂商 ID 为 `5CA3h`、监测已开启 | 读取 8 位计数和每路分频，恢复原寄存器组 |

普通探测在一次配置会话内完成。需要临时调整监测 I/O 门控时，服务先退出配置模式读取传感器，再进入配置模式恢复原值。门控原本已开放时跳过门控写入。恢复前须成功选中监测逻辑设备，避免把配置写到其他设备。

#### Winbond 的风扇分频与接线

W83627EHF 等芯片的[风扇输入](https://docs.kernel.org/hwmon/w83627ehf.html)位于 `28h`、`29h`、`2Ah`、`3Fh` 和 `553h`。W83627UHG 只有前两路。第四、第五路须同时符合[引脚复用和输入方向](https://github.com/torvalds/linux/blob/v6.12/drivers/hwmon/w83627ehf.c#L1291-L1334)。按[分频寄存器](https://github.com/torvalds/linux/blob/v6.12/drivers/hwmon/w83627ehf.c#L516-L535)取每路三位指数，转速为 1 350 000 除以计数和分频值的乘积。分频值为 1 至 128 的二次幂，沿用固件设置。

电压按[内部比例](https://github.com/torvalds/linux/blob/v6.12/drivers/hwmon/w83627ehf.c#L279-L289)或板型分压换算。W83627UHG 的 `23h` 是 5 V 输入，每步 34.24 mV。其余型号该位置是 3.3 V 输入，每步 16 mV。电池监测、外接温度和风扇各自检查启用条件。[处理器测温点](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/blob/ba9a4df0d5c0395bc993509d8bfc8520e393c3e2/LibreHardwareMonitorLib/Hardware/Motherboard/Lpc/W836XX.cs#L54-L82)切换到 PECI 后省略插座温度。

[华硕 P6T 和华擎 880GMH/USB3](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/blob/ba9a4df0d5c0395bc993509d8bfc8520e393c3e2/LibreHardwareMonitorLib/Hardware/Motherboard/SuperIOHardware.cs#L11023-L11108) 的 +12 V 分别取输入 1 和 6。另按 [P5B-E](https://github.com/lm-sensors/lm-sensors/blob/cb9a02a34035bfac3029cc1f4d981d099586a2cf/configs/Asus/P5B-E.conf)、[P5E3](https://github.com/lm-sensors/lm-sensors/blob/cb9a02a34035bfac3029cc1f4d981d099586a2cf/configs/Asus/P5E3.conf)、[G41C-GS](https://github.com/lm-sensors/lm-sensors/blob/cb9a02a34035bfac3029cc1f4d981d099586a2cf/configs/ASRock/G41C-GS.conf)、[AM2NF3-VSTA](https://github.com/lm-sensors/lm-sensors/blob/cb9a02a34035bfac3029cc1f4d981d099586a2cf/configs/ASRock/M2NF3-VSTA.conf) 和[微星 945P Neo2-F](https://github.com/lm-sensors/lm-sensors/blob/cb9a02a34035bfac3029cc1f4d981d099586a2cf/configs/MSI/945P-Neo2-F.conf) 的接线匹配。[975X Platinum](https://github.com/lm-sensors/lm-sensors/blob/cb9a02a34035bfac3029cc1f4d981d099586a2cf/configs/MSI/975X-Platinum.conf) 的两路外部分压标有疑问，暂不换算。[P5PE-VM](https://github.com/lm-sensors/lm-sensors/blob/cb9a02a34035bfac3029cc1f4d981d099586a2cf/configs/Asus/P5PE-VM.conf) 存在固件并发访问风险，识别到板型后跳过监测端口。

#### Fintek 的识别与读数

[Fintek 监测模块](../../../crates/argus-service/src/sensors/cpu/board/fintek.rs)按 [Linux f71882fg](https://github.com/torvalds/linux/blob/ec4bfec84a86f7dc056c3d44d7bf27e394e2c2d7/drivers/hwmon/f71882fg.c#L2516-L2606)核对芯片 ID、厂商 ID 与逻辑设备启用位。F71858FG 和 F71858AD 用逻辑设备 2，其余适配型号用 4。配置地址两次读取一致后，按 [LibreHardwareMonitor 的基址处理](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/blob/ba9a4df0d5c0395bc993509d8bfc8520e393c3e2/LibreHardwareMonitorLib/Hardware/Motherboard/Lpc/LpcIO.cs#L515-L518)将末三位为 5 的地址还原到监测块起点。这项处理仅用于匹配的 Fintek 芯片。

监测寄存器 `01h` 的位 2 表示断电，位 0 和位 1 分别控制电压与温度监测、风扇监测。转速按[各芯片的计数器数量](https://github.com/torvalds/linux/blob/ec4bfec84a86f7dc056c3d44d7bf27e394e2c2d7/drivers/hwmon/f71882fg.c#L185-L201)从 `A0h` 起每隔 16 字节读取一次。转速为 1 500 000 除以计数，`0FFFh` 表示停转，零计数和超出范围的字按缺测处理，见 [F718XX](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/blob/ba9a4df0d5c0395bc993509d8bfc8520e393c3e2/LibreHardwareMonitorLib/Hardware/Motherboard/Lpc/F718XX.cs#L156-L233)。

微星 [F71889AD 的接线](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/blob/ba9a4df0d5c0395bc993509d8bfc8520e393c3e2/LibreHardwareMonitorLib/Hardware/Motherboard/SuperIOHardware.cs#L8054-L8081)在完整型号匹配时生效。ADC 每步 8 mV，+5 V 与 +12 V 的分压电阻比分别为 20∶4.7 和 68∶6.8，内存电压按两倍换算。主板测温二极管断开时，保留电压和风扇读数。

#### Nuvoton 的计数器与 EC 固件

NCT610xD、NCT6771F／NCT6775F 与 NCT6776F 按 [Linux nct6775 的配置寄存器](https://github.com/torvalds/linux/blob/ec4bfec84a86f7dc056c3d44d7bf27e394e2c2d7/drivers/hwmon/nct6775-platform.c#L493-L565)筛选风扇引脚。只访问已启用的逻辑设备 11，保留固件设定的监测 I/O 门控。NCT610xD 在 [FEh 读取厂商 ID](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/blob/ba9a4df0d5c0395bc993509d8bfc8520e393c3e2/LibreHardwareMonitorLib/Hardware/Motherboard/Lpc/Nct677X.cs#L84-L87)，其余型号使用 `4Fh`。

NCT610xD 从 `0x20` 起、NCT6776F 从 `0x630` 起读取 13 位计数。NCT6771F／NCT6775F 从 `0x630` 起读取 16 位计数，另按 `0x506` 和 `0x507` 的[分频字段](https://github.com/torvalds/linux/blob/ec4bfec84a86f7dc056c3d44d7bf27e394e2c2d7/drivers/hwmon/nct6775-core.c#L1332-L1349)逐路换算。每对计数器连续读取高、低字节，停转值与转速换算见 [Linux nct6775 的计数器定义](https://github.com/torvalds/linux/blob/ec4bfec84a86f7dc056c3d44d7bf27e394e2c2d7/drivers/hwmon/nct6775-core.c#L1003-L1026)。

NCT6701D 的 [芯片 ID](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/blob/1a3b6ccd8f70229815ba9a81ad254374e813a977/LibreHardwareMonitorLib/Hardware/Motherboard/Lpc/LpcIO.cs#L450) 与[七路风扇计数器](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/blob/e96bbe31942261c8b7dc0493e5963526cdbc9d78/LibreHardwareMonitorLib/Hardware/Motherboard/Lpc/Nct677X.cs#L222)采用 LibreHardwareMonitor 的定义。

针对[多路转速同步归零的现象](https://github.com/visiuun/hush/issues/7)，在 NCT6779D、NCT679x 和 NCT6701D 上核对整组数据。所有转速字节均为 `FFh` 且电压、温度全部缺测时，本次读取失败，30 秒后重试。`FFh 1Fh` 仍为有效停转值，其他输入有效时也保留单路停转。单独读取部分风扇的 NCT5585D 沿用各通道的判断。

NCT668x 系列按 [LibreHardwareMonitor 的芯片修订号](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/blob/ba9a4df0d5c0395bc993509d8bfc8520e393c3e2/LibreHardwareMonitorLib/Hardware/Motherboard/Lpc/LpcIO.cs#L328-L434)和 NCT6687D 原始 ID 识别，沿用 [Linux nct6683 驱动](https://github.com/torvalds/linux/blob/ec4bfec84a86f7dc056c3d44d7bf27e394e2c2d7/drivers/hwmon/nct6683.c#L2056-L2076)的 EC 端口 1 与客户 ID 清单。服务核对 `0x602` 的客户 ID，按 `0x1C0` 起各通道的最高位筛选输入，从 `0x140` 起读取转速。每帧先复核客户 ID，采样只写页选择和索引端口。

无接线表时，服务在探测阶段按 [Linux nct6683 的输入分配](https://github.com/torvalds/linux/blob/ec4bfec84a86f7dc056c3d44d7bf27e394e2c2d7/drivers/hwmon/nct6683.c#L1952-L1986)读取一次 32 个来源，取各项的低 7 位。只保留唯一出现的 `60h`、`61h`、`62h`、`64h` 和 `31h`，依次对应 +3.3 V、待机电压、模拟待机电压、电池电压与 PCH 温度。四路内部供电见[新唐 NCT6686D 手册第 65 至 66 页](https://www.nuvoton.com/resource-files/NCT6686D_HW_Datasheet_V0_5.pdf#page=65)。每帧复核对应来源。电压按[高字节每步 16 mV](https://github.com/torvalds/linux/blob/ec4bfec84a86f7dc056c3d44d7bf27e394e2c2d7/drivers/hwmon/nct6683.c#L549-L553)换算，温度按有符号半度换算。

#### 风扇接口与通道号

风扇通道的 `header` 是可选的接口标识，缺省时沿用编号。性能页、监控读数选择器、历史目录和单项读数反馈使用同一标识。历史键 `fan.<通道号>` 与监控设备键 `fan:<通道号>` 保持不变。

NCT67xx 的 `headers` 数组按从 0 开始的转速输入排列，空位保留通道号。华硕 ROG STRIX B850-A GAMING WIFI 的[实测接线](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/issues/2699)与同组的 TUF GAMING B850-BTF WIFI W 不同。按[逐路接线测试](https://github.com/visiuun/hush/issues/3)标记已核对的五路，通道 3 和 5 暂留空。

微星 [NCT6687D 与 NCT6687D-R 的转速表](https://github.com/Fred78290/nct6687d/blob/f18b0044537d6d2bfcf699fadfb8f3a7c1c4bf89/nct6687.c#L345-L375)使用相同的 EC 通道号。`SYS_FAN1` 在前者为 `144h`，在后者为 `15Eh`，后续机箱风扇分别按地址递增、递减排列。服务按客户 ID 选表，例如 [B650E GAMING WIFI 的实际报告](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/issues/2668)使用 `020Dh`。MEG Z890 GODLIKE 的 `144h` 另接第二个水泵。

微星 [MEG Z790 GODLIKE MAX](https://www.msi.com/Motherboard/MEG-Z790-GODLIKE-MAX/Specification) 的 `SYS_FAN7` 单独使用 [`852h` 的 13 位计数](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/pull/2185)，在该单芯片主板上分配通道 16。`FFF8h` 按[停转或未连接](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/pull/2187)处理，`PUMP_FAN2` 和 `JAF_1` 从[常规转速输入 8 和 9](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/pull/2194)读取。

微星接线表的 `headers.system` 按厂商资料限制机箱风扇的接口名数量，`pump` 指定第一路水泵的接口名。缺少水泵接口或接线未确认时，保留其余通道的转速和编号。例如 [PRO H610M-E DDR4](https://www.msi.com/Motherboard/PRO-H610M-E-DDR4/Specification) 没有水泵接口，[MPG X870E CARBON WIFI](https://www.msi.com/Motherboard/MPG-X870E-CARBON-WIFI/Specification) 有五个机箱风扇接口，[MEG X870E GODLIKE](https://download.msi.com/archive/mnu_exe/mb/MEGX870EGODLIKE_English.pdf#page=58) 通过扩展板提供七路。MPG Z790 EDGE TI MAX WIFI 的规格页和手册有差异，按[接线图](https://download.msi.com/archive/mnu_exe/mb/MPGZ790EDGETIMAXWIFI_EN.pdf#page=48)列到 `SYS_FAN6`。

#### ITE 的配置模式与引脚选择

ITE 探测先直接读芯片 ID。固件已让芯片停在配置模式时，服务保留该状态，跳过进入和退出序列。芯片未应答时才发送 ITE 的四字节序列，结束时经寄存器 `02h` 退出。这一做法与 [Linux it87 驱动](https://github.com/torvalds/linux/blob/c6f2b1764aa03c2dcb45c334075be198a270e33f/drivers/hwmon/it87.c)一致。部分主板的第二颗 ITE 芯片（IT8790E、IT8792E／IT8795E 与早期的 IT87952E）由固件置于配置模式，进入或退出配置模式会使整机卡死。

IT8638E 与 IT8728F 分别读 2 路和 5 路。IT8686E、IT8688E、IT8689E 与 IT8696E 按 [IT87XX](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/blob/ba9a4df0d5c0395bc993509d8bfc8520e393c3e2/LibreHardwareMonitorLib/Hardware/Motherboard/Lpc/IT87XX.cs#L165-L194) 和 [it87 扩展驱动](https://github.com/frankcrawford/it87/blob/2668ce9cc3f63b970e2348628d037afc0e46e269/it87.c#L920-L979)读取最多 6 路。服务临时选择第 0 组，按 `0Ch` 的启用位筛选第 4 至第 6 路，读完恢复原组。所有型号都保留固件设定的风扇模式。

IT8603E、IT8607E、IT8620E、IT8622E、IT8628E、IT8686E、IT8732F、IT8771E、IT8772E、IT8786E 和 IT87952E 采用 [Linux it87 的引脚选择规则](https://github.com/torvalds/linux/blob/ec4bfec84a86f7dc056c3d44d7bf27e394e2c2d7/drivers/hwmon/it87.c#L3142-L3423)。IT8688E 的引脚与 IT8686E 相同，见 [it87 扩展驱动的引脚定义](https://github.com/frankcrawford/it87/blob/2668ce9cc3f63b970e2348628d037afc0e46e269/it87.c#L6486-L6527)。探测时核对逻辑设备 7 中的引脚用途，采样时再按 `13h` 的第 4–6 位筛选前三路，按 `0Ch` 的第 4、5、2 位分别筛选后三路。

IT8613E 的转速输入从第 2 路开始。按 [Linux it87 的引脚选择规则](https://github.com/torvalds/linux/blob/ec4bfec84a86f7dc056c3d44d7bf27e394e2c2d7/drivers/hwmon/it87.c#L3167-L3198)读取逻辑设备 7 的 `27h`、`29h` 和 `2Ah`，排除另作他用的引脚。采样时按[输入启用位](https://github.com/torvalds/linux/blob/ec4bfec84a86f7dc056c3d44d7bf27e394e2c2d7/drivers/hwmon/it87.c#L3616-L3632)筛选第 2 至第 5 路，保留硬件通道编号。

IT8631E 按 [LibreHardwareMonitor 的双通道布局](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/blob/ba9a4df0d5c0395bc993509d8bfc8520e393c3e2/LibreHardwareMonitorLib/Hardware/Motherboard/Lpc/IT87XX.cs#L140-L158)读取。IT8655E、IT8665E 和 IT8625E 按 [it87 扩展驱动](https://github.com/frankcrawford/it87/blob/2668ce9cc3f63b970e2348628d037afc0e46e269/it87.c#L871-L918)在第 0 组读取。IT8665E 和 IT8625E 的[引脚选择](https://github.com/frankcrawford/it87/blob/2668ce9cc3f63b970e2348628d037afc0e46e269/it87.c#L6639-L6700)不同。两款的第 6 路均按 [`0Bh` 位 3](https://github.com/frankcrawford/it87/blob/2668ce9cc3f63b970e2348628d037afc0e46e269/it87.c#L7173-L7207)判断是否启用，计数来自 [`93h` 与 `94h`](https://github.com/frankcrawford/it87/blob/2668ce9cc3f63b970e2348628d037afc0e46e269/it87.c#L389-L394)。

#### ITE 的计数位宽和分频

[IT8705F 和 IT8712F 的修订号](https://github.com/frankcrawford/it87/blob/2668ce9cc3f63b970e2348628d037afc0e46e269/it87.c#L7386-L7408)取 `22h` 的低四位，分别从 3 和 8 开始支持 16 位计数。更早的修订版读取 8 位计数，前两路分频指数取 `0Bh` 的低三位和第 3 至 5 位，第三路按[位 6](https://github.com/frankcrawford/it87/blob/2668ce9cc3f63b970e2348628d037afc0e46e269/it87.c#L3893-L3899)选择 2 或 8 分频。零值按缺测处理，全一值按停转处理。

支持选择位宽的型号上，服务核对 `0Ch` 的[计数模式](https://github.com/frankcrawford/it87/blob/2668ce9cc3f63b970e2348628d037afc0e46e269/it87.c#L7104-L7116)，只读取已配置的 16 位通道。IT8718F 和 IT8720F 的第四、第五路共用[相同位置的引脚选择位](https://github.com/frankcrawford/it87/blob/2668ce9cc3f63b970e2348628d037afc0e46e269/it87.c#L6706-L6731)，但极性相反。IT8783E/F 另按 [GPIO3 与 PINX2](https://github.com/frankcrawford/it87/blob/2668ce9cc3f63b970e2348628d037afc0e46e269/it87.c#L6343-L6365)判断第二、第三路。

华硕 [M2N-SLI DELUXE](https://github.com/lm-sensors/lm-sensors/blob/cb9a02a34035bfac3029cc1f4d981d099586a2cf/configs/Asus/M2N-SLI_Deluxe.conf) 和 [M3A78-CM](https://github.com/lm-sensors/lm-sensors/blob/cb9a02a34035bfac3029cc1f4d981d099586a2cf/configs/Asus/M3A78-CM.conf) 的电压每步 16 mV，[M5A97](https://github.com/lm-sensors/lm-sensors/blob/cb9a02a34035bfac3029cc1f4d981d099586a2cf/configs/Asus/M5A97.conf) 和 [M5A97 PRO](https://github.com/lm-sensors/lm-sensors/blob/cb9a02a34035bfac3029cc1f4d981d099586a2cf/configs/Asus/M5A97-Pro.conf) 每步 12 mV，再按各自分压换算。[M4A79XTD EVO](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/blob/ba9a4df0d5c0395bc993509d8bfc8520e393c3e2/LibreHardwareMonitorLib/Hardware/Motherboard/SuperIOHardware.cs#L910-L919) 的 +5 V 取输入 3。[华擎 P55 Deluxe 的第三路](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/blob/ba9a4df0d5c0395bc993509d8bfc8520e393c3e2/LibreHardwareMonitorLib/Hardware/Motherboard/SuperIOHardware.cs#L1329-L1397)依赖 GPIO 选择，服务只使用前两路固定输入。

### 通道编号与主板接线

风扇按硬件通道编号输出。服务按位记录曾经转动的通道，保留停转后的零值。读取失败时该帧缺测，空缺通道不影响后续编号。

`board/wiring.rs` 按芯片 ID、配置端口、主板厂商和完整型号选择接线，匹配后读取对应的外接电压和温度。华擎 [X870E Nova WiFi](https://download.asrock.com/Manual/X870E%20Nova%20WiFi.pdf#page=15) 的两颗芯片与其他型号[共用 ID](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/issues/2005)。在该主板上，`D802h` 和 `D42Ah` 分别对应 NCT6796D-S 和 NCT5585D。B650M-HDV/M.2、[X870E Taichi](https://download.asrock.com/Manual/X870E%20Taichi.pdf#page=15) 和 [X870E Taichi Lite](https://download.asrock.com/Manual/X870E%20Taichi%20Lite.pdf#page=15) 的 `D802h` 也对应 NCT6796D-S。后两款主板通过 NCT6686D 读取[水泵和机箱风扇](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/issues/2639)。

[Z790 Taichi](https://download.asrock.com/Manual/Z790%20Taichi.pdf#page=15)、[Z790 Taichi Lite](https://download.asrock.com/Manual/Z790%20Taichi%20Lite.pdf#page=15) 和 [Z790 Taichi Carrara](https://download.asrock.com/Manual/Z790%20Taichi%20Carrara.pdf#page=15) 将三路机箱风扇接到 [NCT5585D 的输入 0、1 和 6](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/blob/ba9a4df0d5c0395bc993509d8bfc8520e393c3e2/LibreHardwareMonitorLib/Hardware/Motherboard/SuperIOHardware.cs#L8806-L8820)。X870E Nova WiFi 的 NCT5585D 读取[输入 1 的供电风扇](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/blob/ba9a4df0d5c0395bc993509d8bfc8520e393c3e2/LibreHardwareMonitorLib/Hardware/Motherboard/SuperIOHardware.cs#L320-L346)、AVCC 和[固定输入的供电温度](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/blob/ba9a4df0d5c0395bc993509d8bfc8520e393c3e2/LibreHardwareMonitorLib/Hardware/Motherboard/Lpc/Nct677X.cs#L440-L449)。NCT5585D 保留固件设定的监测 I/O 门控。

[B650E Taichi](https://download.asrock.com/Manual/B650E%20Taichi.pdf#page=15)、[B650E Taichi Lite](https://download.asrock.com/Manual/B650E%20Taichi%20Lite.pdf#page=15) 和 [X670E Taichi](https://download.asrock.com/Manual/X670E%20Taichi.pdf#page=15) 的 NCT6796D-S 读取 CPU 风扇、机箱风扇 1 至 3 及内存电压，NCT6686D 读取机箱风扇 4 至 6 与供电温度。X870E Taichi 系列将内存电压接到第二颗芯片的 EC 输入 9。Z790 Taichi 和 Lite 的核心电压按输入 4 的高字节换算，两只等值电阻和除数 2000 对应每步 16 mV。

[Z790 Nova WiFi](https://download.asrock.com/Manual/Z790%20Nova%20WiFi.pdf#page=15) 的[两颗芯片可返回相同 ID](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/pull/1278)。在这款主板上，`D42Ah` 位于 `2Eh` 时按 NCT6796D-E 读取，位于 `4Eh` 时按 NCT5585D 读取供电和 MOS 风扇。主芯片的三路外接探头对应 `492h` 至 `494h`。[LibreHardwareMonitor 的配置](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/blob/ba9a4df0d5c0395bc993509d8bfc8520e393c3e2/LibreHardwareMonitorLib/Hardware/Motherboard/SuperIOHardware.cs#L8822-L8869)和华擎工具的 `Z790NOVAWIFI` 对 +12 V 的输入编号记录不同，暂不显示该路。

#### 华擎早期双芯片主板

[B550 Taichi 的拆板记录](https://www.tweaktown.com/reviews/9545/asrock-b550-taichi-amd-motherboard/index.html)和[手册](https://download.asrock.com/Manual/B550%20Taichi.pdf#page=17)对应华擎工具的 `B550TAICHI`。背面的 NCT6796D-R 测量供电，正面的 NCT6683D 位于 `4Eh`，读取主板温度和七路转速。只在芯片 ID 为 `C732h` 且固件客户编号属于华擎时使用这份 EC 接线。主板温度位于 EC 输入 0，机箱风扇 3 位于第 2 路。

[Z690 Taichi 的两颗芯片](https://post.smzdm.com/p/a30kqx4r/)与 Z790 Taichi 相同。[主板手册](https://download.asrock.com/Manual/Z690%20Taichi.pdf#page=17)和 `Z690TAICHI` 表明，NCT6686D 另接第三路 CPU 风扇及 `VRM_FAN1`，输入 4、5、6 分别测量核心、+5 V、+12 V。NCT5585D 的 `483h` 测量 +3.3 V，第 1、2、7 路分别为机箱风扇 3、4、2。

#### Nuvoton 的电压与温度

[接线表](../../../crates/argus-service/vendor/cpu-layouts/nuvoton-boards.json)中的 `source` 指向 [LibreHardwareMonitor 的主板配置](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/blob/ba9a4df0d5c0395bc993509d8bfc8520e393c3e2/LibreHardwareMonitorLib/Hardware/Motherboard/SuperIOHardware.cs#L8136-L10877)行号或 [lm-sensors 的板型文件](https://github.com/lm-sensors/lm-sensors/tree/cb9a02a34035bfac3029cc1f4d981d099586a2cf/configs)。`LHM#` 和 `Argus#` 后为提供芯片型号和板型的反馈编号。NCT6776F 从 `20h` 起读取电压，待机与电池输入位于 `550h` 和 `551h`。其余已适配型号从 `480h` 起读取电压。每步 8 mV，按板型指定的输入编号和分压系数换算。电池监测沿用 `5Dh` 最低位的设置。

华硕 [PRIME X870-P WIFI](https://github.com/Ray-lea/Argus/issues/1109)、[PRIME Z890-P WIFI](https://github.com/Ray-lea/Argus/issues/1075)、[B850M AYW GAMING WIFI](https://github.com/Ray-lea/Argus/issues/1070) 和 [ROG CROSSHAIR X870E DARK HERO](https://github.com/Ray-lea/Argus/issues/1018) 的 `D806h` 按 [NCT6701D 的固定输入](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/blob/ba9a4df0d5c0395bc993509d8bfc8520e393c3e2/LibreHardwareMonitorLib/Hardware/Motherboard/Lpc/Nct677X.cs#L247-L265)读取 `483h`、`487h`、`488h` 和 `490h`。外部分压与接口位置待逐板核对。[巴西版 TUF GAMING X570-PLUS](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/issues/2684) 单独标出通道 4 的芯片组风扇。[ROG STRIX X670E-F 的公开寄存器记录](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/issues/1720)用于回放七路转速、固定电压和温度。

温度先核对多路复用源，优先使用带半度位的读数，缺失时再读取同一来源的备用寄存器。NCT6701D 的主板与供电温度按[固定温度输入](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/blob/ba9a4df0d5c0395bc993509d8bfc8520e393c3e2/LibreHardwareMonitorLib/Hardware/Motherboard/Lpc/Nct677X.cs#L254-L285)读取，使用 AUXTIN4 的型号另核对 `621h` 的来源。NCT6776F 的选择器与温度寄存器见 [Linux nct6775-core](https://github.com/torvalds/linux/blob/ec4bfec84a86f7dc056c3d44d7bf27e394e2c2d7/drivers/hwmon/nct6775-core.c#L163-L179)。

ROG MAXIMUS XI FORMULA 的 +12 V 和内存电压与[同一主板的对照读数](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/issues/2614)差异很大，接线表省略这两项。ROG STRIX X670E-A／E／F 的核心电压与终端电压分压仍待核对。

微星 [MPG X570 GAMING PLUS](https://download.msi.com/archive/mnu_exe/mb/MPGX570GAMINGPLUS.pdf#page=19) 和 [MEG X570 ACE、UNIFY](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/pull/1573) 的 [NCT6797D 接线](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/blob/ba9a4df0d5c0395bc993509d8bfc8520e393c3e2/LibreHardwareMonitorLib/Hardware/Motherboard/SuperIOHardware.cs#L10743-L10841)将水泵接到输入 0，CPU 风扇接到输入 1，输入 6 为芯片组风扇。后两款的 `SYS_FAN5` 在另一颗 NCT7802Y 上。现有 SMBus 入口仍限定为内存条温度传感器。

华擎 [Z690 Steel Legend 的温度输入](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/pull/1451)和 [Z790 Pro RS 的电压输入](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/pull/1387)分别核对。两款主板的 ATX 分压相同，前者的 `486h` 为 DRAM，后者为 VDD_CPU。X570 Taichi 的 +12 V 倍率为 6.6，风扇 6 与 7 分别对应[芯片组风扇和机箱风扇 4](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/blob/ba9a4df0d5c0395bc993509d8bfc8520e393c3e2/LibreHardwareMonitorLib/Hardware/Motherboard/SuperIOHardware.cs#L8552-L8590)。

#### 华硕工作站与 X670E 主板

华硕 Pro WS TRX50-SAGE WIFI 的供电按 [siomon 的 BIOS 对照结果](https://github.com/level1techs/siomon/blob/5647688bdfe011d761b972d8387fa285cd9a4be2/src/db/voltage_scaling.rs#L157-L180)换算。SoC 电压和 VDDIO 读取输入 15 和 10 的原值。[第六路转速](https://github.com/level1techs/siomon/blob/5647688bdfe011d761b972d8387fa285cd9a4be2/src/db/boards/asus/trx50/trx50_sage.rs)对应水泵。Pro WS W890E-SAGE SE 则按[与 BMC 核对的记录](https://github.com/level1techs/siomon/blob/5647688bdfe011d761b972d8387fa285cd9a4be2/src/db/voltage_scaling.rs#L207-L231)读取输入 1 和 10，倍率分别为 12 和 5.7。Pro WS WRX90E-SAGE SE 的[接线](https://github.com/level1techs/siomon/blob/5647688bdfe011d761b972d8387fa285cd9a4be2/src/db/boards/asus/wrx90/wrx90e_sage.rs)单独匹配 NCT6798D。

[TUF GAMING X670E-PLUS WIFI](https://dlcdnets.asus.com/pub/ASUS/mb/Socket%20AM5/TUF_GAMING_X670E-PLUS_WIFI/E20195_TUF_GAMING_X670E_PLUS_WIFI_UM_WEB.pdf#page=7) 的[机箱风扇](https://github.com/lm-sensors/lm-sensors/issues/416#issuecomment-1732393088)与[水泵](https://github.com/lm-sensors/lm-sensors/issues/416#issuecomment-1763198218)分别核对。[ROG CROSSHAIR X670E HERO](https://github.com/lm-sensors/lm-sensors/issues/416#issuecomment-1732396931) 的水泵也在通道 6，通道 5 缺少接线验证。TUF GAMING B650-PLUS WIFI 的[实测芯片 ID](https://github.com/HenryHu/bsdsensors/blob/9b2a01ef9fc3dee6e3277cd58f89f53393105bfb/README.md)为 `D802h`。

华擎 B450 Gaming-ITX/ac 的华擎工具配置 `B450GAMEITX` 与 [lm-sensors](https://github.com/lm-sensors/lm-sensors/blob/cb9a02a34035bfac3029cc1f4d981d099586a2cf/configs/ASRock/B450-Gaming-ITX-ac.conf) 对 +12 V 输入的记录不同，跳过该路。[Z390M-ITX/ac](https://github.com/lm-sensors/lm-sensors/blob/cb9a02a34035bfac3029cc1f4d981d099586a2cf/configs/ASRock/Z390M-ITX-ac.conf) 的 +12 V、+5 V 取输入 12 和 13。[微星 X370 SLI PLUS](https://github.com/lm-sensors/lm-sensors/blob/cb9a02a34035bfac3029cc1f4d981d099586a2cf/configs/MSI/X370-SLI-Plus.conf) 的输入 1 为 SoC，输入 3 与芯片内部供电的标注有出入，保留缺测。

#### 华擎 AM5 主板的 NCT6796D-S

在 [B650 Pro RS](https://download.asrock.com/Manual/B650%20Pro%20RS.pdf#page=14)、[X870 Pro RS](https://download.asrock.com/Manual/X870%20Pro%20RS.pdf#page=15) 等主板上，按完整型号和 `D802h` 识别 NCT6796D-S。`481h`、`484h` 和 `48Ah` 分别为 +12 V、+5 V 和 SoC 电压，每步 8 mV，倍率依次为 6.6、3 和 2。电压及转速可用 [B650M-HDV/M.2 的寄存器记录](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/pull/2525)复核。

先查[华擎主板工具](https://download.asrock.com/Utility/MotherboardUtility/MotherboardUtility(v4.1.59).zip)的板型索引，再查监测配置。[A620M-HDV/M.2+](https://download.asrock.com/Manual/A620M-HDVM.2%2B.pdf#page=10) 与普通版共用 `A620MHDVM2`，机箱风扇 1 接在通道 3。[A620M-HDVP](https://download.asrock.com/Manual/A620M-HDVP.pdf) 使用 `A620MHDVP`，机箱风扇 1 在通道 5。B650M-HDV/M.2 的机箱风扇 1 采用华擎配置中 `4C6h` 对应的通道 3。

[B850M Steel Legend WiFi](https://download.asrock.com/Manual/B850M%20Steel%20Legend%20WiFi.pdf#page=14) 的[外接探头](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/pull/1680)优先读取固件分配的虚拟温度，缺测时读取该板的 `4A2h`。核心电压按 `B850MSTLLGD` 的 `480h` 直接换算。[X670E Taichi Carrara](https://download.asrock.com/Manual/X670E%20Taichi%20Carrara.pdf#page=15) 与 X670E Taichi 的两颗芯片共用同一组接线。

#### 华擎 Intel 主板的 NCT6796D 与 NCT5585D

[B760M PG Lightning](https://download.asrock.com/Manual/B760M%20PG%20Lightning.pdf) 与 [B760M PG Riptide](https://download.asrock.com/Manual/B760M%20PG%20Riptide.pdf) 及两款的 WiFi 版分别按厂商配置 `B760MPGLIGHT`、`B760MPGRIP` 核对。手册框图仅标注 SIO，运行时须匹配 `D423h` 或 `D42Ah`。[Riptide 的实机记录](https://tweakers.net/productreview/301200/asrock-b760m-pg-riptide.html)列出 NCT6796D。两组都有机箱风扇 1 至 3，Lightning 另有机箱风扇 4，`486h` 的 VDD_CPU 与内存供电分开处理。

主板手册只标注 NCT6796D 时，接线表中的 `also` 列出可复用该接线的另一款芯片。按[实际芯片的转速计数器](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/blob/ba9a4df0d5c0395bc993509d8bfc8520e393c3e2/LibreHardwareMonitorLib/Hardware/Motherboard/Lpc/Nct677X.cs#L222-L241)限制通道数，`D423h` 最多六路，`D42Ah` 最多七路。读取前核对监测逻辑设备的[启用位](https://github.com/torvalds/linux/blob/ec4bfec84a86f7dc056c3d44d7bf27e394e2c2d7/drivers/hwmon/nct6775-platform.c#L1111-L1118)，保留固件设置。

[B760 Pro RS/D4](https://download.asrock.com/Manual/B760%20Pro%20RSD4.pdf#page=16) 的 `486h` 为 DRAM，[B760 Pro RS](https://download.asrock.com/Manual/B760%20Pro%20RS.pdf#page=17) 的同一输入为 VDD_CPU。[B860 Pro RS](https://download.asrock.com/Manual/B860%20Pro%20RS.pdf#page=15) 的核心电压从 `48Dh` 读取，`480h` 为处理器输入电压。[Z790I Lightning WiFi](https://download.asrock.com/Manual/Z790I%20Lightning%20WiFi.pdf#page=15) 的供电温度与探头分别对应 `491h` 和 `493h`。

[B860I WiFi](https://download.asrock.com/Manual/B860I%20WiFi.pdf#page=15)、[Z790M-ITX WiFi](https://download.asrock.com/Manual/Z790M-ITX%20WiFi.pdf#page=15) 等主板单独使用 NCT5585D。只读取接口表中标有名称的风扇，主板温度取 `491h`，+5 V 的倍率为 5。[B860M-H2](https://download.asrock.com/Manual/B860M-H2.pdf#page=13) 另有一路机箱风扇。NCT5585D 沿用固件的 I/O 映射。

#### 新唐芯片的内部供电

未匹配到接线表时，[内部电源读取](../../../crates/argus-service/src/sensors/cpu/board/nct67xx/fixed.rs)按芯片系列选寄存器。ADC 每步 8 mV，经过[片内等值分压](https://www.nuvoton.com.cn/export/resource-files/NCT6796D_Datasheet_V0_6.pdf#page=75)后每步对应 16 mV。电池监测控制位为 1 时才读取 VBAT。全零、全一或越界的读数按缺测处理。

| 系列 | +3.3 V | 待机电压 | VBAT | 电池监测控制位 |
| --- | --- | --- | --- | --- |
| [NCT610x](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/blob/ba9a4df0d5c0395bc993509d8bfc8520e393c3e2/LibreHardwareMonitorLib/Hardware/Motherboard/Lpc/Nct677X.cs#L475-L488) | `303h` | `307h` | `308h` | [`318h` 位 0](https://datasheet.octopart.com/NCT6104D-Nuvoton-datasheet-20884410.pdf#page=200) |
| [NCT6771F、NCT6775F、NCT6776F](https://github.com/torvalds/linux/blob/ec4bfec84a86f7dc056c3d44d7bf27e394e2c2d7/drivers/hwmon/nct6775-core.c#L101-L105) | `23h` | `550h` | `551h` | [`5Dh` 位 0](https://media.digikey.com/pdf/Data%20Sheets/Nuvoton%20PDFs/NCT6776F%2CD.pdf#page=177) |
| [NCT6779D、NCT679x](https://github.com/torvalds/linux/blob/ec4bfec84a86f7dc056c3d44d7bf27e394e2c2d7/drivers/hwmon/nct6775-core.c#L342-L351) 和 [NCT6701D](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/blob/ba9a4df0d5c0395bc993509d8bfc8520e393c3e2/LibreHardwareMonitorLib/Hardware/Motherboard/Lpc/Nct677X.cs#L206-L249) | `483h` | `487h` | `488h` | [`5Dh` 位 0](https://www.nuvoton.com/resource-files/NCT6796D_Datasheet_V0_6.pdf#page=129) |

若芯片支持 [PCH 数字温度](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/blob/ba9a4df0d5c0395bc993509d8bfc8520e393c3e2/LibreHardwareMonitorLib/Hardware/Motherboard/Lpc/Nct677X.cs#L290-L403)，且 `C29h` 选中来源 19，先取 `676h`，缺测时再取 `401h`。NCT6701D 核对完整来源字节，其他适用型号按低 5 位匹配。未匹配到专用来源时，跳过主板上的芯片组温度。

#### 扩展电压与外接探头

接线表中 `vcore`、`soc`、`vddio` 和 `dram` 按顺序记录输入编号、上拉电阻和接地电阻的相对值。实测电压为输入电压乘以 `1 + 上拉电阻 / 接地电阻`。例如 [ROG CROSSHAIR X870E APEX](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/blob/ba9a4df0d5c0395bc993509d8bfc8520e393c3e2/LibreHardwareMonitorLib/Hardware/Motherboard/SuperIOHardware.cs#L10254-L10276) 的核心与 SoC 电压分别按 15∶136 与 9∶82 换算。一个输入最多分配给一项，模拟电源 AVCC 与模拟待机电源 AVSB 分开标记。

华擎 [X870E Taichi](https://download.asrock.com/Manual/X870E%20Taichi.pdf#page=55)、[X870E Taichi Lite](https://download.asrock.com/Manual/X870E%20Taichi%20Lite.pdf#page=54) 和 [X870E Nova WiFi](https://download.asrock.com/Manual/X870E%20Nova%20WiFi.pdf#page=55) 的三个外接探头按[板型配置](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/blob/ba9a4df0d5c0395bc993509d8bfc8520e393c3e2/LibreHardwareMonitorLib/Hardware/Motherboard/SuperIOHardware.cs#L8930-L8988)和 [Linux 的温度来源与备用输入](https://github.com/torvalds/linux/blob/ec4bfec84a86f7dc056c3d44d7bf27e394e2c2d7/drivers/hwmon/nct6775-core.c#L627-L742)对应 AUXTIN2、AUXTIN3、AUXTIN5。部分华硕主板通过[固件分配的通道](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/pull/1234)读取探头，来源为 `FFh` 时跳过。NCT6701D 的 SPARE 温度另按完整的 8 位来源编号匹配。

服务把新增电压、插座温度、探头温度和第二颗芯片组温度放在可选的 `additionalBoardMetrics` 中。旧客户端继续读取 `boardMetrics`，新客户端合并两组数值并略过未知项目。主板 Vcore 和 CPU 插座温度独立于处理器自身的读数。

#### NCT668x 的 EC 输入

微星 NCT6687D 系列和华擎 NCT6686D 按[板型清单](../../../crates/argus-service/vendor/cpu-layouts/nct668x-boards.json)、芯片 ID 和固件客户 ID 选择接线。清单中的 `LHM`、`nct6687d` 和 `Argus` 分别指对应的上游项目和本仓库，井号后为反馈编号。板型依据包括 [LibreHardwareMonitor 的配置](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/blob/ba9a4df0d5c0395bc993509d8bfc8520e393c3e2/LibreHardwareMonitorLib/Hardware/Motherboard/SuperIOHardware.cs#L424-L829)和 [nct6687d 的主板清单](https://github.com/Fred78290/nct6687d/blob/f18b0044537d6d2bfcf699fadfb8f3a7c1c4bf89/nct6687.c#L483-L560)。

每次采样先核对 [EC 监测来源](https://github.com/torvalds/linux/blob/ec4bfec84a86f7dc056c3d44d7bf27e394e2c2d7/drivers/hwmon/nct6683.c#L1947-L1985)。第 `i` 路的来源取 `0x1A0 + i` 的低 7 位，数值取 `0x100 + 2i` 的大端序字。微星电压用高 12 位表示毫伏，VIN0、VIN1 的分压系数分别为 12、5。VCC、VSB 与 VBAT 使用各自的直接输入。+12 V 和 +5 V 分别接受 8–16 V 和 3.5–6.5 V，排除[分压不匹配](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/issues/861)的异常值。

温度的高字节为带符号的摄氏度，低字节的最高位为半度，换算见 [nct6687d 的采样代码](https://github.com/Fred78290/nct6687d/blob/f18b0044537d6d2bfcf699fadfb8f3a7c1c4bf89/nct6687.c#L877-L917)。微星的主板、供电和芯片组温度分别取第 1、2、3 路，从 0 起算。华擎 B850I Lightning WiFi 的第 2 路按外接温度探头显示。单项来源或数值无效时，其余读数仍可用。

板型表中的 `inputs` 为[额外的 EC 通道接线](../../../crates/argus-service/src/sensors/cpu/board/nct668x/sensors/inputs.rs)。[部分微星 B850 主板](https://github.com/Fred78290/nct6687d/blob/f18b0044537d6d2bfcf699fadfb8f3a7c1c4bf89/nct6687.c#L292-L303)优先核对第 25 和 26 路的 VSB、AVSB。MEG Z690 UNIFY 的第 4、5、6 路依次为插座温度和两路外接探头。MEG X870E GODLIKE 的第 5 路为[第二颗芯片组温度](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/pull/2617)，来源须为 `39h`。

风扇按 EC 硬件编号独立筛选。回放样本来自 [MEG Z690 UNIFY](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/issues/1306)、[MEG X870E GODLIKE X EDITION](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/issues/2418) 和 [B650E GAMING WIFI](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/issues/2668)。后两者的系统风扇使用靠后的硬件通道。

控制器已匹配接线或内部输入，首次读取的风扇启用表为空时，按[启动复查逻辑](../../../crates/argus-service/src/sensors/cpu/board/nct668x/startup.rs)依次等待 30、30、60 秒，在下一次正常采样复核客户 ID 后重读 16 项启用位。只采用读完的整张表，表内已有启用项时停止复查。整个过程沿用已确认的基址和监测模块，主板的其他读数照常采样。

#### 微星部分 NCT6687D 主板的输入差异

[PRO X670-P WIFI](https://github.com/Fred78290/nct6687d/issues/213) 和 [MAG X670E TOMAHAWK WIFI](https://github.com/Fred78290/nct6687d/issues/73) 的 SoC 与 Vcore 分别取输入 18 和 20。CPU 插座温度另取第 4 路，须核对来源 `0Ah`。两款主板均有[六路机箱风扇](https://www.msi.com/Motherboard/MAG-X670E-TOMAHAWK-WIFI/Specification)，[MPG B650I EDGE WIFI](https://www.msi.com/Motherboard/MPG-B650I-EDGE-WIFI/Specification) 只有一路。

[MAG B460M BAZOOKA](https://github.com/Fred78290/nct6687d/blob/f18b0044537d6d2bfcf699fadfb8f3a7c1c4bf89/sensors.d/B460M-7C83.conf) 和 [PRO Z690-A DDR4](https://github.com/Fred78290/nct6687d/blob/f18b0044537d6d2bfcf699fadfb8f3a7c1c4bf89/sensors.d/Z690_PRO_A.conf) 的 Vcore、DRAM 分别取输入 18 和 20，DRAM 读数乘以 2。[MAG Z590 TORPEDO](https://github.com/Fred78290/nct6687d/issues/17) 与 [B560M BOMBER](https://github.com/Fred78290/nct6687d/issues/54) 的 +5 V 按常用分压换算分别得到 6.93 V 和 0 V，跳过这两款主板的该项。

[MPG Z790 CARBON WIFI](https://github.com/Rem0o/FanControl.Releases/issues/4310) 的芯片与[接口数量](https://www.msi.com/Motherboard/MPG-Z790-CARBON-WIFI/Specification)分别核对。[B550 GAMING GEN3 的官方规格](https://www.msi.com/Motherboard/B550-GAMING-GEN3/Specification)标注 NCT6797，避开[错用 NCT6687 布局时的异常读数](https://github.com/Fred78290/nct6687d/issues/97)。

#### 华擎 NCT6683D 和 NCT6686D 的接线

[Z590 Taichi 的两份实机记录](https://github.com/torvalds/linux/commit/c0fa7879c9850bd4597740a79d4fac5ebfcf69cc)确认 NCT6686D 的客户编号为 `1621h`。厂商配置 `Z590TAICHI` 的 EC 输入 10 测量内存电压，每步 16 mV。[主板手册](https://download.asrock.com/Manual/Z590%20Taichi.pdf#page=18)中的机箱风扇 1、2、3 分别位于 EC 第 4、5、2 路。机箱风扇 4 至 6 和 +3.3 V 接在另一颗芯片上，尚待确认芯片型号。

接线表中 `ASRock:` 后为[华擎主板工具 4.1.59](https://download.asrock.com/Utility/MotherboardUtility/MotherboardUtility(v4.1.59).zip) 的配置文件名，按板型顺序排列，省略 `.xml`。只使用硬件监测部分公开的输入位置、分压和接口对应关系。校对时将 `Fan` 的接口名与 `FanReading` 的转速地址相连，再对照主板手册中的接口。风扇地址从 `140h` 开始，间隔两个字节。未确定的接口继续显示通道号。

`asrock` 中的输入编号取 EC 第 1 页的偏移量除以 2。先确认 `vcc` 指向内部 +3.3 V，再读取来源为 VIN0 至 VIN16 的外接电压。每步 16 mV，+5 V 与 +12 V 的倍率按[分压电阻](https://github.com/lm-sensors/lm-sensors/issues/499#issuecomment-2566353850)分别取 5.02 与 12。[B850 Steel Legend WiFi](https://download.asrock.com/Manual/B850%20Steel%20Legend%20WiFi.pdf#page=15) 的这两路分别在输入 5、6，[Z890 Steel Legend WiFi](https://download.asrock.com/Manual/Z890%20Steel%20Legend%20WiFi.pdf#page=15) 则在 6、7。B850I Lightning WiFi 在 VCC 位于输入 24 时沿用原有的 12 位布局。

Linux 的客户 ID 表以外，另有两个编号须同时匹配 NCT6686D 和完整板型。[X670E Steel Legend 的 `1632h`](https://github.com/Fred78290/nct6687d/issues/193#issuecomment-7827627324) 有六路转速。末两路与[社区接线表](https://github.com/lm-sensors/lm-sensors/issues/499#issuecomment-2343149922)顺序有出入，保留编号。[W790 WS R2.0 的 `162Ch`](https://github.com/Fred78290/nct6687d/blob/f18b0044537d6d2bfcf699fadfb8f3a7c1c4bf89/README.md#asrock-w790-ws-r20-nct6686d) 的前四路与[固件对照记录](https://github.com/Fred78290/nct6687d/blob/f18b0044537d6d2bfcf699fadfb8f3a7c1c4bf89/sensors.d/ASRock_W790_WS_R2.conf)相符。其他板型的示例见 [B650I Lightning WiFi](https://github.com/torvalds/linux/commit/ff708b549c4dbecb308fa97e360a8fe0b2f89309) 与 [B850 Steel Legend WiFi](https://github.com/torvalds/linux/commit/854f1f8b42ae8974ac88b066b4a2c00d79721e75)。

#### 华硕主板的 ITE 接线

[华硕接线表](../../../crates/argus-service/src/sensors/cpu/board/wiring/asus_ite.rs)以完整型号和芯片 ID 匹配。IT8655E 与 IT8665E 的 ADC 每步 10.9 mV，IT8625E 每步 11 mV。待机电源和模拟供电按[内部电源分压](https://github.com/frankcrawford/it87/blob/2668ce9cc3f63b970e2348628d037afc0e46e269/it87.c#L7433-L7445)乘以 2。固件关闭的电压输入跳过，服务不写入电池转换触发位。

[TUF B450M-PRO GAMING 的两份寄存器记录](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/issues/614#issuecomment-1007119794)中，`06h` 为 `40h` 时处在第 2 组，厂商 ID 读成 `7Fh`。第 0 组的厂商 ID 为 `90h`，CPU 风扇计数为 `04B7h`，约 559 RPM。回放按两种初始状态分别检查转速、供电和寄存器组恢复。

外接通道依据 [PRIME B350-PLUS 的实测表](https://github.com/frankcrawford/it87/blob/2668ce9cc3f63b970e2348628d037afc0e46e269/Sensors%20configs/ASUS-PRIME-B350-PLUS.conf)和 [LibreHardwareMonitor 的华硕配置](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/blob/ba9a4df0d5c0395bc993509d8bfc8520e393c3e2/LibreHardwareMonitorLib/Hardware/Motherboard/SuperIOHardware.cs#L1407-L1668)。[ROG STRIX B450-F GAMING 的固件对照](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/pull/2567)确认其主板和芯片组温度分别位于 `2Ah` 与 `2Bh`。ROG STRIX X470-I GAMING 的 `2Bh` 接外部探头，ROG ZENITH EXTREME 的同一输入测量 CPU 插座温度。

[PRIME B450-PLUS 的配置注释](https://github.com/frankcrawford/it87/blob/2668ce9cc3f63b970e2348628d037afc0e46e269/Sensors%20configs/ASUS_PRIME_B450-PLUS.conf)确认了风扇 1、2、3、6 的接口名，外接电压和温度顺序尚待核实，保留内部电压及转速。[TUF GAMING B450-PLUS II](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/pull/1677) 的水泵位于第 6 路。PRIME X370-PRO 的第 4 至 6 路分别为 `AIO_PUMP`、`CPU_OPT` 与 `W_PUMP+`。

#### 技嘉主板的 ITE 接线

技嘉主板按 [LibreHardwareMonitor 的接线](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/blob/ba9a4df0d5c0395bc993509d8bfc8520e393c3e2/LibreHardwareMonitorLib/Hardware/Motherboard/SuperIOHardware.cs#L1662-L6550)读取 VIN1、VIN2、VIN3 和 VIN7，分别对应 +3.3 V、+12 V、+5 V 与待机电压。每步为 12 mV，分压系数依次为板型指定值、6、2.5 和 2。IT8689E 和 IT8696E 另取[第 2 组的电压低位](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/blob/ba9a4df0d5c0395bc993509d8bfc8520e393c3e2/LibreHardwareMonitorLib/Hardware/Motherboard/Lpc/IT87XX.cs#L458-L470)，从 `2Dh` 补齐前三项的低两位，每步为 3 mV。该字节读取失败时保留待机电压、温度与转速。

主板温度取第 0 组的 `29h`，供电与芯片组温度按板型取 `2Ah`、`2Dh` 或 `2Eh`。后两路按 [Linux it87 的输入选择位](https://github.com/torvalds/linux/blob/ec4bfec84a86f7dc056c3d44d7bf27e394e2c2d7/drivers/hwmon/it87.c#L3820-L3837)核对 `77h`，排除用作电压输入的通道。Intel 芯片组直接读数有效时覆盖主板提供的同一项。接线表的来源与复核方法见[核对技嘉主板接线](../../development/hardware-support.md#核对技嘉主板接线)。

## 原始表采样

`SmuTableSample {}` 返回尚无布局的 SMU 表，供用户核对后附入[硬件适配报告](../../guide/hardware-support.md)。请求不带参数，只在用户打开报告或单击**重新采样**时发出，授权检查与其他传感器请求相同。

- 仅在没有适用的布局、且表的大小已知时读取。大小来自 `amd-smu-candidates.json`，已有布局但处理器型号不匹配时取自 `amd-smu.json`。大小未知的版本只返回版本号。
- 每次尝试读取 3 帧，间隔 500 ms，每帧最多为首个 4 KiB 页面。读取失败、总线繁忙或全零时记录原因，省略该帧。同一时间只执行一次，两次之间至少间隔 10 秒。
- 以每帧读完的时刻为基准，复用常规读取线程的对照值。采集开始和结束都须在该时刻前后 250 ms 内。等待新值时释放总线锁，沿用读取线程原有的最短间隔。超时保留原始帧，对照值留空。温度沿用上次读数时略去对应的控制温度或整组 CCD 温度。
- 对照值保留核心和 CCD 编号。拓扑映射已核实且本帧每个核心的槽位都已知时，附加对应的 SMU 槽位。常规快照省略该数组。
- 只调用已有的刷新与读取入口，不增加写入操作，不返回物理地址。反馈单项读数时复用客户端已有的数据。

客户端对 `0x00540208` 复用常规采样的供电字段重复检查，命中时保留原表并标注异常，跳过候选布局试算。其他帧的试算结果只写入报告。

未知的 Super I/O 芯片只返回芯片 ID。已识别的 NCT668x 另用现有探测结果区分固件不匹配、未启用风扇输入和读取失败。固件客户编号取自 `602h` 与 `603h`，全零和全一按读取失败处理，其余有效编号在有适配问题时随 `boardEcCustomer` 返回。采样期间每颗芯片独立记录连续读错次数，等待重试的帧不计入。连续两次失败时报告芯片 ID，读取恢复后清除该项。

## 硬件探测的记录

Super I/O 芯片检测、内存条传感器扫描与芯片组温度读取都访问共享的硬件总线，在个别主板上可能使整机卡死。卡死时日志来不及写入磁盘，下次登录后 Argus 自动启动，又会重复同一探测。

每个服务进程首次执行其中一类探测前，服务先把探测名称写入受保护目录的 `sensor-probes.json`（先写入并刷新 `sensor-probes.new`，再替换原文件），写入磁盘后才等待总线锁并访问硬件；写入文件不在持有总线锁时进行。创建、写入或替换失败时，本次不执行该探测：主板 Super I/O 检测与芯片组温度在本服务进程内不再尝试，内存条传感器扫描在下次扫描时重新写入记录后再试，其他传感器照常读取。

3 分钟从取得总线锁、实际开始探测时算起。等待总线锁期间，每次采样重新请求，记录一直保留；不再请求满 3 分钟的记录被清除，之后取得总线锁时须重新写入记录才能探测。探测开始后机器继续运行 3 分钟，或服务正常停止（包括关机），该记录即清除。服务停止时仍在进行的读取不再写入记录，也不再开始新的探测。

服务启动后读到未清除的记录，说明上一个服务进程在探测后不久异常结束。同一版本此后跳过该探测，日志依次记录 `sensor probe preceded an unclean stop` 与 `sensor probe skipped`。`SensorSnapshot` 的回复以 `skippedProbes` 列出被跳过的探测，CPU 与内存详情据此说明原因。等待总线锁期间或探测开始后 3 分钟内断电或系统崩溃，同样会使该探测被跳过。

跳过记录中的 `reason=unclean-stop-protection` 表示上次退出触发了保护，`release` 标明受影响的版本，`retry=next-release` 提示换版本后会重新探测。

更新到其他版本，或卸载后重新安装特权服务，都会重新尝试被跳过的探测。记录无法写入时日志记录 `sensor probe record` 与 `sensor probe not recorded`。
