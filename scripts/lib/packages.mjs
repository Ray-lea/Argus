// WinGet (1.28.0) and Scoop manifest generation, release asset contracts,
// and GitHub REST API submission for microsoft/winget-pkgs.

import { readFileSync } from "node:fs";
import { join } from "node:path";
import { changelogEntries } from "./release-notes.ts";

export const PACKAGE_REPO = "https://github.com/Ray-lea/Argus";
export const PACKAGE_ORIGIN = "https://argustask.com";
export const WINGET_ID = "Ray-lea.Argus";
export const WINGET_UPSTREAM_REPO = "microsoft/winget-pkgs";
export const WINGET_SCHEMA = "1.28.0";
export const WINGET_DEFAULT_LOCALE = "en-US";
export const WINGET_LOCALES = ["en-US", "zh-CN"];
export const MINIMUM_OS_VERSION = "10.0.19045.0";
export const SCOOP_NAME = "argus";
export const WINGET_MAX_RELEASE_NOTES = 10_000;

// Some hosted validators compare schema URLs against an older embedded schema.
// Accept only the four exact header diagnostics, after independently checking
// the generated files. Any additional warning or unrecognized output fails.
export function onlyWingetSchemaWarnings(result, readManifest) {
  if (result.error || result.signal || result.status !== 0x8a150028) return false;
  const lines = [result.stdout, result.stderr].join("\n").split(/\r?\n/).map((line) => line.trim()).filter(Boolean);
  if (lines.length !== 5 || lines.shift() !== "Manifest validation succeeded with warnings.") return false;
  const diagnostics = new Set(lines);
  for (const [suffix, type] of [
    ["", "version"],
    [".installer", "installer"],
    [".locale.en-US", "defaultLocale"],
    [".locale.zh-CN", "locale"],
  ]) {
    const name = `${WINGET_ID}${suffix}.yaml`;
    const header = `# yaml-language-server: $schema=https://aka.ms/winget-manifest.${type}.${WINGET_SCHEMA}.schema.json`;
    const warning = `Manifest Warning: The schema header URL does not match the expected pattern. Value: ${header} Line: 1, Column: 25 File: ${name}`;
    if (!diagnostics.delete(warning)) return false;
    const file = readManifest(name).split(/\r?\n/);
    if (file[0] !== header || !file.includes(`ManifestType: ${type}`) || !file.includes(`ManifestVersion: ${WINGET_SCHEMA}`)) return false;
  }
  return diagnostics.size === 0;
}

const STABLE_SEMVER = /^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$/;
const SHA256_HEX = /^[a-f0-9]{64}$/i;
const ISO_DATE = /^\d{4}-\d{2}-\d{2}$/;

const WINGET_DESCRIPTIONS = {
  "en-US": {
    shortDescription: "A fast, modern, and informative task manager for Windows.",
    description: [
      "Argus is a native Windows task manager written in Rust with a GPUI Kit interface. It queries Windows NT native interfaces directly and renders live resource charts smoothly at the display refresh rate.",
      "",
      "Key features:",
      "- Processes: app, process tree, and flat views with per-process GPU usage, network traffic, search, multi-select actions, and priority/efficiency rules.",
      "- Performance: per-core CPU (P-cores/E-cores, frequency, temperature, power), memory, disks, network, GPU, and battery.",
      "- History: record and inspect resource usage and top processes over custom time ranges.",
      "- Tools: file lock lookup, TCP/UDP port connections, Windows services, startup apps and scheduled tasks, and optional read-only MCP access for local AI clients.",
      "- Integration: system tray, desktop and taskbar monitors, Mica backdrop, 11 interface languages, optional privileged service, and optional Task Manager replacement.",
    ].join("\n"),
    packageUrl: `${PACKAGE_ORIGIN}/en/`,
    privacyUrl: `${PACKAGE_ORIGIN}/en/privacy/`,
    docLabel: "Documentation",
    docUrl: (tag) => `${PACKAGE_REPO}/blob/${tag}/readme/README.en.md`,
  },
  "zh-CN": {
    shortDescription: "快速、现代、信息丰富的 Windows 任务管理器",
    description: [
      "Argus 采用 Rust 直接调用 Windows 原生接口，基于 GPUI Kit 原生组件构建界面，图表曲线随屏幕刷新率连续流动。",
      "",
      "主要特性：",
      "- 进程：支持按应用、进程树与列表视图查看，提供每进程 GPU 与网络占用、搜索、批量操作以及优先级与效率模式自动规则。",
      "- 性能：展示 CPU 每核心（性能核／能效核、频率、温度、功耗）、内存、磁盘、网络、GPU 与电池数据。",
      "- 历史回溯：持续记录资源负载，可按时间范围查看任意时段最忙的进程。",
      "- 实用工具：文件占用查询、连接与端口管理、服务与启动项（含计划任务）管理，以及可选的本机 AI 客户端只读 MCP 访问。",
      "- 系统集成：托盘图标、桌面与任务栏监控、Mica 材质、11 种界面语言、可选特权服务与系统任务管理器替换。",
    ].join("\n"),
    packageUrl: `${PACKAGE_ORIGIN}/`,
    privacyUrl: `${PACKAGE_ORIGIN}/privacy/`,
    docLabel: "使用指南",
    docUrl: () => `${PACKAGE_ORIGIN}/docs/`,
  },
};

