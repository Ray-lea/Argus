# 官网开发

页面、组件、演示架构与发布入口见 [README](README.md) 与 `docs/development/website.md`；本文件只列代理设计约束、踩坑与验证要求。

## 视觉与布局约束

- 视觉方向以用户确认方案与应用自身视觉体系（`resources/theme.json`）为准，不引入外部设计规则库；参考网站先照实际做法实现再加设计，配色、字号先出方案由用户挑选（首页标题不用超大字号与霓虹色）。
- Argus 标志保持平面清晰，不加光晕/发光/光环，也不作光源；致谢卡片一张只展示一位支持者。
- 顶栏保留 GitHub 图标/星标数、搜索、主题、语言与下载入口；多语言变长时扩展或换行，不隐藏已有信息。
- 文档外观与交互沿用 fumadocs.dev Spacious 布局与组件，`src/styles/docs.css` 只改强调色、字体、中文排版、标题层级与表格列宽：中文在 600 与 700 字重下渲染相同，标题层级靠字号、颜色与章节分隔线区分，不靠加粗；表格首列须能换行，不要整列禁止换行；侧栏图标在 `scripts/content.mjs` 的 `pageIcons` 登记并在 `src/lib/source.ts` 逐个引入（避免整包引入 lucide）。首页样式在 `site` 层，类名不要与 Tailwind 工具类同名（如 `grid`、`table`）。

## 首页演示与多语言

- 首页界面演示（`src/components/replica/`）沿用应用文案、列、交互与主题令牌，数据用虚构值与 RFC 5737/3849 地址段；应用界面或最小窗口尺寸（`resources/app.json`）变化较大时同步更新演示与 `DeskWindow.tsx` 的 `MIN`。
- 演示中文写在组件里，经 `replica/i18n/` JSX runtime 翻译（`en.ts` 为英文词典，`catalog-map.json` 映射软件 `locales/` 键，官网与演示专用文案在 `src/locales/` 补齐 9 语言）；同词异义用 `data-i18n` 区分，保留占位符与复数，改文案后检查各语言 `globalThis.__argusMissing`。语言注册以 `src/lib/languages.ts` 为准，按钮与菜单始终显示完整原生名称。
- 演示桌面按 `.desk` 实际尺寸计算位置与边界（不写死 1920×1080），读取坐标用 `widgets.tsx` 的 `localRect`/`scaleOf` 换算为窗口像素。
- 导览（`HeroTour.tsx`）按 `data-tour`/标题/文案定位，找不到的步骤会静默跳过：改动演示结构或文案后须在无头浏览器核对受影响章节（改共享机制时覆盖全部章节）。导览播放期间 `.stage[data-touring]` 盖住窗口，仅单击/按键/触屏接管并透传下层控件：`elementFromPoint` 命中 `.window`，查下层元素用 `elementsFromPoint`，浏览器检查接管导览须用真实单击。

## 动效与性能

- 演示曲线由 `curve.worker.ts` 在 OffscreenCanvas 预绘后每帧按采样时钟亚像素平移（SSR SVG 仅作首帧/后备）：不要改回合成器平移 SVG（会往回跳）或每帧重画曲线（锯齿闪烁）。
- 演示窗口切换移入（`widgets.tsx` 的 `slideIn`）停在整屏幕像素并保留 `will-change` 独立图层，避免文字发虚与撤层跳动；滚动区移动内容外包 `overflow: clip`；跨页同位置控件给每页独立 `key`。页面切换用外层 React `<ViewTransition>`，文档内部翻页不加过渡；可展开 `<details>` 加 `data-disclose` 由 `Disclosure.tsx` 动画。
- 循环装饰动画只改 `transform`/`opacity`，区块加 `data-motion` 并在 `global.css` 的 `[data-still]` 注册暂停；不要把持续动画放进带圆角的 `overflow: hidden` 容器；入场动画只写在展开态选择器上（如 `.mast-menu[open] .mast-sheet`），避免收起态或 `content-visibility: hidden` 中动画空转。每个元素只用一个循环动画，位移与缩放合并进同一关键帧（降低主线程每帧开销）。
- 首屏以下区块用 `content-visibility: auto`，专有样式分放 `home.css`/`replica.css`/`pages.css`，演示表格保持视口虚拟化与统一行高；改动可能影响流畅度或加载时，在无头浏览器与旧构建交替对比主线程每秒耗时、最长帧与 4× CPU 节流总阻塞时间。

## 预览与浏览器检查

- 用户的 `start-website.bat` 通常已在运行：代理自测优先用 `start-website.bat build` + `preview --port <端口>`；确需第二个开发服务器时按 `docs/development/environment.md` 设 `ARGUS_NEXT_DIR=.next-<名称>` 并换端口，测完删目录并还原 Next.js 写入 `tsconfig.json` 的 `include` 项。
- 局部视觉或交互改动只预览受影响页面与视口；改动共享布局、导航、主题或响应式规则后构建预览并运行 `pnpm --dir website check:browser <预览地址>`，核对 `target/official-web/review/` 截图后再报告。
