// The user starts this bounded benchmark explicitly. It never elevates itself.
// File commands can only open the two fixed tools and exercise their own UI.
import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, readFileSync, renameSync, rmSync, writeFileSync } from "node:fs";
import { createHash } from "node:crypto";
import { join, resolve } from "node:path";
import { createInterface } from "node:readline";
import { cleanupTestProfile, testDirectories } from "./lib/owned-test.mjs";

const root = resolve(import.meta.dirname, "..");
const CLIENT_DIP = [1240, 800];
const sleep = ms => new Promise(done => setTimeout(done, ms));

function writeJson(path, value) {
  writeFileSync(`${path}.tmp`, JSON.stringify(value, null, 2));
  renameSync(`${path}.tmp`, path);
}

export function clientPixelsForDpi(dpi) {
  const effective = Number.isInteger(dpi) && dpi > 0 ? dpi : 96;
  return [Math.round((CLIENT_DIP[0] * effective) / 96), Math.round((CLIENT_DIP[1] * effective) / 96)];
}

export function readInteractionSystem(workRoot = root) {
  const helper = resolve(workRoot, "target/interaction-tools/interaction.exe");
  assert(existsSync(helper), "Build interaction probe first: node scripts/build-interaction-bench.mjs");
  const result = spawnSync(helper, ["--system"], { encoding: "utf8", windowsHide: true });
  assert.equal(result.status, 0, result.stderr);
  return JSON.parse(result.stdout);
}

export function isNativeTaskManagerRunning() {
  const result = spawnSync("tasklist.exe", ["/fi", "IMAGENAME eq Taskmgr.exe", "/fo", "csv", "/nh"], { encoding: "utf8", windowsHide: true });
  return /"Taskmgr\.exe"/i.test(result.stdout);
}

export function validBenchmarkCommand(command) {
  return /^(?:wait [0-9]{1,5}|elements|stop)$/.test(command)
    || /^click [0-9]{1,4} [0-9]{1,4}$/.test(command)
    || /^(?:bench [a-z0-9-]+|lifecycle (?:cold|resident|restore))(?: [0-9]{1,4}){9}$/.test(command);
}

