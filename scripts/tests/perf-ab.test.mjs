import assert from "node:assert/strict";
import { test } from "node:test";
import { assignments, compare, format, phaseFigures, sides } from "../lib/perf-ab.mjs";

// A perf-native result with one phase: `cycles` spent over ten seconds and `frames` presented.
function result(cycles, frames, extra = {}) {
  const mark = (tag, total, qpc100ns) => ({ event: "mark", tag, qpc100ns, processes: [{ pid: 7, created: 10, cpuCycles: total * 0.75 }, { pid: 12, created: 20, cpuCycles: total * 0.25 }] });
  return {
    events: [mark("0-scroll-begin", 1e9, 1000), mark("0-scroll-end", 1e9 + cycles, 2000), { event: "sample" }, ...(extra.draws ?? [])],
    summaries: [
      { tag: "0-scroll", durationMs: 10000, observedFrames: frames, presentedFps: frames / 10, systemBusyPercent: 30, cpuMsPerSecond: cycles / 3e7, uiThreadCpuMsPerSecond: null, gpuBusiestEnginePercent: 1.5, privateMiB: 180, frameP95Ms: 9, ...extra },
    ],
  };
}

test("figures come from the marks and the phase summary", () => {
  const [phase] = phaseFigures(result(12e9, 1200));
  assert.equal(phase.phase, "0-scroll");
  assert.equal(phase.busy, 30);
  assert.equal(phase.figures.mcyclesPerFrame, 10);
  assert.equal(phase.figures.mcyclesPerSecond, 1200);
  assert.equal(phase.figures.cpuMsPerSecond, 400);
  assert.equal(phase.figures.uiThreadCpuMsPerSecond, null);
  // Without capture there are no frames to count by.
  const [blind] = phaseFigures(result(12e9, null, { presentedFps: null, frameP95Ms: null }));
  assert.equal(blind.figures.mcyclesPerFrame, null);
  assert.equal(blind.figures.mcyclesPerSecond, 1200);
  // Draw times only with a frame trace, and only those inside the phase.
  assert.equal(phase.figures.drawP50Ms, null);
  const draw = (atQpc, totalUs) => ({ event: "frame-phases", atQpc, totalUs });
  const [traced] = phaseFigures(result(12e9, 1200, { draws: [draw(900, 90000), draw(1000, 2300), draw(1500, 2100), draw(1600, 2500), draw(1700, 8000), draw(2000, 2200), draw(2100, 70000)] }));
  assert.equal(traced.figures.drawP50Ms, 2.3);
  assert.equal(traced.figures.drawP90Ms, 2.5);
});

test("a missing cycle counter at either mark excludes only the cycle figures", () => {
  const base = phaseFigures(result(1e9, 100));
  for (const index of [0, 1]) {
    const run = result(1e9, 100);
    run.events[index].processes[1].cpuCycles = null;
    const fresh = phaseFigures(run);
    assert.equal(fresh[0].figures.mcyclesPerFrame, null);
    assert.equal(fresh[0].figures.mcyclesPerSecond, null);
    const [phase] = compare([{ base, new: fresh }]);
    assert.equal(phase.rows.find((row) => row.key === "mcyclesPerSecond").pairs, 0);
    assert.equal(phase.rows.find((row) => row.key === "cpuMsPerSecond").pairs, 1);
  }

  const idle = result(0, 100);
  for (const mark of idle.events.slice(0, 2)) mark.processes[1].cpuCycles = 0;
  assert.equal(phaseFigures(idle)[0].figures.mcyclesPerSecond, 0);
});

test("cycle deltas need the same processes at both marks, in any order", () => {
  const run = result(1e9, 100);
  const end = run.events[1].processes;
  const figures = () => phaseFigures(run)[0].figures;
  end.reverse();
  assert.equal(figures().mcyclesPerFrame, 10);
  const exited = end.pop();
  assert.equal(figures().mcyclesPerFrame, null);
  assert.equal(figures().cpuMsPerSecond, run.summaries[0].cpuMsPerSecond);
  end.push({ ...exited, pid: 42 });
  assert.equal(figures().mcyclesPerSecond, null);
  end[1] = { ...exited, created: 30 };
  assert.equal(figures().mcyclesPerSecond, null);
});

