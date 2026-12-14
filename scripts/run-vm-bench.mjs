// Run paired trials through the interactive VM agent or directly on this machine (--this-machine).
import assert from "node:assert/strict";
import { cpSync, existsSync, mkdirSync, readFileSync, renameSync, writeFileSync } from "node:fs";
import { cpus } from "node:os";
import { basename, join, resolve } from "node:path";
import { t } from "./lib/console-language.mjs";
import {
  clientPixelsForDpi,
  isNativeTaskManagerRunning,
  readInteractionSystem,
  startInteractionSession,
} from "./measure-windows-interaction.mjs";

export const geometry = {
  argus: {
    sort: "565 253 565 253 16 278 1200 478",
    cpu: "52 64 145 64 16 278 1200 478",
    svc: "52 64 231 64 16 278 1200 444",
    row: "200 323 200 383 16 278 1200 478",
    life: "52 64 600 24 16 278 1200 478",
  },
  native: {
    sort: "220 118 220 118 60 130 1160 668",
    cpu: "24 316 24 156 60 130 1160 668",
    svc: "24 316 24 356 60 130 1160 668",
    row: "140 166 140 216 60 130 1160 668",
    life: "24 316 600 26 60 130 1160 668",
  },
};

export function parseBenchArgs(argv) {
  const label = argv[0];
  assert(typeof label === "string" && /^[a-z0-9-]{1,80}$/.test(label), "Provide a new measurement label (lowercase letters, digits and hyphens)");
  let thisMachine = false;
  let resumeLabel = null;
  let loads = null;
  let rounds = 2;
  let allowBusy = false;
  for (let i = 1; i < argv.length; i++) {
    const arg = argv[i];
    if (arg === "--this-machine") {
      thisMachine = true;
    } else if (arg === "--allow-busy") {
      allowBusy = true;
    } else if (arg === "--resume") {
      const next = argv[++i];
      assert(typeof next === "string" && /^[a-z0-9-]{1,80}$/.test(next), "Use --resume <previous-label>");
      resumeLabel = next;
    } else if (arg === "--loads") {
      const next = argv[++i];
      assert(typeof next === "string" && /^[0-9]+(?:,[0-9]+)*$/.test(next), "Use --loads 0 or --loads 0,512,1024");
      const parsed = next.split(",").map(Number);
      assert(parsed.length > 0 && parsed.every(n => Number.isInteger(n) && n >= 0 && n <= 1536), "Each load must be an integer in 0..1536");
      loads = [...new Set(parsed)];
    } else if (arg === "--rounds") {
      const next = Number(argv[++i]);
      assert(next === 1 || next === 2, "Use --rounds 1 or --rounds 2");
      rounds = next;
    } else {
      throw new Error(`Unknown option: ${arg}`);
    }
  }
  return {
    label,
    thisMachine,
    resumeLabel,
    loads: loads ?? (thisMachine ? [0] : [0, 512, 1024]),
    rounds,
    ...(allowBusy ? { allowBusy } : {}),
  };
}

const sleep = ms => new Promise(done => setTimeout(done, ms));

// Whole-machine CPU busy share between two os.cpus() snapshots, in percent.
export function cpuBusyPercent(before, after) {
  let total = 0, idle = 0;
  after.forEach((cpu, i) => {
    const was = before[i]?.times;
    if (!was) return;
    for (const key of Object.keys(cpu.times)) total += cpu.times[key] - was[key];
    idle += cpu.times.idle - was.idle;
  });
  return total > 0 ? Math.round((1 - idle / total) * 1000) / 10 : 0;
}

// A desktop in daily use may be running builds, encoders or other agents;
// Task Manager in particular slows down sharply under such load, so a local
// run only starts on a quiet machine.
const BUSY_LIMIT_PERCENT = 15;

function formatSample(event) {
  return event.visibleMs !== undefined
    ? `${event.operation}=${event.ms.toFixed(1)} ms (visible ${event.visibleMs.toFixed(1)} ms)`
    : `${event.operation}=${event.ms.toFixed(1)} ms`;
}

