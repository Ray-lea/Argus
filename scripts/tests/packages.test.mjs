import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdir, mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { basename, dirname, join, resolve } from "node:path";
import test from "node:test";
import {
  expectedAssetNames,
  formatReleaseNotes,
  isStableVersion,
  MINIMUM_OS_VERSION,
  onlyWingetSchemaWarnings,
  PACKAGE_ORIGIN,
  PACKAGE_REPO,
  parseChecksums,
  readReleaseNotesFromRepo,
  releaseAssetsFromChecksums,
  renderScoopManifest,
  renderWingetManifests,
  submitWingetManifests,
  WINGET_DEFAULT_LOCALE,
  WINGET_ID,
  WINGET_MAX_RELEASE_NOTES,
  WINGET_SCHEMA,
  wingetManifestDir,
  yamlScalar,
} from "../lib/packages.mjs";
import { filenames as websiteFilenames } from "../../website/scripts/release.mjs";

const repoRoot = resolve(import.meta.dirname, "../..");
const sha = (ch) => ch.repeat(64);

function sampleChecksums(version = "0.8.0") {
  const names = expectedAssetNames(version);
  return [
    `${sha("1")}  ${names.installerX64}`,
    `${sha("2")}  ${names.installerArm64}`,
    `${sha("3")}  ${names.portableX64}`,
    `${sha("4")}  ${names.portableArm64}`,
  ].join("\n");
}

function sampleWingetFiles(version = "0.8.0") {
  const assets = releaseAssetsFromChecksums(version, sampleChecksums(version));
  return renderWingetManifests({
    version,
    releaseDate: "2026-12-07",
    metadata: {
      productName: "Argus",
      publisher: "Argus contributors",
      copyright: "© 2026 Argus contributors",
    },
    installers: {
      x64: { url: assets.installer.upstream, sha256: assets.installer.sha256 },
      arm64: { url: assets.installerArm64.upstream, sha256: assets.installerArm64.sha256 },
    },
    releaseNotes: {
      "en-US": "### Features\n\n- **Per-GPU history**: Added [history](https://argustask.com/docs/) support with `argus.exe`.",
      "zh-CN": "### 新功能\n\n- **分显卡历史**：支持在[文档](https://argustask.com/docs/)中查看 `argus.exe` 记录。",
    },
  });
}

