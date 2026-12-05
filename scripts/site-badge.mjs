// The website link at the top of every README: writes one badge per README
// language to docs/images/website/. Runs the drawing in a headless Chrome or
// Edge, which measures the text with the fonts the badges name.
//   node scripts/site-badge.mjs
import { mkdir, readFile, rm, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { pathToFileURL } from "node:url";
import { t } from "./lib/console-language.mjs";
import { badgePath, readmes } from "./lib/site-badge.mjs";

const root = resolve(import.meta.dirname, "..");
const out = join(root, "docs/images/website");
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
  for (const { lang } of readmes) {
    const { svg } = await page.eval((lang) => window.badges.siteBadge({ lang, measure: window.measure }), lang);
    await writeFile(join(root, badgePath(lang)), svg);
  }
} finally {
  await browser.close();
}
console.log(t(`官网徽章：已为 ${readmes.length} 种 README 生成`, `site badge: written for ${readmes.length} READMEs`));
