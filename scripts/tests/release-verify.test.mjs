import assert from "node:assert/strict";
import childProcess from "node:child_process";
import fs from "node:fs";
import { syncBuiltinESMExports } from "node:module";
import { relative } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("../../", import.meta.url));
const version = "1.2.3";
const tag = `v${version}`;
const tagRef = `refs/tags/${tag}^{commit}`;

// A complete release in memory lets the CLI reach Git without a checkout,
// a tag, an executable or a real signing configuration.
const files = {
  "Cargo.toml": `[workspace]\nmembers = ["app"]\n[workspace.package]\nversion = "${version}"\n`,
  "app/Cargo.toml": '[package]\nname = "app"\nversion.workspace = true\n',
  "Cargo.lock": `[[package]]\nname = "app"\nversion = "${version}"\n`,
  "package.json": JSON.stringify({ version }, null, 2),
  "resources/app.json": JSON.stringify({ version, updater: { pubkey: "fixture" } }, null, 2),
  "resources/changelog.json": JSON.stringify({ languages: [{ locale: "en-US" }] }),
  "changelog/en-US.md": `## ${version} - 2026-01-10\n\n### Fixes\n\n- Example change.\n`,
};

test("release verify requires successful tag, HEAD and status queries", async t => {
  const argv = process.argv;
  t.after(() => {
    process.argv = argv;
    t.mock.restoreAll();
    syncBuiltinESMExports();
  });
  process.argv = [...argv.slice(0, 2), "verify", tag];
  const file = path => relative(root, path instanceof URL ? fileURLToPath(path) : path).replaceAll("\\", "/");
  const read = fs.readFileSync;
  t.mock.method(fs, "readFileSync", (path, options) => {
    const name = file(path);
    if (Object.hasOwn(files, name)) return files[name];
    return read(path, options);
  });
  t.mock.method(fs, "existsSync", path => Object.hasOwn(files, file(path)));
  t.mock.method(console, "log", () => {});
  const errors = [];
  t.mock.method(console, "error", message => errors.push(message));
  const stop = new Error("exit");
  t.mock.method(process, "exit", code => {
    assert.equal(code, 1);
    throw stop;
  });

  const failure = status => Object.assign(Error("fixture Git failure"), { status });
  let replies;
  t.mock.method(childProcess, "execFileSync", (command, args) => {
    assert.equal(command, "git");
    const query = args[0] === "status" ? "status" : args.at(-1);
    const result = replies[query];
    assert.notEqual(result, undefined, args.join(" "));
    if (result instanceof Error) throw result;
    return result;
  });
  syncBuiltinESMExports();

  const cases = [
    ["clean", {}, null],
    ["missing tag", { [tagRef]: failure(1) }, tag],
    ["Git could not start", { [tagRef]: failure(null) }, "fixture Git failure"],
    ["failed HEAD", { HEAD: failure(128) }, "HEAD"],
    ["failed status", { status: failure(128) }, "status"],
    ["tag points elsewhere", { HEAD: "other" }, tag],
    ["dirty release file", { status: " M Cargo.lock\n" }, "Cargo.lock"],
  ];
  for (const [name, overrides, detail] of cases) {
    await t.test(name, async () => {
      replies = { [tagRef]: "commit\n", HEAD: "commit\n", status: "", ...overrides };
      errors.length = 0;
      const run = import(`../release.mjs?verify=${encodeURIComponent(name)}`);
      if (detail === null) {
        await run;
      } else {
        await assert.rejects(run, error => error === stop);
        assert.ok(errors.some(message => message.includes(detail)));
        if (overrides[tagRef]?.status === 1) assert.ok(errors.every(message => !message.includes("fixture Git failure")));
      }
    });
  }
});