export function startInteractionSession({ label, allowPhysicalMachine = false, rounds = undefined, loads: plannedLoads = undefined, workRoot = root }) {
  process.chdir(workRoot);
  assert(typeof label === "string" && /^[a-z0-9-]{1,80}$/.test(label), "Invalid measurement label");
  const helper = resolve(workRoot, "target/interaction-tools/interaction.exe");
  const idleWorker = resolve(workRoot, "target/interaction-tools/idle-worker.exe");
  const releaseExe = resolve(workRoot, "target/release/argus.exe");
  assert(existsSync(releaseExe), "Build release Argus first: node scripts/build.mjs");
  assert(existsSync(helper) && existsSync(idleWorker), "Build interaction tools first: node scripts/build-interaction-bench.mjs");

  const system = () => readInteractionSystem(workRoot);
  const machine = system();
  assert(allowPhysicalMachine || machine.benchmarkVm, "Run this benchmark only inside the dedicated PVE virtual machine (or pass --this-machine).");
  assert(machine.elevated, "Start this benchmark as administrator so both tools use the same token.");
  assert(machine.sessionId > 0, "Start this benchmark from an interactive desktop session.");
  const expectedClient = clientPixelsForDpi(machine.dpi);
  assert(
    machine.desktopPixels[0] >= expectedClient[0] + 40 && machine.desktopPixels[1] >= expectedClient[1] + 60,
    `Desktop ${machine.desktopPixels.join("x")} cannot fit 1240x800 DIP (${expectedClient.join("x")} px) at DPI ${machine.dpi}.`,
  );
  assert(!isNativeTaskManagerRunning(), "Close the existing Task Manager before starting the benchmark.");

  const output = resolve(workRoot, "target/interaction-validation", label);
  mkdirSync(output, { recursive: true });

  const nativeSettings = join(process.env.LOCALAPPDATA, "Microsoft/Windows/TaskManager/settings.json");
  const backup = existsSync(nativeSettings) ? readFileSync(nativeSettings) : null;
  if (backup) writeFileSync(join(output, "taskmgr-settings.backup"), backup);
  // On a physical machine Task Manager would open with the user's own column
  // set and widths, which the probe's table geometry does not expect. Start
  // every native run from the settings validated in the benchmark VM instead;
  // cleanup restores the user's file.
  const nativeBaseline = allowPhysicalMachine
    ? JSON.parse(readFileSync(resolve(workRoot, "tools/window-probe/fixtures/taskmgr-settings.json"), "utf8"))
    : null;
  function prepareNative(performanceFirst = false) {
    if (!nativeBaseline && !existsSync(nativeSettings)) return;
    const settings = nativeBaseline
      ? structuredClone(nativeBaseline)
      : JSON.parse(readFileSync(nativeSettings, "utf8").replace(/^\uFEFF/, ""));
    settings.CustomizeMode = 2;
    settings.DefaultStartPage = performanceFirst ? 1 : 5;
    // Overall utilization, like Argus's default CPU view in its profile below:
    // the logical-processor grid would draw 20 graphs against Argus's one.
    settings.CpuMode = 0;
    mkdirSync(resolve(nativeSettings, ".."), { recursive: true });
    writeFileSync(nativeSettings, JSON.stringify(settings));
  }

  const identifier = `dev.argus.taskmanager.test.${label}`;
  const [config] = testDirectories(identifier);
  mkdirSync(config, { recursive: true });
  const app = JSON.parse(readFileSync(resolve(workRoot, "resources/app.json"), "utf8"));
  writeFileSync(join(config, "settings.json"), JSON.stringify({
    language: "en-US", theme: "dark", onboarding: 1, seenVersion: app.version,
    closeToTray: false, hotkeyEnabled: true, history: true, kernelSensors: false, updateCheck: false,
  }));
  function writeArgusPreferences() {
    writeFileSync(join(config, "preferences.json"), JSON.stringify({ values: {
      view: "list", sort: { key: "pid", desc: false }, startPage: "processes", cpuMode: "overall",
      navPosition: "top", detailsPanel: false,
      "notice.trayRate": true, "notice.minimizedRate": true, "portable.noticed": true, "star.remind": false,
      processColumns: { selected: ["name", "pid", "cpu", "mem", "diskRead", "diskWrite", "io", "gpu", "threads", "handles"], order: [], autoWidth: true, widths: {} },
    } }));
  }
  writeArgusPreferences();

  const exe = join(output, "argus.exe");
  copyFileSync(releaseExe, exe);
  const hash = path => createHash("sha256").update(readFileSync(path)).digest("hex");
  const nativeExe = join(process.env.WINDIR, "System32/Taskmgr.exe");
  const versionScript = `@(${[exe, nativeExe].map(path => `'${path.replaceAll("'", "''")}'`).join(",")}) | ForEach-Object { (Get-Item -LiteralPath $_).VersionInfo.FileVersion } | ConvertTo-Json -Compress`;
  const versions = spawnSync("powershell.exe", ["-NoProfile", "-EncodedCommand", Buffer.from(versionScript, "utf16le").toString("base64")], { windowsHide: true, encoding: "utf8" });
  assert.equal(versions.status, 0, versions.stderr);
  const [argusFileVersion, nativeFileVersion] = JSON.parse(versions.stdout);
  const latestMachine = system();
  const environment = {
    started: new Date().toISOString(),
    environment: latestMachine.benchmarkVm ? "QEMU/KVM Virtual Machine" : "Physical PC",
    argusVersion: app.version,
    argusSHA256: hash(exe),
    argusFileVersion,
    nativeFileVersion,
    nativeSHA256: hash(nativeExe),
    probeSHA256: hash(helper),
    system: latestMachine,
    build: "release",
    clientDip: CLIENT_DIP,
    clientPixels: clientPixelsForDpi(latestMachine.dpi),
    dpi: latestMachine.dpi,
    ...(rounds !== undefined ? { rounds } : {}),
    ...(plannedLoads !== undefined ? { loads: plannedLoads } : {}),
    privileges: "Administrator",
    interactionMeasurementVersion: 2,
    clock: "CreateProcess, restore or input QPC to a complete WGC window frame; page switches record both first-visible target content (visible) and settled content (ready); startup and restore readiness additionally requires the search edit to display typed input",
    processColdStart: "All target processes exited; OS file cache is left intact",
    nativeLaunch: "CreateProcess as debugger, detached before the first instruction, so a Task Manager replacement's IFEO debugger is skipped",
    nativeReplacementRegistered: spawnSync("reg.exe", ["query", "HKLM\\SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion\\Image File Execution Options\\taskmgr.exe", "/v", "Debugger"], { windowsHide: true }).status === 0,
    argusMode: "Normal startup with an isolated profile; control-stdin is used only for graceful exit",
    settings: { theme: "dark", history: true, processNetwork: true, hotkey: true, updateCheck: false, cpuView: "overall", processView: "list", networkColumn: false },
  };
  writeJson(join(output, "environment.json"), environment);

  const loads = [];
  let active;
  let cleaned = false;

  async function setLoad(count) {
    assert(Number.isInteger(count) && count >= 0 && count <= 1536);
    for (const child of loads.splice(count)) child.kill();
    while (loads.length < count) {
      assert(system().availableBytes > 2 * 1024 ** 3, "Keep at least 2 GiB available during load creation");
      const remaining = Math.min(32, count - loads.length);
      for (let i = 0; i < remaining; i++) loads.push(spawn(idleWorker, [String(process.pid)], { windowsHide: true, stdio: "ignore" }));
      await sleep(100);
    }
    await sleep(2000);
    assert(loads.every(p => p.exitCode === null), "An owned load process exited early");
    const sample = system();
    writeJson(join(output, `load-${count}.json`), sample);
    writeJson(join(output, "state.json"), { phase: "idle", sampled: new Date().toISOString(), system: sample });
    return sample;
  }

  async function runSingle(request) {
    assert(/^[a-z0-9-]+$/.test(request.id));
    assert(["argus", "native"].includes(request.tool));
    assert(request.commands.every(validBenchmarkCommand), "Only bounded benchmark commands are accepted");
    assert(loads.every(p => p.exitCode === null), "An owned load process exited early");
    if (request.tool === "native") {
      assert(!isNativeTaskManagerRunning(), "Another Task Manager is already open");
      prepareNative(request.commands.some(command => command.startsWith("bench cpu ")));
    } else {
      writeArgusPreferences();
      const path = join(config, "settings.json");
      const settings = JSON.parse(readFileSync(path, "utf8"));
      settings.closeToTray = request.commands.some(command => command.startsWith("lifecycle resident "));
      writeFileSync(path, JSON.stringify(settings));
    }
    const report = { ...request, began: new Date().toISOString(), before: system(), addedProcesses: loads.length, events: [] };
    writeJson(join(output, "state.json"), { phase: "running", id: request.id, sampled: report.began, system: report.before });
    const artifacts = join(output, request.id);
    mkdirSync(artifacts, { recursive: true });
    const target = request.tool === "argus" ? exe : nativeExe;
    const arguments_ = request.tool === "argus" ? `--control-stdin --identifier ${identifier} --width ${CLIENT_DIP[0]} --height ${CLIENT_DIP[1]}` : "";
    const probeArgs = ["--interactive-desktop", ...(allowPhysicalMachine ? ["--allow-physical-machine"] : []), target, arguments_, artifacts];
    active = spawn(helper, probeArgs, { windowsHide: true, stdio: ["pipe", "pipe", "pipe"] });
    const child = active;
    report.helperPid = child.pid;
    let stderr = "", exited = false;
    child.stderr.on("data", data => { stderr += data; });
    const exit = new Promise(done => child.on("exit", code => { exited = true; done(code); }));
    createInterface({ input: child.stdout }).on("line", line => {
      try { report.events.push(JSON.parse(line)); } catch { stderr += `${line}\n`; }
    });
    const until = async predicate => {
      const end = performance.now() + 300000;
      while (!predicate() && !exited && performance.now() < end) await sleep(30);
      assert(predicate(), stderr || "Benchmark response timed out");
    };
    try {
      await until(() => report.events.some(e => e.event === "launched"));
      for (const command of [...request.commands, "stop"]) {
        const at = report.events.length;
        child.stdin.write(`${command}\n`);
        if (command === "stop") break;
        await until(() => report.events.slice(at).some(e => e.event === "complete" && e.command === command));
      }
      report.exitCode = await exit;
      assert.equal(report.exitCode, 0, stderr);
    } catch (error) {
      report.failure = String(error.stack ?? error);
      if (!exited) { child.kill(); await exit; }
    } finally {
      active = undefined;
      report.after = system();
      report.stderr = stderr;
      writeJson(join(output, `${request.id}.json`), report);
      writeJson(join(output, "state.json"), { phase: "idle", id: request.id, sampled: new Date().toISOString(), system: report.after });
    }
    return report;
  }

  async function runRequest(request) {
    if (request.tool === "native" && !nativeBaseline && !existsSync(nativeSettings)) {
      const initialized = await runSingle({ id: `${request.id}-initialize`, tool: "native", commands: ["wait 2000"] });
      assert(!initialized.failure && existsSync(nativeSettings), "Task Manager must initialize its settings before measurement");
    }
    return runSingle(request);
  }

  async function cleanup() {
    if (cleaned) return;
    cleaned = true;
    try { active?.kill(); } catch {}
    for (const child of loads) if (child.exitCode === null) { try { child.kill(); } catch {} }
    await sleep(1000);
    for (let attempt = 0; attempt < 10 && isNativeTaskManagerRunning(); attempt++) await sleep(300);
    const restoreNative = !isNativeTaskManagerRunning();
    if (restoreNative) {
      if (backup) {
        mkdirSync(resolve(nativeSettings, ".."), { recursive: true });
        writeFileSync(nativeSettings, backup);
      } else {
        rmSync(nativeSettings, { force: true });
      }
    }
    cleanupTestProfile(identifier, { logs: resolve(output, "logs") });
    const finished = { finished: new Date().toISOString(), nativeSettingsRestored: restoreNative };
    writeJson(join(output, "finished.json"), finished);
    return finished;
  }

  return { output, environment, setLoad, runRequest, cleanup };
}

