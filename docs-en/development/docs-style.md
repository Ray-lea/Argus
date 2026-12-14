# Documentation Style Guide

This page defines the taxonomy, page structure, prose style, formatting conventions, and linting workflow for repository documentation. It applies to all pages under `docs/` as well as public-facing Markdown files in the repository root and `.github/`. The official English documentation under `docs-en/` mirrors `docs/` one-to-one, follows the same structure, component, and linking conventions, and is synced before releases. Read this page before editing or adding documentation, and run `pnpm docs:lint` before committing.

This guide draws from Diátaxis, the Google Developer Documentation Style Guide, the Microsoft Writing Style Guide, Chinese Technical Documentation Style Guide, Chinese Copywriting Guidelines, and ASD-STE100 (see [References](#references)). Where those sources disagree with this project, project conventions take precedence: source documentation is written in Simplified Chinese and rendered on both GitHub and the [website](website.md).

## Scope and Audience

Different files serve different audiences and should not mix content across roles.

| File | Audience | Content |
| --- | --- | --- |
| `README.md` and other language editions in `readme/` | First-time visitors | Overview, features, system requirements, build entry point, documentation links |
| `docs/start/` | New users | What Argus is, quickstart, installation and updates, comparison with other tools |
| `docs/guide/` | Argus users | UI, workflows, settings, and metric definitions |
| `docs/development/` | Contributors and maintainers | Development environment, commands, builds, testing, releases |
| `docs/architecture/`, `docs/design/` | Contributors | Module responsibilities, data flow, design trade-offs and evidence |
| `AGENTS.md` (root and subdirectories) | AI agents | Agent-specific rules and operational notes |
| `changelog/` | Users | Per-release changes; see [Changelog Content](release.md#changelog-content) |

`docs/` is strictly for human readers. Rules governing AI agent behavior—such as approval requirements, reply checklists, and agent tool usage—belong in the relevant `AGENTS.md`. Human-facing explanations must not live only in `AGENTS.md`.

## Documentation Types

Documentation follows the four Diátaxis types, each answering a distinct reader need.

| Type | Reader need | Style |
| --- | --- | --- |
| Tutorial | Learning by doing for the first time | One complete path with a visible result at every step |
| How-to guide | Completing a specific task | Goal-oriented title with ordered steps |
| Reference | Looking up accurate facts | Organized by product structure using tables and lists |
| Explanation | Understanding reasons and design | Background, mechanisms, trade-offs, and evidence |

To classify a section, ask two questions: is the reader acting or understanding, and are they learning or working? Acting while learning is a tutorial; acting while working is a how-to guide; understanding while working is a reference; understanding while learning is an explanation.

Each page should have one primary type, and each section should stick to a single type. Move explanatory digressions out of reference pages into explanation sections or pages; in step-by-step procedures, keep only the one sentence of context needed to act and link out for deeper explanation.

`docs/README.md` is the index for all documentation; each subdirectory's `README.md` serves as that section's entry page and overview. Primary types by directory:

- `start/`: Tutorials and explanations. The quickstart is the repository's only tutorial, taking the reader from installation to their first task; the other pages introduce Argus, installation, and comparisons with other tools.
- `guide/`: Reference and how-to guides organized by UI page; explanations of metric definitions and data sources get dedicated pages.
- `development/`: How-to guides and reference organized by task, with commands and variables listed in tables.
- `architecture/`: Explanations organized by module, covering responsibilities, data flow, and boundaries.
- `design/`: Explanations covering design decisions, measured evidence, and rejected alternatives.

Do not create pages or empty sections just to fill all four types. Adjust structure as content grows, and add a tutorial only when there is a genuine end-to-end onboarding path.

## Page Structure

Every page begins with a level-1 heading (`#`) followed immediately by an introductory paragraph. The intro summarizes the page's scope and audience in one or two sentences (within 150 Chinese characters in source docs); the website uses it for page summaries and search snippets. Do not place tables, lists, or alerts before the intro.

Heading rules:

- One level-1 heading per page. Sections start at level 2 (`##`), increment without skipping levels, and go no deeper than level 4 (`####`).
- How-to headings use action phrases (for example, "Export the Current Page to CSV"); reference and explanation headings use noun phrases (for example, "Memory Metric Definitions").
- No trailing punctuation, no numbering, no links, and no bold or code formatting wrapping the entire heading. Child headings do not repeat the parent heading's name. Numbered step headings are an exception; see [Steps](#steps).
- At least two sibling headings at the same level; never create a lone subsection. Always place introductory prose between a parent heading and its first child heading.
- No duplicate headings within a single page. When renaming or moving a heading linked from other files, update all links; headings targeted by published external links (changelogs, READMEs) must keep their original names.

Page filenames use lowercase English words joined with hyphens, such as `hardware-data.md`.

Each section covers one topic. When paragraphs, lists, tables, and code blocks under one heading exceed 8 blocks in total, split into subsections by topic.

Do not add lists of links to sibling pages in the same section (such as "Other pages in this section" or "Next steps"): the website sidebar and GitHub directory view already show the hierarchy. Inline cross-references to specific content remain normal (for example, `For permission scopes, see [Permissions](settings/permissions.md)`).

### Subpages

When a page exceeds roughly 15,000 Chinese characters, split it into subpages by topic:

1. Place subpages in a directory sharing the original page's name (for example, subpages of `settings.md` live in `settings/`).
2. Keep the original page as the overview entry point at the same URL.
3. Retain headings referenced by other files on the original page with a one- or two-sentence summary linking to the new location.
4. In `docs/README.md`, indent subpages by two spaces under the parent page.

### Documentation Index and Sidebar

The website generates its sidebar from `docs/README.md` in three levels—sections, pages, and subpages:

- **Sections**: Each level-2 heading defines a sidebar section (for example, "Getting Started", "User Guide").
- **Pages**: Bullet entries under a section, rendered in index order.
- **Subpages**: Entries indented under a page. The parent page becomes an expandable folder whose title links to the parent page itself.

When adding, moving, or splitting pages, update affected links in `docs/README.md` and all language READMEs (root `README.md` and `readme/`). Register sidebar icons for new pages in `pageIcons` in `website/scripts/content.mjs`.

## Paragraphs and Sentences

Each paragraph covers a single topic: the first sentence states the main point, and following sentences add evidence, conditions, or exceptions. Separate paragraphs with a blank line and do not indent the first line.

In Chinese source docs, keep paragraphs within 150 characters (hard limit 250) and at most 6 sentences. Split longer prose into multiple paragraphs, turn parallel items into a list, or turn attribute comparisons into a table.

Sentence rules:

- State one idea per sentence. In Chinese source docs, keep explanatory sentences within 50 characters and procedural steps within 35 characters.
- Use active voice and declarative mood to state conclusions, facts, and actions directly. Avoid double negatives and unnecessary passive constructions.
- Keep pronoun references unambiguous; repeat the noun when a pronoun could refer to more than one antecedent.
- Place conditions before actions: state "When..." or "After..." before the action to take.
- Avoid redundant qualifiers and "not X, but Y" phrasing. State conditions affecting actions, safety, or data interpretation once, right next to the relevant content.

## Tone and Wording

Documentation uses formal, written language. Avoid the following in Chinese source docs:

- Second-person ("你", "您") and first-person ("我们") pronouns; refer to the reader as "用户" or omit the subject.
- Colloquialisms and vague expressions (such as "搞定", "挺", "其实", "基本上", "几乎瞬间", "连不上"); use precise formal equivalents.
- Unverifiable adjectives (such as "very fast" or "very stable"); use measured numbers with conditions instead.

Keep terminology consistent with UI strings: Chinese UI names follow `locales/zh-CN`, English UI names follow `locales/en-US`, and fixed abbreviations, units, and common UI terms follow the [Internationalization Glossary](i18n.md#glossary). Use one term per concept across the entire repository.

Record machine specs, build profile, and refresh interval alongside measured numbers. When new evidence overturns an older conclusion, update the prose directly instead of leaving outdated claims behind. Do not write acceptance checklists, per-run test logs, or "pending verification" notes in docs; keep raw measurement artifacts in build output directories.

## Lists

Use lists for two or more parallel items, ideally up to 7 items; group longer lists or convert them to a table:

- Unordered lists (`-`) for items without sequence.
- Ordered lists (`1.`, `2.`, `3.`) for procedural steps or ordered/prioritized items.

Introduce every list with a lead-in sentence ending in a colon. Keep list items parallel in structure (all noun phrases or all complete sentences). End complete sentences with periods; omit trailing punctuation on short phrases.

Each item covers one point (in Chinese source docs, ideally within 100 characters, hard limit 200). Nest lists at most two levels deep; promote long nested items to subheadings.

For name-and-description pairs, use definition-list style with the term in bold followed by a colon (full-width colon in Chinese, standard colon in English):

```markdown
- **Health**: Status, remaining life, temperature, and available spare space.
- **Device info**: Model, firmware version, serial number, and capacity.
```

Procedural step rules:

- One action per step, starting with an imperative verb; closely related short actions in the same location may share a step. State the location before the action (for example, `In **Settings → Updates**, click **Check for updates**`).
- State the goal before the action, and state the result in the next sentence of the same step or after the list.
- Place prerequisites before the list. Prefix optional steps with "Optional:". Split procedures longer than 9 steps into phases.
- Write a single-step procedure as a paragraph instead of a list.

## Tables

Use tables to compare or look up multiple items sharing the same attributes—at least 3 rows and ideally 2–5 columns. For only two items or single-attribute items, use paragraphs or a list.

Introduce every table with a sentence stating what it shows. Put the item name in the first column and use short nouns for headers.

Keep cells to a phrase or a single sentence (in Chinese source docs, ideally within 40 characters, hard limit 80). Never put lists, multiple paragraphs, code blocks, or `<br>` line breaks inside table cells. If an item needs a longer explanation, put a summary in the cell, add a paragraph or subsection after the table, and link to it from the cell.

Never leave table cells empty; write "None" (or "无" in Chinese) when no value applies. Do not insert tables between numbered procedural steps.

## Alerts

Place tips, warnings, and destructive-action risks in alerts rather than burying them in parentheticals. Alerts use GitHub syntax and render as titled callouts on the website:

```markdown
> [!CAUTION]
> Do not set `ARGUS_DISPOSABLE_MACHINE=1` on a development machine: install and uninstall tests will modify that machine.
```

The five alert types in ascending order of severity:

| Syntax | Website title | Purpose |
| --- | --- | --- |
| `[!NOTE]` | Note | Supplemental information worth noticing even when skimming |
| `[!TIP]` | Tip | Optional, faster, or more effective approaches |
| `[!IMPORTANT]` | Important | Mandatory prerequisites or critical constraints |
| `[!WARNING]` | Warning | Conditions requiring immediate attention to avoid issues |
| `[!CAUTION]` | Caution | Actions that delete data, alter the system, introduce security risks, or cannot be undone |

Alert rules:

- Place an alert before the step or paragraph it governs, and keep it to at most 3 sentences: state what to do or avoid first, then explain why.
- Use alerts sparingly: keep normal content in prose, aiming for at most one alert per section. Never put primary content inside an alert.
- `[!NOTE]` provides information only, never action instructions.
- Never place two alerts consecutively, never nest alerts, and never put headings inside alerts.
- Do not use plain blockquotes. Paraphrase quoted material in prose and link to the source.

## Page Components

The following four constructs render as Fumadocs components on the website while remaining standard readable Markdown on GitHub:

| Component | Syntax | Website | GitHub |
| --- | --- | --- | --- |
| Steps | Sibling headings written `## 1. Title`, `## 2. Title` | Numbered steps connected by a line | Numbered headings |
| Command tabs | Adjacent fenced code blocks with `tab="Name"` | Single tabbed code block | Sequential code blocks |
| Collapsible blocks | `<details>` and `<summary>` | Expandable accordion item | Native disclosure widget |
| Screenshots | `<picture>` containing dark `<source>` and light `<img>` | Displays image matching site theme | Displays image matching GitHub theme |

### Steps

Use step headings for multi-step procedures where each step contains paragraphs, lists, or code blocks (such as the quickstart). Number sibling headings sequentially starting at 1, followed by a period and a space:

```markdown
## 1. Download and Install

## 2. Complete the Welcome Guide
```

The step sequence ends at the first unnumbered heading at the same level. If each step is a single sentence, use an ordered list instead.

### Command Tabs

Use command tabs when the same operation differs by environment (such as PowerShell vs. cmd, or x64 vs. ARM64). Place code blocks adjacent to each other with `tab` after the language identifier:

````markdown
```powershell tab="PowerShell"
$env:ARGUS_LOCALE = "zh-CN"
```

```bat tab="cmd"
set ARGUS_LOCALE=zh-CN
```
````

Name each tab after its environment, using at most 4 tabs per group. State the environment choices in the sentence before the blocks (for example, "Run the corresponding command in PowerShell or cmd") so GitHub readers know to run only one. Distinct related commands stay in a single code block.

### Collapsible Blocks

Use collapsible blocks for FAQs and supplemental material most readers do not need to expand (such as long field lists). Put a one-line question or title in `<summary>`, with a blank line separating the content from the opening and closing tags:

```markdown
<details>
<summary>Why is CPU temperature not shown?</summary>

CPU temperature prefers the processor's internal sensors, which require enabling **Kernel sensors**.

</details>
```

Collapsible block rules:

- Never hide essential instructions or risk warnings inside a collapsible block; keep them in prose or alerts.
- Do not place headings inside collapsible blocks or nest collapsible blocks.
- In Chinese docs, avoid placing a Chinese character immediately before an inline link inside `<details>` so AutoCorrect spacing stays consistent.
- Adjacent collapsible blocks merge into a single group on the website.

### Screenshots

Provide light and dark variants for UI screenshots. User-guide screenshots live in `docs/images/guide/` and are generated by `node scripts/guide-shots.mjs`; full-window overviews reuse README previews (`docs/images/screenshot-*.png`). Surround `<picture>` with blank lines, specify the dark image in `<source>`, and specify the light image and alt text in `<img>` using paths relative to the current page:

```html
<picture>
<source media="(prefers-color-scheme: dark)" srcset="../images/guide/history-dark.png">
<img src="../images/guide/history-light.png" alt="History page: CPU usage and CPU temperature charts above the process table listing recent processes">
</picture>
```

Screenshot rules:

- Include one or two screenshots per page at the start of the section introducing that UI.
- Alt text names the page and its main visible content without saying "screenshot" or "image".
- Screenshots show fixture data only, never real machine data.

## Formatting Semantics

Each Markdown format represents a single category of content across the repository:

| Content | Format | Example |
| --- | --- | --- |
| Commands, filenames, paths, config keys, environment variables, CLI flags, registry paths, code identifiers, process image names, literal input values | Inline code | `pnpm docs:lint`, `resources/app.json`, `explorer.exe` |
| UI elements: pages, buttons, menus, tabs, settings, options, dialogs, column headers | Bold | Click **Run new task** |
| UI paths | Bold, separated by ` → ` | **Settings → Permissions → Privileged service** |
| Text displayed in the UI: statuses, prompts, notifications, error messages | Quotation marks | Status bar shows "Updates paused" |
| Definition-list terms | Bold followed by colon | **Health**: Status and remaining life |
| Keys and key combinations | Plain text, joined with `+` without spaces | Ctrl+Shift+Esc |
| Placeholders in commands | Angle brackets inside code | `node scripts/ui-shots.mjs <tag> <steps-file>` |

Formatting constraints:

- Use bold only for UI elements and definition-list terms, never for emphasis. Rewrite the sentence or use an alert when emphasis is needed.
- Never use italics, and never use inline code for emphasis.
- Write full UI path hierarchies inside a single bold span.
- Strip trailing colons and ellipses from UI labels when referencing them (for example, "Run new task..." becomes **Run new task**). Omit words like "button" or "menu" unless needed for clarity.
- In Chinese docs, do not add spaces between bold markers and adjacent Chinese characters (for example, `在**关于**页单击**复制诊断信息**`), while adding spaces outside bold markers wrapping English or numbers per mixed-script spacing rules (for example, `选择 **Check**，再运行`).
- If bold text begins or ends with punctuation directly adjacent to Chinese characters, GitHub and the website fail to parse it as bold; reword so spaces, punctuation, or sentence boundaries sit outside the markers.

## Chinese-English Typography

Mixed Chinese-English typography in source docs follows Chinese Copywriting Guidelines:

- Add one space between Chinese characters and Latin letters or digits (for example, "使用 Windows 11 的 Mica 背景").
- Add a space between numbers and units (for example, "8 px", "100 KB/s"), except `%` and `°` ("15%", "90°").
- Do not add spaces between full-width punctuation and Latin letters or digits.
- Use full-width punctuation in Chinese prose, and half-width punctuation inside full English sentences, code, and proper nouns.
- Join numeric ranges with an en dash "–" (for example, "150–320 px"), and group integers above 4 digits with commas (for example, "10,000").
- Use Chinese quotation marks `“”` (and `‘’` for nested quotes), not corner brackets.
- Do not double punctuation; write Chinese ellipses as `……` and do not pair them with `等`.
- Use official capitalization for proper nouns (GitHub, PowerShell, NVMe, Windows) and avoid non-standard abbreviations.

## Code Blocks and Commands

Always tag fenced code blocks with a language: `powershell` or `bat` for Windows commands, `bash` for Bash-only commands, `text` for output or plain text, and the file format (`json`, `jsonc`, `toml`, etc.) for configs.

Command block rules:

- One command per line with no shell prompt.
- Add comments at the end of a line or on the line above when explaining purpose.
- Use angle brackets for placeholders and explain their values before or after the block.
- Keep read-only commands and commands that modify the machine in separate blocks, and place an alert before commands that modify the machine.

## Links and Images

Link to repository pages with relative `.md` paths and section anchors (for example, `[Updates](settings.md#updates)`). Use `https://` for external links.

Use the target page or section title as link text—never generic phrases like "here", "click here", "link", or "more". When linking to the same target multiple times in one paragraph, link only the first mention.

Store images in `docs/images/` with descriptive alt text. Theme-aware screenshot pairs end in `-light` and `-dark`; see [Screenshots](#screenshots).

## Keeping Docs in Sync with Code

When code behavior changes—shortcuts, settings, defaults, module responsibilities, or IPC commands—update the corresponding Chinese docs in the same commit. Keep only the most common highlights in the root README's feature list and shortcut table, with full details in `docs/`.

## Linting Tools

`pnpm docs:lint` checks Markdown structure, automatable rules from this guide, Chinese-English typography, and internal repository links; pass file paths to check only those files. For `docs-en/`, it checks Markdown structure, headings, alerts, UI paths, and links, skipping Chinese-only length, wording, and AutoCorrect rules. `pnpm check`, `pnpm verify`, and pull request CI all run it.

| Check | Tool | Coverage |
| --- | --- | --- |
| Markdown structure | markdownlint-cli2 | Heading hierarchy, list markers, code block languages, blank lines, table formatting |
| Length and formatting semantics | Custom repo rules | Paragraph, sentence, list-item, and cell lengths, alert syntax, bold and UI paths |
| Wording | Custom repo rules | Second-person pronouns, colloquialisms, and agent-only instructions |
| Links | Custom repo rules | Existence of internal files and anchors, including external files linking into `docs/` |
| Chinese-English typography | AutoCorrect | Spacing, full-width vs. half-width punctuation, proper noun casing |
| External links | lychee | Nightly verification of external URLs |

`pnpm docs:lint --fix` auto-fixes issues supported by markdownlint and AutoCorrect; fix remaining issues per the reported diagnostics. Rule configs live in `.markdownlint-cli2.jsonc`, `.autocorrectrc`, and `lychee.toml`, with custom rules in `scripts/lib/docs-lint/`. AutoCorrect has no ARM64 build and is skipped on ARM64 machines.

When an exception is genuinely needed, disable the specific rule with a comment explaining why. For paragraphs, lists, and headings, disable only the next line:

```markdown
<!-- markdownlint-disable-next-line argus-sentence-length -- Quoted text cannot be split -->
```

For tables, wrap the entire table with paired disable/enable comments—comments between table rows break table parsing:

```markdown
<!-- markdownlint-disable argus-table-cell-length -- Full definition of raw values -->
| Property | Definition |
| --- | --- |
<!-- markdownlint-enable argus-table-cell-length -->
```

## Trade-offs

Where reference guides conflict or include English-only rules, this project adopts the following choices:

| Topic | Reference guide practice | Project choice |
| --- | --- | --- |
| Person | Google and Microsoft use second person and conversational tone | Omit subject or use "用户" instead of "你" / "您" in Chinese docs |
| Quotation marks | Chinese Copywriting Guidelines recommends corner brackets | Use `“”` to match UI strings and Chinese Technical Documentation Style Guide |
| UI paths | Google bolds the whole path with `>`; Microsoft uses `>` without bold | Bold the whole path with ` → ` between levels |
| Keys | Google uses `<kbd>`; Microsoft bolds keys in procedures | Plain text with no extra formatting |
| Callouts | Google defines four types; Microsoft Learn and GitHub define five | Use GitHub's five alert types |
| Sentence length | ASD-STE100 limits English word count (20 words for steps, 25 for explanations) | Limit Chinese character count: ideally ≤ 35 for steps, ≤ 50 for explanations, lint cap 120 |
| Doc architecture | Chinese Technical Documentation Style Guide splits into beginner and advanced | Classify by reader need using Diátaxis |

ASD-STE100 rules on approved vocabulary, noun-cluster length, and banning semicolons are specific to English and do not apply to Chinese; this project adopts its principles of one instruction per step, condition before action, one topic per paragraph, one term per concept, and directive-first warnings.

## References

- [Diátaxis](https://diataxis.fr/): Four documentation types and the [compass](https://diataxis.fr/compass/) for choosing among them.
- [Google Developer Documentation Style Guide](https://developers.google.com/style): [Text formatting](https://developers.google.com/style/text-formatting), lists, tables, procedures, and callouts.
- [Microsoft Writing Style Guide](https://learn.microsoft.com/style-guide/welcome/): Formatting UI elements and keys, procedures, and scannable content.
- [Microsoft Learn alert syntax](https://learn.microsoft.com/contribute/content/markdown-reference): Usage and frequency recommendations for the five alert types.
- [Chinese Technical Documentation Style Guide](https://github.com/ruanyf/document-style-guide): Headings, paragraphs, sentences, numbers, and punctuation.
- [Chinese Copywriting Guidelines](https://github.com/sparanoid/chinese-copywriting-guidelines): Mixed Chinese-English spacing, punctuation, and proper nouns.
- [ASD-STE100 Simplified Technical English](https://www.asd-ste100.org/): One instruction per step, condition first, active voice, and warning phrasing.
- [GitHub alert syntax](https://docs.github.com/get-started/writing-on-github/getting-started-with-writing-and-formatting-on-github/basic-writing-and-formatting-syntax#alerts): Alert authoring and rendering.
