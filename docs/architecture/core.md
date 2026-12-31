# 采集层 argus-core

`crates/argus-core` 分为无条件编译的领域核心与 `#[cfg(windows)]` 系统采集及控制两层，领域模型通过 `aarch64-apple-darwin` 目标检查。采样结果以 `Snapshot` 提供给应用层、界面与诊断示例，本页说明模块职责、诊断文案与示例程序。

## 模块

`inspector.rs` 定义按进程实例查询的句柄、文件、模块与线程模型，`inspector/native.rs` 在 Windows 上按需读取。宿主命令 `inspect_process` 经 `argus-service::inspector` 启动当前权限的辅助进程，复用句柄扫描的 Job 和有界管道读取；不经过特权服务 IPC。对象名称查询、句柄关闭与模块枚举均在辅助进程内执行，超时后回收辅助进程并保留部分结果。查询结果不写入周期快照或历史记录。

部分 `EtwRegistration` 句柄无法复制到辅助进程。首次返回句柄表前，辅助进程从自身的句柄中查找该类型，并重新核对类型名和类型索引。核对成功后，按本次查询的索引标出目标进程中的同类句柄。无法确认类型时不推断，名称读取失败和报告不完整的提示仍保留。

`inspector/native/files.rs` 为文件页签提供专用扫描：通过本进程的 NUL 探针取得 File 类型索引，先筛选目标表中的 File 条目，再在复制句柄上核对类型与磁盘类别。管道和字符设备不查询名称，路径转换复用 `PathResolver`。结果以文件条目返回，复用原查询的时限、续扫、目标实例核验和部分结果状态。

下表按子模块分组列出采集层的职责，机制与边界见各行链接的章节。

| 子模块 | 职责 | 详见 |
| --- | --- | --- |
| `collector.rs`、`identity.rs`、`units.rs`、`monitors.rs` | `CollectorWith` 采集源特征、进程身份值对象、单位换算与监控领域模型 | [进程快照](core/process.md#进程快照) |
| `process.rs`、`process/`、`cycles.rs`、`cpu.rs`、`system.rs` | 完整快照、轻量名单、异步查询与缓存句柄、CPU 周期占用、内存与可选列读取 | [进程与系统采集](core/process.md) |
| `paths.rs`、`meta.rs`、`package.rs`、`webview.rs`、`work_units.rs`、`app_windows.rs`、`details.rs` | 映像路径、文件描述与图标、MSIX 应用包、WebView2、浏览器子进程任务与角色、任务栏窗口及单进程详情 | [进程与系统采集](core/process.md) |
| `gpu_process.rs`、`disk_process.rs`、`net_process.rs`、`power.rs`、`leaks.rs` | 每进程 GPU、磁盘、ETW 网络收发（含快速刷新）、电源估算与泄漏检测 | [进程与系统采集](core/process.md) |
| `actions.rs`、`error.rs`、`dump.rs`、`debugger.rs`、`command_line.rs`、`rules.rs` | `InstancePolicy` 核验的进程控制、结构化错误、内存转储、即时调试器、命令行参数的引号处理与规则引擎 | [进程操作与会话](core/operations.md) |
| `services.rs`、`startup.rs`、`sessions.rs`、`connections.rs`、`filelock.rs`、`handles.rs` | 服务、启动项与计划任务、登录会话、网络连接、Restart Manager 与 File 句柄枚举 | [进程操作与会话](core/operations.md) |
| `history/`、`history/watch/`、`watch.rs` | 按日五秒帧与分钟合并历史记录、空闲索引回收与 `WatchRecorder` 进程观察 | [历史记录与进程观察](core/history.md) |
| `hardware/` | CPU、传感器、内存、磁盘（含按需详情）、网络、显卡与 NPU 设备采集 | [硬件采集](core/hardware.md) |
| `diagnostics.rs`、`diagnostics/`、`i18n.rs`、`packed.rs`、`os_message.rs` | 诊断日志、启动跟踪与集合内存估算、内嵌原生文案及 Windows 系统消息查询 | [诊断与文案](#诊断与文案) |
| `pdh.rs`、`nt.rs`、`bounded_worker.rs`、`privilege.rs`、`theme.rs`、`serde_intern.rs`、`util.rs` | PDH/NT 原生封装、有界后台工作线程、提权检查、系统主题与版本识别、夹具驻留与共用工具 | 无 |

## 诊断与文案

`diagnostics.rs` 记录原始错误码、固定的错误类别及直接参与失败的路径。路径限长并转义，重复失败按原因限频。服务和提权助手通过有界缓冲区向宿主传递诊断。

`diagnostics/startup.rs` 提供启动跟踪：宿主以 `--startup-trace` 启动（见[启动参数](../development/gpui/verification.md#启动参数)）或运行[启动诊断](../development/README.md#启动诊断)工具时，日志目标 `argus_startup` 才启用。每个阶段或设备查询只记录首次调用的开始、结束与耗时，原生调用另记返回码。阶段名与查询编号固定，不记录调用方的数据。

`diagnostics/memory.rs` 仅汇总缓存与容器的条目数和估算字节数，不读取键或有效载荷内容。

`i18n.rs` 收录构建时压缩的 `locales/*/native.json`，首次查询某种语言时解压（`packed.rs`），向外提供 `tr!` 宏按当前语言查找文案。进程级语言默认取父进程通过 `ARGUS_LOCALE` 传入的值，否则为 Windows 显示语言，宿主再按设置覆盖。

宿主可用 `i18n::set_language` 在内置文案之前加一层语言插件的译文（`Overlay`），未使用插件时每次查找只多读一个原子变量。特权服务与提权助手不加载插件，见[语言插件](host.md#语言插件)。

`os_message.rs` 按错误码查询 Windows 系统消息，优先使用界面语言，查询顺序见[系统消息](../development/i18n.md#系统消息)。

`argus-core` 自身的操作与扫描模块不直接调用 `tr!`，而是返回结构化的 `ActionError`、`HandleScanIssue` 与 `HandleFailure` 枚举。这些枚举仅提供诊断描述方法，在宿主与界面的边界统一译为本地化提示。

## hardware/

`hardware/` 读取性能页的设备数据，各模块的职责与 CPU、传感器、磁盘、显卡和 NPU 的采集方式见[硬件采集](core/hardware.md)。温度查询与 NVMe 协议查询只发给几种 Windows 自带存储驱动之上的磁盘，原因见[存储驱动的限定](core/hardware.md#存储驱动的限定)。

## 磁盘详情接口

磁盘详情是按物理磁盘编号的单次只读查询，各文件的职责、调用流程、返回项与单位见[磁盘详情接口](core/disk-details.md)。ATA/SATA 磁盘的已适配型号、计数单位与映射依据见其中的 [ATA 健康数据](core/disk-details.md#ata-健康数据)。

## 示例

`crates/argus-core/examples/` 与 `crates/argus-service/examples/` 下的示例程序用于核对采集行为与耗时。运行命令与参数见开发指南的[验证采集数据](../development/README.md#验证采集数据)，特权服务相关的示例见[示例程序](privileged-service.md#示例程序)。
