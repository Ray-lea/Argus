# docs 的代理须知

修改 `docs/` 之前先读[文档规范](development/docs-style.md)：文档的分类、页面结构、行文、格式语义与检查方法都在那里，本文件只列代理容易做错的地方。

## 受众分层

- `README.md`（仓库根目录）：对外公开的介绍，参考典型开源项目：是什么、与系统任务管理器的对比摘要、特性、下载与系统要求、快捷键摘要、文档入口、交流渠道、怎么构建、路线图摘要。面向用户的内容在前，构建、贡献等面向开发者的内容在后；Star 趋势与榜单等认可放在许可证之前。保持简短，不放实现细节和测量过程；对比摘要的数字取自 `docs/start/comparison.md`，测量重做时一并更新。内部开发细则（提交规范、发布流程、CI）也不写进去，包括文档链接后的说明文字。
- README 的标题 emoji 不要带变体选择符 U+FE0F（如 🛠️、⌨️、🗺️）：GitHub 生成锚点时会保留这个不可见字符，`#-标题` 形式的链接就会失效。
- 更新 README 预览图运行 `node scripts/readme-previews.mjs`。用当前源码构建的窗口，捕获 Windows 11 的激活态 Mica 背景，按名称升序展示模拟应用及其真实图标。四张图共用同一段连续实测的 CPU、内存、磁盘、网络和 GPU 负载，逐张核对中英文与深浅主题。
- README 特性区的七段操作演示由 `node scripts/readme-features.mjs` 生成（绘制代码在 `scripts/lib/feature-demos.mjs`）：每段是只用 CSS 关键帧的独立 SVG，界面文字按键名取自 `locales/`，用无头浏览器按演示所用字体测量后排版。演示涉及的界面文案、菜单或页面结构变化时重新生成，并按语言逐张核对长文案是否截断；演示数据为虚构值，远程地址用文档保留网段。AI 访问的演示占整行（910 × 260），其中 AI 客户端的问答不在 `locales/` 中，按语言写在绘制代码的 `ASK` 里。
- README 顶部的语言导航由 `node scripts/lang-bar.mjs` 生成（绘制代码在 `scripts/lib/lang-bar.mjs`）：按两行展示各 README 语言，非当前语言为带底部淡轨与暗态三点点阵的轻透页签，当前语言为微渐变瓦片、亮蓝三点点阵与 `16 × 3` 底部强调条。每种语言含选中与未选中、浅色与深色共四个 SVG（保存在 `docs/images/languages/`），README 用 `<picture>` 随 GitHub 主题选用；当前语言链接至 `#argus`，避免 GitHub 把裸 `<img>` 自动包成指向原始 SVG 的链接。脚本同时改写各 README 标记之间的语言导航区块。
- README 顶部的官网链接由 `node scripts/site-badge.mjs` 生成（绘制代码在 `scripts/lib/site-badge.mjs`）：按性能页图表的画法（6 × 4 网格、系列色边框、单调三次曲线与向下渐隐的填充）画一个小图表窗口，CPU 曲线连续向左流动，旁边是文案与域名。每种语言浅色与深色各一个 SVG，README 用 `<picture>` 随 GitHub 主题选用；脚本同时改写各 README 中这一行链接。磁贴上的文案即该链接的替代文字，写在绘制代码的 `labels` 里，改动后重新生成。
- 各语言 README 内容对应：根目录的 `README.md` 为简体中文（GitHub 首页显示的默认版本），其他译本放在 `readme/` 目录：`README.zh-TW.md` 为繁体中文，`README.en.md`、`README.es.md`、`README.de.md`、`README.ja.md`、`README.ko.md`、`README.fr.md`、`README.ru.md`、`README.tr.md`、`README.pt-BR.md`、`README.uk.md`、`README.ar.md` 分别为英文、西班牙文、德文、日文、韩文、法文、俄文、土耳其文、巴西葡萄牙文、乌克兰文和阿拉伯文。修改公共内容时同步各版；顶部语言导航由 `node scripts/lang-bar.mjs` 维护，不加“阅读语言”之类的前缀；不设单独的语言说明章节。`readme/` 里的相对链接以该目录为起点（`../docs/…`、`../LICENSE`），译文之间直接互链。
- `README.md` 与 `readme/README.zh-TW.md` 链接到中文文档 `docs/`；`readme/README.en.md` 与其余非中文 README 链接到英文文档 `docs-en/`（其他语言链接到英文 `docs-en/` 页面时注明）。各版保留 `code-signing-policy` 锚点、签名状态、责任人、隐私策略入口和 SignPath 英文致谢原文。
- `docs/`：给用户和开发者看的中文源文档。`docs-en/`：与 `docs/` 目录结构与文件名一一对应的官方英文文档，图片共用 `docs/images/`（指南英文截图为 `docs/images/guide/*-en-{light,dark}.png`）。`AGENTS.md`（根目录与各子目录）：只给 AI 代理看的规则与经验。约束代理行为的内容（征得同意的范围、回复里要说明的事项、代理工具的用法）不写进 `docs/` 或 `docs-en/`，面向人的说明也不要只写在 `AGENTS.md` 里。

