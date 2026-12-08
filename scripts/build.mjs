// Build the native host after its embedded task manager helpers and WSL daemon.
//
//   node scripts/build.mjs [--arch x64|arm64] [--installer | --bundle-only] [--skip-helpers]
//   node scripts/build.mjs [--arch x64|arm64] --quick   target/[<triple>/]quick/argus.exe
import { spawnSync } from "node:child_process";
import { existsSync, readFileSync } from "node:fs";
import { resolve } from "node:path";
import { t } from "./lib/console-language.mjs";
import { parseArchFlag, resolveWindowsTarget } from "./lib/windows-target.mjs";
const root = resolve(import.meta.dirname, "..");
const { arch: requestedArch, rest } = parseArchFlag(process.argv.slice(2));
const target = resolveWindowsTarget(requestedArch);
const args = new Set(rest);
const run = (program, argv, env = process.env) => {
  const result = spawnSync(program, argv, { cwd: root, stdio: "inherit", windowsHide: true, env });
  if (result.error) throw result.error;
  if (result.status !== 0) process.exit(result.status ?? 1);
};
const quick = args.has("--quick");
if (quick && (args.has("--installer") || args.has("--bundle-only"))) throw new Error("a quick build is not packaged");
const profile = quick ? ["--profile", "quick"] : ["--release"];
const targetArgs = target.cross ? ["--target", target.rustTarget] : [];

// argus-core embeds the Linux daemon it installs into WSL distros
// (crates/argus-core/build.rs). It is a static musl binary with no
// dependencies, linked by the toolchain's own rust-lld, so no Linux toolchain
// is needed on the Windows build machine.
function buildWslDaemon() {
  const triple = target.arch === "arm64" ? "aarch64-unknown-linux-musl" : "x86_64-unknown-linux-musl";
  const installed = spawnSync("rustup", ["target", "list", "--installed"], { cwd: root, encoding: "utf8", windowsHide: true });
  if (installed.error) throw installed.error;
  if (!installed.stdout.split(/\r?\n/).includes(triple)) {
    console.log(t(`安装 WSL 守护进程的编译目标 ${triple}`, `Installing the WSL daemon target ${triple}`));
    run("rustup", ["target", "add", triple]);
  }
  const key = triple.toUpperCase().replaceAll("-", "_");
  run(
    "cargo",
    [
      "build",
      "--locked",
      "--release",
      "--manifest-path",
      "crates/argus-wsl-daemon/Cargo.toml",
      "--target",
      triple,
      "--target-dir",
      "target/wsl-daemon",
    ],
    {
      ...process.env,
      [`CARGO_TARGET_${key}_LINKER`]: "rust-lld",
      [`CARGO_TARGET_${key}_RUSTFLAGS`]: "-C link-self-contained=yes",
      // The daemon reports the Argus version it shipped with; Argus compares it
      // with its own to tell whether an installed daemon needs updating.
      ARGUS_WSL_DAEMON_VERSION: JSON.parse(readFileSync(resolve(root, "package.json"), "utf8")).version,
    },
  );
  const binary = resolve(root, "target", "wsl-daemon", triple, "release", "argus-wsl-daemon");
  if (!existsSync(binary)) throw new Error(t(`未生成 WSL 守护进程：${binary}`, `The WSL daemon was not built: ${binary}`));
  return binary;
}

if (!args.has("--bundle-only")) {
  // --skip-helpers keeps the Windows helpers as they are (signed already).
  // The Linux daemon is not signed and is always built, so that the
  // application embeds it on that path too.
  if (!args.has("--skip-helpers"))
    run("cargo", ["build", "--locked", ...targetArgs, ...profile, "-p", "argus-service", "--bins"]);
  const env = { ...process.env, ARGUS_WSL_DAEMON_BIN: buildWslDaemon() };
  run("cargo", ["build", "--locked", ...targetArgs, ...profile, "-p", "argus", "--bin", "argus"], env);
}
if (args.has("--installer") || args.has("--bundle-only"))
  run(process.execPath, ["scripts/bundle.mjs", "--arch", target.arch]);
