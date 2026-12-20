import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import test from "node:test";
import {
  MARK_END,
  MARK_START,
  MAX_README_SPONSORS,
  TAGLINE_BUDGET,
  cardLocaleFor,
  fitLogo,
  parseSvg,
  readmeBlock,
  readmes,
  sponsorCard,
} from "../lib/sponsor-card.mjs";

const root = resolve(import.meta.dirname, "../..");
const fakeMeasure = (text) => [...text].reduce((sum, ch) => sum + (/[\u4e00-\u9fff]/.test(ch) ? 13 : 7), 0);

test("sponsors/ directory assets and manifest are valid", async () => {
  const list = JSON.parse(await readFile(join(root, "sponsors/sponsors.json"), "utf8"));
  assert.ok(Array.isArray(list) && list.length >= 1);
  for (const s of list) {
    assert.match(s.id, /^[a-z0-9-]+$/);
    assert.match(s.url, /^https:\/\//);
    assert.ok(s.tagline?.zh && s.tagline?.en);
    for (const variant of ["light", "dark", "mono"]) {
      const svg = await readFile(join(root, "sponsors", s.id, `${variant}.svg`), "utf8");
      const parsed = parseSvg(svg);
      assert.ok(parsed.width > 0 && parsed.height > 0);
    }
  }
});

test("cardLocaleFor uses zh for zh-CN and falls back to en for all other READMEs", () => {
  const s = { id: "x", tagline: { zh: "中文", en: "English" } };
  assert.equal(cardLocaleFor(s, "zh-CN"), "zh");
  for (const lang of ["zh-TW", "en", "de", "ja", "ko", "fr", "ru", "es", "tr", "uk", "pt-BR", "ar"]) {
    assert.equal(cardLocaleFor(s, lang), "en");
  }
});

test("fitLogo preserves aspect ratio within max bounds", () => {
  assert.deepEqual(fitLogo(308.22, 71.68), { w: 103.2, h: 24 });
  assert.deepEqual(fitLogo(1000, 100), { w: 160, h: 16 });
});

test("sponsorCard renders valid SVG and rejects overlong taglines", async () => {
  const list = JSON.parse(await readFile(join(root, "sponsors/sponsors.json"), "utf8"));
  const s = list[0];
  const darkSvg = await readFile(join(root, "sponsors", s.id, "dark.svg"), "utf8");
  const { svg } = sponsorCard({ sponsor: s, locale: "zh", theme: "dark", svgMarkup: darkSvg, measure: fakeMeasure });
  assert.match(svg, /^<svg xmlns="http:\/\/www\.w3\.org\/2000\/svg" width="332" height="84"/);
  assert.ok(svg.includes(s.tagline.zh));

  assert.throws(
    () =>
      sponsorCard({
        sponsor: { ...s, tagline: { zh: "超长".repeat(30), en: "too long" } },
        locale: "zh",
        theme: "dark",
        svgMarkup: darkSvg,
        measure: fakeMeasure,
      }),
    new RegExp(`${TAGLINE_BUDGET}px`),
  );
});

test("readmeBlock wraps two cards per row, caps at 4, and uses relative paths", () => {
  const many = Array.from({ length: 5 }, (_, i) => ({
    id: `s${i + 1}`,
    name: { zh: `S${i + 1}`, en: `S${i + 1}` },
    url: `https://example.com/${i + 1}`,
    tagline: { zh: "测试", en: "Test" },
  }));
  const zhBlock = readmeBlock("zh-CN", many);
  assert.ok(zhBlock.includes("docs/images/sponsors/s1-zh-light.svg"));
  assert.ok(zhBlock.includes("<br>"));
  assert.ok(!zhBlock.includes("s5-zh-light.svg"), `should cap at ${MAX_README_SPONSORS}`);

  const enBlock = readmeBlock("en", many);
  assert.ok(enBlock.includes("../docs/images/sponsors/s1-en-light.svg"));
});

test("every README contains the generated sponsors marker block", async () => {
  for (const { file } of readmes) {
    const text = await readFile(join(root, file), "utf8");
    assert.ok(text.includes(MARK_START), `${file} missing MARK_START`);
    assert.ok(text.includes(MARK_END), `${file} missing MARK_END`);
  }
});
