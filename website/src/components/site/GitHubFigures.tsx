"use client";
import { useSyncExternalStore } from "react";
import { dateLocale, type Language } from "@/lib/languages";
import { compact, shortDate, type Figures } from "@/lib/repository";
import { Icon } from "./Icon";

// The repository's stars and forks, kept current. Pages carry the figures the
// build fetched; once a page shows them, the browser asks GitHub for the
// current ones and keeps them for the pages that follow. Without GitHub (no
// network, blocked or rate limited) the pages keep the newest figures they
// have. GitHub serves the figures with a one-minute cache, so pages within a
// minute of the last answer do not ask again.
const api = "https://api.github.com/repos/Ray-lea/Argus";
const key = "argus-github";
const fresh = 60_000;

let live: Figures | null = null;
let restored = false;
let asked = 0;
const listeners = new Set<() => void>();

const valid = (n: unknown): n is number => Number.isSafeInteger(n) && (n as number) >= 0;
const figures = (value: unknown): Figures | null => {
  const { stars, forks, checked } = (value ?? {}) as Partial<Figures>;
  return valid(stars) && valid(forks) && typeof checked === "string" && !Number.isNaN(Date.parse(checked)) ? { stars, forks, checked } : null;
};
const newer = (a: Figures | null, b: Figures | null) => (!a ? b : !b ? a : Date.parse(a.checked) >= Date.parse(b.checked) ? a : b);

function publish(next: Figures) {
  live = newer(live, next);
  listeners.forEach((listener) => listener());
}

function refresh() {
  if (!restored) {
    restored = true;
    try {
      const stored = figures(JSON.parse(localStorage.getItem(key) ?? "null"));
      if (stored) {
        publish(stored);
        asked = Date.parse(stored.checked);
      }
    } catch {
      // Without storage every page asks GitHub once.
    }
  }
  const now = Date.now();
  if (now - asked < fresh) return;
  asked = now;
  // Only the request itself reaches GitHub: no cookies, no page address.
  fetch(api, { credentials: "omit", referrerPolicy: "no-referrer" })
    .then((response) => (response.ok ? response.json() : null))
    .then((info) => {
      const next = figures({ stars: info?.stargazers_count, forks: info?.forks_count, checked: new Date().toISOString() });
      if (!next) return;
      publish(next);
      try {
        localStorage.setItem(key, JSON.stringify(next));
      } catch {}
    })
    .catch(() => {});
}

function subscribe(listener: () => void) {
  listeners.add(listener);
  refresh();
  return () => listeners.delete(listener);
}

// The build's figures until newer ones arrive; the server and hydration render the build's.
function useFigures(built: Figures | null) {
  return newer(
    useSyncExternalStore(subscribe, () => live, () => null),
    built,
  );
}

export function GitHubCount({ built, field = "stars", full = false, lang }: { built: Figures | null; field?: "stars" | "forks"; full?: boolean; lang: Language }) {
  const n = useFigures(built)?.[field];
  return n === undefined ? null : full ? n.toLocaleString(dateLocale(lang)) : compact(n);
}

export function GitHubChecked({ built, lang }: { built: Figures | null; lang: Language }) {
  const figures = useFigures(built);
  if (!figures) return null;
  // The build's date as the page carries it (the same on server and client);
  // figures the browser fetched, by the visitor's own calendar.
  const at = new Date(figures.checked);
  return shortDate(figures === built ? figures.checked.slice(0, 10) : `${at.getFullYear()}-${at.getMonth() + 1}-${at.getDate()}`, lang);
}

// The header's GitHub link with its star count, the way open-source sites show it.
export function GitHubBadge({ built, href, unit }: { built: Figures | null; href: string; unit: string }) {
  const stars = useFigures(built)?.stars;
  return (
    <a className="tool gh-stars" href={href} aria-label={stars === undefined ? "GitHub" : "GitHub · " + stars + " " + unit}>
      <span className="gh-mark">
        <Icon name="github" size={16} />
      </span>
      {stars !== undefined && (
        <span className="figures gh-count">
          <span className="gh-star">
            <Icon name="star" size={12} />
          </span>
          {compact(stars)}
        </span>
      )}
    </a>
  );
}