## 英文文档（`docs-en/`）的同步规则

- **发版前不自动同步**：`docs/` 是唯一源文档。日常开发修改代码或更新 `docs/` 时，**不要**自动同步修改 `docs-en/`，避免在开发周期内反复翻译尚未定稿的内容。
- **何时同步**：仅在发布前准备阶段（见 `docs/development/release.md#发布前准备`）或用户明确要求时，对照上次同步以来的 `docs/` 改动集中同步 `docs-en/`。
- **翻译口径**：界面元素、固定缩写与单位以 `locales/en-US/` 与 `docs/development/i18n.md#术语表` 为准；界面路径仍用加粗与 ` → `（如 `**Settings → Permissions → Privileged service**`）。指南页面截图引用 `docs/images/guide/*-en-{light,dark}.png`，改动界面后运行 `node scripts/guide-shots.mjs` 一并生成中英文截图。
- **页面结构与链接**：`docs-en/` 内的站内链接指向 `docs-en/` 下的相对 `.md` 路径与英文标题锚点；仅当目标文件不在 `docs-en/` 内时指向仓库根目录或 `docs/images/`。`pnpm docs:lint` 会检查 `docs-en/` 的 Markdown 结构、告警块、界面路径与链接，不运行仅限中文的 AutoCorrect 与中文字数/用词规则。

## 改动文档

- 改完运行 `pnpm docs:lint <改动的文件…>`。它同时检查仓库中所有指向 `docs/` 与 `docs-en/` 的路径与锚点（README、更新日志、`.github/`、脚本注释和各 `AGENTS.md`），移动页面或改动标题后按提示更新这些引用。
- 更新日志与已发布的 Release 链接到 `docs/` 的锚点（如 `guide/README.md#历史`、`guide/hardware-data.md#消费级硬件兼容范围`），这些链接无法再改：对应标题保留原名；内容移到其他页面时，原页面保留同名标题，用一两句概括并链接到新位置。
- 界面报错下方的**查看解决办法**打开 `src-gpui/src/help.rs` 列出的中英文标题（多在 `guide/troubleshooting.md`）。已安装的旧版本仍打开这些锚点：同样保留标题原名，`docs/` 与 `docs-en/` 的对应标题一并保留。新增链接时在该文件登记两种语言的标题。
- 重写或拆分页面时保留原有的全部事实，只改组织与措辞；发现与代码不符的内容，核对代码后改正，并在回复里说明。
- 不写验收清单，也不写“待验收”“尚未实测”之类的说明：需要用户在特定环境检查的事项直接在回复里告诉用户。
- 代码行为变了（快捷键、设置项、默认值、模块职责、IPC 命令），同步改对应页面；根 README 的特性列表和快捷键表只放最常用的内容。
- 纯文档修改按根目录的验证范围核对差异与链接即可；涉及官网的组件、生成逻辑或页面布局时，再按 `website/AGENTS.md` 验证对应的构建或画面。
