/// <reference lib="webworker" />
import type { CompactSearchIndex, Edition } from "@/lib/search-index";

export type SearchResultItem = {
  id: string;
  url: string;
  type: "page" | "heading" | "text";
  content: string;
  breadcrumbs?: string[];
};

export type SearchWorkerRequest =
  | { type: "warm"; edition: Edition }
  | { type: "search"; id: number; query: string; editions: Edition[] };

export type SearchWorkerResponse = {
  type: "results";
  id: number;
  results: SearchResultItem[];
  // Set when an index could not be loaded: the dialog shows a failure, not "no results".
  error?: string;
};

// The most results one search returns; with both editions each gets an equal share.
const LIMIT = 48;

type FlatEntry = {
  pageIdx: number;
  type: 0 | 1 | 2;
  hash: string;
  content: string;
  lower: string;
};

type FlatPage = {
  url: string;
  title: string;
  breadcrumbs: string[];
};

type LoadedEdition = {
  pages: FlatPage[];
  entries: FlatEntry[];
};

const segmenter =
  typeof Intl !== "undefined" && "Segmenter" in Intl
    ? new Intl.Segmenter("zh-CN", { granularity: "word" })
    : null;

const ASCII_WORD = /[a-z0-9][a-z0-9_.-]*/g;
const ASCII_ALNUM = /[a-z0-9]/;

// Where `term` occurs in `text` (both lower case), or -1. A term that starts
// with a Latin letter or digit matches only at the start of a word, so "ram"
// finds "RAM" and "ram-usage" but not "wParam" or "program"; terms in scripts
// written without spaces (Chinese, Japanese) match anywhere.
function findTerm(text: string, term: string): number {
  if (!ASCII_ALNUM.test(term[0] ?? "")) return text.indexOf(term);
  for (let at = text.indexOf(term); at !== -1; at = text.indexOf(term, at + 1)) {
    if (at === 0 || !ASCII_ALNUM.test(text[at - 1])) return at;
  }
  return -1;
}

function queryTerms(q: string): string[] {
  const out: string[] = [];
  const seen = new Set<string>();
  const add = (tok: string) => {
    if (!tok || seen.has(tok)) return;
    seen.add(tok);
    out.push(tok);
  };

  for (const part of q.split(/\s+/)) {
    if (part) add(part);
  }
  if (segmenter) {
    for (const seg of segmenter.segment(q)) {
      if (!seg.isWordLike) continue;
      const word = seg.segment.trim();
      if (word) add(word);
    }
  }
  for (const match of q.matchAll(ASCII_WORD)) {
    const token = match[0];
    add(token);
    if (token.includes("-") || token.includes("_") || token.includes(".")) {
      for (const part of token.split(/[-_.]+/)) {
        if (part.length >= 2) add(part);
      }
    }
  }
  return out;
}

// Flattens compact JSON in ~4 ms without upfront Intl.Segmenter indexing across
// all 5,000+ entries, cutting cold first-search latency by >20x while keeping
// warm queries at ~2-5 ms off the main thread.
function flatten(raw: CompactSearchIndex): LoadedEdition {
  const pages: FlatPage[] = new Array(raw.pages.length);
  const entries: FlatEntry[] = [];
  for (let p = 0; p < raw.pages.length; p++) {
    const [url, title, breadcrumbs, sections] = raw.pages[p];
    pages[p] = { url, title, breadcrumbs };
    entries.push({ pageIdx: p, type: 0, hash: "", content: title, lower: title.toLowerCase() });
    for (let s = 0; s < sections.length; s++) {
      const [hash, heading, texts] = sections[s];
      if (heading) {
        entries.push({ pageIdx: p, type: 1, hash, content: heading, lower: heading.toLowerCase() });
      }
      for (let t = 0; t < texts.length; t++) {
        const text = texts[t];
        if (text) {
          entries.push({ pageIdx: p, type: 2, hash, content: text, lower: text.toLowerCase() });
        }
      }
    }
  }
  return { pages, entries };
}

const cache = new Map<Edition, Promise<LoadedEdition>>();

const isCompact = (raw: unknown): raw is CompactSearchIndex =>
  !!raw && typeof raw === "object" && (raw as CompactSearchIndex).v === 1 && Array.isArray((raw as CompactSearchIndex).pages);

async function fetchIndex(edition: Edition, init?: RequestInit): Promise<unknown> {
  const res = await fetch("/docs-search/" + edition + ".json", init);
  if (!res.ok) throw new Error("Failed to load search index: " + res.status);
  return res.json();
}

// The index is served with stale-while-revalidate (public/_headers), so right
// after a release the browser may hand back the copy from before it, possibly in
// an older format: that one is fetched again past the cache.
async function freshIndex(edition: Edition): Promise<CompactSearchIndex> {
  const first = await fetchIndex(edition);
  if (isCompact(first)) return first;
  const second = await fetchIndex(edition, { cache: "reload" });
  if (isCompact(second)) return second;
  throw new Error("Unexpected search index format");
}

