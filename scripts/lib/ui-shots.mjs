// Steps for scripts/ui-shots.mjs, checked before anything starts.
import assert from "node:assert/strict";
import { isDeepStrictEqual } from "node:util";

/** Inspections: the test control that asks, and the event that answers. */
export const INSPECTIONS = {
  columns: ["inspectColumns", "ui-process-columns"],
  menu: ["inspectMenu", "ui-menu"],
  layout: ["inspectLayout", "ui-layout"],
  charts: ["inspectLayout", "ui-chart-states"],
  vitals: ["inspectVitals", "ui-vitals"],
};

const KINDS = ["note", "control", "probe", "record", "wait", "settle", "inspect", "expect", "expectNot", "expectSame", "expectContains", "capture", "captureFlyout", "captureWindow", "audit", "crop", "sheet"];
const CHANGES_WINDOW = ["control", "probe", "record", "wait"];
const NAME = /^[\w.-]+$/;

/**
 * A pointer drag spelled out: hover over `at`, press, move by `dx`, `dy` in
 * `steps` even steps `interval` ms apart, release. A `record` on the drag
 * starts with the press. Presses act only with a fixture. The pointer keeps
 * its pace: only the hover before and the release settle.
 */
function expandDrag({ drag, ...rest }, where) {
  assert(drag && typeof drag.at === "string", `${where}: drag needs at`);
  const { at, dx = 0, dy = 0, steps = 20, interval = 30 } = drag;
  assert(Number.isInteger(steps) && steps > 0, `${where}: drag steps must be a whole number`);
  const pointer = (event, fraction) => ({ pointer: { event, dx: dx * fraction, dy: dy * fraction } });
  return [
    { control: { pointer: { at, event: "hover" } }, wait: 150 },
    { control: pointer("down", 0), wait: 80, settle: false, ...(rest.record ? { record: rest.record } : {}) },
    ...Array.from({ length: steps }, (_, i) => ({ control: pointer("move", (i + 1) / steps), wait: interval, settle: false })),
    { control: pointer("up", 1), ...(rest.wait ? { wait: rest.wait } : {}) },
  ];
}

/**
 * Whether the script waits for the instance to settle after a step: after
 * anything that can change the window (a control, a probe command, a
 * recording or a wait), and only with a fixture, unless the step says. With
 * live data, samples and moving curves keep a window busy: steps there settle
 * only where they ask to.
 */
export function settles(step, live) {
  if (typeof step.settle === "boolean") return step.settle;
  return !live && CHANGES_WINDOW.some((kind) => kind in step);
}

/**
 * For each step, the `inspectText` target `{ label, capture, mainCapture }` or `null`.
 * Under a fixture (`!live`), the instance settles at start and after every window-changing
 * step unless `settle: false`, so bare capture or `audit: true` steps while settled are
 * audited too. A fixture step with `settle: false` that says `audit: true` is audited
 * all the same: it does not wait for what keeps moving on purpose (a held request's
 * spinner). Under live data, only steps with `settle: true` are audited.
 */
export function stepAudits(steps, live) {
  let windowSettled = !live;
  return steps.map((step, index) => {
    const didSettle = settles(step, live);
    const changes = CHANGES_WINDOW.some((kind) => kind in step);
    if (!live) {
      if (didSettle) windowSettled = true;
      else if (step.settle === false && changes) windowSettled = false;
    }
    const settledForAudit = live ? didSettle : step.settle !== false && windowSettled;
    const forced = !live && step.settle === false && step.audit === true;
    if ((!settledForAudit && !forced) || step.audit === false) return null;
    const capture = step.capture ?? step.captureFlyout ?? step.captureWindow?.name ?? null;
    if (capture) return { label: capture, capture, mainCapture: Boolean(step.capture) };
    if (step.audit === true) return { label: `step-${index + 1}`, capture: null, mainCapture: false };
    return null;
  });
}

/**
 * Whether a step resizes the window with the probe's `size`: logical pixels
 * like the file's `window`, which only a probe that says `logicalSize` takes.
 */
export function resizes(step) {
  return /^size\b/.test(step.probe ?? "");
}

const region = (value, where) => {
  assert(
    Array.isArray(value) && value.length === 4 && value.every((n) => Number.isInteger(n) && n >= 0),
    `${where}: region must be [x, y, width, height] in whole pixels`,
  );
  return value;
};

/**
 * Checks every step and fills in defaults. A step may combine kinds; they run
 * in the order of `KINDS` (control, then probe, record, wait, inspect, …).
 */
