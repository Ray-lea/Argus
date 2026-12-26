// Builds and tests on another Windows machine, the build machine, over SSH.
//
//   node scripts/remote.mjs setup [part…]                    copy this machine's toolchain there (all parts by default)
//   node scripts/remote.mjs status                           what is there, and who is signed in
//   node scripts/remote.mjs run [--desktop|--no-desktop|--or-here] <command> [argument…]
//   node scripts/remote.mjs fetch <file> [target]            copy a file of the checkout there to here
//
// `run` sends the working tree, uncommitted and untracked files included, and
// runs the command in it there: `run cargo clippy --workspace`, `run node
// scripts/build.mjs`. `cargo test` runs in the signed-in user's session, for
// the windows and the GPU; --desktop does that for any other command. With
// --or-here the command runs on this machine when no build machine is
// configured or it does not answer. Ctrl+C stops the command there too. The
// machine is `builder` in the lab configuration; see
// docs/development/remote-build.md.
import { spawnSync } from "node:child_process";
import { mkdirSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { t } from "./lib/console-language.mjs";
import { builder, eitherRunner, PART_NAMES, remoteShell, runRemote, setUp, sync } from "./lib/remote.mjs";

const [operation, ...rest] = process.argv.slice(2);
const usage = () => {
  console.error(`node scripts/remote.mjs setup [${PART_NAMES.join("|")}]… | status | run [--desktop|--no-desktop|--or-here] <command> [argument…] | fetch <file> [target]`);
  process.exit(2);
};

async function main() {
  const remote = builder();
  if (operation === "run" && rest[0] === "--or-here") {
    const [, command, ...args] = rest;
    if (!command) usage();
    const here = () => spawnSync(command, args, { stdio: "inherit", windowsHide: true }).status ?? 1;
    return eitherRunner(here, remote)({ command, args });
  }
  if (!remote) throw new Error(t("没有配置构建机，见 docs/development/remote-build.md。", "No build machine is configured; see docs/development/remote-build.md."));
  if (operation === "setup") {
    if (rest.some((name) => !PART_NAMES.includes(name))) usage();
    setUp(remote, rest.length ? rest : PART_NAMES, (name, what) => console.log(`${name}: ${what}`));
    return 0;
  }
  if (operation === "status") {
    const script = [
      `Get-Content '${remote.root}/toolchain.json' -Raw`,
      "$disk = Get-PSDrive ([IO.Path]::GetPathRoot('" + remote.root + "')[0]); 'free GiB: ' + [int]($disk.Free / 1GB)",
      // The console's or a Remote Desktop session; tests need one.
      "$desktop = @(Get-Process explorer -ErrorAction SilentlyContinue).Count; 'signed-in desktops: ' + $desktop",
      "'load: ' + (Get-CimInstance Win32_Processor | Measure-Object LoadPercentage -Average).Average + '%'",
    ].join("; ");
    console.log(`${remote.host} ${remote.root}\n${remoteShell(remote, script)}`);
    return 0;
  }
  if (operation === "run") {
    const flag = ["--desktop", "--no-desktop"].includes(rest[0]) ? rest.shift() : undefined;
    const [command, ...args] = rest;
    if (!command) usage();
    return runRemote(remote, sync(remote), { command, args, ...(flag && { desktop: flag === "--desktop" }) });
  }
  if (operation === "fetch") {
    const [file, target = file] = rest;
    if (!file || !/^[\w][\w./-]*$/.test(file) || file.split("/").includes("..")) usage();
    const path = resolve(target);
    mkdirSync(dirname(path), { recursive: true });
    const copied = spawnSync(join(process.env.SystemRoot, "System32/OpenSSH/scp.exe"), ["-q", `${remote.host}:${remote.root}/src/${file}`, path], { stdio: "inherit", windowsHide: true });
    if (copied.status === 0) console.log(path);
    return copied.status ?? 1;
  }
  return usage();
}

try {
  process.exitCode = await main();
} catch (error) {
  console.error(error.message);
  process.exitCode = 1;
}
