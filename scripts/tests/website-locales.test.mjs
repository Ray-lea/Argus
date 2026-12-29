import assert from "node:assert/strict";
import test from "node:test";
import { readFile } from "node:fs/promises";
import { choiceKeys, languages, languageEntry, localized, languageOfPath, notesLanguage, offeredLanguage, offerMark, offerMarkKey, offers, preferredLanguage } from "../../website/src/lib/languages.ts";
import { translateValue } from "../../website/src/lib/translate.ts";
import { releaseNotes, renderPrivacy } from "../../website/scripts/content.mjs";
import { isHighlight, releaseKinds } from "../../website/src/lib/release-kinds.ts";
import { labelTables, translateHtml } from "../../website/scripts/translate-html.mjs";
import { prepareReplicaCatalogs } from "../../website/scripts/locales.mjs";
import { textErrors } from "../lib/locale-validation.mjs";

test("the website recognises and counts device support across all changelog languages", async () => {
  const { languages, sections } = JSON.parse(await readFile(new URL("../../resources/changelog.json", import.meta.url), "utf8"));
  for (const { locale } of languages) {
    const body = releaseKinds.map((kind) => `### ${sections[kind][locale][0]}\n\n- Item\n`).join("\n");
    const [note] = releaseNotes(`## [1.0.0] - 2026-01-10\n\n${body}`, "v1.0.0");
    assert.deepEqual(note.groups.map((g) => g.kind), releaseKinds, locale);
    assert.deepEqual(note.groups.filter(isHighlight).map((g) => g.kind), ["feature", "device", "fix", "performance"], locale);
  }
});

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
  assert.equal(preferredLanguage(["pt-BR"]), "en");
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
// Execute the same two head scripts as the unprefixed root layout.
function arrive(storage, { path = "/", tags = ["ja-JP"], type = "navigate", referrer = "", prerendering = false } = {}) {
  const href = new URL(path, "https://argustask.com");
  const redirects = [];
  const root = { dataset: {}, hidden: false };
  const window = {};
  window.top = window;
  const boot = new Function("localStorage", "navigator", "document", "window", "performance", "location",
    offerMark("zh") + ";" + languageEntry);
  boot(storage, { languages: tags }, { documentElement: root, referrer, prerendering }, window,
    { getEntriesByType: () => [{ type }] }, {
      origin: href.origin, pathname: href.pathname, search: href.search, hash: href.hash,
      replace: value => redirects.push(value),
    });
  assert.equal(root.hidden, redirects.length === 1);
  assert(redirects.length <= 1);
  return redirects[0] ?? null;
}
function preferences() {
  const data = new Map();
  return { getItem: key => data.get(key) ?? null, setItem: (key, value) => data.set(key, value) };
}
test("browser matching runs once and preserves the route, search and hash", () => {
  for (const { id, tag } of languages) {
    for (const path of ["/", "/download/", "/changelog/", "/privacy/", "/security/"]) {
      const storage = preferences();
      const address = path + "?from=link&v=a%20b#faq";
      assert.equal(arrive(storage, { path: address, tags: ["it", tag] }), id === "zh" ? null : localized(id, address));
      assert.equal(storage.getItem(choiceKeys.chosen), null);
      assert.equal(storage.getItem(choiceKeys.detected), "1");
      assert.equal(arrive(storage, { tags: ["de-DE"] }), null);
    }
  }
  assert.equal(arrive(preferences(), { tags: ["zh-HK"] }), "/zh-TW/");
});
test("manual choices win, including Chinese on the bare home page", () => {
  for (const alreadyMatched of [false, true]) {
    const storage = preferences();
    if (alreadyMatched) assert.equal(arrive(storage), "/ja/");
    storage.setItem(choiceKeys.chosen, "zh");
    assert.equal(arrive(storage), null);
    assert.equal(arrive(storage, { path: "/download/" }), null);
    storage.setItem(choiceKeys.chosen, "fr");
    assert.equal(arrive(storage, { path: "/?a=1#demo" }), "/fr/?a=1#demo");
    assert.equal(arrive(storage, { path: "/download/" }), null);
    assert.equal(arrive(storage, { referrer: "https://argustask.com/en/" }), null);
    assert.equal(arrive(storage, { type: "back_forward" }), null);
    assert.equal(storage.getItem(choiceKeys.chosen), "fr");
  }
  const declined = preferences();
  declined.setItem(choiceKeys.dismissed, "ja");
  assert.equal(arrive(declined), null);
});
test("explicit links, internal navigation, reloads and unusable storage never trigger detection", () => {
  const storage = preferences();
  for (const options of [
    { path: "/de/" }, { path: "/en/download/" }, { path: "/docs/" }, { path: "/docs/dev/" },
    { path: "/missing/" }, { path: "/index.md" }, { tags: [] },
    { type: "reload" }, { type: "back_forward" }, { prerendering: true },
    { referrer: "https://argustask.com/download/" },
  ]) {
    assert.equal(arrive(storage, options), null);
    assert.equal(storage.getItem(choiceKeys.detected), null);
  }
  assert.equal(arrive(storage, { referrer: "https://github.com/Ray-lea/Argus" }), "/ja/");
  const denied = () => { throw Error("storage disabled"); };
  assert.equal(arrive({ getItem: denied, setItem: denied }), null);
  assert.equal(arrive({ ...preferences(), setItem: denied }), null);
  assert.equal(arrive({ ...preferences(), setItem() {} }), null);
});
test("page copy translates nested values and formatter results without changing links", () => {
  const source = { label: "Ready", rows: ["Ready", "/en/download/"], show: value => `Count: ${value}` };
  const translated = translateValue({ Ready: "完成", "Count: {number}": "數量：{number}" }, source);
  assert.equal(translated.label, "完成");
  assert.deepEqual(translated.rows, ["完成", "/en/download/"]);
  assert.equal(translated.show(21), "數量：21");
  assert.equal(source.label, "Ready");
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
