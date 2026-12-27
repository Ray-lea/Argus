import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync, statSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, relative, resolve } from "node:path";
import test from "node:test";
import { needsRust, readByRust } from "../lib/ci-scope.mjs";
import { stepsOf, workflows } from "./workflow-yaml.mjs";

const root = resolve(import.meta.dirname, "../..");

test("only changes to documents, the website and the issue forms skip the Rust jobs", () => {
  for (const files of [["docs/README.md"], ["docs-en/guide/README.md", "docs/images/guide/a.png"], ["website/src/app/layout.tsx", "website/package.json"], ["readme/README.en.md", "README.md", "PRIVACY.md"], [".github/ISSUE_TEMPLATE/bug.yml", ".github/CONTRIBUTING.md"]]) assert.equal(needsRust(files), false, files.join());
  for (const file of ["crates/argus-core/src/lib.rs", "Cargo.lock", ".cargo/config.toml", ".rust-version", "build-support/packed-text.rs", "locales/en-US/common.json", "resources/app.json", "vendor/gpui/README.md", "scripts/ci-scope.mjs", ".github/workflows/check.yml", "package.json", "unknown.txt"]) assert.equal(needsRust(["docs/README.md", file]), true, file);
  // argus.exe embeds the release notes.
  assert.equal(needsRust(["changelog/zh-CN.md"]), true);
  // Nothing is known about the change.
  assert.equal(needsRust([]), true);
});

test("a document a Rust source reads runs the Rust jobs", () => {
  const sources = execFileSync("git", ["ls-files", "-z", "*.rs"], { cwd: root, encoding: "utf8", maxBuffer: 1 << 26 }).split("\0").filter(Boolean);
  const isFile = (path) => statSync(resolve(root, path), { throwIfNoEntry: false })?.isFile();
  const read = new Set();
  for (const source of sources) {
    if (!isFile(source)) continue;
    // From the source upwards, or from the repository: with an anchor (`page.md#section`) it is an address.
    for (const [, up, path] of readFileSync(join(root, source), "utf8").matchAll(/"((?:\.{0,2}\/)*)((?:docs|docs-en|website|readme|\.github)\/[^"#{}\s]+|[A-Z]+\.md)"/g)) {
      const file = up.startsWith(".") ? relative(root, resolve(root, dirname(source), up, path)).replaceAll("\\", "/") : path;
      if (isFile(file)) read.add(file);
    }
  }
  assert(read.size > 0, "the pattern finds the documents the service's test reads");
  assert.deepEqual([...read].filter((path) => !readByRust(path)), []);
});

test("the script tells the workflow, and a wrong call fails", () => {
  const directory = mkdtempSync(join(tmpdir(), "argus-ci-scope-"));
  try {
    const output = join(directory, "output");
    const script = join(root, "scripts/ci-scope.mjs");
    const run = (args) => spawnSync(process.execPath, [script, ...args], { cwd: root, encoding: "utf8", env: { ...process.env, GITHUB_OUTPUT: output } });
    // No file changed between a commit and itself.
    assert.equal(run(["HEAD", "HEAD"]).status, 0);
    assert.equal(readFileSync(output, "utf8"), "rust=true\n");
    assert.equal(run(["HEAD"]).status, 2);
    assert.notEqual(run(["HEAD", "no-such-commit"]).status, 0);
    assert.equal(readFileSync(output, "utf8"), "rust=true\n");
  } finally {
    rmSync(directory, { recursive: true, force: true });
  }
});

test("the Rust jobs of check.yml run unless the scope says no", () => {
  const text = workflows.get("check.yml");
  const scope = stepsOf(text, "scope");
  assert(scope.some((step) => step.run.join() === "node scripts/ci-scope.mjs HEAD^1 HEAD" && /^ +(?:- )?id: files$/m.test(step.text)));
  for (const job of ["clippy", "test"]) assert.match(text, new RegExp(`\\n  ${job}:\\r?\\n +name: [^\\n]+\\n +needs: scope\\r?\\n +if: \\$\\{\\{ !cancelled\\(\\) && needs\\.scope\\.outputs\\.rust != 'false' \\}\\}`), job);
  for (const job of ["audit", "lint", "commits"]) assert.doesNotMatch(new RegExp(`\\n  ${job}:\\r?\\n([\\s\\S]*?)\\n    steps:`).exec(text)[1], /needs:/, `${job} waits for nothing`);
});
