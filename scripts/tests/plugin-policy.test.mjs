import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import test from "node:test";
import { classify, covers, policyErrors } from "../lib/plugin-policy.mjs";

const policy = {
  protected: { shared: ["common.cancel"], run: ["tasks.", "a.b.danger."] },
  open: ["a.b.", "common.name"],
  sameWordCount: [],
};

test("a group covers its keys, a key covers itself and its plural forms", () => {
  assert.ok(covers("tasks.", "tasks.run"));
  assert.ok(!covers("tasks.", "tasksList.run"));
  assert.ok(covers("common.cancel", "common.cancel"));
  assert.ok(covers("common.cancel", "common.cancel.one"));
  assert.ok(!covers("common.cancel", "common.cancelAll"));
  assert.ok(!covers("common.cancel", "common.cancel.title"));
});

test("the longest entry decides, and nothing is open by default", () => {
  assert.equal(classify(policy, "a.b.title"), "open");
  assert.equal(classify(policy, "a.b.danger.title"), "protected");
  assert.equal(classify(policy, "tasks.run"), "protected");
  assert.equal(classify(policy, "common.other"), null);
});

test("unclassified keys, repeated entries and entries without a key are reported", () => {
  const keys = ["a.b.title", "a.b.danger.x", "tasks.run", "common.cancel", "common.name"];
  assert.deepEqual(policyErrors(policy, keys), []);
  assert.match(policyErrors(policy, [...keys, "new.key"]).join(), /new\.key is not classified/);
  assert.match(policyErrors(policy, keys.slice(1, 2)).join(), /tasks\. matches no catalog key/);
  assert.match(policyErrors({ ...policy, open: [...policy.open, "tasks."] }, keys).join(), /tasks\. is listed twice/);
});

test("confirmations and grants of rights stay protected", () => {
  const shipped = JSON.parse(readFileSync(new URL("../../resources/plugin-policy.json", import.meta.url), "utf8"));
  for (const key of ["common.cancel", "common.delete", "settings.toggle.on", "startup.location.hkcuRun", "tasks.danger.confirm", "tasks.otherUser.password", "taskManager.recoveryFile", "actions.end.title", "actions.endTree.body.one", "services.delete.title", "settings.privilege.title", "settings.transfer.import", "settings.language.title", "updates.updated", "details.signature.verified", "processes.marks.unsigned", "processes.marks.invalidReason", "processes.marks.elevatedCount.one", "details.integrityLevel.untrusted", "common.languageName.enUS"]) {
    assert.equal(classify(shipped, key), "protected", key);
  }
  assert.equal(classify(shipped, "shell.page.processes"), "open");
});

test("the crate that reads plugins depends on nothing that reaches files, the network or Windows", () => {
  const manifest = readFileSync(new URL("../../crates/argus-plugin/Cargo.toml", import.meta.url), "utf8");
  const sections = [...manifest.matchAll(/^\[([^\]]*dependencies[^\]]*)\]$/gm)].map((match) => match[1]);
  assert.deepEqual(sections, ["dependencies"]);
  const names = manifest
    .slice(manifest.indexOf("[dependencies]"))
    .split("\n")
    .slice(1)
    .filter((line) => /^[\w-]+\s*=/.test(line))
    .map((line) => line.split("=")[0].trim());
  assert.deepEqual(names.sort(), ["serde", "serde_json", "sha2"]);
  const folder = new URL("../../crates/argus-plugin/src/", import.meta.url);
  const sources = readdirSync(folder).map((name) => readFileSync(new URL(name, folder), "utf8"));
  assert.match(sources.join("\n"), /#!\[forbid\(unsafe_code\)\]/);
  for (const source of sources) assert.doesNotMatch(source, /std::(fs|net|process|env)\b/);
});

test("AI clients are answered without interface texts, which a plugin could have written", () => {
  const app = new URL("../../crates/argus-app/src/", import.meta.url);
  const files = readdirSync(app, { recursive: true }).map((name) => name.replaceAll("\\", "/"));
  const automation = files.filter((name) => /^automation(\.rs$|\/.*\.rs$)/.test(name));
  assert(automation.length > 1);
  for (const name of automation) assert.doesNotMatch(readFileSync(new URL(name, app), "utf8"), /\btr!|\bi18n::/, name);
});
