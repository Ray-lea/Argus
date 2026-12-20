// ML-DSA-65 update signatures (crates/argus-update-signature), checked with
// Node's OpenSSL: an implementation independent of the Rust code the app and
// the signer use. A signature covers a statement of the artifact, its version
// and the file's SHA-512, with the FIPS 204 context string `argus-update-v1`.
import { createHash, createPublicKey, verify } from "node:crypto";

const CONTEXT = Buffer.from("argus-update-v1");
// SubjectPublicKeyInfo of an ML-DSA-65 key (OID 2.16.840.1.101.3.4.3.18), before the key itself.
const SPKI_PREFIX = Buffer.from("308207b2300b0609608648016503040312038207a100", "hex");
const PUBLIC_KEY_BYTES = 1952;
const SIGNATURE_BYTES = 3309;
const KEY_ID_BYTES = 8;
const BASE64 = /^[A-Za-z0-9+/]+={0,2}$/;

/** What a release file holds, by the name the release workflow gives it; null for others. */
export function artifactOf(name) {
  if (name.endsWith("_x64-setup.exe")) return "windows-x86_64-installer";
  if (name.endsWith("_arm64-setup.exe")) return "windows-aarch64-installer";
  if (name === "release-notes.json" || /^release-notes\.[a-z]{2,3}-[A-Z]{2}\.json$/.test(name)) return "release-notes";
  return null;
}

export function statement(artifact, version, data) {
  const plain = version.replace(/^v/, "");
  if (!/^[0-9A-Za-z.+-]{1,64}$/.test(plain)) throw new Error(`invalid version for a post-quantum signature: ${version}`);
  const digest = createHash("sha512").update(data).digest("hex");
  return Buffer.from(`artifact:${artifact}\nversion:${plain}\nsha512:${digest}\n`);
}

const decode = (text) => (BASE64.test(text) ? Buffer.from(text, "base64") : Buffer.alloc(0));
const keyIdOf = (raw) => createHash("sha256").update(raw).digest().subarray(0, KEY_ID_BYTES).toString("hex");

/**
 * The post-quantum keys in the `updater` section of resources/app.json:
 * `pqPubkeys` (base64 public keys) and `pqRequired`. Throws on a key that is
 * not an ML-DSA-65 public key, a key listed twice, or `pqRequired` without keys.
 */
export function readPqConfig(updater = {}) {
  const listed = updater.pqPubkeys ?? [];
  if (!Array.isArray(listed)) throw new Error("updater.pqPubkeys is not a list");
  const keys = listed.map((text, index) => {
    const raw = typeof text === "string" ? decode(text.trim()) : Buffer.alloc(0);
    if (raw.length !== PUBLIC_KEY_BYTES) throw new Error(`updater.pqPubkeys[${index}] is not an ML-DSA-65 public key`);
    const key = createPublicKey({ key: Buffer.concat([SPKI_PREFIX, raw]), format: "der", type: "spki" });
    return { id: keyIdOf(raw), key };
  });
  if (new Set(keys.map((k) => k.id)).size !== keys.length) throw new Error("updater.pqPubkeys lists a key twice");
  const required = updater.pqRequired ?? false;
  if (typeof required !== "boolean") throw new Error("updater.pqRequired is not true or false");
  if (required && !keys.length) throw new Error("updater.pqRequired is set but updater.pqPubkeys is empty");
  return { keys, required };
}

/** Checks a signature (`.pqsig` text); returns the id of the key that made it, or throws why not. */
export function verifyPq(keys, artifact, version, data, text) {
  const raw = decode(text.trim());
  if (raw.length !== KEY_ID_BYTES + SIGNATURE_BYTES) throw new Error("malformed post-quantum signature");
  const id = raw.subarray(0, KEY_ID_BYTES).toString("hex");
  const key = keys.find((k) => k.id === id);
  if (!key) throw new Error(`post-quantum signature from an unknown key (${id})`);
  const message = statement(artifact, version, data);
  if (!verify(null, message, { key: key.key, context: CONTEXT }, raw.subarray(KEY_ID_BYTES)))
    throw new Error("post-quantum signature does not match");
  return id;
}
