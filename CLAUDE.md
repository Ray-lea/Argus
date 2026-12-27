# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

> 本文件是给 Claude Code 的入口摘要。仓库的权威代理规则在根目录 **`AGENTS.md`**（规则更全），面向人的文档在 `README.md` 与 `docs/`（索引 `docs/README.md`）。动手前先读 `AGENTS.md`；改动下列目录前**必须**先读该目录的 `AGENTS.md`：
>
> `crates/argus-core/AGENTS.md`（采集层）、`crates/argus-app/AGENTS.md`（任务启动/代理预设）、`src-gpui/AGENTS.md`（宿主与界面）、`vendor/AGENTS.md`（vendored GPUI 补丁）、`tools/window-probe/AGENTS.md`（窗口探针与界面测试）、`scripts/AGENTS.md`（脚本）、`changelog/AGENTS.md`、`.github/AGENTS.md`（工作流）、`packaging/AGENTS.md`、`docs/AGENTS.md`、`website/AGENTS.md`。

## 常用命令

在仓库根目录（Windows、Git Bash 或 PowerShell）运行。Rust 工具链为 `stable-x86_64-pc-windows-msvc`（仓库目录已设 rustup override，最低 1.100.0 / CI 用 `.rust-version` 1.101.0，edition 2024）；Node 见 `.node-version`（`^24.24.0 || ^26.15.0`），pnpm 12.30.1。

> 配置了构建机时（`node scripts/remote.mjs status` 可查，见 `docs/development/remote-build.md`），Clippy、Rust 测试与发布构建都在构建机运行：`pnpm verify` / `pnpm check` 自动使用，单独的 cargo 或构建命令经 `node scripts/remote.mjs run --or-here <命令>` 运行；开发构建、界面步骤、截图、性能测量与真实硬件读数留在本机；`pnpm verify --local` 强制全部在本机运行。

| 目的 | 命令 |
| --- | --- |
| 开发版（监听源文件自动重建并重启） | `start.bat`（或 `start.bat dev`） |
| 暂停/恢复自动重建（多文件改动中途不可编译时） | `node scripts/dev-hold.mjs on [原因]` / `off` |
| 开发构建（界面核对用） | `cargo build -p argus --bin argus`（产物 `target/debug/argus.exe`） |
| 快速构建（无 LTO，性能初测/探针调用栈） | `node scripts/build.mjs --quick`（`target/quick/argus.exe`） |
| 发布构建 | `node scripts/build.mjs`（`target/release/argus.exe`）；加 `--installer` 出 NSIS 安装包 |
| 完整检查 | `start.bat check`（即 `pnpm check`：biome lint + docs:lint + i18n + Node 脚本测试 + `node scripts/feature-sharing.mjs`（依赖特性对齐）+ cargo fmt --check + clippy -D warnings + cargo test --workspace，target-dir `target/rust-analyzer`） |
| 按改动运行相关检查（优先用这个） | `pnpm verify <文件…>`（`--plan` 只列出，`--no-ui` 跳过界面步骤，`--local` 不使用构建机） |
| Node 脚本测试 | `pnpm test`（`scripts/tests/*.test.mjs`） |
| 模糊测试（限时） | `node scripts/fuzz.mjs [目标…]`（`--list` 列目标、`--seconds N`；见 `docs/development/README.md#模糊测试`） |
| 单个 Rust crate 测试（快速） | `cargo test -p argus-view-logic`、`cargo test -p argus-core` 等；单个测试加过滤名：`cargo test -p <crate> <名称>` |
| 用 CI 的英文环境跑测试 | `ARGUS_LOCALE=en-US cargo test --workspace` |
| 跨平台边界检查（macOS 目标 Clippy） | `pnpm check:portable`（改 `argus-plugin` / `argus-core` / `argus-view-logic` / `argus-app` 后） |
| ARM64 Clippy | `pnpm check:arm64` |
| 模块依赖环检查 | `node scripts/module-cycles.mjs` |
| 文案检查/同步 | `pnpm i18n`；新增文案 `node scripts/locale-keys.mjs add <文案文件>`（不属于已有分组的新键先在 `resources/plugin-policy.json` 归类） |
| 文档检查 | `pnpm docs:lint [文件…]` |
| 提交信息自查 | `pnpm commitlint --message "<首行>"` |
| 依赖增删/升级后 | `node scripts/notices.mjs` 并提交 `THIRD-PARTY-NOTICES.txt` |

