import test from "node:test";
import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { mkdtemp, mkdir, readFile, writeFile, rm } from "node:fs/promises";
import { join } from "node:path";
import { tmpdir } from "node:os";
import {
  day,
  dl,
  feed,
  github,
  keyOf,
  nextCatalog,
  prunePackages,
  site,
} from "../../website/workers/catalog.mjs";
import { byteRange, download } from "../../website/workers/downloads.mjs";
import { project, refresh, scheduled, transition } from "../../website/workers/api.mjs";
import { inspectSite } from "../../website/workers/probe.mjs";
import {
  publishEdge,
  deploymentPolicy,
  settings,
  storageBudget,
  withPrivateConfig,
  verifyApi,
  verifyEdge,
  verifyInputs,
} from "../../website/scripts/edge.mjs";
import { clientKey, nearLimit, reserveReads } from "../../website/workers/limits.mjs";
import { parsePolicy, workerPolicy } from "../../website/workers/policy.mjs";
import { repoRoot } from "../../website/scripts/paths.mjs";
import { DatabaseSync } from "node:sqlite";
import { bucketAccess } from "../../website/scripts/r2-s3.mjs";
import { readFileSync } from "node:fs";
import { filenames } from "../../website/scripts/release.mjs";

const body = Buffer.from("MZfoo");
const policy = {
  downloadPerMinute: 53, largePerMinute: 7, apiPerMinute: 11, largeBytes: 3,
  dailyReads: 101, storageBytes: 12345, warningPercent: 61, alertFailures: 3, staleMinutes: 16,
};
const { dailyReads, storageBytes } = policy;
const sha256 = createHash("sha256").update(body).digest("hex");
const now = Date.UTC(2026, 11, 25);
function release(version = "1.0.0", beta = version) {
  const downloads = [...new Set([version, beta])].map((v) => {
    const files = {};
    for (const [kind, name] of Object.entries(filenames(v, true))) {
      const path = "/v" + v + "/" + name;
      files[kind] = {
        name,
        size: body.length,
        sha256,
        url: dl + path,
        upstream: github + "/releases/download" + path,
      };
    }
    return { version: v, files };
  });
  return { version, beta, downloads };
}

const first = nextCatalog(release(), null, [], now);
const current = release("1.1.0", "1.2.0-beta.1");
const catalog = nextCatalog(current, null, ["0.3.1"], now);

test("channel rotation keeps only active files and one non-extending grace period", () => {
  assert.equal(first.files.length, 4);
  const second = nextCatalog(current, first, [], now);
  assert.equal(second.files.length, 12);
  assert.equal(second.files.at(-1).until, now + day);
  const again = nextCatalog(current, second, [], now + 1000);
  assert.deepEqual(again, second);
  assert.equal(nextCatalog(current, again, [], now + day).files.length, 8);
  assert.equal(nextCatalog(current, second, ["1.0.0"], now).files.length, 8);
  assert.equal(
    nextCatalog(release("1.0.0", "1.2.0-beta.1"), again, [], now).files.filter((f) => f.until).length,
    4,
  );
  const broken = release();
  broken.downloads[0].files.installer.sha256 = "0".repeat(64);
  assert.throws(() => nextCatalog(broken, first, [], now), /changed in place/);
  assert.throws(() => nextCatalog(current, null, [current.beta], now), /Invalid/);
});

test("cleanup is prefix-scoped, paginated and protects new uploads and the beta channel", async () => {
  const old = first.files[0];
  const item = (key, age = day * 3) => ({ key, uploaded: new Date(now - age) });
  const removed = [];
  const bucket = {
    list: async ({ prefix, cursor }) => {
      assert.equal(prefix, "packages/");
      return cursor
        ? { objects: [item(keyOf(old)), item(keyOf(catalog.files[5]))] }
        : {
            objects: [
              item("other"),
              item("packages/README"),
              item(keyOf(catalog.files[0])),
              item(keyOf(first.files[1]), 100),
            ],
            truncated: true,
            cursor: "again",
          };
    },
    delete: async (keys) => removed.push(...keys),
  };
  await prunePackages(bucket, catalog, now);
  assert.deepEqual(removed, [keyOf(old)]);
  removed.length = 0;
  await prunePackages(bucket, nextCatalog(current, first, [], now), now);
  assert.deepEqual(removed, []);
  await assert.rejects(prunePackages(bucket, { ...catalog, files: [] }, now));
  assert.deepEqual(removed, []);
});

