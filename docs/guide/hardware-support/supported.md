# 支持的硬件

本页按设备类别列出 Argus 已适配的消费级硬件、可读取的内容与例外。未列出的硬件仍显示 Windows 与驱动提供的数据，也可[提交适配数据](../hardware-support.md#提交适配数据)。

## 读取条件

兼容目标为 2010 年后发布的消费级产品。各类设备的读取条件，以及型号未列出时的情况如下：

| 设备 | 读取条件 | 型号未列出时 |
| --- | --- | --- |
| 处理器 | [内核传感器](../settings/kernel-sensors.md) | 占用与频率取自 Windows，没有温度与电压 |
| 主板传感器芯片 | 内核传感器 | 没有主板风扇转速 |
| 内存控制器 | 内核传感器 | 只显示固件提供的内存条参数，没有实时时序 |
| SATA 硬盘 | 特权服务 | 固态硬盘只列出原始 SMART 属性，没有剩余寿命与累计读写 |
| USB 硬盘盒 | 特权服务 | 按标准命令读取，部分硬盘盒没有健康信息 |
| NVMe 硬盘 | Windows 自带的 NVMe 驱动 | 使用标准接口，不区分型号 |
| 显卡 | 显卡驱动 | 显示驱动提供的项目 |

内核传感器支持单插槽 x64 电脑，以及下文列出的双路至强平台。ARM64 电脑使用 Windows 与驱动提供的数据。各项数据的来源与统计方法见[硬件数据的来源与限制](../hardware-data.md)。

## 处理器

处理器按代际选择采集方法，不支持的读数显示“—”。

### Intel 处理器

双路至强 E5-2600 v3、v4 和型号为 55h 的双路至强可扩展处理器（如 Gold 6242R）支持分插槽的封装温度、每核读数及两颗处理器的合计封装功耗。Windows 需提供完整的核心与插槽对应关系。双路模式不采集 Ring、单封装功耗限制、主板和内存传感器。

单插槽支持 Family 6 的 Core、Pentium、Celeron、Atom 与同架构的至强。各项读数的范围如下：

| 读数 | 支持的系列 |
| --- | --- |
| 核心与封装温度、热状态、功耗 | 全部，以处理器提供的计量为准 |
| 请求电压（VID） | 第 2 代 Core 至 Core Ultra 200 系列的已确认型号，不含 Atom |
| Ring 频率与倍频 | 第 4 代 Core 及之后的已确认型号 |
| 性能限制原因 | 第 6 代至第 14 代 Core |

温度取自 DTS 与封装温度，功耗取自 RAPL MSR。Argus 校验温度有效位和温度目标；Atom 部分代际使用不同能量单位。

第 6 代至第 14 代 Core 读取核心性能限制原因寄存器 `0x64F`。Argus 按 Intel SDM 列出的位区分 PL1、PL2、睿频倍率上限、睿频切换衰减、供电温度告警、电流（VR TDC）、平均温度限制、驻留状态调节与其他限制。PL1 与 PL2 取代封装热状态中笼统的功耗限制。其他型号的位定义尚未核实，只显示热状态。

Ring 与图形域的限制原因、硬件核心／封装 C-state 计数器、笔记本 EC 风扇与供电控制器遥测不以估算值代替。

### AMD 早期处理器

支持 Family 10h–16h，包括 Phenom II、Athlon、FX、A 系列及早期 APU。这些处理器使用对应模块的 PCI／SMU 温度接口与 COFVID。旧式 Tctl 按其控制用途标为“控制温度”。

### AMD Ryzen 与 Threadripper

Family 17h–1Ah 均可读取 SMN 温度、每核及封装能量与 APERF／MPERF。功耗上限、供电轨、内存频率等扩展读数来自 SMU 表，仅支持以下系列：

| 系列 | 代号或支持范围 |
| --- | --- |
| Ryzen 2000G、3000G 系列 APU 及同代移动版 | Raven Ridge、Picasso、Dali |
| Ryzen 3000 桌面版、Threadripper 3000 | Matisse、Castle Peak |
| Ryzen 4000 系列 APU 及 5000 系列的部分移动版 | Renoir、Lucienne |
| Ryzen 5000 桌面版、Threadripper PRO 5000 | Vermeer、Chagall |
| Ryzen 5000 系列 APU | Cezanne |
| Ryzen 6000 与 7035 系列移动版 | Rembrandt |
| Ryzen 7000 桌面版 | Raphael，仅部分表版本 |
| Ryzen 7045HX、8040HX 系列移动版 | Dragon Range，部分表版本支持封装读数、每核温度、功耗与 C 状态驻留率 |
| Ryzen 8000G 系列 | Phoenix 桌面版 |
| Ryzen 9000 桌面版，含 Ryzen 9 9950X | Granite Ridge |
| Ryzen AI 300 系列 | Strix Point；Krackan Point 部分表版本支持封装读数、每核温度、功耗与 C 状态驻留率 |
| Ryzen AI 9 HX 470 | 部分固件支持 PPT、TDC、EDC 上限和当前值 |
| Threadripper 7000、9000 系列 | Storm Peak、Shimada Peak |

SMU 表的版本随 BIOS 变化，同一处理器更新 BIOS 后可能使用尚未适配的版本。Argus 按精确版本匹配，未知版本保留 MSR／SMN 基础读数，不套用相邻版本的布局。

以下系列的扩展读数尚未适配：

- Ryzen 1000、2000 桌面版与 Threadripper 1000、2000。
- Ryzen 7040、8040 移动版常见的表版本。
- Ryzen AI Max，以及 Krackan Point 尚未适配的表版本。
- Van Gogh 掌机处理器。

Zen 4／Zen 5 的供电电压取自 SVI3 遥测字段。存在禁用核心的型号（如 6 核或 12 核配置）自动跳过禁用槽位，不将无效槽位计作真实核心读数。精确版本清单与位图实现见[SMU 与主板传感器](../../architecture/privileged-service/sensors.md#smu-与主板传感器)。

海光处理器受 PawnIO 模块限制，温度与电压等读数不可用，原因见[未适配的提示](../hardware-support.md#未适配的提示)。

## 主板传感器芯片

风扇转速按监测芯片适配，电压与温度还须核对主板接线。

### 主板风扇

主板风扇转速取自以下芯片。性能页与监控读数选择器按硬件通道编号显示，已确认接线的通道还会显示接口名。

| 厂商 | 风扇通道 | 芯片 |
| --- | --- | --- |
| Nuvoton | 最多 3 | NCT6102D、NCT6104D、NCT6106D |
| Nuvoton | 最多 4 | NCT6771F、NCT6775F |
| Nuvoton | 最多 5 | NCT6776F |
| Nuvoton | 5 | NCT6779D |
| Nuvoton | 6 | NCT6791D、NCT6792D、NCT6792DA、NCT6793D、NCT6795D、NCT6796D |
| Nuvoton | 7 | NCT6701D、NCT6796DR、NCT6796D-E、NCT6796D-S、NCT6797D、NCT6798D、NCT6799D |
| Nuvoton | 按接线读取 1 至 4 路 | NCT5585D，限已适配的华擎主板 |
| Nuvoton | 最多 16 | NCT6683D、NCT6686D、NCT6687D、NCT6687D-R，限已识别的固件 |
| Nuvoton | 另有 1 路独立计数 | 微星 MEG Z790 GODLIKE MAX 的 NCT6687D，读取 SYS_FAN7 |
| ITE | 2 | IT8631E、IT8638E |
| ITE | 最多 3 | IT8603E、IT8606E、IT8607E、IT8655E、IT8705F、IT8771E、IT8772E |
| ITE | 最多 3 | IT8781F、IT8782F、IT8783E/F、IT8785E、IT8786E |
| ITE | 最多 3 | IT87952E，限技嘉主板的第二颗芯片 |
| ITE | 早期修订版最多 3 路，后期最多 5 路 | IT8712F |
| ITE | 最多 4 | IT8613E，按硬件编号显示第 2 至第 5 路 |
| ITE | 最多 4 | IT8732F |
| ITE | 最多 5 | IT8622E、IT8716F、IT8718F、IT8720F、IT8721F、IT8728F |
| ITE | 最多 6 | IT8620E、IT8625E、IT8628E、IT8665E、IT8686E、IT8688E、IT8689E、IT8696E |
| Fintek | 2 | F81865F |
| Fintek | 3 | F71808E、F71808A、F71858FG、F71858AD、F71862FG、F71869、F71869A／F71811 |
| Fintek | 3 | F71868A／F71878AD、F71889F、F71889ED、F71889AD、F81768D、F81866A、F81966、F81968 |
| Fintek | 4 | F71882FG、F8000 |
| Winbond | 2 | W83627UHG |
| Winbond | 最多 5 | W83627EHF、W83627EHG、W83627DHG、W83627DHG-P、W83667HG、W83667HG-B |

NCT668x 系列按固件启用的通道读取。已识别的固件来自微星、华擎、Intel、AMD 和神达。主板尚未列入接线表时，若固件明确且唯一地标出了 +3.3 V、待机电源、模拟待机电源、CMOS 电池和芯片组温度中的某一项，也可显示该项。

上表中的 NCT610x、NCT677x、NCT679x 和 NCT6701D 在接线表之外也能读取芯片内部的 +3.3 V、待机电压和已启用的电池电压。部分型号另有模拟电源或数字芯片组温度。

接线按完整型号匹配。华硕 ROG STRIX B850-A GAMING WIFI 的风扇 1、2、3、5、7 分别对应 `CHA_FAN1`、`CPU_FAN`、`CHA_FAN2`、`CPU_OPT` 和 `AIO_PUMP`。微星 MEG Z690 UNIFY 的 `SYS_FAN1` 对应风扇 3，B650E GAMING WIFI 使用 NCT6687D-R 固件时则对应风扇 16。

下列华擎主板在两颗监测芯片都通过识别时，还能读取第二颗芯片上的风扇。

| 主板 | 监测芯片 | 两颗芯片的接线示例 |
| --- | --- | --- |
| B550 Taichi | NCT6796D-R、NCT6683D | 第一颗测量电压，第二颗读取两路 CPU 风扇和五路机箱风扇 |
| B650E Taichi、B650E Taichi Lite、X670E Taichi、X670E Taichi Carrara | NCT6796D-S、NCT6686D | CPU 风扇、机箱风扇 4、5、6 |
| X870E Taichi、X870E Taichi Lite | NCT6796D-S、NCT6686D | CPU 风扇、水泵和机箱风扇 3、4 |
| X870E Nova WiFi | NCT6796D-S、NCT5585D | CPU 风扇、供电风扇 |
| Z690 Taichi | NCT6686D、NCT5585D | CPU 风扇、机箱风扇 2、3、4 |
| Z790 Taichi、Z790 Taichi Carrara、Z790 Taichi Lite | NCT6686D、NCT5585D | CPU 风扇、机箱风扇 3、5、6 |
| Z790 Nova WiFi | NCT6796D-E、NCT5585D | CPU 风扇、供电风扇和 MOS 风扇 |

部分技嘉主板除 ITE 主芯片外还有一颗 IT87952E，可读取最多 3 路风扇，从风扇 17 开始编号。例如 X870E AORUS PRO X3D 的 `FAN6_PUMP` 显示为风扇 18。

### 主板电压与温度

下列主板按接线显示电源电压、主板温度、供电温度或芯片组温度。各型号可用的项目不同。可在清单中搜索固件报告的完整型号，同组的 `chip` 须与主板监测芯片一致。

| 厂商 | 部分已适配型号 | 清单 |
| --- | --- | --- |
| 华硕 | PRIME B650-PLUS、ROG STRIX X670E-A／E／F GAMING WIFI、ROG STRIX X870-I GAMING WIFI | [Nuvoton](../../../crates/argus-service/vendor/cpu-layouts/nuvoton-boards.json) |
| 华硕 | PRIME B350-PLUS、TUF B450M-PRO GAMING、PRIME X370-PRO、CROSSHAIR VI HERO、ROG ZENITH EXTREME | [IT8655E、IT8665E](../../../crates/argus-service/src/sensors/cpu/board/wiring/asus_ite.rs) |
| 华硕 | ROG STRIX B450-F GAMING、ROG STRIX X470-I GAMING、TUF X470-PLUS GAMING | [IT8665E](../../../crates/argus-service/src/sensors/cpu/board/wiring/asus_ite.rs) |
| 华硕 | TUF GAMING X670E-PLUS WIFI、P10S-M WS、Pro WS TRX50-SAGE WIFI、Pro WS W890E-SAGE SE | [Nuvoton](../../../crates/argus-service/vendor/cpu-layouts/nuvoton-boards.json) |
| 华擎 | B450 Gaming-ITX/ac、Z390M-ITX/ac、A300M-STX | [NCT6792D 与 NCT6793D](../../../crates/argus-service/vendor/cpu-layouts/nuvoton-boards.json) |
| 华擎 | B760M PG Lightning、B760M PG Riptide 及两款的 WiFi 版 | [NCT6796D 与 NCT6796D-R](../../../crates/argus-service/vendor/cpu-layouts/nuvoton-boards.json) |
| 华擎 | Z590 Taichi 的核心、内存与电源电压、主板与供电温度、六路风扇 | [NCT6686D，固件客户编号 1621h](../../../crates/argus-service/vendor/cpu-layouts/nct668x-boards.json) |
| 微星 | X370 SLI PLUS | [NCT6795D](../../../crates/argus-service/vendor/cpu-layouts/nuvoton-boards.json) |
| 华硕 | TUF GAMING B450-PLUS II、PRIME B450-PLUS（内部电压和风扇） | [IT8665E](../../../crates/argus-service/src/sensors/cpu/board/wiring/asus_ite.rs) |
| 华硕 | PRIME X870-P WIFI、PRIME Z890-P WIFI、B850M AYW GAMING WIFI、ROG CROSSHAIR X870E DARK HERO | [NCT6701D 的 3.3 V、待机电压、电池电压与主板温度](../../../crates/argus-service/vendor/cpu-layouts/nuvoton-boards.json) |
| 微星 | B450M MORTAR、B450-A PRO、Z270 PC MATE、X570-A PRO、MEG X570 ACE 和 UNIFY | [Nuvoton](../../../crates/argus-service/vendor/cpu-layouts/nuvoton-boards.json) |
| 微星 | PRO X670-P WIFI、MAG X670E TOMAHAWK WIFI、MAG B460M BAZOOKA、MPG Z790 CARBON WIFI | [NCT6687D 系列](../../../crates/argus-service/vendor/cpu-layouts/nct668x-boards.json) |
| 微星 | Z77 MPower、Z77A-GD55／GD65／GD80、Z68A-GD80、P67A-GD80 | [Fintek F71889AD](../../../crates/argus-service/src/sensors/cpu/board/fintek.rs) |
| 华硕、微星、华擎 | P5B-E、P5E3、P6T、P6X58D-E、945P Neo2-F、975X Platinum、880GMH/USB3、G41C-GS | [Winbond](../../../crates/argus-service/src/sensors/cpu/board/winbond/wiring.rs) |
| 华硕、华擎 | M2N-SLI DELUXE、M3A78-CM、M4A79XTD EVO、M5A97、M5A97 PRO、P55 Deluxe | [ITE IT87 系列](../../../crates/argus-service/src/sensors/cpu/board/ite/it87/wiring.rs) |
| 微星 | MAG B550M／B650M MORTAR、B650E GAMING WIFI、MEG Z690 UNIFY、MEG X870E GODLIKE | [NCT6687D 系列](../../../crates/argus-service/vendor/cpu-layouts/nct668x-boards.json) |
| 华擎 | B450M Pro4、B550 Steel Legend、B650M-HDV/M.2、X870E Taichi 和 X870E Nova WiFi | [Nuvoton](../../../crates/argus-service/vendor/cpu-layouts/nuvoton-boards.json) |
| 华擎 | A620M Pro RS、B650M Pro RS WiFi、B850M Riptide WiFi、X670E Pro RS、X870 Pro RS | [NCT6796D-S](../../../crates/argus-service/vendor/cpu-layouts/nuvoton-boards.json) |
| 华擎 | X570 Taichi、Z690 Steel Legend、Z790 Pro RS、Z790 Pro RS WiFi | [Nuvoton](../../../crates/argus-service/vendor/cpu-layouts/nuvoton-boards.json) |
| 华擎 | B760M Pro RS 与 Pro RS/D4、Z790I Lightning WiFi、Z790 LiveMixer、B860 Pro RS | [NCT6796D 系列](../../../crates/argus-service/vendor/cpu-layouts/nuvoton-boards.json) |
| 华擎 | B760M-ITX/D4 WiFi、Z790M-ITX WiFi、B860I WiFi、B860M-H2 | [NCT5585D](../../../crates/argus-service/vendor/cpu-layouts/nuvoton-boards.json) |
| 华擎（AMD） | B650I 与 B850I Lightning WiFi、X670E Steel Legend、X870 Riptide WiFi、X870E Taichi | [NCT6686D](../../../crates/argus-service/vendor/cpu-layouts/nct668x-boards.json) |
| 华擎（Intel） | W790 WS R2.0、Z790 PG-ITX/TB4、Z790 Taichi、B860 Steel Legend WiFi、Z890 Nova WiFi | [NCT6686D](../../../crates/argus-service/vendor/cpu-layouts/nct668x-boards.json) |
| 技嘉（AMD） | B450M S2H、B550M AORUS ELITE、B650 EAGLE AX、X870 AORUS ELITE WIFI7 | [ITE](../../../crates/argus-service/vendor/cpu-layouts/gigabyte-ite.json) |
| 技嘉（AMD） | X870E AORUS PRO X3D | IT8696E 的通道 1 至 5 分别显示 CPU_FAN、SYS_FAN1、SYS_FAN2、SYS_FAN3、CPU_OPT |
| 技嘉（Intel） | B760M D DDR4、Z790 GAMING X AX | [ITE](../../../crates/argus-service/vendor/cpu-layouts/gigabyte-ite.json) |

微星 NCT6687D 系列和华擎 NCT6686D 还须匹配固件客户 ID 及输入来源。微星 NCT6687D 系列按含 `MS-` 编号的完整型号匹配。Intel 平台另支持直接读取芯片组温度。读数的含义见[主板传感器](../hardware-data.md#主板传感器)。

部分型号还可显示 Vcore、CPU SoC、CPU VDDIO、DRAM、AVSB 和 CPU 插座温度。华擎 X870E Taichi、X870E Taichi Lite、X870E Nova WiFi、Z890 Taichi、Z890 Taichi Lite、Z890 Taichi AQUA 与 Z890 Nova WiFi 支持三路外接温度探头。微星 MEG Z690 UNIFY 支持两路外接温度探头，MEG X870E GODLIKE 系列还可显示第二颗芯片组的温度。

笔记本的风扇由嵌入式控制器管理，不在适配范围内。即使系统未检测到电池，Notebook N960Kx 的 IT5570 和华硕 FA706IU 的 IT8987 也不会触发台式机主板风扇的适配提示。

## 内存控制器

实时内存时序取自内存控制器，支持以下处理器与内存类型的组合：

| 处理器 | 内存类型 |
| --- | --- |
| Intel 第 2 代至第 5 代 Core | DDR3 |
| Intel 第 6 代至第 9 代 Core、第 10 代 Core（Comet Lake） | DDR3、DDR4 |
| Intel Core 移动版 Kaby Lake-U（如 i7-8550U）、Comet Lake-U（如 i7-10710U） | LPDDR3 |
| Intel 第 10 代 Core 移动版中的 Ice Lake（如 i5-1035G1、i7-1065G7） | DDR4、LPDDR4 |
| Intel 第 11 代 Core | DDR4；Tiger Lake 另支持 LPDDR4 |
| Intel 第 12 代至第 14 代 Core | DDR4、DDR5、LPDDR4、LPDDR5 |
| Intel Core Ultra 100、200 系列 | DDR5、LPDDR5 |
| AMD Ryzen 1000 至 5000 系列 | DDR4 |
| AMD Ryzen 6000 至 9000 系列、Ryzen AI 300 系列 | DDR5 |
| AMD Ryzen 7 6800HS、Ryzen 7 7840HS、Ryzen 7 H 260、Ryzen AI 9 HX 370、Ryzen AI Max+ 395 同型号的控制器 | LPDDR5 |

Intel Core Ultra 300 系列、Intel HEDT（如 X99、X299）与服务器平台、Threadripper 3000 及之后的型号，以及表外的 AMD LPDDR 组合尚未适配。寄存器布局与依据见[内存控制器](../../architecture/core/hardware.md#内存控制器)。

内存温度支持装有温度传感器的 DDR4 和 DDR5 DIMM、SODIMM。DDR5 还支持带 SPD5118 温度传感器的 CUDIMM、CSODIMM 和 CAMM。板载内存、Intel 服务器与 HEDT 平台不提供内存温度，原因见[内存条参数](../hardware-data.md#内存条参数)。

固件信息还可识别 SDRAM、RDRAM、DDR、DDR2、DDR2 FB-DIMM、FBD2、HBM、HBM2、HBM3 和 MRDIMM。时序与温度的支持范围见上表和上文。

## 硬盘

NVMe 硬盘使用标准接口，不需要按型号适配。SATA 硬盘与 USB 硬盘盒按型号识别。

### SATA 固态硬盘

以下型号通过 ATA SMART 解析剩余寿命、累计读写与通电统计。通过 USB 或 RAID 连接时，需要设备透传硬盘的型号、固件和 SMART 属性。

| 品牌 | 支持的系列 |
| --- | --- |
| 三星 | 750、830 至 870 系列、883 DCT、PM863、PM883、PM893、SM863、SM883、PM851a mSATA 1 TB 及部分 OEM 型号 |
| Crucial | MX100、MX200、MX300、MX500；BX100、BX200、BX300、BX500；M500、M550 |
| 美光 | M500、M600、1100、1300、5100、5200、5210、5300、5400 |
| Intel／Solidigm | X25-M、320、330、335、510、520、525、530、535、545s、730；DC S3500 至 S4620、SSDSC2BF180A4H |
| 金士顿 | A400、KC310、KC400、KC600、UV400、UV500、DC500、HyperX Savage |
| 西部数据 | WD Blue、Green、Red 的 SATA 型号 |
| 闪迪 | Ultra Plus 128 GB、Ultra II、Ultra 3D、SD7TN6S256G1001 |
| 闪迪 SSD PLUS | 240 GB 的部分版本、1000 GB（固件 `UH4400RL`） |
| 闪迪 CloudSpeed Gen II | SDLF1CRR-019T-1HA1，固件和 SMART 属性须相符 |
| 希捷 | BarraCuda SSD、IronWolf 110、IronWolf 125 与 IronWolf Pro 125 |
| 东芝／铠侠 | TR150、TR200、TL100、EXCERIA SATA；THNSNC、THNSNJ、THNSNK、KSG60、HK4R THNSN8960PCSE |
| SK hynix | Gold S31、SC311、SC313、SC401 |
| 浦科特 | M3、M5、M6、M7V、M8V、S2G |
| 威刚 | SP550、SP580（固件 `XA003R17`）、SP900（固件 `5.0.7b`）、SU630、SU635、SU650、SU655、SU800、SU900 |
| 致态 | SC001 Active、SC001 XT |
| Lexar | NS100、NQ100 |
| PNY | CS900、CS1311、CS2211、Elite 移动固态硬盘 |
| Patriot | Blast、Blaze、Burst、Burst Elite、Flare、Ignite |
| Goodram | CX400、Iridium Pro、IRDM |
| 惠普 | S600、S650 1920GB（固件 `W0419B0`）、S700 |
| HPE | MK0800GCTZB 800 GB、VK0480GDJXV 480 GB、VK1920GFLKL 1.92 TB（固件 `HPG0`） |
| 海康威视 | E100、E200PRO/PLP 1 TB（固件 `A10XEK15`） |
| 金泰克 | tigo SSD 120GB |
| 长城 | GW500 240GB（固件 `HP3C09B3`）、T30 512GB（固件 `HP3C09B8`） |
| 群联 | Phison SSO512GTLC9-SBC-4、Phison SATA SSD（固件 `SBFMB1.2`） |
| 影驰 | GALAX KA1D1024A（固件 `SBFM61.3`） |
| 十铨 | TEAM T253X6002T |
| 朗科 | Netac SSD 256GB（固件 `U0430A0`）、Netac SSD 512GB（固件 `HCS2426H`） |
| 梵想 | S101、S100Pro 1 TB、USB 移动固态硬盘 FF952 512 GB（固件 `X0329B00`） |
| 联想 | Lenovo PSSD（固件 `VE1R910F`） |
| 宏碁 | RE100 512 GB（固件 `SN21803`） |
| 金百达 | KINGBANK KP330（固件 `X0806A0`） |
| 台电 | Teclast 512GB SSD（固件 `HT3414B2`） |
| 七彩虹 | SL500 512GB（固件 `HP5A21A7`） |
| faspeed | K5-240G（固件 `02000007`） |
| CF500 | CF500 256GB TLC（固件 `VG110018`） |
| Q600S | Q600S 512GB（固件 `X0122A0`） |
| ROMSIA | A400128G |
| SCCTS | SCCTS-602-128G SSD（固件 `V4.7`） |
| 通用型号 | 部分标为“SSD 1TB”“M.2 SSD 1TB”或“SATA SSD”的慧荣主控硬盘 |
| 其他品牌 | 宏碁 SA100、微星 S270、Verbatim Vi550 与 Vi560、Corsair Force LE 等 |

同一型号可能先后使用不同主控。威刚、惠普、海康威视、致态、Lexar、PNY、Patriot、Goodram、“其他品牌”中的型号，以及 Crucial BX100 与 BX200，另须 SMART 属性或固件版本相符，不符时仍按未适配处理。

PM851a mSATA 还需提供寿命和累计读写属性。闪迪 Ultra Plus、SSD PLUS、SD7TN6S256G1001，梵想 S100Pro、FF952 与上述通用型号须同时匹配固件版本与 SMART 属性。表中 HPE、金泰克、长城、群联、影驰、十铨、朗科，以及从联想到 SCCTS 各行的型号也须如此。经 USB 连接时，以硬盘报告的 ATA 型号为准。

闪迪 SSD PLUS 240 GB、1000 GB 和 Ultra Plus 128 GB 的部分固件还可在 SMART 属性表中查看擦除次数、坏块数、编程与擦除失败次数、NAND 写入量等名称。属性表保留设备返回的原始值。

部分型号缺少个别读数：

- **SK hynix**：不提供累计读写。
- **HPE MK0800GCTZB、VK0480GDJXV** 的 SMART 属性提供剩余寿命、温度和通电时间。**Phison SSO512GTLC9-SBC-4、Phison SATA SSD** 的 SMART 属性提供累计写入。使用 Windows 自带的 `storahci` 驱动直连、逻辑扇区为 512 字节时，打开磁盘详情还会从设备统计补读缺少的主机累计读写量。设备未提供有效计数时相应项目留空。
- **致态 SC001 XT 2 TB**：部分固件提供剩余寿命、温度和通电统计，累计读写可在 SMART 属性表中查看原始值。
- **Lexar NS100**、**Teclast 512GB SSD**、**七彩虹 SL500 512GB**、**faspeed K5-240G**、**SCCTS-602-128G SSD**：不提供剩余寿命。
- **固件以 `S9` 开头的群联主控型号**：不提供累计读写。

各型号的主控、单位与依据见[ATA 健康数据](../../architecture/core/disk-details.md#ata-健康数据)。

### 机械硬盘

以下系列显示通电、启停、磁头加载、扇区异常与接口 CRC 计数：

| 品牌 | 支持的系列 |
| --- | --- |
| 希捷 | ST 开头的 BarraCuda、IronWolf、Exos、Laptop Thin（ST…LT）等系列，另显示读写总量 |
| 西部数据／HGST | WD 开头的各系列、Ultrastar、日立 Deskstar 与 Travelstar |
| 东芝 | DT、HDW、MD、MG、MK、MQ 等系列 |
| 早期品牌 | 三星 SpinPoint、Maxtor、富士通的部分型号 |

其他系列的机械硬盘只显示重映射、待映射与离线不可校正扇区，存在此类扇区时健康状态同样为“注意”。

### USB 硬盘盒

装有 NVMe 硬盘的 USB 硬盘盒与移动固态硬盘，经桥接芯片的专用命令读取健康信息。支持的芯片与产品如下：

| 桥接芯片 | 采用该芯片的已适配产品 |
| --- | --- |
| Realtek RTL9210、RTL9211、RTL9220 | Lexar E300、创见 TS-CM10G、闪极 SHARGE Disk，以及 Netac、Sabrent 的部分硬盘盒 |
| JMicron JMS581、JMS583 | 铠侠 EXCERIA PLUS、Lexar 的部分移动固态硬盘 |
| ASMedia ASM2362、ASM2364、ASM2464PD | 三星 T7、T7 Shield、T9，Crucial X9 Pro、X10，闪迪的部分移动固态硬盘 |

采用 ASMedia 芯片的产品还包括西部数据 Elements SE、希捷 FireCuda Gaming SSD、华硕 ROG Strix Arion、OWC Express 1M2、StarTech 硬盘盒与 Buffalo SSD-PSTA/N。

JMS583 的部分版本号同时用于 USB 转 SATA 的转接器，只有确认用于 NVMe 的版本使用专用命令。装有 SATA 硬盘的硬盘盒使用标准的 SAT 命令，多数不需要按型号适配。型号表与匹配规则见[USB 桥接](../../architecture/core/disk-details.md#usb-桥接)。

## 显卡

显卡的遥测由驱动提供，Argus 不按型号限制，驱动不提供的项目显示“—”。

### NVIDIA 显卡

NVIDIA 显卡使用驱动自带的 NVML，读取温度、频率、板卡功耗、功耗限制与频率策略等。NVML 不提供电压。部分早期型号的驱动不向 Windows 报告温度，此时依次改用 NVML 与同一驱动的 NVAPI 读取。

### AMD 显卡

AMD 显卡使用 ADL2 PMLog。独显可用 Overdrive 6 补充芯片功耗，核显采用 PMLog 的图形核心读数。温度、频率与电压可由 Overdrive 5 补充。更早驱动或不提供这些接口的型号保留 D3DKMT 数据。

### Intel 显卡

Intel HD、UHD、Iris 与 Arc 以 D3DKMT 为基础；支持 IGCL 的设备按各字段的支持标记补充温度、频率、电压与功耗。IGCL 不支持第 10 代 Core。

温度等 IGCL 遥测不要求存在电源域，多个未标明范围的电源域不求和。未开放的字段保持不可用，不以 CPU 温度或封装功耗代替核显数据。

核显与 CPU 核心同在处理器封装内，IGCL 报告的 GPU 芯片能量包含 CPU 核心在内的整个封装（第 13 代 Core 上与 RAPL 封装读数一致），电源域也未标明范围，因此核显不采用 IGCL 功耗。单插槽 Intel 处理器的核显功耗取自 RAPL PP1：开启内核传感器时优先直接读取，否则使用 Windows 能量计量；两者均不可用时缺测。

### 第 10 代 Core 的核显

单插槽第 10 代 Intel Core（Comet Lake S/H，如 UHD 630）开启内核传感器后，通过 IntelMCHBAR 模块读取 GT 温度、频率、请求电压 VID、GT／媒体活动率与性能限制状态。核显功耗按 RAPL PP1 显示，缺失时回退 Windows 计数器。

RC6 休眠或切片关闭时，当前频率可显示为有效的 0 MHz；最低／最高工作频率为硬件能力范围，共享内存频率对应 DDR 传输率约两倍。寄存器定义与换算细节见[Comet Lake 核显的寄存器](../../architecture/privileged-service/sensors.md#comet-lake-核显的寄存器)。

第 10 代 Core 移动版中的 Ice Lake（如 i7-1065G7 的 Iris Plus）开启内核传感器后，同样显示 GT 温度、当前频率与最低／最高工作频率。Intel 未公开其余寄存器在该平台上的含义，因此不显示请求电压、共享内存频率、活动率与性能限制状态，见 [Ice Lake 核显的寄存器](../../architecture/privileged-service/sensors.md#ice-lake-核显的寄存器)。
