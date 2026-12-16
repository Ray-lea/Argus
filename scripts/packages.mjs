// Generate, validate, and submit official WinGet (1.28.0) and Scoop manifests.
// Run `node scripts/packages.mjs help`.

import { spawnSync } from "node:child_process";
import { mkdirSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { t } from "./lib/console-language.mjs";
import {
  isStableVersion,
  normalizeVersion,
  onlyWingetSchemaWarnings,
  PACKAGE_REPO,
  readReleaseNotesFromRepo,
  releaseAssetsFromChecksums,
  renderScoopManifest,
  renderWingetManifests,
  submitWingetManifests,
  WINGET_ID,
  wingetManifestDir,
} from "./lib/packages.mjs";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");

const HELP_ZH = `用法：node scripts/packages.mjs <命令>

  generate <版本> [--out <目录>] [--checksums <文件> | --from-github] [--release-date <YYYY-MM-DD>]
      生成正式版的 WinGet 1.28.0 多文件清单（默认 en-US，附 zh-CN）与 Scoop 参考清单。
      未指定 --checksums 时可传 --from-github 从对应 GitHub Release 读取 SHA256SUMS.txt 与发布日期。
  validate <清单目录>
      调用本机 winget validate --manifest 校验 WinGet 清单目录（仅 Windows）。
  submit-winget <版本> --manifest-dir <目录> [--fork-owner <账号>] [--dry-run]
      经环境变量 WINGET_GITHUB_TOKEN 对应的专用账号 fork 向 microsoft/winget-pkgs 提交或更新 PR。
      --dry-run 仅核对文件集合与分支名，不调用写接口。`;

const HELP_EN = `Usage: node scripts/packages.mjs <command>

  generate <version> [--out <dir>] [--checksums <file> | --from-github] [--release-date <YYYY-MM-DD>]
      Generates WinGet 1.28.0 multi-file manifests (default en-US, plus zh-CN) and the reference Scoop
      manifest for a stable release. Pass --from-github to fetch SHA256SUMS.txt and the publish date
      from the GitHub Release when --checksums is not given.
  validate <manifest dir>
      Runs local \`winget validate --manifest\` against a WinGet manifest directory (Windows only).
  submit-winget <version> --manifest-dir <dir> [--fork-owner <owner>] [--dry-run]
      Submits or updates a PR on microsoft/winget-pkgs from the fork owned by the WINGET_GITHUB_TOKEN
      bot account. --dry-run checks the manifest set and branch name without writing to GitHub.`;

function fail(message) {
  console.error(`${t("[错误]", "[error]")} ${message}`);
  process.exit(1);
}

function parseFlags(args) {
  const positionals = [];
  const flags = {};
  for (let i = 0; i < args.length; i++) {
    const arg = args[i];
    if (!arg.startsWith("--")) {
      positionals.push(arg);
      continue;
    }
    const key = arg.slice(2);
    if (["from-github", "dry-run"].includes(key)) {
      flags[key] = true;
      continue;
    }
    if (i + 1 >= args.length || args[i + 1].startsWith("--")) {
      fail(t(`选项 --${key} 缺少参数值`, `Option --${key} requires a value`));
    }
    flags[key] = args[++i];
  }
  return { positionals, flags };
}

async function fetchText(url, token) {
  const res = await fetch(url, {
    headers: {
      "User-Agent": "argus-packages-script",
      ...(token && new URL(url).origin === "https://api.github.com"
        ? { Authorization: `Bearer ${token}`, Accept: "application/vnd.github+json" }
        : {}),
    },
    signal: AbortSignal.timeout(60_000),
  });
  if (!res.ok) {
    throw new Error(`HTTP ${res.status} fetching ${url}`);
  }
  return res.text();
}

async function fetchReleaseFromGitHub(version) {
  const tag = `v${version}`;
  const token = process.env.GITHUB_TOKEN || process.env.GH_TOKEN || "";
  const apiUrl = `https://api.github.com/repos/Ray-lea/Argus/releases/tags/${tag}`;
  const release = JSON.parse(await fetchText(apiUrl, token));
  if (release.draft || release.prerelease) {
    throw new Error(
      t(
        `GitHub Release ${tag} 是草稿或预发布版本，不生成稳定版软件源清单`,
        `GitHub Release ${tag} is a draft or prerelease; skipping stable package manifests`,
      ),
    );
  }
  const sumsAsset = release.assets?.find((asset) => asset.name === "SHA256SUMS.txt");
  if (!sumsAsset?.browser_download_url) {
    throw new Error(
      t(`GitHub Release ${tag} 缺少 SHA256SUMS.txt`, `GitHub Release ${tag} is missing SHA256SUMS.txt`),
    );
  }
  const checksumText = await fetchText(sumsAsset.browser_download_url, "");
  const releaseDate = typeof release.published_at === "string" ? release.published_at.slice(0, 10) : null;
  return { checksumText, releaseDate };
}

async function cmdGenerate(args) {
  const { positionals, flags } = parseFlags(args);
  const version = normalizeVersion(positionals[0]);
  if (!isStableVersion(version)) {
    fail(
      t(
        `需要正式版版本号（X.Y.Z），当前为「${positionals[0] ?? ""}」`,
        `A stable version (X.Y.Z) is required; got "${positionals[0] ?? ""}"`,
      ),
    );
  }
  if (!flags.checksums && !flags["from-github"]) {
    fail(
      t(
        "请指定 --checksums <SHA256SUMS.txt> 或 --from-github",
        "Specify either --checksums <SHA256SUMS.txt> or --from-github",
      ),
    );
  }
  if (flags.checksums && flags["from-github"]) {
    fail(
      t(
        "--checksums 与 --from-github 不能同时指定",
        "Pass either --checksums or --from-github, not both",
      ),
    );
  }

  let checksumText;
  let releaseDate = flags["release-date"] ?? null;
  if (flags["from-github"]) {
    const fetched = await fetchReleaseFromGitHub(version);
    checksumText = fetched.checksumText;
    releaseDate ??= fetched.releaseDate;
  } else {
    checksumText = readFileSync(resolve(flags.checksums), "utf8");
  }

  const metadata = JSON.parse(readFileSync(join(root, "resources/app.json"), "utf8"));
  const { notes, date } = readReleaseNotesFromRepo(root, version);
  releaseDate ??= date;

  const assets = releaseAssetsFromChecksums(version, checksumText, { repo: PACKAGE_REPO });
  const wingetFiles = renderWingetManifests({
    version,
    releaseDate,
    metadata,
    installers: {
      x64: { url: assets.installer.upstream, sha256: assets.installer.sha256 },
      arm64: { url: assets.installerArm64.upstream, sha256: assets.installerArm64.sha256 },
    },
    releaseNotes: notes,
  });
  const scoopJson = renderScoopManifest({
    version,
    portable: {
      x64: { url: assets.portable.upstream, sha256: assets.portable.sha256 },
      arm64: { url: assets.portableArm64.upstream, sha256: assets.portableArm64.sha256 },
    },
  });

  const outDir = resolve(flags.out ?? join(root, "target/packages", `v${version}`));
  for (const [relPath, content] of Object.entries(wingetFiles)) {
    const full = join(outDir, relPath);
    mkdirSync(dirname(full), { recursive: true });
    writeFileSync(full, content, "utf8");
  }
  const scoopPath = join(outDir, "scoop/argus.json");
  mkdirSync(dirname(scoopPath), { recursive: true });
  writeFileSync(scoopPath, scoopJson, "utf8");

  const wingetOut = join(outDir, wingetManifestDir(version));
  console.log(t(`已生成 WinGet 清单：${wingetOut}`, `Generated WinGet manifests: ${wingetOut}`));
  console.log(t(`已生成 Scoop 清单：${scoopPath}`, `Generated Scoop manifest: ${scoopPath}`));
}

function cmdValidate(args) {
  const manifestDir = args[0] && resolve(args[0]);
  if (!manifestDir) {
    fail(t("用法：validate <清单目录>", "Usage: validate <manifest dir>"));
  }
  if (process.platform !== "win32") {
    fail(t("winget validate 需要在 Windows 上运行", "winget validate requires Windows"));
  }
  const result = spawnSync("winget", ["validate", "--manifest", manifestDir], {
    encoding: "utf8",
    windowsHide: true,
  });
  if (result.stdout) process.stdout.write(result.stdout);
  if (result.stderr) process.stderr.write(result.stderr);
  if (result.error) {
    fail(t(`无法运行 winget：${result.error.message}`, `Could not run winget: ${result.error.message}`));
  }
  if (onlyWingetSchemaWarnings(result, (name) => readFileSync(join(manifestDir, name), "utf8"))) {
    console.warn(t("已逐份核对 4 个清单的架构地址、类型与版本。", "Verified the schema URL, type and version of all four manifests."));
    return;
  }
  if (result.status !== 0) {
    fail(t(`winget validate 失败（退出码 ${result.status}）`, `winget validate failed (exit ${result.status})`));
  }
}

async function cmdSubmitWinget(args) {
  const { positionals, flags } = parseFlags(args);
  const version = normalizeVersion(positionals[0]);
  if (!isStableVersion(version)) {
    fail(
      t(
        `需要正式版版本号（X.Y.Z），当前为「${positionals[0] ?? ""}」`,
        `A stable version (X.Y.Z) is required; got "${positionals[0] ?? ""}"`,
      ),
    );
  }
  const manifestDir = flags["manifest-dir"] && resolve(flags["manifest-dir"]);
  if (!manifestDir) {
    fail(t("缺少 --manifest-dir <目录>", "Missing --manifest-dir <dir>"));
  }

  const expectedFiles = [
    `${WINGET_ID}.yaml`,
    `${WINGET_ID}.installer.yaml`,
    `${WINGET_ID}.locale.en-US.yaml`,
    `${WINGET_ID}.locale.zh-CN.yaml`,
  ];
  const actual = readdirSync(manifestDir).sort();
  if (actual.join("\n") !== [...expectedFiles].sort().join("\n")) {
    fail(
      t(
        `${manifestDir} 中的清单文件与预期不符（实际：${actual.join(", ")}）`,
        `Unexpected files in ${manifestDir} (found: ${actual.join(", ")})`,
      ),
    );
  }

  const prefix = wingetManifestDir(version);
  const files = Object.fromEntries(
    expectedFiles.map((name) => [`${prefix}/${name}`, readFileSync(join(manifestDir, name), "utf8")]),
  );

  const result = await submitWingetManifests({
    version,
    files,
    token: process.env.WINGET_GITHUB_TOKEN || "",
    forkOwner: flags["fork-owner"] || process.env.ARGUS_WINGET_FORK_OWNER || null,
    dryRun: Boolean(flags["dry-run"]),
  });

  if (result.status === "dry-run") {
    console.log(
      t(
        `[演练] 将在分支 ${result.branch} 提交 ${result.files.length} 个 WinGet 清单文件`,
        `[dry-run] Would submit ${result.files.length} WinGet manifest files on branch ${result.branch}`,
      ),
    );
    return;
  }
  if (result.status === "already-published") {
    console.log(
      t(
        `[跳过] ${result.path} 已存在于 microsoft/winget-pkgs`,
        `[skip] ${result.path} already exists in microsoft/winget-pkgs`,
      ),
    );
    return;
  }
  if (result.status === "updated-pr") {
    console.log(
      t(
        `[完成] 已更新现有 WinGet PR #${result.prNumber}：${result.prUrl}`,
        `[done] Updated existing WinGet PR #${result.prNumber}: ${result.prUrl}`,
      ),
    );
    return;
  }
  console.log(
    t(
      `[完成] 已创建 WinGet PR #${result.prNumber}：${result.prUrl}`,
      `[done] Created WinGet PR #${result.prNumber}: ${result.prUrl}`,
    ),
  );
}

export async function main(argv = process.argv.slice(2)) {
  const [command, ...rest] = argv;
  switch (command) {
    case "generate":
      await cmdGenerate(rest);
      break;
    case "validate":
      cmdValidate(rest);
      break;
    case "submit-winget":
      await cmdSubmitWinget(rest);
      break;
    case "help":
    case "--help":
    case "-h":
    case undefined:
      console.log(t(HELP_ZH, HELP_EN));
      break;
    default:
      fail(t(`未知命令「${command}」，运行 help 查看用法`, `Unknown command "${command}"; run help for usage`));
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(resolve(process.argv[1])).href) {
  main().catch((error) => fail(error.message));
}
