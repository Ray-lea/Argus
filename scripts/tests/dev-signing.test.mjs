import assert from "node:assert/strict";
import { createHash, webcrypto } from "node:crypto";
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { developmentCopies, fingerprint } from "../lib/dev-signing.mjs";

function workspace(t) {
  const root = mkdtempSync(join(tmpdir(), "argus-watch-signing-"));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  return (...parts) => join(root, ...parts);
}

async function check(bytes, point) {
  const key = await webcrypto.subtle.importKey("raw", Buffer.concat([Buffer.of(4), point]), { name: "ECDSA", namedCurve: "P-256" }, false, ["verify"]);
  const hash = createHash("sha256").update(bytes.subarray(0, -144)).digest();
  const message = Buffer.concat([bytes.subarray(-144, -64), hash]);
  return webcrypto.subtle.verify({ name: "ECDSA", hash: "SHA-256" }, key, bytes.subarray(-64), message);
}

test("a watcher signs multiple distinct builds, never the Cargo output or another session", async (t) => {
  const path = workspace(t);
  const source = path("build.exe");
  const sign = await developmentCopies(source);
  const next = await developmentCopies(source);
  async function build(signer, n, content) {
    writeFileSync(source, content);
    const copy = path(n);
    await signer(copy, await fingerprint(source));
    const bytes = readFileSync(copy);
    assert.deepEqual(readFileSync(source), content);
    assert.deepEqual(bytes.subarray(0, -144), content);
    assert.equal(bytes.subarray(-144, -128).toString(), "Argus.Dev.IPC.v1");
    return bytes;
  }
  const first = await build(sign, "one.exe", Buffer.alloc(1024, 1));
  const second = await build(sign, "two.exe", Buffer.alloc(256 * 1024 + 1, 2));
  const other = await build(next, "other.exe", Buffer.alloc(1024, 1));
  const point = first.subarray(-128, -64);
  assert.deepEqual(point, second.subarray(-128, -64));
  assert.notDeepEqual(point, other.subarray(-128, -64));
  assert(await check(first, point));
  assert(await check(second, point));
  assert(!(await check(other, point)));
  for (const index of [0, second.length - 145, second.length - 144, second.length - 80, second.length - 1]) {
    const changed = Buffer.from(second);
    changed[index] ^= 1;
    assert(!(await check(changed, point)));
  }
});

test("a changed build is discarded and an existing destination is left alone", async (t) => {
  const path = workspace(t);
  const source = path("build.exe");
  const destination = path("run.exe");
  const sign = await developmentCopies(source);
  writeFileSync(source, "first");
  const first = await fingerprint(source);
  writeFileSync(source, "second");
  await assert.rejects(sign(destination, first));
  assert(!existsSync(destination));
  writeFileSync(destination, "previous copy");
  await assert.rejects(sign(destination, await fingerprint(source)), { code: "EEXIST" });
  assert.equal(readFileSync(destination, "utf8"), "previous copy");
});
