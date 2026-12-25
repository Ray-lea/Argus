import assert from "node:assert/strict";
import { test } from "node:test";
import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { FOLDER, SHA256, URL, VERSION, download } from "../lib/cargo-audit.mjs";

const bytes = Buffer.from("archive");
const sha256 = createHash("sha256").update(bytes).digest("hex");

test("the download is the pinned version's x64 Linux archive", () => {
  assert.match(SHA256, /^[0-9a-f]{64}$/);
  assert.equal(FOLDER, `cargo-audit-x86_64-unknown-linux-gnu-v${VERSION}`);
  assert.equal(URL, `https://github.com/rustsec/rustsec/releases/download/cargo-audit%2Fv${VERSION}/${FOLDER}.tgz`);
});

test("an archive with the pinned digest is returned, another one refused without a second try", async () => {
  let requests = 0;
  const fetchImpl = async (url) => {
    assert.equal(url, URL);
    requests++;
    return new Response(bytes);
  };
  assert.deepEqual(await download({ fetchImpl, sha256, pause: 0 }), bytes);
  await assert.rejects(download({ fetchImpl, pause: 0 }), new RegExp(`${sha256}.*${SHA256}`));
  assert.equal(requests, 2);
});

test("a failed request is tried again, three times at most", async () => {
  const answers = [() => Promise.reject(new Error("reset")), async () => new Response("busy", { status: 503 }), async () => new Response(bytes)];
  let requests = 0;
  assert.deepEqual(await download({ fetchImpl: () => answers[requests++](), sha256, pause: 0 }), bytes);
  assert.equal(requests, 3);
  requests = 0;
  const down = async () => (requests++, new Response("", { status: 503 }));
  await assert.rejects(download({ fetchImpl: down, sha256, pause: 0 }), /HTTP 503/);
  assert.equal(requests, 3);
});

test("both workflows that audit use the pinned program", () => {
  const workflows = join(import.meta.dirname, "../../.github/workflows");
  for (const name of ["check.yml", "nightly.yml"]) {
    const text = readFileSync(join(workflows, name), "utf8");
    assert.match(text, /run: node scripts\/cargo-audit\.mjs$/m, name);
    assert.doesNotMatch(text, /cargo install/, name);
  }
});