function validateResume(environment, prior, resumeLabel) {
  assert(!prior.resumedFrom, "Resume directly from the original cohort");
  for (const field of ["argusSHA256", "nativeSHA256", "clientPixels", "settings", "argusMode", "build", "privileges"])
    assert.deepEqual(environment[field], prior[field], `Changed condition: ${field}`);
  for (const field of ["cpu", "logicalProcessors", "totalBytes", "windowsBuild", "desktopPixels", "dpi", "refreshHz"])
    assert.deepEqual(environment.system[field], prior.system[field], `Changed system: ${field}`);
  environment.resumedFrom = {
    id: resumeLabel,
    started: prior.started,
    probeSHA256: prior.probeSHA256,
    retainedOperations: "Completed launch, restore, page-switch and row-selection samples; every sort trial is recollected",
  };
}

async function runThisMachine(options) {
  const { label, resumeLabel, loads, rounds } = options;
  const output = resolve("target/interaction-validation", label);
  assert(!existsSync(output), "Use a new label to preserve local measurements");
  const previous = resumeLabel ? resolve("target/interaction-validation", resumeLabel) : null;
  if (previous) assert(existsSync(join(previous, "environment.json")), `Previous cohort not found: ${resumeLabel}`);

  const machine = readInteractionSystem();
  if (!machine.elevated) {
    console.error(t("错误：本机测量需要管理员权限（脚本不会自行提权）。请以管理员身份打开终端后重试。",
      "Error: a local run needs administrator rights (the script does not elevate itself). Open an elevated terminal and retry."));
    process.exit(1);
  }
  if (machine.sessionId <= 0) {
    console.error(t("错误：必须在交互式桌面会话中运行本机测量。", "Error: run local measurements in an interactive desktop session."));
    process.exit(1);
  }
  const clientPixels = clientPixelsForDpi(machine.dpi);
  if (machine.desktopPixels[0] < clientPixels[0] + 40 || machine.desktopPixels[1] < clientPixels[1] + 60) {
    console.error(t(`错误：当前桌面分辨率 ${machine.desktopPixels.join("x")}（DPI ${machine.dpi}）不足以容纳 1240x800 DIP（${clientPixels.join("x")} px）客户区。`,
      `Error: the desktop (${machine.desktopPixels.join("x")}, DPI ${machine.dpi}) cannot hold a 1240x800 DIP (${clientPixels.join("x")} px) client area.`));
    process.exit(1);
  }
  if (isNativeTaskManagerRunning()) {
    console.error(t("错误：检测到系统任务管理器（Taskmgr.exe）正在运行，请先关闭它再开始测量。",
      "Error: Windows Task Manager (Taskmgr.exe) is running. Close it before measuring."));
    process.exit(1);
  }
  const idleBefore = cpus();
  await sleep(5000);
  const preRunCpuBusyPercent = cpuBusyPercent(idleBefore, cpus());
  if (preRunCpuBusyPercent > BUSY_LIMIT_PERCENT && !options.allowBusy) {
    console.error(t(`错误：开始前 5 秒整机 CPU 占用 ${preRunCpuBusyPercent}%，超过 ${BUSY_LIMIT_PERCENT}%。请暂停编译、录制等后台负载后重试（确需在此负载下测量时加 --allow-busy）。`,
      `Error: the machine was ${preRunCpuBusyPercent}% busy over the last 5 seconds, above ${BUSY_LIMIT_PERCENT}%. Pause builds, recordings and other background load, then retry (add --allow-busy to measure under this load).`));
    process.exit(1);
  }

  const totalTrials = rounds * (6 + 8 * loads.length);
  const estMinutes = Math.max(4, Math.ceil((totalTrials * 25) / 60));
  let interrupted = false;
  let controller = null;
  const onSignal = async signal => {
    interrupted = true;
    console.error(t(`\n收到 ${signal}，正在终止测量并清理环境...`, `\nReceived ${signal}; stopping the measurement and cleaning up...`));
    if (controller) {
      await controller.cleanup();
    }
    process.exit(130);
  };
  process.once("SIGINT", onSignal);
  process.once("SIGTERM", onSignal);

  console.log(t(`即将接管桌面约 ${estMinutes} 分钟进行交互耗时对照测量（标签：${label}，共 ${totalTrials} 组试验）。`,
    `Taking over the desktop for about ${estMinutes} minutes of paired interaction timing (label: ${label}, ${totalTrials} trials).`));
  console.log(t(`当前显示：${machine.desktopPixels.join("×")} @ ${machine.refreshHz} Hz，DPI ${machine.dpi}（客户区 1240×800 DIP = ${clientPixels.join("×")} px）；开始前整机 CPU 占用 ${preRunCpuBusyPercent}%。`,
    `Display: ${machine.desktopPixels.join("×")} @ ${machine.refreshHz} Hz, DPI ${machine.dpi} (client 1240×800 DIP = ${clientPixels.join("×")} px); machine ${preRunCpuBusyPercent}% busy before the run.`));
  console.log(t("期间请勿操作鼠标和键盘；需要中止时切回本终端按 Ctrl+C，脚本会自动清理。",
    "Do not touch the mouse or keyboard meanwhile; to stop, switch back to this terminal and press Ctrl+C, and the script cleans up."));
  process.stdout.write(t("倒计时 10 秒后开始：", "Starting in 10 seconds: "));
  for (let sec = 10; sec >= 1; sec--) {
    if (interrupted) process.exit(130);
    process.stdout.write(`${sec}${sec === 1 ? "\n" : "... "}`);
    for (let step = 0; step < 5; step++) {
      if (interrupted) process.exit(130);
      await sleep(200);
    }
  }

  controller = startInteractionSession({ label, allowPhysicalMachine: true, rounds, loads });
  try {
    const { environment } = controller;
    environment.preRunCpuBusyPercent = preRunCpuBusyPercent;
    if (previous) {
      const prior = JSON.parse(readFileSync(join(previous, "environment.json"), "utf8"));
      validateResume(environment, prior, resumeLabel);
    }
    writeFileSync(join(output, "environment.json"), JSON.stringify(environment, null, 2));
    async function trial(id, tool, command) {
      if (interrupted) throw new Error("Interrupted");
      if (previous && !command.startsWith("bench sort ") && existsSync(join(previous, `${id}.json`))) {
        const prior = JSON.parse(readFileSync(join(previous, `${id}.json`), "utf8"));
        if (!prior.failure && prior.exitCode === 0) {
          cpSync(join(previous, id), join(output, id), { recursive: true });
          writeFileSync(join(output, `${id}.json`), JSON.stringify({ ...prior, sourceCohort: prior.sourceCohort || resumeLabel, probeSHA256: prior.probeSHA256 || environment.resumedFrom.probeSHA256 }, null, 2));
          console.log(`${id}: retained completed samples from ${prior.sourceCohort || resumeLabel}`);
          return;
        }
      }
      // A desktop in daily use can steal focus once (a notification, another
      // app's window), and under --allow-busy load the target may stall long
      // enough to fail a reference capture. Retry such a trial (once, twice
      // under load) and keep the failed reports.
      const attempts = options.allowBusy ? 3 : 2;
      let value;
      for (let attempt = 1; ; attempt++) {
        const started = cpus();
        value = await controller.runRequest({ id, tool, commands: ["wait 3000", command] });
        value.sourceCohort = label;
        value.probeSHA256 = environment.probeSHA256;
        // Whole machine, the tool under test and the probe included.
        value.cpuBusyPercent = cpuBusyPercent(started, cpus());
        writeFileSync(join(output, `${id}.json`), JSON.stringify(value, null, 2));
        if ((!value.failure && value.exitCode === 0) || attempt === attempts || interrupted) break;
        renameSync(join(output, `${id}.json`), join(output, `${id}-failed-${attempt}.json`));
        console.log(`${id}: attempt ${attempt} failed, retrying once: ${(value.stderr || value.failure || "").split("\n")[0]}`);
      }
      assert(!value.failure && value.exitCode === 0, `${id}: ${value.stderr || value.failure}`);
      console.log(`${id} (cpu ${value.cpuBusyPercent}%): ${value.events.filter(event => event.event === "measurement").map(formatSample).join(", ")}`);
    }

    for (let round = 1; round <= rounds; round++)
      for (const mode of ["cold", "resident", "restore"])
        for (const tool of round === 1 ? ["argus", "native"] : ["native", "argus"])
          await trial(`r${round}-${tool}-${mode}`, tool, `lifecycle ${mode} ${geometry[tool].life} 3`);

    for (const load of loads) {
      await controller.setLoad(load);
      for (let round = 1; round <= rounds; round++)
        for (const operation of ["sort", "cpu", "svc", "row"])
          for (const tool of round === 1 ? ["argus", "native"] : ["native", "argus"])
            await trial(`p${load}-r${round}-${tool}-${operation}`, tool, `bench ${operation} ${geometry[tool][operation]} 3`);
    }
  } finally {
    process.removeListener("SIGINT", onSignal);
    process.removeListener("SIGTERM", onSignal);
    await controller.cleanup();
  }
}

