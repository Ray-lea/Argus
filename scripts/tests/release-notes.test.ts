// Changelog entries as scripts/release.mjs reads them (scripts/lib/release-notes.ts):
// entries in the format release.mjs writes and in hand-written ones.

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import {
  FULL_NOTES_LABEL,
  FULL_IN_MANIFEST,
  SITE_PATHS,
  changelogEntries,
  changelogUrl,
  fitting,
  fullWhereRoom,
  notesIn,
  outline,
  strayHeadings,
  summarized,
  summary,
  untranslatedLines,
  withTranslation,
} from "../lib/release-notes.ts";

test("the manifest keeps as many releases as their summaries allow, and the newest in full where they fit", () => {
  const render = (releases: string[]) => releases.join("|");
  const full = ["A".repeat(6), "B".repeat(20), "C".repeat(3)];
  const brief = ["a", "b", "c"];
  // All three summaries fit in 12 bytes; the first and the last also in full,
  // the second only as its summary.
  assert.deepEqual(fullWhereRoom(full, brief, render, 12), {
    text: "AAAAAA|b|CCC",
    kept: 3,
    releases: ["AAAAAA", "b", "CCC"],
    inFull: [true, false, true],
  });
  // In full, no release would give room for an older one: the summaries keep it.
  assert.equal(fullWhereRoom(full, brief, render, 5)?.text, "a|b|c");
  assert.equal(fullWhereRoom(full, brief, render, 3)?.kept, 2);
  assert.equal(fullWhereRoom(full, brief, render, 0), null);
});

test("a summary keeps the introduction and the sections a reader must not miss", () => {
  const notes = "> Withdrawn.\n\nAdds a thing.\n\n### Fixes\n\n- A fix.\n\n### Upgrade notes\n\n- Read first.\n\n### Other\n\n- More.";
  assert.equal(summary(notes), "> Withdrawn.\n\nAdds a thing.");
  assert.equal(summary(notes, ["upgrade NOTES"]), "> Withdrawn.\n\nAdds a thing.\n\n### Upgrade notes\n\n- Read first.");
  assert.equal(summary("### Fixes\n\n- A fix."), "");
  assert.equal(summarized("de-DE", "### Fixes\n\n- A fix.", "1.2.3", "https://github.com/o/r"), null);
  assert.equal(
    summarized("pt-BR", "Adds a thing.\n\n### Fixes\n\n- A fix.", "1.2.3", "https://github.com/o/r"),
    "Adds a thing.\n\nNotas completas da versão: [argustask.com](https://argustask.com/en/changelog/#v1.2.3) · " +
      "[GitHub](https://github.com/o/r/releases/tag/v1.2.3)",
  );
});

