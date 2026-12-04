import assert from "node:assert/strict";
import test from "node:test";
import { checksumOf, hasCheck, portableName, publishedVersions, readReport } from "../lib/update-acceptance.mjs";

test("each build the channels offer is checked once, never the release itself", () => {
  const stable = { version: "1.2.0" };
  assert.deepEqual(publishedVersions([stable, { version: "v1.3.0-beta.1" }], "1.3.0"), ["1.2.0", "1.3.0-beta.1"]);
  // Both channels on the stable release.
  assert.deepEqual(publishedVersions([stable, stable], "1.3.0"), ["1.2.0"]);
  // A rerun after the release went out does not check it against itself.
  assert.deepEqual(publishedVersions([{ version: "1.3.0" }], "1.3.0"), []);
  assert.deepEqual(publishedVersions([null, {}, { version: 5 }], "1.3.0"), []);
});

test("builds without the check are told apart by version, without running them", () => {
  for (const version of ["0.7.0", "0.7.0-beta.3", "0.6.1", "0.1.0"]) assert(!hasCheck(version), version);
  for (const version of ["0.7.1", "0.7.1-beta.1", "0.8.0-rc.1", "1.0.0", "0.10.0"]) assert(hasCheck(version), version);
  // An unreadable version is run, so a broken channel fails instead of passing unchecked.
  assert(hasCheck("latest"));
  assert.equal(portableName("1.2.0", "arm64"), "Argus_1.2.0_arm64.exe");
});

test("downloads are held to the release's checksums", () => {
  const sums = `${"a".repeat(64)}  Argus_1.2.0_x64.exe\n${"B".repeat(64)} *Argus_1.2.0_arm64.exe\n`;
  assert.equal(checksumOf(sums, "Argus_1.2.0_x64.exe"), "a".repeat(64));
  assert.equal(checksumOf(sums, "Argus_1.2.0_arm64.exe"), "b".repeat(64));
  assert.equal(checksumOf(sums, "Argus_1.2.0_x64-setup.exe"), null);
});

test("only a report that says so counts as passing", () => {
  assert.deepEqual(readReport('{"passed":true,"checked":["windows-x86_64"]}\n'), { passed: true, checked: ["windows-x86_64"] });
  assert.equal(readReport('log line\n{"passed":false,"error":"x"}').error, "x");
  for (const output of ["", "Argus started", '{"ok":true}']) assert.equal(readReport(output).passed, false);
});
