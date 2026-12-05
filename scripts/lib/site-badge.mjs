// The website link at the top of every README: a dark tile that grows the
// mark's dot graph sideways, with the README's label and the domain beside
// it. One standalone SVG per README language; the tile is the mark's own
// dark ground, so the same file sits on GitHub's light and dark pages.
// GitHub serves repository SVG files with "default-src 'none';
// style-src 'unsafe-inline'; sandbox": the graph moves through CSS inside
// the file, one column a second, as the application's charts take one
// sample a second, and holds still under prefers-reduced-motion.
//
// No DOM here: scripts/site-badge.mjs runs this module in a headless page,
// where `measure` comes from a canvas. Tests run it in Node.
import { readmes as supporterReadmes } from "./supporter-card.mjs";

export const H = 56;

// The README's own words, which are also its link's alt text.
const labels = {
  "zh-CN": "官网与在线体验",
  "zh-TW": "官網與線上體驗",
  en: "Website & Live Demo",
  es: "Sitio web y demo",
  de: "Website und Live-Demo",
  ja: "公式サイトとデモ",
  ko: "공식 웹 사이트 및 라이브 데모",
  fr: "Site web et démo",
  ru: "Сайт и демо",
};

// One entry per README, with the page of the website in its language.
export const readmes = supporterReadmes.map(({ lang, file, cjk }) => ({
  lang,
  file,
  cjk,
  label: labels[lang],
  href: lang === "zh-CN" ? "https://argustask.com/" : `https://argustask.com/${lang}/`,
}));

export const DOMAIN = "argustask.com";
export const badgePath = (lang) => `docs/images/website/${lang}.svg`;

// The Markdown of the link in the README at `file` (the translations live in readme/).
export function readmeLink(lang) {
  const { label, href, file } = readmes.find((r) => r.lang === lang);
  const up = "../".repeat(file.split("/").length - 1);
  return `[![${label}](${up}${badgePath(lang)})](${href})`;
}

const esc = (text) => String(text).replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]);
const n = (v) => Math.round(v * 100) / 100;
const dot = (x, y, r) => `M${n(x - r)} ${n(y)}a${r} ${r} 0 1 0 ${n(2 * r)} 0a${r} ${r} 0 1 0 ${n(-2 * r)} 0`;

// The graph: the mark's dots at a 7 px pitch, 14 columns of 5. Column
// heights repeat every 16 samples; the first frame ends on the mark's own
// six columns, so a still badge reads as the mark drawn out.
const PITCH = 7,
  R = 2.45,
  COLUMNS = 14,
  ROWS = 5;
export const SAMPLES = [2, 3, 2, 1, 2, 5, 3, 2, 1, 2, 1, 3, 2, 4, 3, 2];
const GX = 17,
  CY = 9.4,
  GY = CY + 8.5;

/**
 * The badge for one README language. `measure(text, cssFont)` gives the text
 * width in pixels; the tile grows with the wider of the two lines.
 */
export function siteBadge({ lang, measure, animate = true }) {
  const copy = readmes.find((r) => r.lang === lang);
  const font = `'Segoe UI Variable Text','Segoe UI',system-ui,-apple-system,BlinkMacSystemFont,${copy.cjk},sans-serif`;
  const labelW = n(measure(copy.label, `600 15px ${font}`)),
    domainW = n(measure(DOMAIN, `400 12.5px ${font}`));
  const tx = 141,
    ax = n(tx + Math.max(labelW, domainW) + 16),
    W = Math.ceil(ax + 16 + 18);

  let dim = "",
    lit = "";
  for (let c = 0; c < COLUMNS; c++) for (let r = 0; r < ROWS; r++) dim += dot(GX + c * PITCH, GY + r * PITCH, R);
  // Two runs of the samples: the strip slides one column a second and jumps
  // back after sixteen, where the second run lines up with the first.
  const span = animate ? COLUMNS + SAMPLES.length : COLUMNS;
  for (let c = 0; c < span; c++) {
    const h = SAMPLES[c % SAMPLES.length];
    for (let r = ROWS - h; r < ROWS; r++) lit += dot(GX + c * PITCH, GY + r * PITCH, R);
  }
  // The newest column carries the accent, as in the mark. The clips cut
  // halfway between columns, so a column sliding out leaves no sliver.
  const start = GX - PITCH / 2,
    edge = n(GX + (COLUMNS - 1.5) * PITCH);
  const shift = SAMPLES.length * PITCH;

  const style =
    `.t{font-family:${font}}` +
    (animate ? `.s{animation:s ${SAMPLES.length}s steps(${SAMPLES.length}) infinite}@keyframes s{to{transform:translateX(-${shift}px)}}` : "") +
    "@media (prefers-reduced-motion:reduce){*{animation:none!important}}";
  const strip = (fill) => `<g class="s"><use href="#l" fill="${fill}"/></g>`;
  const svg =
    `<svg xmlns="http://www.w3.org/2000/svg" width="${W}" height="${H}" viewBox="0 0 ${W} ${H}" role="img" aria-label="${esc(copy.label)}"><title>${esc(copy.label)}</title><style>${style}</style>` +
    `<defs><linearGradient id="g" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#2d3137"/><stop offset="1" stop-color="#16181d"/></linearGradient><path id="l" d="${lit}"/>` +
    `<clipPath id="o"><rect x="${start}" y="0" width="${n(edge - start)}" height="${H}"/></clipPath><clipPath id="a"><rect x="${edge}" y="0" width="${PITCH}" height="${H}"/></clipPath></defs>` +
    `<rect width="${W}" height="${H}" rx="12" fill="url(#g)"/>` +
    `<rect x=".5" y=".5" width="${W - 1}" height="${H - 1}" rx="11.5" fill="none" stroke="#fff" stroke-opacity=".12"/>` +
    // The window controls above the graph; the first carries the accent.
    `<path d="${dot(GX, CY, 1.65)}" fill="#4cc2ff"/><path d="${dot(GX + 5.2, CY, 1.65) + dot(GX + 10.4, CY, 1.65)}" fill="#cfd1d5" fill-opacity=".7"/>` +
    `<path d="${dim}" fill="#cfd1d5" fill-opacity=".13"/>` +
    `<g clip-path="url(#o)">${strip("#cfd1d5")}</g><g clip-path="url(#a)">${strip("#4cc2ff")}</g>` +
    `<path d="M126.5 13v30" stroke="#fff" stroke-opacity=".1"/>` +
    // textLength holds each line to its measured width where a viewer's
    // fallback font runs wider, so the label never meets the arrow.
    `<text x="${tx}" y="24" class="t" font-size="15" font-weight="600" fill="#f1f2f6" textLength="${labelW}" lengthAdjust="spacing">${esc(copy.label)}</text>` +
    `<text x="${tx}" y="43" class="t" font-size="12.5" fill="#4cc2ff" textLength="${domainW}" lengthAdjust="spacing">${DOMAIN}</text>` +
    `<path transform="translate(${ax} 20)" d="M5 11 11 5M6 5h5v5" fill="none" stroke="#cfd1d5" stroke-opacity=".7" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/>` +
    `</svg>`;
  return { svg, width: W, height: H };
}
