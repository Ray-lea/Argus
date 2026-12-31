// Changelog entries (changelog/<locale>.md, written by scripts/release.mjs)
// as release.mjs reads them back to publish a release's notes. Erasable
// TypeScript, so that Node runs it directly.

/** One changelog entry: its version, `YYYY-MM-DD` date and Markdown body. */
export interface Release {
  version: string;
  date: string;
  /** In the changelog's own language, Simplified Chinese. */
  notes: string;
  /** The body in other languages, by locale (`en-US`: changelog/en-US.md). */
  translations?: Record<string, string>;
}

// ---- Changelog ---------------------------------------------------------------

/** An entry heading as release.mjs writes it: `## [1.2.0](link) - 2026-10-12`, or without the link. */
const ENTRY = /^## \[?([^\]\s(]+)\]?(?:\([^)\r\n]*\))? - (\d{4}-\d{2}-\d{2})[ \t]*$/gm;
const HEADING = new RegExp(ENTRY.source);
/** Any second-level heading. */
const LEVEL_2 = /^ {0,3}##(?:[ \t]|$)/;

/** Every entry of a changelog, in file order (newest first). */
export function changelogEntries(markdown: string): Release[] {
  const text = markdown.replace(/\r\n/g, "\n");
  const headings = [...text.matchAll(ENTRY)];
  return headings.map((m, i) => ({
    version: m[1],
    date: m[2],
    notes: text.slice((m.index ?? 0) + m[0].length, headings[i + 1]?.index ?? text.length).trim(),
  }));
}

/**
 * `entries` with the body of the same version in `translated` (another
 * language's changelog, e.g. changelog/en-US.md) as their `locale` translation.
 */
export function withTranslation(entries: Release[], locale: string, translated: Release[]): Release[] {
  return entries.map((entry) => {
    const notes = translated.find((other) => other.version === entry.version)?.notes;
    return notes ? { ...entry, translations: { ...entry.translations, [locale]: notes } } : entry;
  });
}

/**
 * Second-level headings that are not entry headings, with their 1-based line
 * numbers. changelogEntries reads them as part of the entry above, so a
 * reworded entry heading silently merges two entries; release.mjs refuses them.
 */
export function strayHeadings(markdown: string): { line: number; text: string }[] {
  return markdown
    .replace(/\r\n/g, "\n")
    .split("\n")
    .flatMap((text, i) => (LEVEL_2.test(text) && !HEADING.test(text) ? [{ line: i + 1, text }] : []));
}

// ---- Notes the updater shows -------------------------------------------------

/**
 * The languages the manifest of the copies released before 0.9 (`argus` in
 * latest.json) always carries in full. The others are in full where the
 * 512 KiB those copies take leave room (`fullWhereRoom`), else their summary
 * and links to the full text.
 */
export const FULL_IN_MANIFEST = ["zh-CN", "zh-TW", "en-US"];

/**
 * The path of each language's edition of the website (website/src/lib/languages.ts);
 * a language without one links the English edition.
 */
export const SITE_PATHS: Record<string, string> = {
  "zh-CN": "",
  "zh-TW": "/zh-TW",
  "en-US": "/en",
  "es-ES": "/es",
  "de-DE": "/de",
  "ja-JP": "/ja",
  "ko-KR": "/ko",
  "fr-FR": "/fr",
  "ru-RU": "/ru",
  "tr-TR": "/tr",
  "uk-UA": "/uk",
};

/** What leads the links to the full notes, in each language that the manifest summarizes. */
export const FULL_NOTES_LABEL: Record<string, string> = {
  "es-ES": "Notas completas de la versión:",
  "de-DE": "Vollständige Versionshinweise:",
  "ja-JP": "すべての変更内容：",
  "ko-KR": "전체 변경 내용:",
  "fr-FR": "Notes de version complètes :",
  "ru-RU": "Полный список изменений:",
  "tr-TR": "Tüm sürüm notları:",
  "pt-BR": "Notas completas da versão:",
  "it-IT": "Note di rilascio complete:",
  "he-IL": "רשימת השינויים המלאה:",
  "uk-UA": "Повний список змін:",
  "ar-SA": "ملاحظات الإصدار الكاملة:",
};

/** The website's changelog, at the entry of `version`, in `locale` or else in English. */
export function changelogUrl(locale: string, version: string): string {
  return `https://argustask.com${SITE_PATHS[locale] ?? SITE_PATHS["en-US"]}/changelog/#v${version}`;
}

/**
 * What of an entry a reader must not miss: the part before its first `###`
 * section (the notice and the introduction), and the sections whose heading
 * is one of `kept` (compared in lower case), such as the upgrade notes.
 */
