import { loader } from "fumadocs-core/source";
import { metaSchema, pageSchema } from "fumadocs-core/source/schema";
import { defineDocs } from "fumadocs-mdx/macro";
import { createElement } from "react";
import { z } from "zod";
import { DocIcon, type DocIconName } from "@/components/docs-icon";

// scripts/content.mjs writes both editions here before every build and development session.
const documentation = defineDocs({
  dir: "content/docs",
  docs: {
    schema: pageSchema.extend({
      // The page's own title; `title` is the chapter name from the documentation index.
      heading: z.string(),
      source: z.string(),
      updated: z.string(),
      anchor: z.string(),
      disclosures: z.boolean().optional(),
    }),
    // Each document compiles when it is first requested, so the development
    // server does not compile every page of both editions up front.
    async: true,
    // Plain Markdown for the "Copy Markdown" button and the .md view.
    postprocess: { includeProcessedMarkdown: true },
    // Fumadocs' plugins plus two that keep GitHub's rendering of the same text:
    // - steps: headings numbered "1. ", "2. " at one level become a step list
    //   (GitHub shows numbered headings). Headings get their ids before this
    //   runs, so anchors match GitHub's.
    // - disclosures: <details><summary>…</summary> … </details> becomes an
    //   accordion, consecutive ones in one group (GitHub shows native
    //   disclosures). Raw HTML is otherwise dropped from these Markdown files.
    // - pictures: <picture> with a dark <source> and a light <img> (GitHub
    //   shows the image of its theme) becomes Picture with both images, each
    //   shown in its theme of the site. It runs before Fumadocs' plugins, so
    //   they import the two images like any other.
    // The macro moves this function into a module of its own without this
    // file's imports, so it imports what it uses. A development server keeps
    // the result per collection name until it restarts: restart
    // start-website.bat after changing these options.
    mdxOptions: async (environment) => {
      const { applyMdxPreset } = await import("fumadocs-mdx/config");
      const { remarkSteps } = await import("fumadocs-core/mdx-plugins");
      type Node = {
        type: string;
        value?: string;
        name?: string;
        url?: string;
        alt?: string;
        properties?: Record<string, unknown>;
        children?: Node[];
      };
      const opening = /^<details>\s*<summary>([\s\S]*?)<\/summary>$/;
      const jsx = (name: string, attributes: Record<string, string>, children: Node[]): Node =>
        Object.assign(
          { type: "mdxJsxFlowElement", name, children },
          {
            attributes: Object.entries(attributes).map(([key, value]) => ({ type: "mdxJsxAttribute", name: key, value })),
          },
        );
      const remarkDisclosures = () => (tree: Node) => {
        const html = (node: Node) => (node.type === "html" ? (node.value ?? "").trim() : "");
        const visit = (parent: Node) => {
          const nodes = parent.children;
          if (!nodes) return;
          const children: Node[] = [];
          for (let i = 0; i < nodes.length; i++) {
            const node = nodes[i];
            const summary = opening.exec(html(node));
            const end = summary ? nodes.findIndex((n, j) => j > i && html(n) === "</details>") : -1;
            if (!summary || end === -1) {
              visit(node);
              children.push(node);
              continue;
            }
            const body = nodes.slice(i + 1, end);
            body.forEach(visit);
            const item = jsx("Accordion", { title: summary[1].trim() }, body);
            const group = children.at(-1);
            if (group?.name === "Accordions" && group.children) group.children.push(item);
            else children.push(jsx("Accordions", { type: "multiple" }, [item]));
            i = end;
          }
          parent.children = children;
        };
        visit(tree);
      };
      const picture =
        /^<picture>\s*<source media="\(prefers-color-scheme: dark\)" srcset="([^"]+)">\s*<img src="([^"]+)" alt="([^"]*)">\s*<\/picture>$/;
      const entities: Record<string, string> = { amp: "&", lt: "<", gt: ">", quot: '"', "#39": "'" };
      const remarkPictures = () => (tree: Node) => {
        const visit = (parent: Node) =>
          parent.children?.forEach((node, i, nodes) => {
            const match = node.type === "html" ? picture.exec((node.value ?? "").trim()) : null;
            if (!match) return visit(node);
            const [, dark, light, alt] = match;
            const image = (url: string): Node => ({
              type: "image",
              url,
              alt: alt.replace(/&(amp|lt|gt|quot|#39);/g, (_, name: string) => entities[name]),
            });
            nodes[i] = jsx("Picture", {}, [image(light), image(dark)]);
          });
        visit(tree);
      };
      // Shorten Shiki inline custom property names (--shiki-light -> --sl, --shiki-dark -> --sd)
      // to cut ~36 bytes per highlighted token across HTML and RSC payloads (matched in docs.css).
      const shikiVar = /--shiki-(light|dark)(-font-style)?(?=:)/g;
      const rehypeShortShiki = () => (tree: Node) => {
        const visit = (node: Node) => {
          const style = node.properties?.style;
          if (typeof style === "string" && style.includes("--shiki-")) {
            node.properties!.style = style.replace(
              shikiVar,
              (_, mode: string, fontStyle?: string) => (mode === "light" ? "--sl" : "--sd") + (fontStyle ? "f" : ""),
            );
          }
          if (node.children) for (const child of node.children) visit(child);
        };
        visit(tree);
      };
      return applyMdxPreset({
        remarkPlugins: (plugins) => [remarkPictures, ...plugins, remarkSteps, remarkDisclosures],
        rehypePlugins: (plugins) => [...plugins, rehypeShortShiki],
      })(environment);
    },
  },
  meta: { schema: metaSchema },
});

