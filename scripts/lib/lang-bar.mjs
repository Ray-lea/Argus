// The language switcher at the top of every README: two centered rows of
// standalone SVGs (BD-1 style: ghost tabs with a bottom baseline for inactive
// languages, and a subtle Fluent tile with a 3-dot Argus logo column and
// 16 × 3 px bottom accent indicator for the active language). One SVG per
// README language, state (active / inactive) and GitHub theme (light / dark);
// the README picks the theme with <picture>.
// GitHub serves repository SVG files with "default-src 'none';
// style-src 'unsafe-inline'; sandbox": no script and nothing loaded from
// elsewhere.
//
// No DOM here: scripts/lang-bar.mjs runs this module in a headless page,
// where `measure` comes from a canvas. Tests run it in Node.
import { readmes as supporterReadmes } from "./supporter-card.mjs";

export const H = 32;
export const ROW_SIZE = Math.ceil(supporterReadmes.length / 2);
export const themes = ["light", "dark"];
export const states = ["active", "inactive"];

// Native display names for each README, in the order shown at the top.
const names = {
  "zh-CN": "简体中文",
  "zh-TW": "繁體中文",
  en: "English",
  es: "Español",
  de: "Deutsch",
  ja: "日本語",
  ko: "한국어",
  fr: "Français",
  ru: "Русский",
  tr: "Türkçe",
  "pt-BR": "Português (Brasil)",
  uk: "Українська",
  ar: "العربية",
  fa: "فارسی",
};

export const readmes = supporterReadmes.map(({ lang, file, cjk }) => ({
  lang,
  file,
  cjk,
  name: names[lang],
}));

export const badgePath = (lang, state, theme) => `docs/images/languages/${lang}-${state}-${theme}.svg`;
export const MARK_START = "<!-- languages:start · node scripts/lang-bar.mjs -->";
export const MARK_END = "<!-- languages:end -->";

const esc = (text) => String(text).replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]);
const n = (v) => Math.round(v * 100) / 100;

// Relative link from one README to another; the current README links to its
// own heading so GitHub does not auto-wrap the active <img> in a raw SVG link.
export function readmeHref(fromFile, targetFile) {
  if (fromFile === targetFile) return "#argus";
  const fromDir = fromFile.includes("/") ? fromFile.slice(0, fromFile.lastIndexOf("/")) : "";
  const targetDir = targetFile.includes("/") ? targetFile.slice(0, targetFile.lastIndexOf("/")) : "";
  if (fromDir === targetDir) return targetFile.slice(targetDir ? targetDir.length + 1 : 0);
  if (!fromDir) return targetFile;
  return `../${targetFile}`;
}

// One two-row block between the markers in the README for `currentLang`. Each
// link stays on a single line: white space inside <a> is underlined on GitHub.
export function readmeBlock(currentLang) {
  const current = readmes.find((r) => r.lang === currentLang);
  const up = "../".repeat(current.file.split("/").length - 1);
  const item = ({ lang, file, name }) => {
    const state = lang === currentLang ? "active" : "inactive";
    const href = readmeHref(current.file, file);
    return `<a href="${href}"><picture><source media="(prefers-color-scheme: dark)" srcset="${up}${badgePath(lang, state, "dark")}"><img src="${up}${badgePath(lang, state, "light")}" alt="${esc(name)}" height="${H}"></picture></a>`;
  };
  const rows = [];
  for (let i = 0; i < readmes.length; i += ROW_SIZE) rows.push(readmes.slice(i, i + ROW_SIZE).map((r) => `  ${item(r)}`).join("\n"));
  return [MARK_START, '<p align="center">', rows.join("\n  <br>\n"), "</p>", MARK_END].join("\n");
}

// GitHub's surfaces around the tile; accent and dot tones follow resources/theme.json.
const palettes = {
  light: {
    activeTop: "#f2f8ff",
    activeBot: "#e5f1fd",
    border: "#d1d9e0",
    accentBorder: "#5398d6",
    inkActive: "#004b8d",
    inkIdle: "#424a53",
    accent: "#0067c0",
    dotDim: "#d8dee4",
    dotIdle: "#8c959f",
    innerLight: "#ffffff",
    innerOpacity: ".75",
  },
  dark: {
    activeTop: "#1b3142",
    activeBot: "#13202c",
    border: "#3d444d",
    accentBorder: "#3e9dd2",
    inkActive: "#f0f6fc",
    inkIdle: "#b8c0ca",
    accent: "#4cc2ff",
    dotDim: "#373e47",
    dotIdle: "#7d8590",
    innerLight: "#4cc2ff",
    innerOpacity: ".16",
  },
};

