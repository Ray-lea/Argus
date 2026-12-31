// A watcher owns a non-extractable key for its lifetime. Only its launch
// copies carry the public key and signature. Cargo's output stays untouched.
import { createHash, webcrypto } from "node:crypto";
import { createReadStream } from "node:fs";
import { open, unlink } from "node:fs/promises";

// Layout shared with argus-service/src/pipe_server/client/development.rs.
const tag = Buffer.from("Argus.Dev.IPC.v1", "ascii");

export async function fingerprint(path) {
  const hash = createHash("sha256");
  for await (const chunk of createReadStream(path)) hash.update(chunk);
  return hash.digest("hex");
}

/** Prepare a copy of the fixed build output, never a caller-supplied digest. */
export async function developmentCopies(executable) {
  const { subtle } = webcrypto;
  const { privateKey, publicKey } = await subtle.generateKey({ name: "ECDSA", namedCurve: "P-256" }, false, ["sign", "verify"]);
  const point = Buffer.from(await subtle.exportKey("raw", publicKey));
  if (point.length !== 65 || point[0] !== 4) throw new Error("unexpected P-256 public key");
  const header = Buffer.concat([tag, point.subarray(1)]);
  return async (destination, expected) => {
    // Sign and write the very same snapshot. A concurrent build must not
    // replace it between fingerprinting, signing and copying.
    const file = await open(destination, "wx");
    try {
      const hash = createHash("sha256");
      for await (const chunk of createReadStream(executable)) {
        hash.update(chunk);
        await file.writeFile(chunk);
      }
      const digest = hash.digest();
      if (digest.toString("hex") !== expected) throw new Error("build changed while preparing the development copy");
      const message = Buffer.concat([header, digest]);
      const signature = Buffer.from(await subtle.sign({ name: "ECDSA", hash: "SHA-256" }, privateKey, message));
      if (signature.length !== 64) throw new Error("unexpected P-256 signature");
      await file.writeFile(Buffer.concat([header, signature]));
    } catch (error) {
      await file.close();
      await unlink(destination);
      throw error;
    }
    await file.close();
  };
}
