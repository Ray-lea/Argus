import assert from "node:assert/strict";
import { test } from "node:test";
import { readFileSync, readdirSync } from "node:fs";
import { join, relative } from "node:path";
import { GROUPS, buildArgs, builtProgram, environmentOf, outcomes, placeholders, programOf, splitToken, testArgs, unmet } from "../lib/live-tests.mjs";
import { builtPrograms } from "../lib/test-programs.mjs";

/** Every `#[ignore]` test function of a source tree: its name and the file it is in. */
function ignoredFunctions(directory, found = []) {
  for (const entry of readdirSync(directory, { withFileTypes: true })) {
    const path = join(directory, entry.name);
    if (entry.isDirectory()) {
      if (entry.name !== "target") ignoredFunctions(path, found);
    } else if (entry.name.endsWith(".rs")) {
      const text = readFileSync(path, "utf8");
      for (const match of text.matchAll(/#\[ignore[^\]]*\]\s*(?:#\[[^\]]*\]\s*)*(?:pub\s+)?fn\s+(\w+)/g)) found.push({ name: match[1], path, text });
    }
  }
  return found;
}

/** The root file of the test program a group runs (`--lib` or `--test <name>`), and the folder of its module files. */
function sourcesOf(root, group) {
  const { package: name, target } = programOf(group);
  const crate = join(root, name === "argus" ? "src-gpui" : name.startsWith("gpui") ? join("vendor", name) : join("crates", name));
  if (target === "lib") return { file: join(crate, "src", "lib.rs"), folder: join(crate, "src") };
  return { file: join(crate, "tests", `${target}.rs`), folder: join(crate, "tests", target) };
}

/** The module path a file has in a program: `a/b.rs` and `a/b/mod.rs` are `a::b`; null outside the program. */
function modulePath(file, program) {
  if (file === program.file) return [];
  const path = relative(program.folder, file);
  if (path.startsWith("..")) return null;
  const parts = path.replace(/\.rs$/, "").split(/[\\/]/);
  if (parts.at(-1) === "mod") parts.pop();
  return parts;
}

test("every listed live test is an ignored test at its full path in its group's program, listed once", () => {
  const root = join(import.meta.dirname, "..", "..");
  const ignored = [
    ...ignoredFunctions(join(root, "crates")),
    ...ignoredFunctions(join(root, "src-gpui")),
    ...ignoredFunctions(join(root, "vendor", "gpui_platform_windows")),
    ...ignoredFunctions(join(root, "vendor", "gpui_renderer_d3d11")),
  ];
  const all = GROUPS.flatMap((group) => group.tests);
  assert.equal(new Set(all).size, all.length, "a test is listed twice");
  for (const group of GROUPS) {
    const program = sourcesOf(root, group);
    for (const name of group.tests) {
      const modules = name.split("::");
      const function_ = modules.pop();
      // The file gives the leading modules; the rest are declared inline in it.
      const found = ignored.some(({ name, path, text }) => {
        const prefix = name === function_ ? modulePath(path, program) : null;
        return (
          prefix !== null &&
          prefix.every((part, i) => modules[i] === part) &&
          modules.slice(prefix.length).every((inline) => new RegExp(`\\bmod\\s+${inline}\\s*\\{`).test(text))
        );
      });
      assert(found, `${name} is not an #[ignore] test at that path in ${group.cargo.join(" ")} (moved, renamed or no longer ignored?)`);
    }
  }
  assert.equal(new Set(GROUPS.map((group) => group.name)).size, GROUPS.length);
});

test("a group runs only its ignored tests, exactly and one at a time", () => {
  const group = { name: "g", cargo: ["-p", "argus-core", "--lib"], tests: ["a::b", "c"], env: { X: "{argus}", Y: "plain" } };
  assert.deepEqual(testArgs(group), ["--ignored", "--exact", "--test-threads=1", "a::b", "c"]);
  assert.deepEqual(environmentOf(group, { argus: "D:\\a\\argus.exe" }), { X: "D:\\a\\argus.exe", Y: "plain" });
  assert.throws(() => environmentOf(group, {}), /no value for \{argus\}/);
  assert.deepEqual([...placeholders(GROUPS)].sort(), ["account", "argus", "secondVolume"]);
});

test("one cargo call builds the programs of all groups, each package and target once", () => {
  const groups = [
    { name: "a", cargo: ["-p", "argus-core", "--lib"] },
    { name: "b", cargo: ["-p", "argus-core", "--lib"] },
    { name: "c", cargo: ["-p", "argus-app", "--test", "process_watch"] },
    { name: "d", cargo: ["-p", "argus", "--test", "compositor_loss"] },
  ];
  const build = ["test", "--locked", "--no-run", "--message-format=json-render-diagnostics"];
  assert.deepEqual(buildArgs(groups), [...build, "-p", "argus-core", "-p", "argus-app", "-p", "argus", "--lib", "--test", "process_watch", "--test", "compositor_loss"]);
  assert.deepEqual(buildArgs(groups.slice(2, 3)), [...build, "-p", "argus-app", "--test", "process_watch"]);
});

test("each group's program is found in cargo's messages", () => {
  const artifact = (id, folder, target, executable, test = true) =>
    JSON.stringify({ reason: "compiler-artifact", package_id: id, manifest_path: join(folder, "Cargo.toml"), target, profile: { test }, executable });
  const messages = [
    artifact("registry+https://github.com/rust-lang/crates.io-index#serde@1.0.230", "serde", { kind: ["lib"], name: "serde" }, null, false),
    artifact("path+file:///D:/argus/crates/argus-core#0.9.2", "crates/argus-core", { kind: ["lib"], name: "argus_core" }, "argus_core-1.exe"),
    // Beside an integration test cargo builds the package's programs, which are no tests.
    artifact("path+file:///D:/argus/src-gpui#argus@0.9.2", "src-gpui", { kind: ["bin"], name: "argus" }, "argus.exe", false),
    artifact("path+file:///D:/argus/src-gpui#argus@0.9.2", "src-gpui", { kind: ["test"], name: "compositor_loss" }, "compositor_loss-2.exe"),
    artifact("path+file:///D:/argus/vendor/gpui_platform_windows#0.3.0", "vendor/gpui_platform_windows", { kind: ["lib"], name: "gpui_platform_windows" }, "gpui_platform_windows-3.exe"),
    JSON.stringify({ reason: "build-finished", success: true }),
    "warning: text",
    "",
  ].join("\r\n");
  const programs = builtPrograms(messages);
  assert.equal(programs.length, 3);
  const executable = (...cargo) => builtProgram({ name: "g", cargo }, programs).executable;
  assert.equal(executable("-p", "argus-core", "--lib"), "argus_core-1.exe");
  assert.equal(executable("-p", "argus", "--test", "compositor_loss"), "compositor_loss-2.exe");
  assert.equal(executable("-p", "gpui_platform_windows", "--lib"), "gpui_platform_windows-3.exe");
  assert.equal(programs[0].folder, join("crates", "argus-core"));
  assert.throws(() => executable("-p", "argus", "--lib"), /g: no program was built for argus \(lib\)/);
});

test("outcomes come from libtest's lines; a test that never ran is missing", () => {
  const group = { tests: ["a::b", "c", "d"] };
  const output = "running 2 tests\ntest a::b ... ok\ntest c ... FAILED\n\nfailures:\n";
  assert.deepEqual(outcomes(group, output), [
    { test: "a::b", result: "passed" },
    { test: "c", result: "failed" },
    { test: "d", result: "missing" },
  ]);
});

test("a child's output between a test's name and its result does not hide the result", () => {
  const group = { tests: ["a", "b", "c"] };
  // As libtest prints it when the tests start processes that write to the console.
  const output = [
    "running 3 tests",
    "test a ... ",
    "helper: report written",
    "ok",
    "test b ... child line",
    "test c ... ok",
    "",
    "failures:",
    "",
    "---- b stdout ----",
    "thread 'b' panicked at x.rs:1:1:",
    "",
    "failures:",
    "    b",
    "",
    "test result: FAILED. 2 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.00s",
  ].join("\r\n");
  assert.deepEqual(
    outcomes(group, output).map((o) => o.result),
    ["passed", "failed", "passed"],
  );
  // The process died during `b`: it crashed, and what came after never started.
  const crash = "running 3 tests\ntest a ... ok\ntest b ... \n";
  assert.deepEqual(
    outcomes(group, crash).map((o) => o.result),
    ["passed", "crashed", "missing"],
  );
});

test("groups that this machine cannot run say why", () => {
  const facts = { elevated: true, splitToken: false, values: { account: "a" }, missing: { secondVolume: "no second volume" } };
  assert.match(unmet({ requires: ["standard rights"] }, facts), /elevated/);
  assert.match(unmet({ requires: ["administrator rights"] }, { ...facts, elevated: false }), /elevated/);
  assert.equal(unmet({ requires: ["administrator rights"] }, facts), null);
  assert.match(unmet({ requires: ["split token"] }, facts), /split token/);
  assert.equal(unmet({ env: { X: "{secondVolume}" } }, facts), "no second volume");
  assert.equal(unmet({ env: { X: "{account}" } }, facts), null);
  assert.equal(unmet({ requires: ["split token"] }, { ...facts, splitToken: true }), null);
});

test("only an administrator with a split token has a shell at standard rights", () => {
  const admin = "S-1-5-21-1-2-3-1001";
  const builtIn = "S-1-5-21-1-2-3-500";
  assert.equal(splitToken({ enableLua: "0x1", filterAdministratorToken: null, sid: admin }), true);
  assert.equal(splitToken({ enableLua: null, filterAdministratorToken: null, sid: admin }), true);
  assert.equal(splitToken({ enableLua: "0x0", filterAdministratorToken: "0x1", sid: admin }), false);
  // The built-in Administrator runs elevated unless Admin Approval Mode covers it.
  assert.equal(splitToken({ enableLua: "0x1", filterAdministratorToken: null, sid: builtIn }), false);
  assert.equal(splitToken({ enableLua: "0x1", filterAdministratorToken: "0x1", sid: builtIn }), true);
});