const WINGET_TAGS = [
  "monitoring",
  "performance",
  "process-manager",
  "system-monitor",
  "task-manager",
  "windows",
];

const SCOOP_DESCRIPTION =
  "A modern task manager for Windows, built with Rust and GPUI Kit.";

const SCOOP_NOTES = [
  "Settings and history are stored in %APPDATA%\\dev.argus.taskmanager and %LOCALAPPDATA%\\dev.argus.taskmanager.",
  "Exit Argus from the system tray before running 'scoop update argus' or 'scoop uninstall argus'.",
  "If you need the optional privileged service or Task Manager replacement, the system installer (or 'winget install Ray-lea.Argus') is recommended. With the Scoop portable copy, update the privileged service manually in Settings -> Permissions after upgrading, and remove the service and Task Manager replacement before uninstalling.",
];

export function normalizeVersion(input) {
  return String(input ?? "").trim().replace(/^v/, "");
}

export function isStableVersion(version) {
  return STABLE_SEMVER.test(version);
}

/**
 * Release asset filenames relied on by WinGet manifests and Scoop autoupdate.
 * Any change here affects ScoopInstaller/Extras Excavator.
 */
export function expectedAssetNames(version) {
  if (!isStableVersion(version)) {
    throw new Error(`Expected a stable SemVer version (X.Y.Z), got "${version}"`);
  }
  return {
    installerX64: `Argus_${version}_x64-setup.exe`,
    installerArm64: `Argus_${version}_arm64-setup.exe`,
    portableX64: `Argus_${version}_x64.exe`,
    portableArm64: `Argus_${version}_arm64.exe`,
  };
}

/** Parse SHA256SUMS.txt into a filename -> lowercase hex sha256 map. */
export function parseChecksums(text) {
  const checksums = new Map();
  for (const rawLine of String(text ?? "").trim().split(/\r?\n/)) {
    const line = rawLine.trim();
    if (!line) continue;
    const match = /^([a-f0-9]{64}) [ *]([^/\\]+)$/i.exec(line);
    if (!match) {
      throw new Error(`Invalid checksum line: "${line}"`);
    }
    const [, hash, name] = match;
    if (checksums.has(name)) {
      throw new Error(`Duplicate checksum entry for "${name}"`);
    }
    checksums.set(name, hash.toLowerCase());
  }
  return checksums;
}

/** Build upstream asset descriptors (url + sha256) from version and SHA256SUMS.txt. */
export function releaseAssetsFromChecksums(version, checksumText, { repo = PACKAGE_REPO } = {}) {
  const names = expectedAssetNames(version);
  const checksums = parseChecksums(checksumText);
  const base = `${repo}/releases/download/v${version}`;
  const get = (name) => {
    const sha256 = checksums.get(name);
    if (!sha256) throw new Error(`Missing checksum for ${name}`);
    return { name, upstream: `${base}/${name}`, sha256 };
  };
  return {
    installer: get(names.installerX64),
    installerArm64: get(names.installerArm64),
    portable: get(names.portableX64),
    portableArm64: get(names.portableArm64),
  };
}

