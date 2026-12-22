// The website link at the top of every README: a small chart window drawn as
// the Performance page draws its charts (a 6 × 4 grid, a frame and a curve in
// the series colour, a fill fading downwards), whose CPU curve flows left,
// with the README's label and the domain beside it. One standalone SVG per
// README language and GitHub theme; the README picks one with <picture>.
// GitHub serves repository SVG files with "default-src 'none';
// style-src 'unsafe-inline'; sandbox": the curve moves through CSS inside
// the file and holds still under prefers-reduced-motion.
//
// No DOM here: scripts/site-badge.mjs runs this module in a headless page,
// where `measure` comes from a canvas. Tests run it in Node.
import { readmes as supporterReadmes } from "./supporter-card.mjs";

export const H = 48;
export const themes = ["light", "dark"];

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
  tr: "Web sitesi ve canlı demo",
  "pt-BR": "Site e demonstração",
  uk: "Офіційний сайт та інтерактивна демонстрація",
  ar: "الموقع الرسمي والتجربة المباشرة",
  fa: "وب‌سایت و نمایش زنده",
};

// Languages without a dedicated website edition fall back to the English site.
const siteFolder = (lang) => (lang === "zh-CN" ? "" : ["pt-BR", "ar", "fa"].includes(lang) ? "en/" : `${lang}/`);

// One entry per README, with the page of the website in its language.
export const readmes = supporterReadmes.map(({ lang, file, cjk }) => ({
  lang,
  file,
  cjk,
  label: labels[lang],
  href: `https://argustask.com/${siteFolder(lang)}`,
}));

export const DOMAIN = "argustask.com";
export const badgePath = (lang, theme) => `docs/images/website/${lang}-${theme}.svg`;
// Marks the README line that holds the link, so the script can rewrite it.
export const LINK_MARK = "docs/images/website/";

const esc = (text) => String(text).replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]);
const n = (v) => Math.round(v * 100) / 100;

// The link in the README at `file` (the translations live in readme/). One
// line: white space inside a link is underlined as link text on GitHub.
export function readmeLink(lang) {
  const { label, href, file } = readmes.find((r) => r.lang === lang);
  const up = "../".repeat(file.split("/").length - 1);
  return `<a href="${href}"><picture><source media="(prefers-color-scheme: dark)" srcset="${up}${badgePath(lang, "dark")}"><img src="${up}${badgePath(lang, "light")}" alt="${esc(label)}"></picture></a>`;
}

// GitHub's own surfaces round the window; the window and curve take the
// application's colours for each theme (resources/theme.json).
const palettes = {
  light: { surface: "#f6f8fa", border: "#d1d9e0", window: "#ffffff", cpu: "#0a8bbd", ink: "#1f2328", accent: "#0067c0", muted: "#59636e" },
  dark: { surface: "#151b23", border: "#3d444d", window: "#1a212b", cpu: "#46cff4", ink: "#f0f6fc", accent: "#4cc2ff", muted: "#9198a1" },
};

// CPU utilisation in percent, one sample a second. The run repeats, and its
// last sample leads back into its first.
export const SAMPLES = [24, 27, 25, 31, 42, 57, 66, 54, 41, 34, 30, 33, 29, 26, 23, 27, 36, 48, 45, 37, 31, 28, 30, 26];
// The window: 96 × 32 at 8 px from the top, bottom and left, so its 4 px
// corners sit concentric with the badge's 12 px ones; samples 6 px apart.
const WX = 8,
  WY = 8,
  WW = 96,
  WH = 32,
  STEP = 6;

// Monotone cubic interpolation (Fritsch–Carlson), as the application joins
// adjacent readings (website/src/components/replica/curve-math.ts).
export function tangents(ys) {
  const d = ys.slice(1).map((y, i) => y - ys[i]);
  const m = ys.map((_, i) => (i === 0 ? d[0] : i === ys.length - 1 ? d[d.length - 1] : d[i - 1] * d[i] <= 0 ? 0 : (d[i - 1] + d[i]) / 2));
  for (let i = 0; i < d.length; i++) {
    if (d[i] === 0) {
      m[i] = m[i + 1] = 0;
      continue;
    }
    const a = m[i] / d[i],
      b = m[i + 1] / d[i],
      s = a * a + b * b;
    if (s > 9) {
      const t = 3 / Math.sqrt(s);
      m[i] = t * a * d[i];
      m[i + 1] = t * b * d[i];
    }
  }
  return m;
}

