# 环境变量

本页列出开发、测量与测试时可手动设置的 `ARGUS_*` 环境变量，按用途分组。

## 设置与读取

未另作说明的变量只看是否设置：任意值都算开启，包括 `0`。多数变量在进程启动时读取一次，须在启动前设置。

测量与界面检查脚本把自身的环境传给探针和测试实例，在运行脚本的终端里设置即可。

模拟快照中的句柄与模块搜索只使用预载报告，不读取本机进程，无需额外的环境变量。匹配行数见[测试控制](gpui/test-controls.md)中的 `inspector.visible`。

手动关闭的 `process-handle-close` 步骤同样只使用模拟数据，无新增应用环境开关。模拟回答名为 `handleClose`。`prepare_handle_close`、`close_handle`、`cancel_handle_close` 的 `hold`／`resolve` 不操作本机目标。

行锚点为 `inspection-row-<索引>`、`inspect-hit-<索引>`，右键用 `pointer.event: context`。确认与取消按钮锚点为 `close-handle-confirm`、`close-handle-cancel`。真实后端验证使用 `argus-service` 的 `close_handle` 临时进程示例，以及 `argus-app` 的 `handle_close_worker` 普通权限通道示例；示例的故障注入变量不被 Argus 应用读取。

程序与脚本自行设置的变量不在本页列出，例如测试为自己的子进程设置的 `ARGUS_HANDLE_FIXTURE`，以及 `src-gpui/build.rs` 在编译时设置的 `ARGUS_VERSION`。

