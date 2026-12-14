import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { test } from "node:test";
import { clientPixelsForDpi, validBenchmarkCommand } from "../measure-windows-interaction.mjs";
import { cpuBusyPercent, parseBenchArgs } from "../run-vm-bench.mjs";

const exportScript = resolve(import.meta.dirname, "../export-vm-bench.mjs");
const runnerScript = resolve(import.meta.dirname, "../run-vm-bench.mjs");

function fixture({ benchmarkVm = true, dpi = 96, loads = benchmarkVm ? [0, 512, 1024] : [0], rounds = 2 } = {}) {
  const root = mkdtempSync(join(tmpdir(), "argus-vm-export-"));
  const folder = join(root, "target/interaction-validation/cohort");
  mkdirSync(folder, { recursive: true });
  const put = (name, value) => writeFileSync(join(folder, name), JSON.stringify(value));
  put("finished.json", { nativeSettingsRestored: true });
  put("environment.json", {
    started: "2026-12-10T00:00:00Z",
    environment: benchmarkVm ? "QEMU/KVM Virtual Machine" : "Physical PC",
    argusMode: "Normal startup with an isolated profile",
    dpi,
    clientDip: [1240, 800],
    clientPixels: clientPixelsForDpi(dpi),
    rounds,
    loads,
    system: {
      benchmarkVm,
      cpu: "Test CPU",
      gpu: benchmarkVm ? "Microsoft Basic Display Adapter" : "Test Physical GPU",
      windowsRelease: "26H2",
      windowsBuild: "test",
      logicalProcessors: 4,
      totalBytes: 8 * 1024 ** 3,
      desktopPixels: dpi === 120 ? [3200, 1800] : [1920, 1080],
      dpi,
      refreshHz: dpi === 120 ? 100 : 64,
    },
  });
  function run(id, tool, operation, load) {
    mkdirSync(join(folder, id));
    const bench = ["sort", "cpu", "svc", "row"].includes(operation);
    const pageSwitch = operation === "cpu" || operation === "svc";
    const names = operation === "sort" ? (tool === "argus" ? ["sort-down", "sort-up"] : ["sort-up", "sort-down"])
      : bench ? [`${operation}-a`, `${operation}-b`]
      : [`${operation}-visible`, `${operation}-ready`];
    const events = [];
    if (bench) events.push({ event: "reference", directionA: tool === "argus" ? -1 : 1, directionB: tool === "argus" ? 1 : -1, dpi });
    for (let i = 0; i < 6; i++) {
      const frame = `sample-${i}.png`;
      writeFileSync(join(folder, id, frame), "fixture");
      const entry = { event: "measurement", operation: names[i % 2], ms: 80 + i, processCount: 140 + load, frame };
      if (pageSwitch) {
        const visibleFrame = `sample-${i}-visible.png`;
        writeFileSync(join(folder, id, visibleFrame), "fixture");
        entry.visibleMs = 25 + i;
        entry.visibleFrame = visibleFrame;
      }
      events.push(entry);
    }
    if (!bench) events.push(...Array.from({ length: 3 }, () => ({ event: "input-ack" })));
    events.push({ event: "complete", command: `${bench ? "bench" : "lifecycle"} ${operation}` });
    writeFileSync(join(folder, id, "1-final.png"), "fixture");
    put(`${id}.json`, { tool, addedProcesses: load, exitCode: 0, helperPid: 1, events });
  }
  for (let round = 1; round <= rounds; round++)
    for (const operation of ["cold", "resident", "restore"])
      for (const tool of ["argus", "native"])
        run(`r${round}-${tool}-${operation}`, tool, operation, 0);
  for (const load of loads)
    for (let round = 1; round <= rounds; round++)
      for (const operation of ["sort", "cpu", "svc", "row"])
        for (const tool of ["argus", "native"])
          run(`p${load}-r${round}-${tool}-${operation}`, tool, operation, load);
  return { root, folder, put };
}

