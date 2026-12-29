// Run against two local Wrangler instances seeded with the current release.
import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { readFile } from "node:fs/promises";
import { join } from "node:path";
import { workDir } from "./paths.mjs";
import { keyOf, latestPath, validateCatalog, versionOf } from "../workers/catalog.mjs";
import { runWrangler } from "./deploy.mjs";
import { verifyInputs } from "./edge.mjs";

if (process.argv[2] === "--seed") {
  const config = "target/official-web/edge/downloads.json";
  const settings = JSON.parse(await readFile(join(workDir, "edge/downloads.json"), "utf8"));
  const catalog = validateCatalog(settings.vars.CATALOG);
  const local = ["--local", "--config", config, "--persist-to", "target/official-web/edge/test-state"];
  await verifyInputs(catalog, join(workDir, "cache"));
  await runWrangler(["d1", "execute", "COUNTS", ...local, "--file", "website/cloudflare/counts.sql", "--yes"]);
  for (const file of catalog.files.filter((f) => !f.until))
    await runWrangler(["r2", "object", "put", settings.r2_buckets[0].bucket_name + "/" + keyOf(file),
      ...local, "--file", "target/official-web/cache" + file.path]);
  process.exit(0);
}

const url = "http://127.0.0.1:18787";
const get = (path, headers, method = "GET") =>
  fetch(url + path, {
    redirect: "manual",
    signal: AbortSignal.timeout(30000),
    method,
    headers,
  });
const catalog = validateCatalog(await (await get("/channels.json")).json());
const release = JSON.parse(await readFile(join(workDir, "dist/release.json"), "utf8"));
assert.equal(catalog.stable, release.version);
assert.equal(catalog.beta, release.beta);
for (const { path, size, sha256 } of catalog.files.filter((f) => !f.until)) {
  const meta = await get(path, {}, "HEAD");
  assert.equal(meta.status, 200);
  assert.equal(meta.headers.get("content-length"), String(size));
  const etag = meta.headers.get("etag");
  assert.equal(etag, '"' + sha256 + '"');
  if (versionOf(path) === catalog.stable) {
    const alias = await get(latestPath(path));
    assert.equal(alias.status, 302);
    // Wrangler's local proxy rewrites same-host redirects to loopback.
    assert([url + path, "https://dl.argustask.com" + path].includes(alias.headers.get("location")));
    assert.equal(alias.headers.get("cache-control"), "no-store");
  }
  const full = await get(path);
  assert.equal(full.status, 200);
  const hash = createHash("sha256");
  for await (const block of full.body) hash.update(block);
  assert.equal(hash.digest("hex"), sha256);
  const part = Math.floor(size / 3);
  const resumed = createHash("sha256");
  for (const [start, end] of [
    [0, part - 1],
    [part, part * 2 - 1],
    [part * 2, size - 1],
  ]) {
    const r = await get(path, { Range: "bytes=" + start + "-" + end, "If-Range": etag });
    assert.equal(r.status, 206);
    assert.equal(r.headers.get("content-range"), "bytes " + start + "-" + end + "/" + size);
    for await (const chunk of r.body) resumed.update(chunk);
  }
  assert.equal(resumed.digest("hex"), sha256);
  assert.equal((await get(path, { "If-None-Match": etag })).status, 304);
  assert.equal((await get(path, { Range: "bytes=" + size + "-" })).status, 416);
  console.log("Full and resumed SHA-256 OK", path, size);
}
for (const [path, status] of [
  ["/unknown", 404],
  ["/", 302],
  ["/v0.1.0/Argus_0.1.0_x64.exe", 302],
]) {
  const response = await get(path);
  assert.equal(response.status, status);
  assert.equal(response.headers.get("cache-control"), "no-store");
}
const project = await fetch("http://127.0.0.1:18788/v1/project");
assert.equal(project.headers.get("access-control-allow-origin"), "https://argustask.com");
const stats = await project.json();
assert.equal(stats.version, release.version);
assert(Number.isSafeInteger(stats.stars));
console.log("Aliases, error caching and project API OK");
