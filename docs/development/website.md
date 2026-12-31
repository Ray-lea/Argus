# 官网与发行镜像

本页说明官网 `argustask.com` 与发行镜像的组成、页面内容、构建与部署，以及面向搜索引擎和语言模型的输出、邮件与软件源清单。

## 站点组成

`argustask.com` 使用 Workers Static Assets 托管官网、文档和更新清单。开启 `ARGUS_EDGE_ENABLED` 后，下载服务从 R2 读取当前通道的程序文件，另一个 Worker 提供统计接口并定时巡检。区域上还有一条按 `Accept` 改写路径的规则，见[搜索引擎与语言模型](#搜索引擎与语言模型)。

服务配置在 [`website/`](../../website/)，构建产物位于 `target/official-web/dist/`。各域名提供的内容：

| 域名 | 内容 |
| --- | --- |
| `argustask.com` | 十一语言首页、下载、更新日志、政策、中英文稳定版与开发版文档、文档搜索、`/llms.txt` 和 `/.well-known/security.txt` |
| `www.argustask.com` | 永久跳转到主域名的相同路径 |
| `dl.argustask.com` | 按版本提供安装包、免安装版、`SHA256SUMS.txt` 和各语言的更新内容文件 `release-notes.<语言>.json` |
| `update.argustask.com` | `latest.json`、`beta.json` 及 0.9.0 起的 `latest-v2.json`、`beta-v2.json`，缓存时间为两分钟 |
| `api.argustask.com` | 开启后，`/v1/project` 提供项目统计、当前稳定版与测试版版本号和最近一次巡检状态 |

主域名的首页含常见问题与交互演示，`/llms.txt` 供语言模型读取。早先的 `/questions/` 地址永久跳转到首页的常见问题。

## 页面内容

各部分内容的来源如下：

| 内容 | 来源 |
| --- | --- |
| `/docs/`、`/en/docs/` | 稳定版标签（稳定版标签尚无 `docs-en/` 时，`/en/docs/` 回退到开发版提交） |
| `/docs/dev/`、`/en/docs/dev/`、下载页的系统要求、链接预览图 | 部署时读取的同一 `main` 提交 |
| 首页数据 | 见[采样说明](../../website/src/data/README.md) |
| 首页、下载页和更新日志页的版本说明 | 稳定版标签中各语言的 `changelog/<语言标签>.md` |
| 提交统计 | 开发版提交 |
| GitHub 星标、复刻与下载次数 | 构建时读取 GitHub API，启用统计接口后由官网获取最新快照 |

首页顶部的**查看更新内容**链接到当前语言的**更新日志**页，定位到首页显示的版本。首页下方保留近期版本的摘要。

稳定版标签缺少某种语言时，取 `main` 提交中该语言已发布版本的条目。

本地预览每小时最多读取一次 GitHub API，读取失败时沿用上次结果；没有结果时，首页不显示星标、复刻与下载次数。

启用统计接口后，浏览器从 `api.argustask.com` 读取项目快照，更新页头与首页并写入本地存储。请求省略 Cookie 和来源页面地址，五分钟内复用结果。接口离线时保留构建和本地快照中较新的数字。数据处理方式见[隐私政策](../../PRIVACY.md)。

下载页采用与页头相同的架构判断。浏览器报告 Windows ARM64 时，安装版和免安装版优先显示 ARM64 文件，其他情况优先显示 x64。每个文件均保留官方地址、相同文件的 GitHub 链接和 SHA-256。

### 文档

文档使用 Fumadocs，提供中文与英文两套。搜索索引只包含文档，在 Web Worker 中下载与搜索。中英文的稳定版与开发版分别导出精简索引：`docs-search/` 下的 `stable.json`、`dev.json`、`en-stable.json` 与 `en-dev.json`。

文档页加载完成后，在浏览器空闲时预先下载当前语言与版本的索引，首次搜索无需等待；其他页面在打开搜索框时才下载。索引允许过期后先用旧副本再后台更新（`stale-while-revalidate`），格式不符时绕过缓存重新下载。

搜索按所选版本进行；清除版本筛选时同时搜索两版，两版各占一半结果名额，正在阅读的版本在前。文档侧栏顶部可切换到另一版本的同一篇。官网与文档共用跟随系统、浅色和深色的主题偏好。

文档引用的图片在构建时随页面复制，由 Fumadocs 与页面一同打包，带尺寸并按内容命名。按主题提供的截图（`<picture>`）显示为与站点当前主题相同的一张；页面的 Markdown 副本只保留浅色的一张，链接到 GitHub 上的原文件。

### 更正已发布的文档

稳定版文档的内容随版本标签固定。已发布的步骤会损坏系统或造成其他损失、不能等到下个版本更正时，在 `website/docs-corrections.json` 中按标签列出页面，构建时改用开发版提交中的同一页：

```json
{
  "v0.9.2": ["docs/guide/troubleshooting.md", "docs-en/guide/troubleshooting.md"]
}
```

只列出仍与该版本相符的页面，不包括已写入未发布功能的页面。更正合入 `main` 后，手动运行[部署工作流](#部署工作流)。条目只对所列标签生效，发布下个版本后即可删除。

### 多语言

官网支持 11 种语言：简体中文、繁体中文、英文、西班牙文、德文、日文、韩文、法文、俄文、土耳其文和乌克兰文。详细文档提供简体中文（`/docs/`）与英文（`/en/docs/`）：简体中文与繁体中文页面的文档入口指向中文文档，其余语言指向英文文档。各语言 README 顶部互相链接。

每种语言有独立网址，简体中文不带前缀。首次从站外打开无语言前缀的首页、下载页、更新日志、隐私政策或安全政策时，官网按浏览器语言顺序选择第一个支持的版本，均不支持时使用英文。自动匹配只执行一次，保留查询参数和锚点。无法保存匹配记录时留在当前页面。

手动选择语言后，官网优先使用该选择。从站外打开根地址时仍会进入手动选定语言的首页。带语言前缀的链接、文档、站内跳转、刷新和后退均保留请求的页面。若页面与偏好语言不同，页头会提示对应版本。已关闭的语言提示不会触发自动切换。

更新日志正文使用各语言自己的译文。缺少译文时，繁体中文页面回退为简体中文，其余语言回退为英文，并在正文前说明。日期与页面控件按所选语言显示。

## 构建与部署

本地开发运行仓库根目录的 `start-website.bat`，默认地址为 `http://localhost:4321`。开发服务器将工作区的 `docs/` 与 `docs-en/` 分别映射到 `/docs/dev/` 与 `/en/docs/dev/`，保存后可在浏览器查看；`/docs/` 与 `/en/docs/` 保留稳定版文档。

依次运行 `start-website.bat build` 和 `start-website.bat preview`，可预览完整的静态站点。目录分工、本地预览和浏览器检查命令见 [website/README.md](../../website/README.md)。

### 构建

在具有完整发行标签的检出目录执行以下命令：

```powershell
pnpm install --frozen-lockfile
pnpm site:build
pnpm site:check
```

Next.js 以经校验的发行数据静态导出下载页和版本信息，构建脚本再为每个页面写入只允许其内联脚本哈希的内容安全策略。

### 发行镜像

镜像构建按公开的 SHA-256 核对安装包和免安装程序。稳定版与测试版通道的安装包和更新说明都要通过 Minisign 和 [ML-DSA-65 签名](release.md#后量子签名)校验。构建读取客户端的 `updater.pqRequired` 配置，缺少任一签名时中止构建。

默认静态部署遵循 [Cloudflare 单文件限制](https://developers.cloudflare.com/workers/platform/limits/)，超过 25 MiB 的文件跳转到相同版本的 GitHub 发行文件。启用 R2 后，两个通道的 EXE 均由下载 Worker 提供，更新说明与校验值继续使用静态资源。GitHub 保留历史发行文件。

构建产物 `release.json` 保留两个通道的下载元数据，同一版本只上传一份。发布前按文件大小和 SHA-256 重新核对缓存中的 EXE。对象键包含哈希、版本和文件名。下载 Worker 按发布清单读取对象，支持 HEAD、ETag、If-Range 和单段 Range 请求。公网校验覆盖两个通道的文件大小、SHA-256 和分段响应。

测试版文件缺失或损坏会使下载镜像阶段失败，后续更新清单与官网部署随之停止。

固定地址形如 `dl.argustask.com/latest/Argus_x64-setup.exe`。架构可换为 `arm64`，去掉 `-setup` 即为免安装版。这些地址临时跳转到稳定版的版本化地址。跳转和错误响应均禁用缓存，安装包按哈希在边缘缓存，浏览器重用前须复核。

文件离开两个通道后保留 24 小时供续传。重复部署沿用原截止时间。到期后旧地址跳转到 GitHub，巡检通过后清理专用桶中已过期的程序文件。撤回版本立即返回 410，省略过渡期。

### 部署

静态服务配置为 `website/cloudflare/<服务>.jsonc`。依次部署 `downloads`、`updates`、可选的 `api`、`site` 和 `www`，每一步使用 `node website/scripts/verify.mjs <服务>` 从公网验证结果，再继续下一步。新版本在 Cloudflare 上生效需要一些时间，每项验证最多等待约 3 分钟。官网页面须与本次构建逐字节一致。

部署前可先试运行：

```powershell
pnpm dlx wrangler@4.156.2 deploy --dry-run --config website/cloudflare/site.jsonc
```

正式部署使用相同命令，去掉 `--dry-run`。

撤回发布后，将撤回的版本号加入 `ARGUS_WITHDRAWN_VERSIONS`，用逗号分隔且省略前缀 `v`。从最新正式发布重新运行构建与部署，并清除撤回文件的缓存。

### 启用镜像和统计服务

预先创建私有 R2 Standard 桶 `argustask-releases`、D1 数据库 `argustask-counts`、一个 KV 命名空间和 `argustask-api` Worker。将数据库和命名空间 ID 分别写入仓库变量 `ARGUS_COUNTS_ID`、`ARGUS_STATS_ID`。保持 R2 的公开访问关闭。

为 `argustask-api` 配置 Secret `ALERT_TO`，填入已验证的收件地址，为 `monitor@argustask.com` 配置发信权限。可选的 Worker Secret `GITHUB_READ_TOKEN` 仅用于读取公开仓库，适合匿名接口额度紧张时使用。

部署令牌还需具备新 Worker 的编辑权限、专用桶的写入权限、D1 建表权限以及绑定所需权限。配置完成后将仓库变量 `ARGUS_EDGE_ENABLED` 设为 `true`。关闭此变量并重新部署可恢复静态下载和构建时统计，独立的 API Worker 须另行停用定时触发器。

启用边缘服务前，在 GitHub 仓库的 **Settings → Secrets and variables → Actions → Secrets** 中设置 `ARGUS_EDGE_POLICY`。配置字段见[访问限制和 R2 预算](#访问限制和-r2-预算)。试打包使用本地占位 ID 和测试参数，将配置保存在 `target/official-web/edge/`。完成官网构建后，在仓库根目录运行以下命令。

```powershell
$env:WRANGLER = 'wrangler@4.156.2'
$env:ARGUS_EDGE_ENABLED = 'true'
node website/scripts/deploy.mjs downloads --dry-run
node website/scripts/deploy.mjs api --dry-run
```

试打包后运行 `node website/scripts/check-edge.mjs --seed`，将校验过的文件写入本地 R2 并初始化本地 D1。在两个终端分别执行以下两条命令。

```powershell
pnpm dlx wrangler@4.156.2 dev --local --config target/official-web/edge/downloads.json --persist-to target/official-web/edge/test-state --port 18787 --inspector-port 19218
pnpm dlx wrangler@4.156.2 dev --local --config target/official-web/edge/api.json --persist-to target/official-web/edge/test-state --port 18788 --inspector-port 19219
```

运行 `node website/scripts/check-edge.mjs` 核对整包和分段下载。构建前设置 `ARGUS_EDGE_ENABLED=true`，启动官网预览后运行 `node website/scripts/check-downloads.mjs <预览地址>`。脚本检查各语言首页和下载页的官方来源声明、从首页到下载页的跳转、安装包选择及统计接口的离线回退。

### 巡检和计数

统计 Worker 每五分钟检查官网、文档、四份更新清单、GitHub 通道、各语言说明、当前程序文件和缓存策略。连续失败次数达到配置值时发送一次邮件，恢复后再通知一次。夜间工作流另从 GitHub 运行 `node website/scripts/monitor.mjs --nightly`，从外部核对生产服务，巡检结果过期时报告失败。

星标和复刻数每五分钟刷新，GitHub 发行下载数每十五分钟刷新。D1 按文件累计镜像开始返回整包的 GET 请求，每小时汇总。HEAD、分段请求和发布校验不计入整包请求。此数值与 GitHub 下载数分开显示，下载中途取消仍计一次。统计接口从 KV 读取快照，上游故障时沿用上次成功的数字。

在 Cloudflare 的 **Workers & Pages → argustask-api → Settings → Variables and Secrets** 中添加类型为 **Secret** 的 `GITHUB_READ_TOKEN`，用于读取 GitHub 统计。使用仅限本仓库的细粒度令牌，授予 Contents 和 Metadata 只读权限。令牌只发送给 GitHub 的两个统计接口。部署工作流使用的临时令牌留在 GitHub Actions 中。

未配置令牌时，GitHub 按出口 IP 计算匿名额度。查看 Worker 的 `github-refresh` 日志可以核对请求类型、认证状态、HTTP 状态码、剩余额度和重置时间。若返回 403 且 `remaining` 为 0，两个统计接口都等到额度重置后再请求。等待期间继续检查下载服务、汇总镜像计数，GitHub 统计保留原值和成功时间。切换至认证访问后，下一轮巡检可直接使用新额度。

私有桶的 `monitor/state.json` 记录下一次可请求的时间和仓库的 ETag。GitHub 返回 304 时，保留星标和复刻数并更新核对时间。对照公开接口的 `checked`、`downloadsChecked` 和 `health.checked`，分别确认仓库信息、发行下载数和巡检本身的时间。

部署时，GitHub Actions 会取一次统计快照。接口和巡检按仓库信息、发行下载数分别比较快照和缓存的时间，采用较新的结果。发布快照不会改变巡检的健康状态。

### 访问限制和 R2 预算

生产参数统一保存在 GitHub Actions 仓库 Secret `ARGUS_EDGE_POLICY`，值为一个 JSON 对象。所有字段都使用正整数，名称和范围由 [policy.mjs](../../website/workers/policy.mjs) 校验。缺项、未知字段、越界或大文件限速高于下载总限速时停止发布。

| 字段 | 用途 |
| --- | --- |
| `downloadPerMinute`、`largePerMinute`、`apiPerMinute` | 分别限制下载总请求、整包与大分段请求、统计接口请求 |
| `largeBytes` | 超过该字节数的单段请求计入大文件限速 |
| `dailyReads`、`storageBytes` | 下载服务每日回源预留次数、上传前的桶容量上限（字节） |
| `warningPercent`、`alertFailures`、`staleMinutes` | 回源预警百分比、邮件告警的连续失败次数、夜间检查允许的巡检结果时长（分钟） |

修改后从 `main` 重新运行官网发布工作流。部署时生成限速绑定，容量上限用于上传前的检查，两个 Worker 分别以加密 Secret `EDGE_LIMITS` 接收所需字段。临时部署文件在操作结束后清理。夜间检查直接读取仓库 Secret，本地未设置时使用测试参数。不要把生产值写入公开文件或执行日志。

下载服务和统计接口按来源 IP 在各 Cloudflare 节点限速，IPv6 按 /64 合并。超限返回 429，60 秒后重试。地址仅用于限速，不写入下载计数表。

下载服务先查边缘缓存。需要访问 R2 时，D1 按 UTC 日期原子预留读取次数，HEAD 和单段请求各预留一次，整包回源和填充缓存合计预留两次。达到预警比例后纳入巡检告警。额度用尽、配置无效或预算查询失败时，未命中缓存的请求临时跳转到同版本的 GitHub 文件。

专用桶使用 Standard 存储，关闭公开域名。发布前按桶内现有对象和待上传文件合计大小，超过容量预算或清单不完整时停止上传。预算覆盖本项目的下载回源与发布存储，账户其他资源和运维操作单独核对。

### 部署工作流

工作流通过 `website/scripts/deploy.mjs` 调用固定版本的 Wrangler。对 429、部分 5xx 网关错误及明确的连接超时，最多尝试三次，间隔 5 秒、15 秒。认证、权限与配置错误立即终止；部署成功后，仍逐阶段进行公网校验。

GitHub Actions 使用 Secret `CLOUDFLARE_API_TOKEN` 和变量 `CLOUDFLARE_ACCOUNT_ID`。部署令牌对四个静态服务和启用后的 `argustask-api` 使用 `Individual Workers Editor`，对 `argustask.com` 使用 `Workers Routes Write`。

镜像部署使用 `argustask-releases` 的对象读写权限。REST 列表接口返回 403 时，脚本按 [R2 的令牌规则](https://developers.cloudflare.com/r2/api/tokens/#get-s3-api-credentials-from-an-api-token)在内存中生成同一令牌的 S3 凭据，调用运行器上的 AWS CLI 查询和上传。任一接口返回的清单不完整或预计用量超限时，部署停止。

`ARGUS_WEBSITE_DEPLOY=true` 时，GitHub Release 发布完成后调用 [`website.yml`](../../.github/workflows/website.yml)；也可从 Actions 对 `main` 手动部署。工作流只从 `main` 或版本标签发布，来源不符或缺少令牌、账户 ID 时，在构建前终止。

## 搜索引擎与语言模型

页面的标题、描述、规范地址、语言互链和结构化数据在构建时生成。结构化数据按页面声明：

- 首页声明网站、应用及常见问题
- 下载页声明应用
- 文档页声明文章与面包屑

开发版中稳定版也有的页面，以稳定版为规范地址；只在开发版中的页面，以自身为规范地址。站点地图只列出规范地址，并以发布日期或文档最后提交日期标注更新时间。

文档的描述取正文第一段，截至 150 字以内的最后一个完整句子。

### 供工具读取的文件

`/llms.txt` 按 [llms.txt](https://llmstxt.org/) 的格式汇总首页的介绍、与任务管理器的差异、常见问题和英文稳定版各文档的 Markdown 地址，并在末尾列出中文文档入口。内容取自首页与文档的数据，随构建更新。`/llms-full.txt` 是英文稳定版文档全文。

中英文各文档的 Markdown 副本（`/llms.mdx/docs/…/content.md` 与 `/llms.mdx/en/docs/…/content.md`）供工具读取，响应头 `X-Robots-Tag: noindex` 使副本不出现在搜索结果中。

`robots.txt` 允许抓取全部页面，仅排除 Next.js 的导航数据文件和下文的 `index.md`。它按 [Content Signals](https://contentsignals.org/) 声明 `ai-train=yes, search=yes, ai-input=yes`：内容可用于搜索、AI 回答和 AI 训练，与提供 `/llms.txt` 的用意一致。

### Markdown 协商

请求头 `Accept` 含 `text/markdown` 时，页面的地址返回该页的 Markdown。

Cloudflare 的 Markdown for Agents 仅限 Pro 及以上套餐；Worker 的 `run_worker_first` 在 Free 额度用尽后对匹配的请求返回 429，会使整站不可用。因此，构建时由 `website/scripts/markdown.mjs` 在每个页面旁写入 `index.md`：

- 文档沿用 `/llms.mdx/` 下的副本。
- 其他页面转换 `<main>` 的内容，跳过控件、隐藏元素和带 `data-markdown="skip"` 的交互演示。
- 开头的 YAML 写明标题、描述和地址。

`_headers` 为页面和副本加上 `Vary: Accept`。请求由区域上的一条 URL 重写规则转到 `index.md`，创建方法见[创建 URL 重写规则](#创建-url-重写规则)。

不带结尾斜杠的地址先由静态资源服务跳转到带斜杠的地址，再按该规则改写。部署后的 `site` 校验以 `/en/download/` 检查协商结果；规则缺失时只输出警告，不中止部署。

新增页面时同样会生成副本，含交互演示的区块加 `data-markdown="skip"`。

### 创建 URL 重写规则

> [!IMPORTANT]
> 该规则不随部署发布，须在官网部署出 `index.md` 之后创建一次。先于部署创建时，Markdown 请求会得到 404。

在 Cloudflare 控制台的 `argustask.com` 区域中，按以下步骤创建 URL Rewrite Rule：

1. 依次选择 **Rules → Overview**，再选择 **Create rule → URL Rewrite Rule**。
2. 匹配方式选择 **Custom filter expression**，在 **Edit expression** 中填入以下表达式。表达式限定主域名，避免改写同一区域下 `dl`、`update` 与 `www` 的请求。

   ```text
   http.host eq "argustask.com" and any(http.request.headers["accept"][*] contains "text/markdown") and ends_with(http.request.uri.path, "/")
   ```

3. **Path** 选择 **Rewrite to → Dynamic**，填入以下表达式；**Query** 保持不变。

   ```text
   concat(http.request.uri.path, "index.md")
   ```

## 邮件与分发清单

`contact@argustask.com` 接收一般联系，`security@argustask.com` 接收私密漏洞报告。两个地址通过 Cloudflare Email Routing 转发至已验证的收件箱，目的地址在 Cloudflare 中管理。

`website/public-settings.json` 中的 `emailRoutingVerified` 控制各语言页脚、安全报告页和 `security.txt` 的邮件入口。`security.txt` 的有效期在构建时刷新。

构建同时复用 `scripts/lib/packages.mjs` 在 `target/official-web/dist/packages/` 生成 WinGet（1.28.0，默认 `en-US` 并附 `zh-CN`）和 Scoop 清单草案。清单使用版本化的上游 URL 与对应文件的 SHA-256。WinGet 清单可用 `node scripts/packages.mjs validate <清单目录>` 核对，自动提交配置见[发布到 WinGet](release.md#发布到-winget)。软件源审核合并并验证安装后，再公布相应安装命令。
