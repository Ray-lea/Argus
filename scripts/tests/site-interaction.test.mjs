import assert from "node:assert/strict";
import test from "node:test";
import { medians, siteDataset, siteInteraction } from "../lib/site-interaction.mjs";

const session = {
  date: "2026-12-11", environment: "Physical PC", os: "Windows 11 26H2 (26300.1)", cpu: "13th Gen Intel(R) Core(TM) i5-13500HX",
  logicalProcessors: 20, memoryGiB: 96, graphics: "Contoso GPU", desktopPixels: [3200, 1800], dpi: 120, refreshHz: 100,
  clientPixels: [1550, 1000], argusVersion: "0.8.0", argusSHA256: "a".repeat(64), nativeVersion: "10.0.26100.1 (WinBuild)", probeSHA256: "b".repeat(64),
};
const exported = {
  sessions: [session],
  runs: [
    { id: "r1-argus-cold", tool: "argus", operation: "cold-visible", ms: [700.123] },
    { id: "r1-argus-cold", tool: "argus", operation: "cold-ready", ms: [850] },
    // A settled page switch: replaced by the first-visible entry below.
    { id: "p0-r2-argus-cpu", tool: "argus", operation: "cpu-out", ms: [240] },
    { id: "p0-r2-native-sort", tool: "native", operation: "sort-up", ms: [900, 800] },
    { id: "p0-r2-argus-sort", tool: "argus", operation: "sort-down", ms: [50] },
  ],
  visibleRuns: [{ id: "p0-r2-argus-cpu", tool: "argus", operation: "cpu-out", ms: [30], readyMs: [240] }],
};

test("a cohort becomes one dataset: first-visible times, paired launch phases, machine and load", () => {
  const set = siteDataset("busy", exported, 60.64, [50, 70, 90]);
  assert.equal(set.machine.cpu, "Intel Core i5-13500HX");
  assert.equal(set.machine.displayScalePercent, 125);
  assert.deepEqual(set.machine.cpuBusyPercent, { beforeRuns: 60.6, duringTrials: { min: 50, median: 70, max: 90 } });
  assert.equal(set.tools.native, "Task Manager 10.0.26100.1");
  assert.deepEqual(set.runs.map(r => [r.operation, r.round, r.ms, r.readyMs]), [
    ["cpu-out", 2, [30], [240]],
    ["sort-up", 2, [900, 800], undefined],
    ["sort-down", 2, [50], undefined],
    ["cold", 1, [700.12], [850]],
  ]);
  assert.deepEqual(medians(set).find(row => row.key === "sort ms"), { key: "sort ms", argus: 50, native: 850, samples: [1, 2] });
});

test("datasets must come from the same Argus build", () => {
  const a = siteDataset("idle", exported, 8, [10]);
  const b = siteDataset("busy", { ...exported, sessions: [{ ...session, argusSHA256: "c".repeat(64) }] }, 60, [70]);
  assert.equal(siteInteraction([a]).datasets.length, 1);
  assert.throws(() => siteInteraction([a, b]), /same Argus/);
});

test("a page switch without its settled time is rejected", () => {
  const broken = { ...exported, visibleRuns: [{ id: "p0-r1-argus-svc", tool: "argus", operation: "svc-out", ms: [30] }] };
  assert.throws(() => siteDataset("idle", broken, 8, [10]), /readyMs/);
});