for (const failure of [null, "missing-frame", "missing-visible-frame", "invalid-visible-ms", "failed-trial", "incomplete-cleanup", "missing-svc-trial", "missing-row-trial"]) {
  test(`VM cohort export: ${failure || "complete paired data"}`, () => {
    const f = fixture();
    try {
      if (failure === "missing-frame") rmSync(join(f.folder, "p1024-r2-native-svc/1-final.png"));
      if (failure === "missing-visible-frame") rmSync(join(f.folder, "p0-r1-argus-cpu/sample-0-visible.png"));
      if (failure === "invalid-visible-ms") {
        const path = join(f.folder, "p0-r1-argus-svc.json");
        const report = JSON.parse(readFileSync(path, "utf8"));
        report.events.find(e => e.event === "measurement").visibleMs = 500;
        writeFileSync(path, JSON.stringify(report));
      }
      if (failure === "failed-trial") {
        const path = join(f.folder, "r1-argus-cold.json");
        const report = JSON.parse(readFileSync(path, "utf8"));
        report.failure = "Incomplete content";
        writeFileSync(path, JSON.stringify(report));
      }
      if (failure === "incomplete-cleanup") f.put("finished.json", { nativeSettingsRestored: false });
      if (failure === "missing-svc-trial") rmSync(join(f.folder, "p0-r1-argus-svc.json"));
      if (failure === "missing-row-trial") rmSync(join(f.folder, "p512-r2-native-row.json"));
      const output = join(f.root, "public.json");
      const result = spawnSync(process.execPath, [exportScript, "cohort", output], { cwd: f.root, encoding: "utf8", windowsHide: true });
      if (failure) {
        assert.notEqual(result.status, 0);
        assert(!existsSync(output));
      } else {
        assert.equal(result.status, 0, result.stderr);
        const data = JSON.parse(readFileSync(output, "utf8"));
        assert.equal(data.runs.length, 108);
        assert.equal(data.visibleRuns.length, 48);
        assert.equal(data.pageSwitchSummary.length, 24);
        assert.equal(data.runs.reduce((sum, run) => sum + run.ms.length, 0), 360);
        assert.equal(data.visibleRuns.reduce((sum, run) => sum + run.ms.length, 0), 144);
        for (const expected of ["cold-visible", "cold-ready", "resident-visible", "resident-ready", "restore-visible", "restore-ready", "sort-up", "sort-down", "cpu-back", "cpu-out", "svc-back", "svc-out", "row"])
          assert(data.runs.some(run => run.operation === expected), `missing ${expected}`);
        for (const expected of ["cpu-back", "cpu-out", "svc-back", "svc-out"])
          assert(data.visibleRuns.some(run => run.operation === expected), `missing visibleRuns ${expected}`);
        assert(data.runs.every(run => run.visibleMs === undefined), "runs schema must remain unchanged");
        assert(data.visibleRuns.every(run => run.ms.every((v, idx) => v <= run.readyMs[idx])));
        assert(data.runs.filter(run => run.operation === "row").every(run => run.ms.length === 6));
        assert(data.runs.filter(run => run.operation !== "row").every(run => run.ms.length === 3));
        assert(data.runs.every(run => run.processCount === 140 + run.addedProcesses));
        assert.equal(data.sessions[0].environment, "QEMU/KVM Virtual Machine");
        assert(!readFileSync(output, "utf8").includes(f.root));
      }
    } finally {
      assert.equal(dirname(f.root), tmpdir());
      rmSync(f.root, { recursive: true, force: true });
    }
  });
}

test("Physical-machine 125% cohort export writes default export.json with environment and visibleRuns", () => {
  const f = fixture({ benchmarkVm: false, dpi: 120, loads: [0], rounds: 2 });
  try {
    const defaultExport = join(f.folder, "export.json");
    const result = spawnSync(process.execPath, [exportScript, "cohort"], { cwd: f.root, encoding: "utf8", windowsHide: true });
    assert.equal(result.status, 0, result.stderr);
    assert(existsSync(defaultExport));
    assert(!existsSync(join(f.root, "website/src/data/windows-expanded.json")));
    const data = JSON.parse(readFileSync(defaultExport, "utf8"));
    assert.equal(data.sessions[0].environment, "Physical PC");
    assert.equal(data.sessions[0].virtualMachine, false);
    assert.equal(data.sessions[0].dpi, 120);
    assert.deepEqual(data.sessions[0].clientDip, [1240, 800]);
    assert.deepEqual(data.sessions[0].clientPixels, [1550, 1000]);
    assert.deepEqual(data.sessions[0].desktopPixels, [3200, 1800]);
    assert.equal(data.sessions[0].refreshHz, 100);
    assert.equal(data.sessions[0].graphics, "Test Physical GPU");
    assert.equal(data.sessions[0].disk, undefined);
    assert.deepEqual(data.sessions[0].loads, [0]);
    assert.equal(data.runs.length, 52);
    assert.equal(data.visibleRuns.length, 16);
    assert.equal(data.pageSwitchSummary.length, 8);
  } finally {
    rmSync(f.root, { recursive: true, force: true });
  }
});

