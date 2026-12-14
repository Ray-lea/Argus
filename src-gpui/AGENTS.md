# 原生宿主与界面

沿用仓库根目录的权限、测试隔离、日志和提交规则。各部分的机制与原因见 `docs/architecture/frontend.md`（表格、区域绘制、辅助技术）、`docs/architecture/host.md`（磁盘读取标记）、`docs/design/charts.md`（曲线合成）与 `docs/design/window.md`（浮层与投影）；本文件只写改动时要同步什么、运行什么，以及报错不指向原因的用法。`pnpm verify` 运行其中能自动运行的检查与受影响的步骤文件。

## 改了什么，要做什么

**表格**
- 行或单元格的结构、样式（`tables/body.rs`）：组件自带的行（辅助技术读取窗口和列换位动画期间仍由它绘制，`NativeTable::draws_rows`）一起改。运行 `node scripts/ui-steps.mjs table-rows`，它尚未覆盖的状态往 `tools/window-probe/steps/table-rows.json` 里补截图。
- 单元格的字号、内边距、对齐或截断：改 `CellSpec`（`tables/cells.rs`）与 `CellText` / `ShapePool` / `CachedInlineText`（`tables/cell_text.rs`），用改动前后的构建在不同界面缩放（含 125%、150%）、字号和窄列下截图逐像素对照。
- 新增影响单元格外观的状态：加入 `cells::CellValues`（`StyleKey` 与 `value_gen` / `name_gen` / `style_epoch` 代际戳）的失效条件（现有：行列表、页面、单位、主题、字号、语言）；离开表格页或关闭弹窗时经 `release_detached` 清空并回缩脱离视口的 `CellValues` 与 `ShapePool`。
- 名称单元格与带标记单元格里的方框（`frontend/plain.rs`）及跨帧复用的名称排版（`CachedInlineText`）：用同一步骤文件对照改动前后的截图，判读只差悬停底色的截图见 `tools/window-probe/AGENTS.md`。
- vendored GPUI 的 `Div`、`Interactivity`、`TextLayout` 或组件库的 `render_table_row`、`TableRowCells`：`plain.rs`、`tables/cell_text.rs`、`tables/body.rs` 逐段照搬它们（共用的设备像素取整与单行截断塑形抽在 `vendor/gpui-pre/src/util/argus_layout.rs` 与 `src/elements/text/argus_text.rs`），同步核对后运行 `table-rows` 并做截图对照。
- 在表格滚动的视图之外按滚动偏移绘制的内容（悬浮标题、定位到行的覆盖层）：滑动期间自行请求隔离帧，照 `scrollbar::Scrollbar` 在 `ScrollHandle::gliding()` 期间的做法。逐帧核对：临时在 `smooth_scroll::advance` 打印每步偏移，与读取方绘制时读到的偏移（`scrollTrace` 测试控制）在同一帧一致。
- 需要越过相邻单元格绘制（如列换位动画）：用 `flip::escaping`，不要为此改动或 vendor 组件。

- 让列表多按一列排序：在 `tables/sorting.rs` 该表的排序列枚举里加一项（列键与保存用的列标识，已有的标识不要改名，它写在 `tableSort.<表>` 偏好里），再在 `lists.rs` 对应的 `*_order` 里给出比较值；编译器会指出漏掉的一处。不要另写按列键比较字符串的分支。

**重绘范围**
- 表格（`table_view`）与详情窗格里随指针变化的内容：自行请求重绘（`tips` 在指针于一行停留 250 ms 后通知表格），或给元素一个不止改底色的悬停样式（`icon_probe`）。这两处标记了 `hover_fills_in_place`，只改底色的悬停不重绘视图。
- 标题栏、导航显示的状态：改变时通知桌面或刷新对应区域；采样只重绘内容随之变化的区域（`Desktop::notify_snapshot`）。历史页进程表以 `uniform_list` 虚拟化并独立为缓存区域 `RegionKind::HistoryTable`（`regions.rs`、`pages/history/table.rs`，不套 `ScrollBounce` 以保留纵向 `scroll_copy` 加速），滚动时外围通道与工具栏重放。
- 内容跟随父视图变化的缓存视图：用 `ViewElement::following`（`TableBody` 即如此：随表格渲染，自身不保存状态）。
- 核对重绘范围用 `ARGUS_GPUI_FRAME_TRACE=1` 和带 `passive` 的指针控制（`docs/development/gpui/test-controls.md#指针键盘与触摸`）：不带 `passive` 的测试控制都以通知桌面结束，看不到实际范围。

