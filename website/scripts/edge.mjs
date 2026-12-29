import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { createReadStream } from "node:fs";
import { mkdir, mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { basename, join } from "node:path";
import { workDir, websiteRoot, put } from "./paths.mjs";
import { channelDownloads, verifyOnlineDownloads } from "./verify-downloads.mjs";
import { bucketAccess } from "./r2-s3.mjs";
import { dl, keyOf, latestPath, nextCatalog, site } from "../workers/catalog.mjs";
import { catalogFromWeb, checked, probePackage, readBounded } from "../workers/probe.mjs";
import { parsePolicy, workerPolicy } from "../workers/policy.mjs";

const read = async (path) => JSON.parse(await readFile(path, "utf8"));
const dist = join(workDir, "dist");
const configDir = "target/official-web/edge";
const api = "https://api.argustask.com";

// Fixtures for local bundles only. A production deployment requires all fields.
const localPolicy = {
  downloadPerMinute: 90,
  largePerMinute: 16,
  apiPerMinute: 12,
  largeBytes: 1024 * 1024,
  dailyReads: 10000,
  storageBytes: 1000000000,
  warningPercent: 65,
  alertFailures: 3,
  staleMinutes: 15,
};

export function deploymentPolicy(env = process.env) {
  const policy = parsePolicy(env.ARGUS_EDGE_POLICY, "deploy");
  if (!policy) throw Error("Missing or invalid ARGUS_EDGE_POLICY");
  return policy;
}

export async function settings(service, data, local, env = process.env) {
  const config = await read(join(websiteRoot, "cloudflare/edge.json"));
  const id = local ? "00000000-0000-0000-0000-000000000001" : env.ARGUS_COUNTS_ID;
  const kv = local ? "0".repeat(32) : env.ARGUS_STATS_ID;
  assert.match(id ?? "", /^[\da-f]{8}-(?:[\da-f]{4}-){3}[\da-f]{12}$/i, "Set ARGUS_COUNTS_ID");
  assert.match(kv ?? "", /^[\da-f]{32}$/i, "Set ARGUS_STATS_ID");
  config.d1_databases[0].database_id = id;
  const mirror = service === "downloads";
  const policy = local ? localPolicy : deploymentPolicy(env);
  return {
    ...config,
    name: "argustask-" + service,
    main: "../../../website/workers/" + service + ".mjs",
    ratelimits: [
      {
        name: "REQUESTS",
        namespace_id: mirror ? "64101" : "64102",
        simple: { limit: mirror ? policy.downloadPerMinute : policy.apiPerMinute, period: 60 },
      },
      ...(mirror ? [{ name: "LARGE", namespace_id: "64103", simple: { limit: policy.largePerMinute, period: 60 } }] : []),
    ],
    vars: {
      [mirror ? "CATALOG" : "BASELINE"]: data,
      ...(local && { EDGE_LIMITS: workerPolicy(policy, service) }),
    },
    ...(!local && { secrets: { required: mirror ? ["EDGE_LIMITS"] : ["ALERT_TO", "EDGE_LIMITS"] } }),
    routes: [{ pattern: new URL(mirror ? dl : api).hostname, custom_domain: true }],
    ...(mirror
      ? {
          assets: {
            directory: "../dist/downloads",
            binding: "ASSETS",
            run_worker_first: true,
            html_handling: "none",
          },
        }
      : {
          kv_namespaces: [{ binding: "STATS", id: kv }],
          send_email: [{ name: "MAIL", allowed_sender_addresses: ["monitor@argustask.com"] }],
          triggers: { crons: ["*/5 * * * *"] },
        }),
  };
}

export async function verifyInputs(catalog, cache) {
  for (const file of catalog.files.filter((f) => !f.until)) {
    const hash = createHash("sha256");
    let size = 0;
    for await (const chunk of createReadStream(join(cache, file.path))) {
      size += chunk.length;
      hash.update(chunk);
    }
    assert.equal(size, file.size, file.path);
    assert.equal(hash.digest("hex"), file.sha256, file.path);
  }
}

// Production publishes are serialized. Include abandoned uploads and the full
// previous channel in the estimate. Never assume an incomplete listing is empty.
export function storageBudget(catalog, inventory, maxBytes) {
  assert(inventory.success && Array.isArray(inventory.result), "Invalid R2 inventory");
  assert(
    !inventory.result_info?.is_truncated && !inventory.result_info?.cursor && inventory.result.length < 1000,
    "Incomplete R2 inventory",
  );
  const sizes = new Map();
  for (const item of inventory.result) {
    assert(
      typeof item.key === "string" && Number.isSafeInteger(item.size) && item.size >= 0,
      "Invalid R2 object",
    );
    sizes.set(item.key, item.size);
  }
  for (const file of catalog.files.filter((f) => !f.until)) {
    const key = keyOf(file);
    if (sizes.has(key)) assert.equal(sizes.get(key), file.size, "Existing object size mismatch");
    sizes.set(key, file.size);
  }
  const bytes = [...sizes.values()].reduce((a, b) => a + b, 0);
  if (!Number.isSafeInteger(maxBytes) || bytes > maxBytes) throw Error("Upload would exceed the R2 storage budget");
  return bytes;
}

async function checkBucket(config, maxBytes) {
  const { CLOUDFLARE_ACCOUNT_ID: account, CLOUDFLARE_API_TOKEN: token } = process.env;
  assert(
    /^[a-f0-9]{32}$/i.test(account ?? "") && token,
    "Cloudflare account and API token required for inventory",
  );
  const bucket = config.r2_buckets[0].bucket_name;
  const response = await fetch(
    "https://api.cloudflare.com/client/v4/accounts/" +
      account +
      "/r2/buckets/" +
      bucket +
      "/objects?per_page=1000",
    {
      headers: { Authorization: "Bearer " + token },
      redirect: "error",
      signal: AbortSignal.timeout(30000),
    },
  );
  let s3;
  if (response.status === 403) {
    await response.body?.cancel();
    console.log("R2 REST inventory returned 403. Checking the scoped bucket through S3.");
    s3 = await bucketAccess(account, token, bucket);
  } else {
    assert(response.ok, "Cannot check R2 storage: HTTP " + response.status);
  }
  storageBudget(config.vars.CATALOG, s3 ? s3.inventory : await response.json(), maxBytes);
  console.log("R2 storage budget checked");
  return s3;
}

async function deployed() {
  const res = await fetch(dl + "/channels.json", { redirect: "manual", signal: AbortSignal.timeout(15000) });
  if (res.status === 404) return null; // First migration from Static Assets.
  assert.equal(res.status, 200, "Cannot read previous download catalog");
  return JSON.parse(await readBounded(res, 65536));
}

export async function publishEdge(config, path, dry, run, cache = join(workDir, "cache"), s3, secretsPath) {
  if (!dry && !secretsPath) throw Error("Private Worker configuration required");
  const catalog = config.vars.CATALOG;
  if (catalog) {
    await verifyInputs(catalog, cache);
    if (!dry) {
      await run([
        "d1",
        "execute",
        "COUNTS",
        "--config",
        path,
        "--remote",
        "--file",
        "website/cloudflare/counts.sql",
        "--yes",
      ]);
      for (const file of catalog.files.filter((f) => !f.until)) {
        if (s3) {
          await s3.put(file, join(cache, file.path));
          continue;
        }
        await run([
          "r2",
          "object",
          "put",
          config.r2_buckets[0].bucket_name + "/" + keyOf(file),
          "--remote",
          "--file",
          "target/official-web/cache" + file.path,
        ]);
      }
    }
  }
  await run(["deploy", "--config", path, ...(dry ? ["--dry-run"] : ["--secrets-file", secretsPath])]);
}

// Keep the same relative asset paths as local builds, outside dist and the
// persistent preview directory. Clean up even if Wrangler or the upload fails.
export async function withPrivateConfig(service, config, policy, publish) {
  await mkdir(workDir, { recursive: true });
  const dir = await mkdtemp(join(workDir, "private-"));
  const prefix = "target/official-web/" + basename(dir) + "/";
  try {
    const secrets = { EDGE_LIMITS: workerPolicy(policy, service) };
    const options = { mode: 0o600, flag: "wx" };
    await writeFile(join(dir, "worker.json"), JSON.stringify(config), options);
    await writeFile(join(dir, "secrets.json"), JSON.stringify(secrets), options);
    await publish(prefix + "worker.json", prefix + "secrets.json");
  } finally {
    await rm(dir, { recursive: true, force: true, maxRetries: 3 });
  }
}

export async function deployEdge(service, dry, run) {
  const release = await read(join(dist, "release.json"));
  const input = await read(join(dist, "input/site.json"));
  assert.equal(input.release.version, release.version);
  assert.equal(input.release.beta, release.beta);
  const active = channelDownloads(release);
  const withdrawn = [
    ...new Set([
      ...input.changelog.zh.filter((note) => note.withdrawn).map((note) => note.version),
      ...(process.env.ARGUS_WITHDRAWN_VERSIONS ?? "")
        .split(",")
        .map((s) => s.trim())
        .filter(Boolean),
    ]),
  ];
  const policy = dry ? localPolicy : deploymentPolicy();
  if (!dry) assert(input.repository, "A production API deployment requires a repository snapshot");
  const catalog = nextCatalog(
    { ...release, downloads: active },
    dry || service === "api" ? null : await deployed(),
    withdrawn,
    Date.now(),
  );
  const data =
    service === "downloads" ? catalog : { ...input.repository, version: release.version, beta: release.beta };
  const config = await settings(service, data, dry);
  if (dry) {
    await put(join(workDir, "edge"), service + ".json", JSON.stringify(config, null, 2));
    return publishEdge(config, configDir + "/" + service + ".json", true, run);
  }
  const s3 = service === "downloads" ? await checkBucket(config, policy.storageBytes) : undefined;
  await withPrivateConfig(service, config, policy, (path, secretsPath) =>
    publishEdge(config, path, false, run, join(workDir, "cache"), s3, secretsPath),
  );
}

export async function verifyEdge(release, request = fetch) {
  const catalog = await catalogFromWeb(request);
  assert.equal(catalog.stable, release.version);
  assert.equal(catalog.beta, release.beta);
  for (const { version, files } of channelDownloads(release)) {
    for (const file of Object.values(files)) {
      const path = new URL(file.url).pathname;
      assert.deepEqual(
        catalog.files.find((f) => f.path === path),
        { path, size: file.size, sha256: file.sha256 },
      );
      await probePackage({ ...file, path }, request);
      if (version === release.version) {
        const alias = await request(dl + latestPath(path), {
          redirect: "manual",
          method: "HEAD",
          signal: AbortSignal.timeout(15000),
        });
        assert.equal(alias.status, 302);
        assert.equal(alias.headers.get("location"), file.url);
        assert.match(alias.headers.get("cache-control"), /no-store/);
      }
    }
  }
  await verifyOnlineDownloads(release, { request, mirror: true });
  for (const f of catalog.files.filter((f) => f.until && f.until > Date.now())) await probePackage(f, request);
}

export async function verifyApi(release, { request = fetch, nightly = false, staleMinutes = localPolicy.staleMinutes } = {}) {
  const response = await checked(api + "/v1/project", { headers: { Origin: site } }, request);
  assert.equal(response.headers.get("access-control-allow-origin"), site);
  const stats = JSON.parse(await readBounded(response, 65536));
  assert.equal(stats.version, release.version);
  assert.equal(stats.beta, release.beta);
  for (const field of ["stars", "forks", "downloads"])
    assert(Number.isSafeInteger(stats[field]) && stats[field] >= 0);
  if (nightly) {
    assert(stats.health?.ok, "Worker health check failed or has not run");
    const age = Date.now() - Date.parse(stats.health.checked);
    assert(age >= -60000 && age < staleMinutes * 60000, "Scheduled checks are stale");
  }
}
