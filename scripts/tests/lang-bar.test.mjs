import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import test from "node:test";
import { H, MARK_END, MARK_START, ROW_SIZE, badgePath, langBadge, readmeBlock, readmeHref, readmes, states, themes } from "../lib/lang-bar.mjs";

// Text widths without a browser.
const measure = (text, font) => [...text].length * Number(/(\d+(?:\.\d+)?)px/.exec(font)[1]) * 0.6;
const esc = (text) => text.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");

test("language badges survive GitHub's SVG policy: no script and nothing loaded from elsewhere", () => {
  for (const { lang, name } of readmes)
    for (const state of states)
      for (const theme of themes) {
        const active = state === "active";
        const { svg, width, height } = langBadge({ lang, active, theme, measure });
        assert.ok(svg.startsWith('<svg xmlns="http://www.w3.org/2000/svg"'), `${lang} ${state} ${theme}`);
        assert.doesNotMatch(svg, /<script|<foreignObject|<image|javascript:/i);
        for (const [, value] of svg.matchAll(/\shref="([^"]*)"/g)) assert.match(value, /^#/, `${lang}: ${value}`);
        for (const [, value] of svg.matchAll(/url\(([^)]*)\)/g)) assert.match(value, /^#/, `${lang}: ${value}`);
        assert.ok(svg.includes(`<title>${esc(name)}</title>`), lang);
        assert.ok(svg.includes(`aria-label="${esc(name)}"`), lang);
        assert.equal(height, H);
        assert.match(svg, new RegExp(`width="${width}" height="${H}" viewBox="0 0 ${width} ${H}"`));
      }
});

test("tiles adapt to label width and keep active and inactive geometry distinct", () => {
  const short = langBadge({ lang: "ja", active: true, theme: "dark", measure });
  const long = langBadge({ lang: "pt-BR", active: true, theme: "dark", measure });
  assert.ok(long.width > short.width, `${long.width} ${short.width}`);
  for (const { svg, width } of [short, long]) {
    const [, x, length] = /<text x="([\d.]+)" y="[\d.]+"[^>]*textLength="([\d.]+)"/.exec(svg);
    assert.ok(Number(x) + Number(length) + 10 <= width, `${x} ${length} ${width}`);
    // Active tile carries the Fluent tile gradient, 3-dot column and 16 × 3 bottom indicator.
    assert.match(svg, /<linearGradient id="g"/);
    assert.match(svg, /width="16" height="3" rx="1\.5"/);
    assert.equal((svg.match(/<circle /g) || []).length, 3);
  }
  const idle = langBadge({ lang: "en", active: false, theme: "light", measure });
  assert.doesNotMatch(idle.svg, /<linearGradient/);
  assert.doesNotMatch(idle.svg, /width="16" height="3"/);
  assert.match(idle.svg, /<line x1="6" y1="30\.5"/);
  assert.equal((idle.svg.match(/<circle /g) || []).length, 3);
});

test("readmeBlock lays out two rows with valid relative links and no whitespace inside anchors", () => {
  assert.equal(ROW_SIZE, 5);
  assert.equal(readmeHref("README.md", "README.md"), "#argus");
  assert.equal(readmeHref("README.md", "readme/README.en.md"), "readme/README.en.md");
  assert.equal(readmeHref("readme/README.en.md", "README.md"), "../README.md");
  assert.equal(readmeHref("readme/README.en.md", "readme/README.ja.md"), "README.ja.md");
  assert.equal(readmeHref("readme/README.en.md", "readme/README.en.md"), "#argus");

  for (const { lang } of readmes) {
    const block = readmeBlock(lang);
    assert.ok(block.startsWith(MARK_START));
    assert.ok(block.endsWith(MARK_END));
    assert.equal((block.match(/<br>/g) || []).length, 1);
    assert.equal((block.match(/<a href=/g) || []).length, readmes.length);
    const links = [...block.matchAll(/<a href="([^"]+)">([\s\S]*?)<\/a>/g)];
    assert.equal(links.length, readmes.length, lang);
    assert.equal(links.filter(([, href]) => href === "#argus").length, 1, lang);
    for (const [, , body] of links) {
      assert.doesNotMatch(body, /\n/, "white space inside <a> is underlined on GitHub");
    }
  }
});

test("each README holds its current language switcher block and all generated badges exist", () => {
  for (const { lang, file, name } of readmes) {
    const text = readFileSync(file, "utf8").replace(/\r\n/g, "\n");
    assert.ok(text.includes(readmeBlock(lang)), `${file} is out of date: run node scripts/lang-bar.mjs`);
    for (const state of states)
      for (const theme of themes) {
        const path = badgePath(lang, state, theme);
        assert.ok(existsSync(path), path);
        assert.ok(readFileSync(path, "utf8").includes(`aria-label="${esc(name)}"`), `${path} is out of date: run node scripts/lang-bar.mjs`);
      }
  }
});
