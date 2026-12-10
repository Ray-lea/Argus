"use client";
import { NextProvider } from "fumadocs-core/framework/next";
import {
  SearchDialog,
  SearchDialogClose,
  SearchDialogContent,
  SearchDialogFooter,
  SearchDialogHeader,
  SearchDialogIcon,
  SearchDialogInput,
  SearchDialogList,
  SearchDialogOverlay,
  TagsList,
  TagsListItem,
  type SharedProps,
} from "fumadocs-ui/components/dialog/search";
import { I18nProvider } from "fumadocs-ui/contexts/i18n";
import { usePathname } from "next/navigation";
import { useCallback, useEffect, useMemo, useRef, useState, type ComponentProps } from "react";
import { chineseDocsLabels } from "@/lib/document-labels";
import { languageInfo } from "@/lib/languages";
import type { Edition } from "@/lib/search-index";
import { translate } from "@/lib/translate";
import type { SearchResultItem, SearchWorkerRequest, SearchWorkerResponse } from "./search.worker";
import { DocsLink } from "./site/DocsLink";
import { useSiteCopy, useSiteLocale } from "./site/LocaleProvider";

const IS_PROD = process.env.NODE_ENV === "production";

const SEARCH_COPY = {
  zh: {
    search: "搜索文档，例如 特权服务、快捷键、显存",
    stable: "稳定版",
    dev: "开发版",
    select: "选择",
    open: "打开",
  },
  en: {
    search: "Search docs, e.g. privileged service, shortcuts, VRAM",
    stable: "Stable",
    dev: "Development",
    select: "Select",
    open: "Open",
  },
};

let sharedWorker: Worker | null = null;
let nextRequestId = 1;
const pending = new Map<number, { resolve: (results: SearchResultItem[]) => void; reject: (error: Error) => void }>();

function getWorker(): Worker | null {
  if (typeof Worker === "undefined") return null;
  if (!sharedWorker) {
    const worker = new Worker(new URL("./search.worker.ts", import.meta.url));
    worker.addEventListener("message", (event: MessageEvent<SearchWorkerResponse>) => {
      const msg = event.data;
      if (msg?.type !== "results") return;
      const request = pending.get(msg.id);
      if (!request) return;
      pending.delete(msg.id);
      if (msg.error) request.reject(new Error(msg.error));
      else request.resolve(msg.results);
    });
    // A worker that fails to load (say its chunk is gone after a release while
    // the page stayed open) answers nothing: fail what waits and start over next time.
    worker.addEventListener("error", () => {
      if (sharedWorker === worker) sharedWorker = null;
      for (const request of pending.values()) request.reject(new Error("Search worker failed"));
      pending.clear();
    });
    sharedWorker = worker;
  }
  return sharedWorker;
}

function warmEdition(edition: Edition) {
  const worker = getWorker();
  if (!worker) return;
  const req: SearchWorkerRequest = { type: "warm", edition };
  worker.postMessage(req);
}

function queryWorker(query: string, editions: Edition[]): Promise<SearchResultItem[]> {
  const worker = getWorker();
  if (!worker) return Promise.reject(new Error("Search needs Web Workers"));
  const id = nextRequestId++;
  return new Promise((resolve, reject) => {
    pending.set(id, { resolve, reject });
    const req: SearchWorkerRequest = { type: "search", id, query, editions };
    worker.postMessage(req);
  });
}

type DocsSearchProps = Omit<SharedProps, "dialogHandle"> & {
  dialogHandle?: SharedProps["dialogHandle"];
  standalone?: boolean;
};

