import { Callout } from "fumadocs-ui/components/callout";
import { Card, Cards } from "fumadocs-ui/components/card";
import {
  DocsBody,
  DocsPage,
  EditOnGitHub,
  MarkdownCopyButton,
  ViewOptionsPopover,
} from "fumadocs-ui/layouts/spacious/page";
import defaultMdxComponents from "fumadocs-ui/mdx";
import { BookOpen, Code, Compass, Layers, Map, Palette, TriangleAlert } from "lucide-react";
import type { Metadata } from "next";
import { notFound } from "next/navigation";
import { Children, type ComponentProps, type FC, type ReactNode } from "react";
import { DocsBlockquoteEn } from "@/components/docs-blockquote";
import {
  articleSchema,
  breadcrumbSchema,
  canonicalPath,
  editionOf,
  editionSummary,
  isDocsHome,
  markdownUrl,
  pageDescription,
  pageTitle,
  resolveHref,
} from "@/lib/docs";
import { previewImage } from "@/lib/page";
import { developmentEn, jsonLd, origin, repo, stableEn } from "@/lib/site";
import { pathOf, source, sourceEn } from "@/lib/source";

type Props = { params: Promise<{ slug?: string[] }> };

const date = (value: string) => {
  const [year, month, day] = value.split("-").map(Number);
  return new Date(Date.UTC(year, month - 1, day)).toLocaleDateString("en-US", {
    year: "numeric",
    month: "long",
    day: "numeric",
    timeZone: "UTC",
  });
};

const chapters: Record<string, { icon: FC; text: string }> = {
  "Getting started": {
    icon: Compass,
    text: "What Argus is, quick start, installation and updates, and comparison with Windows Task Manager.",
  },
  "User guide": {
    icon: BookOpen,
    text: "How to use each page, background tray and shortcuts, settings, and metric definitions and data sources.",
  },
  "Development guide": {
    icon: Code,
    text: "Environment and commands, builds and caches, performance measurement, releases, and code signing.",
  },
  Architecture: {
    icon: Layers,
    text: "Responsibilities and boundaries of the collection core, host, privileged service, and frontend.",
  },
  Design: {
    icon: Palette,
    text: "Design principles and trade-offs behind charts, window appearance, and global shortcuts.",
  },
};
const others: Record<string, FC> = { Roadmap: Map, "Known issues": TriangleAlert };
const Link = defaultMdxComponents.a;

const baseMdxComponents = {
  ...defaultMdxComponents,
  blockquote: DocsBlockquoteEn,
  Callout,
  Card,
  Cards,
  Picture: ({ children }: { children?: ReactNode }) => {
    const [light, dark] = Children.toArray(children);
    return (
      <>
        <div className="dark:hidden">{light}</div>
        <div className="hidden dark:block">{dark}</div>
      </>
    );
  },
};