**界面验证与性能测量**（测试实例以独立标识 `--test --identifier dev.argus.taskmanager.test.<标签>` 隐藏、非激活启动并自动清理；不要碰正在使用的桌面）：

```powershell
node scripts/build.mjs --probe                                   # 构建窗口探针（唯一需先构建的前置）
node scripts/ui-steps.mjs --list                                 # 列出步骤文件及说明
node scripts/ui-shots.mjs <标签> <步骤文件>                      # 按步骤驱动隔离测试窗口截图/录制/断言
node scripts/ui-smoke.mjs <标签>                                 # 各页面/主题/语言/窄窗口冒烟检查
node scripts/compare-shots.mjs                                   # 对照多次旧运行的画面变化
node scripts/perf-native.mjs <标签> [EXE路径]                    # 窗口探针测一个构建
node scripts/perf-ab.mjs                                         # 交替运行两个构建做前后对照
```

输出写到 `target/native-validation/<标签>`；步骤文件在 `tools/window-probe/`，格式与字段见 `docs/development/gpui/verification.md`。修改帧调度/动画/绘制/缓存/采样频率后须用 `perf-ab.mjs` 做前后对照（先读 `docs/development/performance.md`）；静态布局/字体/文案只核对画面。

**采集示例**（核对采集行为与耗时，`cargo run -p argus-core --example … --release`）：`dump`、`cpu_idle`、`hardware`、`hardware -- --details`、`disk_details`、`sampling_cadence`、`history` 等，完整清单与参数见 `docs/development/README.md#验证采集数据`。

**发布**：版本号只经 `pnpm release` 修改；推送/打标签/发布须用户明确要求；`changelog/AGENTS.md` 与 `docs/development/release.md` 为细则。

## 架构总览

Argus 是 Windows（x64/ARM64）原生任务管理器：Rust 直接调用 NT/Win32（**不用 WMI**），界面基于 GPUI Kit（vendored）。目标是流畅、现代、信息丰富；卡顿与性能回退按缺陷处理。

| 路径 | 职责 |
| --- | --- |
| `crates/argus-core` | 领域模型 + `#[cfg(windows)]` 原生采集/控制：进程快照（`collector.rs`、`process/`、`cpu.rs`、`system.rs`）、硬件（`hardware/`：CPU/传感器/内存/磁盘/GPU/NPU/电池）、历史记录（`history/` 五秒帧+分钟合并、`watch.rs`）、进程操作（`actions.rs`、`dump.rs`、`rules.rs`）、服务/启动项/连接/文件占用、诊断（`diagnostics`、`i18n::tr!`） |
| `crates/argus-service` | 可选特权 Windows 服务、固定 PawnIO 传感器模块、磁盘详情、ETW 每进程网络、任务管理器启动器/恢复辅助程序 |
| `crates/argus-app` | 用例编排、端口边界（`ports.rs`）、采样调度（`sampler/`）、设置、界面偏好、以普通权限启动程序（`tasks`）、安装辅助、自动化/AI 访问 |
| `crates/argus-view-logic` | 不依赖 GPUI/OS/`argus-app` 的纯界面逻辑：进程行与分组、列、显示筛选、偏好与迁移、区域格式、历史分桶、监控投影与任务栏排版（可跨平台编译） |
| `crates/argus-plugin` | 语言插件文件的格式、解析与校验（`bytes in, checked data out`：不执行插件代码、不访问文件/网络/系统接口，跨平台） |
| `crates/argus-fuzz` | 仅供测试使用的模糊测试工具（`fuzz_*` 测试用，见 `docs/development/README.md#模糊测试`） |
| `crates/argus-update-signature` | 更新的 ML-DSA-65 后量子签名（客户端校验 + 签名工具） |
| `src-gpui`（package `argus`） | GPUI 视图与组件（`frontend/`：tables、charts、pages）、原生宿主（`shell/` 窗口、托盘、任务栏/桌面监控、任务管理器替换、`activation`）、平台适配、更新器、开发/启动诊断 |
| `vendor/gpui*` | 打了补丁的 GPUI / 平台层 / D3D11 渲染器（`exclude` 于 workspace；补丁记录在各自 `ARGUS-PATCHES.md`，上游分支 `vendor-upstream` 仅本地保留） |
| `tools/` | `window-probe`（Windows.Graphics.Capture 窗口探针：界面步骤、性能测量）、`update-signer`、`plugin-cli`（语言插件命令行工具） |
| `resources/`、`locales/` | 应用元数据/图标/主题/动画参数（含 `plugin-policy.json` 文案键分组）；14 种界面语言文案（含 `native.json` 嵌入 `argus-core`） |
| `scripts/` | Node ESM 开发/检查/发布/生成脚本；可测逻辑在 `scripts/lib/`，测试在 `scripts/tests/` |
| `docs/`、`docs-en/`、`website/`、`changelog/` | 中文文档（唯一源）、英文文档（发版前才同步）、官网（Next.js）、各语言更新日志 |

