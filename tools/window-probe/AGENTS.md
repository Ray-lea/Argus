# 窗口探针与界面测试的代理须知

沿用仓库根目录的规则。用法见 `docs/development/gpui/verification.md` 和 `docs/development/performance.md`；本文件只记做法背后的原因和容易踩的地方。

## 启动测试实例

现成的脚本（`ui-shots`、`ui-steps`、`ui-smoke`、`perf-native` 等）经探针的 `run` 启动实例，下面几条已由它们实现。自己写启动代码或改动探针时照此办理。

- 测试实例一律带 `--hidden` 启动，主窗口创建后用 `SetWindowPos(hwnd, HWND_BOTTOM, 0, 0, 0, 0, SWP_SHOWWINDOW | SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE)` 不激活地显示在最底层，并全程监视前台（每 50 ms 查一次 `GetForegroundWindow`，前台不应落到测试进程或其子进程）。不要正常启动后再放到最底层：setup 显示窗口时已经激活了它，事后放到最底层也还不回前台，后台进程没有权限把前台交还原来的窗口。
- 主窗口按进程 ID、窗口类 `Zed::Window` 和标题（发布版为 `Argus`）枚举顶层窗口查找，隐藏时也能找到；只按标题可能拿到同一进程弹出的消息框，只按进程 ID 可能拿到单实例转交用的隐藏辅助窗口（类名 `<标识>-sic`）。
- 需要验证系统焦点时，用 CreateDesktop 创建独立桌面，不调用 SwitchDesktop，测试进程的 lpDesktop 指向独立桌面；通过 GetGUIThreadInfo 和窗口消息验证。
- 测试标识的数据目录经 `scripts/lib/owned-test.mjs` 取得和清理：它只接受 `dev.argus.taskmanager.test.<标签>`，清理前把诊断日志复制到输出目录。

## 步骤文件、模拟快照与场景

