// Runs the step files in tools/window-probe/steps/ via scripts/ui-shots.mjs
// and writes target/native-validation/steps/summary.json. Options, parity
// runs, and known failures: docs/development/gpui/verification.md#运行全部步骤文件.
//
//   node scripts/ui-steps.mjs [NAME…] [--release | --executable PATH] [--probe PATH]
//     [--language TAG] [--theme dark|light] [--skip-recordings] [--parity-tolerance N]
//     [--no-audit] [--audit-report-only] [--shard K/N] [--list]
import { spawn } from "node:child_process";
import { existsSync, mkdirSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { resolve } from "node:path";
import assert from "node:assert/strict";
import { parityDifferences } from "./lib/capture-pixels.mjs";
import { formatStaleAllowFailure, loadAllowlist, scanLogFile, staleGlobalAllowEntries } from "./lib/ui-audit.mjs";
import { aboutOf, expectedSeconds, parseShard, parseSteps, runOptions, runSeconds, shard, verdict } from "./lib/ui-shots.mjs";

const root = resolve(import.meta.dirname, "..");
process.chdir(root);
const argv = process.argv.slice(2);
const FLAGS = ["--release", "--no-audit", "--audit-report-only"];
const PASSED = ["--executable", "--probe", "--language", "--theme"];
const passed = [];
const names = [];
let language = "zh-CN";
let parityTolerance = 0;
let part = null;
for (let i = 0; i < argv.length; i++) {
  if (FLAGS.includes(argv[i])) passed.push(argv[i]);
  else if (PASSED.includes(argv[i])) {
    const flagName = argv[i];
    const value = argv[++i];
    if (flagName === "--language" && value) language = value;
    passed.push(flagName, value);
  } else if (argv[i] === "--parity-tolerance") parityTolerance = Number(argv[++i]);
  else if (argv[i] === "--shard") part = parseShard(argv[++i]);
  else if (argv[i] !== "--list" && argv[i] !== "--skip-recordings") names.push(argv[i]);
}
assert(Number.isInteger(parityTolerance) && parityTolerance >= 0 && parityTolerance < 255, "--parity-tolerance is a whole channel difference");
const skipRecordings = argv.includes("--skip-recordings");
const directory = "tools/window-probe/steps";
const all = readdirSync(directory).filter((name) => name.endsWith(".json")).map((name) => name.slice(0, -5)).sort();
for (const name of names) assert(all.includes(name), `${name}: no such step file in ${directory}`);
const readPlan = (name) => JSON.parse(readFileSync(`${directory}/${name}.json`, "utf8"));
const stepsOf = (plan) => parseSteps(Array.isArray(plan) ? plan : plan.steps);

/** What a step file adds to a part of the run: nothing when it is skipped, both runs when it has a parity run. */
function share(name) {
  const plan = readPlan(name);
  const steps = stepsOf(plan);
  if (skipRecordings && steps.some((step) => step.record)) return 0;
  return expectedSeconds(steps) * (Object.keys(runOptions(plan).parity).length ? 2 : 1);
}
const selected = names.length ? names : all;
const chosen = part ? shard(Object.fromEntries(selected.map((name) => [name, share(name)])), ...part) : selected;
// Only a run of every file can tell which allowlist entries under `*` are stale.
const complete = names.length === 0 && !part;
const known = JSON.parse(readFileSync("tools/window-probe/known-failures.json", "utf8"));
for (const name of Object.keys(known)) assert(all.includes(name), `known-failures.json: ${name} is not a step file`);
const allowlist = loadAllowlist("tools/window-probe/audit-allow.json", { stepFiles: all });

if (argv.includes("--list")) {
  for (const name of chosen) {
    const about = aboutOf(readPlan(name));
    console.log(`${name}${known[name] ? `  (known failure: ${known[name]})` : ""}\n    ${about || "(no description)"}`);
  }
  process.exit(0);
}

const folder = (label) => resolve("target/native-validation", label);
const copy = (label) => resolve(folder(label), "argus.exe");

/** One run of a step file under a label; resolves to the lines of its failure, none when it passed. */
async function run(label, file, limit, { executable, env = {}, audit = true } = {}) {
  // An executable given here stands before the caller's own, so that it is the one taken.
  // The copies are kept for the parity runs, which reuse the first, and removed below.
  // Those compare pixels only: the first run audited the same screens.
  const args = ["scripts/ui-shots.mjs", label, file, ...(executable ? ["--executable", executable] : []), "--keep-executable", ...(audit ? [] : ["--no-audit"]), ...passed];
  const child = spawn(process.execPath, args, { windowsHide: true, stdio: ["ignore", "pipe", "pipe"], env: { ...process.env, ...env } });
  let stderr = "";
  child.stdout.resume();
  child.stderr.on("data", (chunk) => (stderr += chunk));
  const timer = setTimeout(() => child.kill(), limit);
  const code = await new Promise((done) => child.on("exit", (status) => done(status ?? -1)));
  clearTimeout(timer);
  return code === 0 ? [] : stderr.trim().split(/\r?\n/).filter(Boolean).slice(-8);
}

/** The second run under the file's parity switches, and the comparison of the two; resolves to failure lines. */
async function parity(name, file, limit, switches) {
  const spelled = Object.entries(switches).map(([key, value]) => `${key}=${value}`).join(" ");
  // Both sides run the copy the first run took: the development script may rebuild the program meanwhile.
  const executable = copy(`steps-${name}`);
  const labels = { ours: [`steps-${name}`], theirs: [] };
  const used = [];
  for (let attempt = 1; attempt <= 2; attempt++) {
    const suffix = attempt === 1 ? "" : `-${attempt}`;
    if (attempt > 1) {
      const again = `steps-${name}${suffix}`;
      used.push(again);
      const failed = await run(again, file, limit, { executable, audit: false });
      if (failed.length) return failed;
      labels.ours.push(again);
    }
    const other = `steps-${name}-parity${suffix}`;
    used.push(other);
    const failed = await run(other, file, limit, { executable, env: switches, audit: false });
    if (failed.length) return [`with ${spelled}:`, ...failed];
    labels.theirs.push(other);
    const { compared, differ, missing } = parityDifferences(labels.ours.map(folder), labels.theirs.map(folder), parityTolerance);
    if (!differ.length && !missing.length) {
      for (const label of used) rmSync(copy(label), { force: true, maxRetries: 5, retryDelay: 200 });
      const same = parityTolerance ? `within ${parityTolerance}` : "identical";
      console.log(`    ${compared} captures ${same} with ${spelled}${attempt > 1 ? " (some only on the second attempt)" : ""}`);
      return [];
    }
    if (attempt === 2) {
      for (const label of used) rmSync(copy(label), { force: true, maxRetries: 5, retryDelay: 200 });
      return [
        ...differ.map((entry) => `${entry.name} differs with ${spelled}: ${entry.error ?? `${entry.changedPixels} pixels, largest difference ${entry.maxChannelDelta}, box ${JSON.stringify(entry.box)}`}`),
        ...missing.map((entry) => `${entry} was not captured with ${spelled}`),
      ];
    }
  }
  return [];
}

// One at a time: test windows share the screen, the pointer position and the
// machine's load, and a recording under load drops frames.
const outcomes = [];
const collectedReports = [];
for (const name of chosen) {
  const file = `${directory}/${name}.json`;
  const plan = readPlan(name);
  const steps = stepsOf(plan);
  if (skipRecordings && steps.some((step) => step.record)) {
    outcomes.push({ name, result: "skipped", unexpected: false, reason: "records frames" });
    console.log(`${"skipped".padEnd(14)} ${name} (records frames)`);
    continue;
  }
  const limit = (runSeconds(steps) + 120) * 1000;
  const switches = runOptions(plan).parity;
  const started = Date.now();
  let failures = await run(`steps-${name}`, file, limit);
  if (!failures.length && Object.keys(switches).length) failures = await parity(name, file, limit, switches);
  // Each run works on its own copy of the executable; fifty of them are gigabytes.
  rmSync(copy(`steps-${name}`), { force: true, maxRetries: 5, retryDelay: 200 });
  const findingsPath = resolve(folder(`steps-${name}`), "findings.json");
  let findings = null;
  if (existsSync(findingsPath)) {
    const report = JSON.parse(readFileSync(findingsPath, "utf8"));
    findings = {
      errors: report.errors?.length ?? 0,
      allowed: report.allowed?.length ?? 0,
      notes: report.notes?.length ?? 0,
      stale: report.stale?.length ?? 0,
      audit: report.audit ?? "off",
    };
    const logs = scanLogFile(resolve(folder(`steps-${name}`), "logs", "argus.log"));
    collectedReports.push({ name, ...report, logs });
  }
  const outcome = {
    name,
    ...verdict(failures.length === 0, known[name]),
    seconds: Math.round((Date.now() - started) / 1000),
    failures,
    ...(findings ? { findings } : {}),
  };
  outcomes.push(outcome);
  console.log(`${outcome.result.padEnd(14)} ${name} (${outcome.seconds} s)${failures.length ? `\n    ${failures.join("\n    ")}` : ""}`);
}

const totals = collectedReports.reduce(
  (acc, report) => ({
    errors: acc.errors + (report.errors?.length ?? 0),
    allowed: acc.allowed + (report.allowed?.length ?? 0),
    notes: acc.notes + (report.notes?.length ?? 0),
    stale: acc.stale + (report.stale?.length ?? 0),
  }),
  { errors: 0, allowed: 0, notes: 0, stale: 0 },
);
const staleGlobal = complete ? staleGlobalAllowEntries(allowlist, collectedReports, { language }) : [];

const output = resolve("target/native-validation/steps");
mkdirSync(output, { recursive: true });
writeFileSync(
  resolve(output, "summary.json"),
  JSON.stringify({ arguments: argv, ...(part ? { shard: part.join("/") } : {}), outcomes, findings: totals, ...(complete ? { stale: staleGlobal } : {}) }, null, 2),
);
const count = (result) => outcomes.filter((outcome) => outcome.result === result).length;
console.log(`${outcomes.length} step files: ${count("passed")} passed, ${count("failed")} failed, ${count("known failure")} known failures, ${count("fixed")} listed as failing but passed${count("skipped") ? `, ${count("skipped")} skipped` : ""}`);
const withFindings = outcomes.filter((o) => o.findings && (o.findings.errors || o.findings.allowed || o.findings.notes));
for (const outcome of withFindings) {
  const f = outcome.findings;
  console.log(`findings       ${outcome.name}: ${f.errors} errors, ${f.allowed} allowed, ${f.notes} notes`);
}
console.log(`findings total: ${totals.errors} errors, ${totals.allowed} allowed, ${totals.notes} notes (${withFindings.length}/${collectedReports.length} files)`);
if (complete) {
  console.log(`global allowlist (*): ${(allowlist["*"] ?? []).length} entries, ${staleGlobal.length} stale`);
  for (const entry of staleGlobal) console.error(formatStaleAllowFailure(entry));
}
// No part sees every file, so nothing says when such an entry is out of date.
if (part && allowlist["*"]?.length) {
  const text = "audit-allow.json has entries under *, which a run in parts does not judge: run node scripts/ui-steps.mjs without a name or --shard to find those out of date";
  console.log(process.env.GITHUB_ACTIONS ? `::warning::${text}` : text);
}
if (existsSync(resolve(output, "summary.json"))) console.log(`summary: ${resolve(output, "summary.json")}`);
process.exit(outcomes.some((outcome) => outcome.unexpected) || staleGlobal.length > 0 ? 1 : 0);
