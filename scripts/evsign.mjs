// Stages Argus-owned PE binaries, runs evsign CLI in isolated steps with
// output redaction, verifies payload byte integrity after each phase, and
// drives two-pass NSIS uninstaller embedding.
import { execFileSync, spawnSync } from "node:child_process";
import { chmodSync, copyFileSync, existsSync, mkdirSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { pathToFileURL } from "node:url";
import { findNsis } from "./bundle.mjs";
import {
  DEFAULT_CLI_URL,
  emitGitHubMasks,
  fetchCliBinary,
  peHeaders,
  resolveSignConfig,
  sha256Hex,
  signBatchWithRetry,
  verifySignedPayload,
} from "./lib/evsign.mjs";
import { parseArchFlag, resolveWindowsTarget, verifyPeArchitecture } from "./lib/windows-target.mjs";

const root = resolve(import.meta.dirname, "..");
const { arch: requestedArch, rest: cliArgs } = parseArchFlag(process.argv.slice(2));
const target = resolveWindowsTarget(requestedArch);
const stage = join(root, "target", "evsign", target.arch);
const sharedStage = join(root, "target", "evsign");
const cliBinaryPath = join(sharedStage, "bin", "evsign.exe");
const release = target.cross ? join(root, "target", target.rustTarget, "release") : join(root, "target", "release");
const helpers = ["argus-taskmgr-launcher.exe", "argus-taskmgr-recover.exe"];
const version = JSON.parse(readFileSync(join(root, "package.json"), "utf8")).version;
const installer = `Argus_${version}_${target.arch}-setup.exe`;

const bytes = (file) => readFileSync(file);
const directory = (name) => {
  const path = name ? join(stage, name) : stage;
  mkdirSync(path, { recursive: true });
  return path;
};
const copy = (from, to) => {
  mkdirSync(dirname(to), { recursive: true });
  copyFileSync(from, to);
};
const writeJson = (name, value) => writeFileSync(join(stage, name), `${JSON.stringify(value, null, 2)}\n`);
const readJson = (name) => JSON.parse(readFileSync(join(stage, name), "utf8"));

function verifyPhasePayloads(folder, names) {
  for (const name of names) {
    const original = join(stage, `${folder}-unsigned`, name);
    const signed = join(stage, `${folder}-signed`, name);
    if (!existsSync(signed)) throw new Error(`Missing signed output: ${name}`);
    verifySignedPayload(bytes(original), bytes(signed));
  }
}

function assertEmbeddedHelpers(mainBytes) {
  for (const name of helpers) {
    if (!mainBytes.includes(bytes(join(stage, "helpers-signed", name)))) {
      throw new Error(`The main executable does not embed the signed ${name}`);
    }
  }
}

function once(text, pattern, replacement) {
  const matches = text.match(new RegExp(pattern.source, `${pattern.flags.replace("g", "")}g`));
  if (matches?.length !== 1) throw new Error(`Unexpected NSIS template near ${pattern}`);
  return text.replace(pattern, () => replacement);
}

function runNsis(mode, output) {
  const rendered = join(release, "nsis", target.arch, "installer.nsi");
  let text = readFileSync(rendered, "utf8");
  if (!text.includes('!define UNINSTALLERSIGNCOMMAND ""')) throw new Error("Unexpected NSIS signing command");
  const command = `"${process.execPath}" "${join(root, "scripts", "evsign.mjs")}" --arch ${target.arch} uninstaller "%1"`;
  if (command.includes("'") || output.includes('"')) throw new Error("Unsupported build path quoting");
  text = once(text, /^!define OUTFILE ".*"$/m, `!define OUTFILE "${output.replaceAll("$", () => "$$")}"`);
  text = once(
    text,
    /; Uninstaller signing command/,
    `!uninstfinalize '${command.replaceAll("$", () => "$$")}' = 0\n\n; Uninstaller signing command`,
  );
  const script = join(dirname(rendered), "evsign-installer.nsi");
  writeFileSync(script, text.replaceAll("\r\n", "\n"));
  const compiler = findNsis();
  execFileSync(compiler, ["/V2", script], {
    cwd: dirname(rendered),
    windowsHide: true,
    stdio: "inherit",
    env: { ...process.env, ARGUS_EVSIGN_UNINSTALLER_MODE: mode },
  });
}

function uninstaller(file) {
  if (!file || !existsSync(file)) throw new Error("NSIS did not supply an uninstaller");
  const raw = bytes(file);
  peHeaders(raw);
  const original = join(directory("application-unsigned"), "uninstall.exe");
  const mode = process.env.ARGUS_EVSIGN_UNINSTALLER_MODE;
  if (mode === "capture") {
    writeFileSync(original, raw);
  } else if (mode === "apply") {
    if (!raw.equals(bytes(original))) throw new Error("NSIS regenerated a different uninstaller");
    const signed = join(stage, "application-signed", "uninstall.exe");
    verifySignedPayload(raw, bytes(signed));
    copyFileSync(signed, file);
    writeJson("uninstaller-applied.json", { sha256: sha256Hex(bytes(signed)) });
  } else {
    throw new Error("An NSIS uninstaller signing phase is required");
  }
}

async function installCli() {
  const url = String(process.env.EVSIGN_CLI_URL ?? "").trim() || DEFAULT_CLI_URL;
  const expectedSha256 = String(process.env.EVSIGN_CLI_SHA256 ?? "").trim();
  const { bytes: binary, sha256 } = await fetchCliBinary({ url, expectedSha256 });
  mkdirSync(dirname(cliBinaryPath), { recursive: true });
  writeFileSync(cliBinaryPath, binary);
  chmodSync(cliBinaryPath, 0o755);
  console.log(`Downloaded evsign CLI (${binary.length} bytes, SHA-256 ${sha256})`);
}

function prepareHelpers() {
  directory("");
  for (const name of helpers) {
    const file = join(release, name);
    const raw = bytes(file);
    verifyPeArchitecture(raw, target.arch);
    if (peHeaders(raw).certificateSize !== 0) throw new Error(`Expected unsigned ${name}`);
    copy(file, join(directory("helpers-unsigned"), name));
  }
}

function applyHelpers() {
  verifyPhasePayloads("helpers", helpers);
  for (const name of helpers) {
    copy(join(stage, "helpers-signed", name), join(release, name));
  }
}

function prepareApplication() {
  const mainPath = join(release, "argus.exe");
  const main = bytes(mainPath);
  verifyPeArchitecture(main, target.arch);
  assertEmbeddedHelpers(main);
  if (peHeaders(main).certificateSize !== 0) throw new Error("Expected an unsigned main executable");
  copy(mainPath, join(directory("application-unsigned"), "argus.exe"));
  runNsis("capture", join(stage, "staging-setup.exe"));
  if (!existsSync(join(stage, "application-unsigned", "uninstall.exe"))) {
    throw new Error("NSIS did not produce an uninstaller");
  }
}

function buildInstaller() {
  verifyPhasePayloads("application", ["argus.exe", "uninstall.exe"]);
  assertEmbeddedHelpers(bytes(join(stage, "application-signed", "argus.exe")));
  copy(join(stage, "application-signed", "argus.exe"), join(release, "argus.exe"));
  writeFileSync(join(stage, "uninstaller-applied.json"), "");
  runNsis("apply", join(directory("installer-unsigned"), installer));
  if (readJson("uninstaller-applied.json").sha256 !== sha256Hex(bytes(join(stage, "application-signed", "uninstall.exe")))) {
    throw new Error("The signed uninstaller was not embedded");
  }
  if (!bytes(join(release, "argus.exe")).equals(bytes(join(stage, "application-signed", "argus.exe")))) {
    throw new Error("Bundling changed the signed main executable");
  }
}

async function signPhase(phase) {
  const batches = {
    helpers,
    application: ["argus.exe", "uninstall.exe"],
    installer: [installer],
  };
  const names = batches[phase];
  if (!names) throw new Error(`Unknown signing phase: ${phase ?? "(missing)"}`);
  if (!existsSync(cliBinaryPath)) throw new Error("evsign CLI is not installed; run install-cli first");

  const config = resolveSignConfig(process.env);
  emitGitHubMasks(config.rawSecrets);

  const unsignedDir = join(stage, `${phase}-unsigned`);
  const signedDir = directory(`${phase}-signed`);
  for (const name of names) {
    const src = join(unsignedDir, name);
    if (!existsSync(src)) throw new Error(`Missing unsigned input: ${name}`);
    if (peHeaders(bytes(src)).certificateSize !== 0) throw new Error(`Input is already signed: ${name}`);
  }

  const targetFiles = names.map((name) => join(signedDir, name));
  const result = await signBatchWithRetry({
    files: targetFiles,
    config,
    prepareAttempt: () => {
      for (const name of names) {
        copy(join(unsignedDir, name), join(signedDir, name));
      }
    },
    invokeCli: (args) => {
      const proc = spawnSync(cliBinaryPath, args, {
        cwd: signedDir,
        encoding: "utf8",
        shell: false,
        windowsHide: true,
        timeout: 180_000,
        stdio: ["ignore", "pipe", "pipe"],
      });
      return {
        status: proc.status,
        stdout: proc.stdout ?? "",
        stderr: proc.stderr ?? "",
        error: proc.error ?? null,
      };
    },
    verifyAttempt: () => verifyPhasePayloads(phase, names),
  });
  console.log(`Signed ${phase} (${names.join(", ")}) via ${result.network} channel (attempt ${result.attempt})`);
}

function collect(mode) {
  verifyPhasePayloads("installer", [installer]);
  // Copy the signed installer back to Cargo's NSIS bundle output path so
  // downstream steps (such as update signing and smoke checks) read the
  // exact signed installer and signed main executable.
  const bundleOut = join(release, "bundle", "nsis", installer);
  copy(join(stage, "installer-signed", installer), bundleOut);
  if (!bytes(join(release, "argus.exe")).equals(bytes(join(stage, "application-signed", "argus.exe")))) {
    throw new Error("Main executable differs from signed application binary");
  }

  if (mode === "--verification-artifacts") {
    const out = directory("artifacts");
    const commit = process.env.GITHUB_SHA;
    if (!/^[a-f0-9]{40}$/.test(commit ?? "")) throw new Error("A complete GitHub commit ID is required");
    const prefix = `Argus_${version}_${commit.slice(0, 7)}_${target.arch}`;
    // Copy the single signed argus.exe directly to the portable name without
    // re-signing so it remains byte-for-byte identical to the installed image.
    copy(join(stage, "application-signed", "argus.exe"), join(out, `${prefix}.exe`));
    copy(join(stage, "installer-signed", installer), join(out, `${prefix}-setup.exe`));
    const sums = readdirSync(out)
      .filter((name) => name.endsWith(".exe"))
      .sort()
      .map((name) => `${sha256Hex(bytes(join(out, name)))}  ${name}`)
      .join("\n");
    writeFileSync(join(out, "SHA256SUMS.txt"), `${sums}\n`);
  }
}

async function main() {
  const commands = {
    "install-cli": () => installCli(),
    "prepare-helpers": () => prepareHelpers(),
    "apply-helpers": () => applyHelpers(),
    "prepare-application": () => prepareApplication(),
    "build-installer": () => buildInstaller(),
    sign: (phase) => signPhase(phase),
    collect: (flag) => collect(flag),
    uninstaller: (file) => uninstaller(file),
  };
  const command = commands[cliArgs[0]];
  if (!command) throw new Error(`Unknown evsign build phase: ${cliArgs[0] ?? "(none)"}`);
  await command(cliArgs[1]);
}

if (process.argv[1] && import.meta.url === pathToFileURL(resolve(process.argv[1])).href) {
  main().catch((error) => {
    console.error(error.message);
    process.exitCode = 1;
  });
}