export function summary(notes: string, kept: string[] = []): string {
  const wanted = new Set(kept.map((heading) => heading.trim().toLowerCase()));
  const out: string[] = [];
  let keep = true;
  for (const line of notes.replace(/\r\n/g, "\n").split("\n")) {
    const heading = /^###[ \t]+(.*)$/.exec(line);
    if (heading) keep = wanted.has(heading[1].trim().toLowerCase());
    if (keep) out.push(line);
  }
  return out.join("\n").trim();
}

/**
 * An entry's translation into `locale` cut to its summary (`kept`: as
 * `summary` takes it), followed by links to the full text on the website and
 * on the GitHub release of `version`; null when the entry has no summary.
 */
export function summarized(locale: string, notes: string, version: string, repo: string, kept: string[] = []): string | null {
  const head = summary(notes, kept);
  if (!head) return null;
  const label = FULL_NOTES_LABEL[locale] ?? "Full release notes:";
  const links = `[argustask.com](${changelogUrl(locale, version)}) · [GitHub](${repo}/releases/tag/v${version})`;
  return `${head}\n\n${label} ${links}`;
}

/**
 * The text of `release` the app shows in `locale` (notes_in in
 * src-gpui/src/frontend/welcome.rs): its translation; for languages other
 * than Chinese the English one next; then the source.
 */
export function notesIn(locale: string, release: Release): string {
  const translated = (other: string) => {
    const text = release.translations?.[other];
    return text?.trim() ? text : undefined;
  };
  return translated(locale) ?? (locale.startsWith("zh-") ? undefined : translated("en-US")) ?? release.notes;
}

/**
 * The longest run of `releases` (newest first) whose `render`ed text fits in
 * `limit` bytes, dropping the oldest first; null when not even the first fits.
 */
export function fitting<T>(releases: T[], render: (releases: T[]) => string, limit: number): { text: string; kept: number } | null {
  for (let kept = releases.length; kept > 0; kept--) {
    const text = render(releases.slice(0, kept));
    if (new TextEncoder().encode(text).length <= limit) return { text, kept };
  }
  return null;
}

/**
 * As many releases as `fitting` keeps of `brief` (newest first), each then
 * taken from `full` instead, newest first, while the text still fits: the
 * same releases, in full where the room allows. Null when not even the first
 * brief one fits.
 */
export function fullWhereRoom<T>(
  full: T[],
  brief: T[],
  render: (releases: T[]) => string,
  limit: number,
): { text: string; kept: number; releases: T[]; inFull: boolean[] } | null {
  const fit = fitting(brief, render, limit);
  if (!fit) return null;
  const chosen = brief.slice(0, fit.kept);
  let text = fit.text;
  const inFull = chosen.map(() => false);
  const size = (value: string) => new TextEncoder().encode(value).length;
  for (let i = 0; i < chosen.length; i++) {
    const candidate = chosen.with(i, full[i]);
    const rendered = render(candidate);
    if (size(rendered) <= limit) {
      chosen[i] = full[i];
      text = rendered;
      inFull[i] = true;
    }
  }
  return { text, kept: fit.kept, releases: chosen, inFull };
}

// ---- Translations ------------------------------------------------------------

/**
 * The shape of an entry's body, which a translation keeps: the number of list
 * items before the first `###` section and in each section after it.
 */
export function outline(notes: string): number[] {
  const counts = [0];
  for (const line of notes.replace(/\r\n/g, "\n").split("\n")) {
    if (/^###[ \t]/.test(line)) counts.push(0);
    else if (/^[-*][ \t]/.test(line)) counts[counts.length - 1]++;
  }
  return counts;
}

/** Han characters and the full-width punctuation around them. */
const HAN = /[\u3000-\u303f\u3400-\u4dbf\u4e00-\u9fff\uf900-\ufaff\uff00-\uffef]/;
/**
 * Simplified forms that neither Traditional Chinese nor Japanese writes: what
 * is left of the Simplified Chinese source in a translation into either.
 */
const SIMPLIFIED =
  /[这们个为发进时间说对动过还关开门问题应处实现设备务网页显视图计录统软储连钮错误级标签项单击键报杂变从选择释盘络线启闭载读测试产换么样种历览优复节类别简认识资态证书长东头边运该无维护补丢压宽帧绘获]/;
/** The languages written with Han characters besides the source. */
const HAN_LOCALES = ["zh-TW", "ja-JP"];

/**
 * The lines of a translation into `locale` that still hold source text: any
 * Han character in a language written without them, Simplified forms in one
 * written with them. Link targets do not count: the anchor of a page in
 * Chinese is Chinese.
 */
export function untranslatedLines(locale: string, notes: string): string[] {
  const source = HAN_LOCALES.includes(locale) ? SIMPLIFIED : HAN;
  return notes
    .replace(/\r\n/g, "\n")
    .split("\n")
    .filter((line) => source.test(line.replace(/\]\([^)]*\)/g, "]")));
}