export function parseSteps(value) {
  assert(Array.isArray(value), "steps must be an array");
  const captures = new Set();
  const recordings = new Set();
  const inspected = new Set();
  const expanded = value.flatMap((raw, index) => {
    if (!raw || typeof raw !== "object" || !("drag" in raw)) return [raw];
    const extra = Object.keys(raw).filter((key) => !["drag", "record", "wait", "note"].includes(key));
    assert(extra.length === 0, `step ${index + 1}: a drag combines only with record, wait and note`);
    return expandDrag(raw, `step ${index + 1}`).map((step, i) => (i === 0 && raw.note ? { note: raw.note, ...step } : step));
  });
  return expanded.map((raw, index) => {
    const where = `step ${index + 1}`;
    assert(raw && typeof raw === "object" && !Array.isArray(raw), `${where} must be an object`);
    for (const key of Object.keys(raw)) assert(KINDS.includes(key) || key === "label", `${where}: unknown "${key}"`);
    if ("label" in raw) assert("inspect" in raw && NAME.test(raw.label), `${where}: label names an inspection`);
    const step = { ...raw };
    if ("control" in step) assert(step.control && typeof step.control === "object", `${where}: control must be an object`);
    if ("probe" in step) assert(typeof step.probe === "string" && !/^(stop|record)\b/.test(step.probe), `${where}: probe takes a command other than stop or record`);
    if (resizes(step))
      assert(/^size [1-9]\d* [1-9]\d*( px)?$/.test(step.probe), `${where}: size takes a width and a height in logical pixels, or in physical ones followed by px`);
    if ("wait" in step) assert(Number.isFinite(step.wait) && step.wait >= 0, `${where}: wait is milliseconds`);
    if ("settle" in step) assert(typeof step.settle === "boolean", `${where}: settle is true or false`);
    if ("audit" in step) assert(typeof step.audit === "boolean", `${where}: audit is true or false`);
    if ("inspect" in step) {
      assert(step.inspect in INSPECTIONS, `${where}: inspect one of ${Object.keys(INSPECTIONS).join(", ")}`);
      step.label ??= `step-${index + 1}`;
    }
    if ("expect" in step) {
      assert("inspect" in step, `${where}: expect needs inspect`);
      assert(step.expect && typeof step.expect === "object", `${where}: expect maps paths to values`);
    }
    if ("expectNot" in step) {
      assert("inspect" in step, `${where}: expectNot needs inspect`);
      assert(step.expectNot && typeof step.expectNot === "object", `${where}: expectNot maps paths to values`);
    }
    if ("expectContains" in step) {
      assert("inspect" in step, `${where}: expectContains needs inspect`);
      const checks = step.expectContains;
      const message = `${where}: expectContains maps paths to non-empty lists of text`;
      assert(checks && typeof checks === "object" && !Array.isArray(checks) && Object.keys(checks).length, message);
      for (const parts of Object.values(checks)) {
        assert(Array.isArray(parts) && parts.length && parts.every((part) => typeof part === "string" && part.length), message);
      }
    }
    // Values that must not have changed since an earlier inspection, whatever
    // they are on this machine (widths follow the fonts Windows has).
    if ("expectSame" in step) {
      assert("inspect" in step, `${where}: expectSame needs inspect`);
      assert(step.expectSame && typeof step.expectSame === "object", `${where}: expectSame maps paths to labels`);
      for (const label of Object.values(step.expectSame))
        assert(inspected.has(label), `${where}: expectSame names an earlier inspection, not ${JSON.stringify(label)}`);
    }
    if ("inspect" in step) inspected.add(step.label);
    if ("capture" in step) {
      assert(NAME.test(step.capture), `${where}: capture names a file`);
      captures.add(step.capture);
    }
    // A tray flyout of the instance instead of its main window.
    if ("captureFlyout" in step) {
      assert(NAME.test(step.captureFlyout), `${where}: captureFlyout names a file`);
      captures.add(step.captureFlyout);
    }
    // Another visible window of the instance, by class and part of its title:
    // the desktop monitor ("Zed::Window"), the taskbar stand-in ("ArgusTestTaskbar").
    if ("captureWindow" in step) {
      const window = step.captureWindow;
      assert(window && NAME.test(window.name ?? ""), `${where}: captureWindow needs a name`);
      assert(typeof window.class === "string" && window.class, `${where}: captureWindow needs a class`);
      captures.add(window.name);
    }
    if ("record" in step) {
      const record = step.record;
      assert(record && NAME.test(record.name ?? ""), `${where}: record needs a name`);
      assert(Number.isInteger(record.ms) && record.ms > 0, `${where}: record needs ms`);
      if (record.crop) region(record.crop, where);
      recordings.add(record.name);
    }
    if ("crop" in step) {
      const crop = step.crop;
      assert(captures.has(crop?.from), `${where}: crop takes an earlier capture`);
      assert(NAME.test(crop.name ?? ""), `${where}: crop needs a name`);
      region(crop.region, where);
      crop.scale ??= 1;
    }
    if ("sheet" in step) {
      const sheet = step.sheet;
      assert(NAME.test(sheet?.name ?? ""), `${where}: sheet needs a name`);
      const from = sheet.from;
      assert(
        (typeof from === "string" && recordings.has(from)) || (Array.isArray(from) && from.length > 0 && from.every((name) => captures.has(name))),
        `${where}: sheet takes an earlier recording, or earlier captures`,
      );
      region(sheet.region, where);
      sheet.columns ??= 1;
      sheet.scale ??= 1;
      sheet.every ??= 1;
      sheet.limit ??= 40;
    }
    return step;
  });
}

