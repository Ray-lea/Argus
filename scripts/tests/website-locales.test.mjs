import assert from "node:assert/strict";
import test from "node:test";
import { readFile } from "node:fs/promises";
import { choiceKeys, dateLocale, languages, textDirection, localized, languageOfPath, notesLanguage, offeredLanguage, offerMark, offerMarkKey, offers, preferredLanguage } from "../../website/src/lib/languages.ts";
import { translateValue } from "../../website/src/lib/translate.ts";
import { renderPrivacy } from "../../website/scripts/content.mjs";
import { labelTables, translateHtml } from "../../website/scripts/translate-html.mjs";
import { prepareReplicaCatalogs } from "../../website/scripts/locales.mjs";
import { textErrors } from "../lib/locale-validation.mjs";

test("website routes round-trip and missing release notes fall back to a source language", () => {
  for (const { id, name } of languages) {
    assert.equal(languageOfPath(localized(id, "/download/")), id);
    assert.ok(name.length > 2 && !/^[A-Z]{2,3}$/.test(name));
    assert.equal(notesLanguage(id), ["zh", "zh-TW"].includes(id) ? "zh" : "en");
  }
  assert.equal(languageOfPath("/docs/dev/"), "zh");
});
test("the demo's system choice follows the first supported browser language", () => {
  assert.equal(preferredLanguage(["it-IT", "de-AT", "en-US"]), "de");
  assert.equal(preferredLanguage(["zh-Hant-CN"]), "zh-TW");
  assert.equal(preferredLanguage(["zh-Hans-TW"]), "zh");
  assert.equal(preferredLanguage(["zh-HK"]), "zh-TW");
  assert.equal(preferredLanguage(["zh-CN-x-hant"]), "zh");
  assert.equal(preferredLanguage(["ja-JP"]), "ja");
  assert.equal(preferredLanguage(["ko-KR"]), "ko");
  assert.equal(preferredLanguage(["tr-TR"]), "tr");
  assert.equal(preferredLanguage(["ar-EG"]), "ar");
  assert.equal(preferredLanguage(["ar_AE"]), "ar");
  assert.equal(preferredLanguage(["ar"]), "ar");
  assert.equal(preferredLanguage(["pt-BR"]), "en");
});
test("Arabic pages read right to left and date in the Gregorian calendar", () => {
  assert.equal(textDirection("ar"), "rtl");
  assert.equal(textDirection("en"), "ltr");
  assert.match(new Date(Date.UTC(2026, 11, 13)).toLocaleDateString(dateLocale("ar"), { year: "numeric" }), /2026/);
});
test("a page offers the visitor's language until one is chosen or the offer is closed", () => {
  assert.equal(offeredLanguage("zh", null, null, ["en-US", "zh-CN"]), "en");
  assert.equal(offeredLanguage("zh", null, null, ["zh-CN", "en-US"]), null);
  assert.equal(offeredLanguage("zh-TW", null, null, ["zh-CN"]), "zh");
  assert.equal(offeredLanguage("zh", null, null, []), null);
  // A choice outranks the browser; an unknown stored value does not count as one.
  assert.equal(offeredLanguage("en", "ja", null, ["en-US"]), "ja");
  assert.equal(offeredLanguage("ja", "ja", null, ["en-US"]), null);
  assert.equal(offeredLanguage("zh", "xx", null, ["de-DE"]), "de");
  // A closed offer is not made again; another language still is.
  assert.equal(offeredLanguage("zh", null, "en", ["en-US"]), null);
  assert.equal(offeredLanguage("zh", "fr", "en", ["en-US"]), "fr");
  for (const { id } of languages) assert.ok(Object.values(offers[id]).every(text => text.trim()), id);
});
test("the mark made before the first frame names the language the page will offer", () => {
  const browsers = [[], ["en-US", "zh-CN"], ["zh-CN", "en-US"], ["zh-Hant-CN"], ["zh-Hans-TW"], ["zh-HK"], ["zh-CN-x-hant"], ["it-IT", "de-AT", "en-US"], ["pt-BR"], [" Ko_kr "]];
  for (const { id: page } of languages)
    for (const chosen of [null, "ja", "xx", "zh-TW", "en"])
      for (const dismissed of [null, "en", "zh-TW"])
        for (const tags of browsers) {
          const dataset = {};
          const localStorage = { getItem: key => ({ [choiceKeys.chosen]: chosen, [choiceKeys.dismissed]: dismissed })[key] ?? null };
          new Function("localStorage", "navigator", "document", offerMark(page))(localStorage, { languages: tags }, { documentElement: { dataset } });
          assert.equal(dataset[offerMarkKey] ?? null, offeredLanguage(page, chosen, dismissed, tags), JSON.stringify({ page, chosen, dismissed, tags }));
        }
});
test("page copy translates nested values and formatter results without changing links", () => {
  const source = { label: "Ready", rows: ["Ready", "/en/download/"], show: value => `Count: ${value}` };
  const translated = translateValue({ Ready: "完成", "Count: {number}": "數量：{number}" }, source);
  assert.equal(translated.label, "完成");
  assert.deepEqual(translated.rows, ["完成", "/en/download/"]);
  assert.equal(translated.show(21), "數量：21");
  assert.equal(source.label, "Ready");
});
test("a sentence pattern wins over a shorter pattern it also matches", () => {
  const messages = { "{a}, {b}": "{a}، {b}", "{recent} commits in the last {days} days, {total} in all.": "{days}: {recent} / {total}" };
  assert.equal(translateValue(messages, "1,132 commits in the last 35 days, 1,783 in all."), "35: 1,132 / 1,783");
  assert.equal(translateValue(messages, "Disk, Memory"), "Disk، Memory");
});
test("policy translations retain URLs and literal code while escaping translated HTML", () => {
  const html = '<p>Read <a href="/docs/?mode=1">the guide</a> and <code>--hidden</code>.</p>';
  const translated = translateHtml(html, { "the guide": "指南", "Read {link0} and {code0}.": "<script> {code0} 與 {link0}", "--hidden": "must stay literal" });
  assert.ok(translated.includes('href="/docs/?mode=1"'));
  assert.ok(translated.includes("<code>--hidden</code>"));
  assert.ok(translated.includes("&lt;script&gt;"));
  assert.ok(!translated.includes("must stay literal"));
  assert.throws(() => translateHtml(html, { "the guide": "指南", "Read {link0} and {code0}.": "{link0}" }), /placeholders/);
});
test("narrow policy tables retain the translated column labels", () => {
  const result = labelTables('<table><thead><tr><th>功能</th><th>控制方式</th></tr></thead><tbody><tr><td>更新</td><td><a href="/docs/">說明</a></td></tr></tbody></table>');
  assert.ok(result.includes('data-label="功能"'));
  assert.ok(result.includes('data-label="控制方式"'));
  assert.ok(result.includes('<a href="/docs/">說明</a>'));
});
test("every translated privacy page covers the current English policy", async () => {
  const policy = await readFile(new URL("../../PRIVACY.md", import.meta.url), "utf8");
  const html = renderPrivacy(policy, "English");
  for (const { id } of languages.filter(item => !["zh", "en"].includes(item.id))) {
    const catalog = JSON.parse(await readFile(new URL(`../../website/src/locales/${id}.json`, import.meta.url), "utf8"));
    assert.doesNotThrow(() => translateHtml(html, catalog), id);
  }
});
test("all site catalogs have matching keys, placeholders and protected identifiers", async () => {
  let expected;
  for (const { id } of languages.filter(item => !["zh", "en"].includes(item.id))) {
    const catalog = JSON.parse(await readFile(new URL(`../../website/src/locales/${id}.json`, import.meta.url), "utf8"));
    expected ??= Object.keys(catalog).sort();
    assert.deepEqual(Object.keys(catalog).sort(), expected, id);
    const holes = value => [...new Set([...value.matchAll(/\{(\w+)\}/g)].map(match => match[1]))].sort();
    for (const [source, value] of Object.entries(catalog)) {
      assert.deepEqual(holes(value), holes(source), `${id}: ${source}`);
      assert.deepEqual(textErrors(source, value), [], `${id}: ${source}`);
    }
  }
});
test("demo dictionaries cover each language without untranslated fallbacks", async () => {
  const result = await prepareReplicaCatalogs();
  assert.deepEqual(result.missing, []);
  const base = result.dictionaries.en;
  for (const { id } of languages.filter(item => item.id !== "zh")) {
    assert.deepEqual(Object.keys(result.dictionaries[id].exact).sort(), Object.keys(base.exact).sort());
    assert.deepEqual(result.dictionaries[id].patterns.map(row => row[0]), base.patterns.map(row => row[0]));
  }
  // The history page joins dates, times and spans and names months as the application does.
  for (const { id, tag } of languages) {
    const format = JSON.parse(await readFile(new URL(`../../locales/${tag}/format.json`, import.meta.url), "utf8"));
    assert.deepEqual(result.dictionaries[id].joins, { dateTime: format.dateTime, "range.times": format.range.times, "range.dates": format.range.dates }, id);
    assert.deepEqual(result.dictionaries[id].months, format.monthNames.split(/\s+/), id);
  }
});