export default function DocsSearch({ standalone, ...props }: DocsSearchProps) {
  const words = useSiteCopy(SEARCH_COPY);
  const { lang, messages } = useSiteLocale();
  // Fumadocs' own strings in the dialog (no results, search failed, the close
  // button's label), keyed as it looks them up: the English text followed by
  // notes naming the component. Other languages take them from the site catalog.
  const labels = useMemo(
    () =>
      lang === "zh"
        ? { locale: "zh", translations: chineseDocsLabels }
        : {
            locale: languageInfo(lang).tag,
            translations: Object.fromEntries(Object.keys(chineseDocsLabels).map((key) => [key, translate(messages, key.split("(")[0])])),
          },
    [lang, messages],
  );
  const path = usePathname();
  const useEnDocs =
    path === "/en/docs" ||
    path.startsWith("/en/docs/") ||
    (!path.startsWith("/docs/") && lang !== "zh" && lang !== "zh-TW");
  const isDev =
    path === "/docs/dev" ||
    path.startsWith("/docs/dev/") ||
    path === "/en/docs/dev" ||
    path.startsWith("/en/docs/dev/");
  const stableId: Edition = useEnDocs ? "en-stable" : "stable";
  const devId: Edition = useEnDocs ? "en-dev" : "dev";
  const current: Edition = isDev ? devId : stableId;
  const [edition, setEdition] = useState<string | undefined>(current);
  const [search, setSearch] = useState("");
  const [isLoading, setIsLoading] = useState(false);
  const [data, setData] = useState<{ query: string; items: SearchResultItem[] } | undefined>(undefined);
  const [error, setError] = useState<Error | undefined>(undefined);
  const seqRef = useRef(0);

  // Each time the dialog opens, focus the current edition and warm its index in
  // the worker (deduplicated inside the worker, zero main-thread JSON parsing).
  useEffect(() => {
    if (!props.open) return;
    setEdition(current);
    warmEdition(current);
  }, [props.open, current]);

  // Pre-warm the current docs edition in the Web Worker during idle time in
  // production (static JSON file); in local `next dev`, warm only on dialog open
  // so navigating to `/docs/` never triggers background route compilation.
  useEffect(() => {
    if (standalone || !IS_PROD) return;
    let live = true;
    let timerId: ReturnType<typeof setTimeout> | undefined;
    let idleId: number | undefined;
    const warm = () => {
      if (live) warmEdition(current);
    };
    const schedule = () => {
      timerId = setTimeout(() => {
        if (!live) return;
        if (typeof requestIdleCallback === "function") idleId = requestIdleCallback(warm, { timeout: 2500 });
        else warm();
      }, 800);
    };
    if (document.readyState === "complete") schedule();
    else window.addEventListener("load", schedule, { once: true });
    return () => {
      live = false;
      window.removeEventListener("load", schedule);
      if (timerId !== undefined) clearTimeout(timerId);
      if (idleId !== undefined && typeof cancelIdleCallback === "function") cancelIdleCallback(idleId);
    };
  }, [standalone, current]);

  const onSearchChange = useCallback((value: string) => {
    setSearch(value);
    if (!value.trim()) {
      seqRef.current++;
      setIsLoading(false);
      setData(undefined);
      setError(undefined);
    }
  }, []);

  useEffect(() => {
    const trimmed = search.trim();
    if (!trimmed) return;
    const seq = ++seqRef.current;
    const order: Edition[] =
      edition === stableId || edition === devId
        ? [edition]
        : current === devId
          ? [devId, stableId]
          : [stableId, devId];
    setIsLoading(true);
    setError(undefined);
    queryWorker(trimmed, order)
      .then((items) => {
        if (seq !== seqRef.current) return;
        setData({ query: search, items });
        setIsLoading(false);
      })
      .catch((err: unknown) => {
        if (seq !== seqRef.current) return;
        setError(err instanceof Error ? err : new Error(String(err)));
        setIsLoading(false);
      });
  }, [search, edition, current]);

  const dialog = (
    <SearchDialog
      search={search}
      onSearchChange={onSearchChange}
      isLoading={isLoading}
      data={data as ComponentProps<typeof SearchDialog>["data"]}
      error={error}
      {...(props as SharedProps)}
    >
      <SearchDialogOverlay />
      <SearchDialogContent>
        <SearchDialogHeader>
          <SearchDialogIcon />
          <SearchDialogInput placeholder={words.search} />
          <SearchDialogClose />
        </SearchDialogHeader>
        <SearchDialogList />
        <SearchDialogFooter className="flex flex-row items-center gap-2">
          <TagsList tag={edition} onTagChange={setEdition} allowClear>
            <TagsListItem value={stableId}>{words.stable}</TagsListItem>
            <TagsListItem value={devId}>{words.dev}</TagsListItem>
          </TagsList>
          <span className="ms-auto text-xs text-fd-muted-foreground">
            <kbd>↑</kbd> <kbd>↓</kbd> {words.select} · <kbd>Enter</kbd> {words.open}
          </span>
        </SearchDialogFooter>
      </SearchDialogContent>
    </SearchDialog>
  );

  if (!standalone) return dialog;
  return (
    <NextProvider Link={DocsLink}>
      <I18nProvider locale={labels.locale} translations={labels.translations}>
        {dialog}
      </I18nProvider>
    </NextProvider>
  );
}
