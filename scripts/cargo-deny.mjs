// Checks the Rust dependencies of the Windows builds (deny.toml) against the
// RustSec advisories, with the cargo-deny its project publishes, held to a
// pinned digest (scripts/lib/cargo-deny.mjs). Runs on x64 Linux and Windows.
//
//   node scripts/cargo-deny.mjs
import { spawnSync } from "node:child_process";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { ARGS, download, programFor } from "./lib/cargo-deny.mjs";
import { t } from "./lib/console-language.mjs";

const program = programFor(process.platform, process.arch);
if (!program) {
  console.error(t("仅用于 x64 Linux 与 x64 Windows", "for x64 Linux and x64 Windows only"));
  process.exit(1);
}
const root = resolve(import.meta.dirname, "..");
const folder = mkdtempSync(join(tmpdir(), "cargo-deny-"));
try {
  writeFileSync(join(folder, "cargo-deny.tar.gz"), await download(program));
  const run = (file, args, cwd) => {
    const result = spawnSync(file, args, { cwd, stdio: "inherit" });
    if (result.error) throw result.error;
    return result.status ?? 1;
  };
  process.exitCode = run("tar", ["-xzf", "cargo-deny.tar.gz"], folder) || run(join(folder, program.folder, program.file), ARGS, root);
} catch (error) {
  console.error(error.message);
  process.exitCode = 1;
} finally {
  rmSync(folder, { recursive: true, force: true });
}
