// The language switcher at the top of every README: writes active and inactive
// badges for each README language and GitHub theme to docs/images/languages/,
// and rewrites the language switcher block in every README. Runs the drawing in
// a headless Chrome or Edge, which measures the text with the fonts the badges
// name.
//   node scripts/lang-bar.mjs
import { mkdir, readFile, rm, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { pathToFileURL } from "node:url";
import { t } from "./lib/console-language.mjs";
import { MARK_END, MARK_START, badgePath, readmeBlock, readmes, states, themes } from "./lib/lang-bar.mjs";

const root = resolve(import.meta.dirname, "..");
const out = join(root, "docs/images/languages");

// Find the marker block in every README before writing anything. A README for
// a new language starts as a copy of an existing one, with the markers.
const edits = [];
for (const { lang, file } of readmes) {
  const path = join(root, file);
  const raw = await readFile(path, "utf8");
  const eol = raw.includes("\r\n") ? "\r\n" : "\n";
  const block = readmeBlock(lang).replace(/\n/g, eol);
  const start = raw.indexOf(MARK_START);
  const end = raw.indexOf(MARK_END);
  if (start < 0 || end < start) throw Error(t(`${file} 缺少语言导航的标记 ${MARK_START} 与 ${MARK_END}`, `${file} lacks the language navigation markers ${MARK_START} and ${MARK_END}`));
  edits.push([path, raw.slice(0, start) + block + raw.slice(end + MARK_END.length)]);
}

const { Browser } = await import(pathToFileURL(join(root, "website/scripts/browser.mjs")).href);
const browser = await Browser.launch();
try {
  const page = await browser.newPage({ width: 400, height: 300, scheme: "light" });
  // The module imports the README list from its neighbour, which a data: URL
  // cannot resolve: the neighbour goes in as a data: URL of its own.
  const dataUrl = (text) => "data:text/javascript;base64," + Buffer.from(text).toString("base64");
  const neighbour = await readFile(join(root, "scripts/lib/supporter-card.mjs"), "utf8");
  const source = (await readFile(join(root, "scripts/lib/lang-bar.mjs"), "utf8")).replace('"./supporter-card.mjs"', JSON.stringify(dataUrl(neighbour)));
  if (!source.includes("data:text/javascript")) throw Error("scripts/lib/lang-bar.mjs no longer imports ./supporter-card.mjs");
  await page.eval(`import(${JSON.stringify(dataUrl(source))}).then((bars) => {
    window.bars = bars;
    const context = document.createElement("canvas").getContext("2d");
    window.measure = (text, font) => { context.font = font; return context.measureText(text).width; };
    return true;
  })`);
  await rm(out, { recursive: true, force: true });
  await mkdir(out, { recursive: true });
  for (const { lang } of readmes)
    for (const state of states)
      for (const theme of themes) {
        const active = state === "active";
        const { svg } = await page.eval((o) => window.bars.langBadge({ ...o, measure: window.measure }), { lang, active, theme });
        await writeFile(join(root, badgePath(lang, state, theme)), svg);
      }
} finally {
  await browser.close();
}
for (const [path, text] of edits) await writeFile(path, text);
console.log(t(`语言导航：已为 ${readmes.length} 种 README 生成浅色与深色徽章并更新链接`, `language bar: light and dark badges written and links updated for ${readmes.length} READMEs`));
