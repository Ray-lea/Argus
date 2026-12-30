// Routes and native names are shared by metadata, navigation and build checks.
export const languages = [
  { id: "zh", tag: "zh-CN", name: "简体中文", readme: "README.md", requirements: "系统要求" },
  { id: "zh-TW", tag: "zh-TW", name: "繁體中文", readme: "readme/README.zh-TW.md", requirements: "系統需求" },
  { id: "en", tag: "en-US", name: "English", readme: "readme/README.en.md", requirements: "System requirements" },
  { id: "es", tag: "es-ES", name: "Español", readme: "readme/README.es.md", requirements: "Requisitos del sistema" },
  { id: "de", tag: "de-DE", name: "Deutsch", readme: "readme/README.de.md", requirements: "Systemanforderungen" },
  { id: "ja", tag: "ja-JP", name: "日本語", readme: "readme/README.ja.md", requirements: "動作環境" },
  { id: "ko", tag: "ko-KR", name: "한국어", readme: "readme/README.ko.md", requirements: "시스템 요구 사항" },
  { id: "fr", tag: "fr-FR", name: "Français", readme: "readme/README.fr.md", requirements: "Configuration requise" },
  { id: "ru", tag: "ru-RU", name: "Русский", readme: "readme/README.ru.md", requirements: "Системные требования" },
  { id: "tr", tag: "tr-TR", name: "Türkçe", readme: "readme/README.tr.md", requirements: "Sistem gereksinimleri" },
  { id: "uk", tag: "uk-UA", name: "Українська", readme: "readme/README.uk.md", requirements: "Системні вимоги" },
] as const;
export type Language = typeof languages[number]["id"];
export type SourceLanguage = "zh" | "en";
export const languageInfo = (lang: Language) => languages.find(item => item.id === lang)!;
export const isLanguage = (value: string): value is Language => languages.some(item => item.id === value);
export const localized = (lang: Language, path = "/") => (lang === "zh" ? "" : "/" + lang) + path;
export const languageOfPath = (path: string): Language => {
  const segment = path.split("/")[1];
  return isLanguage(segment) ? segment : "zh";
};
// The language shown in place of a page's own release notes and preview image when it has none.
export const notesLanguage = (lang: Language): SourceLanguage => lang === "zh" || lang === "zh-TW" ? "zh" : "en";
export const dateLocale = (lang: Language) => languageInfo(lang).tag;

// The site and the demo use the same browser language order.
export function preferredLanguage(tags: readonly string[]): Language {
  for (const tag of tags) {
    const [primary, ...subtags] = tag.trim().toLowerCase().split(/[-_]/);
    const extension = subtags.findIndex(part => part.length === 1);
    const parts = extension < 0 ? subtags : subtags.slice(0, extension);
    if (primary === "zh") {
      if (parts.includes("hant") || parts.includes("cht")) return "zh-TW";
      if (parts.includes("hans") || parts.includes("chs")) return "zh";
      return parts.some(part => ["tw", "hk", "mo"].includes(part)) ? "zh-TW" : "zh";
    }
    if (isLanguage(primary)) return primary;
  }
  return "en";
}

// The offer of a page in another language is written in that language: the
// visitor it is for may not read the page's own. The language's name, between
// asterisks, is what the eye should catch first.
export const offers: Record<Language, { text: string; action: string; close: string }> = {
  zh: { text: "本页面也提供*简体中文*版本。", action: "查看简体中文版", close: "关闭" },
  "zh-TW": { text: "本頁面也提供*繁體中文*版本。", action: "查看繁體中文版", close: "關閉" },
  en: { text: "This page is also available in *English*.", action: "View in English", close: "Close" },
  es: { text: "Esta página también está disponible en *español*.", action: "Ver en español", close: "Cerrar" },
  de: { text: "Diese Seite gibt es auch auf *Deutsch*.", action: "Auf Deutsch anzeigen", close: "Schließen" },
  ja: { text: "このページは*日本語*でもご覧いただけます。", action: "日本語で表示", close: "閉じる" },
  ko: { text: "이 페이지는 *한국어*로도 제공됩니다.", action: "한국어로 보기", close: "닫기" },
  fr: { text: "Cette page est également disponible en *français*.", action: "Afficher en français", close: "Fermer" },
  ru: { text: "Эта страница доступна и на *русском* языке.", action: "Открыть на русском", close: "Закрыть" },
  tr: { text: "Bu sayfa *Türkçe* olarak da mevcuttur.", action: "Türkçe görüntüle", close: "Kapat" },
  uk: { text: "Цю сторінку також можна переглянути *українською*.", action: "Переглянути українською", close: "Закрити" },
};

