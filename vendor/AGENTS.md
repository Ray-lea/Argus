# vendored GPUI 的代理须知

沿用仓库根目录的规则。快照组织、补丁脚本、`vendor-upstream` 分支与升级全流程见 `docs/development/gpui/vendor.md`；本文件只列代理容易做错的禁令与核对要求。

## 改动补丁

- 改动 vendored 代码须同步更新对应的 `ARGUS-PATCHES.md`；上游已实现某项补丁能力时，改用上游实现并删除本地补丁及记录。
- 本地新增逻辑放在独立文件（`gpui_platform_windows/src` 与 `gpui_renderer_d3d11/src` 下以 `#[path]` 声明，或 `gpui/src` 下以 `argus_*.rs` 声明），上游文件只留接入点；平台层调用的渲染器补丁设为 `pub`，由平台层的 crate 根以 `pub(crate) use` 引入，渲染器不依赖平台层；移出补丁只做移动（除可见性与导入外不改代码，并逐字核对），改完用 `node scripts/vendor-patches.mjs stat` 核对上游文件（`M`）补丁量无无谓增长。
- `gpui` 自带的测试需要开发依赖，不能在本工作区运行，验证 vendored 行为的测试写在 `src-gpui` 侧；`cargo test -p gpui_platform_windows -p gpui_renderer_d3d11 --lib` 可直接运行。
- 改动视图缓存、重放、悬停或提示的绘制后，运行 `cargo test -p argus --test view_replay`、`node scripts/ui-smoke.mjs <标识>`（`--interactions`、`--snapshots`、`--retained --require-chart-layers`，后一项额外加 `--opaque-window` 覆盖实色窗口子像素路径；改动浮层或 `chart_foreground.rs` 的 `plan` 时两种窗口都再加 `--hover-retained`）及受影响步骤文件。核对图标动效与提示隐藏后是否仍在逐帧绘制；帧数下降先确认是哪些内容不再绘制再认定为节省。
- 延长视图重放会暴露上游靠频繁重绘掩盖的状态残留，这类改动合入前请一次独立只读审阅。
- 修改或升级 `Div`、`Interactivity`、`TextLayout` 或组件库表格行时，同步核对 `src-gpui/src/frontend/{plain.rs,tables/cell_text.rs,tables/body.rs}` 并运行 `node scripts/ui-steps.mjs table-rows`（见 `src-gpui/AGENTS.md`）。

## 升级上游

- 在 `target/worktrees/` 下的工作树中升级，不要在主工作区进行（避免触发开发脚本反复重建）；用 `node scripts/vendor-patches.mjs upgrade <新版本>` 合并，不要手工从注册表缓存取包。
- `vendor-upstream` 仅保留在本地，不要推送；缺少分支或版本时运行 `vendor-patches.mjs init` 或 `import <版本>`。
- 上游整体重写的文件不要逐块解冲突：从新文件出发，对照 `ARGUS-PATCHES.md` 与旧补丁重做。
- `windows` 0.62 与工作区 0.101 暂存两份：补丁按 0.62 写法，不在两边之间传 `windows` 类型；升级后按 `docs/development/gpui/vendor.md#验证升级` 核对依赖份数并运行 `node scripts/notices.mjs`。
