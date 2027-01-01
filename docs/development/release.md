# 提交与发布

本页说明 Argus 的持续集成、提交信息与版本号的规范、更新日志的写法和发布流程，以及更新签名、更新通道与安装程序，供贡献者与维护者查阅。

## 持续集成

以下 GitHub Actions 工作流分别负责检查、发布、代码签名验证、官网部署、评论区防护和 issue 整理。Windows 构建与测试使用 `.rust-version` 固定的 MSVC Rust，见[升级 Rust](#升级-rust)。

| 工作流 | 触发方式 | 作用 |
| --- | --- | --- |
| [`check.yml`](#check) | 拉取请求、手动运行、nightly 与发布时调用 | 检查提交信息、依赖安全、文档、格式与文案，运行 Clippy 与测试 |
| [`package.yml`](#package) | 手动运行、nightly 调用 | 构建未签名的测试安装包与免安装程序 |
| [`signing.yml`](signing.md#验证工作流) | `main` 手动运行、发布工作流调用 | 双架构构建、Authenticode 签名、安装与特权副本验证 |
| [`nightly.yml`](#nightly) | 每天 18:23 UTC（北京时间 02:23）、手动运行 | 对 `main` 运行开发机上不能运行的检查 |
| [`release.yml`](#release) | 推送 `v*` 标签 | 核对标签，构建、签名并发布 GitHub Release |
| [`website.yml`](#website) | 手动运行、发布完成后调用 | 以已发布的稳定版构建并部署官网 |
| [`winget.yml`](#winget) | 手动运行、稳定版发布完成后调用 | 生成、校验并向 `microsoft/winget-pkgs` 提交 WinGet 清单 |
| [`comment-guard.yml`](#comment-guard) | 发表或编辑 issue、拉取请求与讨论的评论 | 折叠要求运行“下载并直接执行”命令的评论，并在该处警告 |
| [`issue-triage.yml`](#issue-triage) | 打开、编辑、标记或关闭 issue 与拉取请求，以及发表评论 | 维护状态标签、执行评论指令、提示缺截图与重复新增的文件 |
| [`issue-ai.yml`](#issue-ai) | 新建 issue、手动指定编号 | 查重、查找可能的修复提交、推荐领域标签并生成摘要 |

日常提交与普通分支推送前，按改动范围完成相关验证；已覆盖当前改动的结果可复用，纯文档修改核对内容与相关链接即可。正式发布时，`start.bat check` 的各个步骤与第三方许可声明的核对（`node scripts/notices.mjs --check`）由发布工作流运行，见[发布工作流中的检查](#发布工作流中的检查)。

### check

[`check.yml`](../../.github/workflows/check.yml) 在拉取请求时运行，nightly 与发布时分别由 `nightly.yml`、`release.yml` 调用；也可在 Actions 页面手动运行，或运行 `gh workflow run check.yml`。检查的内容：

- 提交信息的格式，仅在拉取请求中检查，包括拉取请求的标题
- 依赖的安全审计：`pnpm audit --audit-level low` 与 `cargo deny check advisories`，后者见[Rust 依赖审计](#rust-依赖审计)
- Biome、文档检查（`pnpm docs:lint`）、文案检查与脚本测试
- rustfmt、x64 与 ARM64 的 Clippy，以及 Rust 测试
- `argus-plugin`、`argus-core`、`argus-view-logic` 与 `argus-app` 在 macOS 目标下的 Clippy，见[工具链与发行配置](build.md#工具链与发行配置)
- 依赖特性是否与整个工作区一致，见[依赖特性对齐](build.md#依赖特性对齐)
- 第三方许可声明是否最新

#### 检查任务

检查分在几个并行的任务里：提交信息、依赖的安全审计、文案与脚本（含 rustfmt）、Clippy（含依赖特性与许可声明）、Rust 测试。一个任务失败不影响其他任务给出结果。

拉取请求只改动文档、官网或 issue 表单时，跳过 Clippy 与 Rust 测试两个任务，其余任务照常运行。范围由 `scripts/ci-scope.mjs` 按改动的文件判断，规则见 `scripts/lib/ci-scope.mjs`。更新日志会嵌入程序，`docs/guide/troubleshooting.md` 及其英文版由 Rust 测试读取，改动它们时不跳过。nightly、发布与手动运行始终执行全部任务。

Rust 测试带 `--no-fail-fast` 运行，一次列出全部失败的测试程序。调用 `check.yml` 的工作流等全部任务通过后才继续。

首次贡献者的拉取请求须由维护者在 Actions 页面批准（Approve and run）后才运行检查。未经批准就合并或关闭的拉取请求，其检查显示为失败，但没有任何任务和日志，显示的时长只是等待批准的时间。需要检查结果时，应在合并前批准运行。

#### Rust 依赖审计

`node scripts/cargo-deny.mjs` 用 cargo-deny 将依赖与 RustSec 公告数据库比对，工作流与 `pnpm check:security` 均运行此脚本，无需预先安装 cargo-deny。脚本下载该项目发布的 x64 Linux 或 x64 Windows 版程序，核对 SHA-256 后再执行；摘要不符时审计失败。

审计范围由根目录的 `deny.toml` 限定为 Argus 发布的两个目标：x64 与 ARM64 Windows。`Cargo.lock` 还记录 GPUI 在 Linux 与 macOS 上的依赖，它们不进入 Argus 的任何构建，其公告不影响检查结果。增加发布目标时，须同时修改 `deny.toml`，否则脚本测试失败。

存在漏洞的依赖使审计失败。停止维护（unmaintained）、不健全（unsound）与已撤回（yanked）的依赖只显示警告，处理方向见[停维护依赖的后续迁移](security.md#停维护依赖的后续迁移)。

升级 cargo-deny 时，在 `scripts/lib/cargo-deny.mjs` 中同时修改版本号与两个摘要，两个工作流不需要改动。

### package

[`package.yml`](../../.github/workflows/package.yml) 可手动运行（`gh workflow run package.yml -f arch=arm64`），也由 nightly 调用。工作流在 `windows-11-arm` 或 `windows-latest` 上直接构建未签名的测试安装包与免安装程序，执行静默安装／卸载冒烟检查，将制品上传至本次运行。

### nightly

[`nightly.yml`](../../.github/workflows/nightly.yml) 每天 18:23 UTC（北京时间 02:23）运行，也可用 `gh workflow run nightly.yml` 手动运行。推送到 `main` 不触发检查，nightly 每天在 `main` 上补跑一次。

nightly 还运行会改动机器、只能在一次性环境里做的检查：托管运行器的每个任务用完即弃，以管理员身份运行，并关闭了 UAC。

`main` 自上一次成功的 nightly 以来没有新提交时，只运行依赖安全审计、外部链接检查与 issue 整理，因为漏洞公告、外部网址和待处理的条目都不随代码变化。手动运行默认执行全部任务。

nightly 的任务如下：

| 任务 | 运行器 | 内容 |
| --- | --- | --- |
| 检查 | `windows-latest`、`ubuntu-latest` | 调用 `check.yml`，与拉取请求的检查相同，提交信息的检查除外 |
| 安全审计 | `ubuntu-latest` | `main` 没有变化时单独运行 `pnpm audit` 与 `cargo deny check advisories` |
| 外部链接 | `ubuntu-latest` | 每晚用 lychee 检查文档中的外部网址，配置见 `lychee.toml` |
| [issue 整理](#issue-triage) | `ubuntu-latest` | 每晚处理超时提醒与关闭、旧项锁定，每周一发表维护周报 |
| 打包 | `windows-latest`、`windows-11-arm` | 调用 `package.yml` 构建两种架构的未签名安装包与免安装程序，并做安装冒烟 |
| [升级](#升级) | `windows-latest` | 用 `scripts/upgrade-smoke.mjs` 检查从最新的正式版覆盖安装 |
| [特权服务与任务管理器替换](#特权服务与任务管理器替换) | `windows-latest`、`windows-2022` | 用 `scripts/privileged-smoke.mjs` 检查特权服务与任务管理器替换 |
| 编译受检程序 | `windows-latest` | 为实机测试与界面检查编译 x64 的测试程序、开发构建与窗口探针 |
| [实机测试](#实机测试) | `windows-latest`、`windows-2022` | 用 `scripts/live-tests.mjs` 运行需要真实机器的测试 |
| ARM64 测试 | `windows-11-arm` | 在 ARM64 上原生运行 `cargo test --workspace`、全部模糊测试目标（每个 30 秒，种子为运行编号）与实机测试 |
| [界面检查](#界面检查) | `windows-latest`、`windows-2022` | 运行开发构建的 `ui-smoke` 与步骤文件，每种系统分四个任务 |

`windows-2022` 是 Windows 10 那一代的系统（内部版本 20348，早于 24H2），用来覆盖旧版任务栏与旧系统上的采集路径。

各任务的报告、日志与截图作为制品保留 7 天，任务摘要列出各任务的结果。打包任务的制品同样保留 7 天，可直接交给他人试用。

#### 升级

`scripts/upgrade-smoke.mjs` 按以下顺序检查升级：

1. 装上最新的正式版并运行一次，让它保存设置、写下历史。当晚的提交就是最新的正式版时，改用它的上一个正式版。
2. 用当晚的安装包覆盖安装并运行。
3. 核对设置未被重置，日志里没有 panic、错误或设置与历史的读写失败，新版本继续写历史。
4. 卸载。

#### 特权服务与任务管理器替换

`scripts/privileged-smoke.mjs` 按以下顺序检查：

1. 为当前账户安装特权服务，再更新。
2. 删掉授权记录后修复。
3. 开启任务管理器替换，确认 `taskmgr.exe` 显示常驻窗口。通过进程启动事件确认启动器运行且未创建界面副本进程。
4. 结束常驻实例，确认 `taskmgr.exe` 能启动界面副本。等启动器退出后结束 Argus，再恢复系统任务管理器。
5. 用卸载程序的命令删除服务，确认注册与服务文件都已清除。

#### 实机测试

`scripts/live-tests.mjs` 按组运行标了 `#[ignore]`、需要真实机器的测试，组的清单在 `scripts/lib/live-tests.mjs`。这些测试涉及实时采集、计划任务、回收站、自有子进程、跨卷移动历史、非活动桌面上的窗口激活，以及桌面窗口管理器退出期间的绘制。耗时过长、不宜在每次检查中运行的测试也列在其中，如按十倍容量写入程序观察文件。

运行器以管理员身份运行且关闭了 UAC，需要标准权限或 UAC 的组记为跳过，并写明原因；这些组在开启 UAC 的虚拟机里以标准账户运行。`windows-11-arm` 只有一个卷，跨卷的组同样记为跳过。

脚本用一次 `cargo test --no-run` 编译所选的组用到的全部测试程序，再逐组直接运行。编译与运行也可以分开，运行的机器不需要 Rust：

```powershell
node scripts/live-tests.mjs --build-only <目录>   # 只编译，把测试程序放入该目录
node scripts/live-tests.mjs --programs <目录>     # 运行该目录中的测试程序
```

`--build-only` 不运行测试，可在开发机上使用。`--programs` 要求同一提交的源码位于编译时的路径，因为部分测试读取源码目录中的文件；用到 `argus.exe` 的组还需要 `target/debug/argus.exe`。nightly 的 x64 实机测试以此共用一次编译，ARM64 的实机测试与普通测试在同一个任务中编译。

#### 界面检查

界面检查运行开发构建的 `ui-smoke` 与步骤文件。运行器没有显卡，靠软件渲染，字体也与开发机不同。因此，结果只与同一运行器上一次的结果比较，不与开发机的截图比较。

程序只编译一次，由各个检查任务下载使用。测试窗口共用一个屏幕，步骤文件只能逐个运行，因此在每种系统上分给三个运行器（`ui-steps.mjs --shard K/3`），另一个运行器做 `ui-smoke` 与滚动复制的检查。各任务的制品名称以 `smoke` 或 `steps-<序号>` 结尾，某个步骤文件的结果在哪一份中，可用 `node scripts/ui-steps.mjs --list --skip-recordings --shard K/3` 查看。

运行器上的检查另有以下调整：

- 窗口捕获（Windows.Graphics.Capture）在运行器上拒绝测试窗口，探针改用 `PrintWindow` 截取静态画面。
- 录制帧的步骤文件记为跳过（`ui-steps.mjs --skip-recordings`）。
- 两条绘制路径的逐像素对照允许色差 2（`--parity-tolerance 2`）：软件渲染下，滚动后的表格每次运行都有这样的差异。
- 列表滚动复制的逐像素对照（`ui-smoke --scroll-copy`）带 `--software-rendering` 运行：软件渲染下，随复制移动的字形与在新位置重绘的字形，边缘可差两个色阶。
  每次滚动后，检查等待界面空闲且连续两次窗口截图一致，再与同样稳定的完整重绘画面比较。八个场景共保留 118 张截图，做 59 次比较，其中一个场景关闭界面动画，核对直接跳转的画面。

#### 在实验虚拟机中运行

升级、特权服务与实机测试脚本会改动所在机器，只在 GitHub Actions 或设了 `ARGUS_DISPOSABLE_MACHINE=1` 的实验虚拟机中运行（环境变量说明与约束见[构建与发布](environment.md#构建与发布)）。在虚拟机中的用法如下：

```powershell
node scripts/upgrade-smoke.mjs <旧安装包> <新安装包>
node scripts/privileged-smoke.mjs <已安装的 argus.exe>
node scripts/live-tests.mjs [组名…]   # --list 列出各组
```

### release

[`release.yml`](../../.github/workflows/release.yml) 在推送 `v*` 标签后运行，内容如下：

- 核对标签、版本号、`changelog/zh-CN.md`、其他语言已译完的条目与更新公钥，并确认标签在 `main` 上。
- 运行 `check.yml` 的检查。
- 同时调用 `signing.yml`，在 x64 与 ARM64 原生运行器上构建并完成 [Windows 代码签名](signing.md)，核对安装后的各个副本。
- 检查与代码签名都完成后，在新的运行器上复验安装包与免安装程序的 Authenticode 签名。随后为安装包生成 Minisign 和 [ML-DSA-65 签名](#后量子签名)，核对两种签名和版本号。
- 在各架构的原生系统上静默安装，核对卸载项，以及安装文件、运行副本与免安装下载的更新类型，再静默卸载。
- 为更新对话框显示的更新内容签名并校验。
- 生成双架构的更新清单。
- 在两种架构上，由新构建和更新通道当前提供的版本分别核对清单与安装包，见[发布前的接受检查](#发布前的接受检查)。
- 全部通过后，发布 GitHub Release。

### website

[`website.yml`](../../.github/workflows/website.yml) 可对 `main` 手动运行，也在发布完成后由 `release.yml` 调用。工作流以已发布的稳定版构建文档和下载页，同步两条更新清单，再逐项校验公网下载、更新清单、官网页面和域名跳转。配置见[官网与发行镜像](website.md)。

### WinGet

[`winget.yml`](../../.github/workflows/winget.yml) 可手动运行（支持 `dry_run` 仅生成与校验），也在正式稳定版发布完成后、且仓库变量 `ARGUS_WINGET_PUBLISH=true` 时由 `release.yml` 调用；预发布版本不触发该任务。

工作流从已发布的 GitHub Release 读取 `SHA256SUMS.txt` 与发布日期，调用 `scripts/packages.mjs` 生成 1.28.0 多文件清单。随后在 `windows-latest` 上运行 `winget validate` 校验，通过后由专用 Bot 账号的 fork 向 `microsoft/winget-pkgs` 提交或更新拉取请求。配置见[发布到 WinGet](#发布到-winget)。

### comment-guard

[`comment-guard.yml`](../../.github/workflows/comment-guard.yml) 检查外部账号在他人 issue、拉取请求或讨论下发表/编辑的评论（排除成员、贡献者、机器人与作者本人）。脚本识别伪装成排查建议的“下载并直接执行”恶意命令（如 `irm … | iex`，排除引用行、安全提示及 Scoop/uv/Chocolatey 官方命令）。命中后折叠评论并在该处发一次双语警告，误判可手动 **Unhide**。

脚本在匹配命令前解码 HTML 数字字符引用，遇到空字符、代理码点或越界值时用 `U+FFFD` 替换并继续检查。匹配规则见 `scripts/lib/comment-guard.mjs`，本地验证运行 `node scripts/comment-guard.mjs <文件>`。

### issue-triage

[`issue-triage.yml`](../../.github/workflows/issue-triage.yml) 与 `nightly.yml` 的 `triage` 任务按 `scripts/lib/issue-triage.mjs` 维护状态标签、响应维护者评论指令并做每晚巡检（仅从默认分支稀疏检出脚本，不运行 PR 代码）：

- **状态与检查标签**：自动流转 `needs-triage`、`needs-info`、`waiting-for-author`、`confirmed`/`planned` 与关闭结论标签。非草稿 PR 改动界面、文案或官网且未附截图/豁免说明时加 `needs-screenshot`，新增文件与其他打开 PR 重叠时留言提示。
- **硬件适配**申请带有 `hardware-support` 标签。新 issue 按主问题的特征码（如 `amd-smu:004C0007`）查找同一硬件的 issue 并留言给出链接，保留打开状态。优先使用标题或表单“特征码”栏，缺少时取报告摘要中唯一的 `Primary`。其余项目可用[报告索引](hardware-support.md#核对报告)检索。等待数据的 issue 用 `confirmed` 与 `help wanted`，不用 `needs-info`，以免超时关闭。
- **维护者斜杠指令**：评论中支持 `/dup <号>`、`/info [logs|steps|diag|shot|perfmon|report]`、`/scope`、`/wontfix`、`/confirm`、`/plan`，成功加 `+1` 反应，失败加 `confused`。
- **每晚巡检与周报**：对超期无回复项提醒并关闭（30 天内有活动自动重开），90 天无活动的已关闭项按 `resolved` 锁定，每周一在讨论区 **General** 的维护周报讨论中发表一条新评论。讨论不存在时新建，当天已经发表过时不再重复。

本地演练或回填可加 `--dry-run`（需 `GH_TOKEN`）：

```powershell
node scripts/issue-triage.mjs event --event <事件文件> --event-name <事件名> --dry-run
node scripts/issue-triage.mjs nightly --repo Ray-lea/Argus --digest --dry-run
node scripts/issue-triage.mjs backfill --repo Ray-lea/Argus --dry-run
```

### issue-ai

[`issue-ai.yml`](../../.github/workflows/issue-ai.yml) 为外部新建（或手动指定）的 issue 查重、关联近期修复提交并推荐领域标签。运行方式由仓库变量 `ISSUE_AI_MODE` 控制（`dry` 仅写摘要、`live` 按条件写 `area:*` 与 `possible-duplicate` 评论、未设则跳过），需配置 Secret `OPENAI_API_KEY`。每日/每月限额、候选筛选与重复链追溯规则以 `scripts/lib/issue-ai.mjs` 为准；脚本不改状态标签、不关闭 issue。

本地单项运行与历史回测命令（省略 `--dry-run` 会调用 OpenAI 并产生费用；`apply` 在 `ISSUE_AI_MODE=live` 时写回仓库）：

```powershell
node scripts/issue-ai.mjs judge --repo Ray-lea/Argus --issue 412 --out target/issue-ai.json
node scripts/issue-ai.mjs apply --repo Ray-lea/Argus --in target/issue-ai.json
node scripts/issue-ai.mjs backtest --repo Ray-lea/Argus --sample dup:3,other:2 --dry-run
```

### 构建缓存

工作流用 [rust-cache](https://github.com/Swatinem/rust-cache) 保存依赖的编译结果，仓库自有的 crate 每次重新编译。GitHub 为每个仓库提供 10 GB 缓存，超出后先删除最久未用的条目，CodeQL 的数据库也计入其中。缓存的用法如下：

- 只有 `main` 上的运行保存缓存，即 nightly 与在 `main` 上手动运行的工作流。拉取请求与标签上的运行只读取：它们保存的缓存只有同一引用能用，还会占去 `main` 的额度。
- 每份缓存用 `shared-key` 命名，内容相同的任务共用一份。
- 编译成功后，工作流把 `CACHE_ON_FAILURE` 设为 `true`，之后的检查失败时仍保存缓存。编译本身失败时不保存：同一个键的缓存不会被覆盖，不完整的内容会一直留到依赖变化。
- 发布与签名的任务不使用缓存，发布的程序总从头编译。
- pnpm 不使用缓存，直接安装更快。

### 升级 Rust

所有工作流安装 [`.rust-version`](../../.rust-version) 中的版本，新版 Rust 发布不会改变检查结果与发布的程序。Rust 约每六周发布一个版本，按以下步骤升级：

1. 升级本机的工具链；配置了构建机时，一并更新：

   ```powershell
   rustup update stable-x86_64-pc-windows-msvc
   node scripts/remote.mjs setup rust
   ```

2. 把 `.rust-version` 改为 `rustc --version` 显示的版本。
3. 运行 `pnpm check`，处理新版 Clippy 报告的问题。

编译器版本是缓存键的一部分，升级后各任务的第一次运行从头编译依赖。最低支持的版本由 `Cargo.toml` 的 `rust-version` 声明，代码用到新版才有的功能时才提高。

## 提交信息

提交信息遵循 [Conventional Commits 1.0.0](https://www.conventionalcommits.org/zh-hans/v1.0.0/)。版本号、简体中文更新日志 `changelog/zh-CN.md` 和 GitHub Release 都由提交信息生成，所以提交信息的格式直接决定发布说明。

### 格式

提交信息由首行、可选的正文和可选的页脚组成：

```text
<type>(<scope>)!: <描述>

<正文，可选>

<页脚，可选>
```

各部分的写法：

- `type` 与 `scope` 用英文小写，描述用中文，说明改了什么，结尾不加句号；首行不超过 100 个字符。
- 首行与正文之间空一行。正文解释原因和影响，只补充有助于理解改动的实现细节。
- 常规检查、测试或构建是否通过不写入提交信息。性能验证以简短结论或关键对照数据概括，不罗列测试过程、原始资料存放位置或工作记录。
- 一个提交只做一类事。功能、附带的重构和文档宜分开提交。

### 类型与范围

`type` 决定提交是否进入发布说明，以及版本号的变化：

| type | 用途 | 进入发布说明 | 版本影响 |
| --- | --- | --- | --- |
| `feat` | 新功能、用户可见的新行为 | 新功能或设备适配 | 次版本号 |
| `fix` | 缺陷修复（包括卡顿、视觉瑕疵） | 修复 | 修订号 |
| `perf` | 性能改进 | 性能 | 修订号 |
| `revert` | 回退之前的提交 | 回退 | 修订号 |
| `refactor` | 不改变行为的重构 | — | 修订号 |
| `docs` | 只改文档 | — | 修订号 |
| `style` | 只改代码格式 | — | 修订号 |
| `test` | 只改测试 | — | 修订号 |
| `build` | 构建脚本、依赖、工具链 | — | 修订号 |
| `ci` | GitHub Actions 工作流 | — | 修订号 |
| `chore` | 其他杂项，包括发布提交 | — | 修订号 |

`scope` 可省略，跨模块的改动不写。常用的范围：

| scope | 目录 |
| --- | --- |
| `core` | `crates/argus-core` |
| `service` | `crates/argus-service` |
| `host` | `src-gpui` |
| `ui` | `src-gpui/src/frontend` |
| `deps` | 依赖升级（配合 `build`） |

示例：

```text
feat(ui): 进程页支持按列筛选
fix(host): 修复调整窗口大小时闪现的对角线白线
perf(core): 进程快照复用缓冲区
build(deps): 升级 GPUI Kit
docs: 补充特权服务的验证步骤
```

### 破坏性变更

对 Argus 来说，破坏性变更指升级后用户需要额外处理的改动，例如：

- 设置或历史数据的格式不再兼容
- 特权服务的 IPC 协议需要同时升级
- 删除功能或快捷键
- 改变命令行参数

破坏性变更在冒号前加 `!`，并在页脚写 `BREAKING CHANGE: <说明>`。说明会单独列在发布说明的“破坏性变更”里。

```text
feat(service)!: 特权服务改用新的 IPC 协议

BREAKING CHANGE: 升级后需要在设置中重新安装特权服务
```

### 检查提交信息

用 `pnpm commitlint` 在本地检查提交信息：

```bash
pnpm commitlint origin/main..HEAD             # 检查尚未推送的提交
pnpm commitlint --message "feat(ui): 新功能"  # 检查一条信息
```

## 版本号

版本号遵循[语义化版本 2.0.0](https://semver.org/lang/zh-CN/)，格式为 `主版本号.次版本号.修订号`，可以带预发布后缀，例如 `1.0.0-beta.1`。

版本号写在 `Cargo.toml`（工作区）、`Cargo.lock`、`package.json` 和 `resources/app.json` 四处，由发布脚本统一修改，不要手动修改。

### 版本号的推断

不指定版本时，按上一个标签以来的提交推断：

- 有破坏性变更：主版本号加一；在 1.0.0 之前（初始开发阶段）改为次版本号加一。
- 有 `feat`：次版本号加一。
- 其他：修订号加一。

1.0.0 和预发布版本需要显式指定。

### 测试构建的版本

提交没有 `v<版本号>` 标签时，构建会在版本号后附加由提交数和短哈希组成的 SemVer 构建元数据，例如 `0.9.2+2265.g48271ea`。完整版本号显示在**关于**页、状态栏、**设置 → 更新**和诊断日志中，也写入 EXE 的文件属性（数字文件版本的第四段为提交数）。逻辑在 `build-support/build-version.rs`。

构建元数据不参与版本比较，示例中的测试构建仍按 `0.9.2` 处理：

- 更新检查、特权服务的版本核对和首次启动显示的更新内容不受影响。
- 安装程序的卸载项使用发布版本号。
- 同版本覆盖安装忽略构建元数据。

**设置**、状态栏提示和**关于**页按实际构建显示开发版、测试版或稳定版；更新通道独立决定后续检查的版本来源。安装程序界面、文件属性和安装包文件名保留完整的构建标识。

`0.9.2+2265.g48271ea` 与 `0.9.2` 的版本优先级相同。`0.9.2-2265` 属于预发布版本，优先级低于 `0.9.2`。

发布工作流把 `ARGUS_BUILD_METADATA` 置空后构建，并在静默安装后核对 EXE 的版本。本地构建也可用这个变量指定元数据，置空则不附加。

打包脚本通过无窗口的 `--argus-build-info` 模式读取实际 EXE 的版本与构建类型，拒绝开发配置的程序或与包版本不一致的程序。

## 更新日志的内容

脚本按提交生成的条目只是草稿，发布前按以下规则整理成面向用户的更新日志：

- 只收录应用内的功能与其他用户可明显感知的变化。官网、CI、构建脚本、测试和仅影响诊断日志的改动不列入。
- 以上一个版本为基准：本周期新增的功能在之后又有修复或调整时，并入该功能条目，只写最终行为，不再单列修复。“修复”只列上一个版本已存在的问题。
- 同一类型的功能或修复可合并为一条。
- **设备适配**收录新支持的硬件和新增的设备读数。按设备系列归并，写明可查看的读数、适用型号和必要条件。已支持设备的读数错误按上一版的行为判断是否列入“修复”。
- 主要依赖的升级列入“其他”：随应用发布的依赖（界面框架 GPUI 与 GPUI Kit、`windows` crate 等）或 Rust 工具链升级了主版本或次版本，或者为修复安全公告而升级。写明升级到的版本，以及用户能感知的影响；没有影响时写明无需操作。只影响官网、CI 或开发工具的依赖不列入。
- 重构带来的性能改进列入“性能”，写明改进的场景与测量结论，不写重构本身的实现细节。既不改变行为、也没有可测量改进的重构不列入。
- 用书面语，按 ASD-STE100 的原则写：短句，一句只说一件事，主动语态，术语与 `locales/` 的界面文案一致。
- 单条控制在两三句，避免过长。

发布脚本将同一提交中更新了[支持的硬件](../guide/hardware-support/supported.md)的 `feat` 条目归入“设备适配”，排在“新功能”之后。其他 `feat` 条目仍归入“新功能”。整理草稿时按实际内容调整归类，将本周期新增设备的后续修正并入相应条目。预写更新日志时可直接使用三级标题“设备适配”。

### 署名与 issue 链接

外部贡献者的拉取请求，在相关条目末尾注明贡献者与编号，并分别链接到其 GitHub 主页和该拉取请求。同一贡献者的多个拉取请求依次列出编号。维护者自己的拉取请求不注明。

简体中文、繁体中文与日文写作以下格式，多位贡献者以“、”分隔：

```markdown
（[@用户名](https://github.com/用户名) [#编号](https://github.com/Ray-lea/Argus/pull/编号)）
```

其他语言先空一格，再写作以下格式，多位贡献者以半角逗号加空格分隔：

```markdown
([@用户名](…) [#编号](…))
```

条目对应的 issue 同样在末尾链接 `https://github.com/Ray-lea/Argus/issues/编号`，括号与分隔符同上。同一条目既有贡献者又有 issue 时，写在同一对括号内。

### 各语言的更新日志

`changelog/zh-CN.md` 是简体中文的更新日志。`changelog/` 下其他语言的更新日志按 `locales/` 中的语言标签命名，覆盖全部已支持语言。各语言的文件与中文版逐条对应，发布时由中文条目翻译而来。

各语言的名称与小节标题在 `resources/changelog.json` 中维护。发布脚本、应用和官网按这份表区分新功能、设备适配、修复等小节。

译文的用词与 `locales/<语言标签>` 的界面文案一致。带标签的条目在繁体中文与日文中写作 `**标签**：正文`（全角冒号），其他语言写作 `**Label**: text`（冒号紧跟标签，法文也不加空格），应用才能分出标签。

各语言文件保留脚本生成的二级版本标题 `## [X.Y.Z](比较链接) - YYYY-MM-DD`，条目内用三级标题。各语言的条目也可事先提交，由发布脚本补入比较链接和日期。事先提交的标题写作 `## [X.Y.Z] - YYYY-MM-DD`，不带比较链接：推送标签前该链接不存在，nightly 的外部链接检查会报告 404。

## 发布前准备

决定发布某个版本后、执行[发布步骤](#发布步骤)之前，先完成以下准备。范围是上一个发布标签以来的全部提交（`git log v<上一版>..main`），候选安装包仅在虚拟机中运行，不要在开发机上安装。

按以下顺序准备：

1. 审查代码：逐项查看本周期的改动，找出回归、半途的改动、遗留的调试代码与未同步的文档，修复后按类型分别提交。改动面大时另请一次独立审查。另运行 `node scripts/smu-upstream.mjs` 与 `node scripts/drivedb-upstream.mjs`，分别按[核对上游布局](hardware-support.md#核对上游布局)与[核对 smartmontools 数据库](hardware-support.md#核对-smartmontools-数据库)处理差异。
2. 更新文档：`docs/guide/` 与 `docs/architecture/` 按本周期的行为变化更新，包括快捷键、设置项、默认值与模块职责；`docs/known-issues.md` 与 `docs/roadmap.md` 去掉已解决的条目。随后对照本周期的 `docs/` 改动集中同步英文文档 `docs-en/`。
3. 核对 README：各语言版本的特性列表、快捷键表与系统要求保持一致。界面有明显变化时，重新生成预览图、特性演示与使用指南截图，并逐张核对各语言：

   ```powershell
   node scripts/readme-previews.mjs
   node scripts/readme-features.mjs
   node scripts/guide-shots.mjs
   ```

4. 同步官网：演示程序与开发版的界面、文案和交互保持同步，按[官网与发行镜像](website.md)构建并核对受影响的页面。
5. 起草更新日志：按[更新日志的内容](#更新日志的内容)起草 `changelog/zh-CN.md` 的本版条目，其他语言逐条对应。
6. 复审：请一次独立复审，重点核对更新日志是否遗漏用户可感知的变化、有无误列、署名与链接是否正确，并按意见修改。
7. 验证安装程序：构建候选安装包，在虚拟机中验证全新安装、从上一版升级、卸载与以普通权限启动。

   ```powershell
   node scripts/build.mjs --installer
   ```

准备完成后，由维护者确认版本号，再执行发布步骤。

## 发布步骤

> [!IMPORTANT]
> 第一次发布前，先配置[更新签名密钥](#更新签名密钥)。`resources/app.json` 里没有公钥时，脚本会拒绝发布。

开始前切到 `main`，确保工作区干净。完整检查由发布工作流运行，见[发布工作流中的检查](#发布工作流中的检查)。然后按以下步骤创建发布提交与标签：

1. 预览版本号与各语言的发布说明。其他语言的条目没有预先写好时，显示的是待译的草稿。

   ```bash
   pnpm release --dry-run
   ```

2. 创建发布提交和标签。不指定参数时按提交推断版本，也可指定级别或版本：

   ```bash
   pnpm release              # 按提交推断版本
   pnpm release minor        # 或指定级别：major、minor、patch
   pnpm release 1.0.0-beta.1 # 或指定版本
   ```

   脚本在本地同步四处版本号，写入中文发布说明与其他语言的草稿，草稿的小节标题已换成对应语言。随后创建 `chore(release): vX.Y.Z` 提交和附注标签 `vX.Y.Z`；首次打标签时默认使用当前版本号。

3. 按[更新日志的内容](#更新日志的内容)润色 `changelog/zh-CN.md`。
4. 把其他语言文件中的草稿逐条译成对应语言，写法见[各语言的更新日志](#各语言的更新日志)。
5. 把修改并入发布提交：

   ```bash
   git commit --amend
   ```

6. 把本地标签移到最终提交：

   ```bash
   git tag -fa vX.Y.Z -m "Argus vX.Y.Z"
   ```

7. 在本地核对标签与各语言的更新日志，核对的内容见[本地核对的内容](#本地核对的内容)：

   ```bash
   node scripts/release.mjs verify vX.Y.Z
   ```

   可用 `node scripts/release.mjs notes X.Y.Z` 打印 GitHub Release 的正文，格式见[GitHub Release 的正文](#github-release-的正文)。

第 7 步核对通过后再推送分支和标签（推送标签后 `release.yml` 随即触发检查、构建与发布）：

```bash
git push --atomic origin main vX.Y.Z
```

`release.yml` 完成后，版本出现在 GitHub Releases。

### 发布工作流中的检查

推送标签后，`release.yml` 核对标签，再同时运行 `check.yml` 与代码签名。两者都通过后，才生成更新签名并发布，因此检查失败的版本可能已有签名的程序，但只保存在该次运行的制品中，不会发布。`check.yml` 包含 `start.bat check` 的各个步骤、CI 独有的检查项（见 [check](#check)）及英文 Windows / 管理员环境，因此发布前不在本地运行 `start.bat check`，也不另在 CI 上检查 `main`。检查失败时，修复后覆盖标签重新发布，见[发布工作流失败时](#发布工作流失败时)。

发布提交只改版本号和 `changelog/` 下的更新日志，后者在推送前由 `node scripts/release.mjs verify` 在本地核对。

`release.yml` 中带私钥签名、静默安装测试与上传 Release 的步骤只在推送标签后运行，改动后首次运行即正式发布，推送标签后留意其日志。发布完成后，可从 `releases/latest/download/latest.json` 核对版本号、`argus.releaseNotes` 与 `argus.signature`，从同目录的 `latest-v2.json` 核对 `notes` 列出的语言。

### 本地核对的内容

`node scripts/release.mjs verify vX.Y.Z` 与发布工作流的第一步做同样的核对，读取条目的规则与应用相同。以下情况不通过：

- 其他语言的条目缺失
- 其他语言的条目仍含中文原文：链接地址除外，繁体中文与日文按简体字形判断
- 其他语言的小节数、条目数与中文条目不同，或日期不同
- 标签没有指向当前提交
- 版本文件或各语言的更新日志有未提交的改动

### 撤销尚未推送的发布

推送前想撤销时，先删除本地标签，再撤销发布提交：

```bash
git tag -d vX.Y.Z
git reset --hard HEAD~1
```

### 发布工作流失败时

发布工作流失败时，按“Publish release”步骤是否已经执行，分别处理。

> [!CAUTION]
> 不要移动或删除已经发布的标签。覆盖标签前，先用 `gh release view vX.Y.Z` 确认该标签没有 Release。

#### 尚未发布

失败发生在“Publish release”步骤之前（核对、检查、构建、签名或静默安装测试）时，GitHub 上没有该标签的 Release，清单与官网也未更新。

失败与代码无关（例如偶发的网络错误）时，可直接在 Actions 页面重新运行失败的任务，标签保持不动。需要修复时，按以下步骤覆盖标签，重新发布：

1. 确认该标签没有 Release：

   ```bash
   gh release view vX.Y.Z   # 应提示 release not found
   ```

2. 在 `main` 上提交修复。
3. 正常推送 `main`（快进，不改写 `main` 的历史）：

   ```bash
   git push origin main
   ```

4. 把标签移到修复后的提交。当前提交须包含发布提交。

   ```bash
   git tag -fa vX.Y.Z -m "Argus vX.Y.Z"
   ```

5. 在本地核对：

   ```bash
   node scripts/release.mjs verify vX.Y.Z
   ```

6. 覆盖推送标签。发布工作流随即重新运行。

   ```bash
   git push origin +refs/tags/vX.Y.Z:refs/tags/vX.Y.Z
   ```

#### 已经发布

“Publish release”已执行，Release、清单或官网中任何一项已对外可见时，修复后发布新的修订版本。问题严重时，按[发布后发现严重问题时](#发布后发现严重问题时)处理。

## 发布产物

GitHub Release 包含以下文件：

| 文件 | 说明 |
| --- | --- |
| `Argus_<版本>_x64-setup.exe`、`Argus_<版本>_arm64-setup.exe` | x64 与 ARM64 的 NSIS 安装程序，见[安装程序](#安装程序) |
| `Argus_<版本>_x64.exe`、`Argus_<版本>_arm64.exe` | x64 与 ARM64 的免安装版主程序，即对应架构的 `argus.exe` |
| `SHA256SUMS.txt` | 上述安装程序、免安装版与下面各语言更新内容文件的 SHA-256，可用 `sha256sum -c SHA256SUMS.txt` 校验 |
| `release-notes.<语言>.json` | 各语言签名的更新内容，0.9.0 及之后的应用按界面语言下载其一，见[更新内容的签名](#更新内容的签名) |
| `latest.json`、`beta.json` | 稳定版上的 `windows-x86_64` 与 `windows-aarch64` 清单，含更新内容，供 0.8.0 读取及新版回退使用，见[更新通道](#更新通道) |
| `latest-v2.json`、`beta-v2.json` | 0.9.0 及之后的应用读取的清单，不附更新内容，只列出各语言的更新内容文件；只在稳定版上 |

带预发布后缀的版本标记为 Pre-release。

### 安装版与免安装版

安装程序经管理员授权安装到 Program Files，启动时校验系统原生架构，支持原地升级与卸载清理；免安装版与安装版的差异、数据目录与提权风险边界见[安装与更新](../start/install.md)和[免安装版的风险](../guide/settings/permissions.md#免安装版的风险)。

### GitHub Release 的正文

`node scripts/release.mjs notes <版本>` 打印 GitHub Release 的正文，依次包含：

1. 语言列表：顶部一行按 README 的写法列出各语言，简体中文与英文加粗，其余语言链接到该标签下对应文件中的版本条目。
2. 版本变更：完整的“简体中文”和“English”两节。
3. 下载文件说明：在版本变更之后自动附加[双语下载文件说明](../../scripts/lib/release-downloads.md)，模板中的 `{{version}}` 替换为发布版本号。

下载文件说明以对照表逐项比较推荐的 `setup` 安装版与免安装 EXE，包括使用方式、版本更新、快捷方式与卸载入口，以及特权服务和任务管理器替换的同步方式。正式版与预发布版共用此生成入口；应用内更新内容继续取自更新日志的版本条目。

## 更新签名密钥

以下密钥用于应用内更新的验证，与 Windows 代码签名证书分开管理。Windows Authenticode 代码签名的配置与验证流程见 [Windows 代码签名](signing.md)。

应用内更新要求安装包同时通过 Minisign 和[后量子签名](#后量子签名)校验。两种签名都绑定版本号，Minisign 将版本号写在可信注释的 `version:` 字段中。客户端在安装前再次校验。应用内更新签名不影响 Windows 的 SmartScreen 提示。

仓库继续使用现有的发布密钥、公钥与 Actions Secrets，迁移不生成新密钥。发布工作流将已有 Secrets 映射为 `ARGUS_SIGNING_PRIVATE_KEY` 与 `ARGUS_SIGNING_PRIVATE_KEY_PASSWORD`，仅在签名工具进程内读取。签名工具接收既有的 Base64 私钥文本，环境变量须保存密钥的 Base64 内容。

应用内更新私钥（包括后量子私钥 `ARGUS_PQ_SIGNING_KEY`）仅传给独立的更新签名步骤。该步骤只运行预先编译的 `target/debug/argus-update-signer.exe`。Windows 代码签名和应用内更新签名分别在不同的运行器上执行。`scripts/tests/release-workflow.test.mjs` 核对两个工作流的调用顺序和密钥使用范围。

### 安装包的签名

发布工作流使用 `argus-update-signer` 为最终安装包签名，再用 `node scripts/release.mjs check-signature` 和 `resources/app.json` 中的公钥校验。本地构建安装包使用 `start.bat build installer`。

### 更新内容的签名

更新对话框显示的更新内容同样签名，发布工作流依次执行：

1. `node scripts/release.mjs release-notes <版本> <目录>` 在目录中写出更新内容的 JSON（不带私钥的步骤）。
2. 签名步骤运行 `argus-update-signer <版本> <文件…>`，使用与安装包相同的两把签名密钥，分别为目录中的每个文件生成两种签名。
3. `check-signature` 逐个校验签名（不带私钥的步骤）。
4. `node scripts/release.mjs notes-envelopes <版本> <目录> <输出目录>` 把各语言的文件连同签名写成发布用的 `release-notes.<语言>.json`。

目录中有两类文件：

| 文件 | 读者 | 内容 |
| --- | --- | --- |
| `release-notes.json` | 0.8.0 应用通过 `latest.json`、`beta.json` 的 `argus` 读取 | 简体中文条目，附繁体中文、英文的完整译文与其他语言的全文或概要，最多 512 KiB |
| `release-notes.<语言>.json` | 0.9.0 及之后的应用，按界面语言下载 | 一种语言的完整条目，最多 15 个版本；不超过 4 MiB |

#### 各语言的文件与回退

`release-notes.<语言>.json` 的 `locale` 为语言标签，每个条目已按下文的规则回退，不再附 `translations`。更新日志中的每种语言都有自己的文件；仍是草稿的译文不采用。`verify` 在打标签前即核对两类文件的大小。

应用只显示验签通过、版本号一致且语言与所下载文件相符的更新内容，并按界面语言选用译文。缺少对应译文时，繁体中文界面显示简体中文，其他语言显示英文；英文也缺少时显示中文。0.9.0 及之后的应用先请求界面语言的文件，清单未列出该语言时依次改用简体中文、英文。更新内容文件与安装包从同一线路下载，接受不超过 8 MiB 的文件；下载或验签失败时更新对话框不显示更新内容，不影响检查与安装。

切换界面语言后，若当前提供的更新内容来自其他语言的文件，应用在后台下载新语言的文件，验签通过后替换对话框中的内容和已下载更新的记录；失败时保留原内容。

#### 旧版清单中的译文

`release-notes.json` 的条目取自 `changelog/zh-CN.md`，以 `translations` 按语言标签附上译文。繁体中文与英文总是附完整译文。

其他语言的译文先取概要：条目开头的说明，加上“不兼容变更”“升级说明”“已知问题”等必读小节，末尾链接到官网与 GitHub Release 上的完整更新日志。按概要计算，总大小超过旧版应用接受的 512 KiB 时，省略较早的版本。随后从最新的版本起，逐个版本把概要换成全文，换后仍不超过 512 KiB 的才换。因此收录的版本数只由概要决定，放得下的版本附全文。`release-notes` 的输出列出每个版本是否均为全文。

### 后量子签名

安装包与更新内容分别使用 Minisign（Ed25519）和 ML-DSA-65（FIPS 204）签名。客户端要求两种签名都有效，即使其中一种算法或实现失效，另一种仍能阻止伪造更新。安装包缺签或验签失败时，客户端拒绝安装。更新内容单独验签，校验失败时隐藏相应内容，安装包仍按自身的签名校验。

ML-DSA 签名的对象是一段声明：文件的种类（某一架构的安装包或更新内容）、版本号与文件的 SHA-512，上下文字符串为 `argus-update-v1`。同一签名因此不能用于其他版本、其他架构或其他种类的文件。`check-signature` 用 Node 内置的 OpenSSL 再校验一次，作为客户端所用 RustCrypto 实现之外的独立实现。

后量子签名由以下配置决定：

| 配置 | 内容 |
| --- | --- |
| `resources/app.json` 的 `updater.pqPubkeys` | 客户端信任的 ML-DSA 公钥列表：主密钥与离线保存的备用密钥 |
| `resources/app.json` 的 `updater.pqRequired` | 当前为 `true`，客户端和官网镜像构建都要求 ML-DSA 签名通过校验 |
| Actions Secret `ARGUS_PQ_SIGNING_KEY` | 主密钥的私钥文本；签名工具据此为每个文件另写 `<文件>.pqsig` |

`pqRequired` 为 `true` 时，`pqPubkeys` 必须包含有效的公钥。发布文件缺少 `.pqsig` 时，`check-signature` 与 `manifest` 拒绝继续。

#### 分阶段启用

验签规则由当前运行的客户端决定。旧版按自身规则接收首个强制双签名版本，安装完成后，后续更新必须通过两种签名校验。

| 阶段 | `resources/app.json` | 客户端 | 发布工作流 |
| --- | --- | --- | --- |
| 0.7.0 及更早版本 | 没有 `pqPubkeys` | 只校验 Minisign 签名 | 不生成 ML-DSA 签名 |
| 0.8.0 至 0.9.2 | 列出两把公钥，`pqRequired` 为 `false` | 校验 ML-DSA 签名，结果只写入诊断日志 | 生成两种签名，由新构建和支持双签名的已发布版本严格核对 |
| 0.9.2 之后的版本 | 保留两把公钥，`pqRequired` 为 `true` | 两种签名必须同时通过 | 新构建和通道中的已发布版本均严格核对两种签名 |

首次配置后量子签名时，维护者分阶段分发公钥并启用校验。

1. 在离线的设备上生成主密钥与备用密钥。命令打印密钥标识与公钥，已有同名文件时不覆盖：

   ```bash
   cargo run -p argus-update-signer -- pq-keygen <主密钥文件>
   cargo run -p argus-update-signer -- pq-keygen <备用密钥文件>
   ```

2. 把主密钥文件的内容保存为 Actions Secret：

   ```bash
   gh secret set ARGUS_PQ_SIGNING_KEY < <主密钥文件>
   ```

3. 把两把公钥依次写入 `updater.pqPubkeys`，将 `updater.pqRequired` 设为 `false`，随客户端发布。
4. 确认稳定版与测试版通道的安装包和更新内容都通过双签名校验后，在后续版本中把 `updater.pqRequired` 设为 `true`。

#### 密钥的保管与更换

`cargo run -p argus-update-signer -- pq-public <密钥文件>` 可再次打印某个密钥文件的公钥。备用密钥离线保存，不放入 Secrets。主密钥泄露或丢失时，把 Secret 换成备用密钥即可继续发布：备用公钥已在列表中，已安装的客户端直接接受。

> [!CAUTION]
> 只用已随某个版本发布的公钥所对应的私钥签名。客户端只接受自身构建时列出的公钥；`pqRequired` 为 `true` 的版本收不到用未发布公钥签名的更新。

ML-DSA 的实现 `ml-dsa` 尚未经过审计，固定在确切的版本号上。升级它时运行 `cargo test -p argus-update-signature`：测试用固定的测试密钥核对确定性签名的结果，并校验 OpenSSL 生成的签名。

### 发布前的接受检查

发布工作流在上传 Release 之前运行 `node scripts/update-acceptance.mjs`（`accept` 任务，x64 与 ARM64 各一次）。脚本先运行新构建的 `argus.exe --argus-verify-update <清单> <文件夹>`，按程序内置的公钥核对清单中的每个安装包与更新内容。列有后量子公钥时，这项检查要求 ML-DSA 签名通过，与客户端是否只记录结果无关。

`--split <清单>` 另给出 `latest-v2.json`，新构建同样核对它及其列出的每个 `release-notes.<语言>.json`。

随后，脚本读取已发布的 `latest.json` 与 `beta.json`。任一通道指向 0.8.0 之前的版本时，脚本在下载前报错，避免启动缺少验收命令的程序。脚本下载受支持版本的免安装 EXE，执行相同的检查。0.9.0 及之后的版本（含其预发布版本）还核对 `latest-v2.json`。任一检查失败都会中止发布。

`SHA256SUMS.txt` 与 EXE 来自同一个 Release，能替换 EXE 的人也能替换它。因此运行已发布的 EXE 之前，脚本还要求以下各项全部成立，否则该版本记为失败，不运行它：

- 同一版本的安装包按 `resources/app.json` 中的公钥通过 `release.mjs check-signature`。两种签名取自通道清单，均须绑定版本号。
- 用 7-Zip 从安装包中取出的 `$PLUGINSDIR\argus-installer.exe` 与 EXE 逐字节相同。
- EXE 的 PE 机器类型与架构相符。

## 更新通道

GitHub 上最新稳定版的 Release 提供 `releases/latest/download/latest.json`（稳定版）与同目录的 `beta.json`（测试版）。0.9.0 起另有 `latest-v2.json` 与 `beta-v2.json`：内容相同，只是不附更新内容，改为列出各语言的更新内容文件，检查更新时下载量不随语言数增长。0.9.0 及之后的应用先读取 `-v2` 清单，该地址返回 404 时（例如回退到 0.9.0 之前的稳定版）改读原清单。

官网在 `update.argustask.com` 提供对应清单，并在 `dl.argustask.com/v<版本>/` 提供各语言的更新内容文件，发布流程校验版本与签名。

发布稳定版时，四份清单都指向这个版本，随 Release 一起上传。发布预发布版本时，只把 `beta.json` 与 `beta-v2.json` 改为指向它，替换当前最新的稳定版 Release 上的同名清单，见[测试版清单的写入](#测试版清单的写入)。

选择稳定版通道的客户端不接受预发布版本：某条线路的 `latest.json` 给出带预发布后缀的版本时（例如误送了测试版清单），无论该版本高于、等于还是低于已安装版本，都视为该线路检查失败，不按“已是最新版本”处理。**下载线路**为**自动**时继续尝试其他线路；已下载的更新不因误送而撤下。启动时也不恢复稳定版通道下缓存的预发布版本。

**下载线路**为**自动**时，优先尝试近期成功的 GitHub 或 Argus 官方镜像，两者均失败后才使用加速代理。代理使用加前缀的 GitHub 地址，官方镜像使用版本化下载地址。仅连接 GitHub 时，清单中的官方镜像地址会换成同一版本的 GitHub 地址，其他主机的地址视为该线路下载失败。仅使用官方镜像时，更新器拒绝重定向。见[设置 → 更新](../guide/settings/updates.md)。

### 测试版清单的写入

`release.yml` 仅对 `publish` 任务设置 `release-publication` 并发组（`queue: max`），保证各标签串行发布而不互相取消。发布测试版前，工作流比对当前 `beta.json` 与最新稳定版的 SemVer，仅更高版本才覆盖。`beta-v2.json` 随后按同样的规则单独写入。

`scripts/publish-beta.mjs <清单> [beta.json | beta-v2.json]` 通过临时名两段改名原子切换指定的清单，默认为 `beta.json`。以 `beta.json` 为例：先上传 `beta.json.next`，再依次将原清单改名为 `beta.json.previous`、新清单改名为 `beta.json`，最后删除旧清单。若改名中断，下次运行自动按 `beta.json.previous` 或有效 `beta.json.next` 恢复。

`beta-v2.json` 的临时名同样加 `.next`、`.previous` 后缀。最新稳定版早于 0.9.0、没有 `beta-v2.json` 时（例如撤回后回到旧版），跳过这份清单并给出警告。

写入失败时可取 `release-publication` 制品中的 `manifest.json` 与 `manifest-v2.json`，设置 `GH_TOKEN` 与 `GITHUB_REPOSITORY` 后补写：

```bash
node scripts/publish-beta.mjs manifest.json
node scripts/publish-beta.mjs manifest-v2.json beta-v2.json
```

### 清单的内容

清单由 `node scripts/release.mjs manifest` 生成，包含 `version`、`pub_date` 与按目标平台列出的 `platforms`（安装包地址与签名）。

0.8.0 的更新对话框从 `argus.releaseNotes` 和 `argus.signature` 读取更新内容原文及其签名，见[更新内容的签名](#更新内容的签名)。`-v2` 清单（`manifest --split-notes <目录>`）用 `notes` 取代 `argus`，按优先顺序列出发布了 `release-notes.<语言>.json` 的语言标签。

`platforms` 的每一项、旧版清单的 `argus` 和每份分语言更新内容都包含 `signature` 与 `pqSignature`。两者分别是 Minisign 和 [ML-DSA-65 签名](#后量子签名)。客户端将非字符串的 `pqSignature` 视为缺签，拒绝对应的安装包或隐藏对应的更新内容。

## 发布后发现严重问题时

撤回出现严重问题的版本时，先恢复各分发源的更新清单，再发布更高版本号的修订版。自动更新仅安装比当前版本新的软件包，已升级用户通过修订版获得修复。

以下各节依次说明停止推送、已下载的更新、镜像与代理的同步和修订版本的发布。有问题的是测试版时，用[撤回测试版](#撤回测试版)中的步骤代替[停止推送](#停止推送)。

### 停止推送

> [!WARNING]
> 不要只删除有问题的版本上的 `latest.json` 与 `beta.json`。清单地址会返回 404，检查失败后，应用保留已下载的更新，仍可安装。**下载线路**为**自动**时，应用还会改用加速代理，可能取得代理缓存的旧清单。

把有问题的版本改为 Pre-release，并把上一个稳定版设为 Latest，然后确认应用读取的清单已回到上一个版本：

1. 把有问题的版本改为 Pre-release。可在 Release 说明开头写明问题。

   ```bash
   gh release edit vX.Y.Z --prerelease
   ```

2. 把上一个稳定版设为 Latest：

   ```bash
   gh release edit vX.Y.W --latest
   ```

3. 确认最新稳定版与应用读取的清单都已回到上一个版本：

   ```bash
   gh release view --json tagName    # 应为上一个稳定版
   curl -sL https://github.com/Ray-lea/Argus/releases/latest/download/latest.json   # version 应为上一个版本
   ```

GitHub 的最新稳定版不包括 Pre-release，`releases/latest/download/` 随之指向上一个稳定版的各份清单。旧版本检查时得到“已是最新版本”。上一个稳定版早于 0.9.0、没有 `-v2` 清单时，0.9.0 及之后的应用得到 404 后改读 `latest.json`，同样回到上一个版本。

### 已下载的更新

已下载但未安装的更新，在下一次检查成功、清单给出的版本低于它时撤下，并删除缓存；在此之前仍可安装。版本按优先级比较，只差构建元数据的两个版本不算撤回。清单回到的版本仍高于已安装版本时，应用随后下载该版本，下载失败时也不再提供撤下的更新。缓存被其他程序占用、未能删除时，本次运行中不再提供撤下的更新，但重新启动后会恢复它，直到下一次检查成功时再次撤下。

自动检查在启动约 1 分钟后进行一次，此后每天一次。启动时先从缓存恢复已下载的更新，期间发起的检查等恢复完成后才开始。

### 同步镜像与代理

撤回版本时同步更新 GitHub 和官方镜像的清单。自动线路可采用其中任一来源的有效结果，使用单一线路的用户也依赖该线路的清单。

撤回发布后，重新部署官网以同步两条清单，必要时清除被撤回文件的边缘缓存。如该版本已合入 `microsoft/winget-pkgs`，另向该仓库提交删除对应版本清单的拉取请求；`ScoopInstaller/Extras` 依赖 GitHub 最新稳定版，后续发布更高修订版后自动覆盖。

第三方代理可能保留旧清单。签名用于校验安装包完整性，代理缓存决定清单的新旧；旧清单指向的安装包仍在 Release 上时，应用会继续下载该版本，可用以下命令删除该安装包。

> [!CAUTION]
> 仅在情况严重时删除安装包。删除后，GitHub 随即对它返回 404，但代理同样可能缓存了安装包。

```bash
gh release delete-asset vX.Y.Z Argus_X.Y.Z_x64-setup.exe
```

### 发布修订版本

修复后按正常步骤发布修订版本。新的稳定版发布后成为 Latest，两个通道都指向它；有问题的版本保持 Pre-release，标签不动。

### 撤回测试版

测试版发布时已将清单覆盖到最新稳定版的 `beta.json`。恢复时下载最新稳定版（`vX.Y.W`）的 `latest.json`（与该版初始 `beta.json` 相同），按[测试版清单的写入](#测试版清单的写入)的两段改名流程写回（不用 `--clobber`，避免上传失败导致通道无清单）：

```bash
gh release download vX.Y.W --pattern latest.json --dir rollback
mv rollback/latest.json rollback/beta.json.next
gh release upload vX.Y.W rollback/beta.json.next
gh release download vX.Y.W --pattern beta.json.next --output - | cmp - rollback/beta.json.next   # 无输出即相同，再继续
gh api repos/Ray-lea/Argus/releases/tags/vX.Y.W --jq '.assets[] | "\(.id) \(.name)"'             # 查出各资源的 id
gh api -X PATCH repos/Ray-lea/Argus/releases/assets/<beta.json 的 id> -f name=beta.json.previous
gh api -X PATCH repos/Ray-lea/Argus/releases/assets/<beta.json.next 的 id> -f name=beta.json
gh release delete-asset vX.Y.W beta.json.previous --yes
curl -sL https://github.com/Ray-lea/Argus/releases/latest/download/beta.json   # 确认 version 已回到 vX.Y.W
```

`vX.Y.W` 有 `latest-v2.json` 时，以它为源，把以上命令中的 `latest.json`、`beta.json` 换成 `latest-v2.json`、`beta-v2.json` 再执行一遍。

此后，[已下载的更新](#已下载的更新)与[同步镜像与代理](#同步镜像与代理)同样适用于测试版通道。

## 安装程序

安装与卸载由两个 NSIS 文件定义。[`installer-template.nsi`](../../packaging/windows/installer-template.nsi) 定义安装与卸载流程、服务刷新和数据清理，`scripts/bundle.mjs` 向其注入 `resources/app.json` 中的元数据和构建路径。`packaging/windows/installer-ui.nsh` 定义页面本身，见[页面与外观](#页面与外观)。

### 页面与外观

安装程序有**安装或升级**、**进度**、**完成**三页；卸载程序有**确认**、**进度**、**完成**三页，可在**确认**页选择删除应用数据。

页面按 Windows 的应用颜色模式使用 Argus 的浅色或深色配色。字体取各语言 `installer.json` 的 `ArgusFace`：简繁中文为 Microsoft YaHei UI 与 Microsoft JhengHei UI，日文为 Yu Gothic UI，韩文为 Malgun Gothic，其余为 Segoe UI。窗口大小在各语言下一致，并按显示缩放比例调整。

文案在各语言的 `locales/<语言>/installer.json` 中维护，打包时由 `scripts/bundle.mjs` 生成 `installer-locales.nsh` 中的 `LangString`。

NSIS 的 `SetCtlColors` 只接受编译时的颜色，因此界面使用 Argus 的默认强调色，不跟随 Windows 强调色。

主按钮和次要操作支持 Tab／Shift+Tab 导航；主按钮具有焦点边框、悬停与按下反馈，可用空格或 Enter 激活。被禁用的降级按钮不参与键盘操作。

### 升级与安装模式

已安装旧版本时，安装页显示“将从版本 X 升级到 Y”，覆盖安装而不先卸载，与应用内更新相同。已安装更新的版本时，按钮不可用，需先卸载。

被动模式（应用内更新）只显示进度页，静默安装（`/S`）不显示界面。安装程序保留 `/P`、`/UPDATE`、`/R`、`/ARGS` 与 `/S` 参数。

### 安装位置的权限

安装器写入前经 `argus_service::folder` 核对目标目录及其上层目录权限（含 Program Files 子目录）。新建目录及缺失上层目录设 Administrators 所有且不继承（仅 SYSTEM/Administrators 可写，Users 与应用包可读执行）。仅含旧版 `argus.exe` 与 `uninstall.exe` 的目录先移开重建，或就地加固权限并防目录联接删除。

非本机固定 NTFS 卷、上层目录所有者或权限不受控、或含其他文件且权限不安全的目录无法自动加固：新安装弹窗说明并提供更改位置选项，升级/被动/静默模式照常安装并将判断写入[安装检查日志](#安装检查日志)，安装器不修改上层目录权限。

### 覆盖程序与文件占用

安装器解出新版程序后以内部模式按路径与创建时间退出当前目录中的旧实例；无需重设目录权限时先写入 `argus.exe.partial` 再原子替换，失败或取消时保留原程序。遇其他进程（如杀毒扫描）占用会在 1 秒内重试，仍失败则弹窗列出占用进程与错误码供重试或取消（静默模式返回非零退出码）。

### 安装检查日志

安装检查日志写入 `%TEMP%\Argus-installer-<随机标识>.log`（弹窗给出路径），记录安装目标、失败 API、错误码、占用进程路径与重试结果，不记命令行与窗口标题；跨账户提权时为原桌面登录账户授予该文件的只读权限。

## 发布到 WinGet

`scripts/lib/packages.mjs` 与 `scripts/packages.mjs` 统一生成 WinGet 1.28.0 多文件清单。`PackageIdentifier` 为 `Ray-lea.Argus`，默认语言为 `en-US`，附 `zh-CN` 语言清单与双语更新说明，覆盖 x64 与 ARM64 两个 NSIS 安装包。官网构建复用同一套生成逻辑，见[官网与发行镜像](website.md#邮件与分发清单)。

部分运行器上的 WinGet 会对四份清单的架构地址同时发出格式警告。仅当退出码为 `0x8A150028` 且输出仅含校验成功提示和这四条已知警告时，脚本逐份核对清单首行的架构地址、清单类型与格式版本。三项全部匹配才通过。其他警告或错误仍会中止提交。

本地生成与校验命令如下：

```powershell
node scripts/packages.mjs generate <版本号> --from-github --out target/packages/v<版本号>
node scripts/packages.mjs validate target/packages/v<版本号>/manifests/r/Ray-lea/Argus/<版本号>
```

自动提交需要以下一次性准备与仓库配置：

1. 使用仅持有 `microsoft/winget-pkgs` fork、对 `Ray-lea/Argus` 无写权限的专用 Bot 账号，完成一次 Microsoft CLA 签署。
2. 为该 Bot 账号创建带 `public_repo`（同步上游工作流变更时含 `workflow`）权限的 Classic PAT，保存为仓库 Secret `WINGET_GITHUB_TOKEN`。
3. 视需要设置仓库变量 `ARGUS_WINGET_FORK_OWNER`（默认取令牌对应的账号名），并将 `ARGUS_WINGET_PUBLISH` 设为 `true`。
4. 正式启用后，停用第三方自动抓取任务（如 `SpecterShell/Dumplings` 的 `Tasks/Ray-lea.Argus`），避免同一版本重复提交拉取请求。

## 发布到 Scoop

Scoop 以官方社区桶 `ScoopInstaller/Extras` 为主渠道，分发双架构免安装单文件（`Argus_<版本>_x64.exe` 与 `Argus_<版本>_arm64.exe`）。按 Scoop 社区规范，仓库工作流不向 `ScoopInstaller/Extras` 提交仅更新版本号的拉取请求。清单通过 `checkver` 与 `autoupdate`（指向 GitHub Releases 与 `SHA256SUMS.txt`），由上游 Excavator 定时自动更新。

`scripts/packages.mjs generate` 同步生成参考清单 `scoop/argus.json`，符合 `ScoopInstaller/Extras` 规范（4 空格缩进、标准字段顺序、SPDX 许可证与权限说明 `notes`）。`scripts/tests/packages.test.mjs` 核对发布产物命名与 `SHA256SUMS.txt` 格式，防止改动破坏上游自动更新。
