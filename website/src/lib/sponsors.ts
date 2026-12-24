import data from "../../content/sponsors.json";
import type { Language } from "./languages";

export interface SponsorEntry {
  id: string;
  name: { zh: string; en: string };
  url: string;
  tagline: { zh: string; en: string };
  light: string;
  dark: string;
  mono: string;
}

export const sponsors = data as SponsorEntry[];

// Card copy stays in Chinese for zh and English for all other languages.
export const sponsorName = (sponsor: SponsorEntry, lang: Language) =>
  lang === "zh" ? sponsor.name.zh || sponsor.name.en : sponsor.name.en || sponsor.name.zh;

export const sponsorTagline = (sponsor: SponsorEntry, lang: Language) =>
  lang === "zh" ? sponsor.tagline.zh || sponsor.tagline.en : sponsor.tagline.en || sponsor.tagline.zh;

// Scope internal SVG ids (such as <mask id="...">) per placement so multiple
// copies on the same page never collide.
export function scopeSvgIds(svg: string, prefix: string): string {
  const ids = [...svg.matchAll(/\bid="([^"]+)"/g)].map((m) => m[1]);
  let out = svg;
  for (const id of ids) {
    const next = `${prefix}-${id}`;
    out = out.replaceAll(`id="${id}"`, `id="${next}"`).replaceAll(`url(#${id})`, `url(#${next})`);
  }
  return out;
}
