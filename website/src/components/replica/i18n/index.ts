// Source text is Chinese. The page supplies only its selected dictionary,
// assembled from the application catalogs and the site's own translations.
// JSX text and readable attributes use exact entries, then message patterns.
import { languages, type Language } from "@/lib/languages";
export type { Language } from "@/lib/languages";
export type Join = "dateTime" | "range.times" | "range.dates";
export interface Dictionary {
  exact: Record<string, string>;
  patterns: [string, string][];
  plurals?: Record<string, Record<string, string>>;
  joins: Record<Join, string>;
  months: string[];
}

// One language per document: the server sets it as it renders a page's demo,
// and the browser caches the resolved document language instead of scanning on every node.
let rendering: Language = "zh";
let cachedDocLang: string | null = null;
let cachedResolved: Language = "zh";
const tagById = new Map<Language, string>(languages.map((item) => [item.id, item.tag]));
const idByAttr = new Map<string, Language>();
for (const item of languages) {
  idByAttr.set(item.tag, item.id);
  idByAttr.set(item.id, item.id);
}

export function setLanguage(lang: Language) {
  rendering = lang;
  cachedDocLang = null;
}

export const language = (): Language => {
  if (typeof document === "undefined") return rendering;
  const attr = document.documentElement.lang;
  if (attr === cachedDocLang) return cachedResolved;
  cachedDocLang = attr;
  cachedResolved = idByAttr.get(attr) ?? "zh";
  return cachedResolved;
};

const chinese = /[　-〿一-鿿＀-￯“”‘’]/;
const nativeNames = new Set(languages.map((item) => item.name as string));
const pluralRulesCache = new Map<Language, Intl.PluralRules>();
const getPluralRules = (lang: Language) => {
  let rules = pluralRulesCache.get(lang);
  if (!rules) {
    rules = new Intl.PluralRules(tagById.get(lang) ?? "en-US");
    pluralRulesCache.set(lang, rules);
  }
  return rules;
};

type CompiledPattern = { re: RegExp; names: string[]; to: string; plural?: Record<string, string> };

let exact: Record<string, string> = {};
let rawPatterns: [string, string][] = [];
let rawPlurals: Record<string, Record<string, string>> | undefined;
let compiled: CompiledPattern[] | null = null;
const translated = new Set<string>();
const memo = new Map<string, string>();
let current: Dictionary | null = null;

function ensureCompiled(): CompiledPattern[] {
  if (compiled) return compiled;
  compiled = rawPatterns.map(([from, to]) => {
    const names: string[] = [];
    const source = from
      .split(/(\{\w+\})/)
      .map((part) => {
        const hole = /^\{(\w+)\}$/.exec(part);
        if (!hole) return part.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
        names.push(hole[1]);
        return "(.+?)";
      })
      .join("");
    return { re: new RegExp("^" + source + "$"), names, to, plural: rawPlurals?.[from] };
  });
  return compiled;
}

export function registerDictionary(dictionary: Dictionary) {
  if (current === dictionary) return;
  current = dictionary;
  exact = dictionary.exact;
  rawPatterns = dictionary.patterns;
  rawPlurals = dictionary.plurals;
  // Defer compiling 190+ pattern RegExps until an exact lookup actually misses.
  compiled = null;
  memo.clear();
  translated.clear();
}
const missing = new Set<string>();

export function join(key: Join, values: Record<string, string>) {
  const template = current?.joins?.[key];
  if (!template) return Object.values(values).join(" ");
  return template.replace(/\{(\w+)\}/g, (hole, name: string) => values[name] ?? hole);
}
export const month = (index: number) => current?.months?.[index] ?? String(index + 1);

export function translate(text: string, context = ""): string {
  const lang = language();
  if (lang === "zh" || !chinese.test(text) || nativeNames.has(text) || translated.has(text)) return text;
  const key = context ? context + "\u0000" + text : text;
  const known = memo.get(key);
  if (known !== undefined) return known;
  // Tooltips put the name and the path on lines of their own: memoize the joined result too.
  if (text.includes("\n")) {
    const joined = text
      .split("\n")
      .map((line) => translate(line, context))
      .join("\n");
    if (memo.size < 5000) memo.set(key, joined);
    return joined;
  }
  let out = (context && exact[context + ":" + text]) || exact[text];
  if (out === undefined) {
    const core = text.trim();
    const at = text.indexOf(core);
    const lead = text.slice(0, at),
      tail = text.slice(at + core.length);
    const hit = (context && exact[context + ":" + core]) || exact[core];
    if (hit !== undefined) out = lead + hit + tail;
    else {
      const patterns = ensureCompiled();
      for (let idx = 0; idx < patterns.length; idx++) {
        const p = patterns[idx];
        const m = p.re.exec(core);
        if (!m) continue;
        const values: Record<string, string> = {};
        for (let i = 0; i < p.names.length; i++) values[p.names[i]] = translate(m[i + 1], context);
        const rawCount = values.count;
        const category =
          rawCount && /^-?\d+(?:\.\d+)?$/.test(rawCount) ? getPluralRules(lang).select(Number(rawCount)) : "other";
        const template = p.plural?.[category] ?? p.plural?.other ?? p.to;
        out = lead + template.replace(/\{(\w+)\}/g, (_, name: string) => values[name] ?? "") + tail;
        break;
      }
    }
  }
  if (out === undefined) {
    out = text;
    if (!missing.has(text)) {
      missing.add(text);
      (globalThis as { __argusMissing?: Set<string> }).__argusMissing = missing;
    }
  }
  if (memo.size < 5000) {
    memo.set(key, out);
    if (out !== text) translated.add(out);
  }
  return out;
}

const attributes = [
  "title",
  "aria-label",
  "placeholder",
  "alt",
  "aria-valuetext",
  "aria-description",
  "aria-roledescription",
  "data-text",
];
export function translateProps<P>(type: unknown, props: P): P {
  if (typeof type !== "string" || language() === "zh" || !props || typeof props !== "object") return props;
  const source = props as Record<string, unknown>;
  if (source.translate === "no") return props;
  const context = typeof source["data-i18n"] === "string" ? source["data-i18n"] : "";
  let copy: Record<string, unknown> | null = null;
  const put = (key: string, value: unknown) => {
    copy ??= { ...source };
    copy[key] = value;
  };
  for (let i = 0; i < attributes.length; i++) {
    const key = attributes[i];
    const value = source[key];
    if (typeof value === "string") {
      const next = translate(value, context);
      if (next !== value) put(key, next);
    }
  }
  const children = source.children;
  if (typeof children === "string") {
    const next = translate(children, context);
    if (next !== children) put("children", next);
  } else if (Array.isArray(children)) {
    let nextChildren: unknown[] | null = null;
    for (let i = 0; i < children.length; i++) {
      const c = children[i];
      if (typeof c === "string") {
        const next = translate(c, context);
        if (next !== c) {
          if (!nextChildren) nextChildren = children.slice();
          nextChildren[i] = next;
        }
      }
    }
    if (nextChildren) put("children", nextChildren);
  }
  return (copy ?? source) as P;
}
