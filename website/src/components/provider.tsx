"use client";
import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import type { Language } from "@/lib/languages";
import type { Messages } from "@/lib/translate";
import SearchDialog from "./search";
import { LocaleProvider } from "./site/LocaleProvider";
import { StableTitle } from "./stable-title";

export type ThemeChoice = "system" | "light" | "dark";

const STORAGE_KEY = "argus-theme";

function readStoredTheme(): ThemeChoice {
  try {
    const v = localStorage.getItem(STORAGE_KEY);
    return v === "light" || v === "dark" || v === "system" ? v : "system";
  } catch {
    return "system";
  }
}

function applyResolvedTheme(choice: ThemeChoice) {
  const root = document.documentElement;
  const resolved = choice === "system" ? (matchMedia("(prefers-color-scheme: dark)").matches ? "dark" : "light") : choice;
  if (root.getAttribute("data-theme") !== resolved) root.setAttribute("data-theme", resolved);
  root.classList.remove(resolved === "dark" ? "light" : "dark");
  root.classList.add(resolved);
  root.style.colorScheme = resolved;
}

const ThemeContext = createContext<{ theme: ThemeChoice; setTheme: (next: ThemeChoice) => void }>({
  theme: "system",
  setTheme: () => {},
});

export function useSiteTheme() {
  return useContext(ThemeContext);
}

const SearchContext = createContext<{
  open: boolean;
  setOpenSearch: (open: boolean) => void;
  setDocsOwned: (owned: boolean) => void;
}>({
  open: false,
  setOpenSearch: () => {},
  setDocsOwned: () => {},
});

export function useSiteSearch() {
  return useContext(SearchContext);
}

// While the page takes another theme, nothing transitions: colours change at
// once, as they did with next-themes' disableTransitionOnChange.
function QuietThemeSwitch({ onExternalChange }: { onExternalChange: () => void }) {
  useEffect(() => {
    const root = document.documentElement;
    let last = root.getAttribute("data-theme");
    const observer = new MutationObserver(() => {
      const now = root.getAttribute("data-theme");
      if (now === last) return;
      last = now;
      onExternalChange();
      const style = document.createElement("style");
      style.textContent = "*,*::before,*::after{transition:none!important}";
      document.head.append(style);
      requestAnimationFrame(() => requestAnimationFrame(() => style.remove()));
    });
    observer.observe(root, { attributes: true, attributeFilter: ["data-theme"] });
    return () => observer.disconnect();
  }, [onExternalChange]);
  return null;
}

export function Provider({ lang, messages, children }: { lang: Language; messages: Messages; children: ReactNode }) {
  const [theme, setThemeState] = useState<ThemeChoice>("system");
  const [searchOpen, setSearchOpen] = useState(false);
  const docsOwned = useRef(false);

  const syncThemeFromStorage = useCallback(() => {
    setThemeState(readStoredTheme());
  }, []);

  useEffect(() => {
    const initial = readStoredTheme();
    setThemeState(initial);
    applyResolvedTheme(initial);
    const mq = matchMedia("(prefers-color-scheme: dark)");
    const onMedia = () => {
      if (readStoredTheme() === "system") applyResolvedTheme("system");
    };
    const onStorage = (event: StorageEvent) => {
      if (event.key !== STORAGE_KEY) return;
      const next = readStoredTheme();
      setThemeState(next);
      applyResolvedTheme(next);
    };
    mq.addEventListener("change", onMedia);
    addEventListener("storage", onStorage);
    return () => {
      mq.removeEventListener("change", onMedia);
      removeEventListener("storage", onStorage);
    };
  }, []);

  const setTheme = useCallback((next: ThemeChoice) => {
    try {
      localStorage.setItem(STORAGE_KEY, next);
    } catch {
      // Ignore private-mode storage errors.
    }
    setThemeState(next);
    applyResolvedTheme(next);
  }, []);

  const setDocsOwned = useCallback((owned: boolean) => {
    docsOwned.current = owned;
    if (owned) setSearchOpen(false);
  }, []);

  // Global Ctrl/Cmd+K on marketing pages (docs mounts its own Fumadocs SearchProvider).
  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (docsOwned.current) return;
      if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === "k") {
        event.preventDefault();
        setSearchOpen((prev) => !prev);
      }
    };
    document.addEventListener("keydown", onKeyDown);
    return () => document.removeEventListener("keydown", onKeyDown);
  }, []);

  const themeValue = useMemo(() => ({ theme, setTheme }), [theme, setTheme]);
  const searchValue = useMemo(
    () => ({ open: searchOpen, setOpenSearch: setSearchOpen, setDocsOwned }),
    [searchOpen, setDocsOwned],
  );

  return (
    <ThemeContext value={themeValue}>
      <SearchContext value={searchValue}>
        <LocaleProvider lang={lang} messages={messages}>
          <StableTitle />
          <QuietThemeSwitch onExternalChange={syncThemeFromStorage} />
          <SearchDialog open={searchOpen} onOpenChange={setSearchOpen} standalone />
          {children}
        </LocaleProvider>
      </SearchContext>
    </ThemeContext>
  );
}
