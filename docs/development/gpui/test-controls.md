# 测试控制

本页按类别列出测试实例接受的测试控制，说明各控制的作用、取值与限制，并列出布局检查输出的字段。

核对曲线的实际呈现路径时，可把布局回执与 `ARGUS_GPUI_CHART_DECISIONS` 的渲染器事件对齐，见[帧跟踪记录](../performance/frame-trace.md#前景与表面回收)。

带 `--test` 的实例可设置 `ARGUS_GPUI_TEST_OUTPUTLESS_RESIZE` 验证无显示输出显卡的缩放路径，见[帧跟踪记录](../performance/frame-trace.md#帧跟踪记录)。

步骤的 `control` 向测试实例发送控制，写法见[步骤的键](verification.md#步骤的键)。一个控制是一个 JSON 对象，可同时带多个键；未知的键被忽略，不报错。以下各节按类别列出控制，表格之后是取值与限制。`"in": "rules"` 把同一控制中的 `formValues`、指针与 `keys` 类控制发送到已打开的规则窗口，其中元素的名称以 `rules-` 开头；`"in": "editor"` 同样发送到监控的编辑窗口。

同一控制中各键的处理顺序由程序固定，与书写顺序无关。检查类的键（`inspectLayout` 等）先于同一控制中的 `data`、`sample`、`page` 和 `theme` 处理，因此核对结果时，把检查放在改动之后的步骤里。顺序即 `src-gpui/src/frontend/test_control.rs` 中 `Desktop::test_control` 依次调用各组键的顺序，各组的实现在 `test_control/` 下按类别分文件。

标注“仅模拟快照”的控制在实时数据（`--live`）下不生效。模拟快照下只执行以下几类命令：读取设置与应用信息、刷新间隔与暂停、更新状态、主题、语言、硬件加速、渲染 GPU 和两个监控的设置。其余命令不执行，最近一次被跳过的命令及其参数记在 `inspectLayout.skippedRequest`；各页面定时轮询的读取（如进程页的 `desktop_shell`、`list_services`）不记录，以免覆盖测试控制触发的命令。

读取类命令在同一缓存键的前一条完成前会被丢弃。设置命令共用一个缓存键，但不会被丢弃：主题与语言立即执行，两个监控的设置等前一条设置命令完成后依次执行（见[设置命令的先后](../../architecture/host.md#设置命令的先后)）。

每个控制处理完都会重绘整个窗口，带 `passive` 的除外。合成输入经 `window.defer` 派发，控制同时请求一帧，空闲窗口不会把输入留到下一次采样。

## 页面与外观

| 控制 | 作用 |
| --- | --- |
| `page` | 切换页面 |
| `theme`、`language` | 经设置命令切换主题、界面语言 |
| `view` | 切换进程页的视图 |
| `treemapMode` | 切换分布视图的度量 |
| `connectionView` | 切换连接页的视图 |
| `device`、`deviceKind` | 选中性能页的设备并切到性能页 |
| `cpuMode` | 切换 CPU 概览的视图，或打开 CPU 详情页 |
| `details`、`detailsWidth` | 打开或关闭详情窗格，设置其宽度 |
| `languagePlugin` | 以给定路径执行语言插件卡片中需要文件对话框的操作：添加、实时预览或写出模板 |
| `dialog`（配 `args`） | 打开该种类的对话框，或直接执行不需确认的动作 |
| `dismiss` | `true`：关闭最上层的菜单或对话框 |
| `settingsSection` | 切到设置页并定位到该分组 |
| `componentsSection` | 切到组件页并定位到该分组（`desktop`、`taskbar`、`tray`、`thresholds`、`planned`），窗口过窄、不显示左侧列表时同样有效 |
| `reveal` | 把设置页或组件页中已记录的元素（测试锚点）滚到页面中部，受滚动范围限制，不随分组的顺序变化；左侧列表的标记随之跟随；有对话框时滚动其正文 |
| `locate` | 如通知中的按钮那样打开设置页，并标出该卡片 |
| `preference` | 经正常的偏好路径设置任意偏好 |
| `navPosition` 等偏好名 | `preference` 的简写，见下文 |
| `motion` | 设置曲线模式 |
| `contentZoom` | 设置窗口内容的缩放比例；仅模拟快照 |
| `toast` | 显示一条内容为该文字的通知 |
| `starPrompt` | 显示 Star 提醒卡片，不受每日一次的限制 |
| `portableNotice` | 显示免安装版的右下角提示，不受仅一次的限制 |
| `updateNotice` | `true`：按模拟数据中 `updates` 的状态显示新版本提示；仅模拟快照 |
| `recordHotkey` | `true`：开始录制快捷键 |

各控制的取值：

- `page`：`processes`、`performance`、`services`、`startup`、`network`、`history`、`components`、`settings`、`about`。
- `theme`、`language`：模拟快照下同样执行，只改变测试实例自身的设置。
- `languagePlugin`：`{ "add": 路径 }` 添加插件并询问是否使用，`{ "follow": 路径 }` 实时预览文件，`{ "template": 路径 }` 写出模板。相对路径以仓库根目录为准，插件保存在测试标识的数据目录中。
- `view`：`apps`、`tree`、`list`、`treemap`。
- `treemapMode`：`cpu`、`memory`、`sideBySide`（左右）、`stacked`（上下）。
- `connectionView`：`apps`（按应用）或 `list`（列表）。
- `device`：设备标识，为 `cpu`、`memory`、`gpu:<标识>`、`disk:<编号>`、`nic:<标识>` 或 `npu:<标识>`。
- `deviceKind`：`cpu`、`memory`、`gpu`、`npu`、`disk` 或 `network`，取快照中该类的第一个设备。
- `cpuMode`：`overall`、`logical` 为 CPU 概览的整体与多核视图，`details` 为 CPU 详情页。
- `details`：`"auto"` 为自动，`"closed"` 或 `false` 为关闭，其他值为打开。`detailsWidth` 设置其宽度，如同拖动边缘。
- `dialog`：种类如 `end`、`priority`、`columns`、`visibility`、`shortcuts`、`historyRange`、`onboarding`、`whatsnew`。完整列表见 `frontend/dialogs.rs` 的 `open_dialog`，`args` 为其参数。
- `reveal`：锚点名称，锚点在绘制后才有。有对话框打开时改为滚动该对话框的正文，使元素位于正文中部；正文放得下时不滚动。历史页自定义范围对话框的锚点：第一条事件 `history-event-first`、日历最右一列可选的最后一天 `history-day-right`、今天 `history-day-today` 与概览开关 `history-picker-overview`。
- `locate`：`{ "section", "item" }`，`section` 为 `components` 时打开的是组件页。
- `preference`：`{ "键": 值 }`，设置已保存的偏好，并将 `filter.<页面>`、`dialog.<字段>`、列宽与排序重置、进程观察及规则开关等界面操作键转发给 `FrontendAction`。
- 偏好的简写：键名即偏好名，有 `navPosition`、`navExpanded`、`coreFilter`、`diskPage`、`historyPage` 和 `uiMotion`。另有 `windowMotion`、`historyRange`、`netUnit`、`fontSize` 和 `uiScale`。
- `motion`：`balanced`、`pixel`、`off`，其他值为流畅。
- `contentZoom`：0.5–3，用于复现分数缩放下的布局与滚动。

对照文字抗锯齿时，通过 [`ARGUS_GPUI_TEXT_AA`](../environment.md) 指定初始模式。进入设置页的 `language` 分区后，先用 `reveal` 显示 `settings-text-aa`，再用 `clickAnchor` 和方向键选择，按回车键生效。

## 列表与表单

| 控制 | 作用 |
| --- | --- |
| `query` | 设置搜索框的文字并重建列表 |
| `sort` | 按该列排序；对同一列再发一次则反向 |
| `selectRow`、`foldRow`、`rowMenu` | 以行序号选中该行、折叠或展开该行、打开该行的右键菜单 |
| `headerMenu` | 打开某一列的表头菜单 |
| `clickHeader` | 单击该列的表头；仅模拟快照 |
| `columnSearch` | 设置**选择列**对话框的搜索文字；仅模拟快照 |
| `formValues` | 设置已打开表单中的输入；仅模拟快照 |

`selectRow`、`foldRow`、`rowMenu` 的行序号指当前列表中从 0 起的序号。`formValues` 的值为 `{ "输入名": "文字" }`，设置后可通过实际键盘路径保存或取消。

## 指针、键盘与触摸

| 控制 | 作用 |
| --- | --- |
| `keys` | 经正常派发路径发送按键序列；仅模拟快照 |
| `hoverAnchor` | 指针移到已记录元素的中心 |
| `clickAnchor`、`dragAnchor` | 单击元素，或从一个元素拖到另一个元素；仅模拟快照 |
| `clickSelect` | 单击已记录的下拉选择框；仅模拟快照 |
| `pointer` | 悬停、按下、按住移动或松开；除悬停外仅模拟快照 |
| `touch` | 发送原始触摸事件；仅模拟快照 |
| `mouse` | 在窗口内坐标处发送一次原始鼠标事件 |
| `wheel` | 在窗口内坐标处滚动若干行；给出 `pages` 时按页滚动，即滚轮设为“一次滚动一个屏幕”时的格数，负值向下；给出 `pixels` 或 `pixelsX` 时发送触控板的精确像素增量 |
| `pinch` | 在窗口内坐标处发送一次触控板捏合 |
| `menuWheel` | 在可滚动菜单中央派发滚轮事件，仅模拟快照 |
| `menuClick` | 单击可滚动菜单中的一项，仅模拟快照 |
| `hoverChart`、`hoverHeader`（配 `hoverAt`） | 指针移到该图表或该列表头内的相对位置 |
| `pointerOutside` | `true`：指针移出窗口 |
| `passive` | `true`：只派发同一控制中的输入，不另行重绘整个窗口 |

`dragAnchor` 为 `[起点, 终点, 比例]`，从一个元素拖到另一个元素高度的该比例处，比例默认 0.5。`hoverChart`、`hoverHeader` 的 `hoverAt` 为 `[fx, fy]`，默认中心。`menuWheel` 的值为 `{ "surface": "menu" | "submenu", "lines" }`。`menuClick` 的值为 `{ "surface": "menu" | "submenu", "index" }`。

### 指针与触摸

`pointer` 的值为 `{ "at"?, "fraction"?, "event", "dx"?, "dy"?, "clicks"?, "modifiers"? }`，各字段如下：

- `event`：悬停、按下、按住移动或松开；`context` 为右键单击，`double` 为左键双击。`hover` 在实时数据下也生效，其余事件仅模拟快照。
- `clicks`：`down` 带 `"clicks": 2` 时为双击的第二次按下，可接着按住移动；`up` 带 `"clicks": 2` 时为结束双击的松开。分开发送的两次单击可模拟间隔较长的双击。
- `at`：已记录元素、`header:<列>`、`row:<行序号>`（当前表格中从 0 起的行）、`about-scroll` 或窗口内坐标 `[x, y]`。省略 `at` 时相对于手势起点，元素在拖动中移动也不影响。
- `fraction`：`[fx, fy]`，指定元素内的相对位置，默认中心。
- `modifiers`：`ctrl`、`shift`、`ctrl-shift` 或 `alt`，本步骤的输入期间按住的修饰键，用于进程列表的多选和核心选择对话框的单线程选择。修饰键在本步骤触发的处理完成后才松开，与真实输入相同；按下与松开分两步发送时，两步都要带上。

`touch` 的值为 `{ "id", "at"?, "fraction"?, "event", "dx"?, "dy"? }`，事件经正式手势识别路径。`event` 为 `down`、`move`、`up`、`cancel` 或 `tap`。每次接触使用新的 `id`，同一次接触保持不变；`at` 与 `fraction` 同 `pointer`。长按需在 `down` 后等待至少 500 ms。

> [!WARNING]
> 不要对会执行真实操作的控件使用 `mouse`：它不受模拟快照的限制，实时数据下同样会按下。

`mouse` 的值为 `{ "type", "x", "y", "button"? }`。`type` 为 `down`、`up` 或 `drag`（按住移动），其他值为移动；`button` 为 `right` 时用右键。

`passive` 与 `mouse`、`wheel`、`hoverChart`、`hoverHeader` 或 `pointerOutside` 一同发送时生效，帧跟踪由此反映真实输入触发的重绘范围。`hoverAnchor`、`pointer` 和 `touch` 总会请求重绘，不适用 `passive`。

### 滚轮与捏合

`wheel` 的值为 `{ "x", "y", "lines" | "pages" | "pixels" | "pixelsX", "linesX"?, "shift"?, "phase"? }`。`phase` 为 `started`、`moved`（默认）或 `ended`，分别表示手指放上、移动与抬起；回弹与触控板手势据此判断一次滑动的起止。`pinch` 的值为 `{ "x", "y", "delta", "phase"? }`，`delta` 为 0.1 表示两指张开一成。

## 数据与命令

除 `freezeChartGroups` 外，本节的控制均仅模拟快照。

| 控制 | 作用 |
| --- | --- |
| `data` | 替换模拟数据中的顶层键 |
| `sample` | 以当前快照为底生成一次新的采样，并按正常路径接收 |
| `hold` | 挂起一条命令，界面停在等待它的状态 |
| `resolve` | 以成功或失败完成被挂起或就地构造的该命令 |
| `restored` | 向窗口恢复事件的入口注入一次首次显示或恢复 |
| `chartTime` | 把图表时钟停在该时刻并推进一帧 |
| `fullPaint` | `true`：下一帧不用渲染缓存，完整重绘 |
| `freezeChartGroups` | 冻结这些组的图表；空数组解除 |

各控制的取值：

- `data`：`{ "键": 值 }`，整项替换，顶层键如 `services`、`info`、`updates`。键是宿主某项回答的名称，见 `src-gpui/src/frontend/answers.rs` 的 `Answer::named`，含 `details:<行键>` 与 `diskDetails.<编号>`。
- `data` 的值按宿主回答该项所用的类型读取，界面得到的形式与宿主给出的相同，规则在 `src-gpui/src/frontend/fixture.rs`。省略的字段取该类型的默认值，`settings` 省略的项即全新安装时的设置。
- 宿主不会给出的字段、类型容不下的取值和未知的键都被拒绝，该项保持原值。测试实例输出 `ui-control-refused`：`reason` 为 `field`、`value` 或 `name`，`detail` 是字段路径或读取错误。
- `info` 须给出 `version`。省略 `build` 时，显示的版本取 `version`；省略 `buildKind` 时，按显示的版本推断。
- 历史页的 `historyPoints` 与 `historyTable` 除宿主回答的字段外，另给出所问的窗口：`from`、`to`，`historyPoints` 另有分桶起点 `origin`。`historyFrame` 为 `null` 表示该时刻没有记录，`historyRange` 为 `null` 表示尚无任何记录。
- 历史页针对单个时刻、通道或范围的查询不能由 `data` 给出，会被拒绝：`historyTip`、`historyOverview`、`historyTrends`、`historyAhead.<范围>` 与 `historyCurve.<读数>`。
- `data` 另接受界面自己的四项状态：`diskReadsHeld`、`skippedRequest`、`historyMoveTo` 与 `historyMoveRecords`。
- 模拟快照文件的顶层键按 `data` 的规则读取。其中只供脚本使用的键（如 `historySeries`）被忽略，被拒绝的键同样输出 `ui-control-refused`，`control` 为 `fixture`。
- `sample`：`{ "at"?, "set"? }`。`at` 为相对当前时刻的毫秒数；`set` 以 JSON Pointer 为键改写字段，可补入快照省略的字段，上级也不存在的路径被忽略。模拟快照中，`appWindow` 为 `true` 的进程另可设 `windowState`（`normal`、`minimized` 或 `maximized`，省略时为 `normal`），用于核对进程右键菜单的**窗口**子菜单。
- `hold`：`{ "command", "cache"?, "args"? }`。`cache` 是回答保存所用的名称，取值同 `data` 的键；`resolve` 的 `cache` 相同。
- `resolve`：`{ "command", "ok", "value", "args"?, "cache"? }`，经正常的完成路径更新界面。成功时，`value` 按该命令的回复类型解码，省略的字段取类型的默认值；无返回值的命令只接受 `null`。
- `hold` 能挂起的命令限于步骤文件用到的那些，见 `src-gpui/src/app_command.rs` 的 `AppCommand::from_test_control`。没有同名命令等待时，`resolve` 就地构造的命令同样限于这些；界面自己发出、正在等待的命令都可由 `resolve` 完成。
- 需要挂起或构造其他命令时，在该函数中加入它，单元测试核对步骤文件里的每条命令都能构造。命令不在其中时，测试实例输出 `ui-control-refused` 并忽略该键。
- `restored`：`{ "from", "firstShow", "awayMs", "backgroundIntervalMs", "pageAsked" }`，用于核对页面策略和恢复提示。`pageAsked` 为 `true` 时，表示窗口是为用户所选的页面打开的。`backgroundIntervalMs` 为后台实际采用的统一采样间隔，缺省时不提示。
- `chartTime`：数值，输出 `ui-chart-step`。
- `freezeChartGroups`：组为 `vitals`、`details`、`other`。

`sample` 首次发送后，曲线开始随时间滚动。控制只含 `sample` 时，只重绘随采样变化的区域，与真实采样相同。

`chartTime` 与 `fullPaint` 所在控制中的其余键不再处理。

## 托盘

| 控制 | 作用 |
| --- | --- |
| `trayFlyout` | 在假定的托盘位置打开悬停卡片或快捷面板，或关闭两者 |
| `trayHover` | 如同 Shell 报告指针停留在托盘图标上或离开 |
| `trayPress` | `true`：记下右键在托盘图标上按下的时刻 |
| `testTrayUpdate` | `true`：触发一次托盘更新 |

各控制的取值与限制：

- `trayFlyout`：值为 `card` 或 `panel` 时，在主显示器任务栏右侧的假定托盘位置打开悬停卡片或快捷面板，不取得前台。值为 `warm` 时，提前创建并预排弹出窗口，与托盘图标收到指针移动时相同；其他值关闭两者。
- `trayHover`：`rest` 或 `leave`，经宿主的同一计时打开或取消悬停卡片，位置为假定的托盘位置。
- `trayPress`：与同一步中随后的 `trayFlyout: "panel"` 组成一次右键单击。面板在按下时打开（或因按下而关闭）则关闭，否则打开。
- `testTrayUpdate`：仅在设置了 `ARGUS_TEST_TRAY_DELAY_MS` 的测试实例中生效。

测试实例输出 `tray-flyout` 事件，其中 `frames` 为淡入期间绘制的帧数。`phase` 的取值：

- `made`：`ms` 是创建窗口的耗时。
- `primed`：预排完成。
- `visible`、`shown`：`ms` 分别为从请求到开始淡入、到淡入结束的毫秒数。

## 监控与窗口

| 控制 | 作用 |
| --- | --- |
| `desktopMonitor`、`taskbarMonitor` | 修改桌面监控、任务栏监控的设置 |
| `thresholds` | 修改读数的阈值 |
| `desktopMonitorMenu` | 如同在桌面监控的右键菜单中选择该项 |
| `desktopMonitorStretch` | 如同拖动桌面监控的左右边缘调整宽度 |
| `desktopCard` | 打开或关闭桌面监控某组读数的读数卡片 |
| `taskbarPanel` | 打开、关闭或操作任务栏监控的面板 |
| `taskbarPanelDrag` | 在任务栏监控的面板中拖动一项；仅模拟快照 |
| `taskbarAdjust` | 操作调整位置时的浮动条，或在任务栏上拖动监控 |
| `taskbarDisplays` | 以测试自己的显示器代替系统的显示器 |
| `taskbarEdge` | 把替身任务栏放到主显示器的某一边 |
| `taskbarLength` | 改变替身任务栏的长度 |
| `taskbarWork` | 改变任务栏监控的卡片与面板所用工作区的高度 |
| `taskbarCard` | 打开或关闭任务栏监控的读数卡片或列出未显示读数的卡片 |
| `taskbarCardWheel` | 如同在列出未显示读数的卡片的列表上滚动鼠标滚轮 |
| `taskbarCardMenu` | 打开或关闭读数卡片中某一应用的菜单 |
| `taskbarHover` | 如同指针移到任务栏监控的某项读数或“+N”上，或离开监控 |
| `desktopUnseen` | 如同会话锁定或显示器关闭，停止绘制所有窗口，或恢复绘制 |
| `nativeResize` | 同步调整主窗口的原生客户区；仅模拟快照 |
| `restoreWindow` | 写入窗口位置并经正式的恢复路径应用；仅模拟快照 |
| `pickWindow` | 驱动页面栏的窗口拾取状态或注入一次拾取结果；仅模拟快照 |

各控制的取值与限制：

- `desktopMonitor`、`taskbarMonitor`：经组件页使用的 `set_desktop_monitor`、`set_taskbar_monitor` 修改设置。值如 `{ "enabled": true }`、`{ "metrics": ["cpu", "network"] }`、`{ "opacity": 70 }`。模拟快照下同样执行，只改变测试实例自身的设置与窗口。
- 两个监控的 `density` 为 `compact`、`standard` 或 `loose`，独立于数值格式，写入时清除单独设定的间隙。`gaps` 逐项设定间隙，如 `{ "gaps": { "groups": 20, "unit": null } }`，`null` 恢复为该档的宽度。间隙名称为 `edge`、`groups`、`inside`、`within`、`name`、`unit` 与 `rows`。
- 编辑窗口**常用设置**页的锚点：样式为 `desktopStyle-<样式>` 与 `taskbarStyle-<样式>`，显示方式为 `seg:editor-layout:<序号>`。三档间距为 `density-<档位>`，常用组合为 `set-<组合>`。
- 编辑窗口各页的标签为 `editor-tab-<页>`，始终可见，页为 `home`、`shape`、`spacing`、`text`、`order` 或 `place`。间距页的滑块为 `gap-<间隙>`，恢复按钮为 `gap-<间隙>-reset`。
- 编辑窗口预览的锚点：读数为 `stage-<读数>`，组为 `stage-group-<组>`，组的把手为 `stage-grip-<组>`，＋ 为 `editor-plus`。组的中央通常是读数，选中整组时单击把手。间隙的把手为 `editor-seam-<序号>`，按先后编号。预览上的撤销为 `editor-said-undo`。
- 成对速率的两项分开绘制时，读数写作 `in:<读数>` 与 `out:<读数>`，例如 `stage-in:network`；合为一处时仍为 `stage-network`。
- **顺序与分组**页的锚点：组为 `board-group-<组>`，组名为 `board-head-<组>`，读数为 `board-<读数>`，单独成组的空框为 `board-new`。未显示的读数为 `board-add-<读数>`，重新分组为 `group-by-device` 与 `group-by-use`。
- 读数与组的卡片中的按钮为 `editor-card-<操作>`，操作为 `earlier`、`later`、`remove`、`more`、`close`、`group`（切换到整组）、`alone`、`split` 或 `join`。切换到某项读数的标签为 `card-reading-<读数>`，＋ 的卡片中为 `card-add-<读数>`。
- 外形页的选项为 `setting-desktop<项目>-<值>` 与 `setting-taskbar<项目>-<值>`，如 `setting-desktopGraph-ring`、`setting-taskbarPlate-card`。桌面的项目为 `Arrange`、`Graph`、`Grouping` 与 `Align`，任务栏的为 `Graph`、`Plate`、`Align` 与 `Separator`。
- 卡片中的同名选项在项目后加组或读数，如 `setting-desktopGraph-cpu-ring`。恢复为与整体相同的按钮为 `setting-<项目>-<组或读数>-own`，仅在有单独设定时存在。
- 读数卡片的颜色为 `tone-<颜色>`、`color-swatch-reading`（取色盘）与 `tone-own`（恢复）。单位与右上角的开关为 `editor-card-unit` 与 `editor-card-raised`。
- **我的样式**的锚点：`editor-look-plain`（恢复默认）、`editor-look-keep`（保存）、`look-<序号>` 与 `look-<序号>-drop`。名称框在 `formValues` 中为 `look-name`，仅在选中保存的样式时存在。
- 编辑窗口标题栏的锚点：`seg:editor-subject:<序号>` 切换监控，`editor-hints`、`editor-undo`、`editor-redo` 与 `editor-shown` 依次为操作提示、撤销、重做与显示开关。提示中的按钮为 `editor-hint-next` 与 `editor-hint-skip`。测试实例首次打开窗口时不显示提示。
- `taskbarMonitor` 的 `align` 为 `auto`、`left`、`center` 或 `right`，`separator` 为 `none`、`line` 或 `dot`。
- `taskbarMonitor` 的 `format` 整体替换任务栏监控的数值格式，未写的项取默认值，如 `{ "format": { "brief": true, "average": 3 } }`。
- `taskbarMonitor` 的 `names` 整体替换各读数在任务栏上的名称，按读数的保存写法为键，如 `{ "names": { "cpuTemperature": "核心" } }`。名称与在名称框中输入时同样整理：去掉首尾空白，最多 12 个字符；空名称与无法识别的读数被舍去。
- `taskbarMonitor` 的 `place` 为 `tray`（托盘旁）或 `start`（任务栏左侧）。未设定时，替身任务栏如同按钮居中的 Windows 11 任务栏，监控位于任务栏左侧；核对托盘旁的画面时须写明 `tray`。
- `taskbarMonitor` 的 `trayOffset`、`startOffset` 分别设定托盘旁与任务栏左侧的偏移，100% 缩放下的像素，最大 4000，如 `{ "trayOffset": 120 }`。
- `thresholds`：如同在组件页的阈值表中修改，经 `set_thresholds` 保存，表中的输入框随之显示新值。值如 `{ "limits": { "cpu": { "high": 30, "critical": 60, "hold": 3 } } }`；某项读数的值为 `null` 时恢复其默认值，`{ "reset": true }` 恢复全部默认值。`hold` 只能取 0、3、5 或 10，读数名称或取值无效时测试实例中止。模拟快照下同样执行。
- `desktopMonitor` 的 `graphs`、`widen`、`retitle` 逐个设备组修改磁贴的图形、双倍宽度与标题，不影响未写出的组。键为 `cpu`、`memory` 等，指定设备时如 `gpu@<设备>`；`graphs` 与 `retitle` 的值为 `null` 时恢复默认。
- `desktopMonitor` 的 `rename`、`swap` 逐项修改读数的名称与一对速率的先后，键为读数的保存写法。一对速率的第二项前加 `+`，如 `{ "rename": { "network": "收", "+network": "发" } }`；`rename` 的值为 `null` 时恢复默认。
- `desktopMonitorMenu`：`topmost`、`locked`、`hide` 或 `look:tiles`、`look:matrix`、`look:list`、`look:curves`、`look:gauges`、`look:strip`。
- `desktopMonitorStretch`：`{ "edge": "left" | "right", "width", "done" }`，如同把小窗口的左或右边缘拖到使其宽 `width` 物理像素处；`done` 为 `true` 时如同松开，宽度贴合后保存。
- `desktopCard`：组的第一项读数的保存写法（如 `cpu`、`memory`），如同指针停在桌面监控的该组上，在小窗口旁打开其设备的读数卡片。其余与 `taskbarCard` 相同：不取得前台，已有监控的卡片时就地换为新的，没有卡片的组使卡片关闭。`false` 如同在小窗口上按下鼠标按键，关闭卡片。`desktopMonitor` 的 `card` 为 `false` 时各组均按没有卡片处理。监控未显示该组时测试实例中止。
- `taskbarPanelDrag`：`[[列表, 部分, 项], [列表, 部分, 项], 比例]`。从第一项的中心按下，分八步移到第二项高度的该比例处后松开；面板须已打开。
- `taskbarDisplays`：`[{ "key", "name", "primary", "rect" }, …]`。组件页与面板列出这些显示器，任务栏监控为每台显示器建一条替身任务栏；空数组恢复系统的显示器。显示器改变时，主显示器的替身任务栏保留并改属新的主显示器，其余重建。
- `taskbarEdge`：`bottom`（默认）、`top`、`left` 或 `right`，任务栏监控随之附着；其他值使测试实例中止。左右两侧为垂直任务栏，托盘在底部，隐藏的 `Start` 窗口在中部偏上（按钮居中时从那里开始）。
- `taskbarLength`：替身任务栏沿所在边的长度，逻辑像素，取 200–4000；`null` 恢复原长，即显示器的长度，水平时最长 1280，垂直时最长 900。替身任务栏过短时，任务栏监控只显示放得下的读数。
- `taskbarCard`：如同指针停在任务栏监控上，打开卡片而不取得前台；另有浮层显示时不打开，已有任务栏监控的卡片时就地换为新的。`false` 关闭卡片。`taskbarMonitor` 的 `card` 为 `false` 时，读数与“+N”均按没有卡片处理。测试实例不接收系统的指针，真实的停留不会打开卡片。
  - 读数的保存写法（如 `cpu`、`network`）：在该读数所在的块（相邻、同一设备的读数）上方打开其设备的读数卡片。读数未显示时对齐整个监控，没有卡片的读数（电池、正常运行时间）使卡片关闭。卡片已打开且换到别处时，按真实的指针一样滑到新位置。
  - `true`：在“+N”上方打开列出未显示读数的卡片，没有未显示的读数时不打开。
- `taskbarWork`：`taskbarCard` 打开的卡片与 `taskbarPanel` 打开的面板所在工作区的高度，逻辑像素，取 200–4000；保留工作区靠任务栏的一边（任务栏在顶部时为上边，其余为下边），不超过显示器的工作区。卡片能放下多少读数、面板是否需要滚动由此与运行测试的显示器无关。`null` 恢复显示器的工作区。
- `taskbarCardWheel`：行数，如同指针在列出未显示读数的卡片的列表中部转动鼠标滚轮，负数向下；该卡片未显示时测试实例中止。
- `taskbarCardMenu`：读数卡片中应用的序号（从 0 起），如同单击该行的“⋯”，打开其菜单；`null` 关闭菜单。
- `taskbarHover`：读数的保存写法（如 `cpu`）或 `true`（“+N”），如同指针移到该处：有卡片的读数连同所在的块与“+N”点亮，电池与正常运行时间不点亮，`taskbarMonitor` 的 `card` 为 `false` 时均不点亮。`false` 如同指针离开监控。只改变监控的画面，不打开卡片（卡片用 `taskbarCard`）；监控隐藏后重新显示时恢复为未点亮。
- `desktopUnseen`：`true` 停止绘制，`false` 恢复。测试实例不跟随系统的锁屏与熄屏通知，开发机锁屏时步骤照常运行。停止期间，采样与其他控制照常处理，画面不更新。
- `nativeResize`：`[宽, 高]`，逻辑像素，各 64–8192。
- `restoreWindow`：`{ "rect": [左, 上, 右, 下], "maximized" }`，主窗口须仍处于隐藏。
- `pickWindow`：`start`（或 `true`）、`cancel`（或 `false`）、`clicked`，或 `{ "pid", "createTime"? }`。模拟快照不启用原生鼠标捕获与窗口置底，由此核对准星按钮状态、单击提示及跨页定位行为。

### 任务栏监控的面板

`taskbarPanelDrag` 中，类别名称写作 `["kinds", "name", <类别>]`，类别整行写作 `["kinds", "", <类别>]`，读数写作 `["chips/<类别>", <设备标签序号>, <读数>]`。

`taskbarPanel` 的取值：

- `open`：在替身任务栏的任务栏监控上方打开其面板，不取得前台；`close` 关闭面板。
- `style:<样式>`、`reading:<读数>`、`settings`、`adjust` 或 `hide`：如同在面板中单击对应的控件。`adjust` 使监控进入调整位置的状态，浮动条在监控报告位置后取代面板。
- `kinds:<类别>,…`、`metrics:<读数>,…`：如同在面板中把类别或一个类别的读数拖成该顺序。
- `display:<显示器>`：如同在面板中选择该显示器，为空时为主显示器。

任务栏监控未显示时发送 `open`，或发送面板中不存在的控件，测试实例会中止。

### 调整位置

`taskbarAdjust` 的取值（浮动条须已显示，否则测试实例中止）：

- `reset`、`cancel`、`done`：如同单击浮动条的**恢复默认**、**取消**、**完成**。
- `{ "by": 像素 }`：如同按方向键，100% 缩放下的像素，正数使偏移增大。
- `{ "drag": 像素 }`：如同在任务栏上按住监控拖动这段距离，100% 缩放下的像素，正数向右（垂直任务栏上向下），同样吸附。测试实例不接收系统的指针，真实的拖动须手动检查。

## 检查与诊断

检查类控制的值是一个标签，回答的事件带同一标签。步骤的 `inspect` 为 `layout`、`columns`、`menu`、`vitals` 时，分别发送前四项并等待其事件。

| 控制 | 作用 |
| --- | --- |
| `inspectLayout` | 输出 `ui-layout` 及相关的诊断事件 |
| `inspectColumns` | 输出 `ui-process-columns`：当前页的列、滚动位置、排序与分组 |
| `inspectMenu` | 输出菜单的状态与各项 |
| `inspectVitals` | 输出 `ui-vitals`：概况带中各读数的边界 |
| `inspectText` | 输出 `ui-text`：各窗口中排不下、被裁切或被截断的文字 |
| `inspectProcessSampling`（配 `pids`） | 输出 `process-sampling`：采样序号、名单与计数的补齐状态，`pids` 中各进程的明细 |
| `dumpRows` | 输出 `rows`：当前页各行的键、标题、层级、成员数与读数 |
| `scrollTrace` | 在一段时间内逐帧输出各滚动条的 `scroll` 事件 |
| `delayProcessQuery` | 延迟下一次进程计数的回复；仅开发构建 |
| `settle`（配 `within`） | 实例空闲后输出 `ui-settled` |
| `exit` | `true`：退出实例 |

各控制的补充说明：

- `inspectLayout`：输出 `ui-conditions`、`ui-retained-frames`、`ui-work`、`ui-chart-work` 和 `ui-memory`。窗口信息另有 `ui-caption`、`ui-frame-duration` 和 `ui-render-counts`。有图表层时，另有 `ui-chart-states`。`ui-layout` 的字段见[布局检查的字段](#布局检查的字段)。
- `inspectColumns`：列的信息包括宽度、可否拖动与移动、所需宽度与边界。
- `inspectMenu` 输出开关、键盘焦点、悬停项（`hovered`）、主菜单（`items`，分隔线为空字符串）与子菜单当前页（`submenuItems`）。`menuScroll` 和 `submenuScroll` 输出边界、`withinViewport`、偏移和最大偏移。优先级页签的 `focus.in` 为 `tab`，`focus.index` 从 0 开始，可用 `clickAnchor` 单击 `menu-tab-序号`。
- `inspectVitals`：读数指名称以 `vital-` 开头的已记录元素。
- `inspectText`：检查各可见窗口已排版的文字，仅回答判定为问题的条目，字段见[文字检查的字段](#文字检查的字段)。
- `dumpRows`：用于核对标题与排序。
- `scrollTrace`：值为毫秒数。这段时间内每个滚动条在每一帧输出 `scroll` 事件（偏移、范围与滑块位置），同时记录 `wheel` 的派发时刻。
- `delayProcessQuery`：毫秒数，最长 30 秒。
- `settle`：空闲指没有等待回复的命令，各窗口都没有待绘制或待呈现的帧（`Window::has_frame_demand`），连续三次检查如此。`ui-settled` 带 `settled` 与 `ms`；超过 `within` 毫秒（默认 5000）仍不空闲时，以 `settled: false` 回答。定时器不计在内。

### 文字检查的字段

`ui-text` 带同名的 `label`、`windows` 数组与 `missing`。各可见窗口重新绘制一帧并记录其中的文字，3 秒内未画完这一帧的窗口不在 `windows` 中，只计入 `missing`。每个窗口项包含是否为主窗口 `main`、窗口标题 `title`、缩放系数 `scale`（逻辑像素乘以 `scale` 为设备像素）、逻辑像素视口尺寸 `size`（`[宽, 高]`）、本窗口检查过的文字段数 `texts`，以及问题列表 `findings`。

文字由 GPUI 的文字元素与 Argus 自绘文字的元素（表格单元格、`plain` 文字）各自报告。`key` 按当前语言的文案匹配：先找完全相同的文案，再找能套上的模板（占位符以外的字面部分依次出现）。字面部分少于两个字母的模板（如只含引号或分隔符）不参与匹配。隐藏（`invisible`）或完全透明的元素中的文字、以及只露出行距空白的文字不检查；超出滚动容器在其滚动方向上的边缘不算裁切，有意只显示一部分的方框（跟随滚动的悬浮标题、截短的预览）同样处理。

`findings` 中每一项的字段如下：

| 字段 | 内容 |
| --- | --- |
| `kind` | 问题类型：`overflow`（超出自身布局框且未截断）、`clipped`（被非滚动容器或窗口边缘裁切）或 `truncated`（截断为省略号） |
| `text` | 完整原文 |
| `shown` | 截断后实际显示的文字（含省略号），仅 `truncated` 提供 |
| `key` | 原文对应界面文案时为文案键，动态数据为 `null` |
| `filled` | 原文是填入了数据的文案模板时为 `true`，其长度随数据而变 |
| `role` | 表格单元格中的文字为 `cell`，其余为 `null` |
| `bounds` | 元素的布局框 `[x, y, 宽, 高]`，逻辑像素，窗口客户区坐标 |
| `ink` | 文字实际绘制的范围 `[x, y, 宽, 高]`，逻辑像素：各行的宽度，高度取字体的上伸与下伸部分（不含行距，行高更小时取行高） |
| `clip` | `clipped` 时为生效的裁切区域 `[x, y, 宽, 高]`，其余为 `null` |
| `edges` | 越界或被裁切的边，取自 `left`、`right`、`top`、`bottom` |

### 内存检查的字段

`ui-memory` 按现有缓存读取条目数和缓冲区容量，字节字段以 `Bytes` 结尾。字段口径如下：

| 字段 | 计量范围 |
| --- | --- |
| `icons` | 界面持有的 PNG 源字节、已建立的 GPUI 编码副本、已经解码完成的帧像素。各类按共享对象去重，检查本身不会触发解码 |
| `metadata` | 采集层文件元数据的缓存条目、待处理条目与源 PNG 字节。界面通常与此处共享原始 PNG，两组源字节有重叠 |
| `tables` | 已挂载表格的两代排版键数量和容量、按排版对象去重的文本段与字形数组容量，以及单元格和名称槽位容量 |
| `timeline` | 指标、进程和分组序列数量与采样点数。`sampleCapacityBytes` 合计各采样队列与共享时间轴的元素容量 |
| `recentHistory` | 当前记录器发布的近十分钟采样、保留时间跨度、帧和间断数量。`valueCapacityBytes` 计各采样值数组的容量。当前目录没有活动记录器时为 `null` |
| `snapshots` | 对界面快照与采集最新快照去重后，分别计进程行数组和其他直接读取的向量容量。其余向量包含系统 CPU 核心、进程 GPU 引擎、会话、泄漏标注和硬件设备数组 |

容量表示容器可容纳元素的空间。Windows 私有提交和工作集仍以窗口探针的进程读数为准。

## 布局检查的字段

`ui-layout` 除 `event` 与 `label` 外的全部顶层字段见下表，按界面的部分排列。各字段的下级字段见用到它们的步骤文件的 `about`。

<details>
<summary>布局检查的全部顶层字段</summary>

| 字段 | 内容 |
| --- | --- |
| `page` | 当前页面，取值同 `page` 控制 |
| `pageDirection` | 最近一次切换页面的滑入方向：`1` 为导航中靠后的页面，`-1` 为靠前的页面，`0` 为直接就位 |
| `keyboardFocus` | 键盘焦点：标题栏搜索框为 `titleSearch`，各页搜索框为 `<页面>Search`，页面本身为 `page`，其他为 `other`，无焦点为 `null` |
| `selectedRow` | 当前页选中行的标题，未选中时为 `null` |
| `inspector` | 仅模拟快照：`opening` 窗口序号、`rows` 筛选后行数、`selectedRow` 选中索引、`columnWidths` 列宽；覆盖时保留，关闭后为 `null` |
| `pickedRows` | 进程页同时选中的各行标题，按列表顺序；只选中一行或未选中时为空数组 |
| `details` | 进程页详细信息面板的显示状态（`mode`）、是否显示（`shown`）、不透明度（`opacity`）与所示行的键（`subject`） |
| `processTree` | 进程页的视图，以及列表的可见行与子行数、已展开的父行数、是否在搜索、各行标题、排序是否暂停与选中行是否整行可见（`selectedInView`） |
| `treemap` | 分布视图的度量（`mode`）、图的尺寸（`panel`）、各块（`blocks`）与悬停卡片所指的块（`card`），其他视图为 `null` |
| `visibility` | 当前页的**隐藏系统进程**是否开启，以及列表中进程的 PID |
| `userGroups` | 按用户分组的方式、是否已分组、各会话的用户与分组标题 |
| `typeGroups` | 按类型分组的方式（`auto`/`on`/`off`）与当前显示的分类标题（键、标题、条目数与展开状态） |
| `vitals` | 进程页概况带是否显示、高度（`height`）、目标高度（`target`）与过渡是否结束（`settled`，见 [取整](#单位与模拟快照的取值)） |
| `dialog` | 最上层对话框的种类、标题、位置与滚动，没有对话框时为 `null`；核心选择对话框另有 `cores`：限制方式、所选编号、能否应用与将提交的更改 |
| `toasts` | 正在显示的通知文字 |
| `star` | Star 提醒卡片是否显示，以及提醒是否开启 |
| `pageBar` | 页面栏的紧凑等级、顶部选项卡是否只显示图标、窗口拾取是否进行中、准星按钮是否在**更多操作**左侧、视图按钮的左边缘 `viewsLeft`，以及侧栏的 `sideMarker` |
| `caption` | **置顶显示**是否开启、置顶按钮是否属于客户区，以及标题栏按钮下方能否拖动窗口 |
| `device` | 性能页选中的设备标识 |
| `performance` | 性能页列出与隐藏的设备、显示名称的设备（`named`）及顺序、CPU 图表的视图与核心网格、内核时间、传感器表格滚动位置与磁盘详情 |
| `performance.appCard` | 仅模拟快照：悬停卡片的设备标识（`device`）、应用排名（`listed`）和缺测提示（`unavailable`）。卡片未显示时为 `null` |
| `cpuPlot` | CPU 概览曲线区的边界数组，依次为左、上、宽、高；未绘制时为 `null` |
| `performanceScrollY` | 性能页详情卡片的纵向滚动范围，为 0 时内容无需滚动 |
| `performanceCardHeight` | 性能页详情卡片的内容高度，首次布局前为 `null` |
| `cpuTemperatureHistory` | CPU 温度曲线最近 60 个样本的个数、其中缺测的个数与最新读数 |
| `history` | 历史页的范围、视图、选区、曲线、数据点与悬停处，进程表选中行与焦点（`tableSelected`、`tableFocused`），范围对话框（`pickerState`） |
| `watch` | 进程观察的 PID、状态、运行次数、数据点与缺测数，以及历史页上的曲线 |
| `watchAction` | 仅模拟快照：最近一次发出的进程观察操作 |
| `sections` | 两页列表中标出的分组、卡片的左侧位置与宽度，搜索后可见的分组与卡片数（`search`），收起与标出的卡片（`folded`、`located`），顶部的分组（`atTop`） |
| `settingsScrollY` | 设置页的纵向滚动范围 |
| `settingsTop` | 设置页视口顶部的分组序号，从 0 起 |
| `aboutScroll` | 关于页的滚动范围、当前偏移、能否滚动与是否已到底 |
| `diagnosticCopy` | 仅模拟快照：**复制诊断信息**复制的文字 |
| `diagnosticCopyReady` | 仅模拟快照：是否已复制诊断信息 |
| `tray` | 托盘的悬停卡片、快捷面板、任务栏监控的面板与卡片的状态（`hints` 为悬停卡片是否显示提示），以及采样器是否视主窗口为显示状态 |
| `monitors` | 桌面监控与任务栏监控的窗口状态、设置、所在显示器与面板内容，桌面监控各行读数的数值与颜色等级（`level`），以及组件页设置的阈值（`thresholds`） |
| `nativeWindow` | 主窗口是否可见、最大化、置顶，客户区的物理尺寸及其是否与视口一致 |
| `width`、`height` | 视口的宽度与高度 |
| `scaleFactor` | 缩放系数，即系统缩放与界面缩放之积 |
| `remSize` | rem 的大小 |
| `animations` | **界面动画**与**窗口动画**是否开启，任务管理器入口是否淡入（`taskManager`，即偏好），以及曲线模式 |
| `frameDemand` | 主窗口此刻是否仍有待绘制或待呈现的帧。静置判断还会检查可见窗口与未完成请求，并要求连续三次空闲。 |
| `graphics` | 设置请求的渲染方式与适配器，以及窗口实际使用的适配器与软件标记 |
| `systemBackdrop` | 系统背景材质是否可用，用于核对实色回退，见[相关测试与工具](probe.md#相关测试与工具) |
| `backgroundAlpha` | 窗口背景色的不透明度，实色回退时为 1 |
| `sequence` | 最近接收的快照的序号 |
| `timestamp` | 当前快照的采样时间，单位为 Unix 毫秒 |
| `processIcons` | 为当前快照保留的进程图标数 |
| `allocationHeadroomBytes` | 可选渲染分配的内存余量（字节），取可用内存与作业内存上限余量中的较小值 |
| `skippedRequest` | 仅模拟快照：最近一次被跳过的命令及其参数，不含定时轮询的读取 |
| `lastCopy` | 仅模拟快照：最近一次复制的文字 |
| `tableCsv` | 仅模拟快照：选择导出时的默认文件名 `name` 与完整 CSV 文本 `content` |
| `languagePlugins` | 语言插件：使用中的 `shown`、未能使用的原因 `problem`、已添加的 `listed`、实时预览的状态 `following` |
| `configTransfer` | 仅模拟快照：配置导出或导入的动作 `action`、文件名或版本与配置 JSON `content` |

</details>

### 单位与模拟快照的取值

标注“仅模拟快照”的字段在实时数据下为 `null`，其中 `diagnosticCopyReady` 为 `false`。`width`、`height`、`remSize`、`cpuPlot`、`performanceScrollY`、`performanceCardHeight` 与 `settingsScrollY` 以逻辑像素为单位，乘以 `scaleFactor` 为物理像素。`nativeWindow` 的客户区尺寸为物理像素。

分数缩放下元素边界按设备像素取整，逻辑像素的读数可与目标相差不到一个物理像素，例如 125% 下 138 读作 137.6。因此 `vitals.settled` 表示概况带高度与目标相差不到一个物理像素。`pageBar.sideMarker.fullWidth` 同样按一个物理像素判断：侧栏选中项和可视区域的右边缘相差不到一个物理像素时为 `true`。

CPU 详情页的 `performance.sensorScroll` 以逻辑像素记录每核读数（`core`）、封装限制状态（`limits`）、每核空闲状态（`idle`）的横向偏移和页面的纵向偏移（`top`）。

模拟快照下的复制操作（菜单、快捷键与详细信息面板的复制按钮）不写入系统剪贴板，文字记在 `lastCopy`。`tableCsv` 供核对文件名、表头、筛选与行顺序。

`sections.folded` 的 `settings` 与 `components` 按页面顺序列出因功能关闭而收起的卡片的键（`SectionCard::folded`），如 `aiAccessStatus`。收起动画进行中的卡片已列入，搜索时为空。

`sections.atTop` 为两页视野顶部所在的分组（`key`）及其顶边高出视野顶边的距离（`above`，保留一位小数），首个分组滚到顶时为负值。视野上方的内容变高或变矮时，页面保持该分组的位置，两项不变。

`sections.located` 记录从别处打开设置页或组件页时标出的卡片（`item`），以及卡片是否完整显示在视野内（`shown`）。搜索结果中没有该卡片时，`shown` 为 `false`。离开页面或标出约 2 秒后，`sections.located` 为 `null`。

### 规则窗口、监控、托盘与历史页字段

`rules`、`editor`、`monitors`、`tray` 与 `history.pickerState` 导出规则窗口、监控的编辑窗口、监控、托盘浮层与历史范围对话框的诊断状态。报告由 `src-gpui/src/frontend/test_control/report.rs` 汇总，各组的完整字段见其中调用的函数。常用组摘要如下：

| 组 | 主要字段 |
| --- | --- |
| `rules` | 是否打开（`open`）、添加视图（`adding`）、所示规则（`shown`）、核心（`chosen`/`cores`/`map`）与刚删除的规则（`removed`） |
| `editor` | `open`、所编辑的监控（`monitor`）、所在的页（`sheet`）、`names`、`devices` 与预览区域（`stage`） |
| `editor.settingsScrolls`、`editor.scrolled` | 当前页是否可纵向滚动，以及已向下滚动的像素 |
| `editor.fonts` | 字体列表是否展开 |
| `editor.cardMore` | 卡片中**更多**之下的内容是否展开，各卡片共用 |
| `editor.card`、`editor.said`、`editor.hint` | 打开的卡片、预览上说明的更改与当前的操作提示，没有时为 `null`。卡片以读数、`group:<组>` 或 `add`（＋ 的卡片）表示 |
| `editor.groups` | 所编辑监控的各组，每组含 `id`、`title`、`readings` 与各项的 `names` |
| `editor.drag` | 正在拖动的内容（`name`、`says`、`looks`、`shown` 与 `goes`），没有时为 `null` |
| `editor.steps` | 能否撤销与重做，如 `[true, false]` |
| `editor.looks` | 所编辑监控的外观是否经过调整（`adjusted`）、选中的自存样式（`chosen`）与全部自存样式的名称（`saved`） |
| `monitors.desktopLook`、`monitors.taskbarLook` | 图形、背景、对齐等外观，以及各组与各项读数的单独设定 |
| `monitors.desktop.density`、`monitors.desktop.gaps` | 桌面监控的间距档位与单独设定的间隙 |
| `monitors.taskbarSpacing` | 任务栏监控的 `density`、`gaps`、`align` 与 `separator` |
| `monitors` | 格式、读数、溢出、偏移、调整、悬停高亮、名称与 `desktop.spots` |
| `tray` | 浮层状态（`adjust`/`cut`/`detail`、`hints`）、滑移位置（`gliding`/`rect`）与工作区滚动 |
| `history.pickerState` | 自定义范围对话框状态：`range`、`column`、`picking` 与 `overview` |
| `history.presets` | 预设与标签栏，字段见[历史页的预设与锚点](#历史页的预设与锚点)；进程观察时为 `null` |
| `history.chooser` | 打开的读数列表：`toggles`、`group`、`choices`、`devices` 与 `highlight`，未打开时为 `null` |

`history.tableGroups` 为历史页进程表各分组行的进程名，`history.tableInstances` 为展开的分组下各实例的 PID，均按显示的顺序。`history.heldOrder` 表示排序是否暂停，即所列各行与重新排序的结果不同。

`monitors.taskbarReach` 按 100% 缩放像素报告监控位置，首次读取会触发监控此后 5 秒内计算，经一次刷新后为当前值。`monitors.taskbarLit` 报告物理像素高亮区。

`editor.drag` 的 `says` 为指针旁的说明，`shown` 为预览中各组的读数，`goes` 为 `there`、`nowhere` 或 `off`。`looks` 说明跟随指针的画面取自预览（`stage`）、分组页（`board`），还是为未显示的读数单独绘制（`new`）。

编辑窗口中名称框的输入在 `formValues` 中为 `name-<读数>`，设备的名称为 `name-<设备>-device`。输入后立即保存，空字符串表示不显示名称。恢复默认名称的按钮锚点为名称框的键加 `-reset`，仅在有自定义名称或名称已隐藏时存在。

### 历史页的预设与锚点

`history.presets` 的字段如下：

- `current`、`naming`：所示预设与正在命名的预设。
- `tabs`、`hidden`：标签的 `id`、`name` 与 `changed`（布局与默认不同），以及隐藏的预设。
- `overflow`、`scroll`、`inView`：标签是否排不下、滚动位置与上限，以及所示预设的标签是否完整可见。

`history.chooser.toggles` 表示列表由**添加读数**打开，单击添加或移除轨道。主要锚点如下：

- **标签**：`history-preset-<id>`。两端的箭头为 `history-presets-back` 与 `history-presets-on`。
- **标签旁的按钮**：`history-preset-list`、`history-preset-new`、`history-preset-restore` 与 `history-add-lane`。
- **读数列表**：`history-reading-<读数>`，仅由**添加读数**打开时存在。
- **轨道标题**：`history-lane-name-<id>`、`history-overlay-<id>`、`history-overlay-remove-<id>` 与 `history-lane-remove-<id>`。`<id>` 取自 `history.lanes`，切换预设后更新。
- **导航条**：右端的按钮为 `history-live`。