/** Read en-US and zh-CN changelog entries (notes + date) for `version` from the repo. */
export function readReleaseNotesFromRepo(root, version) {
  const result = {};
  let date = null;
  for (const locale of WINGET_LOCALES) {
    const file = join(root, "changelog", `${locale}.md`);
    let text;
    try {
      text = readFileSync(file, "utf8");
    } catch (error) {
      if (error.code === "ENOENT") continue;
      throw error;
    }
    const entry = changelogEntries(text).find((item) => item.version === version);
    if (entry?.notes) {
      result[locale] = entry.notes;
      date ??= entry.date;
    }
  }
  return { notes: result, date };
}

/**
 * Convert a changelog Markdown entry to clean plain text for WinGet ReleaseNotes,
 * keeping it within the schema's 10,000-character limit.
 */
export function formatReleaseNotes(markdown, maxLength = WINGET_MAX_RELEASE_NOTES) {
  if (!markdown) return "";
  const cleaned = String(markdown)
    .replace(/\r\n/g, "\n")
    .split("\n")
    .map((line) => {
      let out = line.trimEnd();
      out = out.replace(/^#{1,6}\s+/, "");
      // Convert Markdown links [label](url) -> label.
      out = out.replace(/\[([^\]]+)\]\([^)]+\)/g, "$1");
      // Strip inline emphasis and code ticks.
      out = out.replace(/\*\*([^*]+)\*\*/g, "$1");
      out = out.replace(/`([^`]+)`/g, "$1");
      return out;
    })
    .join("\n")
    .replace(/\n{3,}/g, "\n\n")
    .trim();

  if (cleaned.length <= maxLength) return cleaned;
  const suffix = "\n...";
  const budget = Math.max(0, maxLength - suffix.length);
  const sliced = cleaned.slice(0, budget);
  const lastBreak = sliced.lastIndexOf("\n");
  const head = lastBreak > budget * 0.6 ? sliced.slice(0, lastBreak) : sliced;
  return `${head.trimEnd()}${suffix}`;
}

export function wingetManifestDir(version) {
  if (!isStableVersion(version)) {
    throw new Error(`WinGet manifests require a stable version, got "${version}"`);
  }
  const partition = WINGET_ID[0].toLowerCase();
  const [publisher, pkg] = WINGET_ID.split(".");
  return `manifests/${partition}/${publisher}/${pkg}/${version}`;
}

/**
 * Format a single-line YAML scalar safely without pulling in a YAML dependency.
 * Plain scalars are used for clean, idiomatic WinGet manifests; values that
 * could be misparsed by YAML 1.1/1.2 (quotes, colons, leading punctuation,
 * booleans, numbers, or multiline strings) are single-quoted or block-formatted.
 */
export function yamlScalar(value) {
  const str = String(value);
  if (str.includes("\n") || str.includes("\r")) {
    throw new Error("Use yamlBlock for multiline values");
  }
  const needsQuote =
    str === "" ||
    /^\s|\s$/.test(str) ||
    /^[%@`!&#*?|>{[\],'"-]/.test(str) ||
    /:(?:\s|$)/.test(str) ||
    /\s#/.test(str) ||
    /^(?:true|false|yes|no|on|off|null|~)$/i.test(str) ||
    /^[+-]?(?:\d+\.?\d*|\.\d+)(?:e[+-]?\d+)?$/i.test(str);
  if (!needsQuote) return str;
  return `'${str.replaceAll("'", "''")}'`;
}

function yamlBlock(key, text) {
  const lines = String(text).replace(/\r\n/g, "\n").trimEnd().split("\n");
  return `${key}: |-\n${lines.map((line) => (line === "" ? "" : `  ${line}`)).join("\n")}`;
}

function validateSha256(sha256, label) {
  if (!SHA256_HEX.test(String(sha256 ?? ""))) {
    throw new Error(`Invalid SHA-256 for ${label}: "${sha256}"`);
  }
  return String(sha256).toLowerCase();
}

function validateHttpsUrl(url, label) {
  let parsed;
  try {
    parsed = new URL(url);
  } catch {
    throw new Error(`Invalid URL for ${label}: "${url}"`);
  }
  if (parsed.protocol !== "https:") {
    throw new Error(`URL for ${label} must use HTTPS: "${url}"`);
  }
  return url;
}