test("WinGet manifests render complete multi-file metadata with en-US defaultLocale and dual arch", () => {
  const files = sampleWingetFiles("0.8.0");
  const dir = wingetManifestDir("0.8.0");
  assert.equal(dir, "manifests/r/Ray-lea/Argus/0.8.0");
  assert.deepEqual(Object.keys(files).sort(), [
    `${dir}/${WINGET_ID}.installer.yaml`,
    `${dir}/${WINGET_ID}.locale.en-US.yaml`,
    `${dir}/${WINGET_ID}.locale.zh-CN.yaml`,
    `${dir}/${WINGET_ID}.yaml`,
  ]);

  for (const [suffix, type] of [
    ["", "version"],
    [".installer", "installer"],
    [".locale.en-US", "defaultLocale"],
    [".locale.zh-CN", "locale"],
  ]) {
    const lines = files[`${dir}/${WINGET_ID}${suffix}.yaml`].split("\n");
    assert.equal(lines[0], `# yaml-language-server: $schema=https://aka.ms/winget-manifest.${type}.${WINGET_SCHEMA}.schema.json`);
    assert.ok(lines.includes(`ManifestType: ${type}`));
    assert.ok(lines.includes(`ManifestVersion: ${WINGET_SCHEMA}`));
  }

  const versionYaml = files[`${dir}/${WINGET_ID}.yaml`];
  assert.match(versionYaml, new RegExp(`^DefaultLocale: ${WINGET_DEFAULT_LOCALE}$`, "m"));
  assert.match(versionYaml, /^PackageVersion: 0\.8\.0$/m);

  const installerYaml = files[`${dir}/${WINGET_ID}.installer.yaml`];
  assert.match(installerYaml, new RegExp(`^MinimumOSVersion: ${MINIMUM_OS_VERSION}$`, "m"));
  assert.match(installerYaml, /^InstallerType: nullsoft$/m);
  assert.match(installerYaml, /^Scope: machine$/m);
  assert.match(installerYaml, /^  Silent: \/S$/m);
  assert.match(installerYaml, /^  SilentWithProgress: \/S$/m);
  assert.match(installerYaml, /^UpgradeBehavior: install$/m);
  assert.match(installerYaml, /^ProductCode: Argus$/m);
  assert.match(installerYaml, /^ReleaseDate: 2026-12-07$/m);
  assert.match(installerYaml, /^ElevationRequirement: elevationRequired$/m);
  assert.match(installerYaml, /^  DefaultInstallLocation: '%ProgramFiles%\\Argus'$/m);
  assert.match(installerYaml, /Architecture: x64\n  InstallerUrl: https:\/\/github\.com\/Ray-lea\/Argus\/releases\/download\/v0\.8\.0\/Argus_0\.8\.0_x64-setup\.exe\n  InstallerSha256: 1{64}/);
  assert.match(installerYaml, /Architecture: arm64\n  InstallerUrl: https:\/\/github\.com\/Ray-lea\/Argus\/releases\/download\/v0\.8\.0\/Argus_0\.8\.0_arm64-setup\.exe\n  InstallerSha256: 2{64}/);

  const enYaml = files[`${dir}/${WINGET_ID}.locale.en-US.yaml`];
  assert.match(enYaml, /^ManifestType: defaultLocale$/m);
  assert.match(enYaml, /^PackageLocale: en-US$/m);
  assert.match(enYaml, /^PackageUrl: https:\/\/argustask\.com\/en\/$/m);
  assert.match(enYaml, /^PrivacyUrl: https:\/\/argustask\.com\/en\/privacy\/$/m);
  assert.match(enYaml, /^License: AGPL-3\.0-or-later$/m);
  assert.match(enYaml, /^LicenseUrl: https:\/\/github\.com\/Ray-lea\/Argus\/blob\/v0\.8\.0\/LICENSE$/m);
  assert.match(enYaml, /GPUI Kit/);
  assert.match(enYaml, /15 interface languages/);
  assert.match(enYaml, /^  DocumentUrl: https:\/\/argustask\.com\/en\/docs\/$/m);
  assert.doesNotMatch(enYaml, /Tauri|SolidJS/);
  assert.match(enYaml, /  - Per-GPU history: Added history support with argus\.exe\./);

  const zhYaml = files[`${dir}/${WINGET_ID}.locale.zh-CN.yaml`];
  assert.match(zhYaml, /^ManifestType: locale$/m);
  assert.match(zhYaml, /^PackageLocale: zh-CN$/m);
  assert.match(zhYaml, /^PackageUrl: https:\/\/argustask\.com\/$/m);
  assert.match(zhYaml, /^PrivacyUrl: https:\/\/argustask\.com\/privacy\/$/m);
  assert.match(zhYaml, /GPUI Kit/);
  assert.match(zhYaml, /15 种界面语言/);
  assert.match(zhYaml, /^  DocumentUrl: https:\/\/argustask\.com\/docs\/$/m);
  assert.match(zhYaml, /  - 分显卡历史：支持在文档中查看 argus\.exe 记录。/);
});

test("prereleases and invalid hashes/URLs are rejected by package manifest renderers", () => {
  assert.equal(isStableVersion("0.8.0"), true);
  assert.equal(isStableVersion("0.9.0-beta.1"), false);
  assert.throws(() => expectedAssetNames("0.9.0-beta.1"), /stable SemVer/);
  assert.throws(
    () =>
      renderWingetManifests({
        version: "0.9.0-beta.1",
        installers: {
          x64: { url: "https://example.com/a.exe", sha256: sha("a") },
          arm64: { url: "https://example.com/b.exe", sha256: sha("b") },
        },
      }),
    /stable SemVer/,
  );
  assert.throws(
    () =>
      renderWingetManifests({
        version: "0.8.0",
        installers: {
          x64: { url: "http://example.com/a.exe", sha256: sha("a") },
          arm64: { url: "https://example.com/b.exe", sha256: sha("b") },
        },
      }),
    /HTTPS/,
  );
  assert.throws(
    () =>
      renderScoopManifest({
        version: "0.8.0",
        portable: {
          x64: { url: "https://example.com/a.exe", sha256: "not-hex" },
          arm64: { url: "https://example.com/b.exe", sha256: sha("b") },
        },
      }),
    /Invalid SHA-256/,
  );
});