test("VM cohort export maps sort-a/sort-b by reference PID direction", () => {
  const f = fixture();
  try {
    for (const [id, dirA, dirB] of [["p0-r1-argus-sort", -1, 1], ["p0-r1-native-sort", 1, -1]]) {
      const path = join(f.folder, `${id}.json`);
      const report = JSON.parse(readFileSync(path, "utf8"));
      report.events = report.events.map(event => {
        if (event.event === "reference") return { ...event, directionA: dirA, directionB: dirB };
        if (event.event === "measurement") return { ...event, operation: event.ms % 2 === 0 ? "sort-a" : "sort-b" };
        return event;
      });
      writeFileSync(path, JSON.stringify(report));
    }
    const output = join(f.root, "public.json");
    const result = spawnSync(process.execPath, [exportScript, "cohort", output], { cwd: f.root, encoding: "utf8", windowsHide: true });
    assert.equal(result.status, 0, result.stderr);
    const data = JSON.parse(readFileSync(output, "utf8"));
    const argusDown = data.runs.find(run => run.id === "p0-r1-argus-sort" && run.operation === "sort-down");
    const argusUp = data.runs.find(run => run.id === "p0-r1-argus-sort" && run.operation === "sort-up");
    const nativeUp = data.runs.find(run => run.id === "p0-r1-native-sort" && run.operation === "sort-up");
    const nativeDown = data.runs.find(run => run.id === "p0-r1-native-sort" && run.operation === "sort-down");
    assert.deepEqual(argusDown.ms, [80, 82, 84]);
    assert.deepEqual(argusUp.ms, [81, 83, 85]);
    assert.deepEqual(nativeUp.ms, [80, 82, 84]);
    assert.deepEqual(nativeDown.ms, [81, 83, 85]);
  } finally {
    rmSync(f.root, { recursive: true, force: true });
  }
});

test("Benchmark CLI options and DIP scaling helpers", () => {
  assert.deepEqual(clientPixelsForDpi(96), [1240, 800]);
  assert.deepEqual(clientPixelsForDpi(120), [1550, 1000]);
  assert.deepEqual(clientPixelsForDpi(144), [1860, 1200]);
  assert(validBenchmarkCommand("bench svc 52 64 231 64 16 278 1200 444 3"));
  assert(validBenchmarkCommand("bench row 200 323 200 383 16 278 1200 478 3"));

  const vmDefault = parseBenchArgs(["vm-run-1"]);
  assert.deepEqual(vmDefault, { label: "vm-run-1", thisMachine: false, resumeLabel: null, loads: [0, 512, 1024], rounds: 2 });

  const localDefault = parseBenchArgs(["local-run-1", "--this-machine"]);
  assert.deepEqual(localDefault, { label: "local-run-1", thisMachine: true, resumeLabel: null, loads: [0], rounds: 2 });

  const custom = parseBenchArgs(["local-run-2", "--this-machine", "--loads", "0,512", "--rounds", "1", "--resume", "local-run-1"]);
  assert.deepEqual(custom, { label: "local-run-2", thisMachine: true, resumeLabel: "local-run-1", loads: [0, 512], rounds: 1 });

  assert.equal(parseBenchArgs(["local-run-3", "--this-machine", "--allow-busy"]).allowBusy, true);
  const times = (busy, idle) => ({ times: { user: busy, nice: 0, sys: 0, idle, irq: 0 } });
  assert.equal(cpuBusyPercent([times(0, 0), times(0, 0)], [times(30, 70), times(10, 90)]), 20);
  assert.equal(cpuBusyPercent([times(5, 5)], [times(5, 5)]), 0);

  assert.throws(() => parseBenchArgs(["Bad_Label"]));
  assert.throws(() => parseBenchArgs(["ok-label", "--unknown"]));
  assert.throws(() => parseBenchArgs(["ok-label", "--rounds", "3"]));
});
