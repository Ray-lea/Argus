import assert from "node:assert/strict";
import { test } from "node:test";
import { spawnSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";

const fixtures = resolve(import.meta.dirname, "../../tools/window-probe/fixtures");

// Generated test data is committed; an edit to one side alone must not pass.
for (const generator of ["history.mjs", "history-picker.mjs"])
  test(`${generator} writes what is committed`, () => {
    const result = spawnSync(process.execPath, [resolve(fixtures, generator), "--check"], { encoding: "utf8" });
    assert.equal(result.status, 0, result.stdout + result.stderr);
  });

// process-watch.mjs writes its fixture and steps under target/, so nothing
// committed compares them: it must still run, and a fixture carries no
// command out, so each `resolve` makes up the command the interface sent from
// its arguments. They must be that whole action, as the step before reads it
// (`watchAction`), or the instance refuses the answer.
test("process-watch.mjs answers the watch actions the interface sends", () => {
  const cwd = mkdtempSync(join(tmpdir(), "argus-process-watch-"));
  try {
    const result = spawnSync(process.execPath, [resolve(fixtures, "process-watch.mjs")], { cwd, encoding: "utf8" });
    assert.equal(result.status, 0, result.stdout + result.stderr);
    const fixture = JSON.parse(readFileSync(join(cwd, "target/process-watch.json"), "utf8"));
    assert.equal(fixture.snapshot.processes.length, 1);
    const { steps } = JSON.parse(readFileSync(join(cwd, "target/process-watch-steps.json"), "utf8"));
    let sent = null;
    let answered = 0;
    for (const step of steps) {
      const resolved = step.control?.resolve;
      if (resolved?.command === "watch_process") {
        const action = resolved.args?.action;
        assert.equal(typeof action?.op, "string", `a watch_process answer without its action: ${JSON.stringify(resolved.args)}`);
        assert.equal(typeof resolved.args.generation, "number");
        if (sent && sent.op === action.op) {
          assert.deepEqual(action, sent, `the answer to ${action.op} carries another action than the interface sent`);
          answered++;
        }
        sent = null;
      }
      const expected = Object.entries(step.expect ?? {}).filter(([path]) => path.startsWith("watchAction."));
      if (expected.length) sent = Object.fromEntries(expected.map(([path, value]) => [path.slice("watchAction.".length), value]));
    }
    // start, selectRun, stop and delete.
    assert.equal(answered, 4);
  } finally {
    rmSync(cwd, { recursive: true, force: true });
  }
});
