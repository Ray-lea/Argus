// Sponsor cards for the READMEs: one standalone 332x76 SVG per sponsor,
// tagline language and GitHub theme. No DOM here: scripts/sponsors.mjs runs
// this module in a headless page where `measure` comes from a canvas, and
// tests run it directly in Node.
import { readmes as readmeList, themes } from "./supporter-card.mjs";

export { themes };

export const W = 332;
export const CARD_H = 76;
export const TOP_PAD = 8;
export const H = CARD_H + TOP_PAD;
export const MAX_LOGO_W = 160;
export const MAX_LOGO_H = 24;
export const TAGLINE_BUDGET = W - 40;
export const MAX_README_SPONSORS = 4;

export const MARK_START = "<!-- sponsors:start · node scripts/sponsors.mjs -->";
export const MARK_END = "<!-- sponsors:end -->";
export const SPONSOR_CONTACT = "mailto:contact@argustask.com";

const FONT = "'Segoe UI Variable Text','Segoe UI',system-ui,-apple-system,'PingFang SC','Microsoft YaHei UI',sans-serif";

const PALETTE = {
  light: { bg: "#f6f8fa", line: "#d1d9e0", muted: "#59636e" },
  dark: { bg: "#151b23", line: "#3d444d", muted: "#9198a1" },
};

// Labels around the cards in each README language.
const LABELS = {
  "zh-CN": { heading: "赞助商", become: "成为赞助商" },
  "zh-TW": { heading: "贊助商", become: "成為贊助商" },
  en: { heading: "Sponsors", become: "Become a sponsor" },
  es: { heading: "Patrocinadores", become: "Ser patrocinador" },
  de: { heading: "Sponsoren", become: "Sponsor werden" },
  ja: { heading: "スポンサー", become: "スポンサーになる" },
  ko: { heading: "스폰서", become: "스폰서 되기" },
  fr: { heading: "Sponsors", become: "Devenir sponsor" },
  ru: { heading: "Спонсоры", become: "Стать спонсором" },
  tr: { heading: "Sponsorlar", become: "Sponsor olun" },
  "pt-BR": { heading: "Patrocinadores", become: "Torne-se um patrocinador" },
  uk: { heading: "Спонсори", become: "Стати спонсором" },
  ar: { heading: "الرعاة", become: "كن راعيًا" },
  fa: { heading: "حامیان", become: "حامی شوید" },
};

export const readmes = readmeList.map((r) => ({
  lang: r.lang,
  file: r.file,
  ...(LABELS[r.lang] ?? LABELS.en),
}));

const esc = (text) =>
  String(text).replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]);
const r1 = (v) => Math.round(v * 10) / 10;

// Card data language: zh-CN uses "zh", every other language uses "en" unless
// the sponsor explicitly provides that locale key.
export function cardLocaleFor(sponsor, readmeLang) {
  if (readmeLang === "zh-CN" && sponsor.tagline?.zh) return "zh";
  if (sponsor.tagline?.[readmeLang]) return readmeLang;
  return "en";
}

export function sponsorName(sponsor, locale) {
  if (typeof sponsor.name === "string") return sponsor.name;
  return sponsor.name?.[locale] ?? sponsor.name?.en ?? sponsor.name?.zh ?? sponsor.id;
}

export function sponsorTagline(sponsor, locale) {
  if (typeof sponsor.tagline === "string") return sponsor.tagline;
  return sponsor.tagline?.[locale] ?? sponsor.tagline?.en ?? sponsor.tagline?.zh ?? "";
}

export const cardPath = (id, locale, theme) => `docs/images/sponsors/${id}-${locale}-${theme}.svg`;

// Parse an SVG's viewBox and inner markup so it can be nested cleanly at a
// bounded width/height inside the 332x76 card.
export function parseSvg(raw) {
  const open = raw.match(/<svg\b([^>]*)>/i);
  if (!open) throw Error("SVG is missing <svg> root element");
  const vb = open[1].match(/\bviewBox=["']([^"']+)["']/i);
  if (!vb) throw Error("SVG is missing viewBox attribute");
  const parts = vb[1].trim().split(/[\s,]+/).map(Number);
  if (parts.length !== 4 || parts.some((n) => !Number.isFinite(n)) || parts[2] <= 0 || parts[3] <= 0) {
    throw Error(`Invalid SVG viewBox: ${vb[1]}`);
  }
  const inner = raw
    .replace(/^[\s\S]*?<svg\b[^>]*>/i, "")
    .replace(/<\/svg>\s*$/i, "")
    .trim();
  return { viewBox: vb[1].trim(), width: parts[2], height: parts[3], inner };
}

