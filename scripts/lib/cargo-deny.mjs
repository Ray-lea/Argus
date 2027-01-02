// The cargo-deny builds the audit runs (scripts/cargo-deny.mjs). Building it
// from source takes minutes whenever no cache holds it. The digests fix the
// files: a replaced download fails the audit.
import { createHash } from "node:crypto";
import { setTimeout as delay } from "node:timers/promises";
import { t } from "./console-language.mjs";

// To upgrade, change the version and both digests. GitHub lists the digest of each file:
//   gh api repos/EmbarkStudios/cargo-deny/releases/tags/0.22.3 --jq '.assets[] | [.name, .digest]'
export const VERSION = "0.22.3";
const BUILDS = {
  "linux-x64": { triple: "x86_64-unknown-linux-musl", file: "cargo-deny", sha256: "f035cdae94653ba549241b4ef9e442b35649e9f7f5c1ee462381571763a9ff8c" },
  "win32-x64": { triple: "x86_64-pc-windows-msvc", file: "cargo-deny.exe", sha256: "244ce1116e926a0c16dec32fffcaac92f6580c14768c8609c3be6861291d724c" },
};

/**
 * A vulnerability fails the audit. An unmaintained or unsound dependency is a
 * warning: the configuration only chooses which crates are looked at, and the
 * level is an argument.
 */
export const ARGS = ["--locked", "check", "--warn", "unmaintained", "--warn", "unsound", "advisories"];

/** The build for a system: its address, its digest, and the archive's folder and program. Undefined where there is none. */
export function programFor(platform, arch) {
  const build = BUILDS[`${platform}-${arch}`];
  if (!build) return undefined;
  const folder = `cargo-deny-${VERSION}-${build.triple}`;
  return { folder, file: build.file, sha256: build.sha256, url: `https://github.com/EmbarkStudios/cargo-deny/releases/download/${VERSION}/${folder}.tar.gz` };
}

/** Downloads the archive, trying again after a failed request, and returns its bytes once their digest matches. */
export async function download({ url, sha256 }, { fetchImpl = fetch, attempts = 3, pause = 2000 } = {}) {
  let failure;
  for (let attempt = 1; attempt <= attempts; attempt++) {
    if (attempt > 1) await delay(pause * (attempt - 1));
    let bytes;
    try {
      const response = await fetchImpl(url);
      if (!response.ok) throw new Error(`HTTP ${response.status}`);
      bytes = Buffer.from(await response.arrayBuffer());
    } catch (error) {
      failure = error;
      continue;
    }
    const actual = createHash("sha256").update(bytes).digest("hex");
    // Not tried again: another file under this name needs a look, not a retry.
    if (actual !== sha256) throw new Error(t(`${url} 的 SHA-256 是 ${actual}，应为 ${sha256}`, `${url} has SHA-256 ${actual}, expected ${sha256}`));
    return bytes;
  }
  throw new Error(t(`无法下载 ${url}：${failure.message}`, `${url} could not be downloaded: ${failure.message}`));
}
