# 窗口探针与界面测试的代理须知

沿用仓库根目录的规则。探针、步骤格式、测试控制、自动检查与性能测量方法见 `docs/development/gpui/{verification,test-controls,probe}.md` 与 `docs/development/performance.md`；本文件只列代理行为规则与排查捷径。

## 启动测试实例

现成脚本（`ui-shots`、`ui-steps`、`ui-smoke`、`perf-native`）已满足以下要求；自写启动代码或改动探针时须遵守：

- 带 `--hidden` 启动，主窗口创建后用 `SetWindowPos(..., HWND_BOTTOM, ..., SWP_SHOWWINDOW | SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE)` 显示在最底层并每 50 ms 监视前台。不要正常显示后再置底：激活后的前台无法交还。
- 查找主窗口同时核对 PID、窗口类 `Zed::Window` 与标题，避免误拿到消息框或 `<标识>-sic` 辅助窗口。
- 验证系统焦点时用 `CreateDesktop` 创建独立桌面（不调用 `SwitchDesktop`），通过 `GetGUIThreadInfo` 与窗口消息核对。
- 测试标识目录只经 `scripts/lib/owned-test.mjs` 取得和清理（仅限 `dev.argus.taskmanager.test.<标签>`）。

## 步骤文件、模拟快照与审计

- 新增或改动测试控制、探针命令、`inspectLayout` 字段或环境开关时，同步更新三份完整清单：`docs/development/gpui/test-controls.md`、`probe.md` 与 `docs/development/environment.md`。
- 改动界面后运行受影响的步骤文件并同步更新断言；暂时修不了的登记到 `known-failures.json` 并写明原因，不留失败不管。
- 文字审计与通用守卫报出的问题先修界面与布局，不得为了通过检查放宽判定规则或阈值，也不得无故用 `run.audit: false` 或 `--no-audit` 绕过。确需写入 `tools/window-probe/audit-allow.json` 时，必须写明 `reason`（界面文案优先按 `key` 匹配；真实缺陷以“已知缺陷，待修：”开头，审计局限以“审计的局限：”开头，设计裁切在宿主用 `crop::partly_shown` 标出），问题修好后在同一提交删除过期条目。
- 步骤文件写明 `about`，实时数据、环境变量与双路径对照写进 `run`；`run.parity` 步骤关闭界面动画、截图前移出指针、滚轮后先移出指针再缩放。断言文字以简体中文为准，`--language` 仅看排版。
- 模拟快照默认自动 `settle`，新步骤先不加 `wait`，仅在命中空闲判断看不到的因素（定时器、后台线程、DWM 过渡等，见 `docs/development/gpui/verification.md#空闲判断`）时再补；动画中途或持续转动的画面写 `"settle": false`（需审计时加 `"audit": true`）。
- 窗口尺寸写逻辑像素（仅 `perf-native` 固定画面像素数用 `size W H px`），不要为特定缩放改期望值。锚点在绘制后才存在：折叠线以下先 `wheel` 再 `clickAnchor`。
- 同一缓存键下，设置命令依次执行，读取类命令在前一条完成前会被丢弃。`record` 所在步骤留足不少于录制时长的 `wait`，录制过渡时早一步启动（上限 1200 帧）。单帧模拟快照不会进入移动曲线路径，需要时发 `sample` 或用实时数据；实机写入历史需设 `ARGUS_TEST_HISTORY=1`。
- `data` 控制与模拟快照按宿主回答类型强类型解码（见 `docs/development/gpui/test-controls.md#数据与命令`）：字段错误会直接记失败，不要为通过而放宽解码规则。不要手改 `fixtures/history.mjs` 与 `history-picker.mjs` 生成的片段。`scenarios/` 里的指针与滚轮操作须带 `passive`。

## 判读结果与性能测量

- 本机不复现的分数缩放/像素问题，先查诊断信息里的系统缩放与界面缩放，用 `contentZoom`（仅模拟快照）或 `uiScale` 复现。
- 判断画面是否变化用 `node scripts/compare-shots.mjs` 对照多次旧运行，排除模拟快照曲线随真实时间移动的噪声。
- 探针报告 `owned test became foreground` 即应用自身取得前台（`--test` 忽略系统指针，见 `docs/development/gpui/verification.md`），不必重跑确认。`results.json` 的 `focusViolation` 事件写明该窗口的标题；`previous` 为 `closed`、`hidden` 或 `minimized` 时，是原前台窗口关闭或最小化后由系统转交，二级窗口须经 `show_beneath` 显示以免接手。
- 高磁盘或编译负载下开发构建首帧着色器编译可能超时，负载过去后重跑确认，不要据此加长等待。`0xc0000409` 为 panic，查输出目录 `logs/argus.log` 的 `panic at`。
- `cargo test -p argus` 会覆盖 `target/debug/argus.exe`；需留作基准副本时加 `--keep-executable`。读 `results.json` 按字段名取（`inspections[label]`、`captures`，见 `docs/development/gpui/verification.md#输出与结果`）；沙箱写不了 `%APPDATA%` 时设 `ARGUS_TEST_DATA_ROOT`。
- 性能对照与 quick/release 选用规则见 `docs/development/performance.md`。结论须以 `perf-ab.mjs` 各对方向一致且帧率匹配为准；编译基准期间不改源文件；验证环境为 165 Hz，实际呈现帧率以探针 QPC/WGC 为准；详细测量数据按需留在回复中，不追加到 `docs/`。