/**
 * What a steps file is for, from its `about` text: what it checks, which
 * controls and inspection fields it relies on. An array of steps has none.
 */
export function aboutOf(plan) {
  if (Array.isArray(plan) || plan.about === undefined) return "";
  assert(typeof plan.about === "string" && plan.about.trim(), "about must be a non-empty text");
  return plan.about.trim();
}

/**
 * What a steps file needs to run at all, from its optional `run` object:
 * `live` for real data instead of the fixture, `env` for switches of the test
 * instance (names starting with `ARGUS_`, so a steps file cannot redirect
 * anything else). Stated in the file, a run needs no remembered flags.
 * `parity` names switches under which every capture must come out the same:
 * scripts/ui-steps.mjs then runs the steps a second time with them set and
 * compares the two runs pixel by pixel. `settings` are saved settings the
 * instance starts with (top-level keys, over the ones every run writes and
 * the fixture's): what a start makes of them is checked this way.
 */
export function runOptions(plan) {
  const run = Array.isArray(plan) ? {} : (plan.run ?? {});
  assert(run && typeof run === "object" && !Array.isArray(run), "run must be an object");
  for (const key of Object.keys(run)) assert(["live", "env", "parity", "settings", "files", "audit"].includes(key), `run: unknown "${key}"`);
  assert(run.live === undefined || typeof run.live === "boolean", "run.live is true or false");
  assert(run.audit === undefined || typeof run.audit === "boolean", "run.audit is true or false");
  const settings = run.settings ?? {};
  assert(settings && typeof settings === "object" && !Array.isArray(settings), "run.settings is an object of settings");
  const files = run.files ?? {};
  assert(files && typeof files === "object" && !Array.isArray(files), "run.files maps paths to files");
  for (const [to, from] of Object.entries(files)) {
    assert(/^[\w-][\w.-]*(\/[\w-][\w.-]*)*$/.test(to), `run.files: ${to} is not a path below the data folder`);
    assert(from === null || typeof from === "string", `run.files: ${to} comes from a file or is null`);
  }
  const switches = (key) => {
    const value = run[key] ?? {};
    assert(value && typeof value === "object" && !Array.isArray(value), `run.${key} maps names to values`);
    for (const [name, text] of Object.entries(value)) assert(/^ARGUS_[A-Z0-9_]+$/.test(name) && typeof text === "string", `run.${key}: ${name} must be an ARGUS_ switch with a string value`);
    return value;
  };
  return { live: run.live === true, audit: run.audit !== false, env: switches("env"), parity: switches("parity"), settings, files };
}

/**
 * How a step file's run counts in the suite. `known` is the reason the file is
 * listed as failing, if it is: such a failure is expected, and its passing is
 * as much news as an unlisted failure, because the list is then out of date.
 */
export function verdict(passed, known) {
  if (passed) return known ? { result: "fixed", unexpected: true } : { result: "passed", unexpected: false };
  return known ? { result: "known failure", unexpected: false, known } : { result: "failed", unexpected: true };
}

/** The value at a dotted path; numeric segments index arrays. */
export function valueAt(object, path) {
  return path.split(".").reduce((value, key) => value?.[key], object);
}

/** What an inspected event fails of its expectations, as messages. */
export function unmet(event, expect) {
  return Object.entries(expect)
    .filter(([path, want]) => !isDeepStrictEqual(valueAt(event, path), want))
    .map(([path, want]) => `${path}: expected ${JSON.stringify(want)}, got ${JSON.stringify(valueAt(event, path))}`);
}

/** Check stable parts of text that also holds varying readings or a timestamp. */
export function missingText(event, expectContains) {
  return Object.entries(expectContains).flatMap(([path, parts]) => {
    const text = valueAt(event, path);
    if (typeof text !== "string") return [`${path}: expected text`];
    return parts.filter((part) => !text.includes(part)).map((part) => `${path}: missing ${JSON.stringify(part)}`);
  });
}