自动规则无新增环境开关；测试模式不启动后台执行线程。模拟回答为 `handleRules`、`handleRuleDraft`，命令为 `handle_rules`、`edit_handle_rule`、`draft_handle_rule`，字段和管理按钮锚点见[测试控制](gpui/test-controls.md#数据与命令)。真实夹具只向执行器提供自己创建的临时进程。

## 渲染与帧诊断

本节的变量输出渲染器的诊断，或切换渲染路径。用法与各事件的字段见[帧跟踪与资源计数](performance/frame-trace.md)。

| 变量 | 取值 | 作用 |
| --- | --- | --- |
| `ARGUS_GPUI_DIAGNOSTICS` | 设置即开启 | 向标准输出逐行输出渲染器的 JSON 诊断事件 |
| `ARGUS_GPUI_CHART_DECISIONS` | 设置即开启 | 记录图表合成决策的变化，以及建立新背景时进程的本地和非本地显存用量 |
| `ARGUS_GPUI_FRAME_TRACE` | 设置即开启 | 输出帧跟踪与界面工作的事件 |
| `ARGUS_GPUI_VIEW_TRACE` | 设置即开启 | 仅测试实例：每次桌面渲染输出 `ui-render-cost` |
| `ARGUS_GPUI_GPU_TIMING` | 设置即开启 | 启用 D3D11 GPU 时间戳抽样，输出 `gpu-timing` |
| `ARGUS_GPUI_OPAQUE_WINDOW` | `1` 或 `true` | 与启动参数 `--opaque-window` 相同：窗口使用不透明的交换链，不经 DirectComposition，背景为实色 |
| `ARGUS_GPUI_DISABLE_MICA_CLEARTYPE` | 设置即开启 | 云母窗口的文字退回灰阶抗锯齿，不按主题的窗口底色预先合成 RGB 子像素的笔画边缘，用于对照，见[窗口外观](../design/window.md#云母窗口的-cleartype) |
| `ARGUS_GPUI_COMPOSED_PRESENT` | 设置即开启 | 每帧复制到 DirectComposition 位图后提交，不翻转交换链，见[窗口外观](../design/window.md) |
| `ARGUS_GPUI_FULL_PRESENT` | 设置即开启 | 交换链每次翻转都向系统报告整个窗口，不报告脏矩形；仍只重画变化的区域。用于判断屏幕上的残影是否来自局部呈现，见[曲线与时间轴](../design/charts.md#根节点与背景位图) |
| `ARGUS_GPUI_USE_DWM_FLUSH` | 设置即开启 | 显示同步改用 `DwmFlush`，不使用合成器时钟 |
| `ARGUS_GPUI_TEST_OUTPUTLESS_RESIZE` | 设置即开启 | 仅带 `--test` 的实例使用无显示输出显卡的窗口缩放路径，验证大幅缩放时的缓冲区调整时机 |
| `ARGUS_GPUI_DISABLE_CHART_LAYERS` | 设置即开启 | 关闭图表合成图层，曲线经交换链逐帧绘制 |
| `ARGUS_GPUI_DISABLE_CHART_BACKDROP_CACHE` | 设置即开启 | 填充曲线不交给合成图层，在窗口内逐帧合成 |
| `ARGUS_GPUI_DISABLE_SCENE_CACHE` | 设置即开启 | 关闭静态画面缓存与局部绘制，每帧完整绘制；滚动复制随之关闭 |
| `ARGUS_GPUI_DISABLE_PREFIX_COMPOSITION` | 设置即开启 | 关闭曲线背景合成 |
| `ARGUS_GPUI_DISABLE_SCROLL_COPY` | 设置即开启 | 关闭列表滚动与页面切换时对上一帧像素的复制 |
| `ARGUS_GPUI_TEST_DYNAMIC_CHARTS` | 设置即开启 | 仅带 `--test` 的实例：强制使用局部重绘表面的路径 |
| `ARGUS_GPUI_TEST_MAX_CHART_BUDGET` | 设置即开启 | 带 `--test` 的实例使用 256 MiB 合成树预算，便于在小显存设备上复查大预算下的图层选择 |
| `ARGUS_GPUI_TEST_STALL_COMPOSITOR_CLOCK` | 设置即开启 | 仅开发构建且带 `--test` 的实例：模拟合成器时钟等待超时，验证 `DwmFlush` 回退 |
| `ARGUS_GPUI_TEST_FAIL_RENDERER` | `hardware` | 仅开发构建且带 `--test` 的实例：使硬件显卡上的窗口渲染器创建按设备移除失败，验证回退路径 |
| `ARGUS_TABLE_ROWS` | `component` | 表格的行改由组件库绘制，用于与 Argus 自行绘制的行逐像素对照，见[表格行的两种绘制](performance/scenarios.md#表格行的两种绘制) |

诊断变量输出的事件：

- `ARGUS_GPUI_DIAGNOSTICS`：`gpu-chart-policy`、`gpu-chart-layers`、`gpu-frame-clock`、`gpu-window-surface`。另有 `gpu-atlas-page`、`gpu-scroll-copy`、`gpu-composition-reject` 等。
- `ARGUS_GPUI_FRAME_TRACE`：`gpu-frame-trace`、`frame-phases`、`frame-present`、`layout-work`。界面另输出 `ui-work-slice`、`chart-raster` 和 `chart-wait`。
- `ARGUS_GPUI_VIEW_TRACE`：除 `ui-render-cost` 外，`inspectLayout` 时另输出最慢的绘制与视图（`ui-draw-phases`、`ui-view-phases`）。

## 窗口探针

本节的变量作用于窗口探针及其启动的测试实例，读取方各不相同：探针的 `run` 子命令、截图子命令，或注入测试实例的时钟钩子。

| 变量 | 取值 | 读取方 | 作用 |
| --- | --- | --- | --- |
| `ARGUS_PROBE_PERFORMANCE_CORES` | 设置即开启 | 探针的 `run` | 把测试进程的亲和性限制在最高效率等级的核心，见[测量条件](performance.md#测量条件) |
| `ARGUS_PROBE_HIGH_PRIORITY` | 设置即开启 | 探针的 `run` | 测试进程以高优先级类运行；`pressure-native.mjs` 自动设置 |
| `ARGUS_PROBE_OBSERVE_PIDS` | 逗号分隔的进程 ID | 探针的 `run` | 额外采样这些进程的资源，记入 `observedProcesses` |
| `ARGUS_PROBE_STACK_FILE` | 输出文件路径 | 探针的 `run` | 对测试实例的界面线程与 `VSyncProvider` 线程做调用栈采样，写入该文件 |
| `ARGUS_PROBE_CLOCK_DLL` | `clock-hook.dll` 的路径 | 探针的 `run` | 探针收到 `clock` 命令时把它注入测试实例，以加快其时钟 |
| `ARGUS_TEST_CLOCK_RATE` | 1–3600 的整数 | 注入测试实例的 `clock-hook.dll` | 时钟加快的倍数 |
| `ARGUS_TEST_CLOCK_LOG` | 尚不存在的文件路径 | 注入测试实例的 `clock-hook.dll` | 时钟记录的输出文件，每秒一行 JSON |
| `ARGUS_PROBE_CAPTURE` | `print` | 探针的 `capture`、`capture-flyout`、`capture-window` | 截图改用 `PrintWindow`，不经 Windows.Graphics.Capture |

各变量的补充说明：

- `ARGUS_PROBE_PERFORMANCE_CORES`：探针设置亲和性后回读，`started` 事件记录掩码。仅限单处理器组。
- `ARGUS_PROBE_OBSERVE_PIDS`：这些进程不加入作业。探针的 `observe` 命令可在运行中替换这组进程。
- `ARGUS_PROBE_STACK_FILE`：找到窗口 2 秒后开始采样，约每 10 ms 一次，最长 40 秒，仅 x86_64。符号在该文件所在目录查找。
- `ARGUS_PROBE_CLOCK_DLL`：仅限带 `--test` 与独立测试标识的实例；`leak-native.mjs` 自动设置。设置后，`perf-native.mjs` 在预热结束时发送 `clock`。
- `ARGUS_TEST_CLOCK_RATE`、`ARGUS_TEST_CLOCK_LOG`：缺少任一项、倍数超出范围或记录文件无法新建时，时钟钩子不安装，探针报错退出。
- `ARGUS_PROBE_CAPTURE`：截图使用 `PrintWindow` 的 `PW_RENDERFULLCONTENT`，用于核对两种方法的结果。`capture-preview` 不受该变量影响。

发布构建已去除符号，调用栈采样用 [quick 构建](build.md#quick-构建)，它保留行号信息与符号文件。`perf-native.mjs` 会把程序旁的 `argus.pdb` 复制到输出目录。

未设置 `ARGUS_PROBE_CAPTURE` 时，探针只在窗口捕获拒绝该窗口时改用 `PrintWindow`，例如在托管的 CI 运行器上。两种方法截出的图尺寸相同，四周 1 像素的窗口边框与圆角不同，因此比较只在同一方法之间进行。

## 测试实例

| 变量 | 取值 | 作用 |
| --- | --- | --- |
| `ARGUS_TEST_HISTORY` | `1` | 允许测试实例记录历史 |
| `ARGUS_TEST_SIGNATURES` | `1` | 允许测试实例校验程序文件的数字签名 |
| `ARGUS_TEST_TRAY_DELAY_MS` | 1–10000 的整数 | 故障注入：每次托盘调用改为等待该毫秒数后报告成功 |
| `ARGUS_TEST_BACKDROP_BUILD` | Windows 构建号 | 仅开发构建的独立测试实例：以该构建号判定系统背景材质的支持情况 |
| `ARGUS_TEST_SYSTEM_ANIMATIONS` | `1` 或 `0` | 仅开发构建的独立测试实例：以此代替 Windows 的**动画效果**设置，`1` 为开启 |
| `ARGUS_TEST_DATA_ROOT` | 文件夹路径 | 独立测试标识的配置与本地数据改放在该文件夹下 |

各变量的补充说明：

- `ARGUS_TEST_HISTORY`：带 `--test` 或 `--fixture` 的实例默认不写历史；`perf-native.mjs --history` 自动设置该变量。
- `ARGUS_TEST_SIGNATURES`：带 `--test` 的实例默认不在后台校验，以免读取文件的开销混入测量；选中进程时仍校验该程序。带 `--fixture` 的实例从不校验。
- `ARGUS_TEST_TRAY_DELAY_MS`：仅限带 `--test` 与独立测试标识的实例；`resilience-native.mjs --tray-delay` 自动设置。
- `ARGUS_TEST_BACKDROP_BUILD`：`backdrop-fallback.json` 自带此设置。
- `ARGUS_TEST_SYSTEM_ANIMATIONS`：托管的 CI 运行器关闭了动画效果，读数卡片随之不淡入、不滑动；`desk-detail.json` 与 `taskbar-detail.json` 自带 `1`。未在设置页单独设定的三项动画也按此取默认值。

`ARGUS_TEST_DATA_ROOT` 用于无法写入用户目录的沙箱，例如设为 `target\test-profiles`。独立测试标识（`dev.argus.taskmanager.test.<标签>`）的配置与本地数据改放在 `<路径>\APPDATA\<标识>` 与 `<路径>\LOCALAPPDATA\<标识>`。

这些数据不写入真实的 `%APPDATA%`、`%LOCALAPPDATA%`，其他标识不受影响。在启动测试脚本前设置 `ARGUS_TEST_DATA_ROOT`，脚本据此写入设置、清理目录并传给实例。

> [!IMPORTANT]
> 与旧构建对照时，不要设置 `ARGUS_TEST_DATA_ROOT`：引入这个变量之前的构建不认它。

模拟快照下，`inspectLayout.tableCsv` 提供表格导出结果，`inspectLayout.editor.settingsScrolls` 报告监控编辑窗口的设置区是否可滚动，见[布局检查的字段](gpui/test-controls.md#布局检查的字段)。

## 语言

`ARGUS_LOCALE` 的取值为语言标签，如 `en-US`。它设定开发脚本提示所用的语言，以及尚未设定语言的进程（`cargo test`、句柄扫描子进程）的初始语言。

应用界面的语言取自设置，未设置时取 Windows 显示语言，见[多语言](i18n.md)。

## 构建与发布

| 变量 | 取值 | 作用 |
| --- | --- | --- |
| `ARGUS_BUILD_METADATA` | 以点分隔的标识，可为空 | 替换版本号的构建元数据，见[提交与发布](release.md) |
| `ARGUS_CACHE_AUTO` | `0` | 关闭本地[旧构建缓存自动回收](build.md#回收旧缓存)，仍可手动预览和执行 |
| `ARGUS_CACHE_DEBUG_GIB`、`ARGUS_CACHE_CHECK_GIB` | 1 到 8192 的整数 | 分别设置开发和检查目录的缓存预算，单位为 GiB |
| `ARGUS_CACHE_QUICK_GIB`、`ARGUS_CACHE_RELEASE_GIB` | 1 到 8192 的整数 | 分别设置快速和发行构建目录的缓存预算，单位为 GiB |
| `ARGUS_BUILD_ASSETS` | 含 `argus-taskmgr-launcher.exe` 与 `argus-taskmgr-recover.exe` 的目录 | 构建脚本从该目录把任务管理器辅助程序嵌入 `argus.exe` |
| `ARGUS_NSIS` | `makensis.exe` 的路径 | 优先使用该 NSIS 编译器 |
| `ARGUS_SIGNING_PRIVATE_KEY`、`ARGUS_SIGNING_PRIVATE_KEY_PASSWORD` | 更新签名私钥及其密码 | 仅发布工作流设置，见[提交与发布](release.md) |
| `ARGUS_LAB_CONFIG` | `config.json` 的路径 | 实验虚拟机与构建机的配置位置，见[管理实验虚拟机](performance/vm.md#管理实验虚拟机)与[配置构建机](remote-build.md#配置构建机) |
| `ARGUS_DISPOSABLE_MACHINE` | `1` | 允许会改动所在机器的测试脚本在本机运行，仅用于实验虚拟机 |
| `ARGUS_DOCS_DEV_REF` | Git 引用 | 官网的开发版文档取自该引用，由官网工作流设置 |
| `ARGUS_NEXT_DIR` | 相对 `website/` 的目录 | 官网 Next.js 的输出目录，默认 `.next` |

未设置 `ARGUS_BUILD_ASSETS` 时，发布构建与快速构建取各自的 Cargo 输出目录，须先以同一配置构建 `argus-service` 的程序；开发构建不嵌入辅助程序。

> [!CAUTION]
> 不要在开发机上设置 `ARGUS_DISPOSABLE_MACHINE=1`：设置后，升级、特权服务与实机测试的脚本会改动这台机器。

`upgrade-smoke.mjs`、`privileged-smoke.mjs` 与 `live-tests.mjs` 只在 GitHub Actions 中，或 `ARGUS_DISPOSABLE_MACHINE` 为 `1` 时运行，否则直接退出，见[在实验虚拟机中运行](release.md#在实验虚拟机中运行)。`live-tests.mjs` 的 `--list` 与 `--build-only` 不运行测试，不受此限制。

需要同时运行第二个官网开发服务器时，把 `ARGUS_NEXT_DIR` 设为另一个目录（如 `.next-<名称>`），并用 `start-website.bat dev --port <端口>` 换用其他端口。用完后删除该目录，并撤销 Next.js 在 `website/tsconfig.json` 的 `include` 中加入的对应项。`website/scripts/build.mjs` 构建时忽略该变量，始终使用 `.next`。

## 模糊测试

以下变量由名称以 `fuzz_` 开头的测试读取，用法见[模糊测试](README.md#模糊测试)。`scripts/fuzz.mjs` 设置前三个变量：

| 变量 | 取值 | 作用 |
| --- | --- | --- |
| `ARGUS_FUZZ_SECONDS` | 正整数（秒） | 每个目标运行的时间；未设置时运行固定的次数 |
| `ARGUS_FUZZ_SEED` | 非负整数 | 随机种子，默认 1 |
| `ARGUS_FUZZ_OUT` | 目录 | 保存失败的输入 |
| `ARGUS_FUZZ_INPUT` | 文件路径 | 只运行该文件中的输入 |

`argus-plugin` 的目标只读取 `ARGUS_FUZZ_SECONDS` 与 `ARGUS_FUZZ_SEED`。

## 仅供个别测试使用

以下变量只被标有 `#[ignore]` 或需要特定环境的测试读取，日常的 `cargo test` 不需要它们。

> [!CAUTION]
> 读取 `ARGUS_VM_TEST` 的测试只在一次性虚拟机中运行：`vm_registration_security` 与 `vm_ambiguous_account_principal` 会注册临时计划任务，`vm_dump_reach` 为指定的进程创建转储。`an_animated_window_pauses_without_a_compositor` 会结束桌面窗口管理器，并短暂挂起 `winlogon.exe`。

| 变量 | 取值 | 包 | 测试 |
| --- | --- | --- | --- |
| `ARGUS_SERVICE_SOAK_SECONDS` | 5–300 的整数 | `argus-service` | `slow_native_reads_leave_the_pipe_responsive_and_keep_recent_snapshots` |
| `ARGUS_TASKBAR_SAMPLES` | PNG 输出路径 | `argus` | `cargo test -p argus --lib taskbar_samples -- --ignored` |
| `ARGUS_TASKBAR_PARTS` | 正整数（采样次数） | `argus` | `cargo test -p argus --lib read_this_desktops_taskbars -- --ignored` |
| `ARGUS_TASKS_HOST` | 已构建的 `argus.exe` | `argus-app` | `live_shell_helper` |
| `ARGUS_TEST_LAUNCHER` | 已构建的发布版启动器 | `argus-service` | `release_launcher_runs_normally_and_after_debug_detachment` |
| `ARGUS_PAWNIO_SAMPLES` | 解压后的官方安装包样本目录 | `argus-service` | `official_driver_samples` |
| `ARGUS_VM_TEST` | `1` | `argus-service`、`argus-core`、`argus-app`、`argus` | 计划任务、进程转储、跨账户环境及桌面窗口管理器退出测试 |
| `ARGUS_VM_ACCOUNT` | 实验账户名 | `argus-service`、`argus-app` | 两项计划任务测试及跨账户环境测试 |
| `ARGUS_VM_COM_MODE` | `fixed`、`identify` 或 `anonymous` | `argus-service` | `vm_registration_security` |
| `ARGUS_DUMP_EXPECT` | 逗号分隔的 `pid=结果` | `argus-core` | `vm_dump_reach` |
| `ARGUS_DIAGNOSTIC_TEST_IDENTITY` | 两次运行共用的文件路径 | `argus-service` | 诊断模块的虚拟机测试 |
| `ARGUS_HISTORY_TEST_REAL_FILES` | `1` | `argus-core` | `damaged_files_through_queries_and_reopen` |
| `ARGUS_HISTORY_TEST_SECOND_VOLUME` | 另一卷上的目录 | `argus-core` | 历史目录移动测试 |
| `ARGUS_TEST_PROGRAM_WATCH_OUTPUT` | 输出文件路径 | `argus-core` | 程序观察测试 |

各变量在测试中的作用：

- `ARGUS_SERVICE_SOAK_SECONDS`：改为计时运行，慢读取阶段持续的秒数。
- `ARGUS_TASKBAR_SAMPLES`：测试输出任务栏监控各样式的样张，另存一张放大 4 倍的图。
- `ARGUS_TASKBAR_PARTS`：只读读取当前桌面各任务栏的部件位置与耗时，不修改任务栏。
- `ARGUS_TASKS_HOST`：测试经桌面外壳启动其辅助进程。
- `ARGUS_VM_ACCOUNT`：`vm_ambiguous_account_principal` 要求该账户名与计算机名相同。
- `vm_reads_the_other_accounts_loaded_environment` 在普通权限下运行。保持目标实验账户的配置已加载，用户环境变量 `ARGUS_VM_PROFILE` 设为 `loaded`，通过标准输入传入一次性口令。
- `ARGUS_VM_COM_MODE`：默认为 `fixed`；`identify` 与 `anonymous` 先以对应的模拟级别调用 `CoInitializeSecurity`。
- `ARGUS_DUMP_EXPECT`：结果为 `snapshot`、`direct` 或操作错误的类别（如 `accessDenied`）。测试自己的子进程总按 `snapshot` 核对。
- `ARGUS_DIAGNOSTIC_TEST_IDENTITY`：提升的测试写入该文件，标准账户的测试读回。
- `ARGUS_HISTORY_TEST_REAL_FILES`：全部损坏用例都在真实文件上运行。
- `ARGUS_HISTORY_TEST_SECOND_VOLUME`：测试把目标放在该目录下，覆盖跨卷移动。
- `ARGUS_TEST_PROGRAM_WATCH_OUTPUT`：测试把观察视图写为 JSON。
