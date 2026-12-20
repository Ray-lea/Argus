// Release check: the new build and the builds the update channels offer now
// must each accept the release, by the keys built into them, before it is
// published (release workflow, job "accept"). Runs `argus.exe
// --argus-verify-update <manifest> <folder>` (src-gpui/src/update_check.rs).
//
//   node scripts/update-acceptance.mjs <version> <x64|arm64> <manifest> <folder> [--split <manifest>] [--releases <url>]
//
// <folder> holds the release's files under their published names, the new
// portable build and the notes files by language among them. --split names
// the manifest that lists those files (latest-v2.json), which the new build
// and the published builds that read it (readsSplitNotes) must accept too.
// Published builds come from <url>/latest/download
// (latest.json, beta.json) and <url>/download/v<version>/; the default is
// the repository's releases page on GitHub. A build from before the check
// existed (LAST_WITHOUT_CHECK and earlier) is skipped: it checks only the
// minisign signature, which the new build's own check covers with the same
// key. Every later build must run the check and pass it, and runs only once
// its portable executable is shown to be the program in the same release's
// signed installer (fetchPublished).
import { execFileSync, spawnSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { t } from "./lib/console-language.mjs";
import {
  FLAG,
  INSTALLED_PROGRAM,
  LAST_WITHOUT_CHECK,
  fetchPublished,
  hasCheck,
  portableName,
  publishedVersions,
  readPublishedChannels,
  readReport,
  readsSplitNotes,
} from "./lib/update-acceptance.mjs";

const args = process.argv.slice(2);
const splitAt = args.indexOf("--split");
const split = splitAt >= 0 ? args.splice(splitAt, 2)[1] : null;
const at = args.indexOf("--releases");
const server = process.env.GITHUB_SERVER_URL ?? "https://github.com";
const releases =
  at >= 0
    ? args.splice(at, 2)[1]
    : process.env.GITHUB_REPOSITORY && `${server}/${process.env.GITHUB_REPOSITORY}/releases`;
const [version, arch, manifest, folder] = args;
if (!version || !["x64", "arm64"].includes(arch) || !manifest || !folder || !releases || split === undefined) {
  console.error(
    t(
      "用法：node scripts/update-acceptance.mjs <版本> <x64|arm64> <清单> <文件夹> [--split <清单>] [--releases <地址>]",
      "Usage: node scripts/update-acceptance.mjs <version> <x64|arm64> <manifest> <folder> [--split <manifest>] [--releases <url>]",
    ),
  );
  process.exit(2);
}

/** A build's check of each manifest it reads: the split one too from 0.9.0 (`reads`). */
function check(label, exe, reads = false) {
  for (const path of [manifest, ...(split && reads ? [split] : [])]) checkOne(label, exe, path);
}

function checkOne(label, exe, manifest) {
  const run = spawnSync(exe, [FLAG, resolve(manifest), resolve(folder)], { encoding: "utf8", timeout: 60_000, windowsHide: true });
  const report = run.error ? { passed: false, error: run.error.message } : readReport(run.stdout ?? "");
  if (!report.passed || run.status !== 0) {
    console.error(t(`[失败] ${label} 不接受这次更新：${report.error ?? `退出码 ${run.status}`}`, `[fail] ${label} refuses this update: ${report.error ?? `exit code ${run.status}`}`));
    process.exitCode = 1;
  } else {
    console.log(t(`[通过] ${label} 接受这次更新：${report.checked.join(", ")}`, `[pass] ${label} accepts this update: ${report.checked.join(", ")}`));
  }
}

const request = url => fetch(url, { signal: AbortSignal.timeout(120_000) });

async function fetchBytes(url) {
  const response = await request(url);
  if (!response.ok) throw new Error(`${response.status} ${url}`);
  return Buffer.from(await response.arrayBuffer());
}

// A published build's installer is checked as the release checked it, with
// the keys in resources/app.json; its post-quantum signature is required once
// the updater requires one.
const { pqRequired } = JSON.parse(readFileSync(new URL("../resources/app.json", import.meta.url), "utf8")).updater ?? {};
const release = fileURLToPath(new URL("./release.mjs", import.meta.url));
const checkSignature = (published, setup) =>
  execFileSync(process.execPath, [release, "check-signature", published, setup, `${setup}.sig`, ...(pqRequired === true ? [] : ["--pq-optional"])], {
    stdio: "inherit",
    windowsHide: true,
  });
// 7-Zip reads NSIS installers. Where it is missing, the check fails rather
// than skipping the published build.
const sevenZip = join(process.env.ProgramFiles ?? "C:\\Program Files", "7-Zip", "7z.exe");
const extract = (setup, size) =>
  execFileSync(sevenZip, ["e", "-tNSIS", "-so", setup, INSTALLED_PROGRAM], { windowsHide: true, timeout: 60_000, maxBuffer: size + 1 });

check(t(`新构建 ${version}`, `the new build ${version}`), join(folder, portableName(version, arch)), true);

const releasePath = releases.startsWith(`${server}/`) ? releases.slice(server.length) : "";
const api = process.env.GITHUB_API_URL ?? (server === "https://github.com" ? "https://api.github.com" : null);
const listUrl = api && /^\/[\w.-]+\/[\w.-]+\/releases\/?$/.test(releasePath)
  ? `${api}/repos${releasePath.replace(/\/$/, "")}`
  : null;
let feeds;
let versions;
try {
  feeds = await readPublishedChannels(releases, listUrl, request);
  versions = publishedVersions(feeds, version);
  if (!feeds.length) console.log(t("仓库尚无已发布的稳定版", "The repository has no published stable release yet"));
} catch (error) {
  console.error(`${t("[失败]", "[fail]")} ${error.message}`);
  process.exit(1);
}
const scratch = mkdtempSync(join(tmpdir(), "argus-acceptance-"));
try {
  for (const published of versions) {
    if (!hasCheck(published)) {
      console.log(
        t(
          `[跳过] ${published} 早于更新检查命令（${LAST_WITHOUT_CHECK} 及之前），只校验 minisign 签名，新构建已用同一公钥检查过`,
          `[skip] ${published} predates the update check (${LAST_WITHOUT_CHECK} and earlier); it checks the minisign signature only, which the new build checked with the same key`,
        ),
      );
      continue;
    }
    let exe;
    try {
      exe = await fetchPublished(published, arch, {
        manifests: feeds,
        folder: scratch,
        download: name => fetchBytes(`${releases}/download/v${published}/${name}`),
        checkSignature,
        extract,
      });
    } catch (error) {
      console.error(`${t("[失败]", "[fail]")} ${published}: ${error.message}`);
      process.exitCode = 1;
      continue;
    }
    check(t(`已发布的 ${published}`, `the published ${published}`), exe, readsSplitNotes(published));
  }
} finally {
  rmSync(scratch, { recursive: true, force: true });
}
