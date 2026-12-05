import { createFromSource } from "fumadocs-core/search/server";
import { pathOf, source } from "@/lib/source";

export type Edition = "stable" | "dev";

export const editionOf = (slugs: string[]): Edition => (slugs[0] === "dev" ? "dev" : "stable");

// Each edition is exported to its own file (app/docs-search/), so the dialog
// downloads and loads only the edition it searches.
export function editionIndex(edition: Edition) {
  const pages = {
    ...source,
    getPages: (language?: string) => source.getPages(language).filter((page) => editionOf(page.slugs) === edition),
  };
  return createFromSource(pages, {
    language: "multilingual",
    // Results rank by score and group by page, nothing sorts by a field: leave
    // out the sorting data, about a quarter of the file.
    sort: { enabled: false },
    buildIndex: async (page) => ({
      id: pathOf(page),
      url: pathOf(page),
      title: page.data.heading,
      description: page.data.description,
      structuredData: await page.data.structuredData(),
      tag: edition,
    }),
  }).staticGET;
}
