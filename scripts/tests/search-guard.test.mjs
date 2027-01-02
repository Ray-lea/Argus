import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { findBulkSearch, parseCommands } from "../lib/search-guard.mjs";

const REPO = "D:\\work\\argus";
const DIRECTORIES = new Set(["archives.local", "target", "node_modules", "website/node_modules", "target/worktrees/fix/target"].map((path) => `/d/work/argus/${path}`));
const find = (command, cwd = REPO) => findBulkSearch(command, cwd, (path) => DIRECTORIES.has(path));
const bulk = (command, cwd) => find(command, cwd)?.bulk ?? null;

test("a recursive grep over the repository root is found", () => {
  const all = ["archives.local", "target", "node_modules"];
  for (const command of [
    'grep -rn "foo" . --include=*.rs',
    "grep -rn foo",
    "grep -n foo -r .",
    "grep --recursive foo ./",
    "grep -rne foo .",
    "grep -rn foo /d/work/argus",
    "grep -rn foo D:/work/argus/",
    "cat notes | head; timeout 20 grep -rln 'a b' . 2>/dev/null | head",
    "for word in a b; do grep -rn $word .; done",
    "cd src-gpui/src && ls; cd ../..; grep -rn foo .",
    "(cd website && ls); grep -rn foo .",
    "echo $(grep -rl foo .)",
    "grep -rn $(cat word) .",
    "cat > note.txt <<'EOF'\nnothing to see\nEOF\ngrep -rn foo .",
  ])
    assert.deepEqual(bulk(command), all, command);
  assert.deepEqual(find("grep -rn foo docs . | head"), { path: ".", bulk: all });
});

test("only the directories a search would walk count", () => {
  assert.deepEqual(bulk("grep -rn foo . --exclude-dir=target --exclude-dir node_modules"), ["archives.local"]);
  assert.deepEqual(bulk("cd website && grep -rn foo"), ["node_modules"]);
  assert.deepEqual(bulk("grep -rn foo .", `${REPO}\\target\\worktrees\\fix`), ["target"]);
  assert.equal(bulk("grep -rn foo . --exclude-dir={target,node_modules} --exclude-dir='*.local'"), null);
  assert.equal(bulk("grep -rn foo .", `${REPO}\\docs`), null);
});

test("other searches pass, and so does what cannot be told", () => {
  for (const command of [
    "grep -rn foo src-gpui/src crates",
    "grep -n foo AGENTS.md",
    "grep -n 'grep -r foo .' AGENTS.md",
    "git grep -n --untracked foo",
    "grep -rn foo archives.local/2026-12-25 target/debug",
    "ls | grep foo",
    "grep -e -r AGENTS.md",
    "ssh host 'grep -rn foo .'",
    "cat > run.sh <<'EOF'\ngrep -rn foo .\nEOF",
    "# grep -rn foo .",
    'cd "$WORK" && grep -rn foo .',
    "grep -rn foo $(ls -d ~/.cargo/registry/src/*/gpui-1.0.0)/src",
    "",
  ])
    assert.equal(bulk(command), null, command);
});

test("words keep their quotes' content and lose redirections", () => {
  assert.deepEqual(parseCommands(`A=1 grep "a \\"b\\" c" 'd e' x\\ y 2>&1 >out.txt <in.txt && ls`), [["A=1", "grep", 'a "b" c', "d e", "x y"], ["ls"]]);
  assert.deepEqual(parseCommands("(cd a; ls) | wc"), [["("], ["cd", "a"], ["ls"], [")"], ["wc"]]);
  assert.deepEqual(parseCommands("a $(b c)/d `e`; f"), [["("], ["b", "c"], [")"], ["("], ["e"], [")"], ["a", "$/d", "$"], ["f"]]);
});

test("the hook answers a refused call in JSON and stays silent otherwise", () => {
  const root = mkdtempSync(join(tmpdir(), "argus-search-"));
  try {
    mkdirSync(join(root, "target"));
    const run = (command) =>
      spawnSync(process.execPath, [fileURLToPath(new URL("../search-guard.mjs", import.meta.url))], {
        input: JSON.stringify({ tool_name: "Bash", tool_input: { command }, cwd: root }),
        encoding: "utf8",
      });
    const refused = run("grep -rn foo .");
    assert.equal(refused.status, 0, refused.stderr);
    const { hookSpecificOutput } = JSON.parse(refused.stdout);
    assert.equal(hookSpecificOutput.hookEventName, "PreToolUse");
    assert.equal(hookSpecificOutput.permissionDecision, "deny");
    assert.match(hookSpecificOutput.permissionDecisionReason, /target.*git grep/s);
    assert.deepEqual([run("grep -rn foo docs").stdout, run("grep -rn foo docs").status], ["", 0]);
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});
