import assert from "node:assert/strict";
import { mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { publishBeta } from "../publish-beta.mjs";

const REPO = "/repos/example/Argus";

/**
 * The parts of GitHub's release API the publisher uses, over the latest
 * stable release's assets. `fail(method, path, name)` may return a response
 * (or throw) instead of the normal one; `name` is the asset's current name.
 * `lose(method, name)` carries a request out and then drops its response.
 */
function github({ current = "1.0.0", assets, release = {}, fail = () => undefined, lose = () => false } = {}) {
  const stored = new Map((assets ?? [{ id: 42, name: "beta.json", text: JSON.stringify({ version: current }) }]).map((a) => [a.id, { ...a }]));
  const calls = [];
  let nextId = 100;
  const byName = (name) => [...stored.values()].find((a) => a.name === name);
  const request = async (url, init = {}) => {
    const method = init.method ?? "GET";
    const { host, pathname, searchParams } = new URL(url);
    const id = Number(/\/releases\/assets\/(\d+)$/.exec(pathname)?.[1]);
    const asset = stored.get(id);
    const name = asset?.name ?? searchParams.get("name");
    calls.push(`${method} ${name ?? pathname.replace(REPO, "")}`);
    const injected = await fail(method, pathname, name);
    if (injected) return injected;
    const response = respond(method, host, pathname, searchParams, init, id, asset);
    if (lose(method, name)) throw Error("Connection reset after the request was carried out");
    return response;
  };
  const respond = (method, host, pathname, searchParams, init, id, asset) => {
    if (host === "api.github.com" && method === "GET" && pathname === `${REPO}/releases/latest`)
      return Response.json({ id: 7, tag_name: "v1.0.0", draft: false, prerelease: false, ...release, assets: [...stored.values()].map(({ id, name }) => ({ id, name })) });
    if (host === "uploads.github.com" && method === "POST" && pathname === `${REPO}/releases/7/assets`) {
      const name = searchParams.get("name");
      if (byName(name)) return Response.json({ message: "already_exists" }, { status: 422 });
      const text = Buffer.from(init.body).toString("utf8");
      const created = { id: nextId++, name, text };
      stored.set(created.id, created);
      return Response.json({ id: created.id, name, size: Buffer.byteLength(text), state: "uploaded" }, { status: 201 });
    }
    if (host === "api.github.com" && asset) {
      // The asset's metadata, or its content when asked for application/octet-stream.
      if (method === "GET")
        return init.headers?.accept === "application/octet-stream"
          ? new Response(asset.text)
          : Response.json({ id, name: asset.name, size: Buffer.byteLength(asset.text), state: "uploaded" });
      if (method === "DELETE") {
        stored.delete(id);
        return new Response(null, { status: 204 });
      }
      if (method === "PATCH") {
        const { name } = JSON.parse(init.body);
        if (byName(name) && byName(name) !== asset) return Response.json({ message: "already_exists" }, { status: 422 });
        asset.name = name;
        return Response.json({ id, name });
      }
    }
    return new Response("Not Found", { status: 404 });
  };
  return {
    request,
    calls,
    /** The text of beta.json, or null when the release has none. */
    beta: () => byName("beta.json")?.text ?? null,
    names: () => [...stored.values()].map((a) => a.name).sort(),
    uploads: () => calls.filter((call) => call.startsWith("POST")).length,
  };
}

async function fixture(t, hub, version = "1.1.0-beta.1") {
  const dir = await mkdtemp(join(tmpdir(), "argus-beta-publish-"));
  t.after(() => rm(dir, { recursive: true, force: true }));
  const manifest = JSON.stringify({ version, platforms: {} });
  const path = join(dir, "manifest.json");
  await writeFile(path, manifest);
  const messages = [];
  const pauses = [];
  return {
    path,
    manifest,
    messages,
    pauses,
    options: {
      repository: "example/Argus",
      token: "test-token",
      request: hub.request,
      report: (message) => messages.push(message),
      pause: async (ms) => {
        pauses.push(ms);
      },
    },
  };
}

// Messages follow the console language: tests look for asset names and ids only.
const naming = (...ids) => (error) => ids.every((id) => new RegExp(`\\D${id}\\b`).test(error.message));

test("beta publication replaces the manifest on the latest stable release", async (t) => {
  const hub = github();
  const f = await fixture(t, hub);
  assert.equal(await publishBeta(f.path, f.options), true);
  assert.equal(hub.beta(), f.manifest);
  assert.deepEqual(hub.names(), ["beta.json"]);
  // The new manifest is stored before the current one is touched.
  assert.deepEqual(hub.calls.slice(2), ["POST beta.json.next", "PATCH beta.json", "PATCH beta.json.next", "DELETE beta.json.previous"]);
});

test("the manifest of 0.9.0 and later is replaced on its own, the other one left as it is", async (t) => {
  const old = JSON.stringify({ version: "1.0.0" });
  const hub = github({
    assets: [
      { id: 42, name: "beta.json", text: old },
      { id: 43, name: "beta-v2.json", text: old },
    ],
  });
  const f = await fixture(t, hub);
  assert.equal(await publishBeta(f.path, { ...f.options, name: "beta-v2.json" }), true);
  assert.deepEqual(hub.names(), ["beta-v2.json", "beta.json"]);
  assert.equal(hub.beta(), old);
  assert.deepEqual(hub.calls.slice(2), ["POST beta-v2.json.next", "PATCH beta-v2.json", "PATCH beta-v2.json.next", "DELETE beta-v2.json.previous"]);
  // Only the channel's manifests.
  await assert.rejects(publishBeta(f.path, { ...f.options, name: "latest.json" }));
});

test("a stable release from before the split manifest keeps only beta.json", async (t) => {
  const hub = github();
  const f = await fixture(t, hub);
  assert.equal(await publishBeta(f.path, { ...f.options, name: "beta-v2.json" }), false);
  assert.deepEqual(hub.names(), ["beta.json"]);
  assert.equal(hub.uploads(), 0);
  assert(f.messages.some((message) => message.includes("beta-v2.json")));
});

test("requests go only through the function the caller passes", async (t) => {
  const hub = github();
  const f = await fixture(t, hub);
  const real = globalThis.fetch;
  let fetched = 0;
  globalThis.fetch = async () => {
    fetched++;
    throw Error("Tests do not reach the network");
  };
  t.after(() => {
    globalThis.fetch = real;
  });
  const { request: _, ...options } = f.options;
  await assert.rejects(publishBeta(f.path, options));
  assert.equal(fetched, 0);
});

test("a failed write keeps the current beta manifest and fails the job", async (t) => {
  const current = JSON.stringify({ version: "1.0.0" });
  const once = (method, name) => {
    let failed = false;
    return (m, _path, n) => (m === method && n === name && !failed ? ((failed = true), new Response("Unavailable", { status: 503 })) : undefined);
  };
  for (const [what, options, moved] of [
    ["the upload fails", { fail: (method) => (method === "POST" ? new Response("Bad Gateway", { status: 502 }) : undefined) }, 0],
    ["the connection drops during the upload", { fail: (method) => { if (method === "POST") throw Error("Connection reset"); } }, 0],
    ["GitHub stores a different size", { fail: (method) => (method === "POST" ? Response.json({ id: 99, name: "beta.json.next", size: 1 }, { status: 201 }) : undefined) }, 0],
    ["the current manifest cannot be renamed", { fail: once("PATCH", "beta.json") }, 0],
    ["its rename goes through but the response is lost", { lose: (method, name) => method === "PATCH" && name === "beta.json" }, 1],
    ["the new manifest cannot take its name", { fail: once("PATCH", "beta.json.next") }, 1],
  ]) {
    const hub = github(options);
    const f = await fixture(t, hub);
    await assert.rejects(publishBeta(f.path, f.options), what);
    assert.equal(hub.beta(), current, what);
    assert.deepEqual(hub.names(), ["beta.json"], what);
    // Renamed back from beta.json.previous when it had been moved.
    assert.equal(hub.calls.filter((call) => call === "PATCH beta.json.previous").length, moved, what);
  }
});

test("a rename carried out without a response counts once the names are read back", async (t) => {
  // The new manifest takes the name, but the response to that rename is lost.
  const hub = github({ lose: (method, name) => method === "PATCH" && name === "beta.json.next" });
  const f = await fixture(t, hub);
  assert.equal(await publishBeta(f.path, f.options), true);
  assert.equal(hub.beta(), f.manifest);
  assert.deepEqual(hub.names(), ["beta.json"]);
  assert.deepEqual(f.pauses, []);
});

test("the current manifest goes back after a transient failure, or the job names both manifests", async (t) => {
  // The rename back is retried.
  let refused = 2;
  const flaky = github({
    fail: (method, _path, name) => {
      if (method === "PATCH" && name === "beta.json.next") return new Response("Unavailable", { status: 503 });
      if (method === "PATCH" && name === "beta.json.previous" && refused-- > 0) throw Error("Connection reset");
    },
  });
  const f = await fixture(t, flaky);
  await assert.rejects(publishBeta(f.path, f.options));
  assert.equal(flaky.beta(), JSON.stringify({ version: "1.0.0" }));
  assert.deepEqual(flaky.names(), ["beta.json"]);
  assert.deepEqual(f.pauses, [2000, 4000]);
  // GitHub stays unreachable: nothing is deleted, and the error names both assets by id.
  const down = github({
    fail: (method, _path, name) => {
      if (method === "PATCH" && name !== "beta.json") return new Response("Unavailable", { status: 503 });
    },
  });
  const g = await fixture(t, down);
  await assert.rejects(publishBeta(g.path, g.options), naming(42, 100));
  assert.deepEqual(down.names(), ["beta.json.next", "beta.json.previous"]);
});

test("a name conflict on the way back is reported without waiting", async (t) => {
  const hub = github({
    fail: (method, _path, name) => {
      if (method === "PATCH" && name === "beta.json.next") return new Response("Unavailable", { status: 503 });
      if (method === "PATCH" && name === "beta.json.previous") return Response.json({ message: "already_exists" }, { status: 422 });
    },
  });
  const f = await fixture(t, hub);
  await assert.rejects(publishBeta(f.path, f.options), naming(42, 100));
  assert.deepEqual(f.pauses, []);
  assert.deepEqual(hub.names(), ["beta.json.next", "beta.json.previous"]);
});

test("names left by an interrupted run are cleared before the write", async (t) => {
  const hub = github({
    assets: [
      { id: 42, name: "beta.json", text: JSON.stringify({ version: "1.0.0" }) },
      { id: 43, name: "beta.json.next", text: "{}" },
      { id: 44, name: "beta.json.previous", text: "{}" },
    ],
  });
  const f = await fixture(t, hub);
  assert.equal(await publishBeta(f.path, f.options), true);
  assert.deepEqual(hub.names(), ["beta.json"]);
  assert.equal(hub.beta(), f.manifest);
});

test("a run stopped between the two renames is recovered before the next write", async (t) => {
  const previous = JSON.stringify({ version: "1.0.0" });
  const pending = JSON.stringify({ version: "1.1.0-beta.0", platforms: {} });
  // Both manifests under their temporary names: the previous one comes back first.
  const hub = github({ assets: [{ id: 44, name: "beta.json.previous", text: previous }, { id: 45, name: "beta.json.next", text: pending }] });
  const f = await fixture(t, hub);
  assert.equal(await publishBeta(f.path, f.options), true);
  assert.equal(hub.beta(), f.manifest);
  assert.deepEqual(hub.names(), ["beta.json"]);
  assert.deepEqual(hub.calls.slice(1, 4), ["GET beta.json.previous", "PATCH beta.json.previous", "GET beta.json"]);
  assert.match(f.messages[0], /^::warning::.*\D44\b/);
  // Only the new one left: it becomes beta.json, and the run goes on.
  const only = github({ assets: [{ id: 45, name: "beta.json.next", text: pending }] });
  const g = await fixture(t, only);
  assert.equal(await publishBeta(g.path, g.options), true);
  assert.equal(only.beta(), g.manifest);
  assert.deepEqual(only.names(), ["beta.json"]);
});

test("a leftover that is not this channel's manifest stops the run and names the asset", async (t) => {
  for (const leftover of [
    { id: 44, name: "beta.json.previous", text: "{}" },
    // Older than the release it is on.
    { id: 44, name: "beta.json.previous", text: JSON.stringify({ version: "0.9.0" }) },
    // The new manifest is always a prerelease after the stable release.
    { id: 44, name: "beta.json.next", text: JSON.stringify({ version: "1.0.0" }) },
    { id: 44, name: "beta.json.next", text: "{" },
  ]) {
    const hub = github({ assets: [leftover] });
    const f = await fixture(t, hub);
    await assert.rejects(publishBeta(f.path, f.options), naming(44));
    assert.deepEqual(hub.names(), [leftover.name]);
    assert.equal(hub.uploads(), 0);
  }
});

test("a previous manifest that cannot be deleted after the swap only warns", async (t) => {
  const hub = github({ fail: (method) => (method === "DELETE" ? new Response("Unavailable", { status: 503 }) : undefined) });
  const f = await fixture(t, hub);
  assert.equal(await publishBeta(f.path, f.options), true);
  assert.equal(hub.beta(), f.manifest);
  assert.match(f.messages.join("\n"), /::warning::.*beta\.json\.previous/);
});

test("out-of-order prereleases preserve the newest beta manifest", async (t) => {
  const hub = github();
  for (const version of ["1.1.0-beta.2", "1.1.0-beta.1", "1.1.0-beta.2"]) {
    const f = await fixture(t, hub, version);
    await publishBeta(f.path, f.options);
  }
  assert.equal(JSON.parse(hub.beta()).version, "1.1.0-beta.2");
  assert.equal(hub.uploads(), 1);
});

test("channel precedence handles numeric identifiers, stable promotion and build metadata", async (t) => {
  for (const [candidate, current, expected] of [
    ["1.1.0-beta.10", "1.1.0-beta.9", true],
    ["1.1.0-beta.2", "1.1.0-beta.10", false],
    ["1.1.0-beta.2", "1.1.0", false],
    ["1.1.0-beta.1", "1.2.0-beta.1", false],
    ["1.1.0-beta.1", "1.1.0-beta", true],
    ["1.1.0-1", "1.1.0-alpha", false],
    ["1.1.0-beta.1+new", "1.1.0-beta.1+old", false],
  ]) {
    const hub = github({ current });
    const f = await fixture(t, hub, candidate);
    assert.equal(await publishBeta(f.path, f.options), expected, `${candidate} vs ${current}`);
    assert.equal(hub.uploads(), Number(expected));
  }
  const hub = github({ release: { tag_name: "v1.1.0" } });
  const f = await fixture(t, hub);
  assert.equal(await publishBeta(f.path, f.options), false);
  assert.equal(hub.uploads(), 0);
});

test("missing, unreadable or invalid current beta manifests fail without overwriting", async (t) => {
  for (const assetResponse of [
    null,
    () => new Response("Not Found", { status: 404 }),
    () => new Response("Unavailable", { status: 503 }),
    () => new Response("Invalid JSON"),
    () => Response.json({ version: "1.1.0-beta.01" }),
    () => Response.json({}),
  ]) {
    const hub = github({
      assets: assetResponse ? undefined : [],
      fail: (method, path) => (method === "GET" && path.includes("/releases/assets/") ? assetResponse() : undefined),
    });
    const f = await fixture(t, hub);
    await assert.rejects(publishBeta(f.path, f.options));
    assert.equal(hub.uploads(), 0);
    assert.deepEqual(hub.calls.filter((call) => !call.startsWith("GET")), []);
  }
});

test("a confirmed missing stable release warns without uploading", async (t) => {
  const hub = github({ fail: () => new Response("Not Found", { status: 404 }) });
  const f = await fixture(t, hub);
  assert.equal(await publishBeta(f.path, f.options), false);
  assert.equal(hub.uploads(), 0);
  assert.match(f.messages[0], /^::warning::/);
});

test("GitHub API, transport and malformed response failures stop beta publication", async (t) => {
  for (const response of [
    () => new Response("Forbidden", { status: 403 }),
    () => new Response("Service Unavailable", { status: 503 }),
    () => { throw Error("Connection reset"); },
    () => new Response("Invalid JSON"),
    () => Response.json({}),
  ]) {
    const hub = github({ fail: (method, path) => (path.endsWith("/releases/latest") ? response() : undefined) });
    const f = await fixture(t, hub);
    await assert.rejects(publishBeta(f.path, f.options));
    assert.equal(hub.uploads(), 0);
    assert.deepEqual(f.messages, []);
  }
  // A release without its id cannot take an upload.
  const hub = github({ release: { id: undefined } });
  const f = await fixture(t, hub);
  await assert.rejects(publishBeta(f.path, f.options));
  assert.equal(hub.uploads(), 0);
  assert.equal(hub.beta(), JSON.stringify({ version: "1.0.0" }));
});
