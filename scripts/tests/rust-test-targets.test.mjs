import assert from "node:assert/strict";
import { test } from "node:test";
import { execFileSync } from "node:child_process";
import { readFileSync, readdirSync } from "node:fs";
import { basename, dirname, join, relative } from "node:path";

const root = join(import.meta.dirname, "..", "..");

/** The program tests a source file declares, by the attribute or module that holds them. */
const declaresTests = (text) => /^\s*#\[\s*(?:\w+::)*test\s*[\](]|^\s*#\[\s*cfg\s*\([^\]]*\btest\b/m.test(text);

/** The first doc example of a file that rustdoc would compile, as `line N`, or null. */
function docExample(text) {
  let open = false;
  for (const [i, line] of text.split(/\r?\n/).entries()) {
    const fence = /^\s*\/\/[/!]\s*(?:`{3,}|~{3,})\s*([^`]*)$/.exec(line);
    // A fence ends with its comment block at the latest.
    if (!fence) open &&= /^\s*\/\/[/!]/.test(line);
    else if (open) open = false;
    else if (fence[1].split(/[\s,]+/).every((word) => /^(?:|rust|no_run|should_panic|compile_fail|standalone_crate|test_harness|edition\d+|E\d{4})$/.test(word))) return `line ${i + 1}`;
    else open = true;
  }
  return null;
}

/** The Rust files of a target: the program's own file, or the library's folder without its programs. */
function sources({ kind, src_path: path }) {
  if (kind[0] === "bin") return [path];
  return readdirSync(dirname(path), { recursive: true, withFileTypes: true })
    .filter((entry) => entry.isFile() && entry.name.endsWith(".rs") && basename(entry.parentPath) !== "bin")
    .map((entry) => join(entry.parentPath, entry.name));
}

test("doc examples are told from other blocks", () => {
  assert.equal(docExample("/// Adds.\n/// ```\n/// add(1, 2);\n/// ```\nfn add() {}"), "line 2");
  assert.equal(docExample("//! ```rust,no_run\n//! main();\n//! ```"), "line 1");
  assert.equal(docExample("/// ```text\n/// a b\n/// ```\n/// More.\n/// ```json\n/// {}\n/// ```"), null);
  assert.equal(docExample("/// ```ignore\n/// a\n\n/// ```\n/// b();\n/// ```"), "line 4");
  assert.equal(docExample("// ```\n// not documentation\n// ```"), null);
});

test("tests are told from other code", () => {
  for (const source of ["#[test]\nfn a() {}", "  #[gpui::test]\n  fn a() {}", "#[cfg(test)]\nmod tests;", "#[cfg(all(windows, test))]\nmod tests;"]) assert(declaresTests(source), source);
  assert(!declaresTests("#[cfg(windows)]\nfn latest() {}\n// #[test]\n"));
});

// A target without its test program or doc-test pass would skip what is added there without a word.
test("the targets whose tests are off have none, and the crates without doc tests no examples", () => {
  const { packages } = JSON.parse(execFileSync("cargo", ["metadata", "--no-deps", "--offline", "--format-version", "1"], { cwd: root, encoding: "utf8", maxBuffer: 16 * 1024 * 1024, windowsHide: true }));
  const targets = packages.flatMap((entry) => entry.targets.map((target) => ({ package: entry.name, ...target }))).filter(({ kind }) => ["lib", "bin"].includes(kind[0]));
  const off = targets.filter((target) => !target.test).map((target) => `${target.package}/${target.name}`);
  assert(off.includes("argus/argus"), "main.rs has no tests of its own: linking the application once more for them is not needed");
  for (const target of targets) {
    for (const file of sources(target)) {
      const text = readFileSync(file, "utf8");
      const name = relative(root, file);
      if (!target.test) assert(!declaresTests(text), `${name} declares tests, but Cargo.toml of ${target.package} sets test = false for ${target.name}: remove that line`);
      if (target.kind[0] === "lib" && !target.doctest) assert.equal(docExample(text), null, `${name} has a doc example, but Cargo.toml of ${target.package} sets doctest = false: remove that line, or mark the block as text`);
    }
  }
});