test("publisher verifies every byte before remote writes and requires real bindings", async (t) => {
  const dir = await mkdtemp(join(tmpdir(), "argus-edge-"));
  t.after(() => rm(dir, { recursive: true, force: true }));
  await mkdir(join(dir, "v1.0.0"));
  for (const file of first.files) await writeFile(join(dir, file.path), body);
  await verifyInputs(first, dir);
  const config = await settings("downloads", first, true);
  const calls = [];
  const run = async (args) => {
    calls.push(args);
  };
  await publishEdge(config, "test.json", true, run, dir);
  assert.deepEqual(calls.splice(0), [["deploy", "--config", "test.json", "--dry-run"]]);
  const staged = [];
  await assert.rejects(publishEdge(config, "test.json", false, run, dir), /Private Worker/);
  await publishEdge(config, "test.json", false, run, dir, {
    put: (f, path) => staged.push([f.name ?? f.path, path]),
  }, "test-secrets.json");
  assert.deepEqual(calls.at(-1).slice(-2), ["--secrets-file", "test-secrets.json"]);
  assert.deepEqual(
    calls.splice(0).map((a) => a[0]),
    ["d1", "deploy"],
  );
  assert.deepEqual(
    staged,
    first.files.map((f) => [f.path, join(dir, f.path)]),
  );
  await publishEdge(config, "test.json", false, run, dir, undefined, "test-secrets.json");
  assert.deepEqual(
    calls.map((a) => a[0]),
    ["d1", "r2", "r2", "r2", "r2", "deploy"],
  );
  assert.deepEqual(
    calls.slice(1, -1).map((a) => a[3]),
    first.files.map((f) => "argustask-releases/" + keyOf(f)),
  );
  calls.length = 0;
  await assert.rejects(
    publishEdge(
      config,
      "test.json",
      false,
      async (args) => {
        await run(args);
        if (calls.length === 5) throw Error("R2 unavailable");
      },
      dir,
      undefined,
      "test-secrets.json",
    ),
    /R2 unavailable/,
  );
  assert(!calls.some((a) => a[0] === "deploy"));
  calls.length = 0;
  await writeFile(join(dir, first.files[2].path), "wrong");
  await assert.rejects(verifyInputs(first, dir));
  await assert.rejects(publishEdge(config, "test.json", false, run, dir, undefined, "test-secrets.json"));
  assert.equal(calls.length, 0);
  await assert.rejects(settings("downloads", first, false, {}), /COUNTS_ID/);
  await assert.rejects(
    settings("api", {}, false, { ARGUS_COUNTS_ID: "1".repeat(8) + "-1111-1111-1111-111111111111" }),
    /STATS_ID/,
  );
  const api = await settings("api", {}, true);
  assert.deepEqual(api.triggers.crons, ["*/5 * * * *"]);
  assert.equal(api.workers_dev, false);
});

