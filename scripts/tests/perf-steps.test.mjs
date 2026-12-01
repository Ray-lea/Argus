import assert from "node:assert/strict";
import test from "node:test";
import { repeatUntil, waitForLayout } from "../lib/perf-steps.mjs";

test("an early final timer does not repeat the first resize", async () => {
  let elapsed = 0;
  const sent = [];
  const steps = [{ probe: "size 3840 2160", waitMs: 25 }, { waitMs: 1000 }];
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
