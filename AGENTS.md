# AGENTS.md

给在本仓库工作的 AI 代理看的规则与经验。面向人的说明在 `README.md` 和 `docs/`（索引：`docs/README.md`），这里不重复。本文件只放处处适用的规则；改动下列目录中的文件之前，先读该目录的 AGENTS.md：

- `crates/argus-core/AGENTS.md`：采集层
- `crates/argus-app/AGENTS.md`：以普通权限启动程序、加速代理预设
- `src-gpui/AGENTS.md`：原生宿主、窗口与界面
- `vendor/AGENTS.md`：vendored GPUI 的补丁与升级
- `tools/window-probe/AGENTS.md`：测试实例的启动方式、步骤文件、模拟快照、测量场景与性能测量
- `scripts/AGENTS.md`：脚本的写法与发布脚本的验证
- `changelog/AGENTS.md`：更新日志的内容、译文与格式；发布或整理更新日志前必读
- `.github/AGENTS.md`：工作流的触发方式、action 版本与发布标签
- `packaging/AGENTS.md`：安装程序的文案与测试
- `docs/AGENTS.md`：文档的组织、写法与英文版 `docs-en/` 的同步规则
- `website/AGENTS.md`：官网设计与浏览器复核

## 项目

Argus 是 Windows 任务管理器：Rust 采集层 `argus-core`（NT 原生接口，不用 WMI）+ GPUI Kit 原生界面与宿主。目标是流畅、美观、现代、信息丰富；卡顿和性能回退按缺陷处理。进度见 `docs/roadmap.md`。

## 硬性约束

- 新增需要管理员权限、内核驱动或特权服务的能力，**先征得用户同意**。需特权或内核访问的硬件数据只经现有的特权服务与 PawnIO 固定模块读取；在现有权限与驱动边界内，可稳定获取且来源明确的数据，以及第三方开源仓库已有或经分析确认的数据，可直接使用。
- 开始前先看 `git status` 和 `git diff`：识别其他人或其他代理未提交的改动，不悄悄覆盖；需要替换时先把原改动另存为补丁并在回复中说明。构建在未触碰符号上失败时，稍后重试或改在独立工作树构建。
- 按问题选择证据：功能缺陷用复现、日志或测试验证，性能结论须有测量依据，窗口视觉问题用窗口捕获核对实际画面（见 `docs/design/window.md`）；文档、注释与静态文字按下文范围核对。
- 不要在开发机上自己提权。需要管理员环境的代码先在普通权限下用等价实验验证关键假设，再到一次性环境（nightly 运行器或实验虚拟机 `scripts/lab-vm.mjs`，无需另行征得同意；环境边界见 `docs/development/environment.md`）实测，并在回复中说明仍未经实测的部分。
- 破坏性变更（不再读取旧格式、移除兼容代码、删除功能）每次都要先征得用户同意并说明收益与维护负担（一次同意仅对该项有效）。默认保持已有数据与行为可用；读取或迁移 0.8 及之后版本数据的代码是升级兼容，不要当作遗留代码清理。
- 推送、打标签和发布须等用户明确要求。版本号只通过 `pnpm release` 修改，不手改版本文件；推送 `v*` 标签即正式发布。
- 不得替换 `resources/app.json` 中的更新公钥（`updater.pubkey`）、取消版本号验签或读取/索要私钥；后量子公钥 `updater.pqPubkeys` 与 `pqRequired` 仅由维护者按 `docs/development/release.md#后量子签名` 调整，测试签名只在一次性克隆里用临时密钥（详见 `docs/development/release.md#更新签名密钥`）。
- 不要在开发机上运行打包出来的安装程序：它会覆盖已安装 Argus 的卸载项和快捷方式。

## 不要打扰正在使用的桌面

开发机通常有人在同时使用。

- 不要把窗口调到前台、抢焦点，也不要截取整个桌面或用桌面复制录屏；只用 Windows.Graphics.Capture 抓 Argus 自己的窗口。
- 启动测试实例用现成脚本（`ui-shots`、`ui-steps`、`ui-smoke`、`perf-native` 等），它们以独立标识 `--test --identifier dev.argus.taskmanager.test.<标签>` 不激活地置底运行并自动清理；不换标识会与已安装的 Argus 冲突。自写启动代码或验证系统焦点（需在独立桌面进行）按 `tools/window-probe/AGENTS.md` 办理；不要在正在使用的桌面上自动触发再次启动、快捷键、托盘或任务管理器替换等激活路径。
- 偶尔弹出一个窗口可接受，接连弹出不行；可能显示界面的操作先试一次确认安静再重复，并清理临时条目。不要改动机器上真实的系统设置，测试用临时条目并清理。
- 保留开发者自行启动的开发实例（`start.bat` 及其监视进程），可直接改源文件由其自动重建。一次改动涉及多文件或中途无法编译时，动手前用 `node scripts/dev-hold.mjs on <原因>` 暂停自动重建、改完用 `off` 解除（用法见 `docs/development/README.md#暂停自动重建`），收尾前确认已解除。
- 自己启动的实例用完即关；测试控制仅使用隔离标识。

## 构建与界面核对

