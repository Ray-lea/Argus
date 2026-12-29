// Prepares the generated inputs of the website: the documentation of both
// editions as Fumadocs content, the release snapshot in site.json, and the
// images the pages link to. Files are written only when they change, so a
// running development server reloads just what moved.
import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { readFile, readdir, glob } from "node:fs/promises";
import { join, posix } from "node:path";
import MarkdownIt from "markdown-it";
import GithubSlugger from "github-slugger";
import {
  assetsDir,
  contentDir,
  prune,
  putIfChanged,
  repoRoot as root,
  siteFormat,
  websiteRoot,
  workDir,
} from "./paths.mjs";
import { repo, repositoryStats } from "./release.mjs";
import { prepareReplicaCatalogs } from "./locales.mjs";
import { languages } from "../src/lib/languages.ts";
import { releaseKinds } from "../src/lib/release-kinds.ts";
import { labelTables, translateHtml } from "./translate-html.mjs";

const git = (args) =>
  execFileSync("git", args, { cwd: root, maxBuffer: 32 * 1024 * 1024 });
const fileAt = (ref, file) => git(["show", ref + ":" + file]);
const markdown = new MarkdownIt({ html: false });
const { group, url } = JSON.parse(readFileSync(join(root, "resources/app.json"), "utf8")).community;
export const bases = { stable: "/docs/", dev: "/docs/dev/" };
export const basesEn = { stable: "/en/docs/", dev: "/en/docs/dev/" };
// Folders in parentheses add nothing to the URL: the stable edition lives at /docs/ (or /en/docs/).
export const folders = { stable: "(stable)", dev: "dev" };
const notes = {
  zh: { stable: "随正式版发布", dev: "main 分支 · 含未发布改动" },
  en: { stable: "Published with the release", dev: "main branch · unreleased changes" },
};
const icons = { stable: "BookMarked", dev: "GitBranch" };

// Read a repository file from the working tree (development) or from the documented commit.
const source = (docs, file) =>
  docs.worktree ? readFile(join(root, file)) : fileAt(docs.ref, file);
const commitOf = (name) => git(["rev-parse", "--verify", name + "^{commit}"]).toString().trim();
// Where the development edition reads its documents.
const developmentSource = (worktree) => ({ requested: worktree ? "HEAD" : process.env.ARGUS_DOCS_DEV_REF, worktree });

// The date of the last commit that touched each document, from one git call.
function lastChanged(ref, docsDir) {
  const updated = {};
  let date = "";
  for (const line of git(["log", "--format=%x00%cs", "--name-only", ref, "--", docsDir])
    .toString()
    .split("\n")) {
    if (line.startsWith("\0")) date = line.slice(1);
    else if (line && !updated[line]) updated[line] = date;
  }
  return updated;
}

// The pages the stable edition of a release takes from the development
// edition's commit, for text that must not wait for the next release. An entry
// applies to the tag it names alone, so the next release leaves it behind.
const corrections = JSON.parse(readFileSync(join(websiteRoot, "docs-corrections.json"), "utf8"));
export function correctedPages(tag, names, docsDir = "docs", table = corrections) {
  const files = (table[tag] ?? []).filter((file) => file.startsWith(docsDir + "/"));
  for (const file of files)
    if (!names.includes(file)) throw Error("docs-corrections.json names a page " + tag + " does not have: " + file);
  return new Set(files);
}

export function routeFor(file, base, docsDir = "docs") {
  return (
    base +
    file
      .slice((docsDir + "/").length)
      .replace(/(^|\/)README\.md$/, "$1")
      .replace(/\.md$/, "/")
  );
}
// docs/guide/README.md is the folder's index page; other names keep their stem.
const pageName = (file, docsDir = "docs") =>
  file.slice((docsDir + "/").length).replace(/(^|\/)README\.md$/, "$1index.md").replace(/\.md$/, "");
// A page that opens a folder of its pages (folderPages) is that folder's index:
// its address does not change.
export const contentFile = (file, id, opensFolder = false, docsDir = "docs") =>
  docsDir + "/" + folders[id] + "/" + pageName(file, docsDir) + (opensFolder ? "/index" : "") + ".md";

