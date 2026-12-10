// Measure only an owned, isolated window; the probe rejects foreground activation.
import { spawn, spawnSync } from "node:child_process";
import { mkdirSync, readFileSync, writeFileSync, copyFileSync, existsSync } from "node:fs";
import { resolve, dirname } from "node:path";
import { createInterface } from "node:readline";
import { createHash } from "node:crypto";
import { availableParallelism } from "node:os";
import assert from "node:assert/strict";
import { physicalPixelsMatch, summarizeFrames } from "./perf-frames.mjs";
import { cleanupTestProfile, panics, testDirectories } from "./lib/owned-test.mjs";
import { outdatedSize, windowProbe } from "./lib/window-probe.mjs";
import { repeatUntil, waitForLayout } from "./lib/perf-steps.mjs";

const root = resolve(import.meta.dirname, "..");
process.chdir(root);
const [label, input] = process.argv.slice(2);
assert(/^[a-z0-9-]+$/.test(label ?? ""), "test label required");
const flag = (name, fallback) => {
  const index = process.argv.indexOf(name);
  return index < 0 ? fallback : process.argv[index + 1];
};
const output = resolve("target/native-validation", label);
const logs = [];
mkdirSync(output, { recursive: true });
const executable = resolve(output, "argus.exe");
const sourceExecutable = resolve(input ?? "target/release/argus.exe");
copyFileSync(sourceExecutable, executable);
if (process.env.ARGUS_PROBE_STACK_FILE && existsSync(resolve(dirname(sourceExecutable), "argus.pdb")))
  copyFileSync(resolve(dirname(sourceExecutable), "argus.pdb"), resolve(output, "argus.pdb"));