- 核对界面用开发构建（`cargo build -p argus --bin argus`），需发布行为或性能初测用快速构建（`node scripts/build.mjs --quick`），最终性能测量与交付前用发布构建（`node scripts/build.mjs`，全配置与耗时见 `docs/development/build.md`）。
- 截图、步骤与对照用 `ui-shots.mjs`、`ui-steps.mjs` 与 `compare-shots.mjs`（用法见 `docs/development/gpui/verification.md`，判读见 `tools/window-probe/AGENTS.md`）。
- `start.bat check`（即 `pnpm check`）是完整检查入口（步骤见 `docs/development/README.md`）；部分沙箱里用绝对路径运行 `start.bat`。
- 不要随手改动链接器、工具链或 `RUSTFLAGS`（会使依赖缓存失效）。增删或升级依赖后运行 `node scripts/notices.mjs` 并提交 `THIRD-PARTY-NOTICES.txt`。

## 验证范围与频率

按改动的实际影响选择最小且充分的验证，同一批改动收敛后集中执行一次。

| 改动 | 默认验证范围 |
| --- | --- |
| 文档、`AGENTS.md`、注释 | 核对差异、事实和本次新增或修改的链接；无需构建、代码测试或截图 |
| `locales/` 文案、资源配置 | 对应文件的格式与结构检查；涉及翻译键或占位符时运行 `pnpm i18n`；影响排版时只看相关界面 |
| 局部 Rust 逻辑 | 相关 crate 的格式检查，按需选择编译检查、Clippy 或开发构建，并运行受影响逻辑的相关测试 |
| 静态界面样式、布局、数字格式 | 复用或生成开发构建，核对受影响的画面与边界；按实际逻辑变更补相关测试 |
| Node 脚本 | 对应脚本的语法检查与相关测试文件；发布脚本另遵循 `scripts/AGENTS.md` 的隔离验证要求 |
| 官网 | 遵循 `website/AGENTS.md`，只验证受影响的页面和交互 |

- `pnpm verify <自己改动的文件…>` 按上表运行自动化检查（用法见 `docs/development/README.md#按改动运行检查`；共用工作区须传文件名以免带入他人改动）；新增步骤文件或页面模块时在 `scripts/lib/verify.mjs` 登记对应关系。
- 配置了构建机时（`node scripts/remote.mjs status` 可查），Clippy、Rust 测试与发布构建都在构建机运行：`pnpm verify` 与 `pnpm check` 自动使用，单独的 cargo 或构建命令经 `node scripts/remote.mjs run --or-here <命令>` 运行。开发构建、界面步骤、截图、性能测量与真实硬件读数留在本机，见 `docs/development/remote-build.md`。
- 复用已有检查结果，后续只改文档、注释或提交信息时不重跑代码检查；失败或新增改动只补跑受影响项。编译检查、Clippy、开发构建按目的选择，不依次全跑。
- 完整检查仅用于用户明确要求，或公共接口/数据格式/依赖/构建链广泛变更。发布前不在本地或 CI 上另行完整检查：推送标签后 `release.yml` 会运行 `check.yml`，通过后才发布（见 `docs/development/release.md#发布工作流中的检查`）。验证通过即可收尾，回复简述完成的验证及与本次改动直接相关的遗漏。

## Issue 与 PR 审核

- 审核、复核或跟进 Issue 与 PR 前先运行 `redocket next`，指定条目用 `redocket show <编号>`；沿用其中仍有效的结论与维护者决定，完成后用 `redocket submit` 写回，执行后用 `redocket done` 记录，不另建清单、审阅页或导出文件（全部命令见 `redocket help`，规则在 `.github/redocket.json`）。审核结论不等于许可：发布回复、合并与关闭须有维护者的决定。没有该命令的环境（如贡献者的电脑）跳过本节。
- 硬件适配与读数异常的 Issue（范围见 `.github/redocket.json` 的 `direct`）直接修复并提交，无须维护者逐项决定，也不经二次复核；确有必要复核时，以 `redocket submit` 提交维护者决定。
- 登记修复用 `redocket done --kind fix`，不填写下一步；发布后才能核对的内容登记为 `waitsFor` 为 `release` 的处理要点。多个条目用 `redocket done --file` 一次登记。无须修改代码的条目同样写回结论，不得仅在对话中说明。
- 完成的标准：命令输出的环节与预期一致，且处理范围内没有仍在“待 AI 审核”的条目（硬件适配与读数异常用 `redocket list --direct --stage review` 核对）。

## 提交

规范与流程见 `docs/development/release.md#提交信息`；发布、更新日志与工作流另见 `changelog/AGENTS.md` 与 `.github/AGENTS.md`。