async function runVmAgent(options) {
  const { label, resumeLabel, loads, rounds } = options;
  const output = resolve("target/interaction-validation", label);
  assert(!existsSync(output), "Use a new label to preserve local measurements");
  const previous = resumeLabel ? resolve("target/interaction-validation", resumeLabel) : null;
  if (previous) assert(existsSync(join(previous, "environment.json")), `Previous cohort not found: ${resumeLabel}`);
  mkdirSync(output, { recursive: true });

  let environment;
  const base = "http://127.0.0.1:18762";
  async function api(path, body) {
    const response = await fetch(base + path, {
      method: body === undefined ? "GET" : "POST",
      headers: body === undefined ? {} : { "content-type": "application/json" },
      body: body === undefined ? undefined : JSON.stringify(body),
      signal: AbortSignal.timeout(15000),
    });
    if (response.status === 404) return null;
    const value = await response.json();
    assert(response.ok, value.error || `HTTP ${response.status}`);
    return value;
  }
  async function report(name, timeout = 360000) {
    const deadline = Date.now() + timeout;
    while (Date.now() < deadline) {
      const value = await api(`/report?name=${encodeURIComponent(name)}`);
      if (value) return value;
      const status = await api("/status");
      assert(status.session?.running, "The measurement controller stopped");
      await sleep(500);
    }
    throw new Error(`Timed out waiting for ${name}`);
  }
  async function trial(id, tool, command) {
    if (previous && !command.startsWith("bench sort ") && existsSync(join(previous, `${id}.json`))) {
      const prior = JSON.parse(readFileSync(join(previous, `${id}.json`), "utf8"));
      if (!prior.failure && prior.exitCode === 0) {
        cpSync(join(previous, id), join(output, id), { recursive: true });
        writeFileSync(join(output, `${id}.json`), JSON.stringify({ ...prior, sourceCohort: prior.sourceCohort || resumeLabel, probeSHA256: prior.probeSHA256 || environment.resumedFrom.probeSHA256 }, null, 2));
        console.log(`${id}: retained completed samples from ${prior.sourceCohort || resumeLabel}`);
        return;
      }
    }
    await api("/queue", { id, tool, commands: ["wait 3000", command] });
    const value = await report(`${id}.json`);
    value.sourceCohort = label;
    value.probeSHA256 = environment.probeSHA256;
    writeFileSync(join(output, `${id}.json`), JSON.stringify(value, null, 2));
    const frames = new Set();
    for (const event of value.events.filter(event => event.event === "measurement")) {
      frames.add(event.frame);
      if (event.visibleFrame) frames.add(event.visibleFrame);
    }
    for (const event of value.events.filter(event => event.event === "reference")) { frames.add(event.a); frames.add(event.b); }
    if (!value.failure && value.exitCode === 0) frames.add(`${value.helperPid}-final.png`);
    for (const frame of frames) {
      const name = basename(frame.replaceAll("\\", "/"));
      const response = await fetch(`${base}/frame?run=${id}&name=${encodeURIComponent(name)}`);
      assert(response.ok, `Measurement frame is unavailable: ${name}`);
      const folder = join(output, id);
      mkdirSync(folder, { recursive: true });
      writeFileSync(join(folder, name), Buffer.from(await response.arrayBuffer()));
    }
    assert(!value.failure && value.exitCode === 0, `${id}: ${value.stderr || value.failure}`);
    console.log(`${id}: ${value.events.filter(event => event.event === "measurement").map(formatSample).join(", ")}`);
  }

  const status = await api("/status");
  assert(status.system.benchmarkVm && status.system.elevated && status.system.sessionId > 0);
  assert(status.system.dpi >= 96 && status.system.dpi <= 240, `Unsupported VM DPI: ${status.system.dpi}`);
  const neededPixels = clientPixelsForDpi(status.system.dpi);
  assert(
    status.system.desktopPixels[0] >= neededPixels[0] + 40 && status.system.desktopPixels[1] >= neededPixels[1] + 60,
    `VM desktop ${status.system.desktopPixels.join("x")} is too small for 1240x800 DIP (${neededPixels.join("x")} px) at DPI ${status.system.dpi}`,
  );
  assert(!status.session?.running, "Finish the previous session first");
  await api("/sessions", { label });
  const readyBy = Date.now() + 60000;
  while (true) {
    const current = await api("/status");
    assert(current.session?.running, "The measurement controller exited during setup");
    if (current.session.ready) break;
    assert(Date.now() < readyBy, "The measurement controller did not become ready");
    await sleep(300);
  }
  try {
    environment = await report("environment.json");
    environment.rounds = rounds;
    environment.loads = loads;
    if (previous) {
      const prior = JSON.parse(readFileSync(join(previous, "environment.json"), "utf8"));
      validateResume(environment, prior, resumeLabel);
    }
    writeFileSync(join(output, "environment.json"), JSON.stringify(environment, null, 2));
    for (let round = 1; round <= rounds; round++)
      for (const mode of ["cold", "resident", "restore"])
        for (const tool of round === 1 ? ["argus", "native"] : ["native", "argus"])
          await trial(`r${round}-${tool}-${mode}`, tool, `lifecycle ${mode} ${geometry[tool].life} 3`);
    for (const load of loads) {
      await api("/queue", { load });
      writeFileSync(join(output, `load-${load}.json`), JSON.stringify(await report(`load-${load}.json`), null, 2));
      for (let round = 1; round <= rounds; round++)
        for (const operation of ["sort", "cpu", "svc", "row"])
          for (const tool of round === 1 ? ["argus", "native"] : ["native", "argus"])
            await trial(`p${load}-r${round}-${tool}-${operation}`, tool, `bench ${operation} ${geometry[tool][operation]} 3`);
    }
  } finally {
    const current = await api("/status");
    if (current.session?.running) await api("/queue", { stop: true });
    const deadline = Date.now() + 30000;
    while ((await api("/status")).session?.running && Date.now() < deadline) await sleep(500);
    const finished = await api("/report?name=finished.json");
    if (finished) writeFileSync(join(output, "finished.json"), JSON.stringify(finished, null, 2));
  }
}

if (process.argv[1] && resolve(process.argv[1]) === resolve(import.meta.filename)) {
  const options = parseBenchArgs(process.argv.slice(2));
  if (options.thisMachine) await runThisMachine(options);
  else await runVmAgent(options);
}