/**
 * Render the 4 WinGet 1.28.0 multi-file manifests for a stable Argus release.
 * Returns a map of repo-relative paths (`manifests/r/Ray-lea/Argus/<ver>/...`) -> content.
 */
export function renderWingetManifests({
  version,
  releaseDate = null,
  metadata = {},
  installers,
  releaseNotes = {},
  requireArm64 = true,
  repo = PACKAGE_REPO,
}) {
  if (!isStableVersion(version)) {
    throw new Error(`WinGet manifests require a stable SemVer version, got "${version}"`);
  }
  if (releaseDate !== null && releaseDate !== undefined && !ISO_DATE.test(releaseDate)) {
    throw new Error(`Invalid releaseDate (expected YYYY-MM-DD): "${releaseDate}"`);
  }
  if (!installers?.x64) {
    throw new Error("WinGet manifests require an x64 installer");
  }
  if (requireArm64 && !installers.arm64) {
    throw new Error("WinGet manifests require an arm64 installer");
  }

  const tag = `v${version}`;
  const dir = wingetManifestDir(version);
  const publisher = metadata.publisher || "Argus contributors";
  const packageName = metadata.productName || "Argus";
  const copyright = metadata.copyright || "© 2026 Argus contributors";
  const header = (type) =>
    `# yaml-language-server: $schema=https://aka.ms/winget-manifest.${type}.${WINGET_SCHEMA}.schema.json\n\n` +
    `PackageIdentifier: ${WINGET_ID}\n` +
    `PackageVersion: ${yamlScalar(version)}\n`;

  const installerEntries = [
    { arch: "x64", ...installers.x64 },
    ...(installers.arm64 ? [{ arch: "arm64", ...installers.arm64 }] : []),
  ].map(({ arch, url, sha256 }) => {
    const validUrl = validateHttpsUrl(url, `winget installer (${arch})`);
    const validSha = validateSha256(sha256, `winget installer (${arch})`).toUpperCase();
    return `- Architecture: ${arch}\n  InstallerUrl: ${validUrl}\n  InstallerSha256: ${validSha}`;
  });

  const versionYaml =
    header("version") +
    `DefaultLocale: ${WINGET_DEFAULT_LOCALE}\n` +
    `ManifestType: version\n` +
    `ManifestVersion: ${WINGET_SCHEMA}\n`;

  const installerLines = [
    `MinimumOSVersion: ${MINIMUM_OS_VERSION}`,
    `InstallerType: nullsoft`,
    `Scope: machine`,
    `InstallModes:`,
    `- interactive`,
    `- silent`,
    `- silentWithProgress`,
    `InstallerSwitches:`,
    `  Silent: /S`,
    `  SilentWithProgress: /S`,
    `UpgradeBehavior: install`,
    `ProductCode: ${packageName}`,
    ...(releaseDate ? [`ReleaseDate: ${releaseDate}`] : []),
    `ElevationRequirement: elevationRequired`,
    `InstallationMetadata:`,
    `  DefaultInstallLocation: '%ProgramFiles%\\${packageName}'`,
    `Installers:`,
    ...installerEntries,
    `ManifestType: installer`,
    `ManifestVersion: ${WINGET_SCHEMA}`,
  ];
  const installerYaml = header("installer") + installerLines.join("\n") + "\n";

  const en = WINGET_DESCRIPTIONS["en-US"];
  const enNotes = formatReleaseNotes(releaseNotes["en-US"]);
  const enLines = [
    `PackageLocale: en-US`,
    `Publisher: ${yamlScalar(publisher)}`,
    `PublisherUrl: https://github.com/Ray-lea`,
    `PublisherSupportUrl: ${repo}/issues`,
    `PrivacyUrl: ${en.privacyUrl}`,
    `Author: Ray-lea`,
    `PackageName: ${yamlScalar(packageName)}`,
    `PackageUrl: ${en.packageUrl}`,
    `License: AGPL-3.0-or-later`,
    `LicenseUrl: ${repo}/blob/${tag}/LICENSE`,
    `Copyright: ${yamlScalar(copyright)}`,
    `ShortDescription: ${yamlScalar(en.shortDescription)}`,
    yamlBlock("Description", en.description),
    `Moniker: argus`,
    `Tags:`,
    ...WINGET_TAGS.map((tagName) => `- ${tagName}`),
    ...(enNotes ? [yamlBlock("ReleaseNotes", enNotes)] : []),
    `ReleaseNotesUrl: ${repo}/releases/tag/${tag}`,
    `Documentations:`,
    `- DocumentLabel: ${yamlScalar(en.docLabel)}`,
    `  DocumentUrl: ${en.docUrl(tag)}`,
    `ManifestType: defaultLocale`,
    `ManifestVersion: ${WINGET_SCHEMA}`,
  ];
  const enYaml = header("defaultLocale") + enLines.join("\n") + "\n";

  const zh = WINGET_DESCRIPTIONS["zh-CN"];
  const zhNotes = formatReleaseNotes(releaseNotes["zh-CN"]);
  const zhLines = [
    `PackageLocale: zh-CN`,
    `Publisher: ${yamlScalar(publisher)}`,
    `PublisherUrl: https://github.com/Ray-lea`,
    `PublisherSupportUrl: ${repo}/issues`,
    `PrivacyUrl: ${zh.privacyUrl}`,
    `Author: Ray-lea`,
    `PackageName: ${yamlScalar(packageName)}`,
    `PackageUrl: ${zh.packageUrl}`,
    `License: AGPL-3.0-or-later`,
    `LicenseUrl: ${repo}/blob/${tag}/LICENSE`,
    `Copyright: ${yamlScalar(copyright)}`,
    `ShortDescription: ${yamlScalar(zh.shortDescription)}`,
    yamlBlock("Description", zh.description),
    ...(zhNotes ? [yamlBlock("ReleaseNotes", zhNotes)] : []),
    `ReleaseNotesUrl: ${repo}/releases/tag/${tag}`,
    `Documentations:`,
    `- DocumentLabel: ${yamlScalar(zh.docLabel)}`,
    `  DocumentUrl: ${zh.docUrl(tag)}`,
    `ManifestType: locale`,
    `ManifestVersion: ${WINGET_SCHEMA}`,
  ];
  const zhYaml = header("locale") + zhLines.join("\n") + "\n";

  return {
    [`${dir}/${WINGET_ID}.yaml`]: versionYaml,
    [`${dir}/${WINGET_ID}.installer.yaml`]: installerYaml,
    [`${dir}/${WINGET_ID}.locale.en-US.yaml`]: enYaml,
    [`${dir}/${WINGET_ID}.locale.zh-CN.yaml`]: zhYaml,
  };
}

