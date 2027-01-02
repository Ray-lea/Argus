import assert from "node:assert/strict";
import { test } from "node:test";
import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { ARGS, VERSION, download, programFor } from "../lib/cargo-deny.mjs";
import { WINDOWS_TARGETS } from "../lib/windows-target.mjs";

const root = join(import.meta.dirname, "../..");
const bytes = Buffer.from("archive");
const url = "https://example.test/cargo-deny.tar.gz";
const sha256 = createHash("sha256").update(bytes).digest("hex");

test("the workflows' runner and a development machine have a pinned build of the same version", () => {
  const linux = programFor("linux", "x64");
  const windows = programFor("win32", "x64");
  for (const program of [linux, windows]) {
    assert.match(program.sha256, /^[0-9a-f]{64}$/);
    assert.equal(program.url, `https://github.com/EmbarkStudios/cargo-deny/releases/download/${VERSION}/${program.folder}.tar.gz`);
  }
  assert.notEqual(linux.sha256, windows.sha256);
  assert.equal(linux.folder, `cargo-deny-${VERSION}-x86_64-unknown-linux-musl`);
  assert.equal(windows.folder, `cargo-deny-${VERSION}-x86_64-pc-windows-msvc`);
  assert.equal(programFor("darwin", "arm64"), undefined);
});

test("an archive with the pinned digest is returned, another one refused without a second try", async () => {
  let requests = 0;
  const fetchImpl = async (address) => {
    assert.equal(address, url);
    requests++;
    return new Response(bytes);
  };
  assert.deepEqual(await download({ url, sha256 }, { fetchImpl, pause: 0 }), bytes);
  const other = "0".repeat(64);
  await assert.rejects(download({ url, sha256: other }, { fetchImpl, pause: 0 }), new RegExp(`${sha256}.*${other}`));
  assert.equal(requests, 2);
});

test("a failed request is tried again, three times at most", async () => {
  const answers = [() => Promise.reject(new Error("reset")), async () => new Response("busy", { status: 503 }), async () => new Response(bytes)];
  let requests = 0;
  assert.deepEqual(await download({ url, sha256 }, { fetchImpl: () => answers[requests++](), pause: 0 }), bytes);
  assert.equal(requests, 3);
  requests = 0;
  const down = async () => (requests++, new Response("", { status: 503 }));
  await assert.rejects(download({ url, sha256 }, { fetchImpl: down, pause: 0 }), /HTTP 503/);
  assert.equal(requests, 3);
});

test("the audit covers every target Argus is published for, and no other", () => {
  const targets = /^targets = \[([^\]]*)\]$/m.exec(readFileSync(join(root, "deny.toml"), "utf8"))[1];
  const published = Object.values(WINDOWS_TARGETS).map(({ rustTarget }) => rustTarget);
  assert.deepEqual([...targets.matchAll(/"([^"]+)"/g)].map(([, target]) => target).sort(), published.sort());
});

test("only the two kinds of advisory without a vulnerability are warnings", () => {
  assert.deepEqual(ARGS.filter((_, index) => ARGS[index - 1] === "--warn"), ["unmaintained", "unsound"]);
  assert.equal(ARGS.at(-1), "advisories");
});

test("both workflows and pnpm check:security run the same audit", () => {
  for (const name of ["check.yml", "nightly.yml"]) {
    const text = readFileSync(join(root, ".github/workflows", name), "utf8");
    assert.match(text, /run: node scripts\/cargo-deny\.mjs$/m, name);
    assert.doesNotMatch(text, /cargo install/, name);
  }
  assert.match(JSON.parse(readFileSync(join(root, "package.json"), "utf8")).scripts["check:security"], /&& node scripts\/cargo-deny\.mjs$/);
});
