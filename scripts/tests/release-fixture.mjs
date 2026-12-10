// A disposable copy of scripts/release.mjs with its own resources/app.json and
// minisign key, never a release key: script tests sign and check update files
// the way the release workflow does.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { generateKeyPairSync, sign } from "node:crypto";
import { copyFile, mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { basename, dirname, join, resolve } from "node:path";

const repository = resolve(import.meta.dirname, "../..");

export async function releaseFixture(t) {
  const root = resolve(await mkdtemp(join(tmpdir(), "argus-release-pq-")));
  t.after(async () => {
    assert.equal(dirname(root), resolve(tmpdir()));
    assert(basename(root).startsWith("argus-release-pq-"));
    await rm(root, { recursive: true, force: true });
  });
  for (const dir of ["scripts/lib", "resources", "changelog"]) await mkdir(join(root, dir), { recursive: true });
  for (const file of [
    "scripts/release.mjs",
    "scripts/lib/release-notes.ts",
    "scripts/lib/release-downloads.md",
    "scripts/lib/console-language.mjs",
    "scripts/lib/update-signature.mjs",
    "resources/changelog.json",
  ])
    await copyFile(join(repository, file), join(root, file));
  await writeFile(join(root, "changelog/zh-CN.md"), "# 更新日志\n\n## 1.2.3 - 2026-11-10\n\n### 修复\n\n- 版本变更示例。\n");
  await writeFile(join(root, "changelog/en-US.md"), "# Changelog\n\n## 1.2.3 - 2026-11-10\n\n### Fixes\n\n- Example release change.\n");
  // A disposable minisign key, as in website-downloads.test.mjs.
  const { publicKey, privateKey } = generateKeyPairSync("ed25519");
  const prefix = Buffer.concat([Buffer.from("Ed"), Buffer.alloc(8, 7)]);
  const pubkey = Buffer.from(
    `untrusted comment: fixture\n${Buffer.concat([prefix, Buffer.from(publicKey.export({ format: "jwk" }).x, "base64url")]).toString("base64")}\n`,
  ).toString("base64");
  const minisign = (body, version) => {
    const signed = sign(null, body, privateKey);
    const comment = `timestamp:0\tversion:${version}`;
    const global = sign(null, Buffer.concat([signed, Buffer.from(comment)]), privateKey).toString("base64");
    return Buffer.from(`untrusted comment: fixture\n${Buffer.concat([prefix, signed]).toString("base64")}\ntrusted comment: ${comment}\n${global}\n`).toString("base64");
  };
  const configure = (updater) => writeFile(join(root, "resources/app.json"), JSON.stringify({ updater: { pubkey, ...updater } }));
  const run = (...args) =>
    execFileSync(process.execPath, [join(root, "scripts/release.mjs"), ...args], {
      cwd: root,
      encoding: "utf8",
      windowsHide: true,
      stdio: ["ignore", "pipe", "pipe"],
      env: { ...process.env, ARGUS_LOCALE: "en-US", GITHUB_REPOSITORY: "fixture/argus", GITHUB_SERVER_URL: "https://github.com" },
    });
  return { root, minisign, configure, run };
}