// Sidebar icons (lucide names, resolved in src/lib/source.ts); a new document simply has none.
const pageIcons = {
  "docs/README.md": "BookOpen",
  "docs/start/README.md": "CircleHelp",
  "docs/start/quick-start.md": "Rocket",
  "docs/start/install.md": "Download",
  "docs/start/comparison.md": "Scale",
  "docs/guide/README.md": "MousePointerClick",
  "docs/guide/processes.md": "ListTree",
  "docs/guide/performance.md": "ChartLine",
  "docs/guide/services.md": "ServerCog",
  "docs/guide/connections.md": "Network",
  "docs/guide/history.md": "History",
  "docs/guide/resident-mode.md": "Keyboard",
  "docs/guide/community-language-plugins.md": "Languages",
  "docs/guide/settings.md": "Settings",
  "docs/guide/metrics.md": "Calculator",
  "docs/guide/hardware-data.md": "Cpu",
  "docs/guide/hardware-support.md": "CircuitBoard",
  "docs/guide/troubleshooting.md": "Wrench",
  "docs/development/README.md": "Terminal",
  "docs/development/build.md": "Hammer",
  "docs/development/remote-build.md": "ServerCog",
  "docs/development/performance.md": "Gauge",
  "docs/development/gpui.md": "AppWindow",
  "docs/development/environment.md": "Variable",
  "docs/development/release.md": "Tag",
  "docs/development/website.md": "Globe",
  "docs/development/signing.md": "BadgeCheck",
  "docs/development/hardware-support.md": "CircuitBoard",
  "docs/development/i18n.md": "Languages",
  "docs/development/plugins.md": "Puzzle",
  "docs/development/security.md": "ShieldCheck",
  "docs/development/docs-style.md": "PenLine",
  "docs/architecture/README.md": "LayoutDashboard",
  "docs/architecture/tech-stack.md": "Layers",
  "docs/architecture/core.md": "Activity",
  "docs/architecture/host.md": "Monitor",
  "docs/architecture/privileged-service.md": "Shield",
  "docs/architecture/administrator-startup.md": "KeyRound",
  "docs/architecture/task-manager.md": "ArrowLeftRight",
  "docs/architecture/frontend.md": "PanelsTopLeft",
  "docs/design/README.md": "Palette",
  "docs/design/charts.md": "ChartSpline",
  "docs/design/window.md": "PanelTop",
  "docs/design/hotkey.md": "Command",
  "docs/roadmap.md": "Map",
  "docs/not-planned.md": "CircleSlash",
  "docs/known-issues.md": "TriangleAlert",
};

// A page's description: its opening paragraph up to the last whole sentence
// that fits the length search results show, cut with an ellipsis only when the
// first sentence alone is too long.
export function excerpt(text, limit = 150) {
  if (text.length <= limit) return text;
  const cut = text.slice(0, limit);
  const end = Math.max(...["。", "！", "？", ". "].map((mark) => cut.lastIndexOf(mark)));
  return end >= 40 ? cut.slice(0, end + 1).trimEnd() : cut.slice(0, limit - 1) + "…";
}

