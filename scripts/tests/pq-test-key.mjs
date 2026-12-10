// The throwaway ML-DSA-65 key that the Rust tests of argus-update-signature
// use too (crates/argus-update-signature/tests/fixture.json), never a release
// key: signs update files in script tests the way the release signer does.
import { createPrivateKey, sign } from "node:crypto";
import { readFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { statement } from "../lib/update-signature.mjs";

export const pqFixture = JSON.parse(
  readFileSync(join(resolve(import.meta.dirname, "../.."), "crates/argus-update-signature/tests/fixture.json"), "utf8"),
);

// PKCS#8 holding the 32-byte seed, as OpenSSL takes it.
const secret = createPrivateKey({
  key: Buffer.concat([
    Buffer.from("3034020100300b060960864801650304031204228020", "hex"),
    Buffer.from(pqFixture.secretKey.split(":")[1], "base64"),
  ]),
  format: "der",
  type: "pkcs8",
});

/** The `.pqsig` text for a file, as `argus-update-signer` writes it. */
export function pqSign(artifact, version, data) {
  const signed = sign(null, statement(artifact, version, data), { key: secret, context: Buffer.from("argus-update-v1") });
  return Buffer.concat([Buffer.from(pqFixture.keyId, "hex"), signed]).toString("base64");
}
