import { markdownBody } from "@/lib/docs";
import { about, chapterPages, origin, stable, stableEn } from "@/lib/site";
import { pathOf, sourceEn } from "@/lib/source";

export const dynamic = "force-static";

// Every page of the English stable documentation in the sidebar's order, as one
// Markdown file for language models; llms.txt links each page on its own.
export async function GET() {
  const pages = new Map(
    sourceEn
      .getPages()
      .filter((page) => page.slugs[0] !== "dev")
      .map((page) => [page.data.source, page]),
  );
  const parts = [
    `# Argus documentation (${stableEn.label})\n\n> ${about.en.description}\n\nOfficial English documentation for Argus. The Simplified Chinese source documentation is available at ${origin + stable.base}.`,
  ];
  for (const item of stableEn.nav.flatMap((group) => chapterPages(group.items))) {
    const page = pages.get(item.file);
    if (page)
      parts.push(`# ${page.data.heading}\n\n${origin + pathOf(page, "en")}\n\n${(await markdownBody(page, "en")).trim()}`);
  }
  return new Response(parts.join("\n\n---\n\n") + "\n", {
    headers: { "Content-Type": "text/plain; charset=utf-8" },
  });
}
