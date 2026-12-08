import { notFound } from "next/navigation";
import { markdownBody } from "@/lib/docs";
import { sourceEn } from "@/lib/source";

export const revalidate = false;

// The Markdown of each English document, for "Copy Markdown" and "View as Markdown".
export async function GET(_request: Request, { params }: { params: Promise<{ slug?: string[] }> }) {
  const page = sourceEn.getPage((await params).slug?.slice(0, -1));
  if (!page) notFound();
  return new Response("# " + page.data.heading + "\n\n" + (await markdownBody(page, "en")), {
    headers: { "Content-Type": "text/markdown; charset=utf-8" },
  });
}

export function generateStaticParams() {
  return sourceEn.getPages().map((page) => ({ slug: [...page.slugs, "content.md"] }));
}
