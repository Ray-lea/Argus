import { posix } from "node:path";
import { pathOf, type DocsPage } from "./source";
import { development, developmentEn, origin, repo, stable, stableEn, type Edition } from "./site";

export type DocsLang = "zh" | "en";

export const docsLangOf = (page: DocsPage): DocsLang =>
  page.data.source.startsWith("docs-en/") ? "en" : "zh";

export const editionOf = (page: DocsPage, docsLang: DocsLang = docsLangOf(page)): Edition => {
  const isDev = page.slugs[0] === "dev";
  if (docsLang === "en") return isDev ? developmentEn : stableEn;
  return isDev ? development : stable;
};

// Documents link to each other and to repository files with paths relative to
// docs/ (or docs-en/). Other documents open in the same edition; any other file opens on
// GitHub at the commit the edition was built from.
export function resolveHref(edition: Edition, source: string, href?: string) {
  if (!href || /^(?:[a-z][\w+.-]*:|\/|#)/i.test(href)) return href;
  const [target, hash] = href.split(/#(.*)/s);
  const file = posix.normalize(posix.join(posix.dirname(source), decodeURIComponent(target)));
  const route = edition.routes[file];
  return (
    (route ?? repo + "/blob/" + edition.ref + "/" + file.replace(/\/$/, "")) +
    (hash ? "#" + hash : "")
  );
}

// The page's Markdown on GitHub, at the commit it was built from.
export const githubUrl = (edition: Edition, source: string) =>
  repo + "/blob/" + (edition.corrected?.[source] ?? edition.ref) + "/" + source;

export const markdownUrl = (page: DocsPage, docsLang: DocsLang = docsLangOf(page)) =>
  "/llms.mdx" + pathOf(page, docsLang) + "content.md";

// A development page that the stable edition also has points search engines
// at the stable one, which describes the released version; pages only in
// development stand on their own until the next release.
export const canonicalPath = (page: DocsPage, docsLang: DocsLang = docsLangOf(page)) => {
  const isDev = page.slugs[0] === "dev";
  const stableEdition = docsLang === "en" ? stableEn : stable;
  return (isDev && stableEdition.routes[page.data.source]) || pathOf(page, docsLang);
};

// The description of an edition's home, as its subtitle reads.
export const editionSummary = (edition: Edition, docsLang: DocsLang = "zh") => {
  if (docsLang === "en") {
    return edition === developmentEn
      ? "Latest documentation on the main branch, including unreleased changes."
      : "User guide, development guide, architecture and design notes published with " + edition.label.replace("Stable ", "") + ".";
  }
  return edition === development
    ? "main 分支上的最新文档，包含尚未发布的改动。"
    : "与 " + edition.label.replace("稳定版 ", "") + " 一同发布的使用指南、开发指南、架构与设计说明。";
};

export const isDocsHome = (page: DocsPage) =>
  page.data.source === "docs/README.md" || page.data.source === "docs-en/README.md";

export const pageDescription = (page: DocsPage, docsLang: DocsLang = docsLangOf(page)) =>
  isDocsHome(page) ? editionSummary(editionOf(page, docsLang), docsLang) : page.data.description;

// The page's Markdown below its title, for language models and "Copy Markdown":
// links resolved to absolute addresses, headings without the [#id] that sets their anchors,
// and a <picture> (an image for each theme) as its light image.
export async function markdownBody(page: DocsPage, docsLang: DocsLang = docsLangOf(page)) {
  const edition = editionOf(page, docsLang);
  return (await page.data.getText("processed"))
    .replace(/^(#{1,6} .*?) \[#[^\]\n]+\]$/gm, "$1")
    .replace(/<picture>\s*<source [^>]*>\s*<img src="([^"]+)" alt="([^"]*)">\s*<\/picture>/g, "![$2]($1)")
    .replace(/(!\[[^\]\n]*)?(\]\()([^)\s]+)(\))/g, (_, image = "", open, href: string, close) => {
      let resolved = resolveHref(edition, page.data.source, href) ?? href;
      if (resolved.startsWith("#")) resolved = pathOf(page, docsLang) + resolved;
      // An image links to the file itself rather than its page on GitHub.
      if (image) resolved = resolved.replace(repo + "/blob/", repo + "/raw/");
      return image + open + (resolved.startsWith("/") ? origin + resolved : resolved) + close;
    });
}

export function articleSchema(page: DocsPage, docsLang: DocsLang = docsLangOf(page)) {
  const url = origin + pathOf(page, docsLang);
  return {
    "@context": "https://schema.org",
    "@type": "TechArticle",
    "@id": url + "#article",
    headline: page.data.heading,
    description: pageDescription(page, docsLang),
    url,
    inLanguage: docsLang === "en" ? "en-US" : "zh-CN",
    dateModified: page.data.updated || undefined,
    isPartOf: { "@id": origin + "/#website" },
    about: { "@id": origin + "/#software" },
  };
}

export function pageTitle(page: DocsPage, docsLang: DocsLang = docsLangOf(page)) {
  const edition = editionOf(page, docsLang);
  if (docsLang === "en") {
    const name = isDocsHome(page) ? "Argus Docs" : page.data.heading;
    return name + (edition === developmentEn ? " · Development" : "") + (name === "Argus Docs" ? "" : " · Argus Docs");
  }
  const name = isDocsHome(page) ? "Argus 文档" : page.data.heading;
  return name + (edition === development ? " · 开发版" : "") + (name === "Argus 文档" ? "" : " · Argus 文档");
}

export function breadcrumbSchema(page: DocsPage, docsLang: DocsLang = docsLangOf(page)) {
  const edition = editionOf(page, docsLang);
  const items = [
    { name: "Argus", item: origin + (docsLang === "en" ? "/en/" : "/") },
    { name: edition.label, item: origin + edition.base },
  ];
  if (!isDocsHome(page))
    items.push({ name: page.data.heading, item: origin + pathOf(page, docsLang) });
  return {
    "@context": "https://schema.org",
    "@type": "BreadcrumbList",
    itemListElement: items.map((entry, i) => ({ "@type": "ListItem", position: i + 1, ...entry })),
  };
}