test("Scoop manifest follows ScoopInstaller/Extras formatting, field order, and SHA256SUMS autoupdate", () => {
  const assets = releaseAssetsFromChecksums("0.8.0", sampleChecksums("0.8.0"));
  const text = renderScoopManifest({
    version: "0.8.0",
    portable: {
      x64: { url: assets.portable.upstream, sha256: assets.portable.sha256 },
      arm64: { url: assets.portableArm64.upstream, sha256: assets.portableArm64.sha256 },
    },
  });

  // Scoop requires 4-space indentation and trailing newline.
  assert(text.endsWith("\n"));
  assert(text.includes('\n    "version": "0.8.0",'));
  const parsed = JSON.parse(text);
  assert.deepEqual(Object.keys(parsed), [
    "version",
    "description",
    "homepage",
    "license",
    "notes",
    "architecture",
    "shortcuts",
    "checkver",
    "autoupdate",
  ]);
  assert.equal(parsed.homepage, PACKAGE_ORIGIN);
  assert.equal(parsed.license, "AGPL-3.0-or-later");
  assert.deepEqual(parsed.checkver, { github: PACKAGE_REPO });
  assert.equal(parsed.architecture["64bit"].url, `${PACKAGE_REPO}/releases/download/v0.8.0/Argus_0.8.0_x64.exe#/argus.exe`);
  assert.equal(parsed.architecture.arm64.url, `${PACKAGE_REPO}/releases/download/v0.8.0/Argus_0.8.0_arm64.exe#/argus.exe`);
  assert.equal(parsed.architecture["64bit"].hash, sha("3"));
  assert.equal(parsed.architecture.arm64.hash, sha("4"));
  assert.deepEqual(parsed.autoupdate, {
    architecture: {
      "64bit": {
        url: `${PACKAGE_REPO}/releases/download/v$version/Argus_$version_x64.exe#/argus.exe`,
      },
      arm64: {
        url: `${PACKAGE_REPO}/releases/download/v$version/Argus_$version_arm64.exe#/argus.exe`,
      },
    },
    hash: {
      url: "$baseurl/SHA256SUMS.txt",
    },
  });
  assert(Array.isArray(parsed.notes) && parsed.notes.length >= 2);
});

test("release workflow, website release helper, and Scoop/WinGet contracts agree on asset names and SHA256SUMS.txt", async () => {
  const names = expectedAssetNames("1.2.3");
  const web = websiteFilenames("1.2.3", true);
  assert.equal(names.installerX64, web.installer);
  assert.equal(names.installerArm64, web.installerArm64);
  assert.equal(names.portableX64, web.portable);
  assert.equal(names.portableArm64, web.portableArm64);

  const releaseWorkflow = await readFile(join(repoRoot, ".github/workflows/release.yml"), "utf8");
  assert.match(releaseWorkflow, /Argus_\$\{VERSION\}_\$\{\{ matrix\.arch \}\}-setup\.exe/);
  assert.match(releaseWorkflow, /Argus_\$\{VERSION\}_\$\{\{ matrix\.arch \}\}\.exe/);
  assert.match(releaseWorkflow, /sha256sum -- \* > SHA256SUMS\.txt/);

  // Verify Scoop's default $basename matching works against our SHA256SUMS.txt format.
  const checksumText = sampleChecksums("1.2.3");
  const parsed = parseChecksums(checksumText);
  assert.equal(parsed.get("Argus_1.2.3_x64.exe"), sha("3"));
  assert.equal(parsed.get("Argus_1.2.3_arm64.exe"), sha("4"));
  for (const name of [names.portableX64, names.portableArm64]) {
    const escaped = name.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
    const scoopRegex = new RegExp(`([a-fA-F0-9]{64})[ \\t]+.*${escaped}(?:\\s|$)`);
    assert.match(checksumText, scoopRegex);
  }
});

test("formatReleaseNotes cleans Markdown and bounds length to WinGet limit", () => {
  const longText = `${"- Item with **bold**, `code`, and [link](https://example.com).\n".repeat(400)}`;
  const formatted = formatReleaseNotes(longText);
  assert(formatted.length <= WINGET_MAX_RELEASE_NOTES);
  assert(formatted.endsWith("\n..."));
  assert(!formatted.includes("**"));
  assert(!formatted.includes("`"));
  assert(!formatted.includes("https://example.com"));

  assert.equal(yamlScalar("Argus"), "Argus");
  assert.equal(yamlScalar("true"), "'true'");
  assert.equal(yamlScalar("a: b"), "'a: b'");
  assert.equal(yamlScalar("%ProgramFiles%\\Argus"), "'%ProgramFiles%\\Argus'");
});

