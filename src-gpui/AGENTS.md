# 原生宿主与界面

沿用仓库根目录的权限、测试隔离、日志和提交规则。机制与取舍见 `docs/architecture/frontend.md`、`docs/architecture/host.md`、`docs/design/charts.md`、`docs/design/window.md` 与 `docs/development/i18n.md`；本文件只写改动时要同步什么、运行什么，以及报错不指向原因的用法。

## 改了什么，要做什么

**表格**
- 行或单元格的结构、样式（`tables/body.rs`）：同步修改组件自带的行（`NativeTable::draws_rows`），运行 `node scripts/ui-steps.mjs table-rows` 并在 `table-rows.json` 补齐未覆盖状态。
- 单元格字号、内边距、对齐或截断：改 `CellSpec`（`tables/cells.rs`）与 `CellText`/`ShapePool`/`CachedInlineText`（`tables/cell_text.rs`），在多缩放（含 125%、150%）、字号与窄列下对照改动前后截图；新增影响外观的状态加入 `cells::CellValues` 失效条件，离页或关弹窗时经 `release_detached` 释放。
- 改动 `plain.rs` 或跨帧复用排版（`CachedInlineText`）用同一步骤文件逐像素对照；改动 vendored GPUI 的 `Div`/`Interactivity`/`TextLayout` 或组件库表格行时同步核对 `plain.rs`、`tables/cell_text.rs` 与 `tables/body.rs` 并跑 `table-rows`。
- 表格外按滚动偏移绘制的内容（悬浮标题、覆盖层）在 `ScrollHandle::gliding()` 期间自行请求隔离帧（参照 `scrollbar::Scrollbar`），用 `scrollTrace` 核对同帧偏移一致；越过相邻单元格绘制用 `flip::escaping`，不为此改动或 vendor 组件。
- 新增列表排序列：在 `tables/sorting.rs` 枚举加项（不改已有偏好标识）并在 `lists.rs` 对应 `*_order` 补分支，不按列键字符串分支。

**重绘范围与图表层**
- 表格与详情窗格标了 `hover_fills_in_place`（只改底色的悬停不重绘视图）：随指针变化的内容自行请求重绘（如 `tips`）或设不止改底色的悬停样式（如 `icon_probe`）；标题栏与导航状态变化通知桌面或刷新对应区域；跟随父视图变化的缓存视图用 `ViewElement::following`。核对重绘范围用 `ARGUS_GPUI_FRAME_TRACE=1` 与带 `passive` 的指针控制（见 `docs/development/gpui/test-controls.md#指针键盘与触摸`）。
- 改动曲线、帧调度或缓存（保持采集时间戳与未知/暂停语义，不在每帧复制快照或重建表格）后，用窗口探针核对呈现与隐藏开销（见 `docs/development/performance.md`）。
- 有移动曲线的页面不用 `window.paint_path`（小图用 `charts::sparkline_image`），曲线底色不透明（`chart_surface`），压在曲线上的内容交给 `charts::Overlay`。改动图表层绘制顺序、背景或合成后，用 `ARGUS_GPUI_DIAGNOSTICS=1` 核对 `gpu-chart-handoff` 且无 `gpu-chart-backdrop-limit`（`translucent-prefix`）与 `gpu-chart-foreground-reject`；不要让小图像随曲线逐帧移动。
- 曲线之上的文字用 `layered_text` 或 `layered` 包住（灰阶绘制），避免 RGB 子像素字形破坏整页图表合成（云母窗口与实色背景窗口都使用这种字形，机制见 `docs/design/charts.md`）；核对运行 `node scripts/ui-smoke.mjs <标签> --retained --require-chart-layers`，云母窗口一次、加 `--opaque-window` 一次（新增浮层再加 `--hover-retained`），确保无 `gpu-chart-foreground-subpixel`。

**文字、图标与浮层**
- 自行排版绘制文字的 `impl Element` 须在 prepaint 中调 `window.report_a11y_text` 并接入文字审计（`TextLayout::audit` 或 `window.audit_text`，参照 `tables/cell_text.rs`）；可滚动裁切用 `window.with_scroll_mask`，有意局部显示用 `crop::partly_shown`，测宽占位用 `window.with_a11y_text_hidden`，不可见占位用 `invisible()`，与控件重名的可见文字用 `Text::new_inaccessible`。核对用 PowerShell 5.1 `UIAutomationClient` 遍历测试窗口，确认首次激活后采样/动画期间树完整。
- 新图标在 `frontend/assets.rs` 的 `product_icons!` 登记（仅用组件库随附 Lucide，先在 `gpui-kit-assets/assets/icons` 确认文件名）；控件动效用 `moving_icon` + `icon_probe` 并登记在 `icon_motion.rs`（只做一次性整体变换并回静止态，不做循环动效）。
- 文本框用 `widgets::input` 构造（不直接用 `Input::new`），其余带内置文字的组件显式传入 `locales` 文案（原因见 `docs/development/i18n.md`）；文本框原生右键菜单会调 `SetForegroundWindow`，只在独立桌面用 `MN_GETHMENU` 核对。
- 菜单、下拉列表、悬浮提示与通知用背景和边框区分并显式关闭组件库默认投影，对话框保留遮罩与投影（原因见 `docs/design/window.md`）。

