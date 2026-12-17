# docs 的代理须知

修改 `docs/` 之前先读[文档规范](development/docs-style.md)：文档分类、页面结构、行文、格式语义、读者边界与 `pnpm docs:lint` 规则都在那里，本文件只列代理容易做错的地方。

## README 与素材

- `README.md` 与 `readme/` 对外保持简短：面向用户的内容在前，构建与贡献在后，Star 趋势与认可放许可证之前；不放内部开发细则、实现细节和测量过程，对比摘要数字与 `docs/start/comparison.md` 同步。
- README 标题的 emoji 不要带变体选择符 U+FE0F（如 🛠️、⌨️、🗺️）：GitHub 生成锚点时会保留它，导致 `#-标题` 链接失效。
- README 预览图、特性演示、支持者卡片、语言导航与官网磁贴均由对应脚本生成，用法与绘制规则见 `docs/development/README.md#readme-素材`。涉及界面文案、菜单或结构变化后重新生成，并逐语言核对长文案是否截断（`readme-features` 的 AI 问答文案按语言写在 `scripts/lib/feature-demos.mjs` 的 `ASK` 里）。
- 各语言 README 对应：`README.md` 为简体中文，其余 12 种语言在 `readme/`（`zh-TW`、`en`、`es`、`de`、`ja`、`ko`、`fr`、`ru`、`tr`、`pt-BR`、`uk`、`ar`）。修改公共内容时同步各版；顶部语言导航由 `lang-bar.mjs` 维护，不加前缀、不另设语言说明章节。`README.md` 与 `readme/README.zh-TW.md` 链向 `docs/`，其余链向 `docs-en/`；各版须保留 `code-signing-policy` 锚点、签名状态、责任人、隐私策略入口与 SignPath 英文致谢原文。

## 英文文档（`docs-en/`）的同步规则

- **发版前不自动同步**：`docs/` 是唯一源文档。日常改代码或 `docs/` 时**不要**自动同步 `docs-en/`，避免开发周期内反复翻译未定稿内容。
- **何时同步**：仅在发布前准备（见 `docs/development/release.md#发布前准备`）或用户明确要求时，对照上次同步以来的 `docs/` 改动集中同步 `docs-en/`。
- **翻译口径与链接**：界面元素、固定缩写与单位以 `locales/en-US/` 与 `docs/development/i18n.md#术语表` 为准；界面路径用加粗与 ` → `；指南英文截图为 `docs/images/guide/*-en-{light,dark}.png`（`node scripts/guide-shots.mjs` 一并生成）。`docs-en/` 站内链接指向 `docs-en/` 相对路径与英文锚点，仅外部资源指回仓库根目录或 `docs/images/`。

## 改动文档与锚点保护

- 改完运行 `pnpm docs:lint <改动的文件…>`；移动页面或改标题后按提示更新全仓引用。
- 更新日志与已发布 Release 指向的锚点（如 `guide/README.md#历史`、`guide/hardware-data.md#消费级硬件兼容范围`）保留原标题；内容迁出时原页留同名标题与指向新位置的简短概括。
- 界面报错下方的**查看解决办法**打开 `src-gpui/src/help.rs` 登记的中英文标题：原标题在 `docs/` 与 `docs-en/` 均须保留；新增帮助链接时在该文件登记两种语言。
- 重写或拆分页面时保留原有全部事实；发现与代码不符时核对代码后改正，并在回复中说明。需要用户在特定环境核对的事项写在回复里，不写入文档。
- 纯文档改动按根目录验证范围核对差异与链接；涉及官网组件、生成逻辑或布局时按 `website/AGENTS.md` 验证。