test("bucket token stays out of command lines and storage checks reject incomplete S3 inventories", async () => {
  const id = "1".repeat(32),
    account = "a".repeat(32),
    token = "fixture-only",
    bucket = "argustask-releases";
  const request = async (url) =>
    url.includes("/accounts/") ? Response.json({ result: { status: "active", id } }) : Response.error();
  const calls = [];
  const listing = { KeyCount: 1, Contents: [{ Key: "existing", Size: 123 }], IsTruncated: false };
  const spawn = (bin, args, options) => {
    assert.equal(bin, "aws");
    assert(!args.join(" ").includes(token));
    assert.equal(options.env.AWS_ACCESS_KEY_ID, id);
    assert.equal(options.env.AWS_SECRET_ACCESS_KEY, createHash("sha256").update(token).digest("hex"));
    assert(!("CLOUDFLARE_API_TOKEN" in options.env));
    assert(args.includes("https://" + account + ".r2.cloudflarestorage.com") && args.includes(bucket));
    calls.push(args[1]);
    return { status: 0, stdout: JSON.stringify(args[1] === "list-objects-v2" ? listing : { ETag: "ok" }) };
  };
  const access = await bucketAccess(account, token, bucket, { request, spawn });
  assert.equal(storageBudget(first, access.inventory, storageBytes), 123 + first.files.reduce((a, f) => a + f.size, 0));
  access.put(first.files[0], "example.exe");
  assert.deepEqual(calls, ["list-objects-v2", "put-object"]);
  listing.IsTruncated = true;
  await assert.rejects(bucketAccess(account, token, bucket, { request, spawn }), /Incomplete/);
  await assert.rejects(
    bucketAccess(account, token, bucket, { request, spawn: () => ({ status: 1, stderr: "AccessDenied" }) }),
    /AccessDenied/,
  );
  await assert.rejects(
    bucketAccess(account, token, bucket, { request: async () => new Response(null, { status: 403 }), spawn }),
    /verify/,
  );
});

function fixture() {
  let total = 0;
  const stored = new Map();
  const mail = [];
  const env = {
    EDGE_LIMITS: workerPolicy(policy, "downloads"),
    REQUESTS: { limit: async () => ({ success: true }) },
    LARGE: { limit: async () => ({ success: true }) },
    ALERT_TO: "test@example.com",
    MAIL: { send: async (msg) => mail.push(msg) },
    COUNTS: {
      prepare: () => ({
        first: async () => total,
        bind: () => ({
          first: async () => ({ used: 1 }),
          run: async () => {
            total++;
          },
        }),
      }),
    },
    STATS: { put: async (k, v) => stored.set(k, JSON.parse(v)), get: async (k) => stored.get(k) },
    BASELINE: { version: current.version, beta: current.beta },
    ASSETS: { fetch: async () => new Response(null, { headers: { "content-length": "25" } }) },
    FILES: {
      head: async () => ({ size: body.length }),
      get: async (key, { range } = {}) => {
        if (!key.startsWith("packages/")) {
          const entry = stored.get(key);
          return entry ? { etag: entry.etag, json: async () => entry.data } : null;
        }
        const bytes = range ? body.subarray(range.offset, range.offset + range.length) : body;
        return { size: body.length, body: new Response(bytes).body, range };
      },
      list: async () => ({ objects: [] }),
      put: async (k, v) => {
        const entry = { data: JSON.parse(v), etag: v };
        stored.set(k, entry);
        return entry;
      },
    },
  };
  const request = async (url, init = {}) => {
    const { origin, pathname: path } = new URL(url);
    if (origin === dl) {
      const pending = [];
      const response = await download(
        new Request(url, init),
        env,
        { waitUntil: (p) => pending.push(p) },
        catalog,
      );
      await Promise.all(pending);
      Object.defineProperty(response, "url", { value: url });
      return response;
    }
    if (origin === site) return new Response("Argus " + catalog.files.map((f) => dl + f.path).join(" "));
    if (origin === "https://api.github.com") {
      if (path.endsWith("/releases"))
        return Response.json([
          {
            assets: [
              { name: "a.exe", download_count: 12 },
              { name: "x.zip", download_count: 60 },
            ],
          },
        ]);
      return Response.json({ stargazers_count: 5, forks_count: 2 });
    }
    assert([feed, "https://github.com"].includes(origin));
    const item = current.downloads[path.includes("beta") ? 1 : 0];
    const platforms = {};
    for (const [k, f] of [
      ["windows-x86_64", item.files.installer],
      ["windows-aarch64", item.files.installerArm64],
    ]) {
      platforms[k] = platforms[k + "-nsis"] = { url: f.url, signature: "s", pqSignature: "p" };
    }
    return Response.json(
      { version: item.version, platforms, notes: ["zh-CN", "en-US"] },
      { headers: { "Cache-Control": "public, max-age=120, must-revalidate" } },
    );
  };
  const apiEnv = { ...env, EDGE_LIMITS: workerPolicy(policy, "api") };
  return { env, apiEnv, request, mail, stored, total: () => total };
}

