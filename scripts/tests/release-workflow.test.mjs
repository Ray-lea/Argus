import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { jobsOf, stepsOf, triggersOf, workflows } from "./workflow-yaml.mjs";

const workflow = workflows.get("release.yml");
const wingetWorkflow = workflows.get("winget.yml");
const signingWorkflow = workflows.get("signing.yml");

// Update signing secrets versus Authenticode signing secrets.
const UPDATE_SECRETS = ["TAURI_SIGNING_PRIVATE_KEY", "TAURI_SIGNING_PRIVATE_KEY_PASSWORD", "ARGUS_PQ_SIGNING_KEY"];
const EVSIGN_SECRETS = ["EVSIGN_KEY", "EVSIGN_PASSWORD"];

const secretRefs = (text) =>
  [...text.matchAll(/\bsecrets\s*(?:\.\s*(\w+)|\[\s*['"]([^'"]+)['"]\s*\])/g)].map((match) =>
    (match[1] ?? match[2]).toUpperCase(),
  );

const keys = (text) => secretRefs(text).filter((name) => UPDATE_SECRETS.includes(name));

// The signer an earlier step built, given arguments and nothing else, and
// the shell's own conditionals around it.
const SIGNER = /^(?:\.\/)?target\/(?:[\w.-]+\/)+argus-update-signer(?:\.exe)?(?:\s[^;&|`<>]*)?$/;
const SHELL = /^(?:(?:if|elif)\s+\[\[[^;&|`]*\]\]\s*;\s*then|then|else|fi)$/;