**曲线与图表层**
- 曲线、帧调度或缓存：曲线时间取采集时间戳，保留未知区间与暂停语义，不在每帧复制快照或重建表格；用窗口探针核对实际呈现与隐藏开销（`docs/development/performance.md`）。静态排版与文案按根目录规定做局部验证。
- 图表层（`ChartLayer`）的绘制顺序、背景或合成方式：用 `ARGUS_GPUI_DIAGNOSTICS=1` 核对 `gpu-chart-layers` 的 `images` 与 `gpu-chart-foreground-reject`。静止内容要画在与其重叠的所有移动图元之后，且只用纯色底色或普通图像；不要让小图像随曲线逐帧移动。
- 有移动曲线的页面（包括用 `TimePlot::glide` 平移纹理的历史页）：不用 `window.paint_path`，小图用 `charts::sparkline_image` 画成图片；曲线背后的底色不透明（`chart_surface`）。核对：同一条件下对比 `perf-native.mjs` 的 `gpuBusiestEnginePercent`，诊断输出里出现 `gpu-chart-handoff`，没有 `gpu-chart-backdrop-limit` 的 `translucent-prefix`。
- 要压在曲线上的内容：交给图表层绘制（`charts::Overlay`），图表层画在整个页面之上。
- 画在曲线之上的文字：图表层绘制的包在 `layered_text`（`charts.rs`）里，延后绘制的浮层（如图表读数框）用 `layered` 包住，以灰阶绘制。实色背景的窗口（`--opaque-window`、Windows 10 与 Windows 11 21H2）里文字默认是 RGB 子像素字形：曲线之后的这种字形只有完全落在浮层自己的不透明纯色方框上（悬浮提示即如此）才能进合成树，直接压在曲线或半透明底色上的只要有一个，该页的曲线就都不进合成树，云母窗口下的检查发现不了。核对：`node scripts/ui-smoke.mjs <标签> --retained --require-chart-layers --opaque-window`，新增浮层再加 `--hover-retained`，诊断输出里没有 `gpu-chart-foreground-subpixel`。

**文字、图标与浮层**
- 自行排版和绘制文字的元素（`impl Element` 直接画文字行）：在 prepaint 中调用 `window.report_a11y_text`，并把文字交给文字审计（用 `TextLayout` 的调用其 `audit`，自己塑形的调用 `window.audit_text`，参照 `tables/cell_text.rs`），否则 `inspectText` 看不到它；自己设的裁切区域若可滚动，用 `window.with_scroll_mask` 设置（参照 `tables/body.rs`），有意只显示一部分的方框（跟随滚动的浮层、截短的预览）把内容包进 `crop::partly_shown`，否则审计把裁掉的文字报为缺陷；占位或测宽用的文字用 `window.with_a11y_text_hidden` 包住（参照 `inline.rs`），只为占位而不显示的放进 `invisible()` 的方框，与相邻控件名称重复的可见文字用 `Text::new_inaccessible`。核对：Windows PowerShell 5.1 的 `UIAutomationClient` 遍历测试实例的窗口，首次查询激活辅助功能，之后每次采样或动画都应保持完整的树。
- 新图标：在 `frontend/assets.rs` 的 `product_icons!` 登记名称与图标（表同时决定嵌入哪些，未登记的显示为圆圈），先在 `gpui-kit-assets` 的 `assets/icons` 里确认文件存在（`github` 是实心标志，旧版 Lucide 的 `history`、`trash-2` 等已改名）。控件上的图标用 `moving_icon` 加 `icon_probe`，动效登记在 `icon_motion.rs` 的 `Motion::of`。
- 文本框：输入元素用 `widgets::input` 构造，不直接写 `Input::new`，右键菜单才用 `common.edit` 的文案。该菜单是系统原生弹出菜单，显示前调用 `SetForegroundWindow`：只在独立桌面上触发，用 `MN_GETHMENU` 读取菜单项核对。
- 带内置文字的其他组件（对话框默认按钮、选择框占位符等）：显式传入 locales 的文案。组件库自带的文案目录（`gpui-component` 的 `locales/ui.yml`）只有英文、简繁中文和意大利文。
- 菜单、下拉列表、悬浮提示与通知：用背景和边框区分，显式关闭组件库默认投影；对话框保留遮罩与投影。重构与组件升级时保留这一处理（原因见 `docs/design/window.md`）。