- 新增或改动测试控制、探针命令、`inspectLayout` 的字段或环境开关时，同步 `docs/development/gpui/test-controls.md`（测试控制与 `inspectLayout` 的字段）、`docs/development/gpui/probe.md`（探针命令）与 `docs/development/environment.md`：这三处是完整清单，不是示例。
- 改动界面后运行受影响的步骤文件（`node scripts/ui-steps.mjs <名称…>`）；菜单项、对话框或锚点变了，就在同一提交里更新断言。暂时修不了的步骤文件登记到 `known-failures.json` 并写明原因，不要留着失败不管。
- 文字审计与通用守卫报告的问题（`findings.json` 及 `findings/` 下的裁剪图）先修界面与布局，界面文案被截断（带 `key` 的 `truncated`）、越界或被裁切不要靠加豁免了事。
- 确有合理原因需写入 `tools/window-probe/audit-allow.json` 时，必须写明 `reason`，界面文案优先按 `key` 而不是 `text` 匹配；问题修好后在同一提交删掉过期的豁免条目。发现时来不及修的真实缺陷以“已知缺陷，待修：”开头写明现象，审计本身的局限（如按字体的上伸与下伸而非字形实际范围计算）以“审计的局限：”开头，两者都不用于设计如此的情形：有意只显示一部分的方框在宿主里标出（见 `src-gpui/AGENTS.md` 的文字一节）。
- 不要为了通过检查放宽文字审计或通用守卫的判定规则与阈值，也不要无故用 `run.audit: false` 或 `--no-audit` 绕过检查。
- 每个步骤文件开头的 `about` 说明它检查什么、依赖哪些测试控制和检查字段；新增步骤文件时写上，改动步骤时一并更新（脚本测试会拒绝没有 `about` 的文件）。`node scripts/ui-steps.mjs --list` 列出全部说明。
- 步骤文件需要实时数据或环境变量时写进它的 `run`，不要依赖运行时另加的参数。两种实现应当画出相同画面时（一个开关切换绘制路径），在 `run.parity` 里写上该开关，`ui-steps.mjs` 会各运行一次并逐像素对照；这类文件关闭界面动画，截图前把指针移出窗口，滚轮之后先单独移出指针再改变缩放或窗口尺寸。断言里的界面文字是简体中文，换 `--language` 运行只用来看排版。
- 模拟快照下每个改变窗口的步骤之后，`ui-shots` 都等实例空闲（测试控制 `settle`），绘制与动画不需要 `wait`。`wait` 只写给空闲判断看不到的东西：定时器（悬停卡片、单元格提示与长按的延时、搜索、通知的显示时长、滚动后组名的淡出、单击后取消选中）、后台线程的工作（连接等列表的行、文件图标）、切换主题后系统背景的过渡（由 DWM 完成）、采样、录制时长和拖动的节奏。新写的步骤先不加 `wait`，检查没等到结果或截图与旧运行不同时，再按上述原因补上。要在动画中途截图的步骤写 `"settle": false`；挂起请求的加载图标这类有意持续转动的画面永远等不到空闲，也写 `"settle": false`，其截图仍要文字审计时另写 `"audit": true`。实时数据下默认不等空闲，需要时逐步写 `"settle": true`。
- 步骤文件里的窗口尺寸写逻辑像素：实例按逻辑像素打开 `window`，探针按窗口 DPI 换算 `size W H`，期望值按 100% 下的布局写即可。只有固定画面像素数的测量（`perf-native` 及其场景）写 `size W H px`。分数缩放下元素边界按设备像素取整，逻辑像素的读数可差不到一个物理像素（125% 下 138 读作 137.6）：检查字段要么给出与缩放无关的目标值，要么按一个物理像素判断是否到位，不要在步骤文件里为某个缩放改期望值。
- 锚点在元素绘制之后才存在：折叠线以下的元素先用 `wheel` 滚入视口，再 `clickAnchor`。
- 设置命令共用一个缓存键：主题与语言立即执行，两个监控的设置等前一条设置命令完成后依次执行，都不会被丢弃。同一缓存键的读取类命令在前一条完成前仍会被丢弃。
- `record` 所在的步骤要有不少于录制时长的 `wait`，否则录制被截短；捕获会话建立需要数百毫秒，录制过渡时让 `record` 比触发它的控制早一步（约 1 秒）。一段录制最多 1200 帧，曲线滚动时约 7 秒即满。
- 窗口截图四周各带 1 个设备像素的窗口边框：图像坐标 = 客户区坐标 + 1。
- 模拟快照只有一份采样，曲线不会移动，图表合成与前缀缓存等路径也不会进入：需要它们时每秒发一次 `{"sample":{"at":0,"set":{}}}`，或改用实时数据。
- 实时数据下的测试实例默认不写历史（`ARGUS_TEST_HISTORY=1` 才写）。要看带真实历史的历史页，先把一份历史目录复制到测试标识的 `%LOCALAPPDATA%\<标识>\history`，再以实时数据运行。
- `data` 控制与模拟快照文件给出的每一项都按宿主的回答类型读取（`docs/development/gpui/test-controls.md#数据与命令`）：只写测试关心的字段，其余取类型的默认值。字段名写错或写了宿主不会给出的字段时，该项被拒绝，`ui-shots` 把这次运行记为失败，失败信息给出字段路径；不要为了让它通过去放宽读取规则，先核对界面实际读的是哪个字段。
- `fixtures/desktop.json` 中历史页的数据与 `steps/history-picker.json` 由 `fixtures/history.mjs`、`fixtures/history-picker.mjs` 生成，不要手改生成的部分；改生成脚本后重新运行，脚本测试核对两者一致。
- `scenarios/` 中的 7 个固定场景文件（`sampling.json`、`process-scroll.json`、`stationary-pages.json`、`high-speed-scroll.json`、`live-history-glide.json`、`tray-monitors.json`、`page-churn.json`）与 `chart-memory.mjs` 场景生成脚本供 `perf-native.mjs` 与 `perf-ab.mjs` 使用。指针与滚轮操作带上 `passive`，否则每次控制都重绘整个窗口，测到的不是真实输入的开销。

