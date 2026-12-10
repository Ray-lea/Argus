import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import test from "node:test";
import { H, SAMPLES, badgePath, curve, readmeLink, readmes, siteBadge, themes } from "../lib/site-badge.mjs";

// Text widths without a browser.
const measure = (text, font) => [...text].length * Number(/(\d+(?:\.\d+)?)px/.exec(font)[1]) * 0.6;
const esc = (text) => text.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");
// The curve's cubic segments as [x1, y1, x2, y2, x, y].
const segments = (d) =>
  d
    .split("C")
    .slice(1)
    .map((s) => s.split(" ").map(Number));
const line = (svg) => /<path d="(M[^"]*)" fill="none"/.exec(svg)[1];

test("website badges survive GitHub's SVG policy: no script and nothing loaded from elsewhere", () => {
  for (const { lang, label } of readmes)
    for (const theme of themes) {
      const { svg, width, height } = siteBadge({ lang, theme, measure });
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
  const short = siteBadge({ lang: "ru", theme: "light", measure });
  const long = siteBadge({ lang: "ko", theme: "light", measure });
  assert.ok(long.width > short.width, `${long.width} ${short.width}`);
  for (const { svg, width } of [short, long]) {
    const [, x, length] = /<text x="([\d.]+)" y="21"[^>]*textLength="([\d.]+)"/.exec(svg);
    const arrow = Number(/<path transform="translate\(([\d.]+) 16\)"/.exec(svg)[1]);
    assert.ok(Number(x) + Number(length) + 12 <= arrow, `${x} ${length} ${arrow}`);
    assert.ok(arrow + 16 + 12 <= width, `${arrow} ${width}`);
  }
});

test("the moving curve starts over where it began: one period on, it is the same curve", () => {
  const period = SAMPLES.length;
  const { svg } = siteBadge({ lang: "en", theme: "dark", measure });
  const all = segments(line(svg));
  const shift = Number(/translateX\(-([\d.]+)px\)/.exec(svg)[1]);
  assert.match(svg, new RegExp(`animation:f ${period}s linear infinite`));
  // The window shows 16 segments; after the slide it shows the period's
  // second run, which must match the first, joints included.
  assert.equal(all.length, 16 + period);
  for (let k = 0; k < 16; k++) {
    const [a, b] = [all[k], all[k + period]];
    assert.deepEqual(
      b.map((v, i) => (i % 2 ? v : v - shift)),
      a,
      `segment ${k}`,
    );
  }
  // Monotone joins: no control point leaves the window, so nothing is clipped.
  for (const s of all) for (let i = 1; i < 6; i += 2) assert.ok(s[i] >= 8 && s[i] <= 40, `${s}`);
  assert.equal(curve(17).split("C").length - 1, 16);
});

test("a still badge holds one window of samples and no animation", () => {
  const { svg } = siteBadge({ lang: "en", theme: "light", measure, animate: false });
  const all = segments(line(svg));
  assert.equal(all.length, 16);
  assert.equal(all.at(-1)[4], 104);
  assert.doesNotMatch(svg, /@keyframes/);
});

test("each README links its own badges to the website, and the badges were written with the README's words", () => {
  for (const { lang, file, label } of readmes) {
    const text = readFileSync(file, "utf8");
    assert.ok(text.includes(readmeLink(lang) + "\n") || text.includes(readmeLink(lang) + "\r\n"), `${file} lacks ${readmeLink(lang)}`);
    for (const theme of themes) {
      const path = badgePath(lang, theme);
      assert.ok(existsSync(path), path);
      assert.match(readFileSync(path, "utf8"), new RegExp(`aria-label="${esc(label)}"`), `${path} is out of date: run node scripts/site-badge.mjs`);
    }
  }
});
