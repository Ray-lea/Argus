# 开发指南

本页列出开发环境的要求与常用命令，说明开发版的运行方式，并介绍验证采集数据与分析崩溃转储的工具。

## 环境要求

在 Windows 上开发，需要以下工具：

- Visual Studio C++ Build Tools。
- Rust：stable 版的 MSVC 工具链，最低版本见 [Cargo.toml](../../Cargo.toml)，CI 使用的版本见 [.rust-version](../../.rust-version)。
- Node.js：版本见 [.node-version](../../.node-version)。
- pnpm：版本见 [package.json](../../package.json)。
- NSIS 3.13：构建安装包时使用。安装到默认目录即可，也可用 `ARGUS_NSIS` 指定 `makensis.exe` 的位置。

在仓库目录为 Rust 设置 MSVC 工具链的 override：

```powershell
rustup override set stable-x86_64-pc-windows-msvc
```

构建产物与验证结果位于 `target/`，见[构建目录与缓存](build.md#构建目录与缓存)。

## 常用命令

下表列出日常开发使用的命令，均在仓库根目录运行：

| 命令 | 用途 |
| --- | --- |
| `start.bat`、`start.bat dev` | 启动原生 GPUI 开发版，监听 Rust 与资源的变更 |
| `start-website.bat` | 启动官网开发服务器，实时预览页面、组件、样式与开发版文档 |
| `start.bat check` | 完整检查：文案、格式、文档、脚本测试、依赖特性、Clippy 与 Rust 测试 |
| `pnpm verify [文件…]` | 只运行改动涉及的检查，见[按改动运行检查](#按改动运行检查) |
| `pnpm docs:lint [文件…]` | 检查文档，见[文档规范](docs-style.md#检查工具) |
| `node scripts/fuzz.mjs [目标…]` | 限时运行模糊测试，见[模糊测试](#模糊测试) |
| `start.bat build` | 构建原生程序 `target/release/argus.exe`，内含任务管理器辅助程序 |
| `start.bat build installer` | 构建原生程序并生成 NSIS 安装包 |
| `start.bat clean` | 清理应用产物，保留依赖缓存 |
| `start.bat clean all` | 清空 Cargo 构建缓存 |
| `node scripts/vendor-patches.mjs init` | 新克隆或换机后运行一次，建立 vendored GPUI 的上游分支，见[新克隆与换机](gpui/vendor.md#新克隆与换机) |

## 按改动运行检查

`pnpm verify` 只运行改动的文件涉及的检查。不给文件时，取工作区的改动，包括未跟踪的文件。

各类文件对应的检查如下：

- 文案：Biome 与译文检查。
- 脚本：语法检查与脚本测试。
- Rust：格式检查、Clippy 与测试。Clippy 连同依赖改动包的包一起检查；测试使用与 CI 相同的英文环境。`argus-plugin`、`argus-core`、`argus-view-logic` 或 `argus-app` 有改动时，另以 macOS 目标运行 Clippy，见[工具链与发行配置](build.md#工具链与发行配置)。
- 依赖清单：[依赖特性对齐](build.md#依赖特性对齐)与第三方许可声明的核对。
- 界面：受影响的界面步骤文件。
- 文档：文档检查。

`pnpm verify` 的参数：

| 参数 | 作用 |
| --- | --- |
| `--since <提交>` | 另加该提交以来的提交 |
| `--no-ui` | 不运行步骤文件 |
| `--plan` | 只列出要运行的检查，不运行 |
| `--local` | 不使用构建机，全部在本机运行 |

路径与检查的对应关系在 `scripts/lib/verify.mjs` 中定义。

配置构建机后，Clippy 与 Rust 测试在构建机上运行，见[在构建机上编译与测试](remote-build.md)。

## 模块依赖环

`node scripts/module-cycles.mjs` 列出各 crate 顶层模块之间的依赖环，以及构成每个环的引用所在的文件与行。各 crate 目前均无依赖环，基线 `scripts/module-cycles.json` 为空。脚本测试据此检查，`pnpm verify` 在这些 crate 的源文件有改动时运行该脚本。

有模块进入依赖环时，检查失败并列出相关的引用。解开其中一个方向的引用，不把环写进基线，常用的办法有三种：

- 两个模块共用的类型移到二者都依赖的模块，原路径保留重导出，如 `argus-core` 的 `error.rs`。
- 下层模块需要通知上层时，由上层在安装时传入回调（如 `window_motion::install`）；跨多个模块的流程放在 crate 根，如宿主的 `exit_now`。
- 持有全部状态的对象只引用不依赖它的状态类型：宿主的 `Host` 引用 `hotkey.rs` 与 `update_state.rs`，用到 `Host` 的系统接入放在 `shell/hotkey.rs` 与 `updater.rs`。

脚本从源码文本中读取 `crate::` 与 `super::` 路径，不含仅在测试中编译的代码。路径指向 crate 根文件用 `use` 引入或重导出的名称时，计为引用该名称所在的模块。

以下引用不计入，因此结果是实际依赖的下限：

- 经 `use super::*` 引入后直接使用的名称，以及根文件通配重导出（`pub use 模块::*`）的名称。
- 定义在根文件中的函数与类型，以及导出到 crate 根的宏。

## 模糊测试

读取外部数据的代码配有模糊测试：把真实样例随机改坏后交给解析代码，核对程序不崩溃、不停滞，也不因损坏的长度字段申请过大的内存。发布构建在 panic 时直接退出，因此这类缺陷会让 Argus 无法使用。

每个目标是一个名称以 `fuzz_` 开头的普通 Rust 测试，与被测代码放在一起。`cargo test` 以固定种子运行固定的次数，不计时，结果与机器负载无关。需要更多用例时，用脚本限时运行：

```powershell
node scripts/fuzz.mjs                                     # 全部目标，每个 60 秒
node scripts/fuzz.mjs history watch --seconds 600         # 名称含 history 或 watch 的目标，每个 10 分钟
node scripts/fuzz.mjs --list                              # 列出目标
```

| 参数 | 作用 |
| --- | --- |
| `--seconds <秒>` | 每个目标运行的时间，默认 60 |
| `--seed <整数>` | 随机种子，默认取当前时间；种子相同，用例的顺序也相同 |
| `--jobs <个数>` | 同时运行的目标数，默认为处理器数的一半，最多 8 |
| `--output <目录>` | 日志与失败输入的目录，默认 `target/fuzz` |

限时运行时还检查停滞：同一输入连续三次都超过 1.5 秒视为失败，45 秒仍未返回则结束该目标。

### 重现失败

目标失败时输出失败的位置、调用栈和缩减后的输入，并把输入保存为 `<输出目录>/<名称>/<类型>-<序号>.bin`，其中名称为 `Fuzz::new` 的第一个参数。设置 `ARGUS_FUZZ_INPUT` 后，目标只运行这一个输入：

```powershell
$env:ARGUS_FUZZ_INPUT = "D:\Argus\target\fuzz\host-import-time\panic-0.bin"
cargo test -p argus --lib fuzz_import_dialog_time -- --nocapture
```

修复后，为该输入另写一个说明问题的普通测试，与修复一同提交。

### 新增目标

目标用 `argus-fuzz` 编写，不需要登记，`scripts/fuzz.mjs` 按名称找到它：

```rust
#[test]
fn fuzz_saved_columns() {
    argus_fuzz::Fuzz::new("view-saved-columns", [r#"{"name":180}"#])
        .json()
        .run(|input| {
            std::hint::black_box(parse(input));
        });
}
```

- 样例须是有效的输入，并覆盖格式的各个分支。`words` 给出格式中的关键字，`json` 让一半的用例改动 JSON 的值。
- 数据带校验和时，目标先改动内容，再重算校验和，否则用例都停在校验处。
- 被测代码接受数值而非字节时，用 `Fuzz::values` 与 `Source` 从输入中取值。
- 单个用例较慢时用 `cases` 减少次数，使目标在 `cargo test` 中不超过约 1 秒。
- 目标不得改动系统，也不得访问输入中的路径，因为路径可能指向网络位置。

`argus-plugin` 的依赖受限，其目标 `fuzz_language_plugins` 不使用 `argus-fuzz`，但读取相同的[环境变量](environment.md#模糊测试)。

## 开发版

开发版由 `start.bat` 启动。开发脚本在编译成功后，把 EXE 复制到独立的目录，再请求上一个开发实例退出；编译失败时，正在运行的版本继续可用。不同的工作区使用各自的设置与单实例锁。

终端显示进程 ID、编译结果与退出状态，并持续监听源文件。开发版默认显示主窗口，传入 `--hidden` 时隐藏启动。按 Ctrl+C 结束开发会话。

### 开发版特权服务

需要特权服务时，在 `start.bat` 启动的窗口中打开**设置 → 权限**，安装或更新一次开发版特权服务。保持这个终端运行。之后每次成功重建，脚本都会用本次会话的密钥签署运行副本，协议兼容时可继续使用原服务。

> [!CAUTION]
> 开发服务信任本次监听期间签署的构建。请只在受信任的工作区启用，保护好源文件、构建工具和输出目录。结束监听后，已签署的副本仍可使用原服务，直至更新或卸载服务。

重新启动 `start.bat` 会生成新密钥。切换到新会话或其他工作区后，请在目标窗口中单击**更新服务**。已连接且版本一致时，**手动更新服务**用于同步服务端代码，日常重建无需单击。更新需要管理员授权。

若每次重建都提示更新，先检查启动终端是否显示“后续自动重建沿用本次授权”。旧监听进程会继续使用启动时加载的脚本。请在原终端按 Ctrl+C 结束监听，重新运行 `start.bat`，再到新窗口更新一次服务。

`start.bat dev --once` 和直接运行的 Cargo 产物采用整文件校验。开发版的 `ArgusPrivilegedDev` 与正式版的 `ArgusPrivileged` 互相独立，详见[调用程序的验证](../architecture/privileged-service.md#调用程序的验证)。

### 暂停自动重建

一次改动涉及多个文件，或中途的源码无法编译时，可先暂停自动重建，改完后再恢复：

```powershell
node scripts/dev-hold.mjs on [--minutes N] [原因]   # 暂停自动重建
node scripts/dev-hold.mjs off                      # 恢复自动重建
node scripts/dev-hold.mjs                          # 显示当前的暂停
```

开发脚本把暂停期间的修改合并为一次重建，开发实例只重启一次。暂停默认 20 分钟后自动结束，最长 120 分钟。已经开始的编译不受影响；编译期间排队的修改同样等到暂停结束后再重建。

### 提示语言

开发脚本的控制台提示优先读取 `ARGUS_LOCALE`（见[环境变量](environment.md#语言)），未设置时跟随 Windows 显示语言（中文显示简体中文，其余显示英文）。在 PowerShell 或 cmd 中临时切换示例：

```powershell tab="PowerShell"
$env:ARGUS_LOCALE = "zh-CN"
```

```bat tab="cmd"
set ARGUS_LOCALE=zh-CN
```

批处理文件运行结束后自动恢复控制台代码页；脚本生成的文件（许可声明、README 素材等）按自身语言规则生成，不受提示语言影响。

### 开发数据的清除

数据格式与协议的版本号自上一个发布以来最多变更一次，同一周期内的后续不兼容改动沿用该版本号。因此，此前的开发构建写下的文件可能无法读取。这些文件由开发脚本清除，应用本身不删除。

开发脚本按以下方式清除：

- `scripts/dev-data.json` 为每类数据记录一个修订号。
- 每次启动新构建前，脚本比对开发配置目录中 `dev-data.json` 记下的修订号，删除修订号有变化的类别在历史目录中的文件。`history` 为日文件及其旁文件，`watch` 为观察文件。
- 脚本只处理以发布标识为前缀的开发标识。历史目录与已安装的 Argus 相同时，不删除。

不经开发脚本时，`node scripts/dev-data.mjs` 执行同样的比对，`node scripts/dev-data.mjs clear <类别>` 立即清除指定的类别。

> [!IMPORTANT]
> 运行 `node scripts/dev-data.mjs clear <类别>` 之前，先退出使用该标识的 Argus。

## README 素材

以下命令生成各语言 README（根目录 `README.md` 与 `readme/`）中的图片：

| 命令 | 生成的内容 |
| --- | --- |
| `node scripts/readme-previews.mjs` | 中英文 README 的浅色与深色进程页截图，取自当前发行构建 |
| `node scripts/readme-features.mjs` | 各语言 README 特性区的浅色与深色操作演示，界面文字取自 `locales/` |
| `node scripts/supporters.mjs` | 各语言的支持者与致谢卡片，数据取自 `website/src/data/supporters.json` |
| `node scripts/lang-bar.mjs` | 各语言 README 顶部语言导航的浅色与深色磁贴，文案取自 `scripts/lib/lang-bar.mjs` |
| `node scripts/site-badge.mjs` | 各语言 README 顶部官网链接的浅色与深色磁贴，文案取自 `scripts/lib/site-badge.mjs` |

操作演示保存在 `docs/images/features/`，语言导航保存在 `docs/images/languages/`，官网链接保存在 `docs/images/website/`。`supporters.mjs`、`lang-bar.mjs` 与 `site-badge.mjs` 同时改写各 README 中对应的区块或链接。

## 使用指南截图

`node scripts/guide-shots.mjs` 用快速构建和 README 预览图的模拟桌面，按深浅两种主题截取使用指南中的界面，保存在 `docs/images/guide/`。窗口为 1280 × 800，像素尺寸随显示器的缩放比例；截取的页面与操作写在 `scripts/lib/guide-shots.mjs`。页面中的写法见[截图](docs-style.md#截图)。

## README 预览图的生成方式

README 预览图在启用透明效果的 Windows 11 上生成。探针让测试窗口保持在最底层，并通过 `WM_NCACTIVATE` 让 Windows 绘制激活态的 Mica，再与同一主题的失活截图对照。键盘焦点留在当前应用。

导出时，探针用 16 位浮点的窗口采样补足云母底色的渐变，并以有序抖动写入 sRGB PNG。底色以原生 SDR 读数为准，其余区域直接使用窗口的原始像素。

五条曲线回放 `tools/window-probe/fixtures/readme-trace.json` 中约每秒一次的 60 个连续读数，保留相对采样时间、CPU 与 GPU 占用、内存占比、磁盘读写速率和网络收发速率。内存占比换算为模拟机器的容量，进程表按模拟进程的占比分配负载。应用图标取自对应程序的 Windows 图标资源。

界面更新后重新运行同一命令，即可用同一组数据对照新旧预览图。

## 验证采集数据

`argus-core` 与 `argus-service` 自带若干示例，可直接打印采集结果。独立示例的程序文件与 Argus 不同，特权服务会拒绝其直接请求。需要服务读数时使用 Argus 本身，检查并发、授权和缓存时使用[隔离管道测试](../architecture/privileged-service.md#单元测试)。

常用命令如下：

```powershell
cargo run -p argus-core --example dump --release                 # 进程（按 CPU 排序）
cargo run -p argus-core --example cpu_idle --release -- 30       # CPU 占用与旧空闲计数、% Processor Time、Utility、进程合计、空闲周期逐秒对照
cargo run -p argus-core --example process_columns --release      # 新增进程计数与采样耗时
cargo run -p argus-core --example sampling_cadence -- 120 --trace # 快照间隔、分项耗时与过期进程计数
cargo build -p argus-core --example process_sources --release    # 构建普通权限进程来源对照工具
node scripts/process-sources.mjs comparison --samples 60 --interval 1000 # 三路交替采集及数值校验
cargo run -p argus-core --example gpu_memory --release -- <PID>  # 进程显存与原生预算用量对照
cargo run -p argus-core --example hardware --release             # CPU、传感器、内存、磁盘、网络、GPU、NPU、电池，及全部能量计量与温度区（sensor sources 一行）
cargo run -p argus-core --example hardware --release -- --details # 逐插槽内存参数和连续六次 GPU 详情采样
cargo run -p argus-core --example disk_details --release -- 0    # 磁盘 0 的单次详情与查询耗时
cargo run -p argus-service --example network_cadence --release -- 500 # 网络采样路径对照
cargo run -p argus-service --example sensor_cadence -- 60        # 传感器客户端的轮询与服务不可用状态
cargo run -p argus-core --example m3 --release                   # 服务、启动项、连接与一次文件占用查询
cargo run -p argus-core --example lockers -- C:\Windows\System32\ntdll.dll # 占用指定文件的进程
cargo run -p argus-core --example gpu_processes --release        # 每进程 GPU 占用与采集耗时
cargo run -p argus-core --example gpu_diagnostics --release -- <PID> 10 # 连续对照该进程的 GPU 引擎、整体计时与 NVML
cargo run -p argus-core --example gpu_compute --release          # NVIDIA Turing 及以上：有界 CUDA 测试负载
cargo run -p argus-core --example app_windows --release          # 归入“应用”的进程（拥有任务栏窗口）与查找耗时
cargo run -p argus-core --example sessions --release             # 有用户登录的会话、各会话的进程数与枚举耗时
cargo run -p argus-core --example signatures --release           # 检查正在运行的程序的签名：各状态的文件数与耗时，以及命中缓存文件时的耗时
cargo run -p argus-core --example history --release -- 60        # 记录 60 秒历史：每次采样的开销、每帧大小、查询耗时
cargo run -p argus-core --example history_switch --release -- <历史目录的副本> # 历史页各时间范围（5 分钟至 7 天）按图表宽度查询的耗时
cargo run -p argus-core --example cpu_identity --release         # CPU 型号、基准频率及其来源、处理器数与 Windows 报告的空闲状态驻留
cargo run -p argus-core --example process_watch --release        # 用自身启动的辅助进程实测进程观察的记录
cargo run -p argus-core --example snapshot_trace --release -- record <秒数> <输出文件> # 每秒记录一次快照，匿名后供历史写入回放；改用 check <文件> 校验，keys 列出字段
cargo run -p argus-service --example sensor_bridge --release     # 传感器快照的序列化耗时、关闭内核传感器时的桥接开销与显卡厂商库的读数
cargo run -p argus-service --example pawnio_package --release -- <安装包> # 校验 PawnIO 安装包的摘要与 Windows 签名，不运行安装程序
```

`pawnio_package` 的参数改为 `--download-check` 时，校验官方下载的安装包。特权服务相关的 `sampling_bridge`、`handle_lockers`、`inspect_process`、`network_provider` 与 `admin_startup` 见[示例程序](../architecture/privileged-service.md#示例程序)。

以下各节说明部分示例的参数与输出。

### 进程采集

`sampling_cadence` 每秒采样一次，参数为采样次数（1–300）。`--trace` 记录固定采集阶段的起止与耗时，输出仅包含时间、序号与计数，可据此区分原生查询的延迟与界面刷新的问题。原生查询与快照采集可能在不同线程完成，阶段记录按名称配对。

`process_sources` 对照三条采集路径：完整的 `SystemProcessInformation` 快照、仅枚举身份的 `SystemBasicProcessInformation`，以及轻量名单加缓存句柄的逐进程计数。`process-sources.mjs` 按正序、逆序各运行一轮，每段排除三次预热，记录墙钟耗时、线程与进程的 CPU 时间、权限覆盖率、内存与句柄开销。超时时仅终止自身启动的采集程序。

结果位于 `target/process-source-validation/<标签>/report.html` 及同目录的 JSONL，追加 `--report-only` 可从已有记录重建报告。工具要求普通权限，只修改自身的功耗限制，不改变系统配置，也不访问特权服务。

三条路径的覆盖范围不同：

- 轻量名单只有 PID、父 PID 与实例序号。
- 逐进程路径采集累计 CPU 时间、EX2 私有工作集、工作集、提交、通用 I/O 与句柄数。磁盘专用字节、周期法 CPU 占用、线程数与暂停状态仍需其他来源。
- 独立的 `compare` 阶段用前后两次完整快照夹取逐进程读数，按创建时间匹配实例，检查累计 CPU 与 I/O 计数的区间及内存差异；进程自身不参与数值校验。

各路径的能力由实际调用的结果判定，接口不受支持时保留原始错误码。

`node scripts/test-process-roster.mjs <标签> target/debug/argus.exe` 启动隔离、不激活的开发测试窗口，并延迟完整计数的回复。它只创建和结束自身的空闲 Node 子进程，检查名单及时增删、计数补齐后保留选择、迟到的回复不恢复已退出的进程，以及系统曲线继续更新。测试延迟的入口只在开发构建的 `--test` 实例中提供；窗口捕获与结果位于 `target/native-validation/<标签>`，结束时清理测试配置。

### 句柄关闭夹具

`handle_close_fixture` 保留第一阶段的用户态关闭实验，仅使用自身创建的普通权限临时进程，不连接 UI、自动规则或特权服务，也不接受 PID 或目标程序路径参数：

```powershell
cargo run --locked -p argus-core --example handle_close_fixture
```

程序拒绝管理员权限，在临时目录创建两份不同路径、同名的测试程序。目标只创建虚构名称的 Event、Semaphore 和自己的临时文件；子进程不显示窗口，由作业对象及持有的进程句柄负责清理，结束后删除临时目录。输出为一条 JSON，包含各场景结果和清理状态。

夹具验证对象副本比较、同名文件的不同打开实例、完整程序路径与对象条件、数值复用、一次性凭据，以及回复丢失、提交前取消、超时和未完成意图恢复。账户与会话的反例仅注入不匹配的选择条件，不启动其他账户或会话的进程；唯一性检查只覆盖目标登记的测试对象，不是生产句柄表枚举器。

同对象重新打开到相同句柄值，以及复核成功后目标再次变化，作为明确的能力限制报告。这两种场景不提交关闭，不能把夹具通过解读成核验与关闭已经原子化。未知结果不按目标后来是否存在倒推成功或失败，也不重新提交到同一仍存活实例。

仅运行原型的纯逻辑测试可用 `cargo test --locked -p argus-core --example handle_close_fixture`；它不会启动实机夹具。

### 手动关闭链路夹具

手动菜单使用独立的 `argus_core::handle_close` 模块与普通权限本地辅助进程。运行以下夹具验证实际准备／提交链路：

```powershell
cargo run --locked -p argus-service --example close_handle
```

### 普通权限通道与安全回归

验证正式宿主使用的普通权限启动器与本地认证管道时，运行 `cargo run --locked -p argus-app --example handle_close_worker`。它复用同一组临时目标，测试中通过独立进程丢弃提交前后回复，验证未知结果阻断。两个夹具都应以普通权限运行；不要向夹具传入业务进程。

仅验证“同一程序但 PID 不符的连接者不能收到操作请求”，可运行：

```powershell
cargo test --locked -p argus-service --lib a_same_image_but_wrong_client_pid_never_receives_the_gate -- --ignored
```

此测试只启动并清理自身的隐藏临时子进程。

夹具仍只接受自身创建的临时进程，覆盖五种对象类型、匿名事件、不同路径的同名程序、其他引用、数值复用、取消、过期及提交前后丢失回复。故障注入仅存在于示例可执行文件，不是应用环境开关或服务操作。全程约需一分钟。

界面模拟验证用 `node scripts/ui-steps.mjs process-handle-close handle-rules rules-window`，不执行本机关闭。夹具同时验证独立自动规则的多条管理、延后出现对象、持久化、伪造路径缓存与未知作用域阻断；候选进程只来自夹具自己的临时进程。特权服务协议不参与这条链路。

验证未知结果阻断时，从提交记录取得原句柄值，确认同名对象已换到其他数值。重新加载规则后，由临时目标进程自行查询当前句柄的类型和完整对象名，避免把其他对象复用的有效数值误判为原对象仍在。

### 磁盘与会话

`disk_details` 以普通权限按指定的物理磁盘编号读取一次后退出，输出 JSON、各查询的状态与耗时。它独立于应用与常驻采样，不修改设备配置。

- 默认遮盖序列号。需要核对设备身份时，追加 `--include-serial`。
- `--extended` 在当前进程的权限下执行特权服务使用的固定 ATA、SAT 与 SCSI 只读查询，权限不足时返回相应的状态。

`sessions` 默认以字母代替账户名，输出可直接附在报告中；追加 `--names` 显示“域\账户名”。

### 传感器

`sensor_cadence` 默认每秒经非阻塞客户端读取一次，参数为采样次数（1–300）。开发构建请求开发服务，发行构建请求正式服务。示例不安装、启动或更新服务与驱动。启用程序验证的服务会拒绝示例，输出中的不可用状态与驱动是否正常无关。

输出包括传感器状态、封装温度、各核心字段的有效数量、核心编号、指标种类与请求耗时。`sensor_cadence` 的参数：

| 参数 | 作用 |
| --- | --- |
| `--direct` | 对照服务的原始回复 |
| `--memory` | 输出常规采样中的内存时序、温度和采集状态。搭配 `--direct` 时还可测量两次服务请求合计用时 |
| `--collector` | 把完整的进程与设备采集纳入客户端路径，检查长耗时的影响 |
| `--pause` | 中途暂停消费 20 秒，验证独立轮询 |

### 网络

`network_cadence` 无参数运行时启动原生诊断入口，在程序目录写入 `network-launcher.log` 与 `network-results-*` 结果目录；程序目录只读时使用系统临时目录。它依次对照既有服务、本地完整快照、半秒刷新与 ETW 原始字节数，流量限于本机回环，每项超时 60 秒。本地 ETW 采集需要相应的权限。

单项运行的参数为 `<间隔毫秒> <时长秒>`，自动化运行可使用 `--suite --no-wait`。`network_cadence` 的其他参数：

| 参数 | 作用 |
| --- | --- |
| `--collector` | 每轮重新采集进程快照 |
| `--local` | 使用独立的 ETW 会话 |
| `--local --raw-local` | 输出原始字节数 |
| `--local --dual-local` | 同时开启两个独立会话，第 8 秒关闭其中一个，核对另一个会话继续收集 |
| `--alternating` | 测试流量每半秒交替变化，检查每次刷新是否重新计算速率 |

快速送达事件使用 [ControlTrace 的 FLUSH 操作](https://learn.microsoft.com/en-us/windows/win32/api/evntrace/nf-evntrace-controltracew)，在独立的线程中执行。

`network_provider` 示例对照 manifest 提供者的原始订阅、同步启用、完整筛选与私有系统网络通道，记录事件元数据、丢失计数及测试进程的收发字节数：

```powershell
cargo run -p argus-service --example network_provider --release -- --no-wait
```

系统通道的隔离方式见 [Windows 系统跟踪会话](https://learn.microsoft.com/en-us/windows/win32/etw/configuring-and-starting-a-systemtraceprovider-session)。

### GPU

`gpu_diagnostics` 输出带时间戳的 JSONL，包含目标进程的引擎身份、计数区间、整机占用与可用的 NVIDIA 核心读数。对照时保持相同的负载，并核对适配器、引擎与采样区间。

`gpu_compute` 在 12 秒内反复提交 40 ms 的短 CUDA 负载，每次之后休息 160 ms。实际的 GPU 利用率以计数器为准。

### 启动诊断

独立的启动诊断工具复用宿主的静态 VC 运行库配置。先构建宿主发行构建所需的辅助程序，再构建诊断工具：

```powershell
cargo build -p argus-service --bins --release
cargo build -p argus --example startup_diagnostics --release
```

运行时必须指定 `--stage collector|gpu-windows|nvml --output <新的日志文件>`，每次只执行一个分支：

- `collector`：创建完整的采集器并取一次快照。
- `gpu-windows`：使用 Windows 的 GPU 查询，不加载 NVML、ADL 与 IGCL。
- `nvml`：仅初始化 NVIDIA SDK 并执行其既有的读取。

工具不创建界面，不请求特权服务，也不启用网络 ETW。阶段记录同步写入磁盘；输出文件已存在时拒绝覆盖，缺少参数时不执行采集。界面侧的独立图形对照见[启动参数](gpui/verification.md#启动参数)中的 `--fixture` 与 `--startup-trace`。

## 分析崩溃转储

用户报告蓝屏或绿屏时，可请对方提供 `C:\Windows\Minidump` 下的转储文件，再用 `triage-dump.mjs` 分析。该脚本不需要调试器，只读取转储文件：

```powershell
node scripts/triage-dump.mjs <转储文件>
```

> [!CAUTION]
> 输出含有报告者机器上的驱动与进程名称，仅用于分析。不要原样贴到公开的问题或提交中，转储文件与输出也不放进仓库。

### 输出的内容

输出包括以下内容：

- 停止代码及其参数
- 系统时间与开机时长
- 出错线程所属进程的映像名
- 处理器上下文与陷阱帧所在的位置
- 出错线程栈上指向已加载驱动的地址（`模块+偏移`，由内向外合并连续地址；含过期栈值，按驱动链整体走向判读）

### 子命令

其他子命令用于进一步核对：

| 子命令 | 用途 |
| --- | --- |
| `drivers [正则]` | 列出已加载的驱动及其地址范围 |
| `stamps [正则]` | 给出驱动的链接时间与校验和，用于判断驱动版本 |
| `trap` | 读取 0x139 停止代码的陷阱帧与异常记录 |
| `mem <地址> [长度]` | 读取转储中保存的内存 |
| `blocks`、`find`、`scan`、`tail` | 查看转储本身的布局 |

### 存储控制器的驱动

存储相关的崩溃还需要报告者存储控制器的驱动信息。可请对方在普通权限的 PowerShell 中运行：

```powershell
Get-PnpDevice -PresentOnly | ? { $_.Class -in 'DiskDrive','SCSIAdapter','HDC' -or $_.Service -match 'nvme|stor|vmd' } | ft Class, FriendlyName, Service
```
