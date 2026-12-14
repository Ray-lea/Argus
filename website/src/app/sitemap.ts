import type { MetadataRoute } from "next";
import { canonicalPath } from "@/lib/docs";
import { origin, policies, site } from "@/lib/site";
import { pathOf, source, sourceEn } from "@/lib/source";
import { languages, localized as languagePath } from "@/lib/languages";

export const dynamic = "force-static";

// Only canonical addresses: development pages that the stable edition also has are left out.
export default function sitemap(): MetadataRoute.Sitemap {
  const released = site.release.published.slice(0, 10);
  const pages: [path: string, lastModified?: string][] = [
    ...["/", "/download/", "/changelog/"].map((path): [string, string] => [path, released]),
    ...policies.map((policy): [string] => ["/" + policy + "/"]),
  ];
  const localized = pages.flatMap(([path, lastModified]) =>
    languages.map(({ id }) => ({
      url: origin + languagePath(id, path),
      lastModified,
      // The same alternates as the pages' own heads (lib/page.ts), x-default included.
      alternates: {
        languages: {
          ...Object.fromEntries(languages.map((item) => [item.tag, origin + languagePath(item.id, path)])),
          "x-default": origin + path,
        },
      },
    })),
  );
  const docs = source
    .getPages()
    .filter((page) => canonicalPath(page, "zh") === pathOf(page, "zh"))
    .map((page) => ({ url: origin + pathOf(page, "zh"), lastModified: page.data.updated || undefined }));
  const docsEn = sourceEn
    .getPages()
    .filter((page) => canonicalPath(page, "en") === pathOf(page, "en"))
    .map((page) => ({ url: origin + pathOf(page, "en"), lastModified: page.data.updated || undefined }));
  return [...localized, ...docs, ...docsEn];
}
