# AI 访问

本页说明设置页 **AI 访问**分组：允许本机的 AI 客户端通过 MCP 只读查询 Argus 的数据，在客户端中添加 Argus 的方法（交给 AI 客户端自行配置或手动添加），可查询与不提供的数据，以及无法查询时的提示。

## 开关与状态

**允许 AI 客户端访问**默认关闭。开启后，Argus 在本机创建一个仅供当前 Windows 用户访问的命名管道，供 AI 客户端查询；关闭后立即移除该管道。管道不接受其他计算机的连接。

AI 客户端只能读取数据，不能结束进程、更改服务、启动项或设置。进程与性能读数取自最近一次采样，历史工具查询已保存的记录，服务与启动项在查询时读取当前列表。查询不会让 Argus 额外采样。

**访问状态**卡片显示开关是否生效，以及 Argus 本次启动后最近一次被查询的时间和发起查询的客户端。无法创建管道时显示错误代码，关闭后重新开启即可重试。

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

免安装版的路径即程序所在的位置，移动程序后须重新复制配置。以管理员身份运行时，配置中的路径仍为安装位置的 `argus.exe`。

## 可查询的内容

AI 客户端可调用以下工具：

| 工具 | 内容 |
| --- | --- |
| `get_overview` | CPU、内存、磁盘、网络适配器、GPU 与电池的当前读数，进程数量、疑似泄漏，以及历史记录的时间范围 |
| `list_processes` | 按 CPU、内存、磁盘、网络或 GPU 占用排序的进程，可按名称筛选，或按程序合并 |
| `get_process` | 单个进程的路径、发布者与版本、父进程与子进程、资源占用，以及是否以管理员身份运行、已暂停或处于效率模式 |
| `list_history_metrics` | 一段时间内记录了哪些读数 |
| `get_history_series` | 最多 8 项读数在一段时间内的平均值与最大值，最多 200 个点 |
| `find_history_events` | 历史记录中 CPU、内存、GPU、磁盘、网络占用或 CPU 温度较高的时段，以及占用最多的程序 |
| `get_history_processes` | 一段时间内各进程的平均或峰值 CPU、峰值内存、磁盘与网络总量、平均 GPU |
| `get_history_moment` | 某一时刻记录的系统读数与 CPU 占用最高的进程 |
| `list_services` | Windows 服务的状态、启动类型与进程 ID，可按状态或名称筛选 |
| `list_startup_items` | 启动项的名称、发布者、位置、是否启用、更改时是否需要管理员权限及程序路径 |

历史工具读取[数据与历史](data.md)中保存的记录。关闭**记录历史**后，仍可查询已保存的记录。

Argus 以管理员身份运行时，回答包含 Argus 以该身份读取到的数据，例如普通权限下不可见的计划任务。

## 不提供的数据

以下数据不通过 AI 访问提供：

- 进程的命令行、窗口标题与运行账户。
- 网络连接、IP 地址与 MAC 地址。
- 硬件序列号，以及磁盘详细信息中的 SMART 属性与健康日志。系统概况仍提供磁盘的型号、容量、卷与介质类型。
- 进程打开的句柄与文件占用。系统概况与进程回答仅提供句柄数量。
- 服务与启动项的命令行参数和登录账户。

路径中当前用户的文件夹以环境变量代替，例如 `%LOCALAPPDATA%\Microsoft\OneDrive\OneDrive.exe`。其他账户的用户文件夹写作 `<user>`，网络共享路径中的服务器名称或地址写作 `<host>`。进程、服务与启动项的名称和路径仍可反映已安装的软件。AI 客户端可能把查询结果发送给其使用的模型服务，开启前请确认该客户端的隐私规则。

## 通过 HTTP 读取概览

普通程序可以通过 `GET /api/v1/metrics` 读取 JSON，无需 AI 客户端或 MCP 会话。此接口复用上面的访问开关和现有采样，默认不启动。先开启**允许 AI 客户端访问**并保持 Argus 运行，再以相同 Windows 用户启动：

```powershell
$env:ARGUS_HTTP_TOKEN = [guid]::NewGuid().ToString('N')
$env:ARGUS_HTTP_TOKEN
& .\argus.exe --metrics-http
```

保存生成的令牌，在另一个终端中请求：

```powershell
$token = Read-Host '输入启动接口时生成的令牌'
Invoke-RestMethod http://127.0.0.1:17831/api/v1/metrics -Headers @{ Authorization = "Bearer $token" }
```

响应的 `schemaVersion` 为 `1`，`metrics` 是与 `get_overview` 相同的概览，包含 CPU、内存、磁盘、网络和 GPU 数据。未测得的温度保持 `null`，不会补成零。没有有效令牌返回 `401`；Argus 未运行、访问开关关闭或暂时无法回答时返回 `503`，不返回伪造的数据。

`ARGUS_HTTP_TOKEN` 必须至少包含 32 个 ASCII 字母或数字。`ARGUS_HTTP_BIND` 默认是 `127.0.0.1:17831`，只接受固定端口的回环地址；请求的 `Host` 必须与绑定地址一致。接口拒绝带 `Origin` 的浏览器请求，不提供写操作。结束桥接进程即停止 HTTP 监听。局域网和远程设备不能直接连接此地址；远程接入需另行配置具有身份验证和 TLS 的网关，不应把令牌放入 URL。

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
