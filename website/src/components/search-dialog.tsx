"use client";
import { experimental_useSearch as useSearch } from "fumadocs-core/search/client";
import { staticClient } from "fumadocs-core/search/client/orama-static";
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
import { usePathname } from "next/navigation";
import { useCallback, useEffect, useState } from "react";
import { create } from "zbsearch";
import type { Edition } from "@/lib/search-index";
import { useSiteCopy } from "./site/LocaleProvider";

// The index is built with Intl.Segmenter word breaks; queries must be split the same way.
const initDB = () => create({ schema: { _: "string" }, language: "multilingual" });
// Each edition has its own index (app/docs-search/), loaded on its first search.
const indexOf = (edition: Edition) => "/docs-search/" + edition + ".json";
const editions = {
  stable: staticClient({ from: indexOf("stable"), initDB }),
  dev: staticClient({ from: indexOf("dev"), initDB }),
};

export default function DocsSearch(props: SharedProps) {
  const words = useSiteCopy({ zh: { search: "搜索文档，例如 特权服务、快捷键、显存", stable: "稳定版", dev: "开发版", select: "选择", open: "打开" }, en: { search: "Search documentation in Simplified Chinese", stable: "Stable", dev: "Development", select: "Select", open: "Open" } });
  const path = usePathname();
  const current: Edition = path === "/docs/dev" || path.startsWith("/docs/dev/") ? "dev" : "stable";
  const [edition, setEdition] = useState<string | undefined>(current);
  // Each time the dialog opens it searches the edition being read, and starts
  // downloading its index while the visitor types.
  useEffect(() => {
    if (!props.open) return;
    setEdition(current);
    fetch(indexOf(current))
      .then((response) => response.blob())
      .catch(() => {});
  }, [props.open, current]);
  // Without a filter both editions are searched, the one being read first.
  const run = useCallback(async (query: string) => {
    const order: Edition[] = edition === "stable" || edition === "dev" ? [edition] : current === "dev" ? ["dev", "stable"] : ["stable", "dev"];
    return (await Promise.all(order.map((name) => editions[name].search(query)))).flat();
  }, [edition, current]);
  const search = useSearch(run);
  return (
    <SearchDialog {...search} {...props}>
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
            <TagsListItem value="stable">{words.stable}</TagsListItem>
            <TagsListItem value="dev">{words.dev}</TagsListItem>
          </TagsList>
          <span className="ms-auto text-xs text-fd-muted-foreground">
            <kbd>↑</kbd> <kbd>↓</kbd> {words.select} · <kbd>Enter</kbd> {words.open}
          </span>
        </SearchDialogFooter>
      </SearchDialogContent>
    </SearchDialog>
  );
}