test("private deployment settings reject missing or unsafe values without echoing input", async () => {
  for (const raw of [
    undefined, "", "invalid-private-text", "null", "[]", "{}",
    ...Object.keys(policy).map(key => JSON.stringify({ ...policy, [key]: undefined })),
    ...[0, -1, 1.5, "3", true, 999999999999].map(dailyReads => JSON.stringify({ ...policy, dailyReads })),
    JSON.stringify({ ...policy, extra: "invalid-private-text" }),
    JSON.stringify({ ...policy, largePerMinute: policy.downloadPerMinute + 1 }),
    JSON.stringify({ ...policy, warningPercent: 101 }),
    JSON.stringify({ ...policy, storageBytes: 10 ** 10 }),
  ]) {
    assert.throws(() => deploymentPolicy({ ARGUS_EDGE_POLICY: raw }), {
      message: "Missing or invalid ARGUS_EDGE_POLICY",
    });
  }
  const env = { ARGUS_COUNTS_ID: "1".repeat(8) + "-1111-1111-1111-111111111111", ARGUS_STATS_ID: "a".repeat(32) };
  await assert.rejects(settings("downloads", first, false, env), /ARGUS_EDGE_POLICY/);
  env.ARGUS_EDGE_POLICY = JSON.stringify(policy);
  assert.deepEqual(deploymentPolicy(env), policy);
  for (const service of ["downloads", "api"]) {
    const config = await settings(service, first, false, env);
    const expected = service === "downloads" ? [policy.downloadPerMinute, policy.largePerMinute] : [policy.apiPerMinute];
    assert.deepEqual(config.ratelimits.map(r => r.simple.limit), expected);
    assert(config.secrets.required.includes("EDGE_LIMITS"));
    assert(!("EDGE_LIMITS" in config.vars));
    let temporary;
    await assert.rejects(withPrivateConfig(service, config, policy, async (path, secretsPath) => {
      temporary = [path, secretsPath].map(p => join(repoRoot, p));
      assert.deepEqual(JSON.parse(await readFile(temporary[0], "utf8")), config);
      const secrets = JSON.parse(await readFile(temporary[1], "utf8"));
      const value = parsePolicy(secrets.EDGE_LIMITS, service);
      assert.deepEqual(value, service === "downloads"
        ? { dailyReads, largeBytes: policy.largeBytes }
        : { dailyReads, warningPercent: policy.warningPercent, alertFailures: policy.alertFailures });
      throw Error("publish failed");
    }), /publish failed/);
    for (const path of temporary) await assert.rejects(readFile(path), { code: "ENOENT" });
    const local = await settings(service, first, true, env);
    assert.notDeepEqual(local.ratelimits, config.ratelimits);
    assert(parsePolicy(local.vars.EDGE_LIMITS, service));
  }
});

test("the private large range boundary and failed configuration protect R2", async () => {
  const f = fixture();
  const file = current.downloads[0].files.installer;
  f.env.LARGE.limit = async () => ({ success: false });
  assert.equal((await f.request(file.url, { headers: { Range: "bytes=0-2" } })).status, 206);
  assert.equal((await f.request(file.url, { headers: { Range: "bytes=0-3" } })).status, 429);
  let reads = 0;
  f.env.FILES.get = f.env.FILES.head = async () => { reads++; };
  for (const raw of [undefined, "{}", "invalid", f.apiEnv.EDGE_LIMITS]) {
    f.env.EDGE_LIMITS = raw;
    const res = await f.request(file.url, { method: "HEAD" });
    assert.equal(res.status, 302);
    assert.equal(res.headers.get("location"), file.upstream);
  }
  assert.equal(reads, 0);
  assert.equal(await reserveReads(f.env.COUNTS, 2, 1), false);
});

