// The build machine's side of scripts/remote.mjs. `remote.mjs setup` copies it
// beside the toolchain (<root>/agent.mjs), and remote.mjs copies it again when
// it changed. It reads one request, a line of JSON, from standard input, checks
// the snapshot out and runs one command, with its output on standard output.
//
// Standard input stays open while the command runs: when it ends, the caller
// is gone, and the command is stopped with everything it started.
//
//   node agent.mjs                  serve one request
//   node agent.mjs desktop <pipe>   the part that runs in the signed-in session
import { spawn, spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { existsSync, readFileSync, rmSync, statfsSync, writeFileSync } from "node:fs";
import { connect, createServer } from "node:net";
import { userInfo } from "node:os";
import { join } from "node:path";

const root = import.meta.dirname;
const checkout = join(root, "src");
const TASK = "ArgusRemoteDesktop";
/** Exit codes of the agent itself, handled by scripts/lib/remote.mjs. */
const STALE_AGENT = 97;
const MISSING_CRATES = 96;
const FAILED = 98;

let request;
const say = (zh, en) => process.stderr.write(`[remote] ${request?.chinese ? zh : en}\n`);
const stop = (child) => child.pid && child.exitCode === null && spawnSync("taskkill.exe", ["/PID", String(child.pid), "/T", "/F"], { stdio: "ignore", windowsHide: true });
const sleep = (ms) => new Promise((done) => setTimeout(done, ms));

/** Calls `each` with every complete line of `stream`. */
function lines(stream, each) {
  let rest = "";
  stream.setEncoding("utf8");
  stream.on("data", (text) => {
    const parts = (rest + text).split("\n");
    rest = parts.pop();
    for (const part of parts) each(part);
  });
}

/** The toolchain copied by `remote.mjs setup`, found without a Visual Studio installation. */
function buildEnvironment(sdk, extra) {
  const kit = join(process.env["ProgramFiles(x86)"], "Windows Kits", "10");
  const msvc = join(root, "msvc");
  const env = { ...process.env };
  const path = env.PATH ?? env.Path;
  delete env.Path;
  return {
    ...env,
    PATH: [join(root, "rust/bin"), join(msvc, "bin/Hostx64/x64"), join(kit, "bin", sdk, "x64"), join(root, "node"), join(root, "git/cmd"), path].join(";"),
    LIB: [join(msvc, "lib/x64"), join(kit, "Lib", sdk, "um/x64"), join(kit, "Lib", sdk, "ucrt/x64")].join(";"),
    INCLUDE: [join(msvc, "include"), ...["ucrt", "um", "shared", "winrt", "cppwinrt"].map((part) => join(kit, "Include", sdk, part))].join(";"),
    VCINSTALLDIR: `${msvc}\\`,
    VCToolsInstallDir: `${msvc}\\`,
    VSCMD_ARG_TGT_ARCH: "x64",
    WindowsSdkDir: `${kit}\\`,
    WindowsSDKVersion: `${sdk}\\`,
    CARGO_HOME: join(root, "cargo"),
    ...extra,
  };
}

function git(...args) {
  const result = spawnSync(join(root, "git/cmd/git.exe"), ["-c", `safe.directory=${checkout.replaceAll("\\", "/")}`, "-C", checkout, ...args], { encoding: "utf8", windowsHide: true, maxBuffer: 64 * 1024 * 1024 });
  if (result.status !== 0) throw new Error(`git ${args[0]}: ${(result.stderr || result.error?.message || "").trim()}`);
  return result.stdout.trim();
}

/** One request at a time: the checkout and target/ are shared. The pipe goes away with its process. */
async function lock() {
  for (let told = false; ; await sleep(500)) {
    const server = createServer();
    const held = await new Promise((done) => {
      server.once("error", () => done(false));
      server.listen(`\\\\.\\pipe\\argus-remote-lock-${createHash("sha256").update(root.toLowerCase()).digest("hex").slice(0, 12)}`, () => done(true));
    });
    if (held) return server;
    if (!told) say("构建机正在执行另一项任务，等待其完成。", "The build machine is busy with another task; waiting for it.");
    told = true;
  }
}

/**
 * Brings the checkout to `snapshot`, writing only the files that differ: Cargo
 * goes by their timestamps. HEAD names `base`, the commit the snapshot was made
 * from, and is left alone when it already does: the build's version is read
 * from it, and rewriting it would rebuild the application.
 */
function checkOut({ snapshot, base }) {
  const changed = git("diff-files", "--name-only", "-z").split("\0").filter(Boolean);
  if (changed.length) git("checkout-index", "--force", "--all", "-u");
  git("read-tree", "--reset", "-u", snapshot);
  git("clean", "-fdq");
  let head;
  try {
    head = git("rev-parse", "--verify", "-q", "HEAD");
  } catch {
    // The first request: HEAD names a branch that has no commit.
  }
  if (head !== base) git("update-ref", "--no-deref", "HEAD", base);
}

/** The signed-in user's desktop, for windows and the GPU: SSH has none (session 0). */
async function runOnDesktop(command, args, env, cancelled) {
  const pipe = `\\\\.\\pipe\\argus-remote-${process.pid}`;
  const node = process.execPath;
  const user = userInfo().username;
  const escape = (text) => text.replaceAll("&", "&amp;").replaceAll("<", "&lt;").replaceAll('"', "&quot;");
  // Priority 4 is the normal class; a task starts below it by default.
  const task = `<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <Principals><Principal id="a"><UserId>${escape(`${process.env.COMPUTERNAME}\\${user}`)}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>HighestAvailable</RunLevel></Principal></Principals>
  <Settings><MultipleInstancesPolicy>Parallel</MultipleInstancesPolicy><DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries><StopIfGoingOnBatteries>false</StopIfGoingOnBatteries><ExecutionTimeLimit>PT4H</ExecutionTimeLimit><Priority>4</Priority></Settings>
  <Actions Context="a"><Exec><Command>conhost.exe</Command><Arguments>${escape(`--headless "${node}" "${import.meta.filename}" desktop ${pipe}`)}</Arguments></Exec></Actions>
</Task>`;
  const file = join(root, "desktop-task.xml");
  writeFileSync(file, `\ufeff${task}`, "utf16le");
  const schtasks = (...rest) => spawnSync("schtasks.exe", rest, { encoding: "utf8", windowsHide: true });
  try {
    return await new Promise((done, fail) => {
      let code;
      const server = createServer((socket) => {
        clearTimeout(waiting);
        server.close();
        cancelled(() => socket.destroy());
        lines(socket, (line) => {
          const message = JSON.parse(line);
          if (message.out) process.stdout.write(Buffer.from(message.out, "base64"));
          else code = message.exit;
        });
        socket.on("error", () => {});
        socket.on("close", () => done(code ?? FAILED));
        socket.write(`${JSON.stringify({ command, args, env, cwd: checkout })}\n`);
      });
      const waiting = setTimeout(() => {
        server.close();
        fail(new Error(request.chinese ? `${user} 没有登录桌面：请先用虚拟机控制台或远程桌面登录，测试需要窗口与显卡` : `${user} is not signed in to a desktop: sign in on the machine's console or by Remote Desktop, the tests need windows and a GPU`));
      }, 20000);
      server.listen(pipe, () => {
        const created = schtasks("/create", "/tn", TASK, "/xml", file, "/f");
        const started = created.status === 0 ? schtasks("/run", "/tn", TASK) : created;
        if (started.status === 0) return;
        clearTimeout(waiting);
        server.close();
        fail(new Error(`schtasks: ${started.stderr.trim()}`));
      });
    });
  } finally {
    schtasks("/delete", "/tn", TASK, "/f");
    rmSync(file, { force: true });
  }
}

/** Runs the command given over `pipe`, and stops it when the pipe closes. */
function desktop(pipe) {
  const socket = connect(pipe);
  let child;
  socket.on("error", () => {});
  socket.on("close", () => {
    if (child) stop(child);
    process.exit();
  });
  lines(socket, (line) => {
    const { command, args, env, cwd } = JSON.parse(line);
    child = spawn(command, args, { cwd, env, stdio: ["ignore", "pipe", "pipe"], windowsHide: true });
    const send = (message) => socket.write(`${JSON.stringify(message)}\n`);
    for (const stream of [child.stdout, child.stderr]) stream.on("data", (data) => send({ out: data.toString("base64") }));
    child.on("error", (error) => send({ out: Buffer.from(`${error.message}\n`).toString("base64") }));
    child.on("close", (code) => {
      send({ exit: code ?? FAILED });
      socket.end();
    });
  });
}

function runHere(command, args, env, cancelled) {
  return new Promise((done, fail) => {
    const child = spawn(command, args, { cwd: checkout, env, stdio: ["ignore", "inherit", "inherit"], windowsHide: true });
    cancelled(() => stop(child));
    child.on("error", fail);
    child.on("exit", (code) => done(code ?? FAILED));
  });
}

async function serve() {
  let cancel = () => process.exit(FAILED);
  request = JSON.parse(await new Promise((done) => lines(process.stdin, done)));
  process.stdin.on("end", () => cancel());
  if (createHash("sha256").update(readFileSync(import.meta.filename)).digest("hex") !== request.agent) return STALE_AGENT;

  const held = await lock();
  try {
    checkOut(request);
    const cache = join(root, "cargo/registry/cache", request.registry);
    if (request.crates.some((name) => !existsSync(join(cache, name)))) return MISSING_CRATES;
    const disk = statfsSync(root);
    const free = (disk.bavail * disk.bsize) / 1024 ** 3;
    if (free < 15) say(`构建机磁盘只剩 ${free.toFixed(0)} GiB，请清理 ${join(checkout, "target")}。`, `Only ${free.toFixed(0)} GiB left on the build machine: clear ${join(checkout, "target")}.`);
    const toolchain = JSON.parse(readFileSync(join(root, "toolchain.json"), "utf8"));
    if (toolchain.rustc !== request.rustc)
      say(`构建机的 ${toolchain.rustc} 与本机的 ${request.rustc} 不同，请运行 node scripts/remote.mjs setup rust。`, `The build machine has ${toolchain.rustc}, this one ${request.rustc}: run node scripts/remote.mjs setup rust.`);
    const env = buildEnvironment(toolchain.sdk, request.env);
    const cancelled = (action) => (cancel = action);
    return await (request.desktop ? runOnDesktop : runHere)(request.command, request.args, env, cancelled);
  } finally {
    held.close();
  }
}

if (process.argv[2] === "desktop") desktop(process.argv[3]);
else
  serve().then(
    (code) => process.exit(code),
    (error) => {
      say(error.message, error.message);
      process.exit(FAILED);
    },
  );