export default async function Page({ params }: Props) {
  const page = sourceEn.getPage((await params).slug);
  if (!page) notFound();
  const edition = editionOf(page, "en");
  const home = isDocsHome(page);
  const loaded = home ? null : await page.data.load();
  const MDX = loaded?.body;
  const toc = loaded?.toc ?? [];
  const disclosures =
    !home && page.data.disclosures ? await import("fumadocs-ui/components/accordion") : null;

  return (
    <DocsPage toc={toc} className={toc.length > 0 ? "layout:[--fd-toc-width:--spacing(76)]" : undefined}>
      <script type="application/ld+json" dangerouslySetInnerHTML={{ __html: jsonLd(breadcrumbSchema(page, "en")) }} />
      {!home && (
        <script type="application/ld+json" dangerouslySetInnerHTML={{ __html: jsonLd(articleSchema(page, "en")) }} />
      )}
      <span id={page.data.anchor} />
      <h1 className="text-[1.75rem] leading-[1.3] font-bold sm:text-[2rem]">{page.data.heading}</h1>
      {home && <p className="mb-2 text-lg text-fd-muted-foreground">{editionSummary(edition, "en")}</p>}
      {!home && (
        <div className="mb-6 flex flex-row flex-wrap items-center gap-2 border-b pb-6">
          <MarkdownCopyButton markdownUrl={markdownUrl(page, "en")} />
          <ViewOptionsPopover
            markdownUrl={markdownUrl(page, "en")}
            githubUrl={repo + "/blob/" + edition.ref + "/" + page.data.source}
            pageUrl={origin + pathOf(page, "en")}
          />
        </div>
      )}
      <DocsBody className="docs-prose flex-1 text-fd-foreground/90">
        {!home && MDX && (
          <MDX
            components={{
              ...baseMdxComponents,
              a: (props: ComponentProps<"a">) => (
                <Link {...props} href={resolveHref(edition, page.data.source, props.href)} />
              ),
              ...(disclosures && { Accordion: disclosures.Accordion, Accordions: disclosures.Accordions }),
            }}
          />
        )}
        {home && (
          <>
            <h2 className="sr-only">Documentation chapters</h2>
            <Cards>
              {edition.nav
                .filter((group) => group.label in chapters)
                .map((group) => {
                  const Icon = chapters[group.label].icon;
                  return (
                    <Card key={group.label} icon={<Icon />} title={group.label} href={group.items[0].path}>
                      {chapters[group.label].text}
                    </Card>
                  );
                })}
            </Cards>
            <Callout
              title={edition === developmentEn ? "Reading development docs" : "Reading " + edition.label + " docs"}
            >
              {edition === developmentEn ? (
                <>
                  The development edition tracks the main branch and includes unreleased changes. For installed
                  releases, see the <Link href={stableEn.base}>stable documentation</Link>.
                </>
              ) : (
                <>
                  The stable edition matches the current release. For unreleased changes, see the{" "}
                  <Link href={developmentEn.base}>development documentation</Link>.
                </>
              )}
            </Callout>
            <h2 className="sr-only">More pages</h2>
            <Cards>
              {edition.nav
                .filter((group) => !(group.label in chapters))
                .flatMap((group) => group.items)
                .map((item) => {
                  const Icon = others[item.label] ?? Map;
                  return <Card key={item.path} icon={<Icon />} title={item.label} href={item.path} />;
                })}
            </Cards>
          </>
        )}
      </DocsBody>
      <div className="flex flex-row flex-wrap items-center justify-between gap-4 empty:hidden">
        {page.data.updated && (
          <p className="text-sm text-fd-muted-foreground">Last updated {date(page.data.updated)}</p>
        )}
        {edition === developmentEn && <EditOnGitHub href={repo + "/edit/main/" + page.data.source} />}
      </div>
    </DocsPage>
  );
}

export function generateStaticParams() {
  return sourceEn.generateParams();
}

export async function generateMetadata({ params }: Props): Promise<Metadata> {
  const page = sourceEn.getPage((await params).slug);
  if (!page) notFound();
  // The English edition can include pages added after the stable Chinese release.
  const chinesePage = source.getPage(page.slugs);
  const title = pageTitle(page, "en"),
    description = pageDescription(page, "en"),
    home = isDocsHome(page);
  return {
    title: { absolute: title },
    description,
    alternates: {
      canonical: origin + canonicalPath(page, "en"),
      languages: {
        ...(chinesePage && { "zh-CN": origin + pathOf(chinesePage, "zh") }),
        "en-US": origin + pathOf(page, "en"),
      },
      types: home ? undefined : { "text/markdown": origin + markdownUrl(page, "en") },
    },
    openGraph: {
      type: home ? "website" : "article",
      siteName: "Argus",
      title,
      description,
      url: origin + pathOf(page, "en"),
      images: previewImage("en"),
      locale: "en_US",
      ...(!home && page.data.updated && { modifiedTime: page.data.updated }),
    },
  };
}