test("warning and notification cutoffs follow the policy and stay private", async () => {
  const f = fixture();
  let used = Math.ceil(dailyReads * policy.warningPercent / 100) - 1;
  f.apiEnv.COUNTS = { prepare: () => ({ first: async key => key ? 0 : { used } }) };
  assert.equal(await nearLimit(f.apiEnv.COUNTS, policy), false);
  used++;
  assert.equal(await nearLimit(f.apiEnv.COUNTS, policy), true);
  f.apiEnv.EDGE_LIMITS = workerPolicy({ ...policy, alertFailures: 4 }, "api");
  const tick = n => scheduled({ scheduledTime: now + n * 300000 }, f.apiEnv, f.request);
  await tick(0);
  await tick(1);
  assert.equal(f.mail.length, 0);
  await tick(2);
  assert.equal(f.mail.length, 0);
  await tick(3);
  assert.equal(f.mail.length, 1);
  assert(!f.mail[0].text.includes("%"));
  assert(!JSON.stringify(f.stored.get("project")).includes("warningPercent"));
  used = 0;
  await tick(4);
  assert.equal(f.mail.length, 2);
  delete f.apiEnv.EDGE_LIMITS;
  await tick(5);
  assert.equal(f.mail.length, 3);
  assert.match(f.mail[2].text, /Invalid edge policy/);
  assert.equal(f.stored.get("project").health.ok, false);
});

test("regional limits run before R2 and KV, grouping IPv6 addresses by /64", async () => {
  const f = fixture();
  const url = current.downloads[0].files.installer.url;
  const key = (ip) => clientKey(new Request(url, { headers: { "CF-Connecting-IP": ip } }));
  assert.equal(key("2001:db8::1"), key("2001:0db8:0:0:ffff::2"));
  assert.notEqual(key("2001:db8::1"), key("2001:db8:1::1"));
  let calls = 0;
  f.env.FILES.get =
    f.env.FILES.head =
    f.env.STATS.get =
      async () => {
        calls++;
      };
  f.env.LARGE.limit = async () => ({ success: false });
  assert.equal((await f.request(url)).status, 429);
  f.env.REQUESTS.limit = async () => ({ success: false });
  assert.equal((await f.request(url, { method: "HEAD" })).status, 429);
  assert.equal((await f.request(url, { headers: { Range: "bytes=1-2" } })).status, 429);
  assert.equal((await project(new Request("https://api.argustask.com/v1/project"), f.env)).status, 429);
  assert.equal(calls, 0);
});

test("an atomic daily allowance covers all R2 reads and fails closed on exhaustion or D1 errors", async () => {
  const db = new DatabaseSync(":memory:");
  try {
    db.exec(readFileSync(new URL("../../website/cloudflare/counts.sql", import.meta.url), "utf8"));
    db.prepare("INSERT INTO r2_reads VALUES(date('now'), ?)").run(dailyReads - 3);
    const f = fixture();
    const file = current.downloads[0].files.installer;
    const pending = [];
    const run = () =>
      download(new Request(file.url), f.env, { waitUntil: (p) => pending.push(p) }, catalog, {
        match: async () => null,
        put: async () => {},
      });
    let reads = 0;
    const original = f.env.FILES.get;
    f.env.FILES.get = async (...args) => {
      reads++;
      return original(...args);
    };
    f.env.COUNTS.prepare = (sql) => ({
      bind: (...args) => ({
        first: async () => db.prepare(sql).get(...args),
        run: async () => db.prepare(sql).run(...args),
      }),
    });
    assert.equal((await run()).status, 200);
    await Promise.all(pending);
    assert.equal(reads, 2);
    assert.equal((await run()).status, 302);
    assert.equal((await f.request(file.url, { method: "HEAD" })).status, 200);
    const limited = await f.request(file.url, { headers: { Range: "bytes=1-" } });
    assert.equal(limited.status, 302);
    assert.equal(limited.headers.get("location"), file.upstream);
    assert.equal(db.prepare("SELECT used FROM r2_reads").get().used, dailyReads);
    db.exec("DROP TABLE r2_reads");
    assert.equal(await reserveReads(f.env.COUNTS, 1, dailyReads), false);
    assert.equal((await run()).status, 302);
    assert.equal(reads, 2);
  } finally {
    db.close();
  }
});

