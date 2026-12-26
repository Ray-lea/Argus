# argus-core 的代理须知

模块职责与机制见 `docs/architecture/core.md` 及 `docs/architecture/core/{hardware,process,history,operations}.md`；本文件只列本 crate 的红线、禁令与版本规范。

## 采集与数据模型红线

- 只用 NT 原生接口与 Win32 API，不引入 WMI；标准用户权限可用是前提，打不开的进程或设备降级缺省而不报错。
- 数据模型与采集源特征须无条件编译（跨平台 `pnpm check:portable` 门控），NT/Win32 采集与控制代码统一加 `#[cfg(windows)]`；控制、句柄扫描与服务链路只返回结构化错误枚举，不调用 `tr!` 预翻译。改了 serde 类型须同步界面模型适配与测试。
- `windows` 特性统一加在根 `Cargo.toml` 的 `[workspace.dependencies]`。工作区（0.101）与 vendored GPUI（0.62）并存规则见 `docs/development/gpui/vendor.md#验证升级`：两边之间只传原始句柄值，不传 `windows` 类型。
- 每核温度、CPU 电压等需读 MSR/SMU 的数据只经特权服务的 PawnIO 固定模块读取（支持范围见 `docs/guide/hardware-support/supported.md`），不另找途径。
- 禁止查询 PDH `\Thermal Zone Information(*)`：部分笔记本会因此触发 `acpi.sys` 被动限频锁频直至重启（GitHub issue 218）；CPU 温度仅经内核传感器读取。
- `Collector::sample_unsealed` 的 GPU 预取、进程快照顺序与原始采样时间戳不可打乱（见 `docs/architecture/core/process.md`）。窗口后台时复用优先级与效率模式属性；新增采集项须量耗时，长期缓存与高水位缓冲须有界回收。
- ARM64 的 `CPU`/`CPU_*` EMI 计量匹配仅在 ARM64 启用且不区分大小写，x64 不启用 `CPU_RAILS`；`GPU`/`NPU` 计量映射前先核对 `sensor sources` 日志行确认所属芯片。Intel LP E 核不要依赖未文档化的 `SchedulingClass`，新一代混合架构须核对缓存拓扑。
- 会话枚举由 `SessionTracker` 后台线程执行，不要改回采样线程同步调用，也不要逐进程读令牌归属用户。不要在开发机调用 `sessions::sign_out` 或执行 `ExitWindowsEx`/`WTSLogoffSession` 的测试，仅测 `sessions_to_end`。
- 磁盘温度与 NVMe 协议查询按控制器驱动白名单放行（`stornvme`/`storahci`/`atapi` 等，见 `docs/architecture/core/hardware.md`），不要改回按总线类型判断，也不要加入 Intel RST/VMD 等第三方驱动；新增发往存储或显卡驱动的查询前先确认主流工具常规调用，否则按驱动限定。物理磁盘打开、几何与卷查询保持后台线程隔离，不得改回采样线程同步调用或对健康盘周期重开句柄。
- 周期采样不得唤醒已断电显卡或妨碍硬盘停转：新增显卡驱动查询放进 `GpuTracker::sample` 的 `Access::Read` 分支，厂商库调用经 `VendorGpu::sample` 名单限定，不要用 `HybridDiscrete`/`RuntimePowerManagement` 标志判断适配器是否在输出画面；新增到达磁盘的周期请求沿用电源状态与机械硬盘 I/O 计数判断，不要对未经筛选的磁盘逐次调 `GetDevicePowerState`。
- 第三方 SDK DLL（IGCL/ADL/NVML）卸载前须确认无残留回调；`ControlLib.dll` 需保持 `Library::pin` 固定。排查崩溃看事件日志 Application Error 1000 与 `%LOCALAPPDATA%\CrashDumps`（注意输入法注入的 CrashRpt 弹窗非 Argus 自身）。
- 每进程网络 ETW 会话（GUI 与服务各自独立，不能互停）启动前清理同名残留，退出或安装更新前经 `stop_network_session` 停止。
- 进程状态修改须经 `actions::open_with_policy` / `open_verified` 核对 PID 与启动时间（`ending.rs` 例外：它从首次核对到结束持有同一个句柄，并在该句柄上核对）；不得对 Windows 冻结应用包（`process::frozen`）提供或执行 `NtResumeProcess`（见 `docs/architecture/core/operations.md`）。
- `handles::scan` 仅在可终止的辅助进程中运行，绝不放进 UI、采样或服务线程，也不关闭来源进程句柄；结果合并与终止保留 PID + 启动时间。
- 进程缓存句柄在快照线程数归零或进程消失时关闭，零线程记录不得建缓存句柄；按 PID 补齐映像路径须经已核验句柄或夹住读取的两次快照确认归属，不得先读路径再核对。规则引擎经独立宿主线程驱动，不阻塞采样。
- 历史日文件与观察文件格式边界见 `docs/architecture/core/history.md`：保持 0.8.0 的 v3/v4 与 `ARGWCH01` 就地兼容；代码与 `VERSION`/`V3_VERSION`/`MINUTE_VERSION`/`V4_VERSION` 常量比较而不写字面数字；改动 v5 包类型须同步索引扫描、增量检查点与断尾恢复，v3 保持定长步长契约。改动采集或历史路径用对应示例核对（命令见 `docs/development/README.md#验证采集数据`；历史改动用 `--trace` 交替跑至少三轮对照）。
- 硬件覆盖提示：开发机（x64、i5-13500HX、RTX 4060 独显直连、仅 NVMe SSD）不覆盖 ARM64 EMI、LP E 核、混合显卡 D3 断电与机械硬盘停转，改动这些路径后须在回复中提示对应实机验证。

## 诊断日志

各 crate 经 `argus_core::diagnostics` 写日志，隐私红线见根目录 `AGENTS.md`（机制见 `docs/architecture/core.md`）：

- 路径仅限直接参与失败的文件、目录或注册表键，用 `diagnostics::path` 限长并转义；不从任意错误文本提取路径。
- 重复失败用 `diagnostics::warn` 限频，不用会耗尽的全局次数上限。

## 格式与协议的版本号

适用于历史文件、观察文件和特权服务 IPC 协议（清除机制见 `docs/development/README.md#开发数据的清除`）：

- 版本号自上一个发布标签以来最多变更一次；本周期新增的格式或协议从 v1 开始，发布前保持不变。
- 改动前用 `git show <上一个标签>:<文件>` 核对已发布版本号：当前版本已高于它时，后续不兼容改动沿用当前版本号且不保留中间版本兼容，也不另加 `!`。
- 开发构建的旧布局只由开发脚本清除：同一提交里递增 `scripts/dev-data.json` 对应类别的修订号（新类别登记在 `scripts/dev-data.mjs` 的 `KINDS`）；正在运行的开发脚本不会重载自身，在回复里提醒用户重启 `start.bat`。
- IPC 协议沿用版本号再改时，开发机上按旧布局安装的特权服务无法被版本号检出，在回复里提醒用户以管理员权限重新安装服务。
