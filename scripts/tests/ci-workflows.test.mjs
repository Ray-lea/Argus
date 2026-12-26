import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { jobsOf, stepsOf, workflows } from "./workflow-yaml.mjs";

/** The steps of every job that has any (a job that calls a workflow has none). */
function allSteps() {
  const found = [];
  for (const [file, text] of workflows) {
    for (const { name: job } of jobsOf(text)) {
      if (!new RegExp(`^  ${job}:\\r?\\n(?:(?: {3,}.*)?\\r?\\n)*? {4}steps:`, "m").test(text)) continue;
      for (const step of stepsOf(text, job)) found.push({ file, job, ...step });
    }
  }
  return found;
}

test("only main fills the build caches, and a failed build never does", () => {
  const steps = allSteps();
  const caches = steps.filter((step) => /uses: Swatinem\/rust-cache@/.test(step.text));
  assert(caches.length > 0);
  for (const { file, job, text } of caches) {
    const at = `${file}: ${job}`;
    assert(!["release.yml", "signing.yml", "winget.yml"].includes(file), `${at}: what is published is built from nothing`);
    // Caches of a tag or a pull request serve that ref alone and push out main's.
    assert.match(text, /^ +save-if: \$\{\{ github\.ref == 'refs\/heads\/main' \}\}$/m, at);
    // Without it each job of a matrix or a renamed job starts a cache of its own.
    assert.match(text, /^ +shared-key: \S/m, at);
    // A build that stopped halfway would be kept under a key that is never written again.
    assert.doesNotMatch(text, /cache-on-failure/, at);
  }
  // pnpm's cache cannot be kept to main, and installing without it is quicker.
  for (const { file, job, text } of steps) if (/uses: pnpm\/action-setup@/.test(text)) assert.doesNotMatch(text, /\bcache:/, `${file}: ${job}`);
  for (const { file, job } of steps.filter((step) => step.run.some((line) => /CACHE_ON_FAILURE=true/.test(line)))) {
    const own = steps.filter((step) => step.file === file && step.job === job);
    const cache = own.findIndex((step) => /uses: Swatinem\/rust-cache@/.test(step.text));
    const set = own.findIndex((step) => step.run.some((line) => /CACHE_ON_FAILURE=true/.test(line)));
    assert(cache >= 0 && own.slice(cache, set).some((step) => /cargo (?:test|build)|scripts\/build\.mjs/.test(step.text)), `${file}: ${job} says so before anything is built`);
  }
});

test("every workflow installs the Rust of .rust-version", () => {
  const read = (path) => readFileSync(new URL(`../../${path}`, import.meta.url), "utf8");
  const pinned = /^(\d+)\.(\d+)\.\d+\n$/.exec(read(".rust-version"));
  assert(pinned, ".rust-version holds one full version");
  const [, major, minor] = /^rust-version = "(\d+)\.(\d+)/m.exec(read("Cargo.toml"));
  assert(Number(pinned[1]) === Number(major) && Number(pinned[2]) >= Number(minor), "at least the version Cargo.toml asks for");
  const installs = allSteps().filter((step) => step.run.some((line) => /\brustup\b/.test(line)));
  assert(installs.length > 0);
  for (const { file, job, run } of installs) {
    assert.match(run[0], /^\$?toolchain ?= ?"\$\((?:cat|Get-Content) \.rust-version\)-[^"]+"$/, `${file}: ${job}`);
    for (const line of run.filter((line) => /\brustup (?:toolchain install|default)\b/.test(line))) assert.match(line, /\brustup (?:toolchain install|default) "?\$toolchain"?(?: |$)/, `${file}: ${job}`);
  }
});

test("release programs are built by build.mjs, which asks for link.exe", () => {
  for (const { file, job, run } of allSteps()) for (const line of run) assert.doesNotMatch(line, /\bcargo (?:build|run|rustc)\b.*--(?:release|profile)\b/, `${file}: ${job}`);
});

test("no npm package is installed where Argus is built, signed and published", () => {
  // build.mjs, bundle.mjs, evsign.mjs and release.mjs import Node's own modules and files of the repository.
  for (const file of ["package.yml", "signing.yml", "release.yml"]) assert.doesNotMatch(workflows.get(file), /pnpm\/action-setup@|\b(?:pnpm|npm|npx|corepack) (?:install|i|ci|exec|run|dlx|enable)\b/, file);
});

/** The jobs a job of the nightly workflow waits for. */
function needsOf(job) {
  const text = workflows.get("nightly.yml");
  const block = new RegExp(`^  ${job}:\\r?\\n((?:(?: {3,}.*)?\\r?\\n)*)`, "m").exec(text)?.[1];
  assert(block, `nightly.yml has no job ${job}`);
  const needs = /^ {4}needs: *(.*)$/m.exec(block)?.[1] ?? "";
  return needs.replace(/^\[|\]$/g, "").split(",").map((name) => name.trim()).filter(Boolean);
}

test("the nightly summary covers every job, and nothing waits for a job that is not there", () => {
  const jobs = jobsOf(workflows.get("nightly.yml")).map(({ name }) => name);
  assert.deepEqual(needsOf("summary").sort(), jobs.filter((name) => name !== "summary").sort());
  for (const job of jobs) for (const needed of needsOf(job)) assert(jobs.includes(needed), `${job} needs ${needed}`);
});

test("the checks that install the x64 package do not wait for the ARM64 one", () => {
  for (const job of ["upgrade", "privileged"]) assert.deepEqual(needsOf(job), ["package-x64"], job);
});

test("the interface jobs run every part of the step files on both systems", () => {
  const text = workflows.get("nightly.yml");
  const parts = /^ {8}part: \[([^\]]+)\]$/m.exec(text)[1].split(",").map((part) => part.trim());
  const count = Number(/ui-steps\.mjs --shard "\$\{PART#steps-\}\/(\d+)"/.exec(text)[1]);
  assert.deepEqual(parts, ["smoke", ...Array.from({ length: count }, (_, i) => `steps-${i + 1}`)]);
  // What they run is what the job before them built: the two agree on the artifact.
  const uploads = stepsOf(text, "programs").filter((step) => /uses: actions\/upload-artifact@/.test(step.text));
  const name = (step) => /^ +name: (\S+)$/m.exec(step.text)[1];
  for (const job of ["ui", "live"])
    for (const step of stepsOf(text, job).filter((step) => /uses: actions\/download-artifact@/.test(step.text))) assert(uploads.some((upload) => name(upload) === name(step)), `${job}: ${name(step)}`);
});