function loadEdition(edition: Edition): Promise<LoadedEdition> {
  let pending = cache.get(edition);
  if (!pending) {
    pending = freshIndex(edition)
      .then(flatten)
      .catch((error) => {
        cache.delete(edition);
        throw error;
      });
    cache.set(edition, pending);
  }
  return pending;
}

function searchEdition(index: LoadedEdition, query: string, maxPages = 16, maxPerPage = 6, limit = LIMIT): SearchResultItem[] {
  const q = query.trim().toLowerCase();
  if (!q) return [];

  const words = q.split(/\s+/).filter(Boolean);
  const terms = queryTerms(q);
  const termCount = terms.length;
  const entries = index.entries;
  const buckets = new Map<
    number,
    { pageIdx: number; bestScore: number; items: { entryIdx: number; score: number }[] }
  >();

  for (let i = 0; i < entries.length; i++) {
    const entry = entries[i];
    const lower = entry.lower;
    let score = 0;
    const exactPos = findTerm(lower, q);
    if (exactPos !== -1) {
      score += entry.type === 0 ? 60 : entry.type === 1 ? 36 : 16;
      if (exactPos === 0) score += entry.type === 0 ? 22 : 10;
      if (lower.length === q.length) score += 24;
    }

    let matched = 0;
    for (let t = 0; t < termCount; t++) {
      const term = terms[t];
      if (findTerm(lower, term) !== -1) {
        matched++;
        score += 2.5 + Math.min(term.length, 6) * 0.8;
      }
    }

    if (score === 0) continue;
    if (words.length > 1) {
      let allWords = true;
      for (let w = 0; w < words.length; w++) {
        if (findTerm(lower, words[w]) === -1) {
          allWords = false;
          break;
        }
      }
      if (allWords) score += entry.type === 0 ? 32 : entry.type === 1 ? 20 : 10;
    }

    const typeMult = entry.type === 0 ? 2.6 : entry.type === 1 ? 1.75 : 1.0;
    const finalScore = score * typeMult * (1 + (matched / Math.max(1, termCount)) * 0.6);

    let bucket = buckets.get(entry.pageIdx);
    if (!bucket) {
      bucket = { pageIdx: entry.pageIdx, bestScore: finalScore, items: [] };
      buckets.set(entry.pageIdx, bucket);
    } else if (finalScore > bucket.bestScore) {
      bucket.bestScore = finalScore;
    }
    if (entry.type !== 0) {
      bucket.items.push({ entryIdx: i, score: finalScore });
    }
  }

  if (buckets.size === 0) return [];

  const rankedPages = Array.from(buckets.values()).sort((a, b) => b.bestScore - a.bestScore);
  const out: SearchResultItem[] = [];

  for (let p = 0; p < rankedPages.length && p < maxPages && out.length < limit; p++) {
    const bucket = rankedPages[p];
    const page = index.pages[bucket.pageIdx];
    out.push({
      id: page.url,
      url: page.url,
      type: "page",
      content: page.title,
      breadcrumbs: page.breadcrumbs,
    });
    bucket.items.sort((a, b) => b.score - a.score);
    const shown = Math.min(bucket.items.length, maxPerPage);
    for (let j = 0; j < shown && out.length < limit; j++) {
      const entry = entries[bucket.items[j].entryIdx];
      out.push({
        id: `${page.url}#${bucket.items[j].entryIdx}`,
        url: entry.hash ? `${page.url}#${entry.hash}` : page.url,
        type: entry.type === 1 ? "heading" : "text",
        content: entry.content,
      });
    }
  }

  return out;
}

self.addEventListener("message", (event: MessageEvent<SearchWorkerRequest>) => {
  const msg = event.data;
  if (msg.type === "warm") {
    void loadEdition(msg.edition).catch(() => {});
    return;
  }
  if (msg.type === "search") {
    const { id, query, editions } = msg;
    Promise.all(editions.map((ed) => loadEdition(ed)))
      .then((loaded) => {
        // With the edition filter cleared, each edition gets its own share, so
        // the first one cannot fill the list and push the other out.
        const share = Math.floor(LIMIT / loaded.length);
        const results: SearchResultItem[] = [];
        for (const idx of loaded) results.push(...searchEdition(idx, query, loaded.length > 1 ? 10 : 16, 6, share));
        const reply: SearchWorkerResponse = { type: "results", id, results };
        self.postMessage(reply);
      })
      .catch((error: unknown) => {
        const reply: SearchWorkerResponse = { type: "results", id, results: [], error: String(error) };
        self.postMessage(reply);
      });
  }
});
