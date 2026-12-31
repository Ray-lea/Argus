// The cargo-audit build the workflows run (scripts/cargo-audit.mjs). Building
// it from source takes some five minutes whenever no cache holds it. The
// digest fixes the file: a replaced download fails the audit.
import { createHash } from "node:crypto";
import { setTimeout as delay } from "node:timers/promises";
import { t } from "./console-language.mjs";

// To upgrade, change both. GitHub lists the digest of each file:
//   gh api repos/rustsec/rustsec/releases/tags/cargo-audit%2Fv0.23.0 --jq '.assets[] | [.name, .digest]'
export const VERSION = "0.23.0";
export const SHA256 = "b77993532b253fcbf550996d7716465ec3d734d4e74e7f87bfb65a19add0fb59";

/** The archive's folder, which is also its name without the extension. */
export const FOLDER = `cargo-audit-x86_64-unknown-linux-gnu-v${VERSION}`;
export const URL = `https://github.com/rustsec/rustsec/releases/download/cargo-audit%2Fv${VERSION}/${FOLDER}.tgz`;

/** Downloads the archive, trying again after a failed request, and returns its bytes once their digest matches. */
export async function download({ fetchImpl = fetch, sha256 = SHA256, attempts = 3, pause = 2000 } = {}) {
  let failure;
  for (let attempt = 1; attempt <= attempts; attempt++) {
    if (attempt > 1) await delay(pause * (attempt - 1));
    let bytes;
    try {
      const response = await fetchImpl(URL);
      if (!response.ok) throw new Error(`HTTP ${response.status}`);
      bytes = Buffer.from(await response.arrayBuffer());
    } catch (error) {
      failure = error;
      continue;
    }
    const actual = createHash("sha256").update(bytes).digest("hex");
    // Not tried again: another file under this name needs a look, not a retry.
    if (actual !== sha256) throw new Error(t(`${URL} 的 SHA-256 是 ${actual}，应为 ${sha256}`, `${URL} has SHA-256 ${actual}, expected ${sha256}`));
    return bytes;
  }
  throw new Error(t(`无法下载 ${URL}：${failure.message}`, `${URL} could not be downloaded: ${failure.message}`));
}