/**
 * Render the ScoopInstaller/Extras-compliant manifest (4-space JSON, standard field order,
 * GitHub checkver, SHA256SUMS.txt autoupdate hash extraction).
 */
export function renderScoopManifest({
  version,
  portable,
  requireArm64 = true,
  repo = PACKAGE_REPO,
  homepage = PACKAGE_ORIGIN,
}) {
  if (!isStableVersion(version)) {
    throw new Error(`Scoop manifest requires a stable SemVer version, got "${version}"`);
  }
  if (!portable?.x64) {
    throw new Error("Scoop manifest requires an x64 portable executable");
  }
  if (requireArm64 && !portable.arm64) {
    throw new Error("Scoop manifest requires an arm64 portable executable");
  }

  const architecture = {
    "64bit": {
      url: `${validateHttpsUrl(portable.x64.url, "scoop 64bit")}#/argus.exe`,
      hash: validateSha256(portable.x64.sha256, "scoop 64bit"),
    },
    ...(portable.arm64
      ? {
          arm64: {
            url: `${validateHttpsUrl(portable.arm64.url, "scoop arm64")}#/argus.exe`,
            hash: validateSha256(portable.arm64.sha256, "scoop arm64"),
          },
        }
      : {}),
  };

  const autoupdateArchitecture = {
    "64bit": {
      url: `${repo}/releases/download/v$version/Argus_$version_x64.exe#/argus.exe`,
    },
    ...(portable.arm64
      ? {
          arm64: {
            url: `${repo}/releases/download/v$version/Argus_$version_arm64.exe#/argus.exe`,
          },
        }
      : {}),
  };

  const manifest = {
    version,
    description: SCOOP_DESCRIPTION,
    homepage,
    license: "AGPL-3.0-or-later",
    notes: SCOOP_NOTES,
    architecture,
    shortcuts: [["argus.exe", "Argus"]],
    checkver: {
      github: repo,
    },
    autoupdate: {
      architecture: autoupdateArchitecture,
      hash: {
        url: "$baseurl/SHA256SUMS.txt",
      },
    },
  };
  return `${JSON.stringify(manifest, null, 4)}\n`;
}

