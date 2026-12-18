import { readFile } from "node:fs/promises";
import { resolve } from "node:path";
import { pathToFileURL } from "node:url";
import { t } from "./lib/console-language.mjs";

function parseVersion(text) {
  const match = /^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(?:-([0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*))?(?:\+[0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*)?$/.exec(text ?? "");
  const pre = match?.[4]?.split(".") ?? [];
  if (!match || pre.some(part => /^0\d+$/.test(part)))
    throw Error(`Invalid channel version: ${text}`);
  return { core: match.slice(1, 4).map(BigInt), pre };
}

// SemVer precedence, including numeric prerelease identifiers and build metadata.
function compareVersions(left, right) {
  const a = parseVersion(left), b = parseVersion(right);
  for (let i = 0; i < 3; i++)
    if (a.core[i] !== b.core[i]) return a.core[i] > b.core[i] ? 1 : -1;
  if (!a.pre.length || !b.pre.length) return b.pre.length - a.pre.length;
  for (let i = 0; i < Math.max(a.pre.length, b.pre.length); i++) {
    const x = a.pre[i], y = b.pre[i];
    if (x === y) continue;
    if (x === undefined) return -1;
    if (y === undefined) return 1;
    const nx = /^\d+$/.test(x), ny = /^\d+$/.test(y);
    if (nx && ny) return BigInt(x) > BigInt(y) ? 1 : -1;
    if (nx !== ny) return nx ? -1 : 1;
    return x > y ? 1 : -1;
  }
  return 0;
}

/** The beta channel's manifests: the one earlier copies read, and the one 0.9.0 and later read. */
export const BETA_MANIFESTS = ["beta.json", "beta-v2.json"];

// Called by release.yml after creating the prerelease, once for each of
// BETA_MANIFESTS (`name`). Only an explicit 404
// means that the repository has no stable release; other API failures must fail CI.
// The workflow serializes all build-and-publish jobs around this read/compare/upload.
// The manifest is not deleted before its replacement is stored: the new one
// is uploaded under another name and renamed into place, and the current one
// goes back if that fails, so a failed write leaves the channel as it was.
// All requests go through `request`; the command line passes fetch.
export async function publishBeta(manifestPath, {
  name = BETA_MANIFESTS[0],
  repository = process.env.GITHUB_REPOSITORY,
  token = process.env.GH_TOKEN,
  request,
  report = console.log,
  pause = (ms) => new Promise((resume) => setTimeout(resume, ms)),
} = {}) {
  if (typeof request !== "function")
    throw Error(t("publishBeta 需要传入发送请求的函数 request", "publishBeta requires a request function"));
  if (!BETA_MANIFESTS.includes(name)) throw Error(`Not a beta channel manifest: ${name}`);
  // The names of the new and the current manifest while it is replaced.
  const NEXT = `${name}.next`;
  const PREVIOUS = `${name}.previous`;
  if (!/^[\w.-]+\/[\w.-]+$/.test(repository ?? "") || !token)
    throw Error("GITHUB_REPOSITORY and GH_TOKEN are required");
  const bytes = await readFile(manifestPath);
  const manifest = JSON.parse(bytes.toString("utf8"));
  if (!parseVersion(manifest.version).pre.length)
    throw Error("The beta publisher requires a prerelease manifest");
  async function call(url, { method = "GET", asset = false, body, missing = false, timeout = 30000 } = {}) {
    const response = await request(url, {
      method,
      headers: {
        accept: asset ? "application/octet-stream" : "application/vnd.github+json",
        authorization: `Bearer ${token}`,
        "cache-control": "no-cache",
        "user-agent": "Argus release publisher",
        ...(body !== undefined && { "content-type": "application/json" }),
      },
      body,
      signal: AbortSignal.timeout(timeout),
    });
    if (!response.ok) {
      await response.body?.cancel();
      if (missing && response.status === 404) return null;
      const { status } = response;
      throw Object.assign(
        Error(
          method === "GET"
            ? t(`无法读取 ${url}：GitHub API 返回 ${status}`, `Cannot read ${url}: GitHub API returned ${status}`)
            : t(`${method} ${url} 失败：GitHub API 返回 ${status}`, `Cannot ${method} ${url}: GitHub API returned ${status}`),
        ),
        { status },
      );
    }
    return response.status === 204 ? null : response.json();
  }
  const api = (path, options) => call(`https://api.github.com/repos/${repository}/${path}`, options);
  const release = await api("releases/latest", { missing: true });
  if (release === null) {
    report("::warning::No stable release exists; the prerelease is published but the beta channel cannot be updated yet.");
    return false;
  }
  if (typeof release.tag_name !== "string" || !release.tag_name.startsWith("v") || release.draft || release.prerelease)
    throw Error("Invalid latest stable release response");
  const tag = release.tag_name;
  const stableVersion = tag.slice(1);
  if (parseVersion(stableVersion).pre.length)
    throw Error("Latest stable release has a prerelease tag");
  if (compareVersions(manifest.version, stableVersion) <= 0) {
    report(`Skipped ${manifest.version}: latest stable is ${stableVersion}`);
    return false;
  }
  const rename = (id, name) => api(`releases/assets/${id}`, { method: "PATCH", body: JSON.stringify({ name }) });
  const remove = (id) => api(`releases/assets/${id}`, { method: "DELETE" });
  const discard = async (id, name) => {
    try {
      await remove(id);
    } catch (error) {
      report(t(`::warning::${tag} 上留下了 ${name}，下次发布预发布版本时删除。${error.message}`, `::warning::${name} is left on ${tag}; the next prerelease removes it. ${error.message}`));
    }
  };
  const named = (name) => release.assets?.find(asset => asset?.name === name && Number.isSafeInteger(asset.id) && asset.id > 0);
  // A run stopped between the two renames below leaves no beta.json. The
  // manifest the channel offered gets the name back, once it is shown to be
  // one this release's channel can offer; when only the new one is left, that
  // one, once it is shown to be a prerelease after this release.
  async function restore() {
    const asset = named(PREVIOUS) ?? named(NEXT);
    if (!asset) throw Error(`Latest stable release has no ${name} asset`);
    try {
      const { version } = await api(`releases/assets/${asset.id}`, { asset: true });
      const fits = asset.name === PREVIOUS
        ? compareVersions(version, stableVersion) >= 0
        : parseVersion(version).pre.length > 0 && compareVersions(version, stableVersion) > 0;
      if (!fits) throw Error(t(`版本 ${version} 不属于 ${tag} 的测试版通道`, `version ${version} does not belong to the beta channel of ${tag}`));
    } catch (error) {
      throw Error(t(
        `${tag} 上没有 ${name}，${asset.name}（id ${asset.id}）不能用作测试版清单：${error.message}`,
        `${tag} has no ${name}, and ${asset.name} (id ${asset.id}) cannot serve as the beta manifest: ${error.message}`,
      ));
    }
    await rename(asset.id, name);
    report(t(
      `::warning::${tag} 上没有 ${name}，已把 ${asset.name}（id ${asset.id}）改名为 ${name}`,
      `::warning::${tag} had no ${name}; renamed ${asset.name} (id ${asset.id}) to ${name}`,
    ));
    return asset;
  }
  // A stable release from before 0.9.0 (one the channels were rolled back
  // to) has no beta-v2.json: copies that read it fall back to beta.json.
  if (name !== BETA_MANIFESTS[0] && !named(name) && !named(PREVIOUS) && !named(NEXT)) {
    report(t(`::warning::${tag} 上没有 ${name}，跳过`, `::warning::${tag} has no ${name}; skipped`));
    return false;
  }
  const beta = named(name) ?? await restore();
  // Read the asset API rather than a cached releases/latest/download redirect.
  const current = await api(`releases/assets/${beta.id}`, { asset: true });
  if (compareVersions(manifest.version, current.version) <= 0) {
    report(`Skipped ${manifest.version}: beta channel already offers ${current.version}`);
    return false;
  }
  if (!Number.isSafeInteger(release.id) || release.id <= 0)
    throw Error("Invalid latest stable release response");
  // Left by an interrupted run, they would hold the names used below.
  for (const asset of release.assets)
    if ((asset?.name === NEXT || asset?.name === PREVIOUS) && asset.id !== beta.id && Number.isSafeInteger(asset.id)) await remove(asset.id);
  const next = await call(`https://uploads.github.com/repos/${repository}/releases/${release.id}/assets?name=${NEXT}`, {
    method: "POST",
    body: bytes,
    timeout: 120000,
  });
  if (!Number.isSafeInteger(next?.id) || next.size !== bytes.length) {
    if (Number.isSafeInteger(next?.id)) await discard(next.id, NEXT);
    throw Error(t(`GitHub 存储的新 ${name} 与上传的内容不符，${tag} 保留原清单`, `GitHub did not store the new ${name} as sent; ${tag} keeps the previous one`));
  }
  // A rename that failed or went unanswered may have been carried out all the
  // same, so both names are read back by id: the swap is done when the new
  // manifest holds beta.json; otherwise the current one gets the name back.
  // Returns whether the swap is done.
  const settle = async (error) => {
    for (let attempt = 1; ; attempt++) {
      try {
        const previous = await api(`releases/assets/${beta.id}`);
        if ((await api(`releases/assets/${next.id}`)).name === name) return true;
        if (previous.name !== name) await rename(beta.id, name);
        return false;
      } catch (reason) {
        // Another asset holding the name does not let go of it by waiting.
        if (attempt === 3 || reason.status === 422)
          throw Error(t(
            `无法确认 ${tag} 上的 ${name}：原清单为资源 ${beta.id}，新清单为资源 ${next.id}。用同一清单再次运行 node scripts/publish-beta.mjs，会先恢复缺失的 ${name}。${error.message}；${reason.message}`,
            `Cannot confirm ${name} on ${tag}: the previous manifest is asset ${beta.id}, the new one asset ${next.id}. Running node scripts/publish-beta.mjs again with the same manifest restores a missing ${name} first. ${error.message}; ${reason.message}`,
          ));
        await pause(attempt * 2000);
      }
    }
  };
  // beta.json is absent only between these two renames.
  try {
    await rename(beta.id, PREVIOUS);
    await rename(next.id, name);
  } catch (error) {
    if (!(await settle(error))) {
      await discard(next.id, NEXT);
      throw Error(t(`无法替换 ${tag} 上的 ${name}，测试版通道保留原清单。${error.message}`, `Cannot replace ${name} on ${tag}; it keeps the previous one. ${error.message}`));
    }
  }
  await discard(beta.id, PREVIOUS);
  report(`Updated ${name} of the beta channel on ${tag}`);
  return true;
}

if (process.argv[1] && import.meta.url === pathToFileURL(resolve(process.argv[1])).href) {
  if (![3, 4].includes(process.argv.length))
    throw Error(`Usage: node scripts/publish-beta.mjs <manifest.json> [${BETA_MANIFESTS.join(" | ")}]`);
  await publishBeta(process.argv[2], { request: fetch, ...(process.argv[3] && { name: process.argv[3] }) });
}