const documentationEn = defineDocs({
  dir: "content/docs-en",
  docs: {
    schema: pageSchema.extend({
      heading: z.string(),
      source: z.string(),
      updated: z.string(),
      anchor: z.string(),
      disclosures: z.boolean().optional(),
    }),
    async: true,
    postprocess: { includeProcessedMarkdown: true },
    mdxOptions: async (environment) => {
      const { applyMdxPreset } = await import("fumadocs-mdx/config");
      const { remarkSteps } = await import("fumadocs-core/mdx-plugins");
      type Node = {
        type: string;
        value?: string;
        name?: string;
        url?: string;
        alt?: string;
        properties?: Record<string, unknown>;
        children?: Node[];
      };
      const opening = /^<details>\s*<summary>([\s\S]*?)<\/summary>$/;
      const jsx = (name: string, attributes: Record<string, string>, children: Node[]): Node =>
        Object.assign(
          { type: "mdxJsxFlowElement", name, children },
          {
            attributes: Object.entries(attributes).map(([key, value]) => ({ type: "mdxJsxAttribute", name: key, value })),
          },
        );
      const remarkDisclosures = () => (tree: Node) => {
        const html = (node: Node) => (node.type === "html" ? (node.value ?? "").trim() : "");
        const visit = (parent: Node) => {
          const nodes = parent.children;
          if (!nodes) return;
          const children: Node[] = [];
          for (let i = 0; i < nodes.length; i++) {
            const node = nodes[i];
            const summary = opening.exec(html(node));
            const end = summary ? nodes.findIndex((n, j) => j > i && html(n) === "</details>") : -1;
            if (!summary || end === -1) {
              visit(node);
              children.push(node);
              continue;
            }
            const body = nodes.slice(i + 1, end);
            body.forEach(visit);
            const item = jsx("Accordion", { title: summary[1].trim() }, body);
            const group = children.at(-1);
            if (group?.name === "Accordions" && group.children) group.children.push(item);
            else children.push(jsx("Accordions", { type: "multiple" }, [item]));
            i = end;
          }
          parent.children = children;
        };
        visit(tree);
      };
      const picture =
        /^<picture>\s*<source media="\(prefers-color-scheme: dark\)" srcset="([^"]+)">\s*<img src="([^"]+)" alt="([^"]*)">\s*<\/picture>$/;
      const entities: Record<string, string> = { amp: "&", lt: "<", gt: ">", quot: '"', "#39": "'" };
      const remarkPictures = () => (tree: Node) => {
        const visit = (parent: Node) =>
          parent.children?.forEach((node, i, nodes) => {
            const match = node.type === "html" ? picture.exec((node.value ?? "").trim()) : null;
            if (!match) return visit(node);
            const [, dark, light, alt] = match;
            const image = (url: string): Node => ({
              type: "image",
              url,
              alt: alt.replace(/&(amp|lt|gt|quot|#39);/g, (_, name: string) => entities[name]),
            });
            nodes[i] = jsx("Picture", {}, [image(light), image(dark)]);
          });
        visit(tree);
      };
      const shikiVar = /--shiki-(light|dark)(-font-style)?(?=:)/g;
      const rehypeShortShiki = () => (tree: Node) => {
        const visit = (node: Node) => {
          const style = node.properties?.style;
          if (typeof style === "string" && style.includes("--shiki-")) {
            node.properties!.style = style.replace(
              shikiVar,
              (_, mode: string, fontStyle?: string) => (mode === "light" ? "--sl" : "--sd") + (fontStyle ? "f" : ""),
            );
          }
          if (node.children) for (const child of node.children) visit(child);
        };
        visit(tree);
      };
      return applyMdxPreset({
        remarkPlugins: (plugins) => [remarkPictures, ...plugins, remarkSteps, remarkDisclosures],
        rehypePlugins: (plugins) => [...plugins, rehypeShortShiki],
      })(environment);
    },
  },
  meta: { schema: metaSchema },
});

// Valid icon names resolved by the client DocIcon component, avoiding ~53 KB of
// duplicated Lucide SVG path AST inside every documentation page's RSC payload.
const docIconNames = new Set<string>([
  "Activity",
  "AppWindow",
  "ArrowLeftRight",
  "BadgeCheck",
  "BookMarked",
  "BookOpen",
  "Calculator",
  "ChartLine",
  "ChartSpline",
  "CircleHelp",
  "Code",
  "Command",
  "Compass",
  "Cpu",
  "Download",
  "Gauge",
  "GitBranch",
  "Globe",
  "Hammer",
  "History",
  "House",
  "KeyRound",
  "Keyboard",
  "Languages",
  "Layers",
  "LayoutDashboard",
  "ListTree",
  "Map",
  "Monitor",
  "MousePointerClick",
  "Network",
  "Palette",
  "PanelTop",
  "PanelsTopLeft",
  "PenLine",
  "Rocket",
  "Scale",
  "ServerCog",
  "Settings",
  "Shield",
  "ShieldCheck",
  "Tag",
  "Terminal",
  "TriangleAlert",
  "Variable",
  "Wrench",
]);

export const source = loader({
  baseUrl: "/docs",
  source: documentation.toFumadocsSource(),
  icon(name) {
    if (name && docIconNames.has(name)) return createElement(DocIcon, { name: name as DocIconName });
  },
});

export const sourceEn = loader({
  baseUrl: "/en/docs",
  source: documentationEn.toFumadocsSource(),
  icon(name) {
    if (name && docIconNames.has(name)) return createElement(DocIcon, { name: name as DocIconName });
  },
});

export type DocsPage = NonNullable<ReturnType<typeof source.getPage>>;

// The exported folders end in a slash; Fumadocs' page.url does not.
export const pathOf = (page: { slugs: string[] }, docsLang: "zh" | "en" = "zh") =>
  (docsLang === "en" ? "/en/docs/" : "/docs/") + page.slugs.map((slug) => slug + "/").join("");
