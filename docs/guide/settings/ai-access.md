# AI 访问

本页说明设置页 **AI 访问**分组：允许本机的 AI 客户端通过 MCP 只读查询 Argus 的数据，在客户端中添加 Argus 的方法（交给 AI 客户端自行配置或手动添加），可查询与不提供的数据，以及无法查询时的提示。

## 开关与状态

**允许 AI 客户端访问**默认关闭。开启后，Argus 在本机创建一个仅供当前 Windows 用户访问的命名管道，供 AI 客户端查询；关闭后立即移除该管道。管道不接受其他计算机的连接。

AI 客户端只能读取数据，不能结束进程、更改服务、启动项或设置。进程与性能读数取自最近一次采样，历史工具查询已保存的记录，服务与启动项在查询时读取当前列表。查询不会让 Argus 额外采样。

关闭时，下方的访问状态与添加方式收起，开启后展开。**访问状态**卡片显示开关是否生效，以及 Argus 本次启动后最近一次被查询的时间和发起查询的客户端。无法创建管道时显示错误代码，关闭后重新开启即可重试。

## 在 AI 客户端中添加 Argus

AI 客户端以 stdio 方式启动 `argus.exe --mcp`。该进程不显示窗口，不请求管理员权限，经标准输入输出与客户端通信，再向正在运行的 Argus 查询。查询期间 Argus 须保持运行，可在托盘中常驻。

可执行命令或编辑文件的 AI 客户端（例如编程助手）可自行完成配置：

1. 在设置页的 **AI 访问**分组中，开启**允许 AI 客户端访问**。
2. 单击**交给 AI 配置**卡片中的**复制指令**，把指令发送给该 AI 客户端。指令写明了服务器名称 `argus`、stdio 方式、程序路径与参数，并请客户端写入自身的 MCP 配置。
3. 按客户端的说明重新加载 MCP 服务器。

客户端无法修改自身配置时，手动添加：

1. 在设置页的 **AI 访问**分组中，开启**允许 AI 客户端访问**。
2. 单击**客户端配置**卡片中的**复制配置**，把内容合并到 AI 客户端的 MCP 配置文件中。客户端只需填写命令时，单击**复制命令**。
3. 重新启动 AI 客户端，或在其中重新加载 MCP 服务器。

复制的配置与以下示例类似，程序路径以卡片中显示的为准：

```json
{
  "mcpServers": {
    "argus": {
      "command": "C:\\Program Files\\Argus\\argus.exe",
      "args": ["--mcp"]
    }
  }
}
```

免安装版的路径即程序所在的位置，移动程序后须重新复制配置；管理员运行与[替换的任务管理器入口](task-manager.md)自动指向对应的主程序路径。

## 可查询的内容

AI 客户端可调用以下工具：

| 工具 | 内容 |
| --- | --- |
| `get_overview` | CPU、内存、磁盘、网络适配器、GPU、NPU 与电池的当前读数，进程数量、疑似泄漏，以及历史记录的时间范围 |
| `get_hardware` | Windows 版本、处理器规格与各核心的温度、主板风扇转速、内存插槽与时序、GPU 与 NPU 读数、磁盘温度、网卡收发链路速率和电池容量等 |
| `list_processes` | 按 CPU、内存、磁盘、网络、GPU 或 NPU 占用排序的进程，可按名称筛选，或按程序合并 |
| `get_process` | 单个进程的路径、发布者、版本与数字签名、父进程与子进程、任务栏窗口标题、资源占用，以及是否以管理员身份运行、已暂停或处于效率模式 |
| `list_history_metrics` | 一段时间内记录了哪些读数 |
| `get_history_series` | 最多 8 项读数或指定名称的网卡收发速率在一段时间内的平均值与最大值，最多 200 个点 |
| `find_history_events` | 历史记录中 CPU、内存、GPU、NPU、磁盘、网络占用或 CPU 温度较高的时段，以及占用最多的程序 |
| `get_history_processes` | 一段时间内各进程的平均或峰值 CPU、峰值内存、磁盘与网络总量、GPU 与 NPU 平均利用率 |
| `get_process_history` | 一个进程的 CPU、内存、磁盘、网络、GPU 或 NPU 占用在一段时间内的变化，最多 200 个点；已结束的进程也可查询 |
| `get_history_moment` | 某一时刻记录的系统读数与 CPU 占用最高的进程 |
| `list_services` | Windows 服务的状态、启动类型与进程 ID，可按状态或名称筛选 |
| `list_startup_items` | 启动项的名称、发布者、位置、是否启用、更改时是否需要管理员权限及程序路径 |

Argus 以管理员身份运行时，回答包含 Argus 以该身份读取到的数据，例如普通权限下不可见的计划任务。

