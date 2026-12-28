# 不在计划内的需求

本页列出已评估、目前不纳入 Argus 规划的需求及其原因，供提交 Issue 与拉取请求之前查阅。计划中的工作见[路线图](roadmap.md)。

以下结论取自 Issue、拉取请求与讨论区中的答复，分为四类：

- **超出项目范围**：与本机任务管理器的定位不符。
- **暂不纳入规划**：与定位相关，但目前维护代价过高，或缺少可靠的实现条件。
- **按设计保留**：现有行为是有意的选择，原因见对应的条目。
- **由维护者决定**：界面语言、许可证等事项已有结论，不接受提出变更的拉取请求。

相同的需求无需再次提交。有新的使用场景、测量数据或实现条件时，可在[讨论区](https://github.com/Ray-lea/Argus/discussions)说明，并附上表中对应的编号。

## 超出项目范围

Argus 是 Windows 上的本机任务管理器，读取并管理当前电脑的进程、硬件与系统资源。以下需求属于其他平台或其他类型的软件。

### 平台与远程监控

下表列出其他系统与其他电脑的监控需求：

| 需求 | 原因 | 替代做法 | 讨论 |
| --- | --- | --- | --- |
| Linux 官方桌面版 | 官方支持的平台只规划了 Windows 与 macOS | 参与[社区移植的讨论](https://github.com/Ray-lea/Argus/discussions/611) | [#608](https://github.com/Ray-lea/Argus/issues/608)、[#182](https://github.com/Ray-lea/Argus/issues/182) |
| WSL 2 内的进程、服务与端口 | 位于独立虚拟机的 Linux 内核中，Windows 原生接口无法读取 | 在发行版内查看，例如端口用 `ss -tulnp` | [#329](https://github.com/Ray-lea/Argus/issues/329)、[#381](https://github.com/Ray-lea/Argus/issues/381)、[#342](https://github.com/Ray-lea/Argus/pull/342) |
| 经 SSH 监控远程电脑 | 需要长期维护多个平台的代理程序、界面与历史记录 | 无 | [#615](https://github.com/Ray-lea/Argus/issues/615) |
| Windows 10 22H2 之前的版本 | 低于[最低系统要求](start/install.md) | 升级系统 | [#246](https://github.com/Ray-lea/Argus/issues/246) |

macOS 支持已列入[路线图](roadmap.md)。社区的 macOS 分支稳定之前暂不合入 `main`，进展见 [macOS 社区实现的讨论](https://github.com/Ray-lea/Argus/discussions/610)。

### 对外接口与 AI 操作

其他程序只能以同一 Windows 用户的身份，经本机命名管道或按需启动的 `argus.exe --mcp` 只读查询 Argus。用法见 [AI 访问](guide/settings/ai-access.md)。

以下需求超出这一边界：

| 需求 | 原因 | 替代做法 | 讨论 |
| --- | --- | --- | --- |
| HTTP、REST 或 RPC 查询端点 | 常驻监听会带来长期的鉴权、错误处理与安全维护 | 按需启动 `argus.exe --mcp` | [#262](https://github.com/Ray-lea/Argus/issues/262)、[#630](https://github.com/Ray-lea/Argus/issues/630)、[#272](https://github.com/Ray-lea/Argus/pull/272) |
| 无窗口的引擎模式，或供第三方界面使用的数据与命令通道 | 不增加第二条对外通道 | 使用现有的只读查询，缺少的读数可单独提出 | [#482](https://github.com/Ray-lea/Argus/issues/482) |
| AI 客户端结束进程、修改优先级、启停服务或更改启动项 | MCP 保持只读，系统操作由用户在界面中执行 | 查询后在 Argus 中操作 | [#326](https://github.com/Ray-lea/Argus/issues/326)、[#482](https://github.com/Ray-lea/Argus/issues/482) |

由 AI 客户端提出操作、用户在 Argus 中确认的方案另在 [#651](https://github.com/Ray-lea/Argus/issues/651) 讨论，尚无结论。

### 系统操作与安全防护

下表列出需要新驱动，或属于安全软件与系统配置工具的需求：

| 需求 | 原因 | 替代做法 | 讨论 |
| --- | --- | --- | --- |
| 强制结束受保护进程、修改 PPL 等操作 | 需要新的内核驱动，Argus 只使用现有的特权服务与 PawnIO | 无 | [#376](https://github.com/Ray-lea/Argus/issues/376) |
| 实时监视并拦截新增的启动项 | 属于主机安全防护软件的功能 | 在**启动**页查看与禁用已有的启动项 | [#599](https://github.com/Ray-lea/Argus/issues/599) |
| 网络防火墙 | 超出任务管理器的功能范围 | 无 | [#585](https://github.com/Ray-lea/Argus/issues/585) |
| 创建开机启动项 | **启动**页只管理系统中已有的启动项 | 使用“启动”文件夹或任务计划程序 | [#579](https://github.com/Ray-lea/Argus/issues/579) |

### 其他工具的功能

下表列出由专门工具或第三方程序负责的功能：

| 需求 | 原因 | 替代做法 | 讨论 |
| --- | --- | --- | --- |
| 独立的硬件配置详情页 | 硬件规格已列在**性能**页的各设备中 | 查看**性能**页，或在**关于**页单击**复制诊断信息** | [#631](https://github.com/Ray-lea/Argus/issues/631) |
| 监控游戏的帧率与 1% Low 帧 | 需要持续采集各程序的逐帧呈现事件，属于性能测试工具的功能 | 使用 [PresentMon](https://github.com/GameTechDev/PresentMon) 等性能测试工具 | [#949](https://github.com/Ray-lea/Argus/issues/949)、[#954](https://github.com/Ray-lea/Argus/issues/954) |
| 持续 Ping 指定的地址 | 监控只读取本机数据，不向外部主机持续发送探测 | 无 | [#179](https://github.com/Ray-lea/Argus/issues/179) |
| AI 服务的剩余额度 | 数据由服务商提供，本机没有可靠的来源 | 在对应的 AI 客户端中查看 | [#460](https://github.com/Ray-lea/Argus/issues/460) |
| 本地模型的推理速度 | 不属于任务管理器的核心读数，适用面较窄 | 无 | [#528](https://github.com/Ray-lea/Argus/pull/528) |
| AI 任务的时间轨页面 | 超出任务管理器的功能范围 | 在**历史**页选择区间，或使用**观察进程** | [#585](https://github.com/Ray-lea/Argus/issues/585) |
| 与第三方任务栏悬浮组件协调布局 | 这些组件自行绘制窗口，Argus 不调整其位置与层级 | 用任务栏监控的[偏移](guide/resident-mode.md#偏移)留出空间 | [#565](https://github.com/Ray-lea/Argus/issues/565)、[#517](https://github.com/Ray-lea/Argus/issues/517) |
| 适配自行修改的系统背景与主题 | 不在适配范围内 | 无 | [#788](https://github.com/Ray-lea/Argus/issues/788) |

## 暂不纳入规划

以下需求近期没有开发计划，条件变化后可重新评估。编写实现之前，先在讨论区确认方向。

### 内存清理

一键清理、定时清理、达到阈值时自动清理和悬浮球入口属于同一需求，目前均不内置。Windows 的自动内存管理在一般情况下已经足够；内存长期不足时，宜优先增加物理内存。结论见 [#187](https://github.com/Ray-lea/Argus/issues/187)。

单独的后端实现也不合入：清理系统内存需要额外的特权，标准权限下只会返回错误。如果以后确定设计，特权服务与界面会一并实现，见 [#236](https://github.com/Ray-lea/Argus/pull/236)。

### 硬件读数

下表列出缺少可靠来源或已拆分跟踪的读数：

| 需求 | 原因 | 替代做法 | 讨论 |
| --- | --- | --- | --- |
| 整机总功率 | 外接电源时没有通用的测量接口，CPU 与显卡功耗之和易被当作整机实测值 | 笔记本使用电池时查看**电池功率** | [#194](https://github.com/Ray-lea/Argus/issues/194)、[#510](https://github.com/Ray-lea/Argus/pull/510) |
| 笔记本 EC 控制的风扇与温度 | 寄存器因机型而异且未公开，直接读取可能与固件冲突 | 无 | [#384](https://github.com/Ray-lea/Argus/issues/384)、[#219](https://github.com/Ray-lea/Argus/issues/219)、[#604](https://github.com/Ray-lea/Argus/pull/604) |
| 独立的磁盘守护组件 | 其中的需求已分别跟踪 | 关注 [#144](https://github.com/Ray-lea/Argus/issues/144)、[#458](https://github.com/Ray-lea/Argus/issues/458) 与 [#222](https://github.com/Ray-lea/Argus/issues/222) | [#531](https://github.com/Ray-lea/Argus/issues/531) |

找到可靠的整机功耗测量来源后，可重新评估整机总功率。

### 界面与操作

下表列出已有替代入口，或需要长期维护 GPUI 补丁的界面需求：

| 需求 | 原因 | 替代做法 | 讨论 |
| --- | --- | --- | --- |
| 主窗口的帧率上限与自动降帧 | 需要长期维护 GPUI 帧时钟的补丁，适用面较窄 | 调整[曲线动画](guide/settings/animation.md#曲线动画)，或附测量数据报告具体的卡顿 | [#515](https://github.com/Ray-lea/Argus/issues/515)、[#521](https://github.com/Ray-lea/Argus/pull/521) |
| 鼠标中键自动滚动 | 需要长期维护 GPUI 鼠标捕获与光标的补丁 | 使用滚轮、Shift+滚轮或拖动滚动条 | [#508](https://github.com/Ray-lea/Argus/issues/508) |
| 双击性能曲线收起为小窗 | 常驻读数由桌面监控提供 | 使用[桌面监控](guide/resident-mode.md#桌面监控) | [#492](https://github.com/Ray-lea/Argus/issues/492) |
| 进程页内的概况带折叠按钮 | 设置中已有显示选项 | 更改**设置 → 语言与外观 → 进程概况带** | [#186](https://github.com/Ray-lea/Argus/issues/186) |
| 在 Argus 中再按 Ctrl+Shift+Esc 打开系统任务管理器 | 设置中已有入口 | 使用[临时打开系统任务管理器](guide/settings/task-manager.md#临时打开与恢复) | [#310](https://github.com/Ray-lea/Argus/issues/310) |

### 扩展与其他功能

下表列出其余暂不开展的功能：

| 需求 | 原因 | 替代做法 | 讨论 |
| --- | --- | --- | --- |
| 自定义主题与可运行代码的插件 | 需要长期稳定的扩展接口与权限边界，属于远期规划 | 界面翻译可使用[语言插件](guide/settings/language-plugins.md)；其他需求单独提出所需的读数或组件 | [#493](https://github.com/Ray-lea/Argus/issues/493)、[#649](https://github.com/Ray-lea/Argus/issues/649) |
| 仅提供传感器读数的特权服务 | 收窄[服务权限](guide/settings/permissions.md#特权服务)无法防范已取得管理员权限的程序，且需要不兼容的协议升级 | 无 | [#198](https://github.com/Ray-lea/Argus/issues/198) |
| 应用使用时长统计 | 暂无规划 | 无 | [#265](https://github.com/Ray-lea/Argus/issues/265) |
| 列出其他程序注册的全局快捷键 | Windows 没有公开的用户态接口 | 无 | [#247](https://github.com/Ray-lea/Argus/issues/247) |

## 按设计保留

下表列出改变现有设计的需求，以及保留现状的原因：

| 需求 | 原因 | 替代做法 | 讨论 |
| --- | --- | --- | --- |
| 图表时间轴随阿拉伯文、希伯来文界面镜像 | 时间轴与绘制的曲线方向一致，见[从右到左](development/i18n.md#从右到左) | 造成误解时，附示例开 Issue 讨论 | [#520](https://github.com/Ray-lea/Argus/pull/520) |
| 将页面控件并入标题栏 | 会切碎拖动区域，窄窗口时控件需要分行，见[标题栏与页面栏](design/window.md#标题栏与页面栏) | 无 | [#477](https://github.com/Ray-lea/Argus/pull/477) |
| 关闭 NVML 对 GPU 利用率的补充 | Windows 会少报 CUDA 等计算负载，需要驱动读数补足 | 在 GPU 详情中对照两种来源，见[GPU 统计口径](guide/metrics.md#gpu-统计口径) | [#612](https://github.com/Ray-lea/Argus/issues/612) |
| 独立显卡休眠时仍显示温度与功耗 | 查询驱动会唤醒显卡并增加耗电，见[低功耗状态的显卡](guide/hardware-data.md#低功耗状态的显卡) | 无 | [#219](https://github.com/Ray-lea/Argus/issues/219) |

## 由维护者决定

以下事项已有结论，由维护者统一决定。

### 界面语言

界面语言以现有的 15 种为限，最后加入的是意大利语，见 [#519](https://github.com/Ray-lea/Argus/issues/519)。此后不再新增语言，包括已附完整译文的拉取请求。每种语言都包含界面、安装程序与更新日志的译文，需要随各版本持续更新。

其他语言可由第三方以[语言插件](guide/settings/language-plugins.md)提供，译文由插件作者维护，不收入本仓库。制作方法见[编写语言插件](development/plugins.md)。

`README.md` 与 `readme/` 中的各语言版本只为界面支持的语言提供，不接受其他语言的译本，例如 [#800](https://github.com/Ray-lea/Argus/pull/800)。

现有语言的译文仍可改进：用“翻译问题”模板提交 Issue，或直接修改 `locales/`，规则见[多语言](development/i18n.md)。

### 许可证与官网抓取策略

Argus 继续采用 `AGPL-3.0-or-later`；官网的 `robots.txt` 目前没有按名称封禁特定机构爬虫的计划。结论见 [#779](https://github.com/Ray-lea/Argus/pull/779) 与 [#778](https://github.com/Ray-lea/Argus/pull/778)。

## 提出未列出的需求

未列在本页的需求，先搜索已有的 [Issue](https://github.com/Ray-lea/Argus/issues?q=is%3Aissue)，再按[贡献指南](../.github/CONTRIBUTING.md)提交。较大的改动先开 Issue 确认方向，再编写代码：已经完成的实现同样按项目范围评估。

符合以下任一情况的方案，过去多未采纳：

- 需要新的内核驱动，或经外部脚本、厂商服务绕过现有的特权服务与 PawnIO。
- 引入常驻的监听服务，或在功能未启用时仍持续占用资源。
- 为适用面较窄的功能长期维护 GPUI 补丁。
