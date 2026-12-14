// Export a completed paired cohort (VM or physical machine); keep local paths and UI contents private.
import assert from "node:assert/strict";
import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { basename, join, resolve } from "node:path";

const label = process.argv[2];
assert(typeof label === "string" && /^[a-z0-9-]{1,80}$/.test(label), "Provide the completed measurement label");
const folder = resolve("target/interaction-validation", label);
const read = name => JSON.parse(readFileSync(join(folder, name), "utf8"));
const environment = read("environment.json");
assert(read("finished.json").nativeSettingsRestored, "The cohort did not finish cleanup");
assert(typeof environment.system?.benchmarkVm === "boolean" && environment.argusMode.startsWith("Normal startup"));

const rounds = environment.rounds ?? 2;
assert(rounds === 1 || rounds === 2, "Cohort rounds must be 1 or 2");
const loads = Array.isArray(environment.loads)
  ? environment.loads
  : (environment.system.benchmarkVm ? [0, 512, 1024] : [0]);
assert(loads.length > 0 && loads.every(n => Number.isInteger(n) && n >= 0 && n <= 1536), "Invalid cohort loads");

const median = values => {
  const a = values.toSorted((x, y) => x - y);
  const n = a.length;
  return n % 2 ? a[n >> 1] : (a[n / 2 - 1] + a[n / 2]) / 2;
};

const runs = [];
const visibleRuns = [];
const benchOperations = ["sort", "cpu", "svc", "row"];
const pageSwitchOperations = new Set(["cpu", "svc"]);

function normalizeOperation(event, reference) {
  if (event.operation === "cpu-a") return "cpu-back";
  if (event.operation === "cpu-b") return "cpu-out";
  if (event.operation === "svc-a") return "svc-back";
  if (event.operation === "svc-b") return "svc-out";
  if (event.operation === "sort-a") return reference?.directionA === -1 ? "sort-down" : "sort-up";
  if (event.operation === "sort-b") return reference?.directionB === -1 ? "sort-down" : "sort-up";
  if (event.operation.startsWith("row-")) return "row";
  return event.operation;
}

function collect(id, tool, operation, load) {
  const report = read(`${id}.json`);
  assert.equal(report.tool, tool);
  assert.equal(report.addedProcesses, load);
  assert.equal(report.exitCode, 0, report.stderr);
  const isBench = benchOperations.includes(operation);
  assert(!report.failure && report.events.some(event => event.event === "complete" && event.command.startsWith(isBench ? "bench " : "lifecycle ")));
  const samples = report.events.filter(event => event.event === "measurement");
  assert.equal(samples.length, 6, `${id}: expected three pairs`);
  if (!isBench) assert.equal(report.events.filter(event => event.event === "input-ack").length, 3);
  const expectsPageVisible = pageSwitchOperations.has(operation);
  for (const event of samples) {
    assert(Number.isFinite(event.ms) && event.ms > 0 && event.ms < 30000);
    assert(Number.isInteger(event.processCount) && event.processCount > load);
    assert(existsSync(join(folder, id, basename(event.frame.replaceAll("\\", "/")))));
    if (expectsPageVisible) {
      assert(Number.isFinite(event.visibleMs) && event.visibleMs > 0 && event.visibleMs <= event.ms + 1e-6, `${id}: invalid visibleMs`);
      assert(typeof event.visibleFrame === "string" && existsSync(join(folder, id, basename(event.visibleFrame.replaceAll("\\", "/")))), `${id}: missing visibleFrame`);
    }
  }
  assert(existsSync(join(folder, id, `${report.helperPid}-final.png`)));
  const reference = report.events.find(event => event.event === "reference");
  const names = operation === "sort" ? ["sort-up", "sort-down"]
    : operation === "cpu" ? ["cpu-back", "cpu-out"]
    : operation === "svc" ? ["svc-back", "svc-out"]
    : operation === "row" ? ["row"]
    : [`${operation}-visible`, `${operation}-ready`];
  for (const name of names) {
    const group = samples.filter(event => normalizeOperation(event, reference) === name);
    assert.equal(group.length, operation === "row" ? 6 : 3);
    const resources = report.events.find(event => event.event === "resources");
    const common = {
      id,
      sourceCohort: report.sourceCohort || label,
      probeSHA256: report.probeSHA256 || environment.probeSHA256,
      tool,
      operation: name,
      addedProcesses: load,
      processCount: median(group.map(event => event.processCount)),
      processCounts: group.map(event => event.processCount),
    };
    runs.push({
      ...common,
      ms: group.map(event => event.ms),
      ...(resources ? { gdiObjects: resources.gdiObjects, userObjects: resources.userObjects } : {}),
    });
    if (expectsPageVisible) {
      visibleRuns.push({
        ...common,
        ms: group.map(event => event.visibleMs),
        readyMs: group.map(event => event.ms),
      });
    }
  }
}

