import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { keyOf } from "../workers/catalog.mjs";

// Bucket-scoped credentials can be limited to S3. Use the same token and
// Cloudflare's documented access key derivation. Never persist or log either key.
async function verifyToken(account, token, request) {
  for (const owner of ["accounts/" + account, "user"]) {
    const response = await request("https://api.cloudflare.com/client/v4/" + owner + "/tokens/verify", {
      headers: { Authorization: "Bearer " + token },
      redirect: "error",
      signal: AbortSignal.timeout(15000),
    });
    if (!response.ok) {
      await response.body?.cancel();
      continue;
    }
    const { result } = await response.json();
    if (result?.status === "active" && /^[a-f0-9]{32}$/i.test(result.id)) return result.id;
  }
  throw Error("Could not verify the deployment token for R2");
}

export async function bucketAccess(account, token, bucket, { request = fetch, spawn = spawnSync } = {}) {
  assert(/^[a-f0-9]{32}$/i.test(account));
  assert.equal(bucket, "argustask-releases");
  const id = await verifyToken(account, token, request);
  const secret = createHash("sha256").update(token).digest("hex");
  const command = (operation, args) => {
    const r = spawn(
      "aws",
      [
        "s3api",
        operation,
        "--bucket",
        bucket,
        "--endpoint-url",
        "https://" + account + ".r2.cloudflarestorage.com",
        "--output",
        "json",
        "--region",
        "auto",
        "--no-cli-pager",
        ...args,
      ],
      {
        env: {
          PATH: process.env.PATH,
          AWS_ACCESS_KEY_ID: id,
          AWS_SECRET_ACCESS_KEY: secret,
          AWS_EC2_METADATA_DISABLED: "true",
          AWS_REQUEST_CHECKSUM_CALCULATION: "when_required",
          AWS_RESPONSE_CHECKSUM_VALIDATION: "when_required",
          AWS_MAX_ATTEMPTS: "3",
        },
        windowsHide: true,
        encoding: "utf8",
        timeout: 180000,
      },
    );
    if (r.status !== 0) {
      const reason =
        r.error?.code === "ENOENT"
          ? "AWS CLI missing"
          : /\bAccessDenied\b/.test(r.stderr ?? "")
            ? "AccessDenied"
            : "request failed";
      throw Error("R2 " + operation + ": " + reason);
    }
    return JSON.parse(r.stdout);
  };
  const list = command("list-objects-v2", ["--no-paginate", "--max-keys", "1000"]);
  assert(list.IsTruncated === false && !list.NextContinuationToken, "Incomplete S3 inventory");
  const items = list.Contents ?? [];
  assert(Array.isArray(items) && list.KeyCount === items.length, "Invalid S3 inventory");
  return {
    inventory: { success: true, result: items.map((item) => ({ key: item.Key, size: item.Size })) },
    put(file, source) {
      const uploaded = command("put-object", [
        "--key",
        keyOf(file),
        "--body",
        source,
        "--content-type",
        "application/octet-stream",
        "--storage-class",
        "STANDARD",
      ]);
      assert(uploaded.ETag, "R2 upload did not return an ETag");
    },
  };
}