export function documentPage(file, text, id, { updated = "", label = "", opensFolder = false, docsDir = "docs", base = bases[id] } = {}) {
  const body = text.replace(/\r\n/g, "\n");
  const heading = /^# (.+)$/m.exec(body);
  if (!heading) throw Error("Missing document title in " + file);
  const title = heading[1].trim();
  let content = body.slice(heading.index + heading[0].length).trimStart();
  // The documentation index becomes cards for each chapter group; keep its introduction.
  if (file === docsDir + "/README.md") content = content.split(/^## /m)[0].trim() + "\n";
  // Keep the release guide intact apart from the current QQ invitation.
  if (id === "stable" && file === docsDir + "/guide/README.md")
    content = content.replace(/^(\| QQ [^|\n]+ \| )[^|\n]+(?= \|)/m, `$1[${group}](${url})`);
  const lead = markdown
    .parse(content, {})
    .find((t) => t.type === "inline" && t.content.length > 25);
  const summary = excerpt(
    lead?.children
      ?.map((t) => t.content)
      .join("")
      .replace(/\s+/g, " ") ?? "",
  );
  const iconKey = "docs/" + file.slice((docsDir + "/").length);
  const front = {
    // The sidebar and search use the chapter name from the index; the page shows its own title.
    title: label || title,
    heading: title,
    description: summary || title,
    source: file,
    updated,
    // Earlier links to the page used GitHub's fragment for the title.
    anchor: new GithubSlugger().slug(title),
    ...(pageIcons[iconKey] && { icon: pageIcons[iconKey] }),
    ...(content.includes("<details>") && { disclosures: true }),
  };
  return {
    path: routeFor(file, base, docsDir),
    file: contentFile(file, id, opensFolder, docsDir),
    markdown:
      "---\n" +
      Object.entries(front)
        .map(([key, value]) => key + ": " + JSON.stringify(value))
        .join("\n") +
      "\n---\n\n" +
      content,
  };
}

// The images a document shows, as written: Markdown images and the sources of
// <picture> (an image for each theme), outside fenced code.
export function imagesOf(text) {
  const images = new Set();
  let fence = "";
  for (const line of text.split("\n")) {
    const [, marker, rest] = /^ {0,3}(`{3,}|~{3,})(.*)$/.exec(line) ?? [];
    if (fence) {
      if (marker?.[0] === fence[0] && marker.length >= fence.length && !rest.trim()) fence = "";
      continue;
    }
    if (marker) {
      fence = marker;
      continue;
    }
    for (const [, href] of line.matchAll(/(?:!\[[^\]]*\]\(<?|\b(?:src|srcset)=")([^)>"\s]+)/g))
      if (!/^(?:[a-z][\w+.-]*:|\/|#)/i.test(href)) images.add(decodeURIComponent(href));
  }
  return [...images];
}

export async function workspaceDocuments(docsDir = "docs") {
  return (await Array.fromAsync(glob(docsDir + "/**/*.md", { cwd: root })))
    .map((name) => name.replaceAll("\\", "/"))
    .filter((name) => !name.endsWith("/AGENTS.md"))
    .sort();
}

// The documentation index lists every chapter in reading order; the sidebar
// follows it. An item indented under another is one of its pages: x/y.md's
// pages live in x/y/, and x/y.md opens the folder they make in the sidebar.
export function navigation(index, routes, docsDir = "docs", otherLabel = "其他页面") {
  const groups = [];
  let group;
  const seen = new Set();
  for (const line of index.replace(/\r\n/g, "\n").split("\n")) {
    const heading = /^## (.+)$/.exec(line);
    if (heading) {
      group = { label: heading[1].trim(), items: [] };
      groups.push(group);
      continue;
    }
    const item = /^( *)[-*] \[([^\]]+)\]\(([^)#]+)\)(?:\s*[：:]\s*(.+))?/.exec(line);
    if (!item || !group) continue;
    const file = posix.normalize(posix.join(docsDir, item[3]));
    if (!routes[file] || seen.has(file)) continue;
    const entry = { label: item[2], file, path: routes[file], note: item[4]?.replaceAll("`", "").trim() ?? "" };
    const parent = group.items.at(-1);
    if (item[1] && parent && file.startsWith(parent.file.slice(0, -3) + "/")) (parent.children ??= []).push(entry);
    else group.items.push(entry);
    seen.add(file);
  }
  const listed = new Set(groups.flatMap((g) => g.items.flatMap((i) => [i.file, ...(i.children ?? []).map((c) => c.file)])));
  const rest = Object.keys(routes).filter(
    (file) => file !== docsDir + "/README.md" && !listed.has(file),
  );
  if (rest.length)
    groups.push({
      label: otherLabel,
      items: rest.map((file) => ({
        label: file.slice(docsDir.length + 1, -3),
        file,
        path: routes[file],
        note: "",
      })),
    });
  return groups.filter((g) => g.items.length);
}

// The pages that open a folder of their own pages (x/y.md with pages in x/y/).
export const folderPages = (nav) =>
  new Set(nav.flatMap((group) => group.items.filter((item) => item.children?.length).map((item) => item.file)));

// The edition's meta.json files by path. The edition folder is a root folder,
// so the selector at the top of the sidebar lists both editions and moves to
// the same page in the other one. As on fumadocs.dev, each chapter of the
// index is a section under a separator; a page with pages of its own is a
// folder that its page opens, with those pages in the index's order.
export function editionMetas(edition, docsDir = "docs") {
  const metas = {};
  const rootPages = ["index"];
  const folders = folderPages(edition.nav);
  for (const group of edition.nav) {
    rootPages.push("---" + group.label + "---");
    for (const item of group.items) {
      if (!folders.has(item.file)) {
        rootPages.push(pageName(item.file, docsDir));
        continue;
      }
      const folder = pageName(item.file, docsDir);
      rootPages.push(folder);
      metas[folder + "/meta.json"] = JSON.stringify(
        { title: item.label, pages: item.children.map((child) => pageName(child.file, docsDir).slice(folder.length + 1)) },
        null,
        2,
      );
    }
  }
  metas["meta.json"] = JSON.stringify(
    { title: edition.label, description: edition.note, icon: icons[edition.id], root: true, pages: rootPages },
    null,
    2,
  );
  return metas;
}

async function prepareEdition({ id, label, requested, worktree, docsDir = "docs", docsLang = "zh", tag, development }, written) {
  const base = docsLang === "en" ? basesEn[id] : bases[id];
  const ref = commitOf(requested);
  const docs = { ref, worktree };
  const names = (
    worktree
      ? await workspaceDocuments(docsDir)
      : git(["ls-tree", "-r", "-z", "--name-only", ref, "--", docsDir])
          .toString()
          .split("\0")
  ).filter((f) => f.startsWith(docsDir + "/") && f.endsWith(".md") && !f.endsWith("/AGENTS.md"));
  const corrected = tag ? correctedPages(tag, names, docsDir) : new Set();
  const correction = corrected.size ? { ref: commitOf(development.requested), worktree: development.worktree } : docs;
  const sourceOf = (file) => (corrected.has(file) ? correction : docs);
  const routes = Object.fromEntries(names.map((file) => [file, routeFor(file, base, docsDir)]));
  const indexFile = docsDir + "/README.md";
  if (!routes[indexFile]) throw Error("Missing " + label + " documentation index");
  const nav = navigation(
    (await source(docs, indexFile)).toString(),
    routes,
    docsDir,
    docsLang === "en" ? "Other pages" : "其他页面",
  );
  const labels = new Map(
    nav.flatMap((group) => group.items.flatMap((i) => [i, ...(i.children ?? [])])).map((i) => [i.file, i.label]),
  );
  const opensFolder = folderPages(nav);
  const updated = lastChanged(ref, docsDir);
  if (corrected.size) {
    const later = lastChanged(correction.ref, docsDir);
    for (const file of corrected) updated[file] = later[file];
  }
  for (const file of names) {
    const page = documentPage(file, (await source(sourceOf(file), file)).toString(), id, {
      updated: updated[file] ?? "",
      label: file === indexFile ? (docsLang === "en" ? "Documentation" : "文档首页") : labels.get(file),
      opensFolder: opensFolder.has(file),
      docsDir,
      base,
    });
    await putIfChanged(contentDir, page.file, page.markdown);
    written.add(join(contentDir, page.file));
    // Each image sits where its path leads from the page's new place (a page
    // that opens a folder lives a level down), and Fumadocs imports it there.
    for (const href of imagesOf(page.markdown)) {
      const image = posix.join(posix.dirname(file), href);
      if (!image.startsWith("docs/images/")) throw Error(file + " shows " + href + ": images belong in docs/images/");
      const copy = posix.join(posix.dirname(page.file), href);
      await putIfChanged(contentDir, copy, await source(sourceOf(file), image));
      written.add(join(contentDir, copy));
    }
  }
  const edition = { id, label, note: notes[docsLang][id], ref, base, folder: folders[id], routes, nav };
  // The commit each corrected page is from, for its link to GitHub.
  if (corrected.size) edition.corrected = Object.fromEntries([...corrected].map((file) => [file, correction.ref]));
  for (const [path, json] of Object.entries(editionMetas(edition, docsDir))) {
    const meta = docsDir + "/" + folders[id] + "/" + path;
    await putIfChanged(contentDir, meta, json);
    written.add(join(contentDir, meta));
  }
  return edition;
}

// The development edition follows the working tree locally and the deployed main commit in CI.
export function prepareDevelopmentEdition(written, worktree = !process.env.ARGUS_DOCS_DEV_REF) {
  return prepareEdition(
    {
      id: "dev",
      label: "开发版",
      ...developmentSource(worktree),
    },
    written,
  );
}
export function prepareStableEdition(written, release, worktree = !process.env.ARGUS_DOCS_DEV_REF) {
  return prepareEdition(
    {
      id: "stable",
      label: "稳定版 " + release.tag,
      requested: release.tag,
      worktree: false,
      tag: release.tag,
      development: developmentSource(worktree),
    },
    written,
  );
}
export function prepareEnglishDevelopmentEdition(written, worktree = !process.env.ARGUS_DOCS_DEV_REF) {
  return prepareEdition(
    {
      id: "dev",
      label: "Development",
      ...developmentSource(worktree),
      docsDir: "docs-en",
      docsLang: "en",
    },
    written,
  );
}
export function prepareEnglishStableEdition(written, release, worktree = !process.env.ARGUS_DOCS_DEV_REF) {
  const hasStableEn = git(["ls-tree", "-z", "--name-only", release.tag, "--", "docs-en/README.md"])
    .toString()
    .includes("docs-en/README.md");
  return prepareEdition(
    {
      id: "stable",
      label: "Stable " + release.tag,
      requested: hasStableEn ? release.tag : worktree ? "HEAD" : process.env.ARGUS_DOCS_DEV_REF,
      worktree: !hasStableEn && worktree,
      tag: release.tag,
      development: developmentSource(worktree),
      docsDir: "docs-en",
      docsLang: "en",
    },
    written,
  );
}

function section(text, heading) {
  const match = text.match(
    new RegExp(
      "^## [^\\n]*" + heading + "[^\\n]*\\n([\\s\\S]*?)(?=^## |$(?![\\s\\S]))",
      "im",
    ),
  ) ?? text.match(new RegExp('<a id="' + heading.replaceAll(" ", "-") + '"></a>\\s*## [^\\n]*\\n([\\s\\S]*?)(?=^## |$(?![\\s\\S]))', "im"));
  if (!match) throw Error("Missing Markdown section: " + heading);
  return match[1].replace(/^<a id="[^"]+"><\/a>\s*$/gm, "").trim();
}
function render(text, rewrite) {
  const tokens = markdown.parse(text, {});
  for (const token of tokens)
    for (const part of token.children ?? []) {
      if (part.type === "link_open")
        part.attrSet("href", rewrite(part.attrGet("href")));
    }
  return markdown.renderer.render(tokens, markdown.options, {});
}

export function renderPrivacy(markdownText, heading) {
  return render(section(markdownText, heading), href => href.startsWith("docs/") ? repo + "/blob/main/" + href : href);
}

// Release notes of the published versions, newest first, as each language's
// changelog/<locale>.md reads at the stable tag: each version's intro and its
// groups of labelled entries, in plain text for summaries and as HTML with links.
const plain = (text) =>
  text
    .replace(/\[([^\]]*)\]\([^)]*\)/g, "$1")
    .replace(/\*\*([^*]+)\*\*/g, "$1")
    .replace(/`([^`]+)`/g, "$1")
    .trim();
// The section headings of each kind in every language, shared with the app and
// scripts/release.mjs. Reverts and other sections read as "other".
const changelogConf = JSON.parse(await readFile(join(root, "resources/changelog.json"), "utf8"));
const groupKinds = releaseKinds.map((kind) => [
  kind,
  new Set(Object.values(changelogConf.sections[kind]).flat().map((name) => name.toLowerCase())),
]);
function inline(text, rewrite) {
  const tokens = markdown.parseInline(text, {});
  for (const token of tokens)
    for (const part of token.children ?? [])
      if (part.type === "link_open") part.attrSet("href", rewrite(part.attrGet("href")));
  return markdown.renderer.render(tokens, markdown.options, {});
}
export function releaseNotes(text, tag) {
  const rewrite = (href) =>
    /^[a-z]+:/i.test(href) || href.startsWith("#") ? href : repo + "/blob/" + tag + "/" + href;
  return text
    .replace(/\r\n/g, "\n")
    .split(/^## /m)
    .slice(1)
    .map((part) => {
      const [head, ...lines] = part.split("\n");
      const match = /^\[?(\d+\.\d+\.\d+)\]?(?:\(([^)]*)\))?\s+-\s+(\d{4}-\d{2}-\d{2})/.exec(head);
      if (!match) throw Error("Unreadable changelog heading: " + head);
      const intro = [],
        groups = [];
      let notice = "",
        group = null;
      for (const line of lines) {
        const heading = /^### (.+)$/.exec(line);
        const item = /^[-*] (?:\*\*([^*]+)\*\*\s*[：:]\s*)?(.+)$/.exec(line);
        if (heading) {
          const title = heading[1].trim();
          groups.push((group = { title, kind: groupKinds.find(([, names]) => names.has(title.toLowerCase()))?.[0] ?? "other", items: [] }));
        } else if (group && item) group.items.push({ label: item[1]?.trim() ?? "", md: item[2] });
        else if (group && /^\s+\S/.test(line) && group.items.length) group.items.at(-1).md += " " + line.trim();
        else if (!group && line.trim())
          // A paragraph in bold alone is a notice, such as a withdrawn release.
          if (/^\*\*[^*]+\*\*$/.test(line.trim())) notice = plain(line);
          else intro.push(line.trim());
      }
      return {
        version: match[1],
        date: match[3],
        compare: match[2] ?? "",
        notice,
        withdrawn: /撤回|withdrawn/i.test(notice),
        intro: plain(intro.join(" ")),
        introHtml: intro.length ? inline(intro.join(" "), rewrite) : "",
        groups: groups.map((g) => ({
          ...g,
          items: g.items.map(({ label, md }) => ({ label, text: plain(md), html: inline(md, rewrite) })),
        })),
      };
    });
}

// Every language's release notes by site language: its changelog at the stable
// tag. A language the tag has no edition of takes its entries
// for the released versions from the development commit, so a translation
// shows before the next release; one without any is left out, and the site
// shows the source language instead. Withdrawn releases are those of the
// Chinese changelog.
async function changelogs(release, at) {
  const files = (ref) =>
    new Set(git(["ls-tree", "-r", "--name-only", ref, "--", "changelog"]).toString().split("\n"));
  const stable = files(release.tag);
  const development = at.worktree ? null : files(at.ref);
  const atStable = (locale) => {
    const file = `changelog/${locale}.md`;
    return stable.has(file) ? fileAt(release.tag, file).toString() : null;
  };
  const atDevelopment = async (locale) => {
    const file = `changelog/${locale}.md`;
    if (at.worktree) return readFile(join(root, file), "utf8").catch(() => null);
    return development.has(file) ? fileAt(at.ref, file).toString() : null;
  };
  const source = releaseNotes(atStable("zh-CN"), release.tag);
  const released = new Set(source.map((note) => note.version));
  const withdrawn = new Set(source.filter((note) => note.withdrawn).map((note) => note.version));
  // The released entries alone: the development commit may hold one written ahead of a release.
  const releasedOnly = (text) =>
    text
      .replace(/\r\n/g, "\n")
      .split(/^(?=## )/m)
      .filter((part, i) => i === 0 || released.has(/^## \[?([^\]\s(]+)/.exec(part)?.[1]))
      .join("");
  const result = {};
  for (const { id, tag } of languages) {
    const text = atStable(tag) ?? (await atDevelopment(tag).then((dev) => dev && releasedOnly(dev)));
    if (!text) continue;
    result[id] = releaseNotes(text, release.tag).map((note) => ({ ...note, withdrawn: withdrawn.has(note.version) }));
  }
  return result;
}

// Commits per day over the five weeks up to the documented development commit.
function activity(ref) {
  const dates = git(["log", "--format=%cs", ref]).toString().trim().split("\n");
  const counts = new Map();
  for (const date of dates) counts.set(date, (counts.get(date) ?? 0) + 1);
  const first = dates.at(-1),
    end = Date.parse(dates[0] + "T00:00:00Z");
  const days = [];
  for (let i = 34; i >= 0; i--) {
    const day = new Date(end - i * 86400000).toISOString().slice(0, 10);
    if (day >= first) days.push([day, counts.get(day) ?? 0]);
  }
  return { total: dates.length, first, days };
}

// GitHub's figures for the repository, fetched at most hourly; without the
// network the last ones fetched stand in, and the pages leave them out when
// there are none.
async function repository() {
  const cache = join(workDir, "cache");
  let cached = null;
  try {
    cached = JSON.parse(await readFile(join(cache, "repository.json"), "utf8"));
  } catch {}
  if (cached && Date.now() - Date.parse(cached.checked) < 3600000) return cached;
  try {
    const stats = await repositoryStats();
    await putIfChanged(cache, "repository.json", JSON.stringify(stats));
    return stats;
  } catch (error) {
    console.warn("[website] GitHub repository figures unavailable: " + error.message);
    return cached;
  }
}

// The README's feature demos that fit a phone's width (drawn 440 × 260 and
// shown 390 wide; the wide one spans both columns), with the README's
// description and caption: the home page shows them on a phone held upright,
// where the desktop demo is too small to read.
const entities = { amp: "&", lt: "<", gt: ">", quot: '"', "#39": "'" };
const plainText = (html) => html.replace(/&(amp|lt|gt|quot|#39);/g, (_, name) => entities[name]).trim();
export function featureDemos(readme, file) {
  const demos = [
    ...readme.matchAll(
      /<source media="\(prefers-color-scheme: dark\)" srcset="(?:\.\.\/)*docs\/images\/features\/([\w.-]+)"><img src="(?:\.\.\/)*docs\/images\/features\/([\w.-]+)" width="390" alt="([^"]*)"><\/picture><br><b>([^<]+)<\/b>( ?[:：] ?)([^<]+)<\/td>/g,
    ),
  ].map(([, dark, light, alt, title, separator, text]) => ({ light, dark, alt: plainText(alt), title: plainText(title), separator, text: plainText(text) }));
  if (!demos.length) throw Error("No feature demos in " + file + "'s feature table");
  return demos;
}
// A demo's resting frame, which it shows when motion is reduced (its
// attributes hold that frame): on a phone, each demo in motion took about as
// much of the main thread as the rest of the page, so the cards hold still,
// without the keyframes they would never play.
const holdStill = "@media (prefers-reduced-motion:reduce){*{animation:none!important}}";
export function stillFrame(svg, file) {
  if (!svg.includes(holdStill)) throw Error(file + " has no frame to hold still on");
  return svg
    .replace(/@keyframes [\w-]+\{(?:[^{}]*\{[^{}]*\})*[^{}]*\}/g, "")
    .replace(/\.a\d+\{animation:[^{}]*\}/g, "")
    .replace(holdStill, "*{animation:none!important}");
}

// Link previews use the documented build's process page.
async function previews(at, assetsWritten) {
  for (const lang of ["zh", "en"]) {
    const rel = "preview-" + lang + "-dark.png";
    await putIfChanged(
      assetsDir,
      rel,
      await source(at, "docs/images/screenshot-" + (lang === "en" ? "en-" : "") + "dark.png"),
    );
    assetsWritten.add(join(assetsDir, rel));
  }
}

// A README's relative link as a repository path (the translations live in
// readme/ and link ../docs/…); addresses and fragments stay as they are.
const fromReadme = (readmeFile, href) =>
  /^([a-z][\w+.-]*:|#|\/)/i.test(href) ? href : posix.normalize(posix.join(posix.dirname(readmeFile), href));

export async function prepareContent(release, { worktree = !process.env.ARGUS_DOCS_DEV_REF } = {}) {
  await prepareReplicaCatalogs();
  await putIfChanged(contentDir, "qq.json", JSON.stringify({ group, url }));
  const written = new Set();
  const writtenEn = new Set();
  const assetsWritten = new Set();
  const putAsset = async (rel, data) => {
    await putIfChanged(assetsDir, rel, data);
    assetsWritten.add(join(assetsDir, rel));
  };
  const editions = [
    await prepareStableEdition(written, release, worktree),
    await prepareDevelopmentEdition(written, worktree),
  ];
  const editionsEn = [
    await prepareEnglishStableEdition(writtenEn, release, worktree),
    await prepareEnglishDevelopmentEdition(writtenEn, worktree),
  ];
  const docs = editions[1];
  const docsEn = editionsEn[1];
  const allRoutes = { ...docs.routes, ...docsEn.routes };
  // The download page and the English capture describe the build about to ship, as main does.
  const at = { ref: docs.ref, worktree };
  const privacy = await readFile(join(root, "PRIVACY.md"), "utf8");
  const translations = {};
  const privacyEnglish = renderPrivacy(privacy, "English");
  for (const { id: lang, readme: readmeFile, requirements: heading } of languages) {
    const en = lang === "en";
    const readme = (await source(at, readmeFile)).toString();
    const requirements = section(readme, heading);
    if (!requirements.trim()) throw Error("Missing system requirements: " + readmeFile);
    const messages = ["zh", "en"].includes(lang) ? {} : JSON.parse(await readFile(join(websiteRoot, "src/locales", lang + ".json"), "utf8"));
    const features = featureDemos(readme, readmeFile);
    for (const { light, dark } of features)
      for (const file of [light, dark])
        await putAsset("feature-stills/" + file, stillFrame((await source(at, "docs/images/features/" + file)).toString(), file));
    translations[lang] = {
      features: features.map((demo) => ({ ...demo, light: "/assets/feature-stills/" + demo.light, dark: "/assets/feature-stills/" + demo.dark })),
      operatingSystem:
        requirements
          .match(/^[-*]\s+\*\*[^*]+\*\*\s*[:：]\s*(.+)$/m)?.[1]
          ?.trim() ?? "Windows x64 / ARM64",
      requirements: render(requirements, (link) => {
        const href = fromReadme(readmeFile, link);
        const [target, fragment] = href.split("#");
        return allRoutes[target]
          ? allRoutes[target] + (fragment ? "#" + fragment : "")
          : href;
      }),
      privacy: labelTables(lang === "zh" ? renderPrivacy(privacy, "简体中文") : en ? privacyEnglish : translateHtml(privacyEnglish, messages)),
    };
  }
  await putAsset("argus.svg", await readFile(join(root, "resources/logo.svg")));
  // The logo's pixel masters, which the app draws below 64 px (widgets.rs
  // `logo`): the demo window's title bar and About page use them.
  for (const size of [24, 30, 36, 40, 42, 48])
    await putAsset(`logo-${size}.svg`, await readFile(join(root, `resources/icons/logo-${size}.svg`)));
  // Supporters' avatars and externalized signature SVGs for the thanks cards.
  const avatars = join(websiteRoot, "src/data/supporters");
  for (const file of await readdir(avatars)) await putAsset("supporters/" + file, await readFile(join(avatars, file)));
  const supportersList = JSON.parse(await readFile(join(websiteRoot, "src/data/supporters.json"), "utf8"));
  for (const s of supportersList) {
    if (!s.signature) continue;
    const { left, top, right, bottom, d } = s.signature;
    const svg = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="${left} ${-top} ${right - left} ${top + bottom}"><path fill="#000" d="${d}"/></svg>`;
    await putAsset(`supporters/${s.id}-sig.svg`, svg);
  }
  // Browsers ask for /favicon.ico regardless of the declared icon.
  await putIfChanged(join(websiteRoot, "public"), "favicon.ico", await readFile(join(root, "resources/icons/icon.ico")));
  await putAsset(
    "geist-license.txt",
    await readFile(new URL("./LICENSE", import.meta.resolve("@fontsource-variable/geist"))),
  );
  await previews(at, assetsWritten);
  const contact = JSON.parse(
    await readFile(join(websiteRoot, "public-settings.json"), "utf8"),
  ).emailRoutingVerified;
  // Root folders are listed in the order of the switcher.
  await putIfChanged(contentDir, "docs/meta.json", JSON.stringify({ title: "文档", pages: editions.map((e) => e.folder) }, null, 2));
  written.add(join(contentDir, "docs/meta.json"));
  await prune(join(contentDir, "docs"), written);
  await putIfChanged(contentDir, "docs-en/meta.json", JSON.stringify({ title: "Documentation", pages: editionsEn.map((e) => e.folder) }, null, 2));
  writtenEn.add(join(contentDir, "docs-en/meta.json"));
  await prune(join(contentDir, "docs-en"), writtenEn);
  const changelog = await changelogs(release, at);
  // The released version's notes in each language that has them, read by the
  // demo window's What's new dialog when it opens.
  for (const [id, notes] of Object.entries(changelog)) {
    const note = notes.find((note) => note.version === release.version);
    if (note) await putAsset(`release-notes-${id}.json`, JSON.stringify(note));
  }
  await prune(assetsDir, assetsWritten);
  // Sponsors live in the repository-level sponsors/ directory (shared with README generation).
  const sponsorsRoot = join(root, "sponsors");
  const sponsorEntries = JSON.parse(await readFile(join(sponsorsRoot, "sponsors.json"), "utf8"));
  const cleanSvg = (raw) =>
    raw
      .replace(/<\?xml[\s\S]*?\?>/gi, "")
      .replace(/<svg\b[^>]*>/i, (tag) =>
        tag.replace(/\s+(?:width|height|role|aria-label)=["'][^"']*["']/gi, ""),
      )
      .trim();
  const sponsorsData = await Promise.all(
    sponsorEntries.map(async (entry) => {
      const dir = join(sponsorsRoot, entry.id);
      const [light, dark, mono] = await Promise.all([
        readFile(join(dir, "light.svg"), "utf8"),
        readFile(join(dir, "dark.svg"), "utf8"),
        readFile(join(dir, "mono.svg"), "utf8"),
      ]);
      return {
        id: entry.id,
        name: entry.name,
        url: entry.url,
        tagline: entry.tagline,
        light: cleanSvg(light),
        dark: cleanSvg(dark),
        mono: cleanSvg(mono),
      };
    }),
  );
  await putIfChanged(contentDir, "sponsors.json", JSON.stringify(sponsorsData, null, 2));
  await putIfChanged(
    contentDir,
    "site.json",
    JSON.stringify(
      {
        format: siteFormat,
        release,
        softwareLanguages: git(["ls-tree", "--name-only", release.tag + ":locales"]).toString().trim().split("\n").filter(tag => /^[a-z]{2}-[A-Z]{2}$/.test(tag)),
        translations,
        editions,
        editionsEn,
        contact,
        changelog,
        activity: activity(docs.ref),
        repository: await repository(),
      },
      null,
      2,
    ),
  );
  return { editions };
}
