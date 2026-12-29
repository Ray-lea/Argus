import { dl, github, isPackage, keyOf, latestPath, site, versionOf, versionPattern } from "./catalog.mjs";
import { reserveReads, throttle } from "./limits.mjs";
import { parsePolicy } from "./policy.mjs";

const safety = {
  "Strict-Transport-Security": "max-age=31536000; includeSubDomains",
  "X-Content-Type-Options": "nosniff",
  "Referrer-Policy": "no-referrer",
};
const empty = (status, extra) =>
  new Response(null, { status, headers: { ...safety, "Cache-Control": "no-store", ...extra } });
const redirect = (location) => empty(302, { Location: location });

// Ignore malformed or multipart requests. A valid but unsatisfiable range gets 416.
export function byteRange(header, size) {
  const m = /^bytes=(\d*)-(\d*)$/i.exec(header ?? "");
  if (!m || (!m[1] && !m[2])) return;
  const offset = m[1] ? Number(m[1]) : Math.max(0, size - Number(m[2]));
  const end = m[1] && m[2] ? Math.min(size - 1, Number(m[2])) : size - 1;
  if (offset > end) return null;
  return { offset, length: end - offset + 1 };
}

async function serve(request, env, ctx, file, edge) {
  const { path, size, sha256 } = file;
  const etag = '"' + sha256 + '"';
  const headers = {
    ...safety,
    ETag: etag,
    "Accept-Ranges": "bytes",
    "Cache-Control": "public, max-age=0, must-revalidate, no-transform",
    "Content-Type": "application/octet-stream",
    "Content-Disposition": 'attachment; filename="' + path.split("/")[2] + '"',
    "Content-Length": String(size),
  };
  const matches = request.headers
    .get("if-none-match")
    ?.split(",")
    .map((s) => s.trim().replace(/^W\//, ""));
  if (matches?.includes(etag) || matches?.includes("*")) return new Response(null, { status: 304, headers });
  const head = request.method === "HEAD";
  const ifRange = request.headers.get("if-range");
  const range =
    head || (ifRange && ifRange !== etag) ? undefined : byteRange(request.headers.get("range"), size);
  if (range === null) return empty(416, { "Content-Range": "bytes */" + size });
  const policy = parsePolicy(env.EDGE_LIMITS, "downloads");
  if (!head && (!range || !policy || range.length > policy.largeBytes)) {
    const limited = await throttle(request, env.LARGE);
    if (limited) return limited;
  }
  const key = keyOf(file);
  // Consult the current catalog before the CDN, including on withdrawals.
  const cacheKey = dl + "/_cache/" + key;
  if (range) {
    headers["Content-Range"] = "bytes " + range.offset + "-" + (range.offset + range.length - 1) + "/" + size;
    headers["Content-Length"] = String(range.length);
  }
  const hit =
    !head &&
    edge &&
    (await edge
      .match(
        new Request(cacheKey, {
          headers: range ? { Range: "bytes=" + range.offset + "-" + (range.offset + range.length - 1) } : {},
        }),
      )
      .catch(() => null));
  const status = range ? 206 : 200;
  let body;
  if (
    hit &&
    hit.status === status &&
    hit.headers.get("content-length") === headers["Content-Length"] &&
    (!range || hit.headers.get("content-range") === headers["Content-Range"])
  ) {
    body = hit.body;
  } else {
    await hit?.body?.cancel();
    const fill = edge && !head && !range;
    if (!policy || !(await reserveReads(env.COUNTS, fill ? 2 : 1, policy.dailyReads)))
      return redirect(github + "/releases/download" + path);
    const object = head ? await env.FILES.head(key) : await env.FILES.get(key, { range });
    if (
      !object ||
      object.size !== size ||
      (range && (object.range?.offset !== range.offset || object.range?.length !== range.length))
    ) {
      await object?.body?.cancel();
      return empty(503);
    }
    body = object.body;
    // A separate stream keeps a slow client from buffering an entire EXE in memory.
    if (fill)
      ctx.waitUntil(
        (async () => {
          const copy = await env.FILES.get(key);
          if (copy?.size === size)
            await edge.put(
              cacheKey,
              new Response(copy.body, {
                headers: { ...headers, "Cache-Control": "public, max-age=86400, no-transform" },
              }),
            );
          else await copy?.body?.cancel();
        })().catch(() => console.warn({ event: "cache-fill-failed" })),
      );
  }
  // Count full responses started, never visitors, probes, or individual fragments.
  if (!head && !range && !file.until)
    ctx.waitUntil(
      env.COUNTS.prepare(
        "INSERT INTO downloads (path, total) VALUES (?, 1) ON CONFLICT(path) DO UPDATE SET total = total + 1",
      )
        .bind(path)
        .run()
        .catch(() => console.warn({ event: "counter-failed" })),
    );
  return new Response(head ? null : body, { status, headers });
}

export async function download(request, env, ctx, catalog, edge) {
  if (!["GET", "HEAD"].includes(request.method)) return empty(405, { Allow: "GET, HEAD" });
  const limited = await throttle(request, env.REQUESTS);
  if (limited) return limited;
  const { pathname: path } = new URL(request.url);
  if (path === "/") return redirect(site + "/download/");
  if (path === "/channels.json")
    return new Response(request.method === "HEAD" ? null : JSON.stringify(catalog), {
      headers: { ...safety, "Content-Type": "application/json", "Cache-Control": "no-store" },
    });
  if (path.startsWith("/latest/")) {
    const file = catalog.files.find((f) => versionOf(f.path) === catalog.stable && latestPath(f.path) === path);
    return file ? redirect(dl + file.path) : empty(404);
  }
  const version = versionOf(path);
  if (!path.startsWith("/v") || !versionPattern.test(version)) return empty(404);
  if (catalog.withdrawn.includes(version)) return empty(410);
  const active = [catalog.stable, catalog.beta].includes(version);
  if (isPackage(path)) {
    const file = catalog.files.find((f) => f.path === path);
    if (file && (!file.until || Date.now() < file.until)) {
      try {
        return await serve(request, env, ctx, file, edge);
      } catch {
        return empty(503);
      }
    }
  } else if (/^\/v[^/]+\/(?:SHA256SUMS\.txt|release-notes\.[a-z]{2,3}-[A-Z]{2}\.json)$/.test(path)) {
    if (active) {
      const asset = await env.ASSETS.fetch(request);
      if (asset.status === 200 || asset.status === 304) return asset;
      await asset.body?.cancel();
      return empty(asset.status === 404 ? 404 : 503);
    }
  } else return empty(404);
  return active ? empty(404) : redirect(github + "/releases/download" + path);
}

export default {
  fetch(request, env, ctx) {
    return download(request, env, ctx, env.CATALOG, caches.default);
  },
};