test("each summarized language has its label, and site paths follow the website's editions", () => {
  const languages = JSON.parse(readFileSync(new URL("../../resources/changelog.json", import.meta.url), "utf8")).languages;
  for (const { locale } of languages)
    if (!FULL_IN_MANIFEST.includes(locale)) assert(FULL_NOTES_LABEL[locale], `${locale} has no label`);
  const site = readFileSync(new URL("../../website/src/lib/languages.ts", import.meta.url), "utf8");
  const editions = [...site.matchAll(/\{ id: "([^"]+)", tag: "([^"]+)"/g)].map(([, id, tag]) => [tag, id === "zh" ? "" : `/${id}`]);
  assert(editions.length > 5);
  assert.deepEqual(Object.fromEntries(editions), SITE_PATHS);
  assert.equal(changelogUrl("he-IL", "1.0.0"), "https://argustask.com/en/changelog/#v1.0.0");
  assert.equal(changelogUrl("zh-CN", "1.0.0"), "https://argustask.com/changelog/#v1.0.0");
});

test("notes in a language fall back as the app shows them", () => {
  const release = { version: "1.0.0", date: "2026-01-01", notes: "源", translations: { "en-US": "en", "de-DE": "de", "ja-JP": " " } };
  assert.equal(notesIn("de-DE", release), "de");
  assert.equal(notesIn("ja-JP", release), "en");
  assert.equal(notesIn("zh-TW", release), "源");
  assert.equal(notesIn("fr-FR", { ...release, translations: {} }), "源");
});

test("the oldest releases go first until the text fits", () => {
  const render = (kept: string[]) => kept.join("");
  assert.deepEqual(fitting(["aa", "bb", "cc"], render, 4), { text: "aabb", kept: 2 });
  assert.deepEqual(fitting(["aa", "bb"], render, 10), { text: "aabb", kept: 2 });
  assert.equal(fitting(["aaaa"], render, 3), null);
  // Bytes, not characters.
  assert.equal(fitting(["ää"], render, 3), null);
});

test("changelog entries split at their headings", () => {
  const changelog = [
    "# 更新日志",
    "",
    "Intro with a [link](https://example.org).",
    "",
    "## [0.2.0](https://github.com/o/r/compare/v0.1.0...v0.2.0) - 2026-10-20",
    "",
    "### 修复",
    "",
    "- Fixed",
    "",
    "## 0.1.0 - 2026-10-16",
    "",
    "First.",
    "",
  ].join("\r\n");
  const entries = changelogEntries(changelog);
  assert.deepEqual(
    entries.map((e) => [e.version, e.date]),
    [
      ["0.2.0", "2026-10-20"],
      ["0.1.0", "2026-10-16"],
    ],
  );
  assert.equal(entries[0].notes, "### 修复\n\n- Fixed");
  assert.equal(entries[1].notes, "First.");
  assert.deepEqual(strayHeadings(changelog), []);
});

// scripts/release.mjs reads changelog/<locale>.md with these functions and refuses stray
// headings before the tag is pushed.
test("a reworded entry heading is no entry and is reported", () => {
  const link = "## [0.2.0](https://github.com/o/r/compare/v0.1.0...v0.2.0)";
  const changelog = (heading: string) =>
    [
      "# 更新日志",
      "",
      heading,
      "",
      "### 修复",
      "",
      "- Fixed",
      "",
      "## 0.1.0 - 2026-10-16",
      "",
      "First.",
    ].join("\n");
  const versions = (heading: string) => changelogEntries(changelog(heading)).map((e) => e.version);
  // Spelled out: Biome writes escapes as the characters themselves.
  const nbsp = String.fromCodePoint(0xa0);
  const ideographicSpace = String.fromCodePoint(0x3000);

  for (const heading of [`${link} - 2026-10-20`, `${link} - 2026-10-20 \t`, "## 0.2.0 - 2026-10-20"]) {
    assert.deepEqual(versions(heading), ["0.2.0", "0.1.0"], heading);
    assert.deepEqual(strayHeadings(changelog(heading)), [], heading);
  }
  for (const heading of [
    `${link} - 2026-10-20（预览）`,
    `${link} - 2026/10/20`,
    `${link} – 2026-10-20`,
    `${link} - 2026-10-20${nbsp}`,
    `${link} - 2026-10-20${ideographicSpace}`,
    ` ${link} - 2026-10-20`,
  ]) {
    assert.deepEqual(versions(heading), ["0.1.0"], heading);
    assert.deepEqual(strayHeadings(changelog(heading)), [{ line: 3, text: heading }], heading);
  }
  // A heading of another version: release.mjs finds no entry for 0.2.0.
  assert.deepEqual(versions("## [v0.2.0](link) - 2026-10-20"), ["v0.2.0", "0.1.0"]);
});

test("an unfinished comparison link cannot swallow the next release", () => {
  const broken = "## [0.2.0](compare - 2026-10-20";
  const previous = "## [0.1.0](https://github.com/o/r/releases/tag/v0.1.0) - 2026-10-16";
  const changelog = [broken, "", "Draft.", "", previous, "", "First."].join("\r\n");

  assert.deepEqual(changelogEntries(changelog), [{ version: "0.1.0", date: "2026-10-16", notes: "First." }]);
  assert.deepEqual(strayHeadings(changelog), [{ line: 1, text: broken }]);
});

test("a second-level heading inside an entry is reported", () => {
  const changelog = "## 0.2.0 - 2026-10-20\r\n\r\n## 亮点\r\n\r\n- One\r\n\r\n### 修复\r\n\r\n##\r\n";
  // Part of the entry, but no different from a reworded entry heading, so
  // release.mjs asks for `###`.
  assert.equal(changelogEntries(changelog)[0].notes, "## 亮点\n\n- One\n\n### 修复\n\n##");
  assert.deepEqual(strayHeadings(changelog), [
    { line: 3, text: "## 亮点" },
    { line: 9, text: "##" },
  ]);
  assert.deepEqual(strayHeadings("# 更新日志\n### 修复\n##亮点\n    ## code"), []);
});

test("an entry takes the translation of the same version", () => {
  const zh = changelogEntries(
    [
      "# 更新日志",
      "",
      "## [1.1.0](x) - 2026-10-21",
      "",
      "### 修复",
      "",
      "- 一处修复",
      "",
      "## 1.0.0 - 2026-10-01",
      "",
      "首个版本。",
    ].join("\n"),
  );
  const en = changelogEntries(
    ["# Changelog", "", "## [1.1.0](x) - 2026-10-21", "", "### Fixes", "", "- A fix"].join("\n"),
  );
  const english = "### Fixes\n\n- A fix";
  const [latest, first] = withTranslation(zh, "en-US", en);
  assert.deepEqual(latest.translations, { "en-US": english });
  assert.equal(first.translations, undefined);
});

test("a translation keeps the sections and items of its source", () => {
  const source = "引言。\n\n### 新功能\n\n- **甲**：一\n- 乙\n  续行\n\n### 修复\n\n* 丙";
  const merged = "Intro.\n\n### Features\n\n- **A**: one, and B\n\n### Fixes\n\n* C";
  assert.deepEqual(outline(source), [0, 2, 1]);
  assert.deepEqual(outline(merged), [0, 1, 1]);
  assert.deepEqual(outline("- 无小节的条目"), [1]);
});

test("untranslated lines are what is left of the Simplified Chinese source", () => {
  const draft = "### Fixes\n\n- 修复进程列表的显示问题。";
  assert.deepEqual(untranslatedLines("en-US", draft), ["- 修复进程列表的显示问题。"]);
  assert.deepEqual(untranslatedLines("de-DE", "- Behoben（Ｘ）"), ["- Behoben（Ｘ）"]);
  // Chinese anchors of the documentation pages the entries link to.
  assert.deepEqual(untranslatedLines("fr-FR", "- [Guide](docs/guide/README.md#历史)"), []);
  // Han characters are the language itself in Traditional Chinese and Japanese.
  assert.deepEqual(untranslatedLines("zh-TW", "- 修正處理程序清單的顯示問題。"), []);
  assert.deepEqual(untranslatedLines("ja-JP", "- プロセス一覧の表示を修正しました。"), []);
  assert.deepEqual(untranslatedLines("zh-TW", draft), ["- 修复进程列表的显示问题。"]);
  assert.deepEqual(untranslatedLines("ja-JP", "- 版本变更示例。"), ["- 版本变更示例。"]);
});
