import assert from "node:assert/strict";
import { parse } from "parse5";
import { createHash } from "node:crypto";
import { readFile, readdir, stat } from "node:fs/promises";
import { dirname, join, posix, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { setTimeout as delay } from "node:timers/promises";
import { languages, localized } from "../src/lib/languages.ts";
import {
  assetLimit,
  downloadOrigin,
  feedOrigin,
  filenames,
  origin,
  repo,
} from "./release.mjs";
import { verifyLocalDownloads, verifyOnlineDownloads } from "./verify-downloads.mjs";
import { verifyEdge, verifyApi } from "./edge.mjs";

const dist = resolve(
  dirname(fileURLToPath(import.meta.url)),
  "../../target/official-web/dist",
);
const release = JSON.parse(await readFile(join(dist, "release.json"), "utf8"));
async function files(dir, prefix = "") {
  const all = [];
  for (const entry of await readdir(join(dir, prefix), {
    withFileTypes: true,
  })) {
    const path = posix.join(prefix, entry.name);
    if (entry.isDirectory()) all.push(...(await files(dir, path)));
    else if (entry.isFile()) all.push(path);
  }
  return all;
}
function inspectPage(source) {
  const ids = new Set(),
    links = [],
    alternates = new Map(),
    schemas = [];
  let canonical,
    policy,
    themeBoot = false;
  const executableHashes = [],
    scriptSources = [];
  function walk(node) {
    const attrs = Object.fromEntries(
      (node.attrs ?? []).map((a) => [a.name, a.value]),
    );
    if (attrs.id) ids.add(attrs.id);
    // next-themes applies the stored theme before the first paint.
    if (
      node.tagName === "script" &&
      !attrs.src &&
      node.childNodes.some((n) => n.value?.includes("argus-theme"))
    )
      themeBoot = true;
    if (node.tagName === "script" && attrs.src) scriptSources.push(attrs.src);
    for (const key of ["href", "src"])
      if (attrs[key]) links.push(attrs[key]);
    if (attrs.srcset && !attrs.srcset.startsWith("data:")) {
      for (const item of attrs.srcset.split(","))
        links.push(item.trim().split(/\s+/)[0]);
    }
    if (node.tagName === "link" && attrs.rel === "canonical")
      canonical = attrs.href;
    if (
      node.tagName === "meta" &&
      attrs["http-equiv"] === "content-security-policy"
    )
      policy = attrs.content;
    if (
      node.tagName === "script" &&
      !attrs.src &&
      (!attrs.type ||
        ["module", "text/javascript", "application/javascript"].includes(
          attrs.type,
        ))
    ) {
      const source = node.childNodes.map((n) => n.value ?? "").join("");
      executableHashes.push(
        "sha256-" + createHash("sha256").update(source).digest("base64"),
      );
    }
    if (node.tagName === "link" && attrs.hreflang)
      alternates.set(attrs.hreflang, attrs.href);
    if (node.tagName === "script" && attrs.type === "application/ld+json")
      schemas.push(
        JSON.parse(node.childNodes.map((n) => n.value ?? "").join("")),
      );
    for (const child of node.childNodes ?? []) walk(child);
  }
  walk(parse(source));
  return {
    ids,
    links,
    alternates,
    schemas,
    canonical,
    policy,
    executableHashes,
    scriptSources,
    themeBoot,
  };
}
function checkPageShell(page, url) {
  assert(page.themeBoot, url + ": missing theme script");
  const policy = page.policy
    ?.split(";")
    .find((d) => d.trim().startsWith("script-src "));
  assert(
    policy && !policy.includes("'unsafe-inline'"),
    url + ": invalid script policy",
  );
  for (const hash of page.executableHashes)
    assert(
      policy.includes("'" + hash + "'"),
      url + ": inline script blocked by CSP: " + hash,
    );
  for (const src of page.scriptSources)
    assert.equal(
      new URL(src, url).origin,
      origin,
      url + ": unexpected external script",
    );
}
async function local() {
  const dir = join(dist, "site");
  const siteFiles = new Set(await files(dir)),
    pages = new Map();
  for (const file of siteFiles) {
    if (file.endsWith(".html"))
      pages.set(file, inspectPage(await readFile(join(dir, file), "utf8")));
  }
  let links = 0;
  for (const [file, page] of pages) {
    const from = origin + "/" + file.replace(/index\.html$/, "");
    checkPageShell(page, from);
    // The page's address returns this file for Accept: text/markdown.
    if (file.endsWith("index.html") && !["404/index.html", "_not-found/index.html"].includes(file)) {
      const copy = file.replace(/html$/, "md");
      assert(siteFiles.has(copy), "Missing Markdown copy " + copy);
      const markdown = await readFile(join(dir, copy), "utf8");
      assert(
        markdown.startsWith("---\ntitle: ") &&
          markdown.includes(`\nurl: "${from}"\n---\n\n`) &&
          /^# \S/m.test(markdown),
        copy + ": unexpected front matter or body",
      );
    }
    for (const href of page.links) {
      const url = new URL(href, from);
      if (url.origin !== origin) continue;
      const target =
        decodeURIComponent(url.pathname).slice(1) +
        (url.pathname.endsWith("/") ? "index.html" : "");
      assert(siteFiles.has(target), file + ": missing " + href);
      if (url.hash && pages.has(target))
        assert(
          pages.get(target).ids.has(decodeURIComponent(url.hash.slice(1))),
          file + ": missing anchor " + href,
        );
      links++;
    }
  }
  for (const path of [
    "",
    "download/",
    "changelog/",
    "security/",
    "privacy/",
  ]) {
    for (const { id } of languages) {
      const prefix = id === "zh" ? "" : id + "/";
      const page = pages.get(prefix + path + "index.html");
      assert(page, "Missing localized page " + prefix + path);
      assert.equal(page.canonical, origin + "/" + prefix + path);
      if (path === "download/") {
        for (const file of Object.values(release.files)) {
          assert(page.links.includes(file.url) && page.links.includes(file.upstream), "Missing download link for " + file.name);
        }
      }
      for (const alternate of languages)
        assert.equal(page.alternates.get(alternate.tag), origin + localized(alternate.id, "/" + path));
      if (path === "" || path === "download/") {
        const app = page.schemas.find(
          (s) => s["@type"] === "SoftwareApplication",
        );
        assert.equal(app?.softwareVersion, release.version);
        assert.equal(app.downloadUrl, release.files.installer.url);
        assert.equal(app.offers.price, "0");
      }
      if (path === "")
        assert(
          page.schemas.find((s) => s["@type"] === "FAQPage")?.mainEntity
            .length,
          prefix + ": missing FAQ structured data",
        );
    }
  }
  const { editions, editionsEn } = JSON.parse(
    await readFile(join(dist, "input/site.json"), "utf8"),
  );
  assert.deepEqual(
    editions.map((edition) => edition.base),
    ["/docs/", "/docs/dev/"],
  );
  assert.deepEqual(
    editionsEn.map((edition) => edition.base),
    ["/en/docs/", "/en/docs/dev/"],
  );
  const sitemap = await readFile(join(dir, "sitemap.xml"), "utf8");
  for (const group of [editions, editionsEn]) {
    for (const edition of group) {
      const index = pages.get(edition.base.slice(1) + "index.html");
      // The sidebar lists every chapter's pages; a page with pages of its own is a
      // folder that opens on its page, so those pages are linked from there.
      const openedFrom = new Map(
        edition.nav.flatMap((navGroup) =>
          navGroup.items.flatMap((item) => (item.children ?? []).map((child) => [child.path, item.path])),
        ),
      );
      const linked = (url) =>
        index.links.includes(url) ||
        Boolean(pages.get(openedFrom.get(url)?.slice(1) + "index.html")?.links.includes(url));
      for (const [file, url] of Object.entries(edition.routes)) {
        const page = pages.get(url.slice(1) + "index.html");
        assert(page, "Missing document " + url);
        // Development pages that the stable edition also has defer to it.
        const canonical =
          (edition.id === "dev" && group[0].routes[file]) || url;
        assert.equal(page.canonical, origin + canonical);
        assert.equal(
          sitemap.includes("<loc>" + origin + url + "</loc>"),
          canonical === url,
          "Sitemap entry for " + url,
        );
        assert(linked(url), "Document missing from navigation: " + url);
        assert(page.schemas.some((s) => s["@type"] === "BreadcrumbList"), url);
        // "Copy Markdown" and "View as Markdown" read this file.
        assert(siteFiles.has("llms.mdx" + url + "content.md"), "Missing Markdown for " + url);
      }
    }
  }
  const moved = await readFile(join(dir, "_redirects"), "utf8");
  for (const { id } of languages) {
    const from = localized(id, "/signing/");
    const to = localized(id, "/download/");
    assert(!pages.has(from.slice(1) + "index.html"), "Obsolete page " + from);
    assert(pages.get(to.slice(1) + "index.html").ids.has("checksums"), "Missing checksum anchor on " + to);
    for (const path of [from, from + "index.md"])
      assert(moved.split(/\r?\n/).includes(`${path} ${to}#checksums 301`), "Missing redirect for " + path);
  }
  // Each old address also redirects as index.md, where requests for Markdown arrive.
  for (const from of ["/questions/", "/en/questions/", "/search/"].flatMap((path) => [path, path + "index.md"]))
    assert(
      moved.split("\n").some((line) => line.startsWith(from + " ")),
      "Missing redirect for " + from,
    );
  // The search dialog loads one exported compact index per edition.
  for (const [edition, base, devBase] of [
    ["stable", "/docs/", "/docs/dev/"],
    ["dev", "/docs/", "/docs/dev/"],
    ["en-stable", "/en/docs/", "/en/docs/dev/"],
    ["en-dev", "/en/docs/", "/en/docs/dev/"],
  ]) {
    const isDev = edition.endsWith("dev");
    const index = JSON.parse(await readFile(join(dir, "docs-search", edition + ".json"), "utf8"));
    const pagesList = Array.isArray(index.pages) ? index.pages : [];
    assert(
      index.v === 1 &&
        index.edition === edition &&
        pagesList.length > 0 &&
        pagesList.every(
          ([url, title, , sections]) =>
            typeof url === "string" &&
            typeof title === "string" &&
            Array.isArray(sections) &&
            url.startsWith(base) &&
            (url === devBase || url.startsWith(devBase)) === isDev,
        ),
      "Invalid search index for the " + edition + " edition",
    );
  }
  const llms = await readFile(join(dir, "llms.txt"), "utf8");
  assert(
    llms.startsWith("# Argus\n\n> ") && llms.includes(release.files.installer.url),
    "Invalid llms.txt",
  );
  for (const [, url] of llms.matchAll(/\]\((https:[^)]+)\)/g)) {
    const { pathname } = new URL(url);
    if (url.startsWith(origin))
      assert(
        siteFiles.has(
          decodeURIComponent(pathname).slice(1) +
            (pathname.endsWith("/") ? "index.html" : ""),
        ),
        "llms.txt: missing " + url,
      );
  }
  assert(siteFiles.has("llms-full.txt"), "Missing llms-full.txt");
  const robots = await readFile(join(dir, "robots.txt"), "utf8");
  assert(
    /^User-agent: \*\nContent-Signal: ai-train=(?:yes|no), search=(?:yes|no), ai-input=(?:yes|no)\n/.test(robots) &&
      robots.includes("\nDisallow: /*index.md$\n"),
    "Invalid robots.txt",
  );
  const security = await readFile(join(dir, ".well-known/security.txt"), "utf8");
  assert(
    security.includes("Expires:") &&
      security.includes(`Canonical: ${origin}/.well-known/security.txt`) &&
      security.includes(`${repo}/security/advisories/new`),
    "Invalid security.txt",
  );
  for (const service of ["site", "downloads", "updates", "www"]) {
    const items = await files(join(dist, service));
    assert(items.length <= (process.env.ARGUS_EDGE_ENABLED === "true" ? 100000 : 20000));
    for (const item of items)
      assert(
        (await stat(join(dist, service, item))).size <= assetLimit,
        `${service}/${item} exceeds static asset size`,
      );
  }
  await verifyLocalDownloads(dist, release);
  for (const channel of ["latest", "beta"]) {
    const m = JSON.parse(
      await readFile(join(dist, "updates", channel + ".json"), "utf8"),
    );
    const hasArm64 = Boolean(m.platforms["windows-aarch64"]);
    const names = filenames(m.version, hasArm64);
    const expected = `${downloadOrigin}/v${m.version}/${names.installer}`;
    for (const key of ["windows-x86_64", "windows-x86_64-nsis"])
      assert.equal(m.platforms[key].url, expected);
    if (names.installerArm64) {
      const expectedArm64 = `${downloadOrigin}/v${m.version}/${names.installerArm64}`;
      for (const key of ["windows-aarch64", "windows-aarch64-nsis"])
        assert.equal(m.platforms[key].url, expectedArm64);
    }
  }
  console.log(
    `Validated ${pages.size} HTML files, ${links} internal links and anchors, verified downloads and static asset limits.`,
  );
}