// --- GitHub API submission to microsoft/winget-pkgs ---

export function wingetBranchName(version) {
  return `ray-lea-argus-${version}`;
}

export function buildWingetPrBody(version, { repo = PACKAGE_REPO } = {}) {
  const tag = `v${version}`;
  return [
    `Official release submission for **Argus ${tag}** from [${repo}](${repo}/releases/tag/${tag}).`,
    "",
    "- Includes both `x64` and `arm64` NSIS installers.",
    "- Manifests validated with `winget validate --manifest` prior to submission.",
  ].join("\n");
}

function githubHeaders(token) {
  return {
    Accept: "application/vnd.github+json",
    "X-GitHub-Api-Version": "2022-11-28",
    "User-Agent": "argus-winget-publisher",
    ...(token ? { Authorization: `Bearer ${token}` } : {}),
  };
}

async function githubRequest(request, method, path, { token, body, okStatuses = [] } = {}) {
  const url = path.startsWith("https://") ? path : `https://api.github.com${path}`;
  const res = await request(url, {
    method,
    headers: {
      ...githubHeaders(token),
      ...(body !== undefined ? { "Content-Type": "application/json" } : {}),
    },
    ...(body !== undefined ? { body: JSON.stringify(body) } : {}),
  });
  const text = await res.text();
  let json = null;
  if (text) {
    try {
      json = JSON.parse(text);
    } catch {
      json = null;
    }
  }
  if (!res.ok && !okStatuses.includes(res.status)) {
    const detail = json?.message ? `: ${json.message}` : "";
    throw new Error(`GitHub API ${method} ${path} failed (${res.status})${detail}`);
  }
  return { status: res.status, json };
}

/**
 * Submit rendered WinGet manifest files to microsoft/winget-pkgs using the
 * authenticated bot account's fork and GitHub's Git Data API (no full clone).
 */
