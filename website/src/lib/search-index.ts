import { readdir, readFile } from "node:fs/promises";
import { join } from "node:path";
import type { Node, Root } from "fumadocs-core/page-tree";
import GithubSlugger from "github-slugger";
import { development, developmentEn, stable, stableEn, type Edition as SiteEdition } from "@/lib/site";

export type Edition = "stable" | "dev" | "en-stable" | "en-dev";

// [headingId, headingTitle, paragraphs[]]
export type CompactSearchSection = [string, string, string[]];
// [url, title, breadcrumbs, sections]
export type CompactSearchPage = [string, string, string[], CompactSearchSection[]];

export type CompactSearchIndex = {
  v: 1;
  edition: Edition;
  pages: CompactSearchPage[];
};

export const editionOf = (slugs: string[], docsLang: "zh" | "en" = "zh"): Edition => {
  const isDev = slugs[0] === "dev";
  if (docsLang === "en") return isDev ? "en-dev" : "en-stable";
  return isDev ? "dev" : "stable";
};

// A table's rule row ("| --- | :--: |").
const TABLE_RULE = /\|(?:\s*:?-+:?\s*\|)+/;

// Inline Markdown outside code spans: links and images keep their text, strong
// emphasis and HTML tags go. Only ASCII tag names count as HTML, so a
// placeholder such as <版本> stays.
const plainInline = (text: string) =>
  text
    .replace(/\*\*([^*\n]+)\*\*/g, "$1")
    .replace(/<\/?[a-zA-Z][\w-]*(?:\s[^<>]*)?\/?>/g, " ")
    .replace(/\\([\\`*_{}[\]()#+\-.!|<>])/g, "$1");

// Strip Markdown syntax so compact snippets render cleanly as plain text while
// keeping every searchable word intact. Fumadocs' structured data gives each
// table row together with its header and rule ("| a | b | | --- | --- | | 1 | 2 |")
// and keeps a quote's markers ("> [!NOTE] > …").
function cleanSnippet(raw: string): string {
  let text = raw.trim();
  const rule = TABLE_RULE.exec(text);
  if (text.startsWith("|") && rule)
    text = text
      .slice(rule.index + rule[0].length)
      .split(/(?<!\\)\|/)
      .map((cell) => cell.trim().replace(/\\\|/g, "|"))
      .filter(Boolean)
      .join(" · ");
  else if (text.startsWith(">")) text = text.replace(/^>\s*(?:\[![A-Za-z]+\]\s*)?(?:>\s*)?/, "").replace(/\s>(?:\s+|$)/g, " ");
  text = text.replace(/!\[([^\]]*)\]\([^)]*\)/g, "$1").replace(/\[([^\]]+)\]\([^)]*\)/g, "$1");
  // Code spans keep what they say (`Argus_<版本>_x64.exe`); the rest loses its markup.
  return text
    .split(/(`+)([^`]*?)\1/)
    .map((part, i) => (i % 3 === 0 ? plainInline(part) : i % 3 === 2 ? part : ""))
    .join("")
    .replace(/\s+/g, " ")
    .trim();
}

function parseFrontmatter(raw: string): { front: Record<string, string>; body: string } {
  const normalized = raw.replace(/\r\n/g, "\n");
  const match = /^---\n([\s\S]*?)\n---\n*/.exec(normalized);
  if (!match) return { front: {}, body: normalized };
  const front: Record<string, string> = {};
  for (const line of match[1].split("\n")) {
    const colon = line.indexOf(":");
    if (colon <= 0) continue;
    const key = line.slice(0, colon).trim();
    const val = line.slice(colon + 1).trim();
    try {
      const parsed = JSON.parse(val);
      if (typeof parsed === "string") front[key] = parsed;
    } catch {
      front[key] = val.replace(/^["']|["']$/g, "");
    }
  }
  return { front, body: normalized.slice(match[0].length) };
}

function sectionsFromBody(body: string, description: string): CompactSearchSection[] {
  const slugger = new GithubSlugger();
  const sections: CompactSearchSection[] = [];
  let currentId = "";
  let currentTitle = "";
  let paragraphs: string[] = [];
  let buffer: string[] = [];
  let fence = "";

  const flushParagraph = () => {
    if (!buffer.length) return;
    const text = cleanSnippet(buffer.join(" "));
    buffer = [];
    if (text) paragraphs.push(text);
  };
  const flushSection = () => {
    flushParagraph();
    if (currentTitle || paragraphs.length) sections.push([currentId, currentTitle, paragraphs]);
    paragraphs = [];
  };

  for (const line of body.split("\n")) {
    const fenceMatch = /^ {0,3}(`{3,}|~{3,})(.*)$/.exec(line);
    if (fence) {
      if (fenceMatch && fenceMatch[1][0] === fence[0] && fenceMatch[1].length >= fence.length && !fenceMatch[2].trim())
        fence = "";
      continue;
    }
    if (fenceMatch) {
      flushParagraph();
      fence = fenceMatch[1];
      continue;
    }
    const headingMatch = /^(#{1,6})\s+(.+?)\s*$/.exec(line);
    if (headingMatch) {
      flushSection();
      const rawHeading = headingMatch[2].replace(/\s*\[#([^\]]+)\]\s*$/, "");
      const explicitId = /\s*\[#([^\]]+)\]\s*$/.exec(headingMatch[2])?.[1];
      const title = cleanSnippet(rawHeading);
      currentId = explicitId ?? slugger.slug(title);
      currentTitle = title;
      continue;
    }
    const trimmed = line.trim();
    if (!trimmed || /^[-*_]{3,}$/.test(trimmed) || /^\|?[\s:-]+(?:\|[\s:-]+)+\|?$/.test(trimmed)) {
      flushParagraph();
      continue;
    }
    if (/^[-*+]\s+/.test(trimmed) || /^\d+\.\s+/.test(trimmed) || trimmed.startsWith("|")) {
      flushParagraph();
      const item = cleanSnippet(trimmed.replace(/^[-*+]\s+|^\d+\.\s+/, "").replace(/\|/g, " "));
      if (item) paragraphs.push(item);
      continue;
    }
    buffer.push(trimmed.replace(/^>\s*/, ""));
  }
  flushSection();

  const desc = description ? cleanSnippet(description) : "";
  if (desc) {
    const first = sections[0];
    if (first && first[0] === "" && first[1] === "") {
      if (!first[2].length || !first[2][0].startsWith(desc.replace(/…$/, ""))) first[2].unshift(desc);
    } else {
      sections.unshift(["", "", [desc]]);
    }
  }
  return sections;
}

function devBreadcrumbs(ed: SiteEdition): Map<string, string[]> {
  const map = new Map<string, string[]>();
  map.set(ed.base, [ed.label]);
  for (const group of ed.nav) {
    for (const item of group.items) {
      map.set(item.path, [ed.label, group.label]);
      for (const child of item.children ?? []) {
        map.set(child.path, [ed.label, group.label, item.label]);
      }
    }
  }
  return map;
}

// Lightweight raw-Markdown indexer used only in `next dev` without importing
// `@/lib/source` (fumadocs-mdx), avoiding spawning 10-20 esbuild/Node workers.
async function buildDevEditionIndex(edition: Edition): Promise<CompactSearchIndex> {
  const isEn = edition.startsWith("en-");
  const isDev = edition.endsWith("dev");
  const ed = isEn ? (isDev ? developmentEn : stableEn) : isDev ? development : stable;
  const crumbs = devBreadcrumbs(ed);
  const rootDir = join(process.cwd(), "content", isEn ? "docs-en" : "docs", ed.folder);
  const entries = await readdir(rootDir, { recursive: true });
  const mdFiles = entries.filter((f) => f.endsWith(".md")).sort();
  const pages: CompactSearchPage[] = [];
  await Promise.all(
    mdFiles.map(async (rel) => {
      const raw = await readFile(join(rootDir, rel), "utf8").catch(() => "");
      if (!raw) return;
      const { front, body } = parseFrontmatter(raw);
      const url = (front.source && ed.routes[front.source]) || ed.base;
      const title = front.heading || front.title || url;
      pages.push([url, title, crumbs.get(url) ?? [ed.label], sectionsFromBody(body, front.description ?? "")]);
    }),
  );
  pages.sort((a, b) => a[0].localeCompare(b[0]));
  return { v: 1, edition, pages };
}

const devCache = new Map<Edition, { at: number; payload: CompactSearchIndex }>();

function breadcrumbsMap(tree: Root): Map<string, string[]> {
  const map = new Map<string, string[]>();
  const rootLabel = typeof tree.name === "string" ? [tree.name] : [];
  const walk = (nodes: Node[], trail: string[]) => {
    let section: string | null = null;
    for (const node of nodes) {
      if (node.type === "separator") {
        section = typeof node.name === "string" ? node.name : null;
        continue;
      }
      const base = section ? [...trail, section] : trail;
      if (node.type === "page") {
        const normalized = node.url.endsWith("/") ? node.url : node.url + "/";
        map.set(normalized, base);
        continue;
      }
      if (node.type === "folder") {
        const next = typeof node.name === "string" ? [...base, node.name] : base;
        if (node.index) {
          const normalized = node.index.url.endsWith("/") ? node.index.url : node.index.url + "/";
          map.set(normalized, base);
        }
        walk(node.children, next);
      }
    }
  };
  walk(tree.children, rootLabel);
  return map;
}

// Each edition is exported to its own compact JSON file (app/docs-search/),
// indexed off the main thread in search.worker.ts.
export function editionIndex(edition: Edition) {
  return async () => {
    if (process.env.NODE_ENV !== "production") {
      const hit = devCache.get(edition);
      if (hit && Date.now() - hit.at < 5000) return Response.json(hit.payload);
      const payload = await buildDevEditionIndex(edition);
      devCache.set(edition, { at: Date.now(), payload });
      return Response.json(payload);
    }

    const { pathOf, source, sourceEn } = await import("@/lib/source");
    const isEn = edition.startsWith("en-");
    const docsLang = isEn ? "en" : "zh";
    const activeSource = isEn ? sourceEn : source;
    const crumbs = breadcrumbsMap(activeSource.getPageTree());
    const editionPages = activeSource.getPages().filter((page) => editionOf(page.slugs, docsLang) === edition);
    const pages: CompactSearchPage[] = [];

    for (const page of editionPages) {
      const url = pathOf(page, docsLang);
      const data = await page.data.structuredData();
      const headingTitles = new Map<string, string>();
      const sectionOrder: string[] = [];
      const sectionTexts = new Map<string, string[]>();

      for (const h of data.headings) {
        headingTitles.set(h.id, cleanSnippet(h.content));
        if (!sectionTexts.has(h.id)) {
          sectionOrder.push(h.id);
          sectionTexts.set(h.id, []);
        }
      }

      const intro: string[] = [];
      for (const item of data.contents) {
        const text = cleanSnippet(item.content);
        if (!text) continue;
        const headingId = item.heading ?? "";
        if (!headingId) {
          intro.push(text);
        } else {
          let list = sectionTexts.get(headingId);
          if (!list) {
            list = [];
            sectionOrder.push(headingId);
            sectionTexts.set(headingId, list);
          }
          list.push(text);
        }
      }

      const desc = page.data.description ? cleanSnippet(page.data.description) : "";
      if (desc && (!intro.length || !intro[0].startsWith(desc.replace(/…$/, "")))) {
        intro.unshift(desc);
      }

      const sections: CompactSearchSection[] = [];
      if (intro.length) sections.push(["", "", intro]);
      for (const id of sectionOrder) {
        const title = headingTitles.get(id) ?? "";
        const texts = sectionTexts.get(id) ?? [];
        if (title || texts.length) sections.push([id, title, texts]);
      }

      pages.push([url, page.data.heading, crumbs.get(url) ?? [], sections]);
    }

    const payload: CompactSearchIndex = { v: 1, edition, pages };
    return Response.json(payload);
  };
}
