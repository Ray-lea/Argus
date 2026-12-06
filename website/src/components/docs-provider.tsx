"use client";
import { RootProvider } from "fumadocs-ui/provider/next";
import { useEffect, type ReactNode } from "react";
import { chineseDocsLabels } from "@/lib/document-labels";
import { DocsProseDelegate } from "./docs-prose-delegate";
import { useSiteSearch } from "./provider";
import DocsSearch from "./search-dialog";
import { DocsLink } from "./site/DocsLink";

const DOCS_THEME = {
  attribute: ["class", "data-theme"] as ["class", "data-theme"],
  storageKey: "argus-theme",
  defaultTheme: "system",
  enableSystem: true,
  disableTransitionOnChange: false,
  hotKey: false as const,
};
// Mount DocsSearch directly inside /docs/** (where @base-ui/react and fumadocs-ui
// are already loaded) so Base UI's `dialogHandle` is always bound to `<Dialog.Root>`
// and clicking the sidebar "搜索文档" trigger opens the dialog immediately.
const DOCS_SEARCH = { SearchDialog: DocsSearch };
const DOCS_COMPONENTS = { Link: DocsLink };
const DOCS_I18N = { locale: "zh", translations: chineseDocsLabels };

// Mounts Fumadocs' RootProvider strictly inside /docs/** so marketing pages
// never download @base-ui/react or fumadocs-ui on initial load.
export function DocsProvider({ children }: { children: ReactNode }) {
  const { setDocsOwned } = useSiteSearch();
  useEffect(() => {
    setDocsOwned(true);
    return () => setDocsOwned(false);
  }, [setDocsOwned]);
  return (
    <RootProvider theme={DOCS_THEME} search={DOCS_SEARCH} components={DOCS_COMPONENTS} i18n={DOCS_I18N}>
      <DocsProseDelegate />
      {children}
    </RootProvider>
  );
}
