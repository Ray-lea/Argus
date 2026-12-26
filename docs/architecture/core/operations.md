# 系统操作

本页说明采集层的系统操作：结束、暂停与恢复进程，设置优先级与效率模式，写出内存转储，启动即时调试器，套用自动规则，读取与管理服务、启动项和登录会话，以及查找占用文件的进程。

## 进程操作

`actions.rs` 的进程操作经 `InstancePolicy`（`open_verified` 与 `open_with_policy`）统一校验 PID 与 `ProcessBirthMs`。句柄始终附带 `PROCESS_QUERY_LIMITED_INFORMATION` 并核对 `GetProcessTimes`：待确认时间戳（`Pending`）直接拒绝，真实内核启动进程的 `0` 时间戳仅匹配 `KernelBoot`，不再将 `0` 当作跳过校验的通配值。

失败结果以无本地化的结构化 `ActionError` 返回，由宿主在 `src-gpui/src/errors.rs` 统一译为界面文案。它不携带任何文字：系统调用的失败只带错误码（`Os { code }` 为 HRESULT，`Shell { code }` 为 `SHFileOperationW` 自有的代码），日志记录错误码，系统消息由界面按错误码查询。支持的操作如下：

- 结束进程或进程树
- 设置优先级
- 设置 I/O 优先级（`ProcessIoPriority`，仅非常低、低与正常）与内存优先级（`ProcessMemoryPriority`）
- 设置可用的核心（CPU 集与 CPU 相关性），见[可用的核心](#可用的核心)
- 开关效率模式（EcoQoS 加低优先级，与系统任务管理器相同）
- 暂停与恢复进程（`NtSuspendProcess`／`NtResumeProcess` 各调用一次，并等待至多 250 ms 确认线程状态）

操作在以下情况下被拒绝：

- 结束和暂停时，拦截关键系统进程。
- 暂停时，另拒绝 `dwm.exe` 与 Argus 特权服务。
- Windows 冻结的进程（`PROCESS_EXTENDED_BASIC_INFORMATION` 的 `IsFrozen`，如后台的应用包），暂停与恢复两个方向都拒绝。

### 由 AI 客户端请求的结束

`ending.rs` 供 `argus --mcp` 结束用户同意的进程，不与 `actions::terminate` 共用判断，任何一项无法读取时拒绝。`EndTarget` 从首次核对到结束持有同一个句柄，条件如下：

- PID、创建时间与映像路径与请求时一致，进程仍在运行。
- 不是关键进程，映像不在 Windows 文件夹中，也不是桌面外壳。
- 与调用进程属于同一用户、同一会话，且未提升。
- 不是 Argus 的程序。
- 不是发起请求的客户端、它的上级进程或它启动的进程。

客户端由桥接进程沿父进程向上查找：父进程须仍在运行且不晚于子进程启动，跳过 cmd、PowerShell 等启动器，到桌面外壳为止。客户端可能由自身的辅助进程启动桥接进程（例如编辑器的扩展宿主），因此继续向上查找连续运行同一映像的父进程，从其中最上层的进程起排除全部子进程。无法读取映像路径的上级进程（例如服务）按进程列表中的映像名比较，同名即视为同一程序。没有仍在运行的父进程，或只找到启动器而其父进程已退出时，拒绝请求。

结束后至多等待 2 秒，仍未退出时返回“正在退出”。

### 可用的核心

`set_cores` 按 `CoreChange` 更改进程的默认 CPU 集（`SetProcessDefaultCpuSets`）与相关性，返回更改后回读的 `CoreLimits`。`CoreChange` 中未列出的一项保持不变，列出但为空的一项取消限制。核心以“每个处理器组一个掩码”表示（`Processors`），空值表示不限制。

更改前核对请求：相关性跨处理器组，或含有不存在的逻辑处理器时拒绝。Windows 对不存在的 CPU 集 ID 同样返回成功，因此不能依赖调用结果判断。

- 相关性：单个处理器组的电脑使用 `SetProcessAffinityMask`。有多个处理器组时，使用 `NtSetInformationProcess(ProcessAffinityMask)` 传入 `GROUP_AFFINITY`，以便选择进程当前所在组之外的处理器组。
- 设置过相关性的进程只留在一个处理器组中。取消限制只能恢复为该组的全部处理器，其他组在进程重新启动后才可用。
- 作业对象限制了相关性时，`SetProcessAffinityMask` 返回成功但不生效。界面比较请求与回读结果，据此提示实际可用的核心。
- 同时设有两种限制时，线程只在交集上运行；交集为空时以相关性为准。

设置 CPU 集只需 `PROCESS_SET_LIMITED_INFORMATION`，设置相关性需要 `PROCESS_SET_INFORMATION`。

### 内存转储

`dump.rs` 写出与系统任务管理器相同的完整内存转储，包含全部内存及其布局、线程与已卸载模块。文件写到临时文件夹的 `<映像名>.DMP`，不覆盖已有文件。

转储先用 `PssCaptureSnapshot` 克隆地址空间并取得线程与句柄，再从快照写出，进程只在拍摄快照时暂停。快照被拒或失败时直接转储，写入期间进程暂停。

两种方式都不读取句柄名称：查询文件句柄的名称可能等待该文件上未完成的同步读写，无限期阻塞。`dbghelp.dll` 在首次转储时从 System32 加载，调用串行进行。

`lsass.exe` 在打开读取内存的句柄之前即被拒绝：安全软件把读取它的内存视为窃取凭据。

### 即时调试器

`debugger.rs` 读取 `AeDebug\Debugger` 登记的即时调试器，以调用者的权限启动它。启动参数按其 printf 格式依次填入 PID、事件句柄与 0（`JIT_DEBUG_INFO` 地址）。子进程只继承该事件句柄（`PROC_THREAD_ATTRIBUTE_HANDLE_LIST`）。

启动前先以完整访问权限打开并校验进程实例，拒绝关键系统进程，以及暂停时同样拒绝的映像。

### 自动规则

`rules.rs` 是规则引擎：按程序名匹配，新进程出现时套用一次，并在进程突发后回缩已见实例集合的容量。`apply_with` 允许宿主的后台线程选择本地或服务执行器；没有启用中的有效规则时，宿主以原子标记直接跳过每轮目标构建与工作线程唤醒。规则或权限来源改变时重新检查，引擎分别统计已应用、受其他限制、权限不足和其他执行失败的次数。

规则依次应用效率模式、CPU 优先级、I/O 优先级、内存优先级与 CPU 核心，每步都校验进程实例，一步失败不影响其余各步。

`rules/cores.rs` 保存核心的含义而非编号（`CoreChoice`）：性能核、能效核、低功耗能效核、大缓存、第几个三级缓存或处理器组，执行时按当前处理器换算为逻辑处理器。逐个选择的核心另存处理器名称与逻辑处理器数，两者与当前处理器不符时不应用。处理器没有所指的部分时，只跳过核心设置。读不出的取值（如更新版本写入的）按“不更改”处理，不影响同一文件中的其他设置。

## 服务、启动项与会话

`services.rs`、`startup.rs` 与 `sessions.rs` 分别读取和管理服务、启动项与登录会话。

### 服务

`services.rs` 通过服务控制管理器（SCM）读取和控制服务。一次 `EnumServicesStatusExW` 取得全部服务的状态。启动类型、路径与描述保存在有效期 60 秒的 `ServiceCatalog` 配置缓存中，名称与描述按界面语言从 MUI 读取。`services::sweep_caches` 定时释放过期缓存，避免单次查询长期驻留数百项服务描述。

服务的操作包括启停服务、修改启动类型和删除服务。删除运行中的服务时，Windows 在服务停止后将其移除。

Windows 服务控制管理器拒绝修改 MSIX 包服务的启动类型时，Argus 可在用户确认后更新注册表。写入前重新核对服务类型及 Windows 启动保护状态，并持有同一服务的句柄。只对未启用启动保护的包服务写入，在同一事务中更新 `Start` 及自动启动所需的 `DelayedAutostart`。

注册表值与服务管理器的当前值不同时，列表显示待生效的启动类型。

### 启动项

`startup.rs`、`startup/packaged.rs` 与 `startup/scheduled.rs` 读取四类启动项：注册表 Run 键、启动文件夹（解析 `.lnk`）、当前账户的应用包启动任务，以及带登录、开机或时间触发器的非系统计划任务。列表显示程序名称、应用包本地化名称或脚本任务名，并保留原始的项目标识或任务路径；计划任务的 `triggers` 保留触发器类型（开机、登录、时间、每天、每周、每月），供界面与 AI 访问显示。

Run 值的命令最多保留 32,767 个字符，即 Windows 允许的命令行长度；超过 4 MiB 的值只列出名称。命令未加引号时，依次把每个空格之前的部分当作程序名查找，与 `CreateProcess` 相同，长度不超过 260 个字符。

`startup/scheduled.rs` 经 `ITaskService` 在标准权限下遍历任务计划程序目录，跳过 `\Microsoft\Windows` 树及 `\Microsoft` 下运行 Windows 系统组件的任务。仅保留至少含一个已启用登录（`TASK_TRIGGER_LOGON`）、开机（`TASK_TRIGGER_BOOT`）或时间（`TASK_TRIGGER_TIME`、`TASK_TRIGGER_DAILY` 等）触发器且带可执行操作的任务。按主体与触发范围区分当前用户、所有用户、SYSTEM 与其他用户。

传统项目按 `StartupApproved` 中的值判断是否启用，应用包结合 AppModel 注册状态、首次激活与用户授权标记判断，计划任务直接读写 `IRegisteredTask` 的启用状态：

- **传统项目**：`StartupApproved` 的值写入启用或禁用标记，禁用时一并写入当时的时间（FILETIME）。
- **应用包启动任务**：写入 `State`；禁用时另写 `LastDisabledTime`（Unix 时间，单位为秒），启用时另写 `UserEnabledStartupOnce`。
- **计划任务**：调用 `IRegisteredTask::SetEnabled` 切换状态；高权限、所有用户、其他账户与 SYSTEM 任务需要管理员权限。

删除操作删去注册表 Run 值、把启动文件夹中的文件移到回收站（并清除其 `StartupApproved` 记录），或调用 `ITaskFolder::DeleteTask` 移除计划任务；删除过程不显示额外系统界面。应用包启动任务不删除。

### 登录会话

`sessions.rs` 用 `WTSEnumerateSessionsExW` 列出有用户登录的会话。每个会话包含会话编号、账户名与域、是否为 Argus 所在的会话，以及是否已断开连接。本地会话管理器在标准权限下返回全部会话。

会话列表首次在启动时读取，此后由独立线程约每 2 秒读取一次。该调用没有超时，采样只取最新结果而不等待。会话列表随快照提供，界面按进程的会话编号归属用户。

`sign_out` 注销某个用户的若干会话。它先重新读取会话列表，只处理仍属于该账户的会话，因为会话编号会被重用。

> [!IMPORTANT]
> 注销 Argus 所在会话以外的会话需要管理员权限。

Argus 所在的会话用 `ExitWindowsEx` 结束，并排在最后；其他会话用 `WTSLogoffSession` 结束。

## 文件占用

`filelock.rs` 以当前账户的权限，通过 Restart Manager 查找打开文件或加载 DLL 的进程。整批查询被拒时二分重试，隔离无法检查的文件。

`handles.rs` 按需枚举系统的 File 句柄，复制后用 `NtQueryObject` 查询类型与名称。文件以文件 ID 匹配（含硬链接），目录及其后代以路径边界匹配。枚举只在辅助进程运行，流式报告进度与匹配项；`HandleSummary` 以结构化的 `HandleScanIssue` 与 `HandleFailure` 返回异常原因，不在采集或服务进程内预翻译文案。
