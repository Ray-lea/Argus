import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const workflow = readFileSync(new URL("../../.github/workflows/release.yml", import.meta.url), "utf8");
const wingetWorkflow = readFileSync(new URL("../../.github/workflows/winget.yml", import.meta.url), "utf8");

// The update signing secrets, as GitHub expressions name them: `secrets.NAME`
// or `secrets['NAME']`, in any case.
const SECRETS = ["TAURI_SIGNING_PRIVATE_KEY", "TAURI_SIGNING_PRIVATE_KEY_PASSWORD", "ARGUS_PQ_SIGNING_KEY"];
const keys = (text) =>
  [...text.matchAll(/\bsecrets\s*(?:\.\s*(\w+)|\[\s*['"]([^'"]+)['"]\s*\])/g)]
    .map((match) => (match[1] ?? match[2]).toUpperCase())
    .filter((name) => SECRETS.includes(name));

/**
 * A job's steps, read by how deep YAML nests each line rather than at fixed
 * columns: each step's name, its text without comments, whether it runs an
 * action, and the lines of its `run` script.
 */
function steps(job) {
  const lines = workflow.split(/\r?\n/);
  const depth = (i) => lines[i].length - lines[i].trimStart().length;
  const text = (i) => lines[i].trim();
  // The lines after `at` while `inside` holds, leaving out blank and comment lines.
  const block = (at, inside) => {
    const found = [];
    for (let i = at + 1; i < lines.length; i++) {
      if (!text(i) || text(i).startsWith("#")) continue;
      if (!inside(i)) break;
      found.push(i);
    }
    return found;
  };
  const child = (at, name) => {
    const nested = block(at, (i) => depth(i) > depth(at));
    const level = Math.min(...nested.map(depth));
    const found = nested.find((i) => depth(i) === level && new RegExp(`^${name}:(\\s|$)`).test(text(i)));
    assert(found !== undefined, `release.yml has no ${name}`);
    return found;
  };
  const list = child(child(lines.findIndex((line) => /^jobs:(\s|$)/.test(line)), job), "steps");
  // A sequence may also start at its key's own depth.
  const level = depth(block(list, () => true)[0]);
  const items = block(list, (i) => depth(i) > level || (depth(i) === level && text(i).startsWith("-")));
  const starts = items.filter((i) => depth(i) === level);
  return starts.map((start, n) => {
    const own = items.filter((i) => i >= start && (n + 1 === starts.length || i < starts[n + 1]));
    // The step's keys line up with the one after the dash.
    const dash = /^-\s*/.exec(text(start))[0];
    const keyed = level + dash.length;
    const entries = own.map((i) => (i === start ? [keyed, text(i).slice(dash.length)] : [depth(i), text(i)]));
    const field = (name) => entries.find(([at, line]) => at === keyed && line.startsWith(`${name}:`));
    const value = (entry) => entry[1].replace(/^[\w-]+:\s*/, "");
    let run = [];
    const script = field("run");
    if (script && /^[|>][-+\d]*(\s+#.*)?$/.test(value(script))) {
      const rest = entries.slice(entries.indexOf(script) + 1);
      const end = rest.findIndex(([at]) => at <= keyed);
      run = (end < 0 ? rest : rest.slice(0, end)).map(([, line]) => line);
    } else if (script) {
      run = [value(script).replace(/^(['"])(.*)\1$/, "$2")];
    }
    return {
      name: field("name") ? value(field("name")) : "",
      text: own.map((i) => lines[i]).join("\n"),
      action: Boolean(field("uses")),
      run,
    };
  });
}

// The signer an earlier step built, given arguments and nothing else, and
// the shell's own conditionals around it.
const SIGNER = /^(?:\.\/)?target\/(?:[\w.-]+\/)+argus-update-signer(?:\.exe)?(?:\s[^;&|`<>]*)?$/;
const SHELL = /^(?:(?:if|elif)\s+\[\[[^;&|`]*\]\]\s*;\s*then|then|else|fi)$/;

test("the release signing keys reach only the step that runs the prebuilt signer", () => {
  const build = steps("build");
  const keyed = build.filter((step) => keys(step.text).length);
  assert.equal(keyed.length, 1, `steps with the keys: ${keyed.map((step) => step.name).join(", ")}`);
  const [sign] = keyed;
  // Nowhere else: not the workflow's or a job's env, not another job.
  assert.equal(keys(workflow).length, keys(sign.text).length, "signing secrets outside the signing step");
  for (const name of SECRETS) assert(keys(sign.text).includes(name), `the signing step does not pass ${name}`);
  // No action, compiler, package manager or script: the dependencies' build
  // scripts and the packaging run without the keys.
  assert(!sign.action, "the signing step runs an action");
  for (const line of sign.run) assert(!line.includes("$(") && (SIGNER.test(line) || SHELL.test(line)), `the signing step runs: ${line}`);
  assert(sign.run.some((line) => SIGNER.test(line)), "the signing step does not run the prebuilt signer");

  const signing = build.indexOf(sign);
  for (const [what, match] of [
    ["the build", (line) => /\bscripts\/build\.mjs\b/.test(line)],
    ["the signer's build", (line) => /\bcargo\s+build\b/.test(line) && /\bargus-update-signer\b/.test(line)],
    ["the release notes", (line) => /\brelease\.mjs\s+release-notes\b/.test(line)],
  ]) {
    const at = build.findIndex((step) => step.run.some(match));
    assert(at >= 0 && at < signing, `${what} must come before the signing step, without the keys`);
  }
  const checks = build.flatMap((step, at) => (step.run.some((line) => /\brelease\.mjs\s+check-signature\b/.test(line)) ? [at] : []));
  assert(checks.length && checks.every((at) => at > signing), "the signature checks must come after the signing step");
});

test("the WinGet publishing workflow stays isolated from signing keys, pins actions, and publishes stable releases only", () => {
  assert.equal(keys(wingetWorkflow).length, 0, "winget.yml must never touch update signing secrets");
  for (const match of wingetWorkflow.matchAll(/\buses:\s*([^\s#]+)/g)) {
    const ref = match[1];
    assert.match(ref, /@[0-9a-f]{40}$/, `winget.yml action is not pinned to a commit SHA: ${ref}`);
  }
  assert.match(
    workflow,
    /\bwinget:\s*\r?\n\s+needs:\s*publish\r?\n\s+if:\s*\$\{\{\s*!contains\(github\.ref_name,\s*'-'\)\s*&&\s*vars\.ARGUS_WINGET_PUBLISH\s*==\s*'true'\s*\}\}/,
    "release.yml must gate winget submission on publish, stable tags, and ARGUS_WINGET_PUBLISH",
  );
  // WINGET_GITHUB_TOKEN appears only in workflow_call declaration, boolean check, and the submit step.
  const tokenRefs = [...wingetWorkflow.matchAll(/secrets\.WINGET_GITHUB_TOKEN/g)];
  assert.equal(tokenRefs.length, 2, "WINGET_GITHUB_TOKEN should only be referenced by the preflight check and submit step");
});