### 查询硬件详情

要查看处理器温度，可向 `get_hardware` 传入 `{"section":"cpu"}`。结果分别列出封装、核心和各 CCD 的温度，以及 AMD 处理器的控制温度。限制原因中的 `active` 表示当前生效，`occurred` 表示硬件曾记录过该限制。主板风扇转速也在这一组中。

`section` 还可指定 `system`（系统）、`memory`（内存）、`graphics`（GPU 与 NPU）、`disks`（磁盘）、`network`（网络）或 `batteries`（电池）。省略该参数或传入 `all` 可一次查询全部分组。内存温度按传感器列出，顺序与插槽顺序不一定一致。

硬件读数来自最近一次采样，`sampleAgeSeconds` 表示距采样已过的秒数。查询不会开启传感器或提高权限。处理器的 `sensorState` 为 `disabled` 表示采样时未启用[内核传感器](kernel-sensors.md)，`pending` 表示正在等待读数，`driverUnavailable` 表示驱动不可用，`unsupported` 表示不支持。

没有相应设备时列表为空。`null` 表示读数不可用。缺少完整的采样间隔时，网卡收发速率和 GPU 使用率可能为 0。电池的 `rateMilliwatts` 为负数时表示正在放电。

`get_overview` 和 `get_hardware` 均用 GPU 的 `watts` 表示实测功耗。仅有功耗预算占比时，`watts` 为 `null`，百分比见 `powerBudgetPercent`。

### 查询历史记录

历史工具读取[数据与历史](data.md)中保存的记录。关闭**记录历史**后，仍可查询已保存的记录。

`get_process_history` 只能查到历史保留的进程。默认每帧只记录占用较高的约 20 个进程，占用较低的进程在部分时段没有读数，或完全查不到。要保留更多进程，在**设置 → 数据与历史**中把**每帧记录的进程**改为约 40 个或全部活跃进程，更改后开始生效，已保存的记录不会补全。

要查看一张网卡的接收与发送速率，可向 `get_history_series` 传入 `{"adapter":"Wi-Fi"}`。名称须与 `list_history_metrics` 在同一时段列出的 `label` 完全一致。结果包含网卡名称与两项速率，单位为字节每秒。

多张网卡同名，或所选时段只记录了接收和发送中的一项时，改用 `keys` 指定所需读数的键，不传 `adapter`。网卡改名后，读数的键保持不变。一次最多查询 8 个键。

## 不提供的数据

以下数据不通过 AI 访问提供：

- 进程的命令行与运行账户。
- 网络连接、IP 地址与 MAC 地址。
- 硬件序列号，以及磁盘详细信息中的 SMART 属性与健康日志。系统概况仍提供磁盘的型号、容量、卷与介质类型。
- 进程打开的句柄与文件占用。系统概况与进程回答仅提供句柄数量。
- 服务与启动项的命令行参数和登录账户。

路径中当前用户的文件夹以环境变量代替，例如 `%LOCALAPPDATA%\Microsoft\OneDrive\OneDrive.exe`。其他账户的用户文件夹写作 `<user>`，网络共享路径中的服务器名称或地址写作 `<host>`。进程、服务与启动项的名称和路径仍可反映已安装的软件。AI 客户端可能把查询结果发送给其使用的模型服务，开启前请确认该客户端的隐私规则。

## 无法查询时的提示

`argus.exe --mcp` 无法从 Argus 取得回答时，以英文告诉 AI 客户端原因：

| 提示 | 原因 | 处理 |
| --- | --- | --- |
| `Argus is not running.` | Argus 未运行 | 启动 Argus |
| `AI access is turned off in Argus.` | **允许 AI 客户端访问**已关闭 | 在设置页开启 |
| `Argus is busy answering another request.` | 正在回答其他客户端的查询 | 稍后重试 |
| `Argus did not answer: it answers only programs of the same Windows user that are not sandboxed.` | AI 客户端以其他 Windows 用户身份运行，或运行在沙盒、低完整性级别中 | 以运行 Argus 的用户身份在沙盒外启动 AI 客户端 |
| `Argus answered in a form this program cannot read.` | 更新后，正在运行的 Argus 与 `argus.exe` 的版本不同 | 重新启动 Argus |
| `Argus has not taken its first sample yet.` | Argus 刚刚启动 | 稍后重试 |

更新 Argus 期间，安装程序替换 `argus.exe` 前会结束正在运行的桥接进程。AI 客户端随即重新启动的桥接进程向标准错误写入 `argus --mcp: Argus is being updated; connect again once the update is done` 后立即退出，不占用正在替换的程序文件。更新完成后，AI 客户端重新连接即可。