/**
 * Which values an inspected event must not have turned out to hold, as
 * messages: for a state that has to have changed from a known one (a list
 * that must have scrolled away from 0) when the new value is not known.
 */
export function unwanted(event, expectNot) {
  return Object.entries(expectNot)
    .filter(([path, value]) => isDeepStrictEqual(valueAt(event, path), value))
    .map(([path, value]) => `${path}: must not be ${JSON.stringify(value)}`);
}

/**
 * Which values an inspected event fails to share with earlier inspections,
 * as messages: `expectSame` maps a path to the label of the inspection whose
 * value at the same path it must equal; `earlier` holds the events by label.
 */
export function unlike(event, expectSame, earlier) {
  return Object.entries(expectSame)
    .map(([path, label]) => [path, label, valueAt(earlier.get(label), path), valueAt(event, path)])
    .filter(([, , want, got]) => want === undefined || !isDeepStrictEqual(got, want))
    .map(([path, label, want, got]) => `${path}: expected ${JSON.stringify(want)} as in ${label}, got ${JSON.stringify(got)}`);
}

/**
 * What the instance refused of what it was given, as messages: an entry of
 * the fixture or of a `data` control it could not take (`key`), or a command
 * of a `hold` or `resolve` it could not build (`command`). The steps after
 * such a refusal ran without it, so the run fails even where they passed.
 */
export function refusals(events) {
  return events
    .filter((event) => event.event === "ui-control-refused")
    .map(({ control, key, command, reason, detail }) => {
      const why = [reason, detail].filter(Boolean).join(": ");
      return `${control} refused ${JSON.stringify(key ?? command)}${why ? ` (${why})` : ""}`;
    });
}

/** Which of `count` frames a sheet shows: every `every`th, the last always, at most `limit`. */
export function pickFrames(count, every, limit) {
  const picked = [];
  for (let i = 0; i < count; i += Math.max(1, every)) picked.push(i);
  if (count > 0 && picked.at(-1) !== count - 1) picked.push(count - 1);
  if (picked.length <= limit) return picked;
  // Too many: spread `limit` of them evenly, keeping the first and last.
  return Array.from({ length: limit }, (_, i) => picked[Math.round((i * (picked.length - 1)) / (limit - 1))]);
}

/**
 * How long the probe lets the test run: every wait and recording, room for
 * each step to settle, and to start and stop.
 */
export function runSeconds(steps) {
  const ms = steps.reduce((sum, step) => sum + (step.wait ?? 0) + (step.record?.ms ?? 0) + 1500, 0);
  return Math.ceil(ms / 1000) + 60;
}

/**
 * How long a run of the steps takes, in seconds, to share the step files out
 * evenly. Fitted to 126 runs of the nightly: nearly all of it is waiting.
 */
export function expectedSeconds(steps) {
  return steps.reduce((sum, step) => sum + ((step.wait ?? 0) + (step.record?.ms ?? 0)) / 1000 + 0.15, 2.5);
}

/** `K/N`, the Kth of N parts, as [K, N]. */
export function parseShard(text) {
  const [, index, count] = (/^(\d+)\/(\d+)$/.exec(text ?? "") ?? []).map(Number);
  if (!(index >= 1 && index <= count)) throw new Error(`"${text}" is not a part such as 2/3`);
  return [index, count];
}

/**
 * The names in part `index` (from 1) of `count`, in order: the longest first,
 * each goes to the part that has the least to do so far. Every name is in
 * exactly one part, and each part works that out for itself.
 */
export function shard(seconds, index, count) {
  const parts = Array.from({ length: count }, () => ({ seconds: 0, names: [] }));
  const byName = (a, b) => (a < b ? -1 : 1);
  for (const name of Object.keys(seconds).sort((a, b) => seconds[b] - seconds[a] || byName(a, b))) {
    const least = parts.reduce((least, part) => (part.seconds < least.seconds ? part : least));
    least.seconds += seconds[name];
    least.names.push(name);
  }
  return parts[index - 1].names.sort(byName);
}

/**
 * What a run produced, by name, for results.json: the answer of each labelled
 * inspection (`inspections[label]`) and the image files written, in order.
 * Steps after one that failed produced nothing and have no result.
 */
export function summary(steps, results) {
  const inspections = {};
  for (const result of results) if (result.label && result.inspect) inspections[result.label] = result.inspect;
  const captures = [];
  for (const step of steps.slice(0, results.length))
    for (const name of [step.capture, step.captureFlyout, step.captureWindow?.name, step.crop?.name, step.sheet?.name])
      if (name) captures.push(`${name}.png`);
  return { inspections, captures };
}