export async function submitWingetManifests({
  version,
  files,
  token,
  forkOwner = null,
  upstreamRepo = WINGET_UPSTREAM_REPO,
  dryRun = false,
  request = globalThis.fetch,
}) {
  if (!isStableVersion(version)) {
    throw new Error(`Refusing to submit non-stable version "${version}" to WinGet`);
  }
  const entries = Object.entries(files);
  const expectedPrefix = `${wingetManifestDir(version)}/`;
  if (entries.length !== 4 || entries.some(([path]) => !path.startsWith(expectedPrefix))) {
    throw new Error(`Expected 4 WinGet manifest files under ${expectedPrefix}`);
  }
  if (dryRun) {
    return {
      status: "dry-run",
      branch: wingetBranchName(version),
      files: entries.map(([path]) => path),
    };
  }
  if (!token) {
    throw new Error("Missing WINGET_GITHUB_TOKEN");
  }

  // 1. Check whether this version is already published upstream.
  const existingUpstream = await githubRequest(
    request,
    "GET",
    `/repos/${upstreamRepo}/contents/${wingetManifestDir(version)}`,
    { token, okStatuses: [404] },
  );
  if (existingUpstream.status === 200) {
    return { status: "already-published", path: wingetManifestDir(version) };
  }

  // 2. Identify the fork owner and verify the fork exists.
  const owner =
    forkOwner ||
    (await githubRequest(request, "GET", "/user", { token })).json?.login;
  if (!owner) {
    throw new Error("Could not determine authenticated GitHub user for winget-pkgs fork");
  }
  const forkRepo = `${owner}/winget-pkgs`;
  const upstreamInfo = (await githubRequest(request, "GET", `/repos/${upstreamRepo}`, { token })).json;
  const baseBranch = upstreamInfo?.default_branch || "master";

  const forkInfo = await githubRequest(request, "GET", `/repos/${forkRepo}`, {
    token,
    okStatuses: [404],
  });
  if (forkInfo.status === 404) {
    throw new Error(`Fork ${forkRepo} does not exist; fork ${upstreamRepo} under ${owner} first`);
  }

  // 3. Sync the fork's default branch with upstream so the base commit is present in the fork.
  const synced = await githubRequest(
    request,
    "POST",
    `/repos/${forkRepo}/merge-upstream`,
    { token, body: { branch: baseBranch }, okStatuses: [409] },
  );
  if (synced.status === 409) {
    throw new Error(
      `Fork ${forkRepo}:${baseBranch} has diverged from ${upstreamRepo}:${baseBranch}; reset the fork branch to upstream first`,
    );
  }

  // 4. Read the base commit and its tree from the synced fork branch.
  const baseRef = (
    await githubRequest(request, "GET", `/repos/${forkRepo}/git/ref/heads/${baseBranch}`, { token })
  ).json;
  const baseCommitSha = baseRef?.object?.sha;
  if (!baseCommitSha) {
    throw new Error(`Could not read ${forkRepo}:${baseBranch} commit SHA`);
  }
  const baseCommit = (
    await githubRequest(request, "GET", `/repos/${forkRepo}/git/commits/${baseCommitSha}`, { token })
  ).json;
  const baseTreeSha = baseCommit?.tree?.sha;
  if (!baseTreeSha) {
    throw new Error(`Could not read base tree SHA for commit ${baseCommitSha}`);
  }

  // 5. Create blobs, a tree, and a single commit containing only the 4 manifest files.
  const treeItems = [];
  for (const [path, content] of entries) {
    const blob = (
      await githubRequest(request, "POST", `/repos/${forkRepo}/git/blobs`, {
        token,
        body: { content, encoding: "utf-8" },
      })
    ).json;
    treeItems.push({ path, mode: "100644", type: "blob", sha: blob.sha });
  }
  const newTree = (
    await githubRequest(request, "POST", `/repos/${forkRepo}/git/trees`, {
      token,
      body: { base_tree: baseTreeSha, tree: treeItems },
    })
  ).json;
  const title = `New version: ${WINGET_ID} version ${version}`;
  const commit = (
    await githubRequest(request, "POST", `/repos/${forkRepo}/git/commits`, {
      token,
      body: { message: title, tree: newTree.sha, parents: [baseCommitSha] },
    })
  ).json;

  // 6. Create or force-update the submission branch on the fork.
  const branch = wingetBranchName(version);
  const existingRef = await githubRequest(
    request,
    "GET",
    `/repos/${forkRepo}/git/ref/heads/${branch}`,
    { token, okStatuses: [404] },
  );
  if (existingRef.status === 200) {
    await githubRequest(request, "PATCH", `/repos/${forkRepo}/git/refs/heads/${branch}`, {
      token,
      body: { sha: commit.sha, force: true },
    });
  } else {
    await githubRequest(request, "POST", `/repos/${forkRepo}/git/refs`, {
      token,
      body: { ref: `refs/heads/${branch}`, sha: commit.sha },
    });
  }

  // 7. Reuse an existing open PR for this branch, or open a new one.
  const openPrs = (
    await githubRequest(
      request,
      "GET",
      `/repos/${upstreamRepo}/pulls?state=open&head=${encodeURIComponent(`${owner}:${branch}`)}`,
      { token },
    )
  ).json;
  if (Array.isArray(openPrs) && openPrs.length > 0) {
    return {
      status: "updated-pr",
      branch,
      commitSha: commit.sha,
      prNumber: openPrs[0].number,
      prUrl: openPrs[0].html_url,
    };
  }

  const created = (
    await githubRequest(request, "POST", `/repos/${upstreamRepo}/pulls`, {
      token,
      body: {
        title,
        head: `${owner}:${branch}`,
        base: baseBranch,
        body: buildWingetPrBody(version),
        maintainer_can_modify: true,
      },
    })
  ).json;
  return {
    status: "created-pr",
    branch,
    commitSha: commit.sha,
    prNumber: created.number,
    prUrl: created.html_url,
  };
}
