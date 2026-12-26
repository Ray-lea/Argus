// Runs `cargo audit` on Cargo.lock for the workflows, with the program the
// RustSec project publishes, held to a pinned digest (scripts/lib/cargo-audit.mjs).
// x64 Linux only; elsewhere: cargo install cargo-audit --locked && cargo audit.
//
//   node scripts/cargo-audit.mjs
import { spawnSync } from "node:child_process";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { FOLDER, download } from "./lib/cargo-audit.mjs";
import { t } from "./lib/console-language.mjs";

if (process.platform !== "linux" || process.arch !== "x64") {
  console.error(t("仅用于 x64 Linux 运行器；在其他系统上运行 cargo install cargo-audit --locked 与 cargo audit", "for x64 Linux runners only; elsewhere run cargo install cargo-audit --locked and cargo audit"));
  process.exit(1);
}
const root = resolve(import.meta.dirname, "..");
const folder = mkdtempSync(join(tmpdir(), "cargo-audit-"));
try {
  writeFileSync(join(folder, "cargo-audit.tgz"), await download());
  const run = (program, args, cwd) => {
    const result = spawnSync(program, args, { cwd, stdio: "inherit" });
    if (result.error) throw result.error;
    return result.status ?? 1;
  };
  process.exitCode = run("tar", ["-xzf", "cargo-audit.tgz"], folder) || run(join(folder, FOLDER, "cargo-audit"), ["audit"], root);
} catch (error) {
  console.error(error.message);
  process.exitCode = 1;
} finally {
  rmSync(folder, { recursive: true, force: true });
}