test("a row that some pairs are missing from says how many it covers", () => {
  const pair = (fresh, missing = false) => {
    const run = result(fresh, 1200);
    if (missing) run.events[1].processes.pop();
    return { base: phaseFigures(result(12e9, 1200)), new: phaseFigures(run) };
  };
  const text = (...pairs) => format(compare(pairs)).join("\n");
  const partial = text(pair(9e9), pair(9e9, true), pair(9e9));
  assert.match(partial, /Mcycles\/frame .*all lower \(2 of 3\)$/m);
  assert.match(partial, /Mcycles\/s .*all lower \(2 of 3\)$/m);
  assert.match(partial, /private MiB .*equal$/m);
  assert.match(text(pair(9e9, true), pair(9e9)), /Mcycles\/s .* lower \(1 of 2\)$/m);
  assert.match(text(pair(9e9), pair(15e9), pair(9e9, true)), /Mcycles\/s .*1 lower, 1 higher \(2 of 3\)$/m);
  assert.match(text(pair(9e9), pair(9e9)), /Mcycles\/s .*all lower$/m);
  assert.match(text(pair(9e9, true)), /Mcycles\/s\s+-\s+-$/m);
});

test("end-of-phase memory covers the job across adapters and preserves missing readings", () => {
  const run = result(100, 10, { privateWorkingSetMiB: 32 });
  const mark = run.events[1];
  const memory = () => phaseFigures(run)[0].figures;
  assert.equal(memory().privateWorkingSetMiB, 32);
  assert.equal(memory().gpuLocalMiB, null);
  mark.gpu = {
    status: 0,
    gpuDedicated: { pid_7_luid_a: 1048576, pid_7_luid_b: 524288, pid_12_luid_b: 2097152, pid_70_luid_a: 4194304 },
    gpuShared: { pid_12_luid_a: 0 },
  };
  assert.equal(memory().gpuLocalMiB, 3.5);
  assert.equal(memory().gpuNonLocalMiB, 0);
  mark.gpu.gpuShared = { error: 1 };
  assert.equal(memory().gpuNonLocalMiB, null);
  mark.gpu.gpuShared = {};
  assert.equal(memory().gpuNonLocalMiB, null);
  mark.gpu.status = 1;
  assert.equal(memory().gpuLocalMiB, null);
});

test("sides take turns and assignments split at the first equals sign", () => {
  assert.deepEqual([sides(0), sides(1), sides(2)], [["base", "new"], ["new", "base"], ["base", "new"]]);
  assert.deepEqual(assignments(["ARGUS_TABLE_ROWS=component", "A=b=c", "EMPTY="]), { ARGUS_TABLE_ROWS: "component", A: "b=c", EMPTY: "" });
  assert.throws(() => assignments(["NOVALUE"]), /NAME=VALUE/);
});

test("a zero baseline still contributes to direction, but has no percentage change", () => {
  const pair = (a, b) => ({
    base: phaseFigures(result(1e9, 100, { gpuBusiestEnginePercent: a })),
    new: phaseFigures(result(1e9, 100, { gpuBusiestEnginePercent: b })),
  });
  const report = compare([pair(0, 2)]);
  const gpu = (phases) => phases[0].rows.find((row) => row.key === "gpuBusiestEnginePercent");
  assert.equal(gpu(report).higher, 1);
  assert.equal(gpu(report).change, null);
  assert.match(format(report).join("\n"), /GPU busiest engine %.*higher/m);
  const mixed = gpu(compare([pair(0, 2), pair(2, 1), pair(0, 0)]));
  assert.deepEqual([mixed.higher, mixed.lower, mixed.change], [1, 1, -0.5]);
});

