import assert from "node:assert/strict";
import { test } from "node:test";
import { buildLoop } from "../lib/dev-builds.mjs";
import { holdGate } from "../lib/dev-hold.mjs";

/** A promise resolved from outside. */
function gateway() {
  let open;
  const passed = new Promise((resolve) => (open = resolve));
  return { passed, open };
}
/** Lets everything that can go on without outside help do so. */
const settle = async () => {
  for (let n = 0; n < 20; n++) await Promise.resolve();
};

/** A loop whose compiler and instances the test controls; `events` says what it did. */
function harness(options = {}) {
  const events = [];
  const compiles = [];
  const instances = [];
  const waits = [];
  let hash = 0;
  const loop = buildLoop({
    compile: () => {
      events.push("compile");
      const step = gateway();
      compiles.push(step);
      return step.passed;
    },
    fingerprint: async () => String(hash),
    start: () => {
      const child = { exitCode: null, name: `instance ${instances.length + 1}` };
      instances.push(child);
      events.push(`start ${child.name}`);
      return child;
    },
    ask: (child) => events.push(`ask ${child.name}`),
    changed: () => void loop.build(),
    kept: () => events.push("kept"),
    failed: (error) => events.push(`failed: ${error.message}`),
    sleep: () => {
      const step = gateway();
      waits.push(step);
      return step.passed;
    },
    ...options,
  });
  return {
    loop,
    events,
    compiles,
    instances,
    waits,
    /** Ends build `n` (from 1) with a program unlike the ones before. */
    async finish(n, succeeded = true) {
      hash++;
      compiles[n - 1].open(succeeded);
      await settle();
    },
    /** Lets every wait for an instance pass once. */
    async tick() {
      for (const step of waits.splice(0)) step.open();
      await settle();
    },
  };
}

test("a preparation failure leaves the current instance running", async () => {
  const run = harness({
    prepare: async (hash) => {
      if (hash === "2") throw new Error("failed to prepare the copy");
    },
  });
  void run.loop.build();
  await run.finish(1);
  void run.loop.build();
  await run.finish(2);
  assert.deepEqual(run.events, ["compile", "start instance 1", "compile", "failed: failed to prepare the copy"]);
  assert.equal(run.instances[0].exitCode, null);
});

test("a build replaces the instance once that has exited", async () => {
  const run = harness();
  void run.loop.build();
  await run.finish(1);
  assert.deepEqual(run.events, ["compile", "start instance 1"]);

  void run.loop.build();
  await run.finish(2);
  await run.tick();
  assert.deepEqual(run.events.slice(2), ["compile", "ask instance 1"], "it still runs");
  run.instances[0].exitCode = 0;
  await run.tick();
  assert.deepEqual(run.events.slice(4), ["start instance 2"]);

  // Changes during a build are built once after it.
  void run.loop.build();
  void run.loop.build();
  void run.loop.build();
  await run.finish(3, false);
  assert.deepEqual(run.events.slice(5), ["compile", "compile"], "a failed build keeps the instance");
});

test("a change queued behind a build waits for a hold that began meanwhile", async (context) => {
  context.mock.timers.enable({ apis: ["setInterval"] });
  let hold = null;
  let gate;
  const run = harness({ changed: () => gate.changed() });
  gate = holdGate({ active: () => hold, build: () => void run.loop.build(), report: (state) => run.events.push(state ? "held" : "released"), poll: 1000 });

  gate.changed();
  gate.changed();
  assert.deepEqual(run.events, ["compile"], "the second change is queued");
  hold = { until: 1, reason: "" };
  await run.finish(1);
  assert.deepEqual(run.events, ["compile", "start instance 1", "held"], "the build under way ends as before");
  context.mock.timers.tick(5000);
  await settle();
  assert.equal(run.events.length, 3, "nothing is built during the hold");
  hold = null;
  context.mock.timers.tick(1000);
  await settle();
  assert.deepEqual(run.events.slice(3), ["released", "compile"], "built once after it");
  gate.stop();
});

test("closing while an instance is being replaced starts no other", async () => {
  const run = harness();
  void run.loop.build();
  await run.finish(1);
  void run.loop.build();
  await run.finish(2);
  assert.equal(run.events.at(-1), "ask instance 1");

  // Ctrl+C: both the build and the closing now wait for the same instance.
  let closed = null;
  void run.loop.close().then((exited) => (closed = exited));
  run.instances[0].exitCode = 0;
  await run.tick();
  assert.equal(closed, true, "the instance that was asked has exited");
  assert.equal(run.instances.length, 1, "no instance is started that nothing would end");
  void run.loop.build();
  await settle();
  assert.equal(run.compiles.length, 2, "a closed loop builds nothing more");
});

test("closing during the compiler or the fingerprint starts nothing", async () => {
  const early = harness();
  void early.loop.build();
  assert.equal(await early.loop.close(), true, "nothing runs yet");
  await early.finish(1);
  assert.deepEqual(early.events, ["compile"]);

  const reading = gateway();
  const late = harness({ fingerprint: () => reading.passed });
  void late.loop.build();
  await late.finish(1);
  await late.loop.close();
  reading.open("a build");
  await settle();
  assert.deepEqual(late.events, ["compile"]);
});

test("an instance that does not exit is kept, and a step that throws is reported", async () => {
  const stuck = harness({ patience: 2 });
  void stuck.loop.build();
  await stuck.finish(1);
  void stuck.loop.build();
  await stuck.finish(2);
  await stuck.tick();
  await stuck.tick();
  assert.deepEqual(stuck.events.slice(3), ["ask instance 1", "kept"]);

  // As when another cargo writes the program that is read or copied here:
  // the loop goes on, and the next change is built.
  let locked = true;
  const run = harness({
    fingerprint: async () => {
      if (locked) throw new Error("locked");
      return "a build";
    },
  });
  void run.loop.build();
  await run.finish(1);
  assert.deepEqual(run.events, ["compile", "failed: locked"]);
  locked = false;
  void run.loop.build();
  await run.finish(2);
  assert.deepEqual(run.events.slice(2), ["compile", "start instance 1"]);
});