test("R2 budget includes stale files, deduplicates immutable uploads and rejects truncated listings", () => {
  const inventory = { success: true, result: [] };
  const bytes = storageBudget(first, inventory, storageBytes);
  inventory.result.push({ key: keyOf(first.files[0]), size: first.files[0].size });
  assert.equal(storageBudget(first, inventory, bytes), bytes);
  assert.throws(
    () => storageBudget(first, { ...inventory, result_info: { is_truncated: true } }, storageBytes),
    /Incomplete/,
  );
  inventory.result.push({ key: "incomplete", size: storageBytes });
  assert.throws(() => storageBudget(first, inventory, storageBytes), /storage budget/);
});

test("range parser handles suffixes, open, clipped, invalid and unsatisfiable requests", () => {
  assert.deepEqual(byteRange("bytes=-2", 5), { offset: 3, length: 2 });
  assert.deepEqual(byteRange("bytes=2-", 5), { offset: 2, length: 3 });
  assert.deepEqual(byteRange("bytes=1-99", 5), { offset: 1, length: 4 });
  for (const r of ["bytes=4-1", "bytes=5-", "bytes=-0"]) assert.equal(byteRange(r, 5), null);
  for (const r of ["bytes=0-1,3-4", "bytes=-", "other"]) assert.equal(byteRange(r, 5), undefined);
});

test("both channels pass public verification without inflating full-file counts", async () => {
  const f = fixture();
  await verifyEdge(current, f.request);
  assert.deepEqual((await inspectSite(f.request)).issues, []);
  assert.equal(f.total(), 0);
  const url = current.downloads[1].files.portable.url;
  const tag = '"' + sha256 + '"';
  assert.equal((await f.request(url, { headers: { "If-None-Match": "W/" + tag } })).status, 304);
  assert.equal((await f.request(url, { headers: { Range: "bytes=5-" } })).status, 416);
  assert.equal((await f.request(url, { headers: { Range: "bytes=-2", "If-Range": tag } })).status, 206);
  assert.equal(f.total(), 0);
  assert.equal((await f.request(url, { headers: { Range: "bytes=-2", "If-Range": '"other"' } })).status, 200);
  assert.equal(f.total(), 1);
});

test("untrusted paths, withdrawals, redirects and missing objects never receive immutable caching", async () => {
  const f = fixture();
  for (const [path, status] of [
    ["/v0.3.1/Argus_0.3.1_x64.exe", 410],
    ["/v1.1.0/Argus_0.1.0_x64.exe", 404],
    ["/v1.1.0/%2Fother.exe", 404],
    ["/latest/Argus_arm64.exe", 302],
    ["/v0.9.1/Argus_0.9.1_x64.exe", 302],
  ]) {
    const r = await f.request(dl + path);
    assert.equal(r.status, status);
    assert.equal(r.headers.get("cache-control"), "no-store");
  }
  const url = current.downloads[0].files.installer.url;
  assert.equal((await f.request(url, { method: "POST" })).status, 405);
  f.env.FILES.get = async () => null;
  assert.equal((await f.request(url)).status, 503);
  assert.equal(f.total(), 0);
});

test("independent statistics timers keep the last valid snapshot through outages", async () => {
  const f = fixture();
  const { stats } = await refresh(f.env, {}, now, f.request);
  assert.equal(stats.downloads, 12);
  assert.equal(stats.stars, 5);
  let calls = 0;
  const failed = await refresh(f.env, stats, now + 300000, async () => {
    calls++;
    throw Error("offline");
  });
  assert.equal(calls, 1);
  assert.deepEqual(failed.stats, stats);
  assert.deepEqual(failed.failures, ["GitHub repository"]);
  const next = await refresh(f.env, stats, now + 900000, f.request);
  assert.notEqual(next.stats.downloadsChecked, stats.downloadsChecked);
  assert.equal(next.stats.mirrorChecked, stats.mirrorChecked);
});

