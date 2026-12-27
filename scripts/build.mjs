// Build the native host after its embedded task manager helpers.
//
//   node scripts/build.mjs [--arch x64|arm64] [--installer | --bundle-only] [--skip-helpers]
//   node scripts/build.mjs [--arch x64|arm64] --quick   target/[<triple>/]quick/argus.exe
//   node scripts/build.mjs [--arch x64|arm64] --helpers-only | --probe   only the helpers, or the window probe
import { spawnSync } from "node:child_process";
import { resolve } from "node:path";
import { parseArchFlag, resolveWindowsTarget } from "./lib/windows-target.mjs";
const root = resolve(import.meta.dirname, "..");
const { arch: requestedArch, rest } = parseArchFlag(process.argv.slice(2));
const target = resolveWindowsTarget(requestedArch);
const args = new Set(rest);
// What is published stays linked by link.exe: .cargo/config.toml names another
// linker for development builds and tests, and Cargo cannot tell them apart.
const env = { ...process.env, CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_LINKER: "link.exe" };
const run = (program, argv) => {
  const result = spawnSync(program, argv, { cwd: root, env, stdio: "inherit", windowsHide: true });
  if (result.error) throw result.error;
  if (result.status !== 0) process.exit(result.status ?? 1);
};
const quick = args.has("--quick");
if (quick && (args.has("--installer") || args.has("--bundle-only"))) throw new Error("a quick build is not packaged");
const profile = quick ? ["--profile", "quick"] : ["--release"];
const targetArgs = target.cross ? ["--target", target.rustTarget] : [];
const helpersOnly = args.has("--helpers-only");
const probeOnly = args.has("--probe");
if ((helpersOnly || probeOnly) && args.size > 1) throw new Error("--helpers-only and --probe go with no other option but --arch");
if (probeOnly) run("cargo", ["build", "--locked", ...targetArgs, ...profile, "-p", "argus-window-probe", "--features", "capture"]);
else if (!args.has("--bundle-only")) {
  if (!args.has("--skip-helpers")) run("cargo", ["build", "--locked", ...targetArgs, ...profile, "-p", "argus-service", "--bins"]);
  if (!helpersOnly) run("cargo", ["build", "--locked", ...targetArgs, ...profile, "-p", "argus", "--bin", "argus"]);
}
if (args.has("--installer") || args.has("--bundle-only"))
  run(process.execPath, ["scripts/bundle.mjs", "--arch", target.arch]);