**数据流**：采样线程按窗口状态（前台/最小化/托盘）选间隔 → 产出不可变 `Arc<Snapshot>` 直接给界面；界面用零拷贝索引组织进程分组/树，不逐拍序列化 JSON 或克隆进程行；曲线用采样时间戳、按显示节拍绘制。设置 `settings.json` 只存非默认值；界面偏好 `preferences.json`；历史按日文件在本地数据目录。需内核权限的数据（每核温度、CPU 电压等）只经特权服务 + 固定 PawnIO 模块；特权服务与宿主经管道 IPC 通信。任务管理器替换通过 IFEO `taskmgr.exe` 的 `Debugger` 指向 `argus-taskmgr-launcher.exe`，再由管理员身份的 `argus-admin.exe` 启动界面副本（见 `docs/architecture/task-manager.md`）。

**分层边界**：`argus-core` 的领域模型、`argus-plugin`、`argus-view-logic` 与 `argus-app` 的命令/端口类型必须无条件编译（`pnpm check:portable` 门控），Win32 实现加 `#[cfg(windows)]`，非 Windows 目标不返回模拟成功。各 crate 顶层模块间不得新增依赖环（`docs/development/README.md#模块依赖环`）。`windows` crate 在工作区是 0.101、vendored GPUI 是 0.62，两边之间只传原始句柄值。

**构建配置**：dev 对依赖与 `argus`/`argus-core`/`argus-view-logic` 用 `opt-level = 2`；`quick` 继承 release 但不做 LTO；release 开 LTO、静态 VC 运行库。不要随手改链接器/`RUSTFLAGS`/工具链（会触发依赖重编）。独立工作树：`node scripts/worktree.mjs add <名称>`（在 `target/worktrees/` 下）。`target/` 只放构建产物；进行中的设计稿放 `design.local/<主题>/`，已结束调查放 `archives.local/<日期>/`。

## 硬性约束（摘自 AGENTS.md，细节以 AGENTS.md 为准）