- 完成相符验证后可直接提交到当前分支。
- 使用 Conventional Commits（按实际性质选 `fix`/`perf`/`docs` 等 type；scope 用 `core`/`service`/`host`/`ui`，跨模块省略；不兼容改动加 `!` 与 `BREAKING CHANGE:` 页脚），提交前用 `pnpm commitlint --message "<首行>"` 自查。首行写用户能看懂的变化，正文写原因与影响，不写入常规检查通过记录、测试过程或代理工作说明。
- 环境不支持交互式 `git add -p`：同一文件需拆分暂存或存在他人未提交改动时，用 `node scripts/stage-part.mjs <文件> [块号,…]` 按块暂存，提交前用 `git diff --cached` 核对。
- 历史文件、观察文件与特权服务 IPC 协议的版本号自上一发布标签最多变更一次，旧开发布局由开发脚本清除，变动前按 `crates/argus-core/AGENTS.md#格式与协议的版本号` 办理。

## 日志与隐私

- 日志（`%LOCALAPPDATA%\<标识>\logs\diagnostics\argus.log`）会附在公开的缺陷报告里：不要写入进程命令行、凭据、URL 参数、账户名、文件内容或未经筛选的异常原文。路径与限频写法见 `crates/argus-core/AGENTS.md#诊断日志`。
- 提交进仓库的内容不描述开发者本机信息与使用习惯（不写用户名、用户目录、装机软件、真实序列号/MAC/IP）；验证环境硬件规格可写，模拟数据用虚构值（Contoso、文档保留网段、本地管理 MAC）。

## 性能测量

修改帧调度、动画、绘制路径、缓存或采样频率等影响持续开销的逻辑时，用窗口探针与 `node scripts/perf-ab.mjs` 前后对照；静态布局、字体、数字格式与文案变更默认只核对画面。测量前先读 `docs/development/performance.md` 与 `tools/window-probe/AGENTS.md`。

## 约定

- 与用户交流使用用户语言；代码注释用英文。
- 用户可见文字写入 `locales/`（`node scripts/locale-keys.mjs add <文案文件>` 同步全部语言），界面用 `theme::label` 或 `argus_core::tr!`（详见 `docs/development/i18n.md`）；日志、panic 与注释不翻译。中文文案与文档遵循书面语与用词规范（见 `docs/development/docs-style.md`）。
- Rust 测试不断言具体文案、不调用 `set_locale`；CI 英文 1024×768 限制见 `.github/AGENTS.md`，本地可用 `ARGUS_LOCALE=en-US cargo test --workspace` 模拟。
- 改了行为要同步对应中文文档（`docs/`），日常不自动同步 `docs-en/`（见 `docs/AGENTS.md`）。
- 改设置或偏好默认值不写迁移（`settings.json` 只存非默认值，分组结构体加 `#[serde(default)]`）；已保存值须随升级变更时在 `crates/argus-view-logic/src/prefs.rs` 的 `MIGRATIONS` 末尾追加一步，格式或含义变化在读取处转换，`Settings::migrate` 只放幂等修正。
- 新功能逻辑独立成模块并带测试，及时拆分大文件；各 crate 顶层模块间不新增依赖环（解环方法见 `docs/development/README.md#模块依赖环`）。
- 从管理员权限进程以普通权限启动程序只经 `argus_app::tasks`（见 `crates/argus-app/AGENTS.md`）。

## 环境与工具

- 项目用 MSVC 工具链构建，仓库目录已设 `rustup override`（`stable-x86_64-pc-windows-msvc`），不要修改全局默认工具链或删除该 override。仓库外的工作树用 `cargo +stable-x86_64-pc-windows-msvc`；需要隔离构建时用 `node scripts/worktree.mjs add <名称>` 在 `target/worktrees/` 建工作树。
- `target/` 只放构建与测试产物（会被 `start.bat clean all` 清空）；进行中的设计稿放 `design.local/<主题>/`，已结束的调查、原始数据与交付物放 `archives.local/<日期>/` 并记入其 `README.txt`（均被 `*.local` 忽略）。
- Cargo 按文件时间戳判断重编：还原文件时用写入方式或更新时间戳，不要保留旧时间戳覆盖。
- Windows PowerShell 5.1 会剥掉传给原生程序参数的双引号（JS 写成文件再传路径）；含中文的 `.ps1` 须存为 UTF-8 with BOM。
- 改源文件用编辑工具（大文件先搜行号分段读取再改），不要写 node 或 shell 脚本按锚点替换（易因引号/空白不匹配导致半截写入；仅跨多文件机械替换且要求每锚点恰好匹配一次时才用脚本）。在 Git Bash 中不要用 `node -e`、`sed` 或 heredoc 写入含反引号、`$`、反斜杠的文本或长文本（先写文件再运行），传给 node 的路径写成 `C:/…`（不要用 `/c/…`），也不要运行没有输入内容的 `python -`（包括 `</dev/null` 与空 heredoc）：Python 3.14 会反复输出异常，直到超时。
- 在仓库中搜索用 `git grep -n --untracked` 或 Grep 工具，二者均遵守 `.gitignore`。不要在仓库根目录运行 `grep -r`：它会遍历 `archives.local/`、`target/` 与 `node_modules/`，耗时长，且命中多份源码副本。需要查找归档时，把具体目录写作搜索路径。
- Git Bash 会把以 `/` 开头的参数改写成路径（如 NSIS `/S`、`taskkill /PID`）：运行这类 Windows 程序用 PowerShell `Start-Process` 或设 `MSYS_NO_PATHCONV=1`。
