import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { listHunks, selectPatch, splitPatch } from "../lib/patch-part.mjs";

const DIFF = [
  "diff --git a/src/a.rs b/src/a.rs",
  "index 1111111..2222222 100644",
  "--- a/src/a.rs",
  "+++ b/src/a.rs",
  "@@ -1,4 +1,5 @@",
  " fn first() {",
  "-    old_call();",
  "+    new_call();",
  "+    other_work();",
  " }",
  " ",
  "@@ -20,3 +21,4 @@ fn second() {",
  "     keep();",
  "+    theirs();",
  "     tail();",
  " }",
  "",
].join("\n");

test("a diff splits into its header and hunks", () => {
  const { head, hunks } = splitPatch(DIFF);
  assert.equal(head.length, 4);
  assert.deepEqual(hunks.map((hunk) => hunk.length), [7, 5]);
  const list = listHunks(DIFF, 2);
  assert.equal(list.length, 2);
  assert.match(list[0], /^ {2}1 {2}@@ -1,4 \+1,5 @@\n {5}-    old_call\(\);\n {5}\+    new_call\(\);\n {5}… 1 more changed lines$/);
});

test("chosen hunks are kept whole", () => {
  const { patch, kept } = selectPatch(DIFF, [1]);
  assert.equal(kept, 1);
  assert.equal(patch, `${DIFF.split("\n").slice(0, 11).join("\n")}\n`);
  assert.equal(selectPatch(DIFF, "all").patch, DIFF);
  assert.throws(() => selectPatch(DIFF, [3]), /no hunk 3/);
});

test("a hunk from a second file cannot be staged under the first file's header", () => {
  const both = DIFF + DIFF.replaceAll("src/a.rs", "src/b.rs");
  assert.throws(() => listHunks(both), /one file|单个文件/);
  assert.throws(() => selectPatch(both, [3]), /one file|单个文件/);
  const content = DIFF.replace("+    theirs();", "+diff --git a/b b/b");
  assert.equal(selectPatch(content, "all").patch, content);
});

test("stage-part treats brackets literally even with inherited Git pathspec settings", (t) => {
  const cwd = mkdtempSync(join(tmpdir(), "argus-stage-part-"));
  t.after(() => rmSync(cwd, { recursive: true, force: true }));
  const env = Object.fromEntries(Object.entries(process.env).filter(([key]) => !/^GIT_/i.test(key)));
  const options = { cwd, env, encoding: "utf8", windowsHide: true };
  execFileSync("git", ["init", "-q"], options);
  for (const file of ["a[1]", "a1"]) writeFileSync(join(cwd, file), "same\n");
  execFileSync("git", ["add", "."], options);
  writeFileSync(join(cwd, "a[1]"), "requested\n");
  writeFileSync(join(cwd, "a1"), "neighbor\n");
  const script = join(import.meta.dirname, "../stage-part.mjs");
  for (const settings of [{}, { GIT_LITERAL_PATHSPECS: "1" }, { GIT_GLOB_PATHSPECS: "1" }]) {
    const patch = execFileSync(process.execPath, [script, "a[1]", "all", "--dry-run"], { ...options, env: { ...env, ...settings } });
    assert.match(patch, /^\+requested$/m);
    assert.doesNotMatch(patch, /neighbor/);
  }
});

test("an omitted final addition takes its no-newline marker with it", () => {
  const marker = "\\ No newline at end of file";
  const head = DIFF.split("\n").slice(0, 4);
  const patch = (...body) => [...head, "@@ -1 +1,2 @@", ...body, ""].join("\n");
  const input = patch("-old", "+kept", "+later", marker);
  assert.equal(selectPatch(input, "all", ["later"]).patch, patch("-old", "+kept"));
  assert.equal(selectPatch(input, "all", ["kept"]).patch, patch("-old", "+later", marker));
  const original = patch("-old", marker, "+kept", "+later", marker);
  assert.equal(selectPatch(original, "all", ["later"]).patch, patch("-old", marker, "+kept"));
});

test("left-out lines stay as they are in the index", () => {
  const { patch, kept } = selectPatch(DIFF, "all", ["other_work", "theirs"]);
  assert.equal(kept, 1, "the second hunk has no change left");
  assert.deepEqual(patch.split("\n").slice(4), ["@@ -1,4 +1,5 @@", " fn first() {", "-    old_call();", "+    new_call();", " }", " ", ""]);
  // A removed line that is left out becomes context: it stays in the file.
  assert.deepEqual(selectPatch(DIFF, [1], ["old_call"]).patch.split("\n").slice(5, 9), [" fn first() {", "     old_call();", "+    new_call();", "+    other_work();"]);
  assert.throws(() => selectPatch(DIFF, [1], ["theirs"]), /no changed line/);
  assert.deepEqual(selectPatch(DIFF, [2], ["theirs"]), { patch: "", kept: 0 });
});