/*
 * A visitor's language is the one they picked last: in the header's menu,
 * from an offer or in the demo's settings. Keep the one-time browser match
 * separate so it can never overwrite a deliberate choice.
 */
export const choiceKeys = {
  chosen: "argus-language",
  dismissed: "argus-language-dismissed",
  detected: "argus-language-detected",
} as const;
export function offeredLanguage(page: Language, chosen: string | null, dismissed: string | null, browser: readonly string[]): Language | null {
  if (!(chosen && isLanguage(chosen)) && !browser.length) return null;
  const wanted = chosen && isLanguage(chosen) ? chosen : preferredLanguage(browser);
  return wanted === page || wanted === dismissed ? null : wanted;
}
/*
 * The same choice as offeredLanguage, made before the page is first drawn
 * (layout.tsx): the root is marked with the language a page will offer, so
 * that the home page's first screen keeps room for the offer's tab from its
 * first frame (home.css) and does not move when the tab slides out.
 */
export const offerMarkKey = "languageOffer";
export const offerMark = (page: Language) =>
  `(()=>{try{const ids=${JSON.stringify(languages.map((item) => item.id))},c=localStorage.getItem(${JSON.stringify(choiceKeys.chosen)}),d=localStorage.getItem(${JSON.stringify(choiceKeys.dismissed)}),tags=navigator.languages||[],chosen=ids.includes(c);if(!chosen&&!tags.length)return;let w=chosen?c:"en";if(!chosen)for(const tag of tags){const[p,...s]=tag.trim().toLowerCase().split(/[-_]/),x=s.findIndex(v=>v.length===1),q=x<0?s:s.slice(0,x);if(p==="zh"){w=q.includes("hant")||q.includes("cht")?"zh-TW":q.includes("hans")||q.includes("chs")?"zh":q.some(v=>["tw","hk","mo"].includes(v))?"zh-TW":"zh";break}if(ids.includes(p)){w=p;break}}if(w!==${JSON.stringify(page)}&&w!==d)document.documentElement.dataset.${offerMarkKey}=w}catch{}})()`;
// Only these unprefixed routes have a counterpart in every site language.
// Run after offerMark("zh") so the destination respects the browser's
// language order and dismissed suggestions, without another language parser.
const entryPaths = ["/", "/download/", "/changelog/", "/privacy/", "/security/"];
export const languageEntry = `(()=>{
  try {
    const path=location.pathname;
    if(!${JSON.stringify(entryPaths)}.includes(path)||document.prerendering||window.top!==window)return;
    const nav=performance.getEntriesByType("navigation")[0];
    if(nav&&nav.type!=="navigate")return;
    if(document.referrer&&new URL(document.referrer).origin===location.origin)return;
    const ids=${JSON.stringify(languages.map(item => item.id))};
    const chosen=localStorage.getItem(${JSON.stringify(choiceKeys.chosen)});
    const root=document.documentElement;
    let target=chosen;
    if(ids.includes(chosen)){
      if(path!=="/")return;
    }else{
      const key=${JSON.stringify(choiceKeys.detected)};
      if(localStorage.getItem(key)||!navigator.languages?.length)return;
      localStorage.setItem(key,"1");
      if(localStorage.getItem(key)!=="1")return;
      target=root.dataset.${offerMarkKey};
    }
    if(!ids.includes(target)||target==="zh")return;
    location.replace("/"+target+path+location.search+location.hash);
    root.hidden=true;
  }catch{}
})()`.replace(/\n\s*/g, "");

export function rememberLanguage(lang: Language) {
  try {
    localStorage.setItem(choiceKeys.chosen, lang);
    localStorage.removeItem(choiceKeys.dismissed);
  } catch {
    // Without storage the choice lasts as long as its page.
  }
}