export function fitLogo(width, height, maxW = MAX_LOGO_W, maxH = MAX_LOGO_H) {
  const scale = Math.min(maxW / width, maxH / height);
  return { w: r1(width * scale), h: r1(height * scale) };
}

export function sponsorCard({ sponsor, locale, theme, svgMarkup, measure }) {
  const p = PALETTE[theme];
  const say = sponsorTagline(sponsor, locale);
  const name = sponsorName(sponsor, locale);
  const textWidth = measure(say, `13px ${FONT}`);
  if (textWidth > TAGLINE_BUDGET) {
    throw Error(
      `Sponsor "${sponsor.id}" (${locale}) tagline is ${Math.ceil(textWidth)}px wide, exceeds ${TAGLINE_BUDGET}px budget: ${say}`,
    );
  }
  const parsed = parseSvg(svgMarkup);
  const { w, h } = fitLogo(parsed.width, parsed.height);
  const logoY = r1(TOP_PAD + 14 + (MAX_LOGO_H - h) / 2);

  const svg = [
    `<svg xmlns="http://www.w3.org/2000/svg" width="${W}" height="${H}" viewBox="0 0 ${W} ${H}" role="img" aria-label="${esc(name)} — ${esc(say)}">`,
    `  <rect x=".5" y="${TOP_PAD + 0.5}" width="${W - 1}" height="${CARD_H - 1}" rx="11.5" fill="${p.bg}" stroke="${p.line}"/>`,
    `  <svg x="20" y="${logoY}" width="${w}" height="${h}" viewBox="${esc(parsed.viewBox)}">${parsed.inner}</svg>`,
    `  <text x="20" y="${TOP_PAD + 58}" font-family="${FONT}" font-size="13" fill="${p.muted}" textLength="${r1(textWidth)}" lengthAdjust="spacing">${esc(say)}</text>`,
    `  <path transform="translate(302 ${TOP_PAD + 14})" d="M2.5 9.5l7-7M4 2.5h5.5V8" fill="none" stroke="${p.muted}" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/>`,
    `</svg>`,
  ].join("\n");

  return { svg, textWidth: Math.round(textWidth), budget: TAGLINE_BUDGET };
}

// Build the HTML block placed between MARK_START and MARK_END in each README.
// Two cards per row, capped at MAX_README_SPONSORS (4) for the first screen.
export function readmeBlock(readmeLang, sponsors, contactHref = SPONSOR_CONTACT) {
  const shown = sponsors.slice(0, MAX_README_SPONSORS);
  if (!shown.length) return [MARK_START, MARK_END].join("\n");

  const meta = readmes.find((r) => r.lang === readmeLang);
  if (!meta) throw Error(`Unknown README language: ${readmeLang}`);
  const up = "../".repeat(meta.file.split("/").length - 1);

  const rows = [];
  for (let i = 0; i < shown.length; i += 2) {
    const pair = shown.slice(i, i + 2).map((s) => {
      const loc = cardLocaleFor(s, readmeLang);
      const alt = `${sponsorName(s, loc)} — ${sponsorTagline(s, loc)}`;
      return `  <a href="${esc(s.url)}" target="_blank" rel="sponsored noopener"><picture><source media="(prefers-color-scheme: dark)" srcset="${up}${cardPath(s.id, loc, "dark")}"><img src="${up}${cardPath(s.id, loc, "light")}" width="${W}" height="${H}" alt="${esc(alt)}"></picture></a>`;
    });
    rows.push(pair.join("\n"));
  }

  return [
    MARK_START,
    `<p align="center">`,
    `  <b>${esc(meta.heading)}</b> · <a href="${esc(contactHref)}">${esc(meta.become)}</a>`,
    `  <br>`,
    rows.join("\n  <br>\n"),
    `</p>`,
    MARK_END,
  ].join("\n");
}