if (process.argv[1] && resolve(process.argv[1]) === resolve(import.meta.filename)) {
  const args = process.argv.slice(2);
  const [label, permission, ...rest] = args;
  const allowPhysicalMachine = rest.includes("--allow-physical-machine");
  assert(
    typeof label === "string" && /^[a-z0-9-]{1,80}$/.test(label) && permission === "--interactive-desktop" &&
    rest.every(flag => flag === "--allow-physical-machine"),
    "Usage: node scripts/measure-windows-interaction.mjs <label> --interactive-desktop [--allow-physical-machine]",
  );
  const controller = startInteractionSession({ label, allowPhysicalMachine });
  const { output } = controller;
  let interrupted = false;
  for (const sig of ["SIGINT", "SIGTERM"]) process.on(sig, () => { interrupted = true; });
  writeJson(join(output, "ready.json"), { pid: process.pid, ready: true });
  console.log(`Benchmark ready: ${output}\nPress Ctrl+C to stop. Each run also stops if focus leaves its test window.`);
  const requests = join(output, "requests.jsonl");
  let handled = 0;
  try {
    const deadline = Date.now() + 2 * 60 * 60 * 1000;
    while (!interrupted && Date.now() < deadline) {
      const queued = existsSync(requests) ? readFileSync(requests, "utf8") : "";
      const lines = queued.slice(0, queued.lastIndexOf("\n") + 1).split("\n").filter(Boolean);
      if (handled === lines.length) { await sleep(200); continue; }
      const request = JSON.parse(lines[handled++]);
      if (request.stop) break;
      if (request.load !== undefined) await controller.setLoad(request.load);
      else {
        const report = await controller.runRequest(request);
        console.log(`${request.id}: ${report.failure ? "failed" : "complete"}`);
      }
    }
  } finally {
    await controller.cleanup();
  }
}