const identifier = flag("--identifier", `dev.argus.taskmanager.test.${label}`);
const backgroundInterval = Number(flag("--background-interval", 5000));
assert([500, 1000, 2000, 5000, 10000, 30000].includes(backgroundInterval), "invalid background interval");
const recordHistory = process.argv.includes("--history");
// Hardware acceleration off: the software rasterizer draws the window.
const softwareRendering = process.argv.includes("--software-rendering");
const [config] = testDirectories(identifier);
mkdirSync(config, { recursive: true });
writeFileSync(
  resolve(config, "settings.json"),
  JSON.stringify({
    language: "zh-CN",
    theme: "dark",
    onboarding: 1,
    // A hidden phase presses the close button, as leaving for the tray does.
    closeToTray: true,
    history: recordHistory,
    minimizedInterval: backgroundInterval,
    trayInterval: backgroundInterval,
    hotkeyEnabled: false,
    updateCheck: false,
    hardwareAcceleration: !softwareRendering,
  }),
);
const probe = windowProbe(flag("--probe")).path;
const seconds = Number(flag("--seconds", 20));
const warmup = Number(flag("--warmup", 25));
const captureEnabled = !process.argv.includes("--no-capture");
const width = Number(flag("--width", 1240));
const height = Number(flag("--height", 800));
const uiScale = Number(flag("--ui-scale", 100));
assert([width, height].every((value) => Number.isSafeInteger(value) && value > 0), "invalid client size");
assert(Number.isInteger(uiScale) && uiScale >= 80 && uiScale <= 150, "invalid UI scale");
const captureCycles = Number(flag("--capture-cycles", 0));
assert(Number.isInteger(captureCycles) && captureCycles >= 0 && captureCycles <= 100, "invalid capture cycle count");
assert(captureEnabled || captureCycles === 0, "capture cycles require capture");
const scenario = flag("--scenario", null);
const fixture = flag("--fixture", null);
const streamFixture = process.argv.includes("--stream-fixture");
assert(!streamFixture || fixture, "fixture stream requires a fixture");
let launchFixture = fixture && resolve(fixture);
let fixtureOffsetMs = 0;
if (streamFixture) {
  const replay = JSON.parse(readFileSync(launchFixture, "utf8"));
  const frames = [...(replay.snapshots ?? []), replay.snapshot];
  assert(frames.every(frame => Number.isSafeInteger(frame?.timestamp)), "fixture stream requires sample timestamps");
  fixtureOffsetMs = Date.now() - replay.snapshot.timestamp;
  for (const frame of frames) frame.timestamp += fixtureOffsetMs;
  launchFixture = resolve(config, `streamed-fixture-${process.pid}.json`);
  writeFileSync(launchFixture, JSON.stringify(replay), { flag: "wx" });
}
const phases = scenario ? JSON.parse(readFileSync(resolve(scenario), "utf8")) : flag(
  "--phases",
  "processes:fluid,processes:off,performance:fluid,logical:fluid,settings:off,hidden:off",
).split(",").map((phase) => {
  const [page, motion] = phase.split(":");
  return { name: `${page}-${motion}`, hidden: page === "hidden", minimized: page === "minimized", state: {
    page: page === "logical" ? "performance" : page,
    cpuMode: page === "logical" ? "logical" : "overall", motion,
  }};
});
assert(Array.isArray(phases) && phases.length > 0, "measurement phases required");
assert(seconds > 0 && warmup >= 0 && Number.isFinite(seconds + warmup), "invalid measurement duration");
assert(phases.every((phase) => /^[a-z0-9-]+$/.test(phase.name)), "invalid phase name");
const durationOf = (phase) => phase.seconds ?? seconds;
assert(phases.every((phase) => Number.isFinite(durationOf(phase)) && durationOf(phase) > 0), "invalid phase duration");
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const result = {
  measurementVersion: 3,
  label,
  identifier,
  renderer: "gpui",
  sha256: createHash("sha256").update(readFileSync(executable)).digest("hex"),
  logicalProcessors: availableParallelism(),
  seconds,
  captureCycles,
  captureEnabled,
  requestedClient: { width, height, uiScale },
  backgroundInterval,
  recordHistory,
  phases,
  fixture: fixture ? createHash("sha256").update(readFileSync(fixture)).digest("hex") : null,
  streamFixture,
  fixtureOffsetMs,
  instrumentation: {
    frameTrace: !!process.env.ARGUS_GPUI_FRAME_TRACE,
    viewTrace: !!process.env.ARGUS_GPUI_VIEW_TRACE,
    gpuTiming: !!process.env.ARGUS_GPUI_GPU_TIMING,
    chartLayersDisabled: Object.hasOwn(process.env, "ARGUS_GPUI_DISABLE_CHART_LAYERS"),
    chartBackdropCacheDisabled: Object.hasOwn(process.env, "ARGUS_GPUI_DISABLE_CHART_BACKDROP_CACHE"),
    opaqueWindow: process.argv.includes("--opaque-window") || ["1", "true"].includes(process.env.ARGUS_GPUI_OPAQUE_WINDOW),
    prefixCompositionDisabled: Object.hasOwn(process.env, "ARGUS_GPUI_DISABLE_PREFIX_COMPOSITION"),
    linearAreaDisabled: Object.hasOwn(process.env, "ARGUS_GPUI_DISABLE_LINEAR_AREA"),
    softwareRendering,
    sceneCacheDisabled: Object.hasOwn(process.env, "ARGUS_GPUI_DISABLE_SCENE_CACHE"),
    performanceCores: !!process.env.ARGUS_PROBE_PERFORMANCE_CORES,
    clockRate: process.env.ARGUS_PROBE_CLOCK_DLL ? Number(process.env.ARGUS_TEST_CLOCK_RATE) : null,
  },
  events: [],
  summaries: [],
  invalidStructuredLines: 0,
};
const child = spawn(
  probe,
  [
    "run",
    executable,
    "--hidden",
    "--test", "--identifier", identifier, "--stop-after", String(Math.ceil(warmup + phases.reduce((total, phase) => total + durationOf(phase) + 10, 0) + 120)),
    ...(process.argv.includes("--opaque-window") ? ["--opaque-window"] : []),
    ...(launchFixture ? ["--fixture", launchFixture] : []),
  ],
  {
    windowsHide: true,
    stdio: ["pipe", "pipe", "pipe"],
    // A test instance records history only when told to; the setting alone is not enough.
    env: recordHistory ? { ...process.env, ARGUS_TEST_HISTORY: "1" } : process.env,
  },
);
let shown,
  exited = false,
  stderr = "";
