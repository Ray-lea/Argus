# 构建与缓存

本页说明 Windows 构建的工具链与发行配置、构建脚本、程序资源与图标、开发配置与编译耗时、链接器、构建缓存、`quick` 构建与独立工作树。

## 工具链与发行配置

Windows 构建使用 `stable-x86_64-pc-windows-msvc` 或 `stable-aarch64-pc-windows-msvc`。在 x64 开发机上，前者通过仓库目录的 rustup override 选择。

GitHub Actions 使用 [`.rust-version`](../../.rust-version) 固定的版本，升级方法见[升级 Rust](release.md#升级-rust)。

发行配置启用 LTO，静态链接 VC 运行库，使用系统的 Universal CRT。`build-support/windows-runtime.rs` 按目标架构（x64 或 ARM64）为应用、服务和测试配置运行库。

`argus-plugin`、`argus-core`、`argus-view-logic` 与 `argus-app` 将跨平台数据模型、接口与 `#[cfg(windows)]` 实现分离。以下命令以 macOS 目标对这四个包运行 Clippy，核对平台边界：

```powershell
rustup target add aarch64-apple-darwin   # 仅首次需要
pnpm check:portable
```

CI 的 `check.yml` 运行同一项检查；`pnpm verify` 在这四个包有改动时运行它。

## 构建脚本

`scripts/build.mjs` 先构建任务管理器启动器与恢复程序，再将它们嵌入 `argus.exe`。`scripts/bundle.mjs` 调用 NSIS 生成安装包，并校验主程序 PE 架构，以及主程序从 `comctl32.dll` 导入的函数在系统自带的 5.82 版中均存在（原因见[程序资源与图标](#程序资源与图标)）。

`bundle.mjs` 最后列出主程序、安装包与主程序各节的大小，并与 `packaging/size-budget.json` 中该架构的预算比较。超出预算 5% 以上时给出提醒，不中止构建；在 GitHub Actions 中，结果同时写入作业摘要。体积按预期增长时，在同一提交中更新预算。

两个脚本的参数：

| 参数 | 适用的脚本 | 作用 |
| --- | --- | --- |
| `--arch x64`、`--arch arm64` | `build.mjs`、`bundle.mjs` | 指定目标架构，不指定时跟随当前 Windows 架构 |
| `--skip-helpers` | `build.mjs` | 复用已签名的辅助程序，供签名流水线使用 |
| `--helpers-only` | `build.mjs` | 只构建任务管理器启动器与恢复程序，供签名流水线使用 |
| `--probe` | `build.mjs` | 只构建窗口探针 `target/release/argus-window-probe.exe` |
| `--quick` | `build.mjs` | 以 `quick` 配置构建，见 [quick 构建](#quick-构建) |

交叉指定其他架构时，`build.mjs` 输出到 `target/<triple>/release`。`bundle.mjs` 生成对应架构的安装包。

## 程序资源与图标

GPUI 提供应用的 Windows manifest，声明普通权限、PerMonitorV2 DPI 感知和 Common Controls。应用构建脚本嵌入图标与版本资源；任务管理器启动器与恢复程序只嵌入版本资源，管理员启动的 `argus-launcher.exe` 即该启动器的副本。

主程序不依赖 manifest 中的 Common Controls 6 才能启动。安装程序从临时目录运行主程序的副本 `argus-version.exe` 来比较版本，在部分电脑上这个进程加载的是 `System32` 中的 `comctl32.dll` 5.82。导入一个 5.82 版缺少的函数，程序就会提示找不到入口而无法启动。

`GetWindowSubclass` 因此与 Windows SDK 的导入库一样按序号 411 导入，见 `src-gpui/src/subclass.rs`。仅 6.0 版才有的 `TaskDialogIndirect` 在弹出对话框时才查找，见 vendored GPUI 的 `src/task_dialog.rs`。

### 图标的来源

各尺寸图标通过 `node scripts/icons.mjs` 生成，来源如下：

- 16、20、24、30、32、36、40、42、48 px：取 `resources/icons/logo-<尺寸>.svg` 的整像素母版。
- 64 与 256 px：取 `resources/logo.svg`。

界面里的标志按设备像素尺寸选用同一组来源：64 px 以下取不大于该尺寸的最大像素母版并居中，64 px 起用矢量标志。托盘的**应用图标**样式按系统小图标尺寸加载图标资源，同样取到对应的像素母版。

### 图标缓存的刷新

资源管理器按路径和序号缓存图标。更新沿原名替换 `argus.exe` 和管理员启动的 `argus.ico` 后，资源管理器不会自行换用新图标。

因此，安装程序在安装与更新结束时运行新的 `argus.exe --argus-refresh-icons`。它先通知外壳丢弃图标缓存，再逐个通知任务栏重新读取当前账户固定的快捷方式。桌面快捷方式、开始菜单与任务栏固定项（以及并入固定项的运行中按钮）随之换用新版本的图标。

这一通知须由与资源管理器同位数的进程发出，32 位的安装程序自己发出时无效。托盘图标由运行中的程序从自身资源加载，不经过这一缓存。

## 开发配置

开发配置对依赖、`argus`、`argus-view-logic` 与 `argus-core` 使用 `opt-level = 2`，兼顾表格滚动与采样性能。项目代码保留行号以供回溯。

`cargo test` 继承开发配置，其中 `argus`、`argus-core`、`argus-view-logic` 在测试配置下按 `opt-level = 0` 编译。第三方依赖仍按开发配置编译。运行开发实例用 `cargo build -p argus --bin argus` 的产物。

开发构建的 DirectX 着色器启用优化并保留调试信息。性能对照使用发行构建，统一窗口尺寸、画质和显示条件。

## 链接器

x64 的开发构建与测试使用 Rust 自带的 `rust-lld`，配置见 [`.cargo/config.toml`](../../.cargo/config.toml)。链接 `argus.exe` 由使用 `link.exe` 时的 11 至 36 秒降到 5 至 7 秒。

发行、`quick` 与窗口探针的构建使用 MSVC 的 `link.exe`。Cargo 不能按配置选择链接器，由 `scripts/build.mjs` 通过环境变量指定。`bundle.mjs` 核对主程序由 `link.exe` 链接，否则中止打包。ARM64 始终使用 `link.exe`。

直接运行 `cargo build --release` 或 `cargo run --release` 时使用 `rust-lld`，与 `build.mjs` 共用 `target/release`，交替使用会重编两者共有的依赖。`target/worktrees/` 中的工作树也读取主工作区的这份配置，其中较早提交的 `build.mjs` 不会指定 `link.exe`。遇到这两种情况时，先在当前终端指定链接器：

```powershell
$env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_LINKER = "link.exe"
```

## 界面逻辑的编译耗时

界面中不依赖 GPUI 的逻辑在 `argus-view-logic`（见[原生界面](../architecture/frontend.md)），它的测试不经过界面 crate。在 i5-13500HX 开发配置下改动单个函数体时，测试编译从约 22 秒（`argus`）降至约 4 秒（`argus-view-logic`），开发构建从约 68 秒降至约 15 秒；首次单独构建该 crate 的独立依赖约 2 分钟，之后复用。

## 构建目录与缓存

开发脚本从 `target/native-dev/runs` 启动副本，编译器可继续更新构建产物。项目检查使用独立目录 `target/rust-analyzer`。

> [!IMPORTANT]
> 更改链接器、`RUSTFLAGS` 或工具链会触发依赖重编译。使用哪个链接器见[链接器](#链接器)。

## 依赖特性对齐

Cargo 按一条命令所选的包合并依赖特性。某个依赖只被其他成员要求更多特性时，`-p argus` 与 `--workspace` 会把它和所有上层依赖各编译一份，GPUI 也在其中。

`node scripts/feature-sharing.mjs` 比较两者的依赖特性，不编译代码。`pnpm check` 与 CI 运行它，`pnpm verify` 在 `Cargo.toml` 或 `Cargo.lock` 有改动时运行它。

检查失败时，按报告补齐缺少的特性：

- `windows` 的特性写入根目录 `Cargo.toml` 的 `workspace.dependencies`。
- 其他依赖的特性写入 `src-gpui/Cargo.toml`。`argus` 不直接使用该依赖时，也在那里声明，并注明原因。

其他成员单独构建时仍可能与整个工作区不同，不在检查范围内。

## 回收旧缓存

`node scripts/build-cache.mjs` 预览各目录可回收的构建单元和字节数。加 `--apply` 执行清理，可用 `--profile` 限定一个目录。

| 配置 | 目录 | 默认预算 |
| --- | --- | ---: |
| `debug` | `target/debug` | 40 GiB |
| `check` | `target/rust-analyzer/debug` | 48 GiB |
| `quick` | `target/quick` | 12 GiB |
| `release` | `target/release` | 16 GiB |

本地 `pnpm verify` 包含 Rust 测试且所有检查通过时，以及用脚本删除工作树后，每个检出目录每天最多触发一次低优先级后台清理。CI 和设置了自定义 Cargo 输出目录环境变量的会话跳过自动清理。关闭自动清理和调整各项预算见[环境变量](environment.md#构建与发布)。

脚本用 `rustc` 在临时目录中编译扫描工具。扫描范围为 Cargo 1.100 布局中可识别的构建单元和增量缓存。候选包括锁文件已移除的依赖版本、至少 7 天没有写入的旧编译器产物，以及同名 crate 最近 3 份以外的增量缓存。始终保留最近写入的编译器对应的在用依赖、构建脚本的增量缓存和最近 24 小时的文件。

候选距上次写入满 14 天后回收。超过预算时，另按写入时间从早到晚回收其余候选。预算为软上限，按文件长度统计，硬链接等因素会影响实际释放空间。重新使用旧分支或旧工具链时可能需要重编。

构建目录正在使用、缺少 Cargo 标记或锁文件时跳过。逐项取得 Cargo 的文件锁并复查候选，再移除内容未变的目录。编辑器可在编译结束后继续加载过程宏，因此保留含可执行文件或动态库的整个构建单元。工作树、开发实例副本、配置目录顶层的程序和打包文件均保留。

预览还会统计本仓库各 crate（含 vendored GPUI）的历史产物，即版本或依赖变化后被取代的构建单元。目标、特性与配置相同的单元保留最近 3 份，仍被保留单元依赖的也保留，其余按上述天数与预算计入。含动态库的单元与构建脚本不计入。这一项仅供参考，`--apply` 和自动清理都不会移除它们。

## quick 构建

`node scripts/build.mjs --quick` 以 `quick` 配置构建 `target/quick/argus.exe`，同样先构建并嵌入辅助程序。`target/quick` 是又一份完整的依赖缓存。

### 配置与耗时

`quick` 配置继承发行配置：没有调试断言，着色器在构建时编译。它不做跨 crate 的链接期优化，使用 16 个代码生成单元，并保留行号信息与符号文件。

发行构建在任何改动之后都要对整个依赖图重新做 LTO，重编时间几乎全部花在这一步；`quick` 省去了它。

改动一个界面源文件后（i5-13500HX），`quick` 重编约 1 分 40 秒，发行构建约 7 分 30 秒（thin LTO 仍需 3–4 分钟故未采用）；全新构建分别约 8.5 分钟与 16 分钟。

### 适用场合

`quick` 构建用于开发过程中的性能对照、探针的调用栈采样，以及交给其他机器试用的测试程序。

调用栈采样不用发行构建，因为发行构建已去除符号。交给其他机器的程序不用开发构建：开发构建在启动时从构建机器上的源码目录编译着色器，换一台机器无法运行。

> [!IMPORTANT]
> 基线、一成以内的差异和写入提交信息的数值仍用发行构建测量。

`quick` 与发行构建在数值上的差别见[性能测量](performance.md#构建与运行)。

## 独立工作树

需要与主工作区隔开的构建和改动，在独立的工作树中进行。主工作区的开发脚本随每次保存重建，别人尚未提交的改动也可能让它暂时无法编译。

`node scripts/worktree.mjs` 的子命令：

| 子命令 | 作用 |
| --- | --- |
| `add <名称> [<引用>] [--branch <分支>] [--seed <配置>]` | 在 `target/worktrees/<名称>` 创建工作树 |
| `remove <名称>` | 删除工作树 |
| `list` | 列出现有的工作树 |

工作树位于仓库目录之内，沿用该目录的 rustup override。不带 `--branch` 时，工作树停在指定的提交上，默认为 `HEAD`。

`--seed quick`（或 `debug`、`release`）按新工作树的 `Cargo.lock` 中的包名筛选主工作区已编译的注册表和 Git 依赖。复制时保留文件时间，两个工作树各自写入独立副本。工作区自己的 crate、vendored GPUI 和增量缓存留给新工作树生成，依赖本地包的组件库也会重新编译。

`quick` 配置下，复制约 3.4 GB，首次构建从约 8.5 分钟缩短至约 3 分 20 秒（i5-13500HX）。
