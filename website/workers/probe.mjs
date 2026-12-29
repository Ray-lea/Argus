import { dl, feed, github, site, validateCatalog, versionOf } from "./catalog.mjs";

export async function readBounded(response, limit = 2 * 1024 * 1024) {
  const decoder = new TextDecoder();
  let text = "";
  for await (const chunk of response.body) {
    limit -= chunk.byteLength;
    if (limit < 0) throw Error("Oversized response");
    text += decoder.decode(chunk, { stream: true });
  }
  return text + decoder.decode();
}

export async function checked(url, init = {}, request = fetch) {
  const response = await request(url, {
    redirect: "manual",
    signal: AbortSignal.timeout(15000),
    ...init,
    headers: { "User-Agent": "Argus release monitor", ...init.headers },
  });
  if (response.status !== (init.headers?.Range ? 206 : 200)) {
    await response.body?.cancel();
    throw Error("HTTP " + response.status + " at " + url);
  }
  return response;
}

export async function probePackage(file, request = fetch) {
  const url = dl + file.path;
  const head = await checked(url, { method: "HEAD" }, request);
  const tag = '"' + file.sha256 + '"';
  if (
    Number(head.headers.get("content-length")) !== file.size ||
    head.headers.get("etag") !== tag ||
    head.headers.get("accept-ranges") !== "bytes"
  )
    throw Error("Invalid file metadata: " + file.path);
  const result = await checked(url, { headers: { Range: "bytes=0-1", "If-Range": tag } }, request);
  if (
    result.headers.get("content-range") !== "bytes 0-1/" + file.size ||
    result.headers.get("etag") !== tag ||
    (await readBounded(result, 2)) !== "MZ"
  )
    throw Error("Incorrect byte range: " + file.path);
}

export async function catalogFromWeb(request = fetch) {
  const res = await checked(dl + "/channels.json", {}, request);
  return validateCatalog(JSON.parse(await readBounded(res, 65536)));
}

// Exercise the public paths, including the old client manifests. Only fixed
// upstream URLs are fetched. The same probe runs independently from Actions.
export async function inspectSite(request = fetch) {
  const catalog = await catalogFromWeb(request);
  const issues = [];
  const check = async (name, fn) => {
    try {
      await fn();
    } catch {
      issues.push(name);
    }
  };
  const notes = new Set();
  for (const path of ["/", "/download/", "/docs/guide/"]) {
    await check(path, async () => {
      const html = await readBounded(await checked(site + path, {}, request), 4 * 1024 * 1024);
      if (
        !html.includes("Argus") ||
        (path === "/download/" &&
          !catalog.files
            .filter((f) => versionOf(f.path) === catalog.stable)
            .every((f) => html.includes(dl + f.path)))
      )
        throw Error("Outdated page");
    });
  }
  for (const [channel, version] of [
    ["latest", catalog.stable],
    ["beta", catalog.beta],
  ]) {
    for (const suffix of [".json", "-v2.json"]) {
      const name = channel + suffix;
      await check(name, async () => {
        const response = await checked(feed + "/" + name, {}, request);
        if (!/\bmax-age=120\b/.test(response.headers.get("cache-control")))
          throw Error("Manifest cache policy");
        const data = JSON.parse(await readBounded(response, 8 * 1024 * 1024));
        if (data.version !== version) throw Error("Wrong channel");
        for (const f of catalog.files.filter(
          (f) => versionOf(f.path) === version && f.path.endsWith("-setup.exe"),
        )) {
          const platform = f.path.includes("_arm64-") ? "windows-aarch64" : "windows-x86_64";
          for (const key of [platform, platform + "-nsis"]) {
            const entry = data.platforms[key];
            if (entry.url !== dl + f.path || !entry.signature || !entry.pqSignature)
              throw Error("Wrong installer");
          }
        }
        if (suffix === "-v2.json") {
          if (!Array.isArray(data.notes) || !data.notes.length || data.notes.length > 100)
            throw Error("Invalid notes");
          for (const locale of data.notes) {
            if (!/^[a-z]{2,3}-[A-Z]{2}$/.test(locale)) throw Error("Invalid language");
            notes.add("/v" + version + "/release-notes." + locale + ".json");
          }
        }
      });
    }
    await check("GitHub " + channel, async () => {
      const upstream = await checked(
        github + "/releases/latest/download/" + channel + "-v2.json",
        { redirect: "follow" },
        request,
      );
      if (JSON.parse(await readBounded(upstream)).version !== version) throw Error("GitHub channel differs");
    });
  }
  const tasks = [
    ...catalog.files.filter((f) => !f.until).map((f) => () => check(f.path, () => probePackage(f, request))),
    ...[...notes].map(
      (path) => () =>
        check(path, async () => {
          const res = await checked(dl + path, { method: "HEAD" }, request);
          if (res.headers.get("content-length") === "0") throw Error("Missing notes");
        }),
    ),
  ];
  for (let i = 0; i < tasks.length; i += 4) await Promise.all(tasks.slice(i, i + 4).map((task) => task()));
  await check("cache policy", async () => {
    for (const [path, status] of [
      ["/", 302],
      ["/invalid", 404],
    ]) {
      const r = await request(dl + path, {
        method: "HEAD",
        redirect: "manual",
        signal: AbortSignal.timeout(10000),
      });
      if (r.status !== status || !r.headers.get("cache-control")?.includes("no-store"))
        throw Error("Stale redirect or error");
    }
  });
  return { catalog, issues: issues.sort() };
}
