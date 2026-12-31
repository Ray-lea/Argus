import assert from "node:assert/strict";
import { test } from "node:test";
import { readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";
import { aboutOf, expectedSeconds, missingText, parseShard, parseSteps, pickFrames, refusals, resizes, runOptions, runSeconds, settles, shard, stepAudits, summary, unlike, unmet, unwanted, verdict } from "../lib/ui-shots.mjs";
import { outdatedSize, windowProbe } from "../lib/window-probe.mjs";

test("inspections can require several parts of a changing text", () => {
  const expectContains = { "state.copy": ["CPU: 23%", "--export metrics.csv"] };
  const step = { inspect: "layout", expectContains };
  assert.doesNotThrow(() => parseSteps([step]));
  assert.deepEqual(missingText({ state: { copy: "CPU: 23%\nReport.exe --export metrics.csv" } }, expectContains), []);
  assert.deepEqual(missingText({ state: { copy: "CPU: 7.5%\nReport.exe --export metrics.csv" } }, expectContains),
    ['state.copy: missing "CPU: 23%"']);
  assert.deepEqual(missingText({}, expectContains), ["state.copy: expected text"]);
  assert.throws(() => parseSteps([{ expectContains }]), /expectContains needs inspect/);
  for (const invalid of [{}, [], { copy: [] }, { copy: [""] }, { copy: [123] }])
    assert.throws(() => parseSteps([{ ...step, expectContains: invalid }]), /expectContains maps paths/);
});

test("results name each inspection and every image a run wrote", () => {
  const steps = parseSteps([
    { capture: "start" },
    { inspect: "layout", label: "open", wait: 100 },
    { crop: { from: "start", name: "zoom", region: [0, 0, 10, 10] } },
    { captureWindow: { name: "desk", class: "Zed::Window" } },
    { capture: "never" },
  ]);
  // The run stopped at the last step: it has no result and wrote no image.
  const results = [{ step: 1 }, { step: 2, label: "open", inspect: { event: "ui-layout", label: "open", state: { page: 1 } } }, { step: 3 }, { step: 4 }];
  assert.deepEqual(summary(steps, results), {
    inspections: { open: { event: "ui-layout", label: "open", state: { page: 1 } } },
    captures: ["start.png", "zoom.png", "desk.png"],
  });
});

test("a worktree without a probe uses the main checkout's", () => {
  const root = "D:\\work\\target\\worktrees\\a";
  const main = () => "D:\\work";
  const own = "D:\\work\\target\\worktrees\\a\\target\\release\\argus-window-probe.exe";
  const theirs = "D:\\work\\target\\release\\argus-window-probe.exe";
  assert.deepEqual(windowProbe(undefined, { root, main, exists: (path) => path === theirs }), { path: theirs, shared: true });
  assert.deepEqual(windowProbe(undefined, { root, main, exists: () => true }), { path: own, shared: false });
  // Neither exists: the worktree's own path, for the message that asks to build it.
  assert.deepEqual(windowProbe(undefined, { root, main, exists: () => false }), { path: own, shared: false });
  assert.deepEqual(windowProbe(undefined, { root, main: () => null, exists: () => false }), { path: own, shared: false });
  assert.deepEqual(windowProbe("probe.exe", { root, main, exists: () => false }), { path: `${root}\\probe.exe`, shared: false });
});

test("a probe that sizes in physical pixels is asked to be rebuilt", () => {
  assert.equal(outdatedSize({ event: "started", logicalSize: true }, "probe.exe"), null);
  assert.match(outdatedSize({ event: "started", jobCommitLimit: 1 }, "D:\\work\\probe.exe"), /D:\\work\\probe\.exe predates .*node scripts\/build\.mjs --probe/);
  assert.match(outdatedSize(undefined, "probe.exe"), /predates/);
});

test("steps are checked before the window starts", () => {
  assert.throws(() => parseSteps({}), /array/);
  assert.throws(() => parseSteps([{ click: "x" }]), /unknown "click"/);
  assert.throws(() => parseSteps([{ expect: { a: 1 } }]), /expect needs inspect/);
  assert.throws(() => parseSteps([{ crop: { from: "later", name: "c", region: [0, 0, 1, 1] } }]), /earlier capture/);
  assert.throws(() => parseSteps([{ probe: "stop" }]), /other than stop/);
  for (const probe of ["size 720", "size 720 560 dip", "size 720.5 560", "size 0 560", "size 720 560px"])
    assert.throws(() => parseSteps([{ probe }]), /size takes a width and a height/, probe);
  assert.deepEqual(parseSteps([{ probe: "size 720 560" }, { probe: "size 1240 800 px" }]).map(resizes), [true, true]);
  assert.throws(() => parseSteps([{ capture: "a" }, { crop: { from: "a", name: "c", region: [0, 0, 1.5, 1] } }]), /whole pixels/);
  const [inspect, , sheet] = parseSteps([
    { inspect: "menu", expect: { "state.open": true } },
    { record: { name: "drag", ms: 800 } },
    { sheet: { name: "s", from: "drag", region: [0, 0, 10, 10] } },
  ]);
  assert.equal(inspect.label, "step-1");
  assert.deepEqual([sheet.sheet.columns, sheet.sheet.scale, sheet.sheet.every, sheet.sheet.limit], [1, 1, 1, 40]);
});

test("expectations read dotted paths and compare whole values", () => {
  const event = { state: { focus: { in: "submenu", item: { label: "CPU", checked: true } }, items: ["a", "b"] } };
  assert.deepEqual(unmet(event, { "state.focus.in": "submenu", "state.items.1": "b", "state.focus.item": { label: "CPU", checked: true } }), []);
  assert.deepEqual(unmet(event, { "state.focus.in": "menu", "state.missing": 1 }), [
    'state.focus.in: expected "menu", got "submenu"',
    "state.missing: expected 1, got undefined",
  ]);
});

test("a value that must have changed is compared with the one it must not be", () => {
  const event = { state: { scroll: { y: -120 } }, settingsTop: 0 };
  assert.deepEqual(unwanted(event, { "state.scroll.y": 0 }), []);
  assert.deepEqual(unwanted(event, { settingsTop: 0, "state.scroll.y": 0 }), ["settingsTop: must not be 0"]);
  assert.throws(() => parseSteps([{ expectNot: { a: 1 } }]), /expectNot needs inspect/);
  assert.equal(parseSteps([{ inspect: "layout", expectNot: { settingsTop: 0 } }])[0].label, "step-1");
});

test("a value that must not have changed is compared with an earlier inspection", () => {
  const earlier = new Map([["folded", { state: { visible: [{ width: 456 }] } }]]);
  assert.deepEqual(unlike({ state: { visible: [{ width: 456 }] } }, { "state.visible.0.width": "folded" }, earlier), []);
  assert.deepEqual(unlike({ state: { visible: [{ width: 464 }] } }, { "state.visible.0.width": "folded" }, earlier), [
    "state.visible.0.width: expected 456 as in folded, got 464",
  ]);
  // A path the earlier inspection does not have is no agreement.
  assert.deepEqual(unlike({}, { "state.missing": "folded" }, earlier), ["state.missing: expected undefined as in folded, got undefined"]);
  assert.throws(() => parseSteps([{ expectSame: { a: "x" } }]), /expectSame needs inspect/);
  assert.throws(() => parseSteps([{ inspect: "columns", label: "later", expectSame: { a: "later" } }]), /earlier inspection/);
  const steps = parseSteps([
    { inspect: "columns", label: "folded" },
    { inspect: "columns", label: "expanded", expectSame: { "state.visible.0.width": "folded" } },
  ]);
  assert.deepEqual(steps[1].expectSame, { "state.visible.0.width": "folded" });
});

test("a steps file may say what it is for", () => {
  assert.equal(aboutOf([{ wait: 1 }]), "");
  assert.equal(aboutOf({ steps: [] }), "");
  assert.equal(aboutOf({ about: "  Checks the header menu.  ", steps: [] }), "Checks the header menu.");
  assert.throws(() => aboutOf({ about: "", steps: [] }), /non-empty text/);
  assert.throws(() => aboutOf({ about: ["a"], steps: [] }), /non-empty text/);
});

test("a sheet keeps the last frame and spreads a long recording", () => {
  assert.deepEqual(pickFrames(10, 4, 40), [0, 4, 8, 9]);
  assert.deepEqual(pickFrames(0, 4, 40), []);
  const spread = pickFrames(200, 1, 5);
  assert.deepEqual(spread, [0, 50, 100, 149, 199]);
});

test("a drag spells out hover, press, even moves and release", () => {
  const steps = parseSteps([{ drag: { at: "header:cpu", dx: 100, steps: 4, interval: 20 }, record: { name: "d", ms: 500 }, wait: 900 }]);
  assert.deepEqual(
    steps.map((step) => step.control.pointer),
    [
      { at: "header:cpu", event: "hover" },
      { event: "down", dx: 0, dy: 0 },
      { event: "move", dx: 25, dy: 0 },
      { event: "move", dx: 50, dy: 0 },
      { event: "move", dx: 75, dy: 0 },
      { event: "move", dx: 100, dy: 0 },
      { event: "up", dx: 100, dy: 0 },
    ],
  );
  assert.equal(steps[1].record.name, "d");
  assert.equal(steps.at(-1).wait, 900);
  assert.throws(() => parseSteps([{ drag: { at: "x" }, capture: "c" }]), /combines only/);
});

test("a steps file states what its run needs", () => {
  assert.deepEqual(runOptions([{ wait: 1 }]), { live: false, audit: true, env: {}, parity: {}, settings: {}, files: {} });
  assert.deepEqual(runOptions({ steps: [] }), { live: false, audit: true, env: {}, parity: {}, settings: {}, files: {} });
  assert.deepEqual(runOptions({ run: { live: true, audit: false, env: { ARGUS_TEST_BACKDROP_BUILD: "22000" } }, steps: [] }), {
    live: true,
    audit: false,
    env: { ARGUS_TEST_BACKDROP_BUILD: "22000" },
    parity: {},
    settings: {},
    files: {},
  });
  assert.deepEqual(runOptions({ run: { parity: { ARGUS_TABLE_ROWS: "component" } }, steps: [] }).parity, { ARGUS_TABLE_ROWS: "component" });
  assert.deepEqual(runOptions({ run: { settings: { desktopMonitor: { enabled: true } } }, steps: [] }).settings, { desktopMonitor: { enabled: true } });
  assert.throws(() => runOptions({ run: { settings: [] } }), /run.settings is an object/);
  assert.throws(() => runOptions({ run: { parity: { TABLE_ROWS: "component" } } }), /run.parity: TABLE_ROWS must be an ARGUS_ switch/);
  assert.throws(() => runOptions({ run: { parity: ["ARGUS_X"] } }), /run.parity maps names to values/);
  assert.throws(() => runOptions({ run: { env: { PATH: "x" } } }), /ARGUS_ switch/);
  assert.throws(() => runOptions({ run: { env: { ARGUS_X: 1 } } }), /string value/);
  assert.deepEqual(runOptions({ run: { files: { "plugins/a.b": "x.json", "mark.pending": null } }, steps: [] }).files, { "plugins/a.b": "x.json", "mark.pending": null });
  for (const path of ["../a", "a/../b", "/a", "C:/a", "a//b", "a\\b", ""]) assert.throws(() => runOptions({ run: { files: { [path]: null } } }), /not a path below/, path);
  assert.throws(() => runOptions({ run: { files: { a: 1 } } }), /comes from a file or is null/);
  assert.throws(() => runOptions({ run: { release: true } }), /unknown "release"/);
  assert.throws(() => runOptions({ run: { live: "yes" } }), /true or false/);
  assert.throws(() => runOptions({ run: { audit: "no" } }), /true or false/);
});

test("a listed failure is expected, and its passing is not", () => {
  assert.deepEqual(verdict(true, undefined), { result: "passed", unexpected: false });
  assert.deepEqual(verdict(false, undefined), { result: "failed", unexpected: true });
  assert.deepEqual(verdict(false, "menu moved"), { result: "known failure", unexpected: false, known: "menu moved" });
  assert.deepEqual(verdict(true, "menu moved"), { result: "fixed", unexpected: true });
});

test("the run lasts as long as its waits and recordings", () => {
  assert.equal(runSeconds(parseSteps([{ wait: 2000 }, { record: { name: "r", ms: 1500 } }])), 67);
});

test("what the instance refused of a fixture or a control fails the run", () => {
  assert.deepEqual(refusals([{ event: "ui-settled", label: "start" }, { event: "ui-layout", label: "x" }]), []);
  assert.deepEqual(
    refusals([
      { event: "ui-control-refused", control: "data", key: "privileges", reason: "name" },
      { event: "ui-control-refused", control: "fixture", key: "updates", reason: "field", detail: "notes" },
      { event: "ui-control-refused", control: "hold", command: "set_priority" },
    ]),
    ['data refused "privileges" (name)', 'fixture refused "updates" (field: notes)', 'hold refused "set_priority"'],
  );
});

test("steps settle after what can change the window, with a fixture or where they ask", () => {
  const [control, waited, inspect, quiet, asked] = parseSteps([
    { control: { page: "about" } },
    { wait: 300 },
    { inspect: "layout", label: "x" },
    { control: { keys: ["down"] }, settle: false },
    { capture: "c", settle: true },
  ]);
  assert.equal(settles(control, false), true);
  assert.equal(settles(waited, false), true);
  assert.equal(settles(inspect, false), false);
  assert.equal(settles(quiet, false), false);
  assert.equal(settles(control, true), false, "live data keeps the window busy");
  assert.equal(settles(asked, true), true);
  assert.throws(() => parseSteps([{ wait: 1, settle: "yes" }]), /settle is true or false/);
  // A drag keeps its pace: only the hover before it and the release settle.
  const drag = parseSteps([{ drag: { at: "header:cpu", dx: 10, steps: 2 } }]);
  assert.deepEqual(drag.map((step) => settles(step, false)), [true, false, false, false, true]);
});

test("text audit runs after settled captures or explicit audit:true steps", () => {
  assert.throws(() => parseSteps([{ capture: "a", audit: "no" }]), /audit is true or false/);
  const fixtureSteps = parseSteps([
    { control: { page: "settings" }, capture: "main" },
    { captureWindow: { name: "desk", class: "Zed::Window" } },
    { control: { page: "about" }, capture: "skipped", audit: false },
    { control: { page: "history" }, audit: true },
    { control: { keys: ["down"] }, settle: false, capture: "mid-motion" },
    { captureFlyout: "still-moving" },
    { wait: 200, captureFlyout: "settled-flyout" },
    { control: { hold: { command: "find_lockers" } }, settle: false, audit: true, capture: "spinning" },
  ]);
  assert.deepEqual(stepAudits(fixtureSteps, false), [
    { label: "main", capture: "main", mainCapture: true },
    { label: "desk", capture: "desk", mainCapture: false },
    null,
    { label: "step-4", capture: null, mainCapture: false },
    null,
    null,
    { label: "settled-flyout", capture: "settled-flyout", mainCapture: false },
    { label: "spinning", capture: "spinning", mainCapture: true },
  ]);

  const liveSteps = parseSteps([
    { wait: 500, capture: "busy" },
    { wait: 500, settle: true, capture: "settled" },
    { wait: 500, audit: true },
    { wait: 500, settle: true, audit: true },
  ]);
  assert.deepEqual(stepAudits(liveSteps, true), [
    null,
    { label: "settled", capture: "settled", mainCapture: true },
    null,
    { label: "step-4", capture: null, mainCapture: false },
  ]);
});

test("the parts of a run hold every step file once, in order, and take about as long", () => {
  const directory = join(import.meta.dirname, "../../tools/window-probe/steps");
  const names = readdirSync(directory).filter((name) => name.endsWith(".json")).map((name) => name.slice(0, -5)).sort();
  const seconds = Object.fromEntries(
    names.map((name) => {
      const plan = JSON.parse(readFileSync(join(directory, `${name}.json`), "utf8"));
      return [name, expectedSeconds(parseSteps(Array.isArray(plan) ? plan : plan.steps))];
    }),
  );
  for (const count of [1, 2, 3, 5]) {
    const parts = Array.from({ length: count }, (_, i) => shard(seconds, i + 1, count));
    assert.deepEqual(parts.flat().sort(), names, `${count} parts`);
    for (const part of parts) assert.deepEqual(part, [...part].sort());
    const totals = parts.map((part) => part.reduce((sum, name) => sum + seconds[name], 0));
    assert(Math.max(...totals) - Math.min(...totals) <= Math.max(...Object.values(seconds)), `${count} parts: ${totals.map(Math.round)} s`);
  }
  // More parts than files: the last ones have nothing to do.
  assert.deepEqual(shard({ a: 1 }, 2, 2), []);
});

test("equal files are shared out the same way on every runner", () => {
  const seconds = { d: 1, b: 1, a: 1, c: 4 };
  assert.deepEqual(shard(seconds, 1, 2), ["c"]);
  assert.deepEqual(shard(seconds, 2, 2), ["a", "b", "d"]);
});

test("a part is written K/N", () => {
  assert.deepEqual(parseShard("2/3"), [2, 3]);
  for (const text of ["0/3", "4/3", "1", "1/0", "a/b", "", undefined]) assert.throws(() => parseShard(text), /not a part/, String(text));
});
