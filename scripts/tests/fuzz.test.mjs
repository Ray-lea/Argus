import assert from "node:assert/strict";
import { test } from "node:test";
import { fuzzTargets, parseArguments, testPrograms } from "../lib/fuzz.mjs";

const machine = { processors: 32, now: 1_796_394_725 };

test("a run is bounded to half the processors and eight targets at a time", () => {
  assert.deepEqual(parseArguments([], machine), { targets: [], seconds: 60, seed: machine.now, jobs: 8, output: "target/fuzz", list: false });
  assert.equal(parseArguments([], { ...machine, processors: 4 }).jobs, 2);
  assert.equal(parseArguments([], { ...machine, processors: 1 }).jobs, 1);
});

test("arguments name targets and set the run", () => {
  const options = parseArguments(["history", "--seconds", "600", "--seed", "0", "watch", "--jobs", "2", "--output", "out", "--list"], machine);
  assert.deepEqual(options, { targets: ["history", "watch"], seconds: 600, seed: 0, jobs: 2, output: "out", list: true });
});

test("an argument that says nothing is refused", () => {
  for (const argv of [["--seconds", "0"], ["--seconds"], ["--seed", "-1"], ["--jobs", "1.5"], ["--output"], ["--minutes", "3"]]) assert.throws(() => parseArguments(argv, machine), undefined, argv.join(" "));
});

test("only test programs are run, each in the folder of its package", () => {
  const artifact = (name, isTest, executable) => JSON.stringify({ reason: "compiler-artifact", manifest_path: `/repo/${name}/Cargo.toml`, profile: { test: isTest }, executable });
  const output = [artifact("core", true, "/target/core-1"), artifact("core", false, "/target/argus"), artifact("app", false, null), '{"reason":"build-finished","success":true}', "warning: text", ""].join("\r\n");
  assert.deepEqual(testPrograms(output), [{ program: "/target/core-1", folder: "/repo/core" }]);
});

test("a target is a test whose name starts with fuzz_", () => {
  const listed = "history::tests::fuzz::fuzz_history_files: test\r\nfuzz_language_plugins: test\nmeta::fuzz::a_test: test\nfuzz::parse: test\nfuzz_bench: benchmark\n";
  assert.deepEqual(fuzzTargets(listed), ["history::tests::fuzz::fuzz_history_files", "fuzz_language_plugins"]);
});
