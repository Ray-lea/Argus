import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";
import { rm, writeFile } from "node:fs/promises";
import { join } from "node:path";
import test from "node:test";
import { artifactOf, readPqConfig, statement, verifyPq } from "../lib/update-signature.mjs";
import { pqFixture as fixture, pqSign } from "./pq-test-key.mjs";
import { releaseFixture } from "./release-fixture.mjs";

test("OpenSSL accepts the Rust signer's signature, and both bind the file, version and artifact", () => {
  const { keys, required } = readPqConfig({ pqPubkeys: [fixture.publicKey] });
  assert.equal(required, false);
  assert.equal(keys[0].id, fixture.keyId);
  const data = Buffer.from(fixture.data);
  for (const signature of [fixture.signature, fixture.opensslSignature, pqSign(fixture.artifact, "v1.2.3", data)])
    assert.equal(verifyPq(keys, fixture.artifact, fixture.version, data, signature), fixture.keyId);
  const check = (artifact, version, body, signature = fixture.signature) => () => verifyPq(keys, artifact, version, body, signature);
  assert.throws(check(fixture.artifact, fixture.version, Buffer.from(`${fixture.data}!`)), /does not match/);
  assert.throws(check(fixture.artifact, "1.2.4", data), /does not match/);
  assert.throws(check("windows-aarch64-installer", fixture.version, data), /does not match/);
  assert.throws(check(fixture.artifact, fixture.version, data, "AAAA"), /malformed/);
  assert.throws(() => verifyPq([], fixture.artifact, fixture.version, data, fixture.signature), /unknown key/);
});

test("statements and artifact names follow the Rust crate", () => {
  assert.equal(artifactOf("Argus_1.2.3-beta.1_x64-setup.exe"), "windows-x86_64-installer");
  assert.equal(artifactOf("Argus_1.2.3_arm64-setup.exe"), "windows-aarch64-installer");
  assert.equal(artifactOf("release-notes.json"), "release-notes");
  assert.equal(artifactOf("Argus_1.2.3_x64.exe"), null);
  assert.equal(artifactOf("stable-notes.json"), null);
  const sha512 = createHash("sha512").update("x").digest("hex");
  assert.equal(statement("release-notes", "v1.2.3", Buffer.from("x")).toString(), `artifact:release-notes\nversion:1.2.3\nsha512:${sha512}\n`);
  for (const version of ["", "1.2.3\nartifact:release-notes", "1 2", "1".repeat(65)])
    assert.throws(() => statement("release-notes", version, Buffer.alloc(0)), /invalid version/);
});

test("post-quantum key settings are checked before a release", () => {
  assert.deepEqual(readPqConfig({ pubkey: "x" }), { keys: [], required: false });
  assert.deepEqual(readPqConfig(undefined), { keys: [], required: false });
  assert.throws(() => readPqConfig({ pqPubkeys: ["AAAA"] }), /not an ML-DSA-65 public key/);
  assert.throws(() => readPqConfig({ pqPubkeys: fixture.publicKey }), /not a list/);
  assert.throws(() => readPqConfig({ pqPubkeys: [fixture.publicKey, fixture.publicKey] }), /twice/);
  assert.throws(() => readPqConfig({ pqRequired: true }), /pqPubkeys is empty/);
  assert.throws(() => readPqConfig({ pqPubkeys: [fixture.publicKey], pqRequired: "yes" }), /true or false/);
  assert.equal(readPqConfig({ pqPubkeys: [fixture.publicKey], pqRequired: true }).required, true);
});

test("check-signature and manifest require the ML-DSA signature once keys are listed", async t => {
  const f = await releaseFixture(t);
  await f.configure({ pqPubkeys: [fixture.publicKey] });
  const installer = "Argus_1.2.3_x64-setup.exe";
  const body = Buffer.from("fixture installer");
  await writeFile(join(f.root, installer), body);
  await writeFile(join(f.root, `${installer}.sig`), f.minisign(body, "1.2.3"));
  await writeFile(join(f.root, `${installer}.pqsig`), pqSign("windows-x86_64-installer", "1.2.3", body));
  f.run("release-notes", "1.2.3", "release-notes.json");
  const notes = readFileSync(join(f.root, "release-notes.json"));
  await writeFile(join(f.root, "release-notes.json.sig"), f.minisign(notes, "1.2.3"));
  await writeFile(join(f.root, "release-notes.json.pqsig"), pqSign("release-notes", "1.2.3", notes));

  assert.match(f.run("check-signature", "1.2.3", installer, `${installer}.sig`), new RegExp(fixture.keyId));
  assert.match(f.run("check-signature", "1.2.3", "release-notes.json", "release-notes.json.sig"), /release-notes/);
  const manifest = () =>
    JSON.parse(f.run("manifest", "1.2.3", installer, `${installer}.sig`, "release-notes.json", "release-notes.json.sig"));
  const listed = manifest();
  for (const key of ["windows-x86_64", "windows-x86_64-nsis"])
    assert.equal(listed.platforms[key].pqSignature, readFileSync(join(f.root, `${installer}.pqsig`), "utf8"));
  assert.equal(listed.argus.pqSignature, readFileSync(join(f.root, "release-notes.json.pqsig"), "utf8"));

  // Signed for the other architecture: refused.
  await writeFile(join(f.root, `${installer}.pqsig`), pqSign("windows-aarch64-installer", "1.2.3", body));
  assert.throws(() => f.run("check-signature", "1.2.3", installer, `${installer}.sig`), /does not match/);
  // Missing: refused, unless optional (the website mirrors older releases).
  await rm(join(f.root, `${installer}.pqsig`));
  assert.throws(() => f.run("check-signature", "1.2.3", installer, `${installer}.sig`), /ARGUS_PQ_SIGNING_KEY/);
  assert.match(f.run("check-signature", "1.2.3", installer, `${installer}.sig`, "--pq-optional"), /\[skip\]/);
  assert.throws(manifest, /ARGUS_PQ_SIGNING_KEY/);

  // Before keys are listed, releases are signed and checked as before.
  await f.configure({});
  assert.doesNotMatch(f.run("check-signature", "1.2.3", "release-notes.json", "release-notes.json.sig"), /Post-quantum signature by/);
  const plain = manifest();
  assert.equal(plain.platforms["windows-x86_64"].pqSignature, undefined);
  assert.equal(plain.argus.pqSignature, undefined);
  // A tag cannot carry a broken key list.
  await f.configure({ pqRequired: true });
  assert.throws(() => f.run("check-signature", "1.2.3", installer, `${installer}.sig`), /pqPubkeys is empty/);
});