test("submitWingetManifests creates a PR via Git Data API, updates existing PRs, and is idempotent when already published", async () => {
  const files = sampleWingetFiles("0.8.0");
  const jsonResponse = (data, status = 200) =>
    new Response(JSON.stringify(data), { status, headers: { "content-type": "application/json" } });

  // Dry run makes zero requests.
  const dry = await submitWingetManifests({
    version: "0.8.0",
    files,
    dryRun: true,
    request: async () => assert.fail("dry-run must not make network requests"),
  });
  assert.equal(dry.status, "dry-run");
  assert.equal(dry.files.length, 4);

  // Already published upstream returns immediately without mutating the fork.
  const published = await submitWingetManifests({
    version: "0.8.0",
    files,
    token: "test-token",
    request: async (url, init) => {
      assert.equal(init.method, "GET");
      assert(url.endsWith("/repos/microsoft/winget-pkgs/contents/manifests/r/Ray-lea/Argus/0.8.0"));
      return jsonResponse([{ name: "Ray-lea.Argus.yaml" }], 200);
    },
  });
  assert.equal(published.status, "already-published");

  // Full PR creation flow.
  const calls = [];
  let blobCount = 0;
  const mockApi = ({ existingPr = null, existingBranch = false, forkExists = true, mergeStatus = 200 } = {}) =>
    async (url, init) => {
      const path = url.replace("https://api.github.com", "");
      calls.push(`${init.method} ${path}`);
      if (init.method === "GET" && path === "/repos/microsoft/winget-pkgs/contents/manifests/r/Ray-lea/Argus/0.8.0")
        return jsonResponse({ message: "Not Found" }, 404);
      if (init.method === "GET" && path === "/user") return jsonResponse({ login: "argus-bot" });
      if (init.method === "GET" && path === "/repos/microsoft/winget-pkgs") return jsonResponse({ default_branch: "master" });
      if (init.method === "GET" && path === "/repos/argus-bot/winget-pkgs")
        return forkExists ? jsonResponse({ full_name: "argus-bot/winget-pkgs" }) : jsonResponse({ message: "Not Found" }, 404);
      if (init.method === "POST" && path === "/repos/argus-bot/winget-pkgs/merge-upstream")
        return jsonResponse({ message: mergeStatus === 200 ? "Merged" : "Conflict" }, mergeStatus);
      if (init.method === "GET" && path === "/repos/argus-bot/winget-pkgs/git/ref/heads/master")
        return jsonResponse({ object: { sha: "base-commit-sha" } });
      if (init.method === "GET" && path === "/repos/argus-bot/winget-pkgs/git/commits/base-commit-sha")
        return jsonResponse({ tree: { sha: "base-tree-sha" } });
      if (init.method === "POST" && path === "/repos/argus-bot/winget-pkgs/git/blobs")
        return jsonResponse({ sha: `blob-${++blobCount}` }, 201);
      if (init.method === "POST" && path === "/repos/argus-bot/winget-pkgs/git/trees") {
        const body = JSON.parse(init.body);
        assert.equal(body.base_tree, "base-tree-sha");
        assert.equal(body.tree.length, 4);
        return jsonResponse({ sha: "new-tree-sha" }, 201);
      }
      if (init.method === "POST" && path === "/repos/argus-bot/winget-pkgs/git/commits") {
        const body = JSON.parse(init.body);
        assert.equal(body.message, "New version: Ray-lea.Argus version 0.8.0");
        assert.deepEqual(body.parents, ["base-commit-sha"]);
        return jsonResponse({ sha: "new-commit-sha" }, 201);
      }
      if (init.method === "GET" && path === "/repos/argus-bot/winget-pkgs/git/ref/heads/ray-lea-argus-0.8.0")
        return existingBranch ? jsonResponse({ object: { sha: "old-sha" } }) : jsonResponse({ message: "Not Found" }, 404);
      if (init.method === "POST" && path === "/repos/argus-bot/winget-pkgs/git/refs")
        return jsonResponse({ ref: "refs/heads/ray-lea-argus-0.8.0" }, 201);
      if (init.method === "PATCH" && path === "/repos/argus-bot/winget-pkgs/git/refs/heads/ray-lea-argus-0.8.0")
        return jsonResponse({ ref: "refs/heads/ray-lea-argus-0.8.0" });
      if (init.method === "GET" && path.startsWith("/repos/microsoft/winget-pkgs/pulls?"))
        return jsonResponse(existingPr ? [existingPr] : []);
      if (init.method === "POST" && path === "/repos/microsoft/winget-pkgs/pulls") {
        const body = JSON.parse(init.body);
        assert.equal(body.head, "argus-bot:ray-lea-argus-0.8.0");
        assert.equal(body.base, "master");
        return jsonResponse({ number: 500001, html_url: "https://github.com/microsoft/winget-pkgs/pull/500001" }, 201);
      }
      assert.fail(`Unexpected request: ${init.method} ${path}`);
    };

  const created = await submitWingetManifests({
    version: "0.8.0",
    files,
    token: "test-token",
    request: mockApi(),
  });
  assert.equal(created.status, "created-pr");
  assert.equal(created.prNumber, 500001);
  assert.equal(blobCount, 4);
  assert(calls.includes("POST /repos/argus-bot/winget-pkgs/git/refs"));

  // Existing open PR updates the branch in place without opening a duplicate PR.
  const updated = await submitWingetManifests({
    version: "0.8.0",
    files,
    token: "test-token",
    request: mockApi({
      existingBranch: true,
      existingPr: { number: 500001, html_url: "https://github.com/microsoft/winget-pkgs/pull/500001" },
    }),
  });
  assert.equal(updated.status, "updated-pr");
  assert.equal(updated.prNumber, 500001);

  // Missing fork and diverged fork fail with clear guidance.
  await assert.rejects(
    submitWingetManifests({ version: "0.8.0", files, token: "test-token", request: mockApi({ forkExists: false }) }),
    /does not exist/,
  );
  await assert.rejects(
    submitWingetManifests({ version: "0.8.0", files, token: "test-token", request: mockApi({ mergeStatus: 409 }) }),
    /diverged/,
  );
});

