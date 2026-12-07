// Release check: the new build and the builds the update channels offer now
// must each accept the release, by the keys built into them, before it is
// published (release workflow, job "accept"). Runs `argus.exe
// --argus-verify-update <manifest> <folder>` (src-gpui/src/update_check.rs).
//
//   node scripts/update-acceptance.mjs <version> <x64|arm64> <manifest> <folder> [--releases <url>]
//
// <folder> holds the release's files under their published names, the new
// portable build among them. Published builds come from <url>/latest/download
// (latest.json, beta.json) and <url>/download/v<version>/; the default is
// the repository's releases page on GitHub. A build from before the check
// existed (LAST_WITHOUT_CHECK and earlier) is skipped: it checks only the
// minisign signature, which the new build's own check covers with the same
// key. Every later build must run the check and pass it.
import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { t } from "./lib/console-language.mjs";
import { FLAG, LAST_WITHOUT_CHECK, checksumOf, hasCheck, portableName, publishedVersions, readPublishedChannels, readReport } from "./lib/update-acceptance.mjs";

const args = process.argv.slice(2);
const at = args.indexOf("--releases");
const server = process.env.GITHUB_SERVER_URL ?? "https://github.com";
const releases =
  at >= 0
    ? args.splice(at, 2)[1]
    : process.env.GITHUB_REPOSITORY && `${server}/${process.env.GITHUB_REPOSITORY}/releases`;
const [version, arch, manifest, folder] = args;
if (!version || !["x64", "arm64"].includes(arch) || !manifest || !folder || !releases) {
  console.error(
    t(
      "用法：node scripts/update-acceptance.mjs <版本> <x64|arm64> <清单> <文件夹> [--releases <地址>]",
      "Usage: node scripts/update-acceptance.mjs <version> <x64|arm64> <manifest> <folder> [--releases <url>]",
    ),
  );
  process.exit(2);
}

function check(label, exe) {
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

check(t(`新构建 ${version}`, `the new build ${version}`), join(folder, portableName(version, arch)));

const releasePath = releases.startsWith(`${server}/`) ? releases.slice(server.length) : "";
const api = process.env.GITHUB_API_URL ?? (server === "https://github.com" ? "https://api.github.com" : null);
const listUrl = api && /^\/[\w.-]+\/[\w.-]+\/releases\/?$/.test(releasePath)
  ? `${api}/repos${releasePath.replace(/\/$/, "")}`
  : null;
let versions;
try {
  const feeds = await readPublishedChannels(releases, listUrl, request);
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
    const name = portableName(published, arch);
    const base = `${releases}/download/v${published}`;
    const image = await fetchBytes(`${base}/${name}`);
    const expected = checksumOf((await fetchBytes(`${base}/SHA256SUMS.txt`)).toString("utf8"), name);
    if (createHash("sha256").update(image).digest("hex") !== expected) {
      console.error(t(`[失败] ${name} 与发布的 SHA256SUMS.txt 不符`, `[fail] ${name} does not match the published SHA256SUMS.txt`));
      process.exitCode = 1;
      continue;
    }
    const exe = join(scratch, name);
    writeFileSync(exe, image);
    check(t(`已发布的 ${published}`, `the published ${published}`), exe);
  }
} finally {
  rmSync(scratch, { recursive: true, force: true });
}
