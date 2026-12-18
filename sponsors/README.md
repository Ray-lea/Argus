# 赞助商资料

本目录保存 Argus 的赞助商清单与图标物料，是 README 首屏与官网（首页演示上方、全站页脚）的唯一数据源。

## 目录结构

```text
sponsors/
├── README.md        # 本说明
├── sponsors.json    # 赞助商清单
└── <id>/
    ├── light.svg    # 浅色背景彩色版（已裁边、文字转曲线）
    ├── dark.svg     # 深色背景彩色版
    └── mono.svg     # 单色 currentColor 版（用于官网页脚）
```

## 清单字段（`sponsors.json`）

| 字段 | 说明 |
| --- | --- |
| `id` | 唯一标识，与子目录名一致（小写字母、数字、连字符） |
| `name` | 显示名称，`{ "zh": "…", "en": "…" }` |
| `url` | 赞助商 HTTPS 落地页链接 |
| `tagline` | 一句话宣传语，`{ "zh": "…", "en": "…" }`；其他语言默认使用 `en`（中文不超过 18 字，英文不超过 36 个字符） |
| `since` | 可选，合作开始日期（`YYYY-MM-DD`） |
| `until` | 可选，合作结束日期（`YYYY-MM-DD`） |

## 素材尺寸规格

- **官网首页卡片**：标志高 `20px`（最宽 `136px`），彩色浅/深色版；卡片 `260×60`，首屏最多显示 1 行（前 3 家），其余在页脚展示。
- **README 首屏卡片**：标志高 `24px`（最宽 `160px`），嵌入 `332×76` SVG 卡片；每行 2 张，首屏最多 2 行（前 4 家）。
- **官网页脚**：标志高 `18px`（最宽 `96px`），默认单色（`mono.svg`），悬停显示彩色原版。

## 新增或更新赞助商

1. 在 `sponsors/<id>/` 放入 `light.svg`、`dark.svg`、`mono.svg`。
2. 在 `sponsors/sponsors.json` 中新增或修改条目。
3. 运行 `node scripts/sponsors.mjs` 生成 `docs/images/sponsors/` 并更新 13 份 README。
4. 官网开发/构建时会自动读取 `sponsors/` 生成 `website/content/sponsors.json`，无需手动同步。