**宿主**
- 打开页面即发往存储或显卡驱动的新按需查询：照 `commands::disk_details`（`commands/process.rs`）放在标记文件之间（`disk_reads`，机制见 `docs/architecture/host.md`），标记的读写不放到界面线程，界面只读 `disk_reads::held`。等待请求的画面用 `data` 控制的 `diskReadsHeld` 核对（`disk-details-held.json`，模拟快照不读取磁盘）。
- 宿主命令与错误翻译：前端经 `app_command::AppCommand` / `AppReply` 与 `frontend/command_backend.rs` 强类型分发（无动态字符串桥接；轮询的可选文本命令把 `None` 记为 `Heard::Nothing`，以防未配置时逐拍重查），业务用例在 `argus_app::commands`，`commands/dispatch.rs` 的 `execute` 把命令交给 `commands/{history,process,services,settings,updates}.rs`，它们与 `shell/{desk,displays,flyout,foreground,gdi_icon,hotkey,main_wndproc,taskbar,taskbar_draw,tray,tray_icon,tray_identity}.rs` 负责宿主与 Win32 适配；`argus-core` 和 `argus-service` 的结构化错误统一在 `src-gpui/src/errors.rs` 译为界面文案。
- 页面与宿主的回答：
  - 按页面分支的代码对 `Page` 做匹配，能列全就不写兜底分支；不要把页面取成名称再比较字符串。名称（`Page::as_str`）只用于偏好键、文案键、控件标识与测试输出。页面内的视图、模式与子页同理（`argus_view_logic::views` 的 `ProcessView`、`ConnectionView`、`CpuMode`、`DevicePage`，历史页的 `Source`）：新增一种选择时加进枚举，不在状态里保存名称。
  - 新保存的宿主回答在 `frontend/answers.rs` 的 `Answer` 登记，并在 `frontend/held.rs` 的 `Held` 加一个该回答类型的字段，在 `keep`、`forget` 与 `has` 里登记；`request` 的缓存参数用 `Answer`。界面从 `self.held` 读取类型的字段，不把回答转成 JSON 再读；可能尚未回答的项用 `Heard`，以 `came()` 判断是否已回答、`get()` 取内容。界面自己的状态放进 `state.rs` 的对应结构，不放进 `Held`。历史页针对当前窗口的查询与提问时的窗口有关，回答连同所问的窗口保存在 `HistoryState`（同样是宿主的类型）；模拟快照给出的这几项放在 `Held::history_given`。
  - 步骤文件的 `data` 控制与模拟快照文件按 `Answer::named` 的名称注入，值经 `frontend/fixture.rs` 按宿主的回答类型读取：省略的字段取类型默认值，宿主不会给出的字段被拒绝。单元测试核对仓库里的每一项都读得进。
  - 回答的类型新增或改名字段后，同步用到它的步骤文件与 `fixtures/desktop.json`；新的回答在 `fixture.rs` 的 `answer` 里登记读取它的类型，不要按原样保存。界面读取处不为测试数据写回退：缺省值与兼容的旧形式都放在 `fixture.rs` 或类型的读取规则里。
- 隐藏至托盘的资源回收（`process_icons.rs`、`memory_pressure.rs`）：窗口相关的隐藏图标与预览图集在主窗口回调内直接释放；后台堆压缩只对 `GetProcessHeap()` 调用 `HeapCompact` 与 `HeapOptimizeResources`，不要枚举和压缩进程内的私有堆（避免与后台线程销毁私有堆竞态）。

## 约束

- 前端仅使用 GPUI 与应用数据，窗口和操作系统集成放在 platform 及宿主模块；平台能力与前端分离，macOS 不可用的采集或操作不能返回模拟成功。
- 不依赖 GPUI 和平台 API 的逻辑（进程行与分组、列定义、排序与可见性、多选、偏好存储、区域格式、单位换算、历史曲线的分桶、磁盘 SMART 健康表投影、桌面与任务栏监控投影及排版、更新提示判定、页面枚举）在 `crates/argus-view-logic`，`src-gpui` 原路径的同名模块只重新导出，新的纯逻辑模块也放在那里；该 crate 不引入 `gpui`、`gpui_kit`、`windows`、`argus-app` 或 `smol`（随 `aarch64-apple-darwin` 目标检查门控）。改这些逻辑时先运行 `cargo test -p argus-view-logic`，它不重编界面 crate。
- UI 文案用 locales，主题与应用元数据用 resources；硬件信息必须来自实际快照，缺失数据保持未知。
- 图标只用组件库随附的 Lucide，不新增自绘 SVG。图标动效只做一次性的整体变换，结束时回到未变换的静止状态（旋转后的栅格比静止时模糊），不做循环动效。
- 磁盘详情只经 `commands::disk_details` 读取，不要在别处直接调用 `argus_service::disk_details`。
- 更新公钥和版本签名约束不可改变，安装前二次验签。耗时命令不运行在 UI 线程。
- 测试只启动自身的 `--hidden --test --identifier` 实例，经窗口探针不激活地显示和捕获，不调用会抢占用户桌面的激活路径。`--test` 实例不接收系统的指针：新增自行处理鼠标的原生窗口时，在窗口过程开头用 `shell::ignores_pointer` 挡掉，测试输入只走测试控制。窗口无需激活即可接收合成按键；`keys` 与单击、拖动类指针控制只在模拟快照（`--fixture`）下生效，那里不执行结束进程等真实命令，实时数据下只能悬停和检查。菜单的键盘路径用 `inspectMenu` 核对。
- `plain()` 与 `plain_text()` 的方框不接受监听、id 和透明度：需要这些的用 `div` 或元素；提示区域用 `on_prepainted` 上报（内边距框，与贴边的子元素相同），不加子元素。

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
