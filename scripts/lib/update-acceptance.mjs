// What scripts/update-acceptance.mjs decides: which published builds must
// accept a new release, and what their check reported.
import { createHash } from "node:crypto";
import { writeFileSync } from "node:fs";
import { join } from "node:path";
import { t } from "./console-language.mjs";
import { verifyPeArchitecture } from "./windows-target.mjs";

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

// scripts/publish-beta.mjs renames beta.json away and the new one into place
// within moments: a manifest counts as missing after three reads 2 s apart.
export async function readPublishedChannels(releases, listUrl, request, { pause = (ms) => new Promise((resume) => setTimeout(resume, ms)) } = {}) {
  const manifests = [];
  const missing = [];
  for (const channel of CHANNELS) {
    try {
      let response;
      for (let read = 1; ; read++) {
        response = await request(`${releases}/latest/download/${channel}`);
        if (response.status !== 404 || read === 3) break;
        await response.body?.cancel();
        await pause(2000);
      }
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

/** The last release whose updater reads no notes files by language (latest-v2.json). */
export const LAST_WITHOUT_SPLIT_NOTES = "0.8.0";

/**
 * Whether a published build reads the manifest that lists the notes by
 * language and downloads their files, so it must accept those too; told by
 * the version as `hasCheck` is. Prereleases of 0.9.0 count as later than
 * 0.8.0, as their updater may read them.
 */
export function readsSplitNotes(version) {
  const core = (text) => /^(\d+)\.(\d+)\.(\d+)/.exec(text)?.slice(1, 4).map(Number);
  const [have, last] = [core(version), core(LAST_WITHOUT_SPLIT_NOTES)];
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

/** The installer a release publishes for an architecture (x64, arm64). */
export const installerName = (version, arch) => `Argus_${version}_${arch}-setup.exe`;

/** The installer's copy of the program it installs (packaging/windows/installer-template.nsi). */
export const INSTALLED_PROGRAM = "$PLUGINSDIR\\argus-installer.exe";

/**
 * The update signature of a build's installer, from a channel manifest that
 * offers the build: the entry for the architecture, picked as the updater does
 * (src-gpui/src/platform/windows.rs: the plain key before the -nsis one).
 */
export function installerEntry(manifests, version, arch) {
  const platform = arch === "arm64" ? "windows-aarch64" : "windows-x86_64";
  for (const manifest of manifests) {
    if (typeof manifest?.version !== "string" || manifest.version.replace(/^v/, "") !== version) continue;
    const entry = manifest.platforms?.[platform] ?? manifest.platforms?.[`${platform}-nsis`];
    if (typeof entry?.signature === "string" && entry.signature) return entry;
  }
  throw Error(t(`通道清单中没有 ${version}（${arch}）安装包的签名`, `No channel manifest has the installer signature of ${version} (${arch})`));
}

/**
 * Downloads a published build's portable executable into `folder` for the
 * check to run, once it is known to be the program that release shipped.
 * SHA256SUMS.txt comes from the same place as the executable and cannot vouch
 * for it alone: the same version's installer must also pass `checkSignature`
 * (the update signature by the keys in resources/app.json, bound to the
 * version), and `extract` must find this very program in it. Returns the
 * executable's path; throws why not.
 */
export async function fetchPublished(version, arch, { manifests, folder, download, checkSignature, extract }) {
  const name = portableName(version, arch);
  const image = await download(name);
  const expected = checksumOf((await download("SHA256SUMS.txt")).toString("utf8"), name);
  if (createHash("sha256").update(image).digest("hex") !== expected)
    throw Error(t(`${name} 与发布的 SHA256SUMS.txt 不符`, `${name} does not match the published SHA256SUMS.txt`));
  const entry = installerEntry(manifests, version, arch);
  // check-signature finds the signatures beside the installer, by its release name.
  const setup = join(folder, installerName(version, arch));
  writeFileSync(setup, await download(installerName(version, arch)));
  writeFileSync(`${setup}.sig`, entry.signature);
  if (typeof entry.pqSignature === "string") writeFileSync(`${setup}.pqsig`, entry.pqSignature);
  checkSignature(version, setup);
  if (!extract(setup, image.length).equals(image))
    throw Error(t(`${name} 与已验签的安装包中的程序不同`, `${name} differs from the program in its signed installer`));
  verifyPeArchitecture(image, arch);
  const exe = join(folder, name);
  writeFileSync(exe, image);
  return exe;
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