async function online(service) {
  if (service === "api" || (service === "downloads" && process.env.ARGUS_EDGE_ENABLED === "true")) {
    const verify = service === "api" ? verifyApi : verifyEdge;
    for (let attempt = 0; ; attempt++) {
      try {
        return await verify(release);
      } catch (error) {
        // Retry metadata while the new version propagates. Full downloads have their own retry budget.
        if (attempt === 4 || error.message.startsWith("Public verification failed:")) throw error;
        await delay(2000 * (attempt + 1));
      }
    }
  }
  if (service === "downloads") return verifyOnlineDownloads(release);
  const targets =
    service === "updates"
      ? (await readdir(join(dist,"updates"))).filter(n => n.endsWith(".json")).map(n => [feedOrigin + "/" + n, null])
      : service === "www"
        ? [["https://www.argustask.com/download/", null]]
        : [
            ...languages.flatMap(({ id }) => ["/", "/download/", "/changelog/"].map(path => [origin + localized(id, path), null])),
            [origin + "/docs/guide/", null],
            [origin + "/docs/dev/", null],
            [origin + "/en/docs/guide/", null],
            [origin + "/en/docs/dev/", null],
            [origin + "/docs-search/stable.json", null],
            [origin + "/docs-search/dev.json", null],
            [origin + "/docs-search/en-stable.json", null],
            [origin + "/docs-search/en-dev.json", null],
            [origin + "/.well-known/security.txt", null],
            [origin + "/robots.txt", null],
            [origin + "/en/download/index.md", null],
          ];
  for (const [url] of targets) {
    let last;
    for (let attempt = 0; attempt < 6; attempt++) {
      try {
        const res = await fetch(url, {
          redirect: service === "www" ? "manual" : "follow",
          signal: AbortSignal.timeout(20000),
        });
        if (service === "www") {
          assert([301, 308].includes(res.status));
          assert.equal(res.headers.get("location"), origin + "/download/");
        } else {
          assert.equal(res.status, 200, url);
          if (service === "updates") {
            const name = new URL(url).pathname.slice(1);
            assert.deepEqual(
              await res.json(),
              JSON.parse(await readFile(join(dist, "updates", name), "utf8")),
            );
          } else {
            if (url.endsWith("/"))
              assert(
                res.headers.get("cache-control")?.includes("no-transform"),
                url + ": missing HTML cache policy",
              );
            // Exactly the files local() checked: an older deployment or an edge
            // rewrite would also break the CSP hashes of the inline scripts.
            const { pathname } = new URL(url);
            const built = await readFile(
              join(
                dist,
                "site",
                decodeURIComponent(pathname) +
                  (pathname.endsWith("/") ? "index.html" : ""),
              ),
            );
            const body = Buffer.from(await res.arrayBuffer());
            assert(
              body.equals(built),
              `${url}: serves ${body.length} bytes that differ from the ${built.length}-byte build`,
            );
          }
        }
        console.log(`Verified ${url}`);
        last = null;
        break;
      } catch (error) {
        last = error;
        if (attempt < 5) await delay(Math.min(10000, 1200 * 2 ** attempt));
      }
    }
    if (last)
      throw Error(`Public verification failed: ${url}`, { cause: last });
  }
  if (service === "site") await negotiation();
}

// Accept: text/markdown reaches index.md through a URL Rewrite Rule configured
// in the Cloudflare dashboard, outside this deployment, so a missing rule only
// warns.
async function negotiation() {
  const url = origin + "/en/download/";
  try {
    const res = await fetch(url, {
      headers: { Accept: "text/markdown, text/html;q=0.9" },
      signal: AbortSignal.timeout(20000),
    });
    const built = await readFile(join(dist, "site/en/download/index.md"));
    const body = Buffer.from(await res.arrayBuffer());
    assert.equal(res.status, 200);
    assert(res.headers.get("content-type")?.startsWith("text/markdown"), "returns " + res.headers.get("content-type"));
    assert(body.equals(built), "differs from the build");
    console.log(`Verified Markdown negotiation at ${url}`);
  } catch (error) {
    const message = `Markdown negotiation at ${url} failed (${error.message}). Check the URL Rewrite Rule in docs/development/website.md.`;
    console.warn(process.env.GITHUB_ACTIONS ? "::warning::" + message : message);
  }
}
const service = process.argv[2];
if (service && !["site", "downloads", "updates", "www", "api"].includes(service))
  throw Error("Unknown verification target");
if (service) await online(service);
else await local();
