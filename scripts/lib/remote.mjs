// Runs commands on a build machine over SSH (scripts/remote.mjs, and
// scripts/verify.mjs for Clippy and the Rust tests). The working tree goes
// there as a Git commit that no branch here names, so uncommitted and untracked
// files are included and only what changed is sent; scripts/lib/remote-agent.mjs
// checks it out there and runs the command.
import { spawn, spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { copyFileSync, existsSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { homedir, tmpdir } from "node:os";
import { basename, dirname, join, resolve } from "node:path";
import { chinese, t } from "./console-language.mjs";

const repository = resolve(import.meta.dirname, "../..");
const AGENT = join(import.meta.dirname, "remote-agent.mjs");
const SYSTEM = join(process.env.SystemRoot ?? "C:\\Windows", "System32");
// The client of Windows: Git's own may come first on the path and differ.
const SSH = join(SYSTEM, "OpenSSH", "ssh.exe");
const SCP = join(SYSTEM, "OpenSSH", "scp.exe");
const TAR = join(SYSTEM, "tar.exe");
const OPTIONS = ["-o", "ConnectTimeout=6", "-o", "ServerAliveInterval=15"];

/** The build machine did not answer. */
export class Unreachable extends Error {}

/** `builder` of the lab configuration: { host, root }, an SSH alias and a folder there. */
export function parseBuilder(text) {
  const { builder } = JSON.parse(text);
  if (!builder) return null;
  // Both go into command lines there without quotes.
  if (!/^[\w][\w.-]*$/.test(builder.host ?? "")) throw new Error("builder.host: expected an SSH host alias");
  if (!/^[A-Za-z]:(\/[\w.-]+)+$/.test(builder.root ?? "")) throw new Error("builder.root: expected a path such as C:/argus-build, without spaces");
  return { host: builder.host, root: builder.root };
}

/** The configured build machine, or null: builds then stay on this one. */
export function builder(environment = process.env) {
  const path = environment.ARGUS_LAB_CONFIG || join(homedir(), ".config/argus-lab/config.json");
  return existsSync(path) ? parseBuilder(readFileSync(path, "utf8")) : null;
}

/** File names, as Cargo caches them, of the crates.io packages in a Cargo.lock. */
export function crateFiles(lock) {
  return lock
    .split("[[package]]")
    .slice(1)
    .filter((entry) => /^source = "registry\+https:\/\/github\.com\/rust-lang\/crates\.io-index"/m.test(entry))
    .map((entry) => `${/^name = "(.+)"/m.exec(entry)[1]}-${/^version = "(.+)"/m.exec(entry)[1]}.crate`);
}

/** Whether a check of `pnpm verify` runs on the build machine: what compiles for long and shows nothing here. */
export const runsRemotely = (check) => check.command === "cargo" && ["clippy", "test"].includes(check.args[0]);

/** Tests open windows and use the GPU, which the SSH session has none of. */
export const needsDesktop = (command, args) => command === "cargo" && args[0] === "test";

/** Keep signing material, lab settings and private website policy on this machine. */
export const forwarded = (environment) => Object.fromEntries(
  Object.entries(environment).filter(([name]) => /^(ARGUS_(?!(?:PQ_)?SIGNING_|LAB_|EDGE_POLICY(?:_|$))|RUST_)/i.test(name)),
);

function run(program, args, options = {}) {
  const result = spawnSync(program, args, { cwd: repository, encoding: "utf8", windowsHide: true, maxBuffer: 256 * 1024 * 1024, ...options });
  if (result.error) throw result.error;
  if (result.status !== 0) throw new Error(`${program} ${args[0]}: ${(result.stderr || result.stdout || "").trim()}`);
  return result.stdout?.trim();
}

/** Runs PowerShell on the build machine and returns its output. */
export function remoteShell({ host }, script, options = {}) {
  const result = spawnSync(SSH, ["-T", ...OPTIONS, host, `$ErrorActionPreference = 'Stop'; $ProgressPreference = 'SilentlyContinue'; ${script}`], { encoding: "utf8", windowsHide: true, input: "", ...options });
  if (result.status === 255) throw new Unreachable(t(`无法连接构建机 ${host}：${result.stderr.trim()}`, `Cannot reach the build machine ${host}: ${result.stderr.trim()}`));
  if (result.status !== 0) throw new Error(`${host}: ${(result.stderr || result.stdout || "").trim()}`);
  return result.stdout.trim();
}

function upload({ host }, file, target) {
  run(SCP, ["-q", ...OPTIONS, file, `${host}:${target}`]);
}

/**
 * The working tree as a commit on top of HEAD; HEAD itself when nothing
 * changed. Made with a copy of the index, so that what is staged stays as it is.
 */
export function snapshotOf(folder) {
  const git = (args, env) => run("git", args, { cwd: folder, env: { ...process.env, ...env } });
  const base = git(["rev-parse", "HEAD"]);
  const temporary = mkdtempSync(join(tmpdir(), "argus-snapshot-"));
  try {
    const index = join(temporary, "index");
    copyFileSync(git(["rev-parse", "--path-format=absolute", "--git-path", "index"]), index);
    git(["-c", "core.safecrlf=false", "add", "--all"], { GIT_INDEX_FILE: index });
    const tree = git(["write-tree"], { GIT_INDEX_FILE: index });
    if (tree === git(["rev-parse", "HEAD^{tree}"])) return { base, snapshot: base };
    // The same files give the same commit, and no one's name goes with it.
    const date = git(["show", "-s", "--format=%cI", "HEAD"]);
    const snapshot = git(["commit-tree", tree, "-p", base, "-m", "Working tree for a remote build"], {
      GIT_AUTHOR_NAME: "argus-remote",
      GIT_AUTHOR_EMAIL: "argus-remote@localhost",
      GIT_AUTHOR_DATE: date,
      GIT_COMMITTER_NAME: "argus-remote",
      GIT_COMMITTER_EMAIL: "argus-remote@localhost",
      GIT_COMMITTER_DATE: date,
    });
    return { base, snapshot };
  } finally {
    rmSync(temporary, { recursive: true, force: true });
  }
}

/** Sends the working tree to the build machine. The result goes to `runRemote`. */
export function sync(remote) {
  const made = snapshotOf(repository);
  const receive = `--receive-pack=${remote.root}/git/cmd/git.exe receive-pack`;
  const pushed = spawnSync("git", ["push", "--quiet", "--force", "--no-verify", receive, `${remote.host}:${remote.root}/src`, `${made.snapshot}:refs/argus/snapshot`], {
    cwd: repository,
    encoding: "utf8",
    windowsHide: true,
    env: { ...process.env, GIT_SSH_COMMAND: `"${SSH.replaceAll("\\", "/")}" ${OPTIONS.join(" ")}` },
  });
  if (pushed.status !== 0) {
    remoteShell(remote, "exit 0"); // says so when the machine is what is missing
    throw new Error(`git push: ${pushed.stderr.trim()}`);
  }
  return made;
}

const cargoHome = () => process.env.CARGO_HOME || join(homedir(), ".cargo");

/** Cargo's folder name for crates.io, the same on every machine, and what is cached of this Cargo.lock. */
function localCrates() {
  const cache = join(cargoHome(), "registry/cache");
  const registry = readdirSync(cache).find((name) => name.startsWith("index.crates.io-"));
  const crates = crateFiles(readFileSync(join(repository, "Cargo.lock"), "utf8")).filter((name) => existsSync(join(cache, registry, name)));
  return { registry, crates };
}

/** Packs `entries` of `from` and unpacks them into `to` there. A file is several times faster than a stream. */
function copyFolder(remote, name, from, entries, to, { exclude = [], replace = true } = {}) {
  const temporary = mkdtempSync(join(tmpdir(), "argus-remote-"));
  try {
    const list = join(temporary, "entries.txt");
    const archive = join(temporary, `${name}.tar`);
    writeFileSync(list, `${entries.join("\n")}\n`);
    run(TAR, ["-cf", archive, ...exclude.map((pattern) => `--exclude=${pattern}`), "-C", from, "-T", list]);
    upload(remote, archive, `${remote.root}/${name}.tar`);
    const target = replace ? `${to}.new` : to;
    remoteShell(
      remote,
      [
        replace ? `if (Test-Path '${target}') { Remove-Item -Recurse -Force '${target}' }` : "",
        `New-Item -ItemType Directory -Force '${target}' | Out-Null`,
        `tar.exe -xf '${remote.root}/${name}.tar' -C '${target}'; if ($LASTEXITCODE) { throw 'tar failed' }`,
        `Remove-Item '${remote.root}/${name}.tar'`,
        replace ? `if (Test-Path '${to}') { Remove-Item -Recurse -Force '${to}' }; Move-Item '${target}' '${to}'` : "",
      ]
        .filter(Boolean)
        .join("; "),
    );
  } finally {
    rmSync(temporary, { recursive: true, force: true });
  }
}

/** Sends the crates of Cargo.lock that the build machine lacks. */
function sendCrates(remote) {
  const { registry, crates } = localCrates();
  const folder = `${remote.root}/cargo/registry/cache/${registry}`;
  const there = new Set(remoteShell(remote, `New-Item -ItemType Directory -Force '${folder}' | Out-Null; Get-ChildItem '${folder}' -Name`).split(/\r?\n/));
  const missing = crates.filter((name) => !there.has(name));
  if (missing.length) copyFolder(remote, "crates", join(cargoHome(), "registry/cache", registry), missing, folder, { replace: false });
  return missing.length;
}

const agentHash = () => createHash("sha256").update(readFileSync(AGENT)).digest("hex");
const rustc = () => run("rustc", ["--version"]);

/**
 * Runs a command in the snapshot `made` there, with its output here, and
 * returns its exit code. `desktop` runs it in the session of the signed-in user.
 */
export async function runRemote(remote, made, { command, args, env = {}, desktop = needsDesktop(command, args) }) {
  const request = { ...made, ...localCrates(), agent: agentHash(), rustc: rustc(), chinese, command, args, env: { ...forwarded(process.env), ...env }, desktop };
  for (let attempt = 0; ; attempt++) {
    const code = await new Promise((done, fail) => {
      const child = spawn(SSH, ["-T", ...OPTIONS, remote.host, `${remote.root}/node/node.exe ${remote.root}/agent.mjs; exit $LASTEXITCODE`], { stdio: ["pipe", "inherit", "inherit"], windowsHide: true });
      child.on("error", fail);
      child.on("exit", done);
      child.stdin.on("error", () => {});
      // Left open: its end tells the agent to stop the command.
      child.stdin.write(`${JSON.stringify(request)}\n`);
    });
    // What the agent asks for before it runs anything (remote-agent.mjs).
    if (code === 97 && attempt < 3) upload(remote, AGENT, `${remote.root}/agent.mjs`);
    else if (code === 96 && attempt < 3) console.error(t(`[remote] 已补传 ${sendCrates(remote)} 个依赖包。`, `[remote] Sent ${sendCrates(remote)} missing crates.`));
    else if (code === 255) throw new Unreachable(t(`与构建机 ${remote.host} 的连接中断。`, `Lost the connection to the build machine ${remote.host}.`));
    else return code ?? 1;
  }
}

/**
 * A function that runs { command, args, env } on the build machine when one is
 * configured and answers, and with `here` otherwise; both return an exit code.
 * The working tree is sent once, for the first command.
 */
export function eitherRunner(here, remote = builder()) {
  let made;
  return async (command) => {
    if (remote) {
      try {
        made ??= sync(remote);
        return await runRemote(remote, made, command);
      } catch (error) {
        if (!(error instanceof Unreachable)) throw error;
        console.error(`${error.message}\n${t("改在本机运行。", "Running it on this machine instead.")}`);
        remote = null;
      }
    }
    return here(command);
  };
}

/** The parts of the toolchain, each copied from this machine by a function that names what it took. */
const PARTS = {
  node: (remote) => {
    copyFolder(remote, "node", dirname(process.execPath), ["node.exe"], `${remote.root}/node`);
    return `node ${process.version}`;
  },
  git: (remote) => {
    // <Git>/<ucrt64 or mingw64, by version>/libexec/git-core
    const programs = resolve(run("git", ["--exec-path"]), "../..");
    copyFolder(remote, "git", dirname(programs), ["cmd", "etc", basename(programs)], `${remote.root}/git`, { exclude: ["*/share/doc"] });
    return run("git", ["--version"]);
  },
  rust: (remote) => {
    copyFolder(remote, "rust", run("rustc", ["--print", "sysroot"]), ["bin", "lib", "libexec"], `${remote.root}/rust`, { exclude: ["*.pdb", "lib/rustlib/i686-*", "lib/rustlib/src"] });
    return rustc();
  },
  msvc: (remote) => {
    const vswhere = join(process.env["ProgramFiles(x86)"], "Microsoft Visual Studio/Installer/vswhere.exe");
    const installation = run(vswhere, ["-latest", "-products", "*", "-requires", "Microsoft.VisualStudio.Component.VC.Tools.x86.x64", "-property", "installationPath"]);
    const version = readFileSync(join(installation, "VC/Auxiliary/Build/Microsoft.VCToolsVersion.default.txt"), "utf8").trim();
    copyFolder(remote, "msvc", join(installation, "VC/Tools/MSVC", version), ["bin/Hostx64/x64", "include", "lib/x64"], `${remote.root}/msvc`);
    return `MSVC ${version}`;
  },
  sdk: (remote) => {
    const kit = join(process.env["ProgramFiles(x86)"], "Windows Kits/10");
    const version = latestSdk(readdirSync(join(kit, "Include")));
    // Where build scripts look for rc.exe: the registry names it.
    const target = "C:/Program Files (x86)/Windows Kits/10";
    copyFolder(remote, "sdk", kit, [`Include/${version}`, `Lib/${version}/um/x64`, `Lib/${version}/ucrt/x64`, `bin/${version}/x64`], target, { replace: false });
    remoteShell(remote, `foreach ($key in 'HKLM:\\SOFTWARE\\Microsoft\\Windows Kits\\Installed Roots', 'HKLM:\\SOFTWARE\\WOW6432Node\\Microsoft\\Windows Kits\\Installed Roots') { if (-not (Test-Path $key)) { New-Item -Path $key -Force | Out-Null }; New-ItemProperty -Path $key -Name KitsRoot10 -Value '${target.replaceAll("/", "\\")}\\' -Force | Out-Null }`);
    return `Windows SDK ${version}`;
  },
  cargo: (remote) => {
    const index = join(cargoHome(), "registry/index");
    const { registry } = localCrates();
    copyFolder(remote, "index", index, [registry], `${remote.root}/cargo/registry/index`, { replace: false });
    return `${sendCrates(remote)} crates`;
  },
};
export const PART_NAMES = Object.keys(PARTS);

/** The newest version among the folder names of a Windows SDK. */
export function latestSdk(names) {
  const key = (name) => name.split(".").map(Number);
  return names.filter((name) => /^10(\.\d+){3}$/.test(name)).sort((a, b) => key(a)[2] - key(b)[2] || key(a)[3] - key(b)[3]).at(-1);
}

/** Copies the named parts of this machine's toolchain, then the agent and an empty checkout. */
export function setUp(remote, names, report = () => {}) {
  remoteShell(remote, `New-Item -ItemType Directory -Force '${remote.root}' | Out-Null`);
  for (const name of names) report(name, PARTS[name](remote));
  upload(remote, AGENT, `${remote.root}/agent.mjs`);
  const kit = join(process.env["ProgramFiles(x86)"], "Windows Kits/10/Include");
  const file = `${remote.root}/toolchain.json`;
  const update = [["sdk", names.includes("sdk") && latestSdk(readdirSync(kit))], ["rustc", names.includes("rust") && rustc()]].filter(([, value]) => value);
  remoteShell(
    remote,
    [
      `$known = if (Test-Path '${file}') { Get-Content '${file}' -Raw | ConvertFrom-Json } else { New-Object psobject }`,
      ...update.map(([key, value]) => `$known | Add-Member -Force ${key} '${value}'`),
      `[IO.File]::WriteAllText('${file}', ($known | ConvertTo-Json))`,
      `if (-not (Test-Path '${remote.root}/src/.git')) { & '${remote.root}/git/cmd/git.exe' init -q '${remote.root}/src'; if ($LASTEXITCODE) { throw 'git init failed' }; & '${remote.root}/git/cmd/git.exe' -C '${remote.root}/src' config core.longpaths true }`,
    ].join("; "),
  );
}
