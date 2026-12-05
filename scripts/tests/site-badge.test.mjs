import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import test from "node:test";
import { H, SAMPLES, badgePath, readmeLink, readmes, siteBadge } from "../lib/site-badge.mjs";

// Text widths without a browser.
const measure = (text, font) => [...text].length * Number(/(\d+(?:\.\d+)?)px/.exec(font)[1]) * 0.6;
const esc = (text) => text.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");

test("website badges survive GitHub's SVG policy: no script and nothing loaded from elsewhere", () => {
  for (const { lang, label } of readmes) {
    const { svg, width, height } = siteBadge({ lang, measure });
    assert.ok(svg.startsWith('<svg xmlns="http://www.w3.org/2000/svg"'), lang);
    assert.doesNotMatch(svg, /<script|<foreignObject|<image|javascript:/i);
    for (const [, value] of svg.matchAll(/\shref="([^"]*)"/g)) assert.match(value, /^#/, `${lang}: ${value}`);
    for (const [, value] of svg.matchAll(/url\(([^)]*)\)/g)) assert.match(value, /^#/, `${lang}: ${value}`);
    assert.match(svg, new RegExp(`<title>${esc(label)}</title>`), lang);
    assert.match(svg, /@media \(prefers-reduced-motion:reduce\)/);
    assert.equal(height, H);
    assert.match(svg, new RegExp(`width="${width}" height="${H}" viewBox="0 0 ${width} ${H}"`));
  }
});

test("the tile grows with its label, and the label keeps clear of the arrow", () => {
  const short = siteBadge({ lang: "ru", measure });
  const long = siteBadge({ lang: "ko", measure });
  assert.ok(long.width > short.width, `${long.width} ${short.width}`);
  for (const { svg, width } of [short, long]) {
    const [, x, length] = /<text x="([\d.]+)" y="24"[^>]*textLength="([\d.]+)"/.exec(svg);
    const arrow = Number(/<path transform="translate\(([\d.]+) 20\)"/.exec(svg)[1]);
    assert.ok(Number(x) + Number(length) + 12 <= arrow, `${x} ${length} ${arrow}`);
    assert.ok(arrow + 16 + 12 <= width, `${arrow} ${width}`);
  }
});

test("a still badge shows the mark's own six columns at the newest end", () => {
  assert.deepEqual(SAMPLES.slice(8, 14), [1, 2, 1, 3, 2, 4]);
  // Still, the strip holds one frame; moving, it carries a second run of the
  // samples so the jump back after the last step is invisible.
  const dots = (svg) => /<path id="l" d="([^"]*)"/.exec(svg)[1].split("M").length - 1;
  const total = (columns) => Array.from({ length: columns }, (_, c) => SAMPLES[c % SAMPLES.length]).reduce((a, b) => a + b, 0);
  assert.equal(dots(siteBadge({ lang: "en", measure, animate: false }).svg), total(14));
  assert.equal(dots(siteBadge({ lang: "en", measure }).svg), total(14 + SAMPLES.length));
  assert.match(siteBadge({ lang: "en", measure }).svg, new RegExp(`steps\\(${SAMPLES.length}\\)`));
  assert.doesNotMatch(siteBadge({ lang: "en", measure, animate: false }).svg, /@keyframes/);
});

test("each README links its own badge to the website, and the badge was written with the README's words", () => {
  for (const { lang, file, label } of readmes) {
    const text = readFileSync(file, "utf8");
    assert.ok(text.includes(readmeLink(lang) + "\n") || text.includes(readmeLink(lang) + "\r\n"), `${file} lacks ${readmeLink(lang)}`);
    assert.ok(existsSync(badgePath(lang)), badgePath(lang));
    assert.match(readFileSync(badgePath(lang), "utf8"), new RegExp(`aria-label="${esc(label)}"`), `${badgePath(lang)} is out of date: run node scripts/site-badge.mjs`);
  }
});