**宿主与测试数据**
- 打开页面即发往存储或显卡驱动的按需查询，照 `commands::disk_details` 放进 `disk_reads` 标记之间（机制见 `docs/architecture/host.md`），标记读写不放界面线程，界面用 `diskReadsHeld` 核对；磁盘详情只经 `commands::disk_details` 读取，不直接调 `argus_service::disk_details`。
- 按页面/视图分支一律匹配枚举（`Page` 及 `argus_view_logic::views` 枚举），不比较字符串名称。
- 新增宿主回答同步登记 `frontend/answers.rs`、`frontend/held.rs`（`keep`/`forget`/`has`，未回答项用 `Heard`）与 `frontend/fixture.rs`；回答类型增改字段时同步步骤文件与 `fixtures/desktop.json`，不在界面读取处为测试数据写回退（规则见 `docs/development/gpui/test-controls.md#数据与命令`）。
- 隐藏至托盘释放资源（`process_icons.rs`、`memory_pressure.rs`）：窗口相关图集在主窗口回调内释放；后台堆压缩只对 `GetProcessHeap()` 调用 `HeapCompact`/`HeapOptimizeResources`，不要枚举压缩进程私有堆。

## 约束

- 前端与平台能力分离，macOS 不可用能力不返回模拟成功；纯视图逻辑放在 `crates/argus-view-logic`（不引入 `gpui`/`gpui_kit`/`windows`/`argus-app`/`smol`，详见 `docs/architecture/frontend.md`），改动纯逻辑先跑 `cargo test -p argus-view-logic`。
- 硬件信息必须来自实际快照，缺失保持未知；耗时命令不运行在 UI 线程。
- 新增自行处理鼠标的原生窗口时，在窗口过程开头用 `shell::ignores_pointer` 挡掉系统指针（测试实例输入约束见 `docs/development/gpui/verification.md`）；菜单键盘路径用 `inspectMenu` 核对。
- `plain()` 与 `plain_text()` 的方框不接受监听、id 与透明度；提示区域用 `on_prepainted` 上报，不加子元素。

## 报错不指向原因的用法

- 测试模块不要写 `use super::*`：GPUI 的 `test` 属性会遮蔽标准的 `#[test]`，报错为 “recursion limit reached while expanding `#[test]`”，改为逐项导入。glob 导入链下 `Duration` 有歧义，写 `std::time::Duration`。
- 一个元素只能设置一次悬停样式。重复调用 `.hover()` 在开发构建中触发 GPUI 的断言（“hover style already set”），实例直接中止；共用的辅助函数已设置悬停样式时，把颜色作为参数传进去。
- `WindowKind::PopUp` 的窗口四周各有 7 px 不可见的边框：按客户区（`GetClientRect`、`ClientToScreen`）而不是窗口矩形计算尺寸和位置，否则可见内容窄 14 px，底部被裁。
- `img()` 用百分比宽度（`w_full`、`size_full`）时按图片自身的比例取高度，会溢出固定高度的方框：给图片绝对的宽和高。
- 在 `overflow_y_scroll` 的容器里放 `absolute().inset_0()` 的探针，GPUI 会把末尾的内边距算作溢出，出现并不存在的滚动范围：需要滚动区的边界时读 `ScrollHandle::bounds()`。
- `gpui_kit::base::ElementExt::on_prepaint` 的探针是没有定位的绝对子元素，落在文字流之后，量出的边界比元素本身低一个行高：记录测试锚点改用 `canvas(...).absolute().inset_0()`。
- GPUI 的定时器（`background_executor().timer`）在界面线程繁忙时会晚数百毫秒触发：对延迟敏感的计时（如悬停卡片的等待）用原生的 `SetTimer`。
- 被通知的未缓存视图不会刷新它内部的缓存视图，只有被通知的缓存视图自己会重绘（对策见上文 `ViewElement::following`）。
- 分组覆盖层从表格框架的顶部排版（`FromFrameTop`），布局按到原点的距离取整：从别的原点排版的内容会与它差一个设备像素。
