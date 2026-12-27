// Serves the last build (target/official-web/dist/site) the way Cloudflare
// does: folders answer with index.html, other paths with 404.html.
import { createServer } from "node:http";
import { glob, readFile, stat } from "node:fs/promises";
import { extname, join, normalize, sep } from "node:path";
import { workDir } from "./paths.mjs";

const root = join(workDir, "dist", "site");
// Next's router requests dotted segment filenames. On Windows the static
// exporter can leave the same files nested under a __next.* directory.
const segments = new Map();
for await (const file of glob("**/__next.*/**/*.txt", { cwd: root })) {
  const parts = file.split(sep);
  const segment = parts.splice(parts.findIndex(part => part.startsWith("__next.")));
  segments.set(join(root, ...parts, segment.join(".")), join(root, file));
}

// The site's _redirects contains exact local paths, including old policy URLs.
const redirects = new Map();
for (const line of (await readFile(join(root, "_redirects"), "utf8")).split(/\r?\n/)) {
  const [from, to, status] = line.trim().split(/\s+/);
  if (from.startsWith("/") && to?.startsWith("/") && status === "301") redirects.set(from, to);
}
const types = {
  ".html": "text/html; charset=utf-8",
  ".js": "text/javascript; charset=utf-8",
  ".css": "text/css; charset=utf-8",
  ".json": "application/json; charset=utf-8",
  ".txt": "text/plain; charset=utf-8",
  ".md": "text/markdown; charset=utf-8",
  ".svg": "image/svg+xml",
  ".png": "image/png",
  ".webp": "image/webp",
  ".woff2": "font/woff2",
  ".xml": "application/xml",
};
const args = process.argv.slice(2);
const at = args.findIndex((arg) => arg === "--port" || arg === "-p");
const port = Number(at >= 0 ? args[at + 1] : 4321);

async function resolve(pathname) {
  const requested = normalize(join(root, decodeURIComponent(pathname)));
  const path = segments.get(requested) ?? requested;
  if (!path.startsWith(root)) return null;
  try {
    const info = await stat(path);
    if (info.isFile()) return path;
    if (info.isDirectory()) return (await stat(join(path, "index.html"))).isFile() ? join(path, "index.html") : null;
  } catch {
    return null;
  }
  return null;
}

createServer(async (request, response) => {
  const url = new URL(request.url ?? "/", "http://localhost");
  const redirect = redirects.get(url.pathname);
  if (redirect) {
    const destination = new URL(redirect, url);
    response.writeHead(301, { location: destination.pathname + url.search + destination.hash });
    return response.end();
  }
  if (!url.pathname.endsWith("/") && !extname(url.pathname) && (await resolve(url.pathname + "/"))) {
    response.writeHead(308, { location: url.pathname + "/" + url.search });
    return response.end();
  }
  const file = await resolve(url.pathname);
  const target = file ?? join(root, "404.html");
  response.writeHead(file ? 200 : 404, {
    "content-type": types[extname(target)] ?? "application/octet-stream",
  });
  response.end(await readFile(target));
}).listen(port, () => console.log(`[website] Serving ${root} at http://localhost:${port}/`));