test("the release signing keys reach only the step that runs the prebuilt signer", () => {
  const build = stepsOf(workflow, "build");
  const keyed = build.filter((step) => keys(step.text).length);
  assert.equal(keyed.length, 1, `steps with the keys: ${keyed.map((step) => step.name).join(", ")}`);
  const [sign] = keyed;
  assert.equal(keys(workflow).length, keys(sign.text).length, "signing secrets outside the signing step");
  for (const name of UPDATE_SECRETS) assert(keys(sign.text).includes(name), `the signing step does not pass ${name}`);
  assert(!sign.action, "the signing step runs an action");
  for (const line of sign.run) assert(!line.includes("$(") && (SIGNER.test(line) || SHELL.test(line)), `the signing step runs: ${line}`);
  assert(sign.run.some((line) => SIGNER.test(line)), "the signing step does not run the prebuilt signer");

  const signing = build.indexOf(sign);
  for (const [what, match] of [
    ["the Authenticode check", (line) => /verify-authenticode\.ps1 -Files @\("\$prefix\.exe", "\$prefix-setup\.exe"\)/.test(line)],
    ["the signed artifact digest check", (line) => line.includes("Get-FileHash") && line.includes("$entry[0].sha256")],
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
  const tokenRefs = [...wingetWorkflow.matchAll(/secrets\.WINGET_GITHUB_TOKEN/g)];
  assert.equal(tokenRefs.length, 2, "WINGET_GITHUB_TOKEN should only be referenced by the preflight check and submit step");
});

test("external pull requests and comment triggers never access repository secrets across any workflow", () => {
  const externalPrTriggers = new Set([
    "pull_request",
    "pull_request_target",
    "pull_request_review",
    "pull_request_review_comment",
    "issue_comment",
    "discussion",
    "discussion_comment",
  ]);
  for (const [file, content] of workflows) {
    const triggers = triggersOf(content);
    const stripped = content
      .split(/\r?\n/)
      .filter((line) => !line.trim().startsWith("#"))
      .join("\n");
    const refs = secretRefs(stripped);
    const inherits = /\bsecrets\s*:\s*inherit\b/i.test(stripped);
    if (triggers.some((t) => externalPrTriggers.has(t))) {
      assert.equal(refs.length, 0, `${file} is triggered by [${triggers.join(", ")}] and must never reference secrets.* (found: ${refs.join(", ")})`);
      assert(!inherits, `${file} must never use secrets: inherit`);
    }
    // Every external action across all workflows must remain pinned to a 40-char commit SHA.
    for (const match of stripped.matchAll(/\buses:\s*([^\s#]+)/g)) {
      const ref = match[1];
      if (ref.startsWith("./")) continue;
      assert.match(ref, /@[0-9a-f]{40}$/, `${file} action is not pinned to a commit SHA: ${ref}`);
    }
  }
});

test("no workflow interpolates secrets into run commands or enables shell tracing", () => {
  const tracePattern = /\bset\s+-(?:[a-zA-Z]*x|[oO]\s+xtrace)\b|\b(?:ba)?sh\s+-[a-zA-Z]*x\b|\bSet-PSDebug\s+-Trace\b/i;
  for (const [file, content] of workflows) {
    const stripped = content
      .split(/\r?\n/)
      .filter((line) => !line.trim().startsWith("#"))
      .join("\n");
    assert(!tracePattern.test(stripped), `${file} must not enable shell command tracing`);

    for (const { name: job } of jobsOf(content)) {
      let jobSteps;
      try {
        jobSteps = stepsOf(content, job);
      } catch {
        // Reusable workflow caller job (`uses: ./.github/workflows/...`) has no `steps:`.
        continue;
      }
      for (const step of jobSteps) {
        for (const line of step.run) {
          assert.equal(
            secretRefs(line).length,
            0,
            `${file} (${job} -> "${step.name}") interpolates secrets.* directly inside a run command, risking log exposure: ${line}`,
          );
        }
      }
    }
  }
});

test("only the pinned evsign client can omit an Authenticode timestamp", () => {
  const verifier = readFileSync(new URL("../verify-authenticode.ps1", import.meta.url), "utf8");
  assert.match(verifier, /\[bool\]\$RequireTimestamp\s*=\s*\$true/i);
  const overrides = [...workflows.values()].flatMap((yaml) =>
    yaml.split(/\r?\n/).filter((line) => /-RequireTimestamp\b/i.test(line)).map((line) => line.trim()),
  );
  assert.deepEqual(overrides, [
    './scripts/verify-authenticode.ps1 -Files @("target/evsign/bin/evsign.exe") -RequireTimestamp $false',
  ]);
});

test("release consumes the verified signed build from the same run before signing updates", () => {
  assert.deepEqual(triggersOf(workflow), ["push"]);
  assert.match(workflow, /push:\s+tags: \["v\*"\]/);
  assert.match(workflow, /\n  build:\s+name: [^\n]+\s+needs: \[check, signed\]\s/, "nothing is signed for updates or published before the checks passed");
  const build = stepsOf(workflow, "build");
  const at = build.findIndex((s) => s.action && s.text.includes("actions/download-artifact@"));
  assert(at >= 0);
  assert.match(build[at].text, /name: Argus-signed-release-\$\{\{ matrix.arch \}\}-\$\{\{ github.sha \}\}\s+path: signed/);
  assert.doesNotMatch(build[at].text, /run-id:|repository:|github-token:/);
  assert(at < build.findIndex((s) => s.text.includes("verify-authenticode.ps1")));
  assert.doesNotMatch(workflow, /scripts\/build\.mjs|target\/release\/argus\.exe/);
  const signed = stepsOf(signingWorkflow, "sign");
  const positions = [
    "install-cli", "sign helpers", "apply-helpers", "--skip-helpers", "sign application",
    "build-installer", "sign installer", "collect --", "uninstall-smoke.mjs", "actions/upload-artifact@",
  ].map((token) => signed.findIndex((s) => s.text.includes(token)));
  assert(positions.every((n, i) => n >= 0 && (!i || n > positions[i - 1])));
  assert.equal(signed.filter((s) => s.text.includes("verify-authenticode.ps1")).length, 5);
  assert.doesNotMatch(signingWorkflow, /continue-on-error:|secrets:\s*inherit/);
});

test("evsign signing secrets stay isolated to dedicated evsign.mjs sign steps and never mix with other secrets", () => {
  assert(signingWorkflow, "signing.yml must exist");
  assert.deepEqual(triggersOf(signingWorkflow), ["workflow_call", "workflow_dispatch"]);
  assert.match(signingWorkflow, /if: >-\s+\(github.event_name == 'workflow_dispatch' && github.ref == 'refs\/heads\/main'\) \|\|\s+\(github.event_name == 'push' && startsWith\(github.ref, 'refs\/tags\/v'\)\)\s+strategy:/);
  assert.equal(keys(signingWorkflow).length, 0, "signing.yml must never touch update signing keys");

  const EVSIGN_CMD = /^node\s+scripts\/evsign\.mjs\s+--arch\s+\$\{\{\s*matrix\.arch\s*\}\}\s+sign\s+(?:helpers|application|installer)$/;

  for (const [file, content] of workflows) {
    const stripped = content
      .split(/\r?\n/)
      .filter((line) => !line.trim().startsWith("#"))
      .join("\n");
    // Allow only the explicit, same-commit handoff to the shared signing workflow.
    const caller = /\n  signed:\s+needs: verify\s+uses: \.\/\.github\/workflows\/signing\.yml\s+secrets:\s+EVSIGN_KEY: \$\{\{ secrets\.EVSIGN_KEY \}\}\s+EVSIGN_PASSWORD: \$\{\{ secrets\.EVSIGN_PASSWORD \}\}(?=\s*\n  build:)/;
    if (file === "release.yml") assert.match(stripped, caller);
    const remaining = file === "release.yml" ? stripped.replace(caller, "") : stripped;
    const fileEvsignRefs = secretRefs(remaining).filter((name) => EVSIGN_SECRETS.includes(name));
    if (fileEvsignRefs.length === 0) continue;
    assert.equal(file, "signing.yml");

    let stepEvsignCount = 0;
    for (const { name: job } of jobsOf(content)) {
      let jobSteps;
      try {
        jobSteps = stepsOf(content, job);
      } catch {
        continue;
      }
      for (const step of jobSteps) {
        const stepSecrets = secretRefs(step.text);
        const evsignInStep = stepSecrets.filter((name) => EVSIGN_SECRETS.includes(name));
        if (evsignInStep.length === 0) continue;
        stepEvsignCount += evsignInStep.length;

        // Boolean presence check (`HAS_KEY: ${{ secrets.EVSIGN_KEY != '' }}`) passes no secret value.
        const booleanCheckOnly =
          evsignInStep.every((name) => name === "EVSIGN_KEY") &&
          !/secrets\.EVSIGN_KEY\s*\}\}/.test(step.text) &&
          /HAS_KEY:\s*\$\{\{\s*secrets\.EVSIGN_KEY\s*!=\s*''\s*\}\}/.test(step.text);
        if (booleanCheckOnly) continue;

        assert(!step.action, `${file} step "${step.name}" passes EVSIGN secrets to an external action`);
        const otherSecrets = stepSecrets.filter((name) => !EVSIGN_SECRETS.includes(name));
        assert.equal(
          otherSecrets.length,
          0,
          `${file} step "${step.name}" mixes EVSIGN secrets with other secrets (${otherSecrets.join(", ")})`,
        );
        assert.equal(step.run.length, 1, `${file} step "${step.name}" must execute only a single evsign.mjs sign command`);
        assert.match(step.run[0], EVSIGN_CMD, `${file} step "${step.name}" runs unexpected command with EVSIGN secrets: ${step.run[0]}`);
      }
    }
    assert.equal(
      fileEvsignRefs.length,
      stepEvsignCount,
      `${file} exposes EVSIGN secrets at workflow or job level outside individual steps`,
    );
  }
});