child.on("error", (error) => {
  stderr += error.message;
  exited = true;
});
child.on("exit", (code) => {
  result.exitCode = code;
  exited = true;
});
child.stderr.on("data", (bytes) => {
  stderr += bytes;
});
createInterface({ input: child.stdout }).on("line", (line) => {
  try {
    const event = JSON.parse(line);
    result.events.push(event);
    if (event.event === "shown") shown = event;
  } catch {
    if (line.trimStart().startsWith("{")) result.invalidStructuredLines++;
    stderr += line;
  }
});
const send = (command) => child.stdin.write(`${command}\n`);
const app = (value) => send(`app ${JSON.stringify(value)}`);
async function stopWatching() {
  const previous = result.events.filter((event) => event.event === "unwatched").length;
  send("unwatch");
  for (let i = 0; i < 200 && !exited; i++) {
    if (result.events.filter((event) => event.event === "unwatched").length > previous) return true;
    await sleep(50);
  }
  return false;
}
async function mark(tag) {
  send(`mark ${tag}`);
  // PDH can briefly serialize with other collectors during process churn.
  // Keep the mark's native QPC timestamp; receipt latency is not elapsed work.
  for (let i = 0; i < 600 && !exited; i++) {
    const mark = result.events.find((event) => event.event === "mark" && event.tag === tag);
    if (mark) return mark;
    await sleep(50);
  }
  throw Error(`Missing mark ${tag}: ${stderr}`);
}
async function dispatchControl(control) {
  const start = result.events.length;
  if (control.app) app(control.app);
  if (control.probe) send(control.probe);
  const label = control.app?.inspectLayout;
  if (label && !(await waitForLayout(result.events, start, label, () => exited, sleep))) {
    throw Error(`Missing layout inspection ${label}: ${stderr}`);
  }
}
const sum = (rows, field) => rows.reduce((total, row) => total + row[field], 0);
function summarize(tag, before, after) {
  const ms = (after.qpc100ns - before.qpc100ns) / 10000;
  const uiBefore = before.threads?.find((t) => t.pid === shown.pid && t.tid === shown.uiThread);
  const uiAfter = after.threads?.find((t) => t.pid === shown.pid && t.tid === shown.uiThread && t.created === uiBefore?.created);
  const frames = summarizeFrames(result.events, before.qpc100ns, after.qpc100ns, captureEnabled);
  const systemTotal = after.system.kernel + after.system.user - before.system.kernel - before.system.user;
  const affinity = result.events.find((event) => event.event === "started")?.performanceCoreAffinity;
  const mask = affinity ? BigInt(affinity) : null;
  const frequencies = result.events.filter((event) => event.atMs >= before.atMs && event.atMs <= after.atMs)
    .flatMap((event) => Object.entries(event.gpu?.cpuMhz ?? {}))
    .filter(([key, value]) => /^0,\d+$/.test(key) && Number.isFinite(value) && value > 0 &&
      (mask === null || (mask & (1n << BigInt(key.split(",")[1]))) !== 0n))
    .map(([, value]) => value);
  const threads = (after.threads ?? []).map((thread) => {
    const prior = before.threads?.find((old) => old.pid === thread.pid && old.tid === thread.tid && old.created === thread.created);
    return { name: thread.name, tid: thread.tid, cpuMsPerSecond: prior ? (thread.cpuMs - prior.cpuMs) / ms * 1000 : 0 };
  }).sort((a, b) => b.cpuMsPerSecond - a.cpuMsPerSecond).slice(0, 8);
  const engines = {};
  for (const [key, value] of Object.entries(after.gpu?.gpuTime100ns ?? {})) {
    const engine = key.replace(/^pid_\d+_/, "");
    const delta = Math.max(0, value - (before.gpu?.gpuTime100ns?.[key] ?? value));
    engines[engine] = (engines[engine] ?? 0) + (delta / (ms * 10000)) * 100;
  }
  return {
    tag,
    durationMs: ms,
    systemBusyPercent: systemTotal > 0 ? (1 - (after.system.idle - before.system.idle) / systemTotal) * 100 : null,
    processorMhz: frequencies.length ? frequencies.reduce((total, value) => total + value, 0) / frequencies.length : null,
    topThreads: threads,
    uiThreadCpuMsPerSecond: uiBefore && uiAfter ? ((uiAfter.cpuMs-uiBefore.cpuMs)/ms)*1000 : null,
    cpuMsPerSecond: ((sum(after.processes, "cpuMs") - sum(before.processes, "cpuMs")) / ms) * 1000,
    cpuPercent:
      (((sum(after.processes, "cpuMs") - sum(before.processes, "cpuMs")) / ms) * 100) /
      result.logicalProcessors,
    gpuBusiestEnginePercent: Math.max(0, ...Object.values(engines)),
    gpuEngines: engines,
    privateMiB: sum(after.processes, "privateBytes") / 1048576,
    privateWorkingSetMiB: after.processes.every(p => Number.isFinite(p.privateWorkingSet))
      ? sum(after.processes, "privateWorkingSet") / 1048576 : null,
    workingSetMiB: sum(after.processes, "workingSet") / 1048576,
    ...frames,
  };
}
try {
  for (let i = 0; i < 1200 && !shown && !exited; i++) await sleep(50);
  assert(shown, `Window unavailable: ${stderr}`);
  if (streamFixture) {
    const limit = result.events.find(e => e.event === "started")?.jobCommitLimit;
    assert(limit > 0 && limit <= 2 * 1024 ** 3, "streamed replay requires a window probe with the 2 GiB job commit limit");
  }
  const outdated = outdatedSize(result.events.find((e) => e.event === "started"), probe);
  assert(!outdated, outdated);
  send(`size ${width} ${height} px`);
  for (let i = 0; i < 200 && !result.events.some((event) => event.event === "resized") && !exited; i++)
    await sleep(50);
  result.client = result.events.findLast((event) => event.event === "resized");
  assert(result.client?.width === width && result.client?.height === height, "client size mismatch");
  if (captureEnabled) send("watch");
  app({page: "processes", motion: "fluid", uiScale});
  console.log(`Warmup ${warmup}s: ${label}`);
  if (streamFixture) {
    const until = performance.now() + warmup * 1000;
    while (performance.now() < until) {
      app({sample: {at: 0, set: {}}});
      await sleep(Math.min(1000, Math.max(0, until - performance.now())));
    }
  } else await sleep(warmup * 1000);
  if (process.env.ARGUS_PROBE_CLOCK_DLL) {
    send("clock");
    for (let i = 0; i < 400 && !exited && !result.events.some(e => e.event === "clock-hook"); i++) await sleep(50);
    assert(result.events.some(e => e.event === "clock-hook"), "clock hook did not initialize");
  }
  for (let cycle = 0; cycle < captureCycles; cycle++) {
    assert(await stopWatching(), "capture cycle teardown failed");
    send("watch");
    await sleep(150);
  }
  for (const [index, phase] of phases.entries()) {
    // Consecutive phases in the tray or on the taskbar stay there, to
    // measure before and after the hidden window gives its memory back.
    const placement = (phase) => (phase?.hidden ? "close" : phase?.minimized ? "minimize" : "show");
    const [previous, next] = [placement(phases[index - 1]), placement(phase)];
    if (previous !== next) {
      if (previous !== "show") send("show");
      if (next !== "show") send(next);
    }
    if (next === "show") app(phase.state);
    const tag = `${index}-${phase.name}`;
    await dispatchControl({ app: { pointerOutside: true, inspectLayout: `${tag}-begin` } });
    // Inspection invalidates the test UI. Let it settle before the timing mark.
    await sleep(2500);
    {
      const layout = result.events.findLast((event) => event.event === "ui-layout" && event.label === `${tag}-begin`);
      const conditions = result.events.findLast((event) => event.event === "ui-conditions" && event.label === `${tag}-begin`);
      assert(layout && conditions, "native viewport inspection missing");
      assert(physicalPixelsMatch(layout.width, conditions.dpiScale, width), "native physical width mismatch");
      assert(physicalPixelsMatch(layout.height, conditions.dpiScale, height), "native physical height mismatch");
    }
    if (phase.hover) {
      let hover = phase.hover;
      if (hover.hoverChart && hover.hoverAt) {
        app({ inspectLayout: `${tag}-hover-bounds` });
        await sleep(250);
        const plot = result.events.findLast(event => event.event === "ui-chart-states" && event.label === `${tag}-hover-bounds`)
          ?.charts.find(chart => chart.chart === hover.hoverChart);
        assert(plot, "hover chart bounds unavailable");
        hover = { mouse: { type: "move", x: plot.clip[0] + plot.clip[2] * hover.hoverAt[0], y: plot.clip[1] + plot.clip[3] * hover.hoverAt[1] } };
      }
      app(hover);
      await sleep(1800);
      app({ inspectLayout: `${tag}-hover-ready` });
      await sleep(250);
    }
    const before = await mark(`${tag}-begin`);
    if (phase.repeat) {
      const until = performance.now() + durationOf(phase) * 1000;
      await repeatUntil(phase.repeat, until, dispatchControl, sleep);
    } else await sleep(durationOf(phase) * 1000);
    const after = await mark(`${tag}-end`);
    await dispatchControl({ app: { inspectLayout: `${tag}-end` } });
    const summary = summarize(tag, before, after);
    result.summaries.push(summary);
    writeFileSync(resolve(output, "result.json"), JSON.stringify(result, null, 2));
    console.log(JSON.stringify(summary));
    if (next === "show" && process.argv.includes("--capture")) {
      const shot = spawnSync(probe, ["capture", String(shown.pid), resolve(output, `${tag}.png`)], {
        windowsHide: true,
        encoding: "utf8",
        timeout: 20000,
      });
      assert.equal(shot.status, 0, shot.stderr);
    }
  }
} finally {
  writeFileSync(resolve(output, "result.json"), JSON.stringify(result, null, 2));
  if (!exited) {
    result.captureClosedBeforeExit = !captureEnabled || await stopWatching();
    app({ exit: true });
    send("stop");
  }
  for (let i = 0; i < 240 && !exited; i++) await sleep(50);
  child.stdin.end();
  result.stderr = stderr;
  if (exited) logs.push(...cleanupTestProfile(identifier, { logs: resolve(output, "logs") }));
  writeFileSync(resolve(output, "result.json"), JSON.stringify(result, null, 2));
}
assert.equal(result.exitCode, 0, [stderr, ...panics(logs)].join("\n"));
assert.equal(result.invalidStructuredLines, 0, "measurement stream contained corrupted JSON lines");
assert(result.captureClosedBeforeExit, "capture teardown did not complete before window shutdown");
assert(!result.events.some((event) => event.event === "focusViolation"), "focus isolation failed");
assert(
  result.events.filter((event) => event.capture).every((event) => !event.capture.error),
  "frame observer failed",
);
