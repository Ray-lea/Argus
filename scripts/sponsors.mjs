// Sponsor cards for the READMEs: reads sponsors/sponsors.json and the SVGs
// under sponsors/<id>/, writes 332x76 light and dark SVG cards to
// docs/images/sponsors/, and updates the block between the sponsor markers in
// every README. Uses headless Chrome/Edge to measure tagline pixel widths.
//   node scripts/sponsors.mjs
import { mkdir, readFile, rm, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { pathToFileURL } from "node:url";
import { t } from "./lib/console-language.mjs";
import {
  MARK_END,
  MARK_START,
  MAX_README_SPONSORS,
  cardLocaleFor,
  cardPath,
  readmeBlock,
  readmes,
  themes,
} from "./lib/sponsor-card.mjs";

const root = resolve(import.meta.dirname, "..");
const sponsorsDir = join(root, "sponsors");
const outDir = join(root, "docs/images/sponsors");

const sponsors = JSON.parse(await readFile(join(sponsorsDir, "sponsors.json"), "utf8"));
const shown = sponsors.slice(0, MAX_README_SPONSORS);

// Load each sponsor's light/dark SVGs up front.
const artById = new Map();
for (const s of shown) {
  const light = await readFile(join(sponsorsDir, s.id, "light.svg"), "utf8");
  const dark = await readFile(join(sponsorsDir, s.id, "dark.svg"), "utf8");
  artById.set(s.id, { light, dark });
}

// Determine which unique (sponsor, locale) pairs are actually referenced.
const needed = new Map();
for (const s of shown) {
  const locales = new Set(readmes.map((r) => cardLocaleFor(s, r.lang)));
  needed.set(s.id, [...locales]);
}

// Prepare README updates before writing anything to disk.
const ANCHOR = "https://upstar.dev/r/Ray-lea/Argus";
const edits = [];
for (const { lang, file } of readmes) {
  const path = join(root, file);
  const raw = await readFile(path, "utf8");
  const eol = raw.includes("\r\n") ? "\r\n" : "\n";
  const block = readmeBlock(lang, sponsors).replaceAll("\n", eol);

  let next;
  const startIdx = raw.indexOf(MARK_START);
  const endIdx = raw.indexOf(MARK_END);
  if (startIdx >= 0 && endIdx >= 0 && endIdx > startIdx) {
    next = raw.slice(0, startIdx) + block + raw.slice(endIdx + MARK_END.length);
  } else {
    // First-time insertion: place right after the Upstar badge line.
    const lines = raw.split(eol);
    const at = lines.findIndex((line) => line.includes(ANCHOR));
    if (at < 0) {
      throw Error(t(`${file} 中未找到 ${ANCHOR} 锚点行`, `${file} is missing anchor line ${ANCHOR}`));
    }
    lines.splice(at + 1, 0, "", block);
    next = lines.join(eol);
  }
  edits.push([path, next]);
}

// Render cards in headless Chrome/Edge so canvas font metrics match real browsers.
const { Browser } = await import(pathToFileURL(join(root, "website/scripts/browser.mjs")).href);
const browser = await Browser.launch();
let written = 0;
try {
  const page = await browser.newPage({ width: 400, height: 300, scheme: "light" });
  const dataUrl = (text) => "data:text/javascript;base64," + Buffer.from(text).toString("base64");
  const neighbour = await readFile(join(root, "scripts/lib/supporter-card.mjs"), "utf8");
  const source = (await readFile(join(root, "scripts/lib/sponsor-card.mjs"), "utf8")).replace(
    '"./supporter-card.mjs"',
    JSON.stringify(dataUrl(neighbour)),
  );
  await page.eval(`import(${JSON.stringify(dataUrl(source))}).then((mod) => {
    window.sponsorCardMod = mod;
    const ctx = document.createElement("canvas").getContext("2d");
    window.measure = (text, font) => { ctx.font = font; return ctx.measureText(text).width; };
    return true;
  })`);

  await rm(outDir, { recursive: true, force: true });
  if (shown.length) await mkdir(outDir, { recursive: true });

  for (const s of shown) {
    const art = artById.get(s.id);
    for (const locale of needed.get(s.id)) {
      for (const theme of themes) {
        const { svg } = await page.eval(
          (o) => window.sponsorCardMod.sponsorCard({ ...o, measure: window.measure }),
          { sponsor: s, locale, theme, svgMarkup: art[theme] },
        );
        await writeFile(join(root, cardPath(s.id, locale, theme)), svg);
        written++;
      }
    }
  }
} finally {
  await browser.close();
}

for (const [path, text] of edits) await writeFile(path, text);
console.log(
  t(
    `赞助商卡片：已生成 ${written} 个 SVG（${shown.length} 家赞助商），并更新 ${readmes.length} 份 README`,
    `sponsor cards: wrote ${written} SVGs (${shown.length} sponsors) and updated ${readmes.length} READMEs`,
  ),
);
