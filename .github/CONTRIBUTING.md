# 参与贡献

**简体中文** · [繁體中文](/.github/contributing/CONTRIBUTING.zh-TW.md) · [English](/.github/contributing/CONTRIBUTING.en.md) · [Español](/.github/contributing/CONTRIBUTING.es.md) · [Deutsch](/.github/contributing/CONTRIBUTING.de.md) · [日本語](/.github/contributing/CONTRIBUTING.ja.md) · [한국어](/.github/contributing/CONTRIBUTING.ko.md) · [Français](/.github/contributing/CONTRIBUTING.fr.md) · [Русский](/.github/contributing/CONTRIBUTING.ru.md) · [Türkçe](/.github/contributing/CONTRIBUTING.tr.md) · [Português (Brasil)](/.github/contributing/CONTRIBUTING.pt-BR.md)

感谢关注 Argus。提交问题和拉取请求之前，请先阅读本页。

## 报告问题

- Issue 模板分为缺陷报告、读数异常、硬件适配、功能建议和翻译问题；使用问题请在[讨论区](https://github.com/Ray-lea/Argus/discussions/categories/q-a)提问。每个 Issue 只写一个问题或需求。
- 提交功能建议前，请先查阅[不在计划内的需求](/docs/not-planned.md)。
- 缺陷报告和读数异常需要诊断信息。在**关于**页单击**复制诊断信息**后粘贴，内容包括版本、运行状态、硬件与显示设置。Argus 无法启动时，请填写 Argus 完整版本、Windows 版本和安装方式。
- 缺陷报告和读数异常必须附上诊断日志，未提供日志的 Issue 将直接关闭。诊断日志位于**关于 → 打开日志文件夹**；无法启动时，可在文件资源管理器地址栏输入 `%LOCALAPPDATA%\dev.argus.taskmanager\logs\diagnostics`。附上涵盖问题时间的日志，注明发生时间和时区。整机冻结或蓝屏请使用已有记录，不要为填写表单再次触发。
- Argus 提示硬件尚未适配时，请使用硬件适配模板：在**关于 → 硬件适配**单击**查看**，再单击**复制报告**后粘贴，无需附日志。报告的内容与后续流程见[硬件适配](/docs/guide/hardware-support.md)，自行编写适配代码前请阅读[适配新硬件](/docs/development/hardware-support.md)。
- 安全漏洞请勿公开提交，按[安全策略](/.github/SECURITY.md)私下报告。

## 贡献翻译

Argus 已达到 15 种内置界面语言的上限。请将其他语言的译文制作成 `.argusplugin` 文件，在 [Language Plugins 分区](https://github.com/Ray-lea/Argus/discussions/categories/language-plugins)分享。发布和更新方法见[中英文置顶指南](https://github.com/Ray-lea/Argus/discussions/913)。

改进现有语言的译文时，可使用**翻译问题**模板提交 Issue，或直接提交修改 `locales/` 的拉取请求。

## 拉取请求

- 较大的改动（新功能、架构调整、新增依赖）请先对照[不在计划内的需求](/docs/not-planned.md)，再开 Issue 讨论方向。
- 一个拉取请求只处理一件事。
- 需要管理员权限或内核驱动才能实现的功能，请先在 Issue 中说明必要性与安全边界。

> [!IMPORTANT]
> 涉及前端界面的拉取请求须充分验证并附上截图与录屏，较大规模的界面改版尤其需要完整提供。所有界面设计须符合现代 UI 标准，并与现有的应用内设计保持一致，原则见[设计原则](/docs/design/README.md)。不接受质量欠佳的前端设计贡献，未达到上述要求的拉取请求将直接关闭。

### PR 说明

- 按 [PR 模板](/.github/pull_request_template.md)填写改动概述、原因、思路、明细、影响与验证；参考资料、新增功能和优化概述按需填写。正文可使用中文或英文，简单改动保持简短。
- 新功能说明入口、使用步骤、默认状态、作用范围与操作结果，包括无数据、操作不可用或已经达到目标状态的情况。涉及设置、历史格式、IPC 或权限时说明兼容性与升级影响；依赖其他 PR 时列出合并顺序，并提供独立改动的比较链接。
- UI 改动必须附改动后实际运行界面的截图，包括布局、样式、文案、交互和显示行为修复。已有界面调整建议附改动前对照；交互、动画、滚动改动或较大规模的界面改版须一并附上录屏或连续帧。图片应上传或嵌入 PR 正文，并说明页面状态、语言、主题、窗口尺寸和缩放；使用模拟数据时注明。截图只包含相关窗口或区域，方法见[截图与录制](/docs/development/gpui/verification.md#截图与录制)。
- 验证记录包含提交或构建版本、环境、数据来源、操作步骤或命令、预期与实际结果，以及未覆盖的场景和原因。主分支已有失败需附基线提交及相同环境、相同命令的对照结果。后续改动影响行为时，同步更新说明、截图和相关验证结果。

### 开发环境

环境要求、常用命令与验证方法见[开发指南](/docs/development/README.md)，代码结构见[架构](/docs/architecture/README.md)。

### 提交前检查

- 按影响范围完成本地验证：文档按[文档规范](/docs/development/docs-style.md)书写，运行 `pnpm docs:lint` 并核对差异与事实；注释核对差异与事实；文案检查格式并运行 `pnpm i18n`；Rust 和脚本改动运行相关测试及必要的编译检查；UI 改动核对实际画面与交互。
- 正式发布前，或公共接口、数据格式、依赖、构建链等广泛变更难以通过局部验证覆盖时，运行完整的 `start.bat check`：Biome、文档检查、文案检查、生成代码检查、脚本测试、rustfmt、Clippy（`-D warnings`）与 Rust 测试。PR 的 GitHub Actions 仍运行完整检查，另外检查提交信息、依赖漏洞与第三方许可声明。
- 采样、绘制、动画、缓存或调度等影响持续开销的改动，按[性能基线与测量](/docs/development/performance.md)提供对照数据和测量条件；静态排版与文案改动核对相关画面。卡顿与性能回退按缺陷处理。
- 行为发生变化（快捷键、设置项、默认值、模块职责）时，同步更新相关文档和受影响的官网演示。依赖变化后运行 `node scripts/notices.mjs` 并提交更新的 `THIRD-PARTY-NOTICES.txt`。

### 提交信息

提交信息与拉取请求标题都须遵循 [Conventional Commits](https://www.conventionalcommits.org/zh-hans/v1.0.0/)，格式为 `<type>(<scope>): <描述>`。拉取请求中会自动检查；本地可运行：

```bash
pnpm commitlint origin/main..HEAD
```

可用的 type、scope 与示例见[提交与发布](/docs/development/release.md#提交信息)。

### 代码约定

- 界面文案使用中文书面语，新增或修改文案同步全部支持的语言，并遵循[多语言说明与术语表](/docs/development/i18n.md)；代码注释使用英文。
- 采集层只使用 NT 原生接口与 Win32 API，不引入 WMI；标准用户权限下必须能正常工作。
- 文本文件使用 LF 换行，`.bat` 文件使用 CRLF。

## AI 辅助贡献

使用 AI 辅助编写的 Issue 与拉取请求，须在正文中注明 AI 辅助编写，并写明所使用的模型型号与版本。无论是正文整理还是代码与文档编写，均须写出具体的模型名称与版本号，不要仅标注“AI”或工具名称。

仅由 AI 生成、缺乏上下文、未经人工核对或未清晰说明具体情况的 Issue 将直接关闭。

## 许可

提交到本仓库的贡献，按与项目相同的 [GNU Affero General Public License 第 3 版或任何更高版本](/LICENSE)（AGPL-3.0-or-later）授权。
