// The website link at the top of every README: writes one badge per README
// language and GitHub theme to docs/images/website/, and rewrites the link in
// every README. Runs the drawing in a headless Chrome or Edge, which measures
// the text with the fonts the badges name.
//   node scripts/site-badge.mjs
import { mkdir, readFile, rm, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { pathToFileURL } from "node:url";
import { t } from "./lib/console-language.mjs";
import { LINK_MARK, badgePath, readmeLink, readmes, themes } from "./lib/site-badge.mjs";

const root = resolve(import.meta.dirname, "..");
const out = join(root, "docs/images/website");

// Each README holds the link on one line of its own; find them all before
// writing anything.
const edits = [];
for (const { lang, file } of readmes) {
  const path = join(root, file);
  const lines = (await readFile(path, "utf8")).split("\n");
  const at = lines.flatMap((line, i) => (line.includes(LINK_MARK) ? [i] : []));
  if (at.length !== 1) throw Error(t(`${file} 中有 ${at.length} 行指向 ${LINK_MARK}，应为 1 行`, `${file} has ${at.length} lines pointing at ${LINK_MARK}, expected 1`));
  lines[at[0]] = readmeLink(lang) + (lines[at[0]].endsWith("\r") ? "\r" : "");
  edits.push([path, lines.join("\n")]);
}

const { Browser } = await import(pathToFileURL(join(root, "website/scripts/browser.mjs")).href);
const browser = await Browser.launch();
try {
  const page = await browser.newPage({ width: 400, height: 300, scheme: "light" });
  // The module imports the README list from its neighbour, which a data: URL
  // cannot resolve: the neighbour goes in as a data: URL of its own.
  const dataUrl = (text) => "data:text/javascript;base64," + Buffer.from(text).toString("base64");
  const neighbour = await readFile(join(root, "scripts/lib/supporter-card.mjs"), "utf8");
  const source = (await readFile(join(root, "scripts/lib/site-badge.mjs"), "utf8")).replace('"./supporter-card.mjs"', JSON.stringify(dataUrl(neighbour)));
  if (!source.includes("data:text/javascript")) throw Error("scripts/lib/site-badge.mjs no longer imports ./supporter-card.mjs");
  await page.eval(`import(${JSON.stringify(dataUrl(source))}).then((badges) => {
    window.badges = badges;
    const context = document.createElement("canvas").getContext("2d");
    window.measure = (text, font) => { context.font = font; return context.measureText(text).width; };
    return true;
  })`);
  await rm(out, { recursive: true, force: true });
  await mkdir(out, { recursive: true });
  for (const { lang } of readmes)
    for (const theme of themes) {
      const { svg } = await page.eval((o) => window.badges.siteBadge({ ...o, measure: window.measure }), { lang, theme });
      await writeFile(join(root, badgePath(lang, theme)), svg);
    }
} finally {
  await browser.close();
}
for (const [path, text] of edits) await writeFile(path, text);
console.log(t(`官网徽章：已为 ${readmes.length} 种 README 生成深色与浅色徽章并更新链接`, `site badge: light and dark badges written and links updated for ${readmes.length} READMEs`));
