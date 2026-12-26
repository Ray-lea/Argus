import assert from "node:assert/strict";
import { test } from "node:test";
import { differences, featureSets } from "../lib/feature-sharing.mjs";

const tree = (...lines) => featureSets(lines.join("\r\n"));

test("a package keeps every feature set it is built with, whatever marks its line", () => {
  const sets = tree("app v1.0.0 (C:\\work\\app)|", "derive v1.0.0 (proc-macro)|full", "digest v0.11.3|alloc,mac (*)", "digest v0.11.3|alloc,mac", "digest v0.11.3|alloc", "");
  assert.deepEqual([...sets.keys()], ["app v1.0.0 (C:\\work\\app)", "derive v1.0.0", "digest v0.11.3"]);
  assert.deepEqual([...sets.get("digest v0.11.3")], ["alloc,mac", "alloc"]);
});

test("only features the workspace does not build are reported, against its closest set", () => {
  const workspace = tree("digest v0.11.3|alloc,mac", "windows v0.101.0|A,B,C", "windows v0.101.0|Z", "other v1.0.0|");
  assert.deepEqual(differences(workspace, tree("digest v0.11.3|alloc,mac", "windows v0.101.0|Z")), []);
  assert.deepEqual(differences(workspace, tree("windows v0.101.0|A,B", "digest v0.11.3|alloc,mac,oid")), [
    { name: "digest v0.11.3", missing: [], extra: ["oid"] },
    { name: "windows v0.101.0", missing: ["C"], extra: [] },
  ]);
  // Another version of a dependency is another package.
  assert.deepEqual(differences(workspace, tree("digest v0.12.0|alloc")), [{ name: "digest v0.12.0", missing: [], extra: ["alloc"] }]);
});
