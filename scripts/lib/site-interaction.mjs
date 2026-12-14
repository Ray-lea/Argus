// Turns exported interaction cohorts (scripts/export-vm-bench.mjs) into the
// website's latency data: one dataset per measured machine.
import assert from "node:assert/strict";

export const median = values => {
  const a = [...values].sort((x, y) => x - y), n = a.length;
  return n % 2 ? a[n >> 1] : (a[n / 2 - 1] + a[n / 2]) / 2;
};
const round1 = n => Math.round(n * 10) / 10;
const round2 = n => Math.round(n * 100) / 100;

// Every `ms` is the first frame with the complete target content; readyMs is
// the settled page (page switches) or the echoed keystroke (launch, restore).
export const method = {
  privileges: "Administrator",
  settings: "Dark theme; the CPU page shows overall utilization in both tools; Argus uses its process list view and Task Manager its Details page",
  clock: "From the mouse input, CreateProcess or restore request (QPC) to the matching Windows Graphics Capture frame of the target window",
  ms: "First frame that shows the complete target content: process rows with names, PIDs, CPU and memory; the CPU page with labels, grid and a data curve; the Services table. For sorting, the rows in the new PID order; for row selection, the new selected row",
  readyMs: "Page switches: the target content has settled (Argus slides a new page in over 250 ms). Launch and restore: the search box also shows a typed character",
  order: "Each trial alternates the two directions three times; Argus and Task Manager alternate between trials; two rounds",
  cold: "Start the program after all its processes have exited; the file cache stays warm",
  resident: "Start the program again while it runs: Argus hidden to the tray, Task Manager minimized",
  restore: "Restore the window after two seconds minimized",
  retries: "A trial that fails (focus lost, cleanup timeout) is repeated as a whole; failed trials are not included",
};

const operations = ["cpu-out", "cpu-back", "svc-out", "svc-back", "sort-up", "sort-down", "row", "cold", "resident", "restore"];
const pageSwitch = operation => /^(cpu|svc)-(out|back)$/.test(operation);
const cpuName = raw => raw.replace(/\((R|TM)\)/g, "").replace(/^\d+th Gen /, "").replace(/\s+/g, " ").trim();

/**
 * @param {string} id dataset id shown on the site ("idle", "busy")
 * @param {object} exported a single-session export.json
 * @param {number} preRunCpuBusyPercent whole-machine CPU load measured before the countdown
 * @param {number[]} trialCpuBusyPercent whole-machine CPU load of each completed trial
 */
export function siteDataset(id, exported, preRunCpuBusyPercent, trialCpuBusyPercent) {
  assert.equal(exported.sessions.length, 1, `${id}: expected one session`);
  assert(Number.isFinite(preRunCpuBusyPercent) && trialCpuBusyPercent.length && trialCpuBusyPercent.every(Number.isFinite), `${id}: missing CPU load`);
  const s = exported.sessions[0];
  const runs = [];
  const launches = new Map();
  // runs[] holds the settled page-switch times; visibleRuns[] the first-visible ones with readyMs.
  for (const run of exported.runs.filter(r => !pageSwitch(r.operation)).concat(exported.visibleRuns)) {
    const round = Number(/(?:^|-)r(\d)-/.exec(run.id)?.[1]);
    assert(round === 1 || round === 2, `${run.id}: unknown round`);
    const launch = /^(cold|resident|restore)-(visible|ready)$/.exec(run.operation);
    if (launch) {
      const key = `${run.id}/${launch[1]}`;
      if (!launches.has(key)) {
        launches.set(key, { tool: run.tool, operation: launch[1], round });
        runs.push(launches.get(key));
      }
      launches.get(key)[launch[2] === "visible" ? "ms" : "readyMs"] = run.ms.map(round2);
      continue;
    }
    assert(operations.includes(run.operation), `${run.id}: unknown operation ${run.operation}`);
    if (pageSwitch(run.operation)) assert(run.readyMs?.length === run.ms.length, `${run.id}: page switch without readyMs`);
    runs.push({ tool: run.tool, operation: run.operation, round, ms: run.ms.map(round2), ...(run.readyMs ? { readyMs: run.readyMs.map(round2) } : {}) });
  }
  for (const run of runs) {
    assert(run.ms?.length > 0, `${id}: ${run.tool} ${run.operation} has no samples`);
    if (run.readyMs) assert.equal(run.readyMs.length, run.ms.length);
  }
  runs.sort((a, b) => operations.indexOf(a.operation) - operations.indexOf(b.operation) || a.round - b.round || a.tool.localeCompare(b.tool));
  return {
    id,
    machine: {
      date: s.date,
      environment: s.environment,
      os: s.os,
      cpu: cpuName(s.cpu),
      logicalProcessors: s.logicalProcessors,
      memoryGiB: s.memoryGiB,
      gpu: s.graphics,
      desktopPixels: s.desktopPixels,
      displayScalePercent: Math.round(s.dpi / 96 * 100),
      refreshHz: s.refreshHz,
      clientPixels: s.clientPixels,
      cpuBusyPercent: {
        beforeRuns: round1(preRunCpuBusyPercent),
        duringTrials: {
          min: round1(Math.min(...trialCpuBusyPercent)),
          median: round1(median(trialCpuBusyPercent)),
          max: round1(Math.max(...trialCpuBusyPercent)),
        },
      },
    },
    tools: {
      argus: `${s.argusVersion} release build`,
      argusExeSHA256: s.argusSHA256,
      native: `Task Manager ${s.nativeVersion.split(" ")[0]}`,
    },
    probeSHA256: s.probeSHA256,
    runs,
  };
}

export function siteInteraction(datasets) {
  assert(datasets.length > 0);
  assert(datasets.every(d => d.tools.argusExeSHA256 === datasets[0].tools.argusExeSHA256), "every machine must run the same Argus");
  return { unit: "ms", method, datasets };
}

// Medians per operation for the console: `ms` and `readyMs` of both tools.
export function medians(dataset) {
  const by = new Map();
  for (const run of dataset.runs) {
    const op = run.operation.replace(/^sort-(up|down)$/, "sort");
    for (const [field, list] of [["ms", run.ms], ["readyMs", run.readyMs ?? []]]) {
      if (!list.length) continue;
      const key = `${op} ${field}`;
      if (!by.has(key)) by.set(key, { argus: [], native: [] });
      by.get(key)[run.tool].push(...list);
    }
  }
  return [...by].map(([key, v]) => ({ key, argus: Math.round(median(v.argus)), native: Math.round(median(v.native)), samples: [v.argus.length, v.native.length] }));
}
