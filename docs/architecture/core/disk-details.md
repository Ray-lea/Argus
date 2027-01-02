# 磁盘详情接口

本页说明磁盘详情接口的各文件职责、调用流程与返回项，NVMe、ATA、SCSI 与 USB 桥接查询，健康状态的判定，以及 ATA 健康数据的已适配型号、计数单位与映射依据。

磁盘详情是按物理磁盘编号的单次只读查询，只由前端明确请求触发，结果与周期采样分离。磁盘温度和活动率另由周期采样维护。

本地读取基本身份、扇区、TRIM、NVMe 控制器身份与健康日志、PCIe 链路和 Windows 故障预测。现有的特权服务补充 ATA／SAT 身份、SMART 属性、SCSI 健康日志，以及经 USB 桥接读取的 NVMe 身份与健康日志。

## 各文件的职责

`hardware/disk_details.rs` 与 `hardware/disk_details/` 下各文件的职责如下：

| 文件 | 职责 |
| --- | --- |
| `disk_details.rs` | 返回结构与查询入口：`query` 只做本地读取，`query_privileged` 另加特权服务的固定查询 |
| `io.rs` | 以零访问权限句柄执行本地查询：存储属性、NVMe 协议查询与 PCIe 链路；`HealthLog` 供周期采样改读健康日志温度（见[磁盘的计数与温度](hardware.md#磁盘的计数与温度)） |
| `nvme.rs` | 解析 NVMe Identify Controller 与健康日志（02h） |
| `pcie.rs` | 按物理磁盘编号定位 PnP 设备节点，供 `io.rs` [补全磁盘型号](hardware.md#磁盘发现与型号补全)、查找控制器驱动及读取 PCIe 链路属性（不读取 PCI 寄存器） |
| `legacy.rs` | 固定的只读健康查询：Windows 故障预测，以及 ATA、SAT 与 SCSI 命令；按 USB 设备的型号表安排 USB 桥接查询的顺序 |
| `usb.rs` | 从 PnP 设备树找到磁盘所在的 USB 设备：集线器端口协商的速率，以及硬件 ID 中的厂商、产品与版本号 |
| `usb_bridge.rs` | USB 桥接的型号表、Realtek／JMicron／ASMedia 专用命令的构造与应答校验，以及每次连接的读取结果记录，见 [USB 桥接](#usb-桥接) |
| `ata.rs` | 解析 ATA IDENTIFY 与 SMART 扇区，厂商的原始字节按原样保留 |
| `scsi.rs` | 解析有长度限制的 SCSI INQUIRY 与 LOG SENSE 应答 |
| `ata_health.rs`、`ata_health/` | 共用解码器汇总 SMART 属性，`ssd.rs` 选择固态硬盘布局，`hdd.rs` 处理机械硬盘，见 [ATA 健康数据](#ata-健康数据) |

## 调用流程

宿主命令 `AppCommand::DiskDetails { index }` 调用 `commands::disk_details(index)`，在磁盘读取标记保护下执行 `argus_service::disk_details(index)`。它按 `PhysicalDrive` 编号返回 `DiskDetails`；上次会话在读取后异常结束时不再自动读取，见[原生宿主](../host.md)。

读取先以本地零访问权限句柄调用 `hardware::disk_details::query(index)`。ATA、SATA、USB、SCSI、SAS、RAID 设备再通过已运行的特权服务补充读取。每次请求读取一份新的 SMART 数据，完成后关闭句柄。

设备以零访问权限打开，通过 Windows 存储属性查询读取。PCIe 参数通过匹配物理磁盘编号的 PnP 设备树取得，只采用最近 PCI 控制器节点的属性。查询使用系统现有的权限，设备或驱动拒绝时返回对应的状态。

经 Thunderbolt 或 USB4 连接的 NVMe 控制器由 PCI 总线驱动的 `DEVPKEY_PciDevice_IsTunneledDevice` 属性识别，Intel Thunderbolt 驱动与 Windows USB4 连接管理器下均会设置。缺少此属性时，沿设备树向上查找：PCIe 交换机的其他下游端口挂有 Thunderbolt 或 USB4 主机接口时，视为经隧道连接；根端口不参与判断。主机接口按驱动服务 `nhi`、`TbtBusDrv`、`Usb4HostRouter` 或类代码 `0C0340` 识别。

USB 链路先查端口的连接信息与 SuperSpeed、SuperSpeedPlus 标志。以 SuperSpeedPlus 运行时再查 `IOCTL_USB_GET_NODE_CONNECTION_SUPERSPEEDPLUS_INFORMATION`，取收发两个方向中较低的每通道速率与通道数。

## 返回项

`DiskDetails` 的返回项如下：

| 返回项 | 内容与单位 |
| --- | --- |
| `identity`、`capacityBytes`、`volumes` | 型号、固件、序列号、总线与原始总线编号、可移动标记、字节容量和盘符 |
| `solidState`、`logicalSectorBytes`、`physicalSectorBytes`、`trimEnabled` | 介质类型、逻辑／物理扇区字节数、Windows 存储栈的 TRIM 支持 |
| `pcieLink` | 当前与控制器最大链路的 PCIe 代数、通道数；缺失的部分为 `null`，最大值取控制器端点能力；`tunneled` 表示经 Thunderbolt／USB4 隧道连接 |
| `usbLink` | USB 磁盘与集线器端口协商的速率，设备是否支持 SuperSpeed 与 SuperSpeedPlus；SuperSpeedPlus 链路另有每通道速率与通道数 |
| `usbDevice` | USB 磁盘所在 USB 设备的厂商 ID、产品 ID 与版本号（bcdDevice），用于选择桥接命令 |
| `nvmeIdentity` | NVMe 版本、固件与身份、易失性写入缓存能力、Dataset Management 能力、告警／严重温度阈值 |
| `nvmeHealth` | NVMe 健康日志的读数，字段见表后 |
| `ataIdentity` | ATA IDENTIFY 的身份读数，字段见表后 |
| `scsiIdentity` | SCSI VPD 80h 单元序列号 |
| `smartHealth` | Windows／ATA／SAT／SCSI 来源、设备故障预测、ATA 当前值／最差值／阈值／六字节原始值、SCSI 温度与错误计数 |
| `viaService` | 是否经特权服务补充 |
| `ataHealth` | 已适配 ATA/SATA 设备的健康读数，字段见表后 |
| `queriedAt` | 请求开始时的 Unix 毫秒时间戳 |
| `queries` | 各查询的 `ready`、`unsupported`、`accessDenied`、`unavailable`、`invalidData` 状态及原始 Win32 错误码 |

字段较多的三项如下：

- `nvmeHealth`：严重警告原始位、可用备用空间及阈值、已用寿命百分比、剩余寿命估计、累计读写量与命令数、忙碌分钟、通电次数与小时、不安全关机、介质错误、错误日志条数、超温分钟与八个温度传感器。NVMe 1.3 及以上另有热管理转换次数和持续秒数。
- `ataIdentity`：ATA 厂商型号、序列号、固件、SMART 支持与启用状态、设备报告的转速及介质类型、ATA 标准、SATA 当前与最高速率、PATA 当前与最高 UDMA 模式、写入缓存和 NCQ 支持。
- `ataHealth`：已适配 ATA/SATA 设备的温度与运行计数；SSD 的剩余寿命、累计读写、异常断电、不可校正错误及可用备用空间；HDD 的启停、磁头加载、重映射／待映射／离线不可校正扇区与接口 CRC 计数。同时返回介质类别和读数对应的原始属性编号。这些读数从现有属性派生，无额外设备查询。

界面依次优先使用 NVMe、ATA、SCSI 身份，再回退至通用存储描述符；保留厂商 SN 中合法的前导零。序列号只进入显式请求的详情结果，不写入诊断日志或周期快照。

## NVMe 查询

NVMe 使用标准 Identify Controller 和健康日志，覆盖开放该接口的各厂商设备。查询成功后跳过 ATA/SCSI 健康补充。

查询的范围按设备区分：

- 原生 NVMe（控制器驱动为 `stornvme`）优先采用控制器级属性，失败或数据无效时回退至设备级属性。
- USB 存储驱动之上以 SCSI／USB 总线呈现且未确认为机械盘的设备，以及未知总线的已确认 SSD，仅尝试设备级属性，以保持查询对应当前物理磁盘。
- 其他存储驱动之上的磁盘不发送 NVMe 协议查询，依据见[存储驱动的限定](hardware.md#存储驱动的限定)。

返回的 `scope` 为 `controller` 或 `device`，经 USB 桥接读取时为 `bridge`；同一控制器的多个命名空间可能共享计数。

128 位累计计数序列化为十进制字符串，保留全部精度。NVMe 读写数据单位按每单位 512,000 字节换算，原始计数同时返回；乘法溢出时换算值为 `null`。温度保留开尔文原值并提供摄氏度值，未报告的传感器保留槽位。

寿命估计取 `max(0, 100 - percentageUsed)`，与严重警告无关。严重警告以原始字节返回（`criticalWarning`），保留较新修订定义的位。界面逐位列出已置位的警告，尚未定义的位显示为“其他严重警告”，与寿命估计分开显示。

接口依据见 [Windows NVMe 查询](https://learn.microsoft.com/en-us/windows/win32/fileio/working-with-nvme-devices)、[NVMe 健康日志字段](https://learn.microsoft.com/en-us/windows/win32/api/nvme/ns-nvme-nvme_health_info_log)与 [NVMe 控制器身份](https://learn.microsoft.com/en-us/windows/win32/api/nvme/ns-nvme-nvme_identify_controller_data)。

## ATA 与 SCSI 查询

普通权限下先查询 `IOCTL_STORAGE_PREDICT_FAILURE`；仅 ATA／SATA 总线的有效 SMART 扇区按 ATA 布局解析。

特权服务经 ATA 透传或 SAT 16／12 字节命令执行 ATA IDENTIFY 和 SMART READ DATA／READ THRESHOLDS／RETURN STATUS。部分直连 SATA 固态硬盘另用 READ LOG EXT 补读[ATA 设备统计](#ata-设备统计)。ATA 身份查询未成功时，尝试 SCSI VPD 80h、LOG SENSE 2Fh／0Dh／03h／02h。

SAT 命令中只有 SMART RETURN STATUS 要求设备回传 ATA 寄存器（CK_COND），回传的寄存器从描述符格式或固定格式的感测数据中读取。

读取数据的命令不设此位，与 smartmontools、CrystalDiskInfo 一致。若设置此位，成功的命令也以 CHECK CONDITION 结束，USB 桥接设备与存储驱动可能因此丢失数据或感测数据。

每条透传命令超时为 2 秒，20 秒预算用尽后停止发起后续命令。服务内仅允许一个磁盘详情查询执行。查询不启用 SMART、不触发自检、不写入存储介质、不更改设备设置；唯一向设备发送数据的命令是 JMicron 桥接的命令块，见 [USB 桥接](#usb-桥接)。

ATA IDENTIFY 另解析 ATA 标准、SATA 当前与最高速率、写入缓存和 NCQ 支持；旧服务未提供的新身份字段保持未知。

ATA 扇区校验长度、校验和及重复属性编号，阈值按属性编号关联，原始属性按字节保留。SCSI 页面校验页号、参数长度和重复编号，保留 ASC／ASCQ。

SCSI 当前温度优先取 0Dh 页，缺失时取 2Fh 页。[报告 989](https://github.com/Ray-lea/Argus/issues/989) 中，Intel VMD 驱动 `iaStorVD` 将两块 NVMe 硬盘呈现为 RAID 设备，SCSI 温度均为 1 °C，同机 NVMe 健康日志分别为 53 °C 和 35 °C。对这一驱动、总线及完整型号 `NVMe WDC PC SN530 SDBPNPZ-512G-1114` 或 `NVMe SAMSUNG MZVLW256HEHP-000L2` 的组合，逐页跳过 1 °C。旧服务已合并两页时也检查返回的当前温度。温度上限、健康状态和错误计数仍按原值处理。

## USB 桥接

USB 硬盘盒中的 NVMe 硬盘经 USB→PCIe 桥接芯片连接。Windows 的 USB 存储驱动（`UASPStor`、`USBSTOR`）对 NVMe 协议查询与故障预测返回 `ERROR_INVALID_FUNCTION`，SAT 命令也只对 USB→SATA 桥接有效。`usb_bridge.rs` 改用桥接芯片的专用 SCSI 命令，只发送 Identify Controller（CNS 1，4096 字节）与健康日志 02h（512 字节）两条 NVMe 管理命令，布局与 [smartmontools 的实现](https://github.com/smartmontools/smartmontools/blob/main/lib/scsinvme.cpp)一致：

| 桥接 | 命令 | 数据方向 |
| --- | --- | --- |
| Realtek RTL92xx | 16 字节 CDB `E4h`，携带传输长度、操作码与 CDW10 低字节 | 读入 |
| ASMedia ASM236x／2464 | 16 字节 CDB `E6h`，携带操作码与 CDW10 | 读入 |
| JMicron JMS58x | 12 字节 CDB `A1h` 分三段：送出带 `NVME` 签名的 512 字节命令块，读入数据，读回 512 字节应答并核对签名与 NVMe 状态 | 第一段送出，其余读入 |

命令块由桥接芯片接收并转换为 NVMe 命令，不写入存储介质。JMicron 的三段命令期间持有全局互斥量 `Global\Access_JMicron_SMART`，与 CrystalDiskInfo、SIV 等工具共用，避免两个程序的命令交错；2 秒内取不到时放弃这次读取。

健康日志限定 512 字节：JMicron 桥接读更长的日志会复位，Realtek 桥接会返回上一条命令的残留数据。Identify 的型号为空、日志全为 0 或全为 FFh 时视为无效。结果写入 `nvmeIdentity`、`nvmeHealth`，`scope` 为 `bridge`，查询状态记为 `usbBridgeIdentity`、`usbBridgeHealth`。

### 型号表

命令只发给型号表中的 USB 设备，按硬件 ID 中的厂商 ID、产品 ID 与版本号匹配，第一条匹配的规则生效。同一 opcode 在不同芯片上含义不同，逐个试探会造成以下后果（见 smartmontools 的 [drivedb.h](https://github.com/smartmontools/smartmontools/blob/main/drivedb/drivedb.h)）：

- JMS583 的默认 ID 也用于 USB→SATA 转接器。JMicron 命令的 `A1h` 是 SAT ATA PASS-THROUGH(12)，发给这类转接器会成为 ATA 硬件复位；USB→mSATA 转接器则挂起至超时。因此 `152d:0583`、`152d:a583` 只在版本号为已知 NVMe 桥接时使用 JMicron 命令。
- 三星 SD 读卡器与 T9 移动固态硬盘共用 `04e8:61fd`，读卡器收到 ASMedia 命令后断开。版本号 `0005` 的设备不发送任何透传命令。
- JMS581 `152d:0581` 先发 NVMe 命令可能挂起至超时，因此先用 SAT；RTL9211／9220 与 JMS581 的 `a581`／`b581` 既可接 NVMe 也可接 SATA，先用桥接命令，被拒绝后改用 SAT。

型号表以外的 USB 设备只发送 SAT 与 SCSI 命令，与此前相同。这类设备不是可移动介质，并明确拒绝 ATA 身份查询且没有其他健康信息时，标为尚未适配的桥接芯片。查询被拒绝访问、超时或未发送时不作判断。

### 失败记录

特权服务在内存中按 USB 设备实例与最近一次接入时间记录每次连接的结果，重新插拔后重新开始：

- **拒绝**：桥接或硬盘拒绝命令后，本次连接不再发送桥接命令，有 SAT 备选的设备改用 SAT。
- **超时**：命令超时或耗时 2 秒以上时，30 分钟内不再发送桥接命令。
- **断开**：命令返回设备已移除类错误，或命令之后磁盘所在的 USB 设备已不在原位时，在服务运行期间不再向同一厂商 ID、产品 ID 与版本号的设备发送任何透传命令，并在诊断日志中记录一行，只含这三个 ID 与桥接类型。

记录随服务重启清空。读取后系统蓝屏或停止响应的情况，由宿主的[磁盘读取标记](../host.md#磁盘读取标记)处理。

## 健康状态的判定

仅预故障属性的有效阈值参与失败判定。USB 桥接设备常丢失 SMART RETURN STATUS 回传的寄存器，因而取不到故障预测。

未取得故障预测时，界面（`argus-view-logic::disk_health_sheet`）与 smartmontools 一样按属性判定：预故障属性达到阈值即预测故障，否则视为通过。属性没有任何阈值且没有已解析的异常指标时，健康状态显示“未知”。

## ATA 健康数据

`ata_health` 按型号与固件，从原始属性解析剩余寿命、温度、累计主机读写、通电时间、通电次数、异常断电和不可校正错误；Intel 的已适配型号还提供备用空间比例与阈值。

未识别的型号保留原始属性，寿命与累计读写保持未知，固态硬盘另由 `DiskDetails::unsupported` 标为尚未适配，见[适配新硬件](../../development/hardware-support.md#增加-sata-固态硬盘)。客户端收到旧服务的原始属性后，也执行相同的解析。厂商专用 USB／RAID 命令及其余型号的映射见[路线图](../../roadmap.md)。

### 适配范围与换算原则

`ata_health/ssd.rs` 统一型号中的空格和大小写，再按顺序匹配厂商或主控。`Profile` 集中指定属性编号、寿命算法和主机读写单位。`ata_health.rs` 按顺序取每项读数的首个可用属性，并将该属性的编号交给界面。单位未知时保留原始计数。

- **固态硬盘大类**：覆盖 Samsung、Crucial/Micron、Intel/Solidigm、Kingston、WD/SanDisk、SMI 主控、Plextor、东芝/铠侠、Seagate 与 SK hynix（仅解析寿命）。采用 SMI 映射（ADATA、HP 与部分 Crucial）须同时报告 160、161 与 169 号属性，防止同名换主控误判。
- **共用主控的品牌**：`ssd/oem.rs` 识别联芸（Maxio）和群联（Phison），`ssd/smi.rs` 识别慧荣（SMI）。匹配条件见[共用主控的品牌](#共用主控的品牌)。
- **主机读写单位与寿命**：按厂商或主控以 512 字节、32 MiB 或 GiB 换算读写。寿命取归一化值或指定的原始字节，零寿命保留为 0%，缺失或无效保持 `null`。各型号的规则见 [SSD 适配目录](../../../crates/argus-core/src/hardware/disk_details/ata_health/ssd)。
- **机械硬盘大类**：覆盖 Seagate ST、WD/HGST/Ultrastar、东芝及部分旧式 Samsung/Maxtor/Fujitsu/Hitachi ATA 系列，显示运行与扇区计数。未匹配系列但报告为机械硬盘的设备只解析 5、197 与 198 号属性的扇区计数。存在重映射、待映射或离线不可校正扇区时显示“注意”；特定旧型号的时间、温度与扇区换算见 `ata_health/hdd.rs`。

### ATA 设备统计

[报告 1099 的设备统计](https://github.com/Ray-lea/Argus/issues/1099#issuecomment-8218774030)提供了 SMART 表中缺少的主机读写计数。仅下列固件启用补读。它们还须匹配对应的 SMART 属性组合。

| 型号 | 固件 | 补读项 |
| --- | --- | --- |
| HPE MK0800GCTZB、VK0480GDJXV | 分别为 `5DV1HPG4`、`4IWVHPG1` | 累计写入与读取 |
| Phison SSO512GTLC9-SBC-4、Phison SATA SSD | 分别为 `SBFM61.3`、`SBFMB1.2` | 累计读取，写入仍取 SMART 241 号属性 |

查询要求设备由 `storahci` 驱动直连，使用 ATA 透传，逻辑扇区为 512 字节。[IDENTIFY 第 84 或 87 字](https://github.com/smartmontools/smartmontools/blob/269af06ccae1ef3e2b0265f07568991960a5ef38/lib/atacmds.cpp#L1324-L1348)须确认支持通用日志。服务沿用单次详情查询的超时预算，通过 [48 位任务文件](https://github.com/smartmontools/smartmontools/blob/269af06ccae1ef3e2b0265f07568991960a5ef38/lib/atacmds.cpp#L819-L827)只读日志 `04h` 第 1 页的一个扇区。

服务核对页号和修订号，分别取偏移 `18h` 与 `28h` 的 [6 字节逻辑扇区数](https://github.com/smartmontools/smartmontools/blob/269af06ccae1ef3e2b0265f07568991960a5ef38/src/ataprint.cpp#L1689-L1695)。仅接收已支持、有效且未归一化的计数，排除全 1，保留零。结果通过可选字段 `ataStatistics` 返回，客户端按每扇区 512 字节换算。缺项不影响其他读数，也不生成虚构的 SMART 属性。

### 共用主控的品牌

致态、梵想、SPCC、PNY 等品牌的部分型号使用相同的主控，同一型号名也可能先后使用不同主控。`ssd/oem.rs` 要求型号与主控特有的属性编号同时相符，名称过于笼统的型号另须固件版本相符，如“SPCC Solid State Disk”。含有 SMI 主控的 160 或 161 号属性时跳过联芸和群联规则。

| 主控 | 剩余寿命 | 主机读写的单位 |
| --- | --- | --- |
| 联芸，提供 167 号属性的致态 SC001 | 231 号的归一化值 | 512 字节 |
| 联芸 MAS0902、MAS1102 的多数型号 | 231 号的归一化值 | GiB |
| 联芸，Lexar NS100 | 不提供 | 32 MiB |
| 群联 S10、S11 | 231 号的原始值 | GiB |
| 慧荣，指定型号和固件的贴牌硬盘 | 169 号的原始值，范围为 0–100 | 32 MiB |

smartmontools 与 CrystalDiskInfo 的单位不一致时，累计读写保持未知，例如固件以 `S9` 开头的群联型号。采用慧荣属性布局的贴牌硬盘须匹配下表的型号与固件，并提供 160、161、163–169、241、242 和 245 号属性。长城 GW500 240GB、长城 T30 512GB、Teclast 512GB SSD、七彩虹 SL500 512GB 与 faspeed K5-240G 缺少 245 号属性，改为核对 241、242 号属性及属性表开头各项的顺序。

温度属性的原始值为零时按缺测处理。没有温度传感器的硬盘会保留该属性并固定填零，例如 [报告 1332](https://github.com/Ray-lea/Argus/issues/1332) 中的 Teclast 512GB SSD。

### 型号与固件特例

表中主机写入和读取分别对应 241 和 242 号属性。245 号属性的含义由主控决定。慧荣主控用它记录 NAND 写入量，闪迪 CloudSpeed 用它记录剩余寿命。

[闪迪 CZ880](https://github.com/Ray-lea/Argus/issues/1010#issuecomment-8217021079) 上报的 SSD PLUS 240 GB 和 Ultra Plus 128 GB 在匹配下表固件及属性组合后，才按 [Marvell 属性定义](https://github.com/smartmontools/smartmontools/blob/269af06ccae1ef3e2b0265f07568991960a5ef38/drivedb/drivedb.h#L2416-L2441)标注擦除次数、坏块数与 NAND 写入等。其余型号沿用各自的映射。

| 型号 | 匹配条件 | 寿命与读写依据 |
| --- | --- | --- |
| 三星 PM851a mSATA 1 TB | 177、241、242 号属性 | [报告 979](https://github.com/Ray-lea/Argus/issues/979) 的 177 号归一化值和 512 字节计数 |
| SanDisk SSD PLUS 240 GB | 固件 `UF4304RL` 与 Marvell 属性组合 | [报告 1010](https://github.com/Ray-lea/Argus/issues/1010) 的 230 号原始值第 2 字节为已用百分比，计数单位为 GiB |
| SanDisk Ultra Plus SDSSDHP128G | 固件 `X2306RL` 与 Marvell 属性组合 | [报告 1093](https://github.com/Ray-lea/Argus/issues/1093) 的 230 号原始值第 2 字节为已用百分比，通电小时数取 9 号的低 24 位，主机读写以 GiB 计 |
| SanDisk CloudSpeed Gen II SDLF1CRR-019T-1HA1 | 固件 `ZR08RPA1` 与 CloudSpeed 属性组合 | [报告 1064](https://github.com/Ray-lea/Argus/issues/1064) 的 245 号归一化值，读写单位为十进制 GB |
| HPE MK0800GCTZB、VK0480GDJXV | 分别匹配 `5DV1HPG4`、`4IWVHPG1` 与八个特征属性 | [报告 1099](https://github.com/Ray-lea/Argus/issues/1099) 与[报告 1215](https://github.com/Ray-lea/Argus/issues/1215) 取 173 号归一化值。同固件[公开数据](https://github.com/linuxhw/EnterpriseDrive/blob/66faf203c101ca6b6bb96b5eb84610374b37e7ad/SSD/HP/VK0800/VK0800GDJYA/7C1227C66B09#L63-L167)的 87% 与设备统计中的已用 13% 互补 |
| HPE VK1920GFLKL | 固件 `HPG0` 与 173、174、175、180、204、231、234、241、242、250 号属性 | [报告 1042](https://github.com/Ray-lea/Argus/issues/1042) 的 231 号归一化值与原始低字节一致时显示剩余寿命。主机读写以 GiB 计 |
| 海康威视 E200PRO/PLP 1 TB | 固件 `A10XEK15` 与联芸第一种属性布局 | [报告 1131](https://github.com/Ray-lea/Argus/issues/1131) 的 231 号归一化值为剩余寿命，主机读写以 512 字节计 |
| Phison SSO512GTLC9-SBC-4 | 固件 `SBFM61.3` 与群联属性组合 | [报告 1100](https://github.com/Ray-lea/Argus/issues/1100) 的 231 号原始值与 241 号主机写入量（GiB）均与 CrystalDiskInfo 相符 |
| 影驰 GALAX KA1D1024A | 固件 `SBFM61.3` 与群联属性组合，另须有 241、242 号属性 | [报告 1217](https://github.com/Ray-lea/Argus/issues/1217) 取 231 号原始值为剩余寿命。按[同品牌同固件的 SMART 与设备统计](https://github.com/linuxhw/SMART/blob/cd6494d06b41f16820ff4268cb9edbb77565190e/SSD/GALAX/TA1/TA1D0240A/8178F090CCBA#L67-L125)，主机读写以 GiB 计 |
| 梵想 FF952 512 GB | 固件 `X0329B00` 与慧荣属性组合，含 218、231、233、244–246 号 | [报告 1200 的对照截图](https://github.com/Ray-lea/Argus/issues/1200#issuecomment-8220039564)中，169 号原始值为剩余寿命，主机读写每单位 32 MiB。160、187 号与初始坏块计数相同，保留原值，缺少独立的不可校正错误计数 |
| Phison SATA SSD | 固件 `SBFMB1.2` 与群联属性组合，缺少 242 号属性 | [报告 1162](https://github.com/Ray-lea/Argus/issues/1162) 的 HWiNFO 截图与 231 号原始值 29% 和 241 号写入量（GiB）相符 |
| CF500 256GB TLC | 固件 `VG110018` 与[瑞昱前十项属性](https://github.com/hiyohiyo/CrystalDiskInfo/blob/99f885efb57bd98ccce8c2c24188f93c81383cec/AtaSmart.cpp#L5795-L5816) | [报告 996](https://github.com/Ray-lea/Argus/issues/996) 的 169 号归一化值和主机读写（GiB）。250 号为闪存写入 |
| Lenovo PSSD | 固件 `VE1R910F` 与瑞昱前十项属性 | [报告 1356](https://github.com/Ray-lea/Argus/issues/1356) 沿用 CF500 的属性布局。[同固件样本](https://github.com/linuxhw/SMART/blob/cd6494d06b41f16820ff4268cb9edbb77565190e/SSD/KingSpec/P3/P3-1TB/8528E0273AC3)的主机读写同样以 GiB 计 |
| SCCTS-602-128G SSD | 固件 `V4.7`，含 161、164–167、169、176–178、246、248、254 号属性 | [报告 1286](https://github.com/Ray-lea/Argus/issues/1286) 的 CrystalDiskInfo 截图中，主机读写与 241、242 号原始值相同，以 GiB 计。169 号恒为零，缺少寿命 |
| TEAM T253X6002T、Netac SSD 512GB | 固件分别为 `U0817A0`、`HCS2426H`，匹配慧荣属性 | [报告 1186](https://github.com/Ray-lea/Argus/issues/1186) 和[报告 1214](https://github.com/Ray-lea/Argus/issues/1214) 取 169 号原始值，主机计数单位为 32 MiB。另见[朗科同固件样本](https://github.com/linuxhw/SMART/blob/cd6494d06b41f16820ff4268cb9edbb77565190e/SSD/Netac/SSD/SSD%20240GB/9EB6D7C169B5#L89-L145) |
| Intel SSDSC2BF180A4H | 固件 `LH6i`，含 225、232、233 号属性 | [报告 1191](https://github.com/Ray-lea/Argus/issues/1191) 按 [Intel 的属性布局](https://github.com/smartmontools/smartmontools/blob/269af06ccae1ef3e2b0265f07568991960a5ef38/drivedb/drivedb.h#L1745-L1775)取 233 号归一化值，主机计数单位为 32 MiB |
| 东芝 THNSN8960PCSE | 固件 `8EET6101` 与 HK4R 属性组合 | [报告 1189](https://github.com/Ray-lea/Argus/issues/1189) 取 173 号归一化值减 100，主机读写采用 [HK4R 的 32 MiB 单位](https://github.com/smartmontools/smartmontools/blob/269af06ccae1ef3e2b0265f07568991960a5ef38/drivedb/drivedb.h#L4631-L4640) |
| 闪迪 SD7TN6S256G1001 | 固件 `X3561201` 与联想 OEM 属性组合 | [报告 1154](https://github.com/Ray-lea/Argus/issues/1154) 取 233 号归一化值，按 [G1001 固件规则](https://github.com/hiyohiyo/CrystalDiskInfo/blob/99f885efb57bd98ccce8c2c24188f93c81383cec/AtaSmart.cpp#L5609-L5617)以 GiB 计量读写 |
| 梵想 S100Pro 1 TB | 固件 `SN15628` 与联芸属性组合 | [报告 1198](https://github.com/Ray-lea/Argus/issues/1198) 取 231 号归一化值。主机计数按[同固件样本](https://github.com/linuxhw/SMART/blob/cd6494d06b41f16820ff4268cb9edbb77565190e/SSD/Fanxiang/S101/S101%201TB/2C960F52D77F#L91-L160)以 GiB 计 |
| Lexar NS100 2 TB | 固件 `SN14546`，有 164–167 号属性，缺少 231 号 | [报告 1196](https://github.com/Ray-lea/Argus/issues/1196) 缺少寿命。主机计数按[同固件样本](https://github.com/linuxhw/SMART/blob/cd6494d06b41f16820ff4268cb9edbb77565190e/SSD/Team/T/T2532TB/B1515ECBF037)以 GiB 计 |
| 致态 SC001 Active 1 TB | 固件 `ZT014200`、缺少 167 号属性且有 206–208 号擦除计数等 | [报告 1311](https://github.com/Ray-lea/Argus/issues/1311) 的 231 号归一化值，主机读写以 512 字节计。[同固件样本](https://github.com/linuxhw/SMART/blob/cd6494d06b41f16820ff4268cb9edbb77565190e/SSD/ZHITAI/SC001/SC001%20Active%201TB%20SSD/3E0D2FD6A9A7)的写入计数与平均擦除次数仅在此单位下相符 |
| 宏碁 RE100 512 GB | 固件 `SN21803` 与联芸属性组合 | [报告 1336](https://github.com/Ray-lea/Argus/issues/1336) 取 231 号归一化值。该固件缺少 233、234 号属性，按联芸的第二种属性布局以 GiB 计量主机读写 |
| 致态 SC001 XT 2 TB | 固件 `ZTA02001`、缺少 167 号属性且有 206–208 号擦除计数等 | [报告 1063](https://github.com/Ray-lea/Argus/issues/1063) 的 231 号归一化值，累计读写保留原始值 |
| 致态 SC001 XT 1 TB | 固件 `ZTA02002`、缺少 167 号属性且有 206–208 号擦除计数等 | [报告 1364](https://github.com/Ray-lea/Argus/issues/1364) 的 231 号归一化值，主机读写以 512 字节计，与报告中的 CrystalDiskInfo 读数相符 |
| SSD 1TB | 固件 `HPS2227P` 与慧荣属性组合 | [报告 974](https://github.com/Ray-lea/Argus/issues/974) 的寿命、主机读写与 HWiNFO 对照 |
| ROMSIA A400128G | 固件 `T0910A0` 与慧荣属性组合 | [报告 1007](https://github.com/Ray-lea/Argus/issues/1007) 的慧荣属性布局 |
| SATA SSD | 固件 `U0409A0` 与慧荣属性组合 | [报告 1020](https://github.com/Ray-lea/Argus/issues/1020) 的慧荣属性布局 |
| tigo SSD 120GB | 固件 `R0724A0` 与慧荣属性组合 | [报告 1094](https://github.com/Ray-lea/Argus/issues/1094) 的 169 号原始值为剩余寿命，主机读写以 32 MiB 计 |
| 长城 GW500 240GB | 固件 `HP3C09B3`，前 20 项符合 [CrystalDiskInfo 的属性顺序](https://github.com/hiyohiyo/CrystalDiskInfo/blob/99f885efb57bd98ccce8c2c24188f93c81383cec/AtaSmart.cpp#L5937-L5956) | [报告 1121](https://github.com/Ray-lea/Argus/issues/1121) 缺少 245 号属性，寿命取 169 号原始值，主机读写以 32 MiB 计 |
| 长城 T30 512GB | 固件 `HP3C09B8`，前 20 项与 GW500 240GB 相同 | [报告 1335](https://github.com/Ray-lea/Argus/issues/1335) 的寿命与计数单位同 GW500 240GB，另见[同固件样本](https://github.com/linuxhw/SMART/blob/cd6494d06b41f16820ff4268cb9edbb77565190e/SSD/KOOTION/X12/X12%20SSD%20512GB/114FA4EDFCC8) |
| Teclast 512GB SSD | 固件 `HT3414B2`，前 20 项与 GW500 240GB 相同 | [报告 1332](https://github.com/Ray-lea/Argus/issues/1332) 平均擦除 137 次后，169 号原始值仍为 100，[同固件样本](https://github.com/linuxhw/SMART/blob/cd6494d06b41f16820ff4268cb9edbb77565190e/SSD/Patriot/P210/P210%20128GB/44339C5C7CF2)也是如此，因此缺少寿命。主机读写以 32 MiB 计 |
| 七彩虹 SL500 512GB | 固件 `HP5A21A7`，前 20 项与 GW500 240GB 相同 | [报告 1372](https://github.com/Ray-lea/Argus/issues/1372) 的额定擦除次数为零。[同系列样本](https://github.com/linuxhw/SMART/blob/cd6494d06b41f16820ff4268cb9edbb77565190e/SSD/Colorful/SL500/SL500%201TB/7400DB90C1C4)平均擦除 37 次后，169 号原始值仍为 100，因此缺少寿命。主机读写以 32 MiB 计 |
| faspeed K5-240G | 固件 `02000007`，前 14 项依次为 1、5、9、12、160、161、163–167、172、173、192 号 | [报告 1287](https://github.com/Ray-lea/Argus/issues/1287) 缺少 169 号属性，不提供寿命。241、242 号计数按 32 MiB 换算，与 [CrystalDiskInfo 截图](https://github.com/Ray-lea/Argus/issues/1286)相符 |
| Netac SSD 256GB | 固件 `U0430A0` 与慧荣属性组合 | [报告 1258](https://github.com/Ray-lea/Argus/issues/1258) 取 169 号原始值，主机读写以 32 MiB 计，另见[同固件样本](https://github.com/linuxhw/SMART/blob/cd6494d06b41f16820ff4268cb9edbb77565190e/SSD/Netac/SSD/SSD%20256GB/B724EC17C89B) |
| M.2 SSD 1TB | 固件 `V1021B0` 与慧荣属性组合 | [报告 1289](https://github.com/Ray-lea/Argus/issues/1289) 取 169 号原始值，主机读写以 32 MiB 计，另见[同固件样本](https://github.com/linuxhw/SMART/blob/cd6494d06b41f16820ff4268cb9edbb77565190e/SSD/China/SSD/SSD%201TB/EDEE76E299DA) |
| KINGBANK KP330 | 固件 `X0806A0` 与慧荣属性组合 | [报告 1304](https://github.com/Ray-lea/Argus/issues/1304) 取 169 号原始值，主机读写以 32 MiB 计，另见[同固件样本](https://github.com/linuxhw/SMART/blob/cd6494d06b41f16820ff4268cb9edbb77565190e/SSD/SKIHOTAR/SSD%20K350/SSD%20K350%20512GB/7F170E1EBEDA) |
| Q600S 512GB | 固件 `X0122A0` 与慧荣属性组合 | [报告 1339](https://github.com/Ray-lea/Argus/issues/1339) 取 169 号原始值，主机读写以 32 MiB 计，另见[同固件样本](https://github.com/linuxhw/SMART/blob/cd6494d06b41f16820ff4268cb9edbb77565190e/SSD/QOPP/Q600/Q600S%20512GB/36F2548D62FC) |
| HP SSD S650 1920GB | 固件 `W0419B0` 与慧荣属性组合 | [报告 1384](https://github.com/Ray-lea/Argus/issues/1384) 取 169 号原始值，主机读写以 32 MiB 计。[同固件样本](https://github.com/linuxhw/SMART/blob/cd6494d06b41f16820ff4268cb9edbb77565190e/SSD/HP/SSD%20S650/SSD%20S650%20480GB/0FFCCE7EDC48)平均擦除 185 次后，归一化值仍为 100，原始值为 96 |
| 威刚 SP580 | 固件 `XA003R17` 与慧荣属性组合 | [报告 1365](https://github.com/Ray-lea/Argus/issues/1365) 取 169 号原始值，主机读写以 32 MiB 计，与 CrystalDiskInfo 相符。160 号与重映射计数相同，仅保留原值 |

HPE VK1920GFLKL 的两份公开样本均使用 512 字节逻辑扇区。[第一份](https://github.com/linuxhw/SMART/blob/cd6494d06b41f16820ff4268cb9edbb77565190e/SSD/SK%20hynix/VK1920/VK1920GFLKL/7754425A8B50#L91-L94)的[设备统计](https://github.com/linuxhw/SMART/blob/cd6494d06b41f16820ff4268cb9edbb77565190e/SSD/SK%20hynix/VK1920/VK1920GFLKL/7754425A8B50#L156-L158)为写入 348.29 GiB、读取 3,150.87 GiB，取整数部分与 241、242 号计数相符。[第二份](https://github.com/linuxhw/SMART/blob/cd6494d06b41f16820ff4268cb9edbb77565190e/SSD/SK%20hynix/VK1920/VK1920GFLKL/85C48913A1F8#L91-L93)的[设备统计](https://github.com/linuxhw/SMART/blob/cd6494d06b41f16820ff4268cb9edbb77565190e/SSD/SK%20hynix/VK1920/VK1920GFLKL/85C48913A1F8#L167-L169)同样吻合。

海康威视 E200PRO/PLP 的[主控与固件](https://smarthdd.com/rus/database/HKVSN-HS-SSD-E200PRO-PLP-1024G/A10XEK15/)对应联芸。按 [smartmontools 的联芸属性定义](https://github.com/smartmontools/smartmontools/blob/269af06ccae1ef3e2b0265f07568991960a5ef38/drivedb/drivedb.h#L606-L645)，206–208 号为最小、最大和平均擦除次数，233、234 号为闪存内部读写，241、242 号为主机逻辑扇区数。

慧荣贴牌硬盘沿用 CrystalDiskInfo 的[主控识别](https://github.com/hiyohiyo/CrystalDiskInfo/blob/99f885efb57bd98ccce8c2c24188f93c81383cec/AtaSmart.cpp#L5933)、[寿命取值](https://github.com/hiyohiyo/CrystalDiskInfo/blob/99f885efb57bd98ccce8c2c24188f93c81383cec/AtaSmart.cpp#L4879)和[写入换算](https://github.com/hiyohiyo/CrystalDiskInfo/blob/99f885efb57bd98ccce8c2c24188f93c81383cec/AtaSmart.cpp#L4598)。SanDisk 的计数单位见 [smartmontools 的 Marvell 条目](https://github.com/smartmontools/smartmontools/blob/6771be608a569b939ac1be09d794b16a1f8889e0/drivedb/drivedb.h#L2383)。

CloudSpeed 的 [SMART 属性定义](https://github.com/smartmontools/smartmontools/blob/6771be608a569b939ac1be09d794b16a1f8889e0/drivedb/drivedb.h#L2477-L2505)将 13 号用于不可校正错误，191 和 192 号分别记录正常和异常关机。通电时间取 9 号原始值的低 24 位。按同型号硬盘的 [SMART 计数](https://github.com/linuxhw/EnterpriseDrive/blob/66faf203c101ca6b6bb96b5eb84610374b37e7ad/SSD/SanDisk/SDLF1/SDLF1CRR-019T-1HA1/21ACBC18CB6B#L77-L80)与 [ATA 设备统计](https://github.com/linuxhw/EnterpriseDrive/blob/66faf203c101ca6b6bb96b5eb84610374b37e7ad/SSD/SanDisk/SDLF1/SDLF1CRR-019T-1HA1/21ACBC18CB6B#L233-L238)核对，主机读写总量以 64 GB 为步长递增，原始值乘 10 亿即为字节数。

### 映射依据

各型号的映射依据以下资料：

- [smartmontools 型号数据库](https://github.com/smartmontools/smartmontools/blob/main/drivedb/drivedb.h)
- [CrystalDiskInfo 厂商解析](https://github.com/hiyohiyo/CrystalDiskInfo/blob/master/AtaSmart.cpp)
- [Intel 730 规格](https://www.intel.com/content/dam/www/public/us/en/documents/product-specifications/ssd-730-series-spec.pdf)
- [Kingston UV400 SMART](https://media.kingston.com/support/downloads/UV400-SMART-attribute.pdf)
- [Kingston KC600 SMART](https://media.kingston.com/support/downloads/KC600-SMART-attribute.pdf)
- [ATA IDENTIFY 字段](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/ata/ns-ata-_identify_device_data)