- **权限边界**：新增需要管理员、内核驱动或特权服务的能力先征得用户同意；不要在开发机上自提权；需特权的读数只走现有服务与 PawnIO 固定模块。从管理员进程以普通权限启动程序只经 `argus_app::tasks`。
- **不要打扰正在使用的桌面**：不要把窗口调到前台或抢焦点，不截全桌面（只用 Windows.Graphics.Capture 抓 Argus 自己的窗口）；用现成脚本启动隔离测试实例；不要在真实桌面自动触发再次启动、快捷键、托盘、任务管理器替换等激活路径；不要在开发机上运行打包出来的安装程序（会覆盖已安装 Argus 的卸载项/快捷方式）；测试不改真实系统设置。
- **破坏性变更**（不再读旧格式、删兼容代码、删功能）每次都要先征得同意；读取或迁移 **0.8 及之后版本**数据的代码是升级兼容，不当遗留代码清理。历史文件、观察文件与特权服务 IPC 协议的版本号自上一发布标签最多变一次（`crates/argus-core/AGENTS.md#格式与协议的版本号`）。
- **采集红线**：只用 NT 原生接口与 Win32 API（不引入 WMI）；禁止查询 PDH `\Thermal Zone Information(*)`（部分笔记本会触发限频锁频）；GPU 查询不得唤醒已断电独显，磁盘查询不得妨碍停转；硬件信息缺失保持“未知”，不造假；耗时查询不放在 UI 线程或采样线程。
- **隐私与日志**：日志会附在公开缺陷报告里——不写进程命令行、凭据、URL 参数、账户名、文件内容或未筛选的异常原文；提交内容不写开发者本机信息（用户名、目录、真实序列号/MAC/IP），模拟数据用虚构值。
- **文案与测试**：用户可见文字写入 `locales/`（界面用 `theme::label` / `argus_core::tr!`）；代码注释用英文；Rust 测试不断言具体文案、不调用 `set_locale`；CI 为英文系统 1024×768。
- **设置与偏好**：改默认值不写迁移（`#[serde(default)]`）；已保存值须随升级变更时在 `crates/argus-view-logic/src/prefs.rs` 的 `MIGRATIONS` 末尾追加。
- **更新公钥**：不得替换 `resources/app.json` 的 `updater.pubkey`、取消版本号验签或索要私钥。
- **提交**：Conventional Commits，`type(scope): 中文描述`（scope 用 `core`/`service`/`host`/`ui`，跨模块省略），首行 ≤100 字符、不加句号；正文写原因与影响，不写检查通过记录；完成相符验证后可直接提交当前分支；推送/打标签/发布等用户明确要求。开始前先看 `git status` / `git diff`，不覆盖他人未提交改动（拆分暂存用 `node scripts/stage-part.mjs`）。
- **文档**：改了行为要同步对应中文文档 `docs/`；日常不自动同步 `docs-en/`（仅发版前或用户明确要求时）；纯文档改动不构建、不跑代码测试。
- **Git Bash 坑**：以 `/` 开头的参数会被改写成路径（NSIS `/S` 等用 PowerShell `Start-Process` 或 `MSYS_NO_PATHCONV=1`）；含反引号/`$`/反斜杠的长文本先写文件再运行；Windows PowerShell 5.1 会剥掉传给原生程序参数的双引号；含中文的 `.ps1` 存为 UTF-8 with BOM。

## 验证范围与频率

按改动选择最小且充分的验证，同一批改动收敛后集中执行一次（细节见 `AGENTS.md` 表格）：

| 改动 | 默认验证 |
| --- | --- |
| 文档、`AGENTS.md`、注释 | 核对差异、事实与链接；不构建 |
| `locales/`、资源配置 | 格式/结构检查；涉及键或占位符跑 `pnpm i18n`；影响排版才看界面 |
| 局部 Rust 逻辑 | 相关 crate 格式检查 + 所需编译/Clippy + 受影响测试（纯视图逻辑优先 `cargo test -p argus-view-logic`） |
| 静态界面样式/布局/数字格式 | 开发构建 + 受影响画面核对；按逻辑变更补测试 |
| 曲线/帧调度/缓存/绘制路径 | `perf-ab.mjs` 前后对照 + 受影响界面步骤 |
| Node 脚本 | 语法检查 + `scripts/tests` 相关测试 |
| 官网 | 按 `website/AGENTS.md` 只验证受影响页面/交互 |

新增步骤文件或页面模块时在 `scripts/lib/verify.mjs` 登记对应关系。完整检查仅用于用户明确要求，或公共接口/数据格式/依赖/构建链广泛变更。