// The curve from sample 0 over `count` samples, in the badge's coordinates.
// Its tangents come from a run padded by a period on each side, so the curve
// one period on is the same curve, joint included.
export function curve(count) {
  const P = SAMPLES.length;
  const ys = [];
  for (let i = -P; i < count + P; i++) ys.push(WY + WH - (SAMPLES[((i % P) + P) % P] * WH) / 100);
  const m = tangents(ys);
  let d = `M${WX} ${n(ys[P])}`;
  for (let k = 0; k < count - 1; k++) {
    const i = P + k,
      x = WX + k * STEP;
    d += `C${n(x + STEP / 3)} ${n(ys[i] + m[i] / 3)} ${n(x + (2 * STEP) / 3)} ${n(ys[i + 1] - m[i + 1] / 3)} ${x + STEP} ${n(ys[i + 1])}`;
  }
  return d;
}

/**
 * The badge for one README language and GitHub theme. `measure(text,
 * cssFont)` gives the text width in pixels; the badge grows with the wider
 * of the two lines.
 */
export function siteBadge({ lang, theme, measure, animate = true }) {
  const copy = readmes.find((r) => r.lang === lang);
  const c = palettes[theme];
  const font = `'Segoe UI Variable Text','Segoe UI',system-ui,-apple-system,BlinkMacSystemFont,${copy.cjk},sans-serif`;
  const labelW = n(measure(copy.label, `600 14px ${font}`)),
    domainW = n(measure(DOMAIN, `400 12px ${font}`));
  const tx = WX + WW + 14,
    ax = n(tx + Math.max(labelW, domainW) + 12),
    W = Math.ceil(ax + 16 + 14);

  // Still, one window of samples; moving, a period more, slid left at one
  // sample a second and started over after a period.
  const P = SAMPLES.length;
  const count = WW / STEP + 1 + (animate ? P : 0);
  const line = curve(count);
  const area = `${line}L${WX + (count - 1) * STEP} ${WY + WH}L${WX} ${WY + WH}Z`;
  let grid = "";
  for (let k = 1; k < 6; k++) grid += `M${WX + (k * WW) / 6 - 0.5} ${WY}v${WH}`;
  for (let k = 1; k < 4; k++) grid += `M${WX} ${WY + (k * WH) / 4 - 0.5}h${WW}`;

  const style =
    `.t{font-family:${font}}` +
    (animate ? `.f{animation:f ${P}s linear infinite}@keyframes f{to{transform:translateX(-${P * STEP}px)}}` : "") +
    "@media (prefers-reduced-motion:reduce){*{animation:none!important}}";
  const svg =
    `<svg xmlns="http://www.w3.org/2000/svg" width="${W}" height="${H}" viewBox="0 0 ${W} ${H}" role="img" aria-label="${esc(copy.label)}"><title>${esc(copy.label)}</title><style>${style}</style>` +
    `<defs><clipPath id="w"><rect x="${WX}" y="${WY}" width="${WW}" height="${WH}" rx="4"/></clipPath>` +
    // The fill fades from 30 % at the top of the window to nothing at its foot.
    `<linearGradient id="a" x1="0" y1="${WY}" x2="0" y2="${WY + WH}" gradientUnits="userSpaceOnUse"><stop offset="0" stop-color="${c.cpu}" stop-opacity=".3"/><stop offset="1" stop-color="${c.cpu}" stop-opacity="0"/></linearGradient></defs>` +
    `<rect x=".5" y=".5" width="${W - 1}" height="${H - 1}" rx="11.5" fill="${c.surface}" stroke="${c.border}"/>` +
    `<g clip-path="url(#w)"><rect x="${WX}" y="${WY}" width="${WW}" height="${WH}" fill="${c.window}"/>` +
    `<path d="${grid}" stroke="${c.cpu}" stroke-opacity=".13"/>` +
    `<g class="f"><path d="${area}" fill="url(#a)"/><path d="${line}" fill="none" stroke="${c.cpu}" stroke-width="1.5" stroke-linejoin="round"/></g></g>` +
    `<rect x="${WX + 0.5}" y="${WY + 0.5}" width="${WW - 1}" height="${WH - 1}" rx="3.5" fill="none" stroke="${c.cpu}" stroke-opacity=".45"/>` +
    // textLength holds each line to its measured width where a viewer's
    // fallback font runs wider, so the label never meets the arrow.
    `<text x="${tx}" y="21" class="t" font-size="14" font-weight="600" fill="${c.ink}" textLength="${labelW}" lengthAdjust="spacing">${esc(copy.label)}</text>` +
    `<text x="${tx}" y="38" class="t" font-size="12" fill="${c.accent}" textLength="${domainW}" lengthAdjust="spacing">${DOMAIN}</text>` +
    `<path transform="translate(${ax} 16)" d="M5 11 11 5M6 5h5v5" fill="none" stroke="${c.muted}" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/>` +
    `</svg>`;
  return { svg, width: W, height: H };
}
