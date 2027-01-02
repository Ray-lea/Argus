import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import test from "node:test";
import { policyErrors } from "../lib/plugin-policy.mjs";

test("repeated entries, entries without a key and single keys are reported", () => {
  const keys = ["installer.title", "common.name", "format.months"];
  const policy = { noEffect: ["installer."], sameWordCount: ["format.months"] };
  assert.deepEqual(policyErrors(policy, keys), []);
  assert.match(policyErrors(policy, keys.slice(1)).join(), /installer\. matches no catalog key/);
  assert.match(policyErrors(policy, keys.slice(0, 2)).join(), /format\.months matches no catalog key/);
  assert.match(policyErrors({ ...policy, noEffect: ["installer.", "installer."] }, keys).join(), /installer\. is listed twice/);
  assert.match(policyErrors({ ...policy, noEffect: ["common.name"] }, keys).join(), /common\.name is not a group/);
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