test("a shared GitHub quota pauses both endpoints until reset and keeps the real timestamps", async () => {
  const f = fixture();
  const reset = now + 35 * 60000;
  let attempts = 0;
  const throttled = async () => {
    attempts++;
    return new Response(null, {
      status: 403,
      headers: { "x-ratelimit-limit": "60", "x-ratelimit-remaining": "0", "x-ratelimit-reset": String(reset / 1000) },
    });
  };
  const before = (await refresh(f.env, {}, now, f.request)).stats;
  const result = await refresh(f.env, before, now + 16 * 60000, throttled);
  assert.equal(result.quota.retryAt, reset);
  assert.deepEqual(result.stats, before);
  assert.deepEqual(result.failures, ["GitHub repository", "GitHub releases"]);
  const held = await refresh(f.env, result.stats, reset - 1, throttled, result.quota);
  assert.equal(attempts, 1);
  assert.deepEqual(held.stats, before);
  const ok = await refresh(f.env, held.stats, reset, f.request, held.quota);
  assert.deepEqual(ok.failures, []);
  assert.equal(ok.stats.checked, new Date(reset).toISOString());
  assert.equal(ok.stats.downloadsChecked, ok.stats.checked);
  assert.equal(ok.quota.retryAt, undefined);
});

test("a newly bound read token bypasses anonymous backoff and stays out of public state", async () => {
  const f = fixture();
  const token = "test-only-token";
  Object.assign(f.apiEnv.BASELINE, { checked: new Date(now - 30000).toISOString(), releases: 2, downloads: 11 });
  f.apiEnv.GITHUB_READ_TOKEN = token;
  const marker = '"test-etag"';
  const old = { authenticated: false, retryAt: now + 3600000, etag: '"anonymous"' };
  f.stored.set("monitor/state.json", { data: { quota: old }, etag: "old" });
  let count = 0;
  const request = async (url, init = {}) => {
    if (new URL(url).origin !== "https://api.github.com") {
      assert(!init.headers?.Authorization);
      return f.request(url, init);
    }
    assert.equal(init.redirect, "manual");
    assert.equal(init.headers.Authorization, "Bearer " + token);
    count++;
    if (count === 3) {
      assert.equal(init.headers["If-None-Match"], marker);
      return new Response(null, { status: 304 });
    }
    assert.equal(init.headers["If-None-Match"], undefined);
    const r = await f.request(url, init);
    r.headers.set("etag", marker);
    return r;
  };
  await scheduled({ scheduledTime: now }, f.apiEnv, request);
  await scheduled({ scheduledTime: now + 300000 }, f.apiEnv, request);
  assert.equal(count, 3);
  const saved = f.stored.get("monitor/state.json").data;
  assert.equal(saved.quota.etag, marker);
  assert(!JSON.stringify(saved).includes(token));
  const snapshot = f.stored.get("project");
  assert.equal(snapshot.stars, 5);
  assert.equal(snapshot.checked, new Date(now + 300000).toISOString());
  assert.equal(snapshot.downloadsChecked, new Date(now).toISOString());
  assert.equal(snapshot.health.ok, true);
  assert(!("quota" in snapshot));
  assert(!JSON.stringify(snapshot).includes(token));
});

test("a rejected credential never follows a redirect, retries anonymously or advances the figures", async () => {
  const f = fixture();
  f.env.GITHUB_READ_TOKEN = "fixture-only";
  for (const status of [301, 401, 403, 502]) {
    let count = 0;
    const old = { stars: 17, downloads: 31, checked: new Date(now - 3600000).toISOString() };
    const result = await refresh(f.env, old, now, async (url, init) => {
      assert.equal(new URL(url).origin, "https://api.github.com");
      assert.equal(init.redirect, "manual");
      assert.equal(init.headers.Authorization, "Bearer fixture-only");
      count++;
      return new Response(null, { status, headers: { location: "https://example.org/" } });
    });
    assert.equal(count, 2);
    assert.equal(result.quota.retryAt, undefined);
    assert.equal(result.stats.checked, old.checked);
    assert.equal(result.stats.downloads, old.downloads);
    assert.deepEqual(result.failures, ["GitHub repository", "GitHub releases"]);
  }
});

