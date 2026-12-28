import assert from "node:assert/strict";
import { test } from "node:test";
import { spawnSync } from "node:child_process";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { crateFiles, eitherRunner, forwarded, latestSdk, needsDesktop, parseBuilder, runsRemotely, snapshotOf } from "../lib/remote.mjs";

test("the build machine is optional, and its names are safe in a command line", () => {
  assert.equal(parseBuilder("{}"), null);
  const builder = { host: "builder-1", root: "C:/argus-build" };
  assert.deepEqual(parseBuilder(JSON.stringify({ url: "https://lab.example", builder })), builder);
  for (const bad of [{ host: "-oProxyCommand=x" }, { host: "a b" }, { host: undefined }, { root: "C:/Program Files/argus" }, { root: "C:\\argus" }, { root: "C:/a';b" }, { root: "/argus" }])
    assert.throws(() => parseBuilder(JSON.stringify({ builder: { ...builder, ...bad } })), /builder\./);
});

test("only the crates of crates.io are sent", () => {
  const entry = (name, version, source) => `[[package]]\nname = "${name}"\nversion = "${version}"\n${source ? `source = "${source}"\n` : ""}`;
  const lock = ["version = 4\n", entry("argus-core", "1.0.0"), entry("anyhow", "1.0.99", "registry+https://github.com/rust-lang/crates.io-index"), entry("forked", "0.1.0", "git+https://example.com/forked#abc"), entry("windows-sys", "0.59.0", "registry+https://github.com/rust-lang/crates.io-index")].join("\n");
  const expected = ["anyhow-1.0.99.crate", "windows-sys-0.59.0.crate"];
  assert.deepEqual(crateFiles(lock), expected);
  assert.deepEqual(crateFiles(lock.replaceAll("\n", "\r\n")), expected);
});

test("Clippy and the tests go to the build machine, what shows windows or formats stays", () => {
  const cargo = (...args) => ({ command: "cargo", args });
  assert(runsRemotely(cargo("clippy", "--workspace")));
  assert(runsRemotely(cargo("test", "-p", "argus-core")));
  assert(!runsRemotely(cargo("fmt", "--check")));
  assert(!runsRemotely(cargo("build", "-p", "argus", "--bin", "argus")));
  assert(!runsRemotely({ command: "node", args: ["scripts/ui-steps.mjs"] }));
  assert(needsDesktop("cargo", ["test"]));
  assert(!needsDesktop("cargo", ["clippy"]));
  assert(!needsDesktop("node", ["test"]));
});

test("signing keys, private edge policy and lab configuration stay local", () => {
  const kept = { ARGUS_LOCALE: "en-US", RUST_BACKTRACE: "1" };
  assert.deepEqual(forwarded({
    ...kept,
    ARGUS_SIGNING_PRIVATE_KEY: "x",
    ARGUS_SIGNING_PRIVATE_KEY_PASSWORD: "x",
    ARGUS_PQ_SIGNING_KEY: "x",
    Argus_Pq_Signing_Key: "x",
    ARGUS_EDGE_POLICY: "x",
    argus_edge_policy: "x",
    ARGUS_LAB_CONFIG: "x",
    PATH: "x",
    GITHUB_TOKEN: "x",
  }), kept);
});

test("the newest SDK is chosen by number", () => {
  assert.equal(latestSdk(["10.0.9600.0", "10.0.26100.0", "10.0.22621.0", "wdf"]), "10.0.26100.0");
});

test("without a build machine a command runs here", async () => {
  const ran = [];
  const either = eitherRunner((command) => {
    ran.push(command.args[0]);
    return 3;
  }, null);
  assert.equal(await either({ command: "cargo", args: ["clippy"] }), 3);
  assert.deepEqual(ran, ["clippy"]);
});

test("a snapshot holds the working tree and leaves the index alone", () => {
  const folder = mkdtempSync(join(tmpdir(), "argus-remote-test-"));
  const git = (...args) => {
    const result = spawnSync("git", ["-c", "user.name=Test", "-c", "user.email=test@example.com", "-c", "commit.gpgsign=false", ...args], { cwd: folder, encoding: "utf8", windowsHide: true });
    assert.equal(result.status, 0, result.stderr);
    return result.stdout.trim();
  };
  const write = (name, text) => writeFileSync(join(folder, name), text);
  try {
    git("init", "-q");
    write(".gitignore", "*.local\n");
    for (const name of ["staged.txt", "edited.txt", "removed.txt"]) write(name, "one\n");
    git("add", "--all");
    git("commit", "-q", "-m", "first");
    const head = git("rev-parse", "HEAD");
    assert.deepEqual(snapshotOf(folder), { base: head, snapshot: head }, "nothing changed");

    write("staged.txt", "two\n");
    git("add", "staged.txt");
    write("edited.txt", "two\n");
    write("new.txt", "two\n");
    write("private.local", "two\n");
    rmSync(join(folder, "removed.txt"));
    const status = git("status", "--porcelain");
    const { base, snapshot } = snapshotOf(folder);
    assert.equal(base, head);
    assert.deepEqual(git("ls-tree", "--name-only", snapshot).split("\n"), [".gitignore", "edited.txt", "new.txt", "staged.txt"]);
    for (const name of ["edited.txt", "new.txt", "staged.txt"]) assert.equal(git("show", `${snapshot}:${name}`), "two");
    assert.equal(git("rev-parse", `${snapshot}^`), head);
    assert.equal(git("show", "-s", "--format=%an %ae %cn %ce", snapshot), "argus-remote argus-remote@localhost argus-remote argus-remote@localhost");
    assert.equal(git("status", "--porcelain"), status);
    assert.equal(git("rev-parse", "HEAD"), head);
    assert.equal(snapshotOf(folder).snapshot, snapshot, "the same files give the same commit");
  } finally {
    rmSync(folder, { recursive: true, force: true });
  }
});