## 判读结果

- 用户报告、本机不复现的滚动、布局或像素问题，先看诊断信息里的系统缩放与界面缩放：测试窗口的缩放取决于运行它的显示器，分数缩放下的取整问题在 100% 缩放的窗口里不会出现。用 `contentZoom`（仅模拟快照）或 `uiScale` 复现。
- 同一构建的两次运行也会有截图差异：模拟快照下的曲线随真实时间移动，图表区每次差几十到几千个像素。判断改动是否改变了画面，用 `node scripts/compare-shots.mjs` 同时与几次旧运行比对，或先用改动前的步骤再跑一次，量出这份噪声。
- 测试实例不接收系统的指针（`docs/development/gpui/verification.md`），真实的鼠标既不会在截图里留下悬停底色，也点不到测试窗口。探针报告 `owned test became foreground` 就是应用自己取得了前台，不必重跑确认。
- 机器正在大量读写磁盘或编译时，开发构建的首帧（启动时编译着色器）可能迟到数十秒；`ui-shots` 在启动时最多等 60 秒空闲，再迟的会报“still busy”或缺少检查结果。这类失败在负载过去后重跑确认，不要据此加长等待。`results.json` 的 `unsettled` 列出没等到空闲的步骤。
- 测试实例以 `0xc0000409` 退出是 panic；位置在输出目录 `logs/argus.log` 的 `panic at` 一行，常指向 vendored GPUI 里的断言。
- 开发构建在启动时从源码目录编译着色器：改 `shaders.hlsl` 后重启实例即可看到效果，但这样的程序不能拿到别的机器上运行。
- 开发构建的标题带“开发版”后缀（`app.devTitle`），标题栏最左一段比发布构建宽约 45 px。窗口缩到最小宽度（640 px）时，标题栏一行的最右端可能是被裁得看不到“更多”：搜索框占位文案越长（服务、连接页），越容易达到。这类截图反映的是开发构建的标题长度，不是发布构建的画面；核对窄窗口的标题栏时，把 `locales/<语言>/native.json` 的 `app.devTitle` 临时改成产品名再跑一次，或改用快速构建（`node scripts/build.mjs --quick`，标题为 `productName`）。
- `cargo test -p argus` 会重新生成 `target/debug/argus.exe`。界面检查和测试交替进行时，以检查开始时脚本复制到输出目录的那一份为准；`ui-shots` 结束时删除这份副本，要拿它做之后的基准就加 `--keep-executable`。
- 读 `results.json` 时按名称取：检查结果在 `inspections[label]`，写出的图片在 `captures`（字段见 `docs/development/gpui/verification.md#输出与结果`），不要按 `results` 的下标或猜测的字段去找。
- 沙箱里写不了 `%APPDATA%` 时，启动脚本前设 `ARGUS_TEST_DATA_ROOT`（如 `target\test-profiles`），测试标识的目录就放在其下（`docs/development/environment.md`）。

## 性能测量

方法、条件与对照脚本的用法见 `docs/development/performance.md`，这里只列判读与汇报时容易做错的地方。

- 结论以 `perf-ab.mjs` 各对一致为准：只有一对、各对方向不一或两侧帧率不匹配时，不要下结论。其他桌面负载会干扰读数。
- 迭代时两侧可以都用快速构建；它只说明方向和明显差异的大致幅度，一成以内的差异、基线和写进提交信息的数值用发布构建重测，两侧不混用不同配置的构建。正在编译要拿去测量的构建时不要改源文件。
- 验证环境的显示器是 165 Hz。实际呈现帧率以探针的 QPC / WGC 时间间隔为准，不用动画回调频率代替。
- 详细的测量结果按需在回复中说明，不追加到 `docs/`：文档只保留基线、方法和有依据的设计结论。