test("pairs are compared by the median of their changes", () => {
  const pair = (base, fresh, frames = [1200, 1200]) => ({ base: phaseFigures(result(base, frames[0])), new: phaseFigures(result(fresh, frames[1])) });
  const [phase] = compare([pair(12e9, 9e9), pair(10e9, 8e9), pair(12e9, 9.6e9)]);
  const row = (key) => phase.rows.find((entry) => entry.key === key);
  assert.equal(phase.pairs, 3);
  assert.equal(phase.unmatched, 0);
  assert.deepEqual(phase.busy, [30, 30]);
  const frame = row("mcyclesPerFrame");
  assert.equal(frame.base, 10);
  assert.equal(frame.new, 7.5);
  assert.ok(Math.abs(frame.change + 0.2) < 1e-9 && Math.abs(frame.least + 0.25) < 1e-9 && Math.abs(frame.most + 0.2) < 1e-9);
  assert.deepEqual([frame.lower, frame.higher, frame.pairs], [3, 0, 3]);
  assert.equal(row("uiThreadCpuMsPerSecond").pairs, 0);
  assert.deepEqual([row("privateMiB").change, row("privateMiB").lower, row("privateMiB").higher], [0, 0, 0]);

  const text = format([phase]).join("\n");
  assert.match(text, /0-scroll {2}\(3 pairs; system 30-30% busy\)/);
  assert.match(text, /Mcycles\/frame\s+10\.00\s+7\.50\s+-20\.0%\s+-25\.0% … -20\.0%\s+all lower/);
  assert.match(text, /UI thread ms\/s\s+-\s+-$/m);
  assert.match(text, /private MiB\s+180\.0\s+180\.0\s+\+0\.0%\s+\+0\.0% … \+0\.0%\s+equal/);
  // One pair has nothing to agree with.
  assert.match(format(compare([pair(12e9, 9e9)])).join("\n"), /Mcycles\/s\s+1200\s+900\s+-25\.0%\s+-25\.0% … -25\.0%\s+lower$/m);
});

test("the frame rate tolerance includes both endpoints", () => {
  const pair = (frames) => ({ base: phaseFigures(result(12e9, 600)), new: phaseFigures(result(12e9, frames)) });
  for (const frames of [540, 660]) {
    const [phase] = compare([pair(frames)]);
    assert.equal(phase.unmatched, 0);
    assert.equal(phase.rows.find((entry) => entry.key === "mcyclesPerFrame").pairs, 1);
  }
  const [outside] = compare([pair(539), pair(661)]);
  assert.equal(outside.unmatched, 2);
  assert.equal(outside.rows.find((entry) => entry.key === "mcyclesPerFrame").pairs, 0);
  assert.equal(outside.rows.find((entry) => entry.key === "mcyclesPerSecond").pairs, 2);
});

test("a pair with unmatched frame rates is left out of per-frame figures only", () => {
  const pair = (base, fresh, frames) => ({ base: phaseFigures(result(base, frames[0])), new: phaseFigures(result(fresh, frames[1])) });
  const [phase] = compare([pair(12e9, 9e9, [1200, 1200]), pair(12e9, 9e9, [1200, 1500])]);
  assert.equal(phase.unmatched, 1);
  assert.equal(phase.rows.find((entry) => entry.key === "mcyclesPerFrame").pairs, 1);
  assert.equal(phase.rows.find((entry) => entry.key === "mcyclesPerSecond").pairs, 2);
  assert.match(format([phase]).join("\n"), /1 with frame rates more than 10% apart/);
  // A disagreement shows as such.
  const [mixed] = compare([pair(10e9, 9e9, [1200, 1200]), pair(10e9, 11e9, [1200, 1200])]);
  assert.match(format([mixed]).join("\n"), /Mcycles\/s\s+1000\s+1000\s+\+0\.0%\s+-10\.0% … \+10\.0%\s+1 lower, 1 higher/);
});