test("only the four verified WinGet schema header warnings are compatible", () => {
  const files = sampleWingetFiles();
  const dir = wingetManifestDir("0.8.0");
  const read = (name) => files[`${dir}/${name}`];
  const warnings = Object.entries(files).map(([path, body]) =>
    `Manifest Warning: The schema header URL does not match the expected pattern. Value: ${body.split("\n")[0]} Line: 1, Column: 25 File: ${basename(path)}`,
  );
  const result = {
    status: 0x8a150028,
    stdout: ["Manifest validation succeeded with warnings.", ...warnings].join("\r\n"),
    stderr: "",
  };
  assert.equal(onlyWingetSchemaWarnings(result, read), true);
  for (const changed of [
    { status: 1 },
    { stderr: "Manifest Warning: An unknown field was found." },
    { stdout: result.stdout.replace(warnings[0], warnings[1]) },
    { stdout: result.stdout.replace(WINGET_SCHEMA, "1.12.0") },
    { stdout: result.stdout.replace(warnings[0], "") },
  ]) {
    assert.equal(onlyWingetSchemaWarnings({ ...result, ...changed }, read), false);
  }
  for (const field of ["$schema=", "ManifestType:", "ManifestVersion:"]) {
    assert.equal(onlyWingetSchemaWarnings(result, (name) => read(name).replace(field, "invalid")), false);
  }
});

test("generated WinGet manifests for the current repo changelog pass local winget validate when available", async (t) => {
  if (process.platform !== "win32") {
    t.skip("winget CLI is Windows-only");
    return;
  }
  // One that does not answer counts as not available.
  const probe = spawnSync("winget", ["--version"], { encoding: "utf8", windowsHide: true, timeout: 30_000 });
  if (probe.error || probe.status !== 0) {
    t.skip("winget CLI is not available in this environment");
    return;
  }

  const app = JSON.parse(await readFile(join(repoRoot, "resources/app.json"), "utf8"));
  if (!isStableVersion(app.version)) {
    t.skip(`Current workspace version ${app.version} is a prerelease`);
    return;
  }
  const { notes, date } = readReleaseNotesFromRepo(repoRoot, app.version);
  const assets = releaseAssetsFromChecksums(app.version, sampleChecksums(app.version));
  const files = renderWingetManifests({
    version: app.version,
    releaseDate: date,
    metadata: app,
    installers: {
      x64: { url: assets.installer.upstream, sha256: assets.installer.sha256 },
      arm64: { url: assets.installerArm64.upstream, sha256: assets.installerArm64.sha256 },
    },
    releaseNotes: notes,
  });

  const scratch = resolve(await mkdtemp(join(tmpdir(), "argus-winget-validate-")));
  t.after(async () => {
    assert.equal(dirname(scratch), resolve(tmpdir()));
    assert(basename(scratch).startsWith("argus-winget-validate-"));
    await rm(scratch, { recursive: true, force: true });
  });
  for (const [relPath, content] of Object.entries(files)) {
    const full = join(scratch, relPath);
    await mkdir(dirname(full), { recursive: true });
    await writeFile(full, content, "utf8");
  }

  const manifestDir = join(scratch, wingetManifestDir(app.version));
  const result = spawnSync(process.execPath, [join(repoRoot, "scripts/packages.mjs"), "validate", manifestDir], {
    encoding: "utf8",
    windowsHide: true,
  });
  if (result.stderr) t.diagnostic(result.stderr.trim());
  assert.equal(result.status, 0, `winget validate failed:\n${result.stdout}\n${result.stderr}`);
});
