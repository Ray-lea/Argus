# 隐私政策 / Privacy policy

[简体中文](#简体中文) · [English](#english)

## 简体中文

Argus 在本机处理进程、硬件、网络连接与资源占用数据，设置、历史记录（默认保留 30 天）、程序文件的数字签名校验结果和诊断日志保存在本机。Argus 不内置使用行为遥测、广告追踪或自动崩溃上报，也不会自动上传进程列表、命令行、账户名、文件内容或历史记录。

### 联网功能与控制

| 功能 | 何时联网、访问对象与发送内容 | 控制方式 |
| --- | --- | --- |
| 检查与下载更新 | 自动检查默认开启，启动约 1 分钟后检查，此后每天一次，失败约 6 小时后重试。安装版自动下载更新。自动线路在 GitHub Releases 及其文件分发域名与 Cloudflare 托管的官方镜像（`update.argustask.com` 和 `dl.argustask.com`）之间优先使用近期成功的线路。两者可能同时收到请求，失败后依次尝试配置的代理和内置代理 `gh-proxy.com`、`gh-proxy.org`。0.9.2 及更早版本还会尝试已停用的 `ghfast.top`。选择“仅使用官方镜像”后，应用内更新请求只发往镜像。接收方可获知 IP 地址、请求时间、资源地址（含更新通道、版本或语言）、`Argus/<版本>` User-Agent 及续传字节范围。线路记录和未完成的下载保存在本机。 | 在“设置 → 更新”关闭“自动检查更新”后，仅手动检查触发新的检查；已有下载可能继续完成。选择“下载线路 → 仅连接 GitHub”可停用代理回退，也可指定代理。免安装版同样检查版本，下载由“前往下载”打开浏览器完成。 |
| 安装或升级 PawnIO | 手动开启内核传感器并授权安装或升级驱动时，根据需要从 PawnIO 官方 GitHub Releases 及其文件分发域名下载安装包；接收请求的服务可获知 IP 地址、请求时间、文件地址和 Argus 版本。 | 内核传感器为可选功能；保持关闭即可避免此下载。恢复已保存的设置不会自动下载安装驱动。 |
| 外部链接与反馈 | 单击项目主页、发布页、PawnIO 官网、QQ 群、Discord 服务器或 Telegram 频道链接时，由浏览器或相应应用访问该服务。提交 Issue、群消息、日志或截图时，接收方获得主动提交的内容及相应账号信息。从报告打开 GitHub 表单时，网址含标题与特征码，部分标题含处理器名称或设备型号。 | 由用户打开链接、选择附件并提交。日志可能包含系统与硬件信息，以及与故障有关的实际路径（含用户目录名称），提交前可检查并删去敏感内容。适配报告含硬件型号、BIOS 版本及探测结果，省略序列号、账户名和路径。未适配的 AMD 扩展传感器可附原始表、参考读数、核心与 CCD 编号、SMU 槽位、相对时间、计量间隔和帧状态，可在复制前清空采样。未适配磁盘可附逻辑扇区大小与 SMART 属性，如通电时间和累计写入量。异常读数报告仅在硬件概况外附所选指标、值、单位、来源和状态，视设备附固件、表版本、通道、内存传感器地址、属性编号或磁盘查询时间。报告全文在复制前显示，由用户自行粘贴。公开 Issue 及其附件可被其他人查看。 |

AI 访问默认关闭。开启后，本机同一 Windows 用户的 AI 客户端可只读查询 Argus 读取到的数据，包括进程的命令行与运行账户、打开的文件、窗口标题、网络连接与地址、服务与启动项、硬件信息与序列号，以及历史记录。命令行可能含有密码或令牌。从 0.10.1 及更早版本更新后，须先确认这一范围，Argus 才继续回答。AI 客户端可能把读取的数据发送给其使用的模型服务，适用该客户端的隐私规则。详见 [AI 访问](docs/guide/settings/ai-access.md)。

官网、文档和下载文件由 Cloudflare 托管。访问时，Cloudflare 可处理 IP 地址、请求时间、资源路径和浏览器或客户端标识。文档搜索在浏览器本地执行。通过域名邮箱发送的来信由 Cloudflare 转交维护者。详见 [Cloudflare 隐私政策](https://www.cloudflare.com/privacypolicy/)。

Argus 服务器从 GitHub 获取项目的公开统计数据。浏览器向 Argus 读取统计数据时不附带 Cookie 或来源页面地址。官方下载镜像按文件统计整包下载请求次数，计数时不记录访客标识。

第三方服务按各自的隐私规则处理请求数据：

- GitHub 文件下载、PawnIO 安装包下载及 Issue 反馈：[GitHub 隐私声明](https://docs.github.com/en/site-policy/privacy-policies/github-general-privacy-statement)。
- `gh-proxy.com` 与目前跳转至该站的 `gh-proxy.org`：[GH-Proxy 隐私政策](https://gh-proxy.com/privacy)。自定义代理由其运营方公布隐私规则。代理服务由各自运营方管理，可通过“仅连接 GitHub”避免向更新代理发送请求。
- QQ 群与 QQ 服务：[腾讯产品隐私政策入口](https://www.tencent.com/zh-cn/policies/)中的 QQ 隐私保护指引。
- [Discord 隐私政策](https://discord.com/privacy)。
- Telegram 频道：[Telegram 隐私政策](https://telegram.org/privacy)。手动访问其他网站时，适用该网站公布的隐私政策。

操作说明见[更新设置](docs/guide/settings/updates.md)和[内核传感器](docs/guide/settings/kernel-sensors.md)。隐私问题可通过 [GitHub Issues](https://github.com/Ray-lea/Argus/issues) 联系维护者；涉及漏洞或敏感材料时使用[私密安全报告](https://github.com/Ray-lea/Argus/security/advisories/new)。

## English

Argus processes information about processes, hardware, network connections, and resource usage locally. Settings, history (kept for 30 days by default), the results of checking program files' digital signatures, and diagnostic logs stay on the device. Argus includes no usage telemetry, advertising trackers, or automatic crash reporting, and does not automatically upload process lists, command lines, account names, file contents, or history.

### Network features and controls

| Feature | When it connects, recipients, and data sent | Controls |
| --- | --- | --- |
| Update checks and downloads | Argus checks about a minute after startup, then daily, retrying failures after six hours. Installed copies automatically download updates. Auto prefers a recently successful source among GitHub Releases and its asset hosts and the Cloudflare mirror (update.argustask.com and dl.argustask.com). It may contact both, then try the configured proxy and `gh-proxy.com` and `gh-proxy.org`. Versions through 0.9.2 also tried the retired `ghfast.top`. Official mirror only confines in-app requests to the mirror. Services see the IP address, time, resource URL (channel, version or language), `Argus/<version>` User-Agent and any requested byte range. Argus stores source preferences and partial downloads locally. | Turn off Settings → Updates → Check for updates automatically to make subsequent checks manual; downloads already in progress may finish. Select Download source → GitHub only to disable proxy fallback, or choose a proxy. Portable copies also check for updates and open the browser for downloads. |
| PawnIO installation or upgrade | When kernel sensors are manually enabled and driver installation or upgrade is authorized, Argus downloads required installers from PawnIO's official GitHub Releases and asset delivery domains. Services receiving requests can see the IP address, request time, file URL, and Argus version. | Kernel sensors are optional; leaving them off avoids this download. Restoring saved settings does not automatically download or install drivers. |
| External links and feedback | Clicking the project, release, PawnIO, QQ group, Discord server, or Telegram channel links opens the browser or associated application. Submitting issues, group messages, logs, or screenshots shares the submitted content and associated account information with the recipient. Opening a GitHub form from a report includes the title and code in the address. Some titles include a CPU name or a device model. | The user opens links, selects attachments and submits content. Logs may contain system and hardware information and paths involved in failures, including user directory names. Review and redact sensitive content before submission. Support reports list hardware models, BIOS versions and probe results, omitting serial numbers, account names and paths. For unsupported AMD sensors, optional samples include raw tables, reference readings, core and CCD numbers, SMU slots, relative times, measurement intervals and frame status. Samples can be cleared before copying. Unsupported disk reports can include logical sector size and SMART attributes such as power-on hours and total writes. Incorrect reading reports add one selected metric, value, unit, source and status to the hardware summary. They may include firmware, table version, channel, memory sensor address, attribute ID or disk query time. Users preview the full report before copying and pasting it. Public issues and their attachments are visible to others. |

AI access is off by default. When it is on, AI clients run by the same Windows user on this computer can read what Argus reads: command lines and accounts of processes, open files, window titles, network connections and addresses, services and startup items, hardware details and serial numbers, and recorded history. Command lines can contain passwords or tokens. After an update from version 0.10.1 or earlier, Argus answers AI clients again only once the user has confirmed this. AI clients may send what they read to the model services they use, under those clients' privacy policies. See [AI access](docs/guide/settings/ai-access.md) (in Chinese).

Cloudflare serves the official website, documentation and downloads. It can process the IP address, request time, resource path and browser or client identifier. Documentation search runs in the browser. Cloudflare forwards mail addressed to the project to its maintainer. See the [Cloudflare Privacy Policy](https://www.cloudflare.com/privacypolicy/).

Argus servers fetch public project statistics from GitHub. The browser reads them from Argus without sending cookies or a referrer. The mirror counts full download requests by file, without visitor identifiers.

Third-party services handle request data under their own privacy rules:

- GitHub downloads, PawnIO installer downloads and issue reports: [GitHub Privacy Statement](https://docs.github.com/en/site-policy/privacy-policies/github-general-privacy-statement).
- `gh-proxy.com` and `gh-proxy.org`, which currently redirects there: [GH-Proxy Privacy Policy](https://gh-proxy.com/privacy). Custom proxy operators publish their own privacy rules. Each operator manages its proxy service. Selecting GitHub only avoids sending update requests to proxies.
- QQ groups and QQ services: the QQ Privacy Protection Guidelines linked from [Tencent's product policies](https://www.tencent.com/zh-cn/policies/).
- [Discord Privacy Policy](https://discord.com/privacy).
- Telegram channel: [Telegram Privacy Policy](https://telegram.org/privacy). Other websites opened manually apply their own published privacy policies.

See [update settings](docs/guide/settings/updates.md) and [kernel sensors](docs/guide/settings/kernel-sensors.md) for instructions (in Chinese). Contact the maintainer through [GitHub Issues](https://github.com/Ray-lea/Argus/issues) about privacy, or use a [private security report](https://github.com/Ray-lea/Argus/security/advisories/new) for vulnerabilities or sensitive material.
