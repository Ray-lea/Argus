// Generate perf-native scenarios for window-size handoffs and real-clock aging.
import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, resolve } from "node:path";

const [mode, file, count] = process.argv.slice(2);
const resizing = mode === "resize" || mode === "resize-cpu";
assert(file && (resizing || ["restore", "pages", "idle", "churn"].includes(mode)),
  "usage: node chart-memory.mjs resize|resize-cpu|restore|pages|idle|churn OUTPUT.json [resize cycles]");
const cycles = Number(count ?? 10);
assert(Number.isInteger(cycles) && cycles >= 1 && cycles <= 100 && (!count || resizing),
  "cycles must be an integer from 1 to 100 in resize mode");
const processes = { page: "processes", view: "apps", details: "closed", motion: "fluid" };
const cpu = { page: "performance", device: "cpu", cpuMode: "overall", motion: "fluid" };
const tick = () => ({ app: { sample: { at: 0, set: {} } }, waitMs: 1000 });
const mark = name => ({ probe: `mark ${name}`, waitMs: 50 });
const inspect = label => ({ app: { inspectLayout: label }, waitMs: 50 });

function resize() {
  const state = mode === "resize-cpu" ? cpu : processes;
  const repeat = [];
  for (let i = 1; i <= cycles; i++) {
    // Physical pixels: the same surfaces at any display scale.
    repeat.push({ probe: "size 3840 2160 px", waitMs: 100 }, ...Array.from({ length: 6 }, tick),
      inspect(`large-${i}`), mark(`large-${i}`), { probe: "size 1240 800 px", waitMs: 100 });
    for (let s = 1; s <= 30; s++) {
      repeat.push(tick());
      if ([1, 10, 30].includes(s)) repeat.push(mark(`small-${i}-${s}s`));
    }
    repeat.push(inspect(`small-${i}`));
  }
  // Allow for probe and timer latency across hundreds of controls. The last
  // 30-second mark is required even on a runner under load.
  const seconds = Math.ceil(repeat.reduce((n, step) => n + step.waitMs, 0) / 1000 * 1.1) + 3;
  // perf-native cycles repeat arrays until the time limit. Hold at the small
  // size after completing the last cycle, even when the duration rounds up.
  repeat.push({ waitMs: seconds * 1000 });
  return [{ name: "cold", state, seconds: 5, repeat: [tick()] },
    { name: "resize", state, seconds, repeat },
    { name: "tray", hidden: true, state: {}, seconds: 5 },
    { name: "restored", state, seconds: 5, repeat: [tick()] }];
}

function pages() {
  return [processes, cpu, { ...cpu, cpuMode: "logical" }, { page: "settings", motion: "off" }]
    .map((state, i) => ({ name: ["processes", "cpu", "logical", "settings"][i], state,
      seconds: 8, repeat: [tick()] }));
}

function restore() {
  const repeat = [
    mark("before-hide"), { probe: "close", waitMs: 4000 }, inspect("tray-hidden"),
    { probe: "show", waitMs: 1000 }, inspect("tray-restored"),
    ...Array.from({ length: 11 }, (_, i) => ({ ...tick(), probe: `mark after-show-${i + 1}` })),
    inspect("notice-expired"), { waitMs: 25000 },
  ];
  return [{ name: "active", state: processes, seconds: 8, repeat: [tick()] },
    { name: "restore", state: processes, seconds: 22, repeat }];
}

function age() {
  // Live sampling and history writing continue on the normal clock. Both
  // cohorts return to the same list before recording their checkpoints.
  const list = { ...processes, view: "list" };
  const repeat = mode === "idle" ? [{ waitMs: 30000 }] : [
    { app: { ...cpu, cpuMode: "logical" }, waitMs: 5000 },
    { app: { ...list, details: "open", selectRow: 1 }, waitMs: 5000 },
    { app: list, waitMs: 20000 },
  ];
  let previous = 0;
  return [6, 30, 120].flatMap(minutes => {
    const seconds = (minutes - previous) * 60 - 10;
    previous = minutes;
    return [{ name: `${mode}-${minutes}m`, state: list, seconds, repeat },
      { name: `list-${minutes}m`, state: list, seconds: 4 }];
  });
}

const output = resolve(file);
mkdirSync(dirname(output), { recursive: true });
const phases = resizing ? resize() : mode === "pages" ? pages() : mode === "restore" ? restore() : age();
writeFileSync(output, JSON.stringify(phases, null, 2));