test("a deployment can repair old GitHub figures without overwriting fresher data or health", async () => {
  const f = fixture();
  const checked = new Date(now).toISOString();
  const later = new Date(now + 60000).toISOString();
  const earlier = new Date(now - 3600000).toISOString();
  const baseline = { stars: 12, forks: 4, checked, downloads: 59, releases: 2 };
  Object.assign(f.env.BASELINE, baseline);
  const health = { ok: false, checked: earlier };
  const prior = { checked: earlier, downloadsChecked: later, stars: 3, forks: 1, downloads: 60, releases: 2 };
  f.stored.set("project", { ...prior, health, mirrorRequests: 9 });
  const res = await project(new Request("https://api.argustask.com/v1/project"), f.env);
  const snapshot = await res.json();
  assert.equal(snapshot.stars, 12);
  assert.equal(snapshot.downloads, 60);
  assert.equal(snapshot.downloadsChecked, later);
  assert.equal(snapshot.mirrorRequests, 9);
  assert.deepEqual(snapshot.health, health);
  const quota = { authenticated: false, retryAt: now + 900000, etag: '"old"' };
  const held = await refresh(f.env, { ...prior, downloadsChecked: earlier }, now, f.request, quota);
  assert.equal(held.stats.downloads, 59);
  assert.equal(held.stats.downloadsChecked, checked);
  assert.equal(held.stats.checked, checked);
  assert.equal(held.quota.etag, undefined);
  assert.deepEqual(held.failures, ["GitHub repository"]);
});

test("Retry-After on a later page keeps prior totals and does not block the mirror counter", async () => {
  const f = fixture();
  let calls = 0;
  const limited = async (url, init) => {
    calls++;
    if (calls === 3) return new Response(null, { status: 429, headers: { "retry-after": "900" } });
    const response = await f.request(url, init);
    if (calls === 2) response.headers.set("link", '<https://api.github.com/>; rel="next"');
    return response;
  };
  const result = await refresh(f.env, { downloads: 23 }, now, limited);
  assert.equal(calls, 3);
  assert.equal(result.stats.downloads, 23);
  assert.equal(result.stats.downloadsChecked, undefined);
  assert.equal(result.stats.mirrorRequests, 0);
  assert.equal(result.quota.retryAt, now + 900000);
  assert.deepEqual(result.failures, ["GitHub releases"]);
});

test("scheduled checks detect stale public channels and deduplicate alerts, including duplicate ticks", async () => {
  const f = fixture();
  const broken = (url, init) =>
    url.endsWith("/beta.json") ? new Response(null, { status: 404 }) : f.request(url, init);
  const run = (i, request) => scheduled({ scheduledTime: now + i * 300000 }, f.apiEnv, request);
  await run(0, broken);
  await run(0, broken);
  assert.equal(f.mail.length, 0);
  await run(1, broken);
  assert.equal(f.mail.length, 0);
  await run(2, broken);
  await run(3, broken);
  assert.equal(f.mail.length, 1);
  assert.match(f.mail[0].text, /beta.json/);
  await run(4, f.request);
  await run(5, f.request);
  assert.equal(f.mail.length, 2);
  assert.match(f.mail[1].subject, /recovered/);
  const response = await project(new Request("https://api.argustask.com/v1/project"), f.env);
  const snapshot = await response.json();
  assert.equal(snapshot.health.ok, true);
  assert.equal(snapshot.downloads, 12);
  assert.equal(snapshot.mirrorRequests, 0);
  const request = (url) => project(new Request(url), f.env);
  await verifyApi(current, { request });
  f.stored.get("project").health.checked = new Date(Date.now() - 17 * 60000).toISOString();
  await assert.rejects(verifyApi(current, { request, nightly: true, staleMinutes: policy.staleMinutes }), /stale/);
  await verifyApi(current, { request, nightly: true, staleMinutes: policy.staleMinutes + 2 });
  f.stored.get("project").health.checked = new Date().toISOString();
  await verifyApi(current, { request, nightly: true });
  assert.equal(response.headers.get("access-control-allow-origin"), site);
  assert.equal(
    (await project(new Request("https://api.argustask.com/v1/project", { method: "POST" }), f.env)).status,
    405,
  );
  await assert.rejects(
    transition({ failures: policy.alertFailures - 1 }, ["broken"], policy.alertFailures, async () => {
      throw Error("send failed");
    }),
    /send failed/,
  );
});