// Layout constants for the 32 px standard tile: a 3-dot vertical column on the
// left (echoing resources/logo.svg), native language label beside it, and a
// 16 × 3 px bottom accent indicator (matching resources/theme.json).
const FONT_SIZE = 12.5;
const DOT_X = 11.5;
const TEXT_X = 22;
const TEXT_Y = 18.8;
const PAD_R = 11;
const DOT_CY = 14.8;
const DOT_DY = 4.8;
const DOT_R = 1.75;
const IND_W = 16;
const IND_H = 3;
const IND_Y = 27.5;

/**
 * One language badge for a README language, state (`active` | `inactive`) and
 * GitHub theme (`light` | `dark`). `measure(text, cssFont)` gives the label
 * width in pixels; the tile adapts to its label.
 */
export function langBadge({ lang, active, theme, measure }) {
  const copy = readmes.find((r) => r.lang === lang);
  const c = palettes[theme];
  const font = `'Segoe UI Variable Text','Segoe UI',system-ui,-apple-system,BlinkMacSystemFont,${copy.cjk},sans-serif`;
  const weight = active ? 600 : 400;
  const labelW = n(measure(copy.name, `${weight} ${FONT_SIZE}px ${font}`));
  const W = Math.ceil(TEXT_X + labelW + PAD_R);

  const head = `<svg xmlns="http://www.w3.org/2000/svg" width="${W}" height="${H}" viewBox="0 0 ${W} ${H}" role="img" aria-label="${esc(copy.name)}"><title>${esc(copy.name)}</title><style>.t{font-family:${font}}</style>`;
  // textLength holds the label to its measured width where a viewer's fallback
  // font runs wider, so the text never meets the right border.
  const label = `<text x="${TEXT_X}" y="${TEXT_Y}" class="t" font-size="${FONT_SIZE}"${active ? ' font-weight="600"' : ""} fill="${active ? c.inkActive : c.inkIdle}" textLength="${labelW}" lengthAdjust="spacing">${esc(copy.name)}</text>`;

  if (active) {
    const indX = n((W - IND_W) / 2);
    const svg =
      head +
      `<defs><linearGradient id="g" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="${c.activeTop}"/><stop offset="1" stop-color="${c.activeBot}"/></linearGradient></defs>` +
      `<rect x=".5" y=".5" width="${W - 1}" height="${H - 1}" rx="7.5" fill="url(#g)" stroke="${c.accentBorder}"/>` +
      `<rect x="1.5" y="1.5" width="${W - 3}" height="${H - 3}" rx="6.5" fill="none" stroke="${c.innerLight}" stroke-opacity="${c.innerOpacity}"/>` +
      `<circle cx="${DOT_X}" cy="${n(DOT_CY - DOT_DY)}" r="${DOT_R}" fill="${c.accent}"/>` +
      `<circle cx="${DOT_X}" cy="${DOT_CY}" r="${DOT_R}" fill="${c.accent}"/>` +
      `<circle cx="${DOT_X}" cy="${n(DOT_CY + DOT_DY)}" r="${DOT_R}" fill="${c.accent}"/>` +
      label +
      `<rect x="${indX}" y="${IND_Y}" width="${IND_W}" height="${IND_H}" rx="1.5" fill="${c.accent}"/>` +
      `</svg>`;
    return { svg, width: W, height: H };
  }

  const svg =
    head +
    `<circle cx="${DOT_X}" cy="${n(DOT_CY - DOT_DY)}" r="${DOT_R}" fill="${c.dotDim}" opacity=".65"/>` +
    `<circle cx="${DOT_X}" cy="${DOT_CY}" r="${DOT_R}" fill="${c.dotDim}" opacity=".8"/>` +
    `<circle cx="${DOT_X}" cy="${n(DOT_CY + DOT_DY)}" r="${DOT_R}" fill="${c.dotIdle}"/>` +
    label +
    `<line x1="6" y1="${H - 1.5}" x2="${W - 6}" y2="${H - 1.5}" stroke="${c.border}" stroke-opacity=".4"/>` +
    `</svg>`;
  return { svg, width: W, height: H };
}
