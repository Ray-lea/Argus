import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { resolve } from "node:path";
import test from "node:test";
import { repeatUntil, waitForLayout } from "../lib/perf-steps.mjs";

test("an early final timer does not repeat the first resize", async () => {
  let elapsed = 0;
  const sent = [];
  const steps = [{ probe: "size 3840 2160 px", waitMs: 25 }, { waitMs: 1000 }];
  await repeatUntil(steps, 35, item => sent.push(item), async ms => {
    assert(sent.length <= 2, "the first resize ran again");
    elapsed += sent.length === 2 ? ms - 0.25 : ms;
  }, () => elapsed);
  assert(elapsed < 35);
  assert.deepEqual(sent, steps);
});

test("waiting for a control reply counts toward the step and phase deadlines", async () => {
  let elapsed = 0;
  const times = [];
  const steps = [{ waitMs: 10 }, { waitMs: 20 }];
  await repeatUntil(steps, 30, async () => {
    times.push(elapsed);
    elapsed += 12;
  }, async ms => { elapsed += ms; }, () => elapsed);
  assert.deepEqual(times, [0, 12]);
  assert.equal(elapsed, 30);
});

test("an inspection waits for its own response when a label is reused", async () => {
  const events = [{ event: "ui-layout", label: "small" }];
  let polls = 0;
  const ok = await waitForLayout(events, events.length, "small", () => false, async () => {
    polls++;
    events.push({ event: "ui-layout", label: polls === 1 ? "large" : "small" });
  });
  assert.equal(ok, true);
  assert.equal(polls, 2);
  assert.equal(await waitForLayout(events, events.length, "large", () => true, () => assert.fail()), false);
});

test("every benchmark scenario has valid phases and passive pointer or wheel repeats", () => {
  const scenarios = resolve(import.meta.dirname, "../../tools/window-probe/scenarios");
  const files = readdirSync(scenarios).filter((name) => name.endsWith(".json"));
  assert(files.length >= 7);
  for (const name of files) {
    const phases = JSON.parse(readFileSync(resolve(scenarios, name), "utf8"));
    assert(Array.isArray(phases) && phases.length > 0, `${name}: phases`);
    for (const phase of phases) {
      assert(/^[a-z0-9-]+$/.test(phase.name ?? ""), `${name}: invalid phase name ${phase.name}`);
      if (phase.seconds !== undefined) assert(Number.isFinite(phase.seconds) && phase.seconds > 0, `${name}: ${phase.name} duration`);
      for (const step of phase.repeat ?? []) {
        const app = step.app ?? {};
        if (app.wheel || app.hover || app.move || app.pointerMove)
          assert.equal(app.passive, true, `${name} (${phase.name}): pointer/wheel repeat must set passive: true`);
      }
    }
  }
});
