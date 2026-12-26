// Catalog structure and shared terminology invariants.
import { terminologyErrors } from "./terminology.mjs";

const TAG = /<(\/?)([A-Za-z]\w*)>/g;
export function markupError(text) {
  const stack = [];
  for (const [, closing, tag] of text.matchAll(TAG)) {
    if (!closing) stack.push(tag);
    else if (stack.pop() !== tag) return `unexpected closing tag </${tag}>`;
  }
  return stack.length ? `unclosed tag <${stack.at(-1)}>` : null;
}
export function textErrors(source, text, context = {}) {
  const errors = terminologyErrors(source, text, context);
  if (source.trim() && !text.trim()) errors.push("empty translation");
  if (/[\u0000-\u0008\u000b\u000c\u000e-\u001f\u007f\u200b\u202a-\u202e\u2066-\u2069\ufeff]/u.test(text)) errors.push("invisible control character");
  if (/^[QXZ]{1,3}$/m.test(text) && !/^[QXZ]{1,3}$/m.test(source)) errors.push("translation marker on its own line");
  const markup = markupError(text);
  if (markup) errors.push(markup);
  for (const identifier of technicalLiterals(source)) {
    const present = identifier.startsWith("--")
      ? text.match(SWITCH)?.includes(identifier)
      : text.includes(identifier);
    if (!present) errors.push(`technical identifier changed or missing: ${identifier}`);
  }
  return errors;
}

const SWITCH = /(?<![\w-])--[a-z][\w-]*/g;
export function technicalLiterals(source) {
  const fixed = ["before.debugger", "Program Files\\Argus Privileged\\setup",
    "HKLM\\SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion\\Image File Execution Options\\taskmgr.exe"];
  return new Set([
    ...fixed.filter(value => source.includes(value)),
    ...[...source.matchAll(/\b(?:Debugger|UseFilter|null)\b/g)].map(m => m[0]),
    ...[...source.matchAll(/\b[\w.-]+\.(?:exe|dll|sys|json|log)\b/gi)].map(m => m[0]),
    ...(source.match(SWITCH) ?? []),
  ]);
}
export function maySpellOne(locale) {
  // French and Brazilian Portuguese include zero; Russian includes 21, 31, etc. in category "one".
  return ["en-US", "de-DE", "es-ES", "it-IT", "tr-TR", "ar-SA"].includes(locale);
}
/** Forms whose text may spell the count out instead of keeping {count}. Arabic's zero and two cover exactly 0 and 2 ("عمليتان"). */
export function maySpellCount(locale, form) {
  return form === "one" ? maySpellOne(locale) : locale === "ar-SA" && (form === "zero" || form === "two");
}

const PLURAL_FORM = /\.(?:zero|one|two|few|many|other)$/;
/**
 * Keys of native.json that a desktop catalog also defines. Both are looked up
 * in one key space with native.json first (argus_core::i18n::entry), so the
 * window would show the native text. A plural form ("x.other") meets the key
 * it is looked up for ("x").
 */
export function sharedKeys(native, desktop) {
  const root = (key) => key.replace(PLURAL_FORM, "");
  const roots = new Set([...desktop].map(root));
  return [...native].filter((key) => roots.has(root(key)));
}
