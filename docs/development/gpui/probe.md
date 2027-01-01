# 探针命令与相关测试

本页列出窗口探针接受的命令，以及检查界面平台路径、生成界面相关素材的测试与工具。

文字抗锯齿对照使用 [`ARGUS_GPUI_TEXT_AA`](../environment.md) 选择初始模式，窗口内的切换方法见[测试控制](test-controls.md)。比较时保持相同的模拟快照、主题与有效缩放。

在 4K 图表实验中，可设置 `ARGUS_GPUI_CHART_DECISIONS=1`，对照原生 `mark` 与相邻的图层准入和分配事件。字段见[帧跟踪记录](../performance/frame-trace.md#前景与表面回收)。

## 探针命令

`run` 的默认超时为 10 分钟。指定 `--stop-after` 时，探针在实例退出期限后再等 30 秒，两者合计最长 3 小时，可用于同一进程的两小时内存对照。

### 测试实例与命令列表

步骤的 `probe` 向探针发送一行命令，写法见[步骤的键](verification.md#步骤的键)。除 `app`、`mark`、`observe`、`commit-limit` 和 `clock` 外，命令在主窗口出现后才生效。

| 命令 | 作用 |
| --- | --- |
| `app <JSON>` | 向测试实例的标准输入转发一行测试控制 JSON |
| `size <宽> <高>` | 把客户区调整为该逻辑尺寸，输出 `resized`。按窗口的 DPI 换算为物理像素并向上取整，100% 缩放下与物理尺寸相同 |
| `size <宽> <高> px` | 把客户区调整为该物理尺寸，输出 `resized`。用于须固定画面像素数的测量，如 `perf-native.mjs` 及其场景 |
| `move <dx> <dy>` | 移动窗口，每个方向不超过 32 像素 |
| `hide` | 隐藏窗口 |
| `show` | 不激活地显示在最底层，并输出 `restoring` |
| `close` | 发送关闭按钮的 `WM_CLOSE`；有监控显示且设置为关闭即退出时，弹出确认框而不退出（见下文） |
| `minimize` | 不激活其他窗口地最小化 |
| `begin-move`、`end-move` | 发送 `WM_ENTERSIZEMOVE`、`WM_EXITSIZEMOVE`，模拟拖动窗口的开始与结束 |
| `preview-active`、`preview-inactive` | 在 Mica 背景窗口上发送 `WM_NCACTIVATE` 切换边框外观而不转移输入焦点，输出同名事件 |
| `mark <标记>` | 立即记录一次资源样本（进程、GPU、线程与捕获统计），输出 `mark` |
| `watch`、`unwatch` | 开始、停止观察窗口的呈现帧，其统计随 `sample` 与 `mark` 输出 |
| `stall-ui <毫秒>` | 把界面线程挂起这段时间（最长 10 秒），输出 `ui-stall` |
| `observe <进程 ID,…>` | 替换额外观测的进程 |
| `commit-limit <MiB>` | 设置测试作业的提交上限（128 MiB 至 2 GiB） |
| `clock` | 安装时钟钩子，见[环境变量](../environment.md#窗口探针) |

`size` 以逻辑像素为单位，与步骤文件的 `window`、`ui-shots.mjs` 的 `--width`、`--height` 和界面布局一致，同一步骤文件在任何显示缩放下得到相同的布局。`resized` 的 `width`、`height` 是调整后客户区的物理像素，`dpi` 是窗口的 DPI，`qpc100ns` 是调整生效的时刻。`shown` 同样带 `dpi`。

旧探针按物理像素理解 `size`，不在 `started` 中给出 `logicalSize`。`ui-shots.mjs`、`perf-native.mjs` 等脚本遇到这样的探针时要求重新构建。工作树没有自己的探针时，脚本借用主检出的探针（`scripts/lib/window-probe.mjs`），它是旧探针时同样需要重新构建。

`record` 与 `stop` 由脚本自己发送，步骤的 `probe` 不接受。`stop` 经 `WM_CLOSE` 关闭实例，有监控显示时会弹出确认框（同 `close`），`ui-shots.mjs` 因此先发测试控制 `exit`。录制命令为 `record [--from-first-frame] <目录> <毫秒> [左 上 宽 高]`。开始下一段录制时，上一段在后台写出。

截图与图像类的 `capture`、`capture-flyout`、`capture-window`、`capture-preview`、`compare`、`crop`、`sheet`、`frame-contrast`、`track-chart` 可作为子命令单独运行。进程检查类的 `inspect`、`startup` 与 `latency` 同样可作为子命令单独运行。

录制默认从捕获会话开始计时。使用 `--from-first-frame` 时，探针收到并保存首帧后输出 `recording-ready`，携带目录与首帧的 `qpc100ns`，从该帧开始计算录制时长。启动捕获会话后等待首帧的上限为 5 秒。

### 主窗口帧需求

用 `inspectLayout.frameDemand` 查看主窗口此刻是否仍有帧需求。检查实时曲线时可在步骤中指定 `"settle": false`，间隔取样；要判断整个应用是否已静置，请看 `ui-settled` 的 `settled`，它同时核对未完成请求及其他可见窗口。

## 相关测试与工具

测试实例设置 `ARGUS_GPUI_TEST_OUTPUTLESS_RESIZE` 后，可交替发送 `size` 命令，核对无显示输出显卡的大幅缩放与小幅缩放。各阶段的时间点见[帧跟踪记录](../performance/frame-trace.md#帧跟踪记录)。

以下测试与工具检查界面的平台路径，或生成界面相关的素材：

| 测试或工具 | 作用 |
| --- | --- |
| `cargo test -p argus --test touch_input` | 检查触点标识复用、捕获丢失、多指接触、点按及其事件与重绘的先后、双击、滑动取消、消息重入与长按菜单 |
| [`touch-input.json`](../../../tools/window-probe/steps/touch-input.json) | 用隔离窗口复核进程树、点按选中、重新排序后的长按目标、菜单、图表、150% 界面缩放下的页面滚动及滚动条拖动与取消 |
| [`cpu-sensors.json`](../../../tools/window-probe/steps/cpu-sensors.json) | 核对 CPU 详情的传感器分组，用 `inspectLayout.performance.sensorScroll` 检查各表独立横向滚动和页面纵向滚动 |
| [`device-apps.json`](../../../tools/window-probe/steps/device-apps.json) | 用模拟快照检查性能页设备悬停卡片的应用排序、缺少网络数据时的提示，以及打开和关闭设备菜单时卡片的隐藏与恢复 |
| [`unit-attribution.json`](../../../tools/window-probe/steps/unit-attribution.json) | 检查性能页曲线单击固定、步进、拖动定位、紧凑切换与 GPU 单元选择 |
| `cargo test -p argus --test image_atlas_edges` | 在始终隐藏的窗口中读取 GPU 绘制结果，检查放大、缩小、半透明及单纹素图片的四条边 |
| `cargo test -p argus --test display_reentry` | 检查显示器回调在窗口更新期间重入、连续通知合并、原生嵌套消息循环及窗口关闭后的延迟处理 |
| `cargo test -p argus --test frame_reentry` | 检查应用更新期间到达的帧请求推迟到更新之后，已排队的下一帧回调不丢失 |
| `cargo test -p argus --test frame_reentry_native` | 在屏幕外不激活的窗口上，于应用更新内隐藏后重新显示，检查逐帧自行续排的动画继续运行 |
| `cargo run -p argus --example display_reentry` | 在自身隐藏窗口的初始化回调内发送 `WM_DISPLAYCHANGE`，检查真实 Windows 消息路径 |
| `tools/window-probe/steps/backdrop-fallback.json` | 模拟 Windows 11 21H2 的背景能力判定，核对深浅主题的实色回退 |
| [`taskbar-font.json`](../../../tools/window-probe/steps/taskbar-font.json) | 切换任务栏监控的字体和布局，用 `editor.settingsScrolls` 检查默认窗口能否完整显示外观设置 |
| `pnpm test:startup` | 在独立 Windows 桌面运行开发脚本，检查默认启动和 `--hidden` 的窗口可见性 |
| `pnpm test:hold` | 以隐藏的隔离实例运行开发脚本，检查暂停期间的文件变更不触发重建、解除后只重建一次，以及此后的变更立即重建 |

`image_atlas_edges` 在测试图块周围放置高对比度颜色，验证线性采样保持在图块边界内，防止放大的图像边缘混入相邻图标。`display_reentry` 示例保持窗口隐藏，不更改显示器设置。`backdrop-fallback.json` 使用 `ARGUS_TEST_BACKDROP_BUILD=22000`（见[环境变量](../environment.md#测试实例)），`inspectLayout` 输出 `systemBackdrop` 与 `backgroundAlpha`。`pnpm test:hold` 在 `vendor/` 下短暂写入一个不参与构建的标记文件。

`unit-attribution.json` 断言 `inspectLayout.performance` 中的 `pinnedUnit`、`pinnedTimestamp` 与 `unitPanelCompact`。GPU 步骤仅核对选中的单元。电池视图下 `pinnedUnit` 为 `null`。

README 预览图与使用指南截图脚本的用法与生成规则见 [README 素材](../README.md#readme-素材)与[使用指南截图](../README.md#使用指南截图)。