for (let round = 1; round <= rounds; round++)
  for (const operation of ["cold", "resident", "restore"])
    for (const tool of ["argus", "native"])
      collect(`r${round}-${tool}-${operation}`, tool, operation, 0);

for (const load of loads)
  for (let round = 1; round <= rounds; round++)
    for (const operation of benchOperations)
      for (const tool of ["argus", "native"])
        collect(`p${load}-r${round}-${tool}-${operation}`, tool, operation, load);

const pageSwitchSummary = [];
for (const load of loads) {
  for (const operation of ["cpu-out", "cpu-back", "svc-out", "svc-back"]) {
    for (const tool of ["argus", "native"]) {
      const group = visibleRuns.filter(r => r.addedProcesses === load && r.operation === operation && r.tool === tool);
      const visSamples = group.flatMap(r => r.ms);
      const readySamples = group.flatMap(r => r.readyMs);
      pageSwitchSummary.push({
        addedProcesses: load,
        operation,
        tool,
        samples: readySamples.length,
        visibleMedianMs: Number(median(visSamples).toFixed(2)),
        readyMedianMs: Number(median(readySamples).toFixed(2)),
      });
    }
  }
}

const { system } = environment;
const isVm = Boolean(system.benchmarkVm);
const effectiveDpi = environment.dpi ?? system.dpi ?? 96;
const clientDip = environment.clientDip || [1240, 800];
const clientPixels = environment.clientPixels || [Math.round((clientDip[0] * effectiveDpi) / 96), Math.round((clientDip[1] * effectiveDpi) / 96)];
const data = {
  schemaVersion: 1,
  sessions: [{
    id: label,
    environment: isVm ? "QEMU/KVM Virtual Machine" : "Physical PC",
    virtualMachine: isVm,
    date: environment.started.slice(0, 10),
    startedUtc: environment.started,
    os: `Windows 11 ${system.windowsRelease} (${system.windowsBuild})`,
    cpu: system.cpu.trim(),
    logicalProcessors: system.logicalProcessors,
    memoryGiB: Math.round(system.totalBytes / 1024 ** 3),
    usableMemoryBytes: system.totalBytes,
    ...(isVm ? { disk: "96 GiB SATA virtual disk" } : {}),
    graphics: isVm ? "QXL virtual display, no GPU passthrough" : (system.gpu?.trim() || "Hardware display adapter"),
    desktopPixels: system.desktopPixels,
    clientDip,
    clientPixels,
    dpi: effectiveDpi,
    refreshHz: system.refreshHz,
    rounds,
    loads,
    argusVersion: environment.argusFileVersion,
    argusSHA256: environment.argusSHA256,
    nativeVersion: environment.nativeFileVersion,
    nativeSHA256: environment.nativeSHA256,
    probeSHA256: environment.probeSHA256,
    build: environment.build,
    privileges: environment.privileges,
    settings: environment.settings,
    ...(environment.resumedFrom ? { resumedFrom: environment.resumedFrom } : {}),
    clock: environment.clock,
    processColdStart: environment.processColdStart,
    argusMode: environment.argusMode,
    residentStart: "Reopen the executable: Argus is hidden to tray, Task Manager is minimized; both remain running for two seconds before the request",
    restore: "Restore the same window after two seconds minimized; verify complete content and a typed-space response in search, then clear input",
    interaction: "PID sort, row selection, and process-list / overall-CPU / Services page changes; alternating application order, three repetitions per direction in each round; page switches record both first-visible target content (visibleRuns) and settled content (runs)",
    readiness: "Visible rows contain process names, PIDs, CPU and memory counters; the CPU page contains labels, graph grid and a data curve; the Services page contains service names and full table structure; row selection matches selected and unselected rows with the pointer outside measured rows; WM_NULL responds and the result persists for at least 120 ms. The final window remains complete for one second before cleanup.",
  }],
  runs,
  visibleRuns,
  pageSwitchSummary,
};
const destination = resolve(process.argv[3] || join(folder, "export.json"));
writeFileSync(destination, JSON.stringify(data, null, 2) + "\n");
console.log(`${runs.length} paired run groups (${visibleRuns.length} with page-switch visible timestamps) exported to ${destination}`);
