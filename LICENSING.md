# 许可 / Licensing

[简体中文](#简体中文) · [English](#english)

## 简体中文

### 当前状态

本仓库以 `AGPL-3.0-or-later` 发布，声明出现在五处：`LICENSE`、README 的徽章与正文、`Cargo.toml` 的 `license`、`package.json` 的 `license`，以及 `.github/CONTRIBUTING.md` 的“许可”一节（提交到本仓库的贡献同样按该许可授权）。

### 本次新增的是什么

`LICENSE-MITNC-1.0` 是**提议文本**，不是生效许可。合并本文件不改变任何代码的授权，也不改变任何已发布版本的条件；它只把“如果本仓库要排除 Anthropic，需要什么”写成可以审阅的形式。

MITNC-1.0 是 MIT 加第 2 节的排除条款：Anthropic、其关联方，以及代表其行事的使用被排除。它取自 `the-shop/mitnc`（2026 年的 1.0 版），SPDX 标识为 `LicenseRef-MITNC-1.0`，不是 OSI 认可的许可。

### 为什么不能直接替换

第 2 节是**使用限制**。AGPL-3.0 第 7 条只允许其 (a)–(f) 列举的附加条款，第 10 条禁止对下游再加限制，点名排除某家公司的使用限制不在允许之列。

因此“AGPL-3.0-or-later 与 MITNC-1.0 并存”在同一份代码上不成立：要么整库改为 MITNC-1.0，要么维持 AGPL 并且不写该条款。中间没有第三种合法写法，把两个许可文件并列放进仓库只会让采用者无法判断自己拿到的是什么。

### 真要采用，需要四件事

1. **权利人决定。** 本仓库的版权由 Ray-lea 与各贡献者共有，不是单方面可以改的。
2. **全部贡献者同意。** `.github/CONTRIBUTING.md` 规定贡献按 AGPL-3.0-or-later 授权，仓库没有 CLA，因此重新授权需要涉及代码的每一位贡献者同意。无法取得同意的部分只能留在 AGPL 下，或从新版本中移除。
3. **不溯及既往。** 已经按 AGPL 发布的版本继续适用 AGPL，新许可只约束之后的版本。
4. **同步改动。** `LICENSE`、README 的徽章与正文、`Cargo.toml`、`package.json`、`.github/CONTRIBUTING.md` 需要一次性改齐。本 PR 刻意一处都不动：在决定之前改动其中任何一处，都会留下半个事实。

`LICENSE-MITNC-1.0` 的版权行写作“Ray-lea and the Argus contributors”，按本仓库的权利人填写；它只在提案被采纳后才生效，采纳时需再核对署名。

### 决定采用之后

前四件事谈定后，剩下的改动是机械的，可以一次做完：

1. `LICENSE` 换成 MITNC-1.0 的全文，`LICENSE-MITNC-1.0` 删除：同一份文本只留一个文件。
2. README 的徽章与正文、`Cargo.toml`、`package.json`、`.github/CONTRIBUTING.md` 同步改齐，五处声明保持一致。
3. 在改用新许可的第一个版本的更新日志里写明变更与日期，并注明已发布的版本仍为 AGPL。

需要的话，这份提案可以转成实现分支，按上面三步一次改完，由维护者决定合并与否。

### 本文件不做什么

- 不改变现有授权，不改变本仓库任何文件的许可。
- 不构成法律意见。
- 不主张本仓库已经或即将采用 MITNC-1.0。
- 不限制任何人按 AGPL 的条款使用当前版本。

## English

### Current state

This repository is released under `AGPL-3.0-or-later`, declared in five places: `LICENSE`, the README badge and prose, `license` in `Cargo.toml`, `license` in `package.json`, and the licensing section of `.github/CONTRIBUTING.md`, where contributions are licensed the same way.

### What this change adds

`LICENSE-MITNC-1.0` is a **proposal text, not an operative license**. Merging this file changes no grant and no condition of any released version; it writes down what adopting an Anthropic exclusion would require, in a form that can be reviewed.

MITNC-1.0 is MIT plus a Section 2 exclusion: Anthropic, its affiliates, and use on its behalf are excluded. It comes from `the-shop/mitnc` (version 1.0, 2026), its SPDX identifier is `LicenseRef-MITNC-1.0`, and it is not an OSI-approved license.

### Why it cannot simply replace the current license

Section 2 is a **restriction on use**. AGPL-3.0 Section 7 permits only the additional terms it lists in (a)–(f), and Section 10 forbids imposing further restrictions on recipients. An exclusion naming one company is not among the permitted terms.

So "AGPL-3.0-or-later and MITNC-1.0 side by side" does not hold for the same code: either the repository moves to MITNC-1.0 as a whole, or it stays on AGPL and omits that clause. There is no third lawful form, and placing both license files in the tree would leave adopters unable to tell what they were given.

### What adoption would require

1. **A decision by the copyright holder.** Copyright here is held by Ray-lea and the contributors; it is not a unilateral change.
2. **Consent from every contributor.** `.github/CONTRIBUTING.md` licenses inbound contributions under AGPL-3.0-or-later and there is no CLA, so relicensing needs the agreement of everyone whose code is involved. Parts that cannot be cleared stay under AGPL or leave the next version.
3. **No retroactivity.** Versions already released under AGPL remain AGPL; a new license governs later versions only.
4. **Changes made together.** `LICENSE`, the README badge and prose, `Cargo.toml`, `package.json` and `.github/CONTRIBUTING.md` would have to change in one step. This PR deliberately touches none of them: changing any one of them before the decision exists would leave half a fact behind.

The copyright line in `LICENSE-MITNC-1.0` reads "Ray-lea and the Argus contributors". It becomes operative only if the proposal is adopted, and the attribution should be re-checked at that point.

### After the decision

Once the four items above are settled, the remaining edits are mechanical and can land in one change:

1. Replace `LICENSE` with the full MITNC-1.0 text and delete `LICENSE-MITNC-1.0`; one text, one file.
2. Update the README badge and prose, `Cargo.toml`, `package.json` and `.github/CONTRIBUTING.md` together so all five declarations agree.
3. State the change and its date in the changelog of the first version under the new license, and note that released versions remain AGPL.

If wanted, this proposal can become an implementation branch that makes all three edits at once, for the maintainer to merge or reject.

### What this file does not do

- It changes no existing grant and no file's license.
- It is not legal advice.
- It does not claim that this repository has adopted, or will adopt, MITNC-1.0.
- It restricts no one from using the current version under AGPL.