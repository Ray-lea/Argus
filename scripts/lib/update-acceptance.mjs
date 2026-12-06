// What scripts/update-acceptance.mjs decides: which published builds must
// accept a new release, and what their check reported.
import { t } from "./console-language.mjs";

const CHANNELS = ["latest.json", "beta.json"];
const FULL_VERSION = /^(?:0|[1-9]\d*)\.(?:0|[1-9]\d*)\.(?:0|[1-9]\d*)(?:-([0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*))?(?:\+[0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*)?$/;

async function readJson(response) {
  if (!response.ok) throw Error(`HTTP ${response.status}`);
  try {
    return await response.json();
  } catch (error) {
    if (error instanceof SyntaxError) throw Error(t("无效的 JSON", "invalid JSON"));
    throw error;
  }
}

async function noStableRelease(listUrl, request) {
  for (let page = 1; ; page++) {
    const response = await request(`${listUrl}?per_page=100&page=${page}`);
    const entries = await readJson(response);
    if (!Array.isArray(entries)) throw Error(t("仓库发布列表格式错误", "invalid repository release list"));
    if (!entries.every(release => release?.draft === true || release?.prerelease === true)) return false;
    if (entries.length < 100 && !response.headers.get("link")?.includes('rel="next"')) return true;
  }
}

export async function readPublishedChannels(releases, listUrl, request) {
  const manifests = [];
  const missing = [];
  for (const channel of CHANNELS) {
    try {
      const response = await request(`${releases}/latest/download/${channel}`);
      if (response.status === 404) {
        missing.push(channel);
      } else {
        manifests.push(await readJson(response));
      }
    } catch (error) {
      throw Error(t(`读取 ${channel} 失败：${error.message}`, `Cannot read ${channel}: ${error.message}`));
    }
  }
  if (!missing.length) return manifests;
  const names = missing.join(", ");
  // Both assets live on the latest stable release. Two 404s are expected only
  // if the same repository's release list positively accounts for every page.
  if (missing.length === CHANNELS.length && listUrl) {
    try {
      if (await noStableRelease(listUrl, request)) return [];
    } catch (error) {
      throw Error(t(
        `${names} 返回 HTTP 404，核对仓库发布列表失败：${error.message}`,
        `${names} returned HTTP 404. Cannot check repository releases: ${error.message}`,
      ));
    }
  }
  throw Error(t(`缺少已发布的通道清单 ${names}（HTTP 404）`, `Missing published channel manifests: ${names} (HTTP 404)`));
}

/** The command line flag of the check (src-gpui/src/update_check.rs). */
export const FLAG = "--argus-verify-update";

/**
 * The builds the update channels offer now, by their manifests (latest.json,
 * beta.json): each version once, leaving out the one being released.
 */
export function publishedVersions(manifests, releasing) {
  const versions = [];
  for (const [index, manifest] of manifests.entries()) {
    const version = typeof manifest?.version === "string" ? manifest.version.replace(/^v/, "") : "";
    const match = FULL_VERSION.exec(version);
    if (!match || match[1]?.split(".").some(part => /^0\d+$/.test(part))) {
      const channel = CHANNELS[index];
      throw Error(t(`${channel} 的 version 字段需要完整的语义化版本号`, `${channel} requires a full SemVer string in its version field`));
    }
    if (version !== releasing && !versions.includes(version)) versions.push(version);
  }
  return versions;
}

/** The portable executable a release publishes for an architecture (x64, arm64). */
export const portableName = (version, arch) => `Argus_${version}_${arch}.exe`;

/** The last release without the check. Its prereleases come before it and lack it too. */
export const LAST_WITHOUT_CHECK = "0.7.0";

/**
 * Whether a published build has the check; builds before it would start the
 * app instead. Told by the version, not by looking for the flag in the
 * program: the compiler turns the comparison with it into immediate values,
 * so its text is not there. A version that cannot be read counts as having
 * the check, so it fails loudly instead of being skipped.
 */
export function hasCheck(version) {
  const core = (text) => /^(\d+)\.(\d+)\.(\d+)/.exec(text)?.slice(1, 4).map(Number);
  const [have, last] = [core(version), core(LAST_WITHOUT_CHECK)];
  if (!have) return true;
  for (let i = 0; i < 3; i++) if (have[i] !== last[i]) return have[i] > last[i];
  return false;
}

/** The expected SHA-256 of a file in a release's SHA256SUMS.txt. */
export function checksumOf(sums, name) {
  for (const line of sums.split(/\r?\n/)) {
    const match = /^([a-f0-9]{64}) [ *](.+)$/i.exec(line.trim());
    if (match && match[2] === name) return match[1].toLowerCase();
  }
  return null;
}

/** The check's JSON report (its last line of output), or an error saying why there is none. */
export function readReport(stdout) {
  const last = stdout.trim().split(/\r?\n/).pop() ?? "";
  try {
    const report = JSON.parse(last);
    if (typeof report.passed === "boolean") return report;
  } catch {}
  return { passed: false, error: `no report in the output: ${JSON.stringify(stdout.slice(-200))}` };
}
