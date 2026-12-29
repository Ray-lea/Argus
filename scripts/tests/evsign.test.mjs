import assert from "node:assert/strict";
import { test } from "node:test";
import {
  DEFAULT_CLI_URL,
  buildSignArgs,
  emitGitHubMasks,
  fetchCliBinary,
  peHeaders,
  redactSecrets,
  resolveSignConfig,
  sha256Hex,
  signBatchWithRetry,
  signedArtifactPrefix,
  transientSignFailure,
  validateCliUrl,
  verifyCliHash,
  verifySignedPayload,
} from "../lib/evsign.mjs";

test("signed release files keep the updater names and manual files include the revision", () => {
  const commit = "abcdef01".repeat(5);
  for (const arch of ["x64", "arm64"]) {
    for (const version of ["1.2.3", "1.2.3-beta.1"]) {
      const release = signedArtifactPrefix(version, arch, commit, "--release-artifacts");
      assert.equal(release, `Argus_${version}_${arch}`);
      assert.equal(signedArtifactPrefix(version, arch, commit, "--verification-artifacts"), `Argus_${version}_abcdef0_${arch}`);
    }
  }
  assert.throws(() => signedArtifactPrefix("1.2.3", "x64", "", "--release-artifacts"));
  assert.throws(() => signedArtifactPrefix("1.2.3", "x64", commit, "--invalid"));
});

function executable(magic = 0x20b, length = 513, machine = 0x8664) {
  const data = Buffer.alloc(length, 0x31);
  data.writeUInt16LE(0x5a4d, 0);
  data.writeUInt32LE(0x80, 0x3c);
  data.writeUInt32LE(0x4550, 0x80);
  data.writeUInt16LE(machine, 0x84);
  data.writeUInt16LE(magic, 0x98);
  const directories = 0x98 + (magic === 0x20b ? 112 : 96);
  data.fill(0, directories + 32, directories + 40);
  return data;
}

function signed(original) {
  const { checksum, security } = peHeaders(original);
  const certificate = Math.ceil(original.length / 8) * 8;
  const data = Buffer.alloc(certificate + 16);
  original.copy(data);
  data.writeUInt32LE(12345, checksum);
  data.writeUInt32LE(certificate, security);
  data.writeUInt32LE(16, security + 4);
  data.writeUInt32LE(16, certificate);
  data.writeUInt16LE(0x200, certificate + 4);
  data.writeUInt16LE(2, certificate + 6);
  return data;
}

test("signing may append a certificate and align a 32-bit or 64-bit PE", () => {
  for (const magic of [0x10b, 0x20b]) {
    for (const size of [512, 513, 519]) {
      const input = executable(magic, size);
      assert.doesNotThrow(() => verifySignedPayload(input, signed(input)));
    }
  }
});

test("changed executable bytes, overlays and nonzero alignment padding are rejected", () => {
  const input = executable();
  for (const offset of [2, 0x180, input.length - 1, input.length]) {
    const output = signed(input);
    output[offset] ^= 1;
    assert.throws(() => verifySignedPayload(input, output));
  }
});

test("a removed, overlapping, oversized or truncated certificate is rejected", () => {
  const input = executable();
  const header = peHeaders(input);
  for (const [offset, size] of [
    [0, 0],
    [512, 16],
    [528, 0],
    [520, 10000],
  ]) {
    const output = signed(input);
    output.writeUInt32LE(offset, header.security);
    output.writeUInt32LE(size, header.security + 4);
    assert.throws(() => verifySignedPayload(input, output));
  }
  assert.throws(() => verifySignedPayload(input, signed(input).subarray(0, 520)));
  assert.throws(() => verifySignedPayload(signed(input), signed(input)));
});

test("an invalid or truncated PE header fails before file replacement", () => {
  for (const input of [Buffer.alloc(2), Buffer.alloc(64), executable().subarray(0, 180)]) {
    assert.throws(() => peHeaders(input));
  }
  const input = executable();
  input.writeUInt32LE(0xfffffff0, 0x3c);
  assert.throws(() => peHeaders(input));
});

test("resolveSignConfig applies default certId 0 and optional password without leaking secrets", () => {
  const minimal = resolveSignConfig({
    EVSIGN_KEY: "  11111111-2222-3333-4444-555555555555\r\n",
  });
  assert.equal(minimal.key, "11111111-2222-3333-4444-555555555555");
  assert.equal(minimal.password, "");
  assert.equal(minimal.certId, "0");
  assert.equal(minimal.timestamp, "auto");
  assert.deepEqual(minimal.networks, ["direct", "cdn", "cdn"]);
  assert.deepEqual(buildSignArgs(["C:\\stage\\argus.exe"], minimal), [
    "sign",
    "C:\\stage\\argus.exe",
    "--key",
    "11111111-2222-3333-4444-555555555555",
    "--cert",
    "0",
    "--alg",
    "sha256",
    "-t",
    "auto",
    "--network",
    "direct",
  ]);

  const custom = resolveSignConfig({
    EVSIGN_KEY: "11111111-2222-3333-4444-555555555555",
    EVSIGN_PASSWORD: "6666\n",
    EVSIGN_CERT_ID: "2210",
    EVSIGN_TIMESTAMP: "cloud",
    EVSIGN_NETWORK: "cdn",
  });
  assert.equal(custom.certId, "2210");
  assert.equal(custom.password, "6666");
  assert.deepEqual(custom.networks, ["cdn", "cdn"]);
  assert.deepEqual(buildSignArgs(["a.exe", "b.exe"], custom), [
    "sign",
    "a.exe",
    "b.exe",
    "--key",
    "11111111-2222-3333-4444-555555555555",
    "--cert",
    "2210",
    "--alg",
    "sha256",
    "-t",
    "cloud",
    "--network",
    "cdn",
    "-p",
    "6666",
  ]);

  const badSecret = "bad secret with spaces!";
  assert.throws(
    () => resolveSignConfig({ EVSIGN_KEY: badSecret }),
    (err) => !err.message.includes(badSecret),
  );
  const badPass = "secret\x07pass";
  assert.throws(
    () => resolveSignConfig({ EVSIGN_KEY: "11111111-2222-3333-4444-555555555555", EVSIGN_PASSWORD: badPass }),
    (err) => !err.message.includes("secret"),
  );
  assert.throws(() => resolveSignConfig({ EVSIGN_KEY: "11111111-2222-3333-4444-555555555555", EVSIGN_CERT_ID: "abc" }));
  assert.throws(() => resolveSignConfig({ EVSIGN_KEY: "11111111-2222-3333-4444-555555555555", EVSIGN_TIMESTAMP: "no" }));
});

test("redactSecrets and emitGitHubMasks prevent plaintext leakage of UUID keys and short passwords", () => {
  const uuid = "a1b2c3d4-e5f6-7890-abcd-ef1234567890";
  const pass = "6666";
  const noisy = [
    `Error executing: evsign sign "argus.exe" --key ${uuid.toUpperCase()} -p ${pass}`,
    `Header X-Key: ${uuid} and X-Password: ${pass}`,
    `Encoded=${encodeURIComponent("p@ss/w0rd")} --password="other-value"`,
  ].join("\n");

  const scrubbed = redactSecrets(noisy, [` ${uuid}\n`, pass, "p@ss/w0rd"]);
  assert(!scrubbed.toLowerCase().includes("a1b2c3d4"));
  assert(!scrubbed.includes(pass));
  assert(!scrubbed.includes("p%40ss%2Fw0rd"));
  assert(!scrubbed.includes("other-value"));
  assert(scrubbed.includes("[REDACTED]"));

  const lines = [];
  emitGitHubMasks([`  ${uuid} \r\n`, pass], (line) => lines.push(line), { GITHUB_ACTIONS: "false" });
  assert.deepEqual(lines, []);

  emitGitHubMasks([`  ${uuid} \r\n`, pass], (line) => lines.push(line), { GITHUB_ACTIONS: "true" });
  assert(lines.includes(`::add-mask::${uuid}`));
  assert(lines.includes(`::add-mask::${pass}`));
});

test("signBatchWithRetry falls back from direct to cdn on transient network errors and stops immediately on policy errors", async () => {
  const config = resolveSignConfig({
    EVSIGN_KEY: "11111111-2222-3333-4444-555555555555",
    EVSIGN_PASSWORD: "6666",
  });
  let resets = 0;
  let calls = 0;
  const seenChannels = [];
  const waits = [];
  const res = await signBatchWithRetry({
    files: ["argus.exe"],
    config,
    prepareAttempt: () => {
      resets++;
    },
    invokeCli: async (args) => {
      calls++;
      seenChannels.push(args[args.indexOf("--network") + 1]);
      if (calls === 1) {
        return { status: 1, stdout: "", stderr: `dial tcp: i/o timeout for key ${config.key}`, error: null };
      }
      return { status: 0, stdout: "signed ok", stderr: "", error: null };
    },
    verifyAttempt: () => {},
    wait: async (ms) => waits.push(ms),
    log: () => {},
  });
  assert.equal(res.network, "cdn");
  assert.equal(res.attempt, 2);
  assert.equal(resets, 2);
  assert.deepEqual(seenChannels, ["direct", "cdn"]);
  assert.deepEqual(waits, [3000]);

  // Allowlist / authentication failure: must not retry and must redact secrets from thrown error.
  let policyCalls = 0;
  await assert.rejects(
    signBatchWithRetry({
      files: ["test.exe"],
      config,
      prepareAttempt: () => {},
      invokeCli: async () => {
        policyCalls++;
        return {
          status: 1,
          stdout: "",
          stderr: `文件不在可签文件列表 (key=${config.key}, -p ${config.password})`,
          error: null,
        };
      },
      verifyAttempt: () => {},
      wait: async () => assert.fail("policy errors must not retry"),
      log: () => {},
    }),
    (err) => {
      assert(!err.message.includes(config.key));
      assert(!err.message.includes(config.password));
      assert.match(err.message, /可签文件列表/);
      return true;
    },
  );
  assert.equal(policyCalls, 1);
  assert.equal(transientSignFailure("文件不在可签文件列表，连接超时"), false);
});

test("fetchCliBinary enforces HTTPS allowlisted hosts across redirects and verifies signed x64 PE", async () => {
  assert.throws(() => validateCliUrl("http://mc.evsign.cn/evsign-client-cli-windows-latest"));
  assert.throws(() => validateCliUrl("https://evil.example.com/evsign.exe"));

  const signedCli = signed(executable(0x20b, 600, 0x8664));
  const digest = sha256Hex(signedCli);

  // Redirect to an untrusted host is refused before downloading body.
  await assert.rejects(
    fetchCliBinary({
      url: DEFAULT_CLI_URL,
      fetchImpl: async () => ({
        status: 302,
        ok: false,
        headers: new Headers({ location: "https://attacker.invalid/evsign.exe" }),
        body: { cancel: async () => {} },
      }),
    }),
    /Refusing untrusted evsign CLI download origin/,
  );

  // Unsigned PE is refused even from an allowed host.
  const unsignedCli = executable(0x20b, 600, 0x8664);
  await assert.rejects(
    fetchCliBinary({
      url: DEFAULT_CLI_URL,
      fetchImpl: async () => ({
        status: 200,
        ok: true,
        headers: new Headers(),
        arrayBuffer: async () => unsignedCli.buffer.slice(unsignedCli.byteOffset, unsignedCli.byteOffset + unsignedCli.byteLength),
      }),
    }),
    /lacks an embedded Authenticode signature/,
  );

  // Neither omission nor an empty pin can disable digest checking.
  assert.throws(() => verifyCliHash(signedCli), /SHA-256 mismatch/);
  assert.throws(() => verifyCliHash(Buffer.concat([signedCli, Buffer.of(1)]), digest), /SHA-256 mismatch/);
  await assert.rejects(fetchCliBinary({ expectedSha256: "" }), /Invalid evsign client pin/);
  await assert.rejects(
    fetchCliBinary({ fetchImpl: async () => new Response(signedCli) }),
    /SHA-256 mismatch/,
  );

  // Valid redirect mc.evsign.cn -> down.evsign.cn with SHA-256 verification.
  const latest = "https://mc.evsign.cn/evsign-client-cli-windows-latest";
  const fetched = await fetchCliBinary({
    url: latest,
    expectedSha256: digest.toUpperCase(),
    fetchImpl: async (requestedUrl) => {
      if (requestedUrl === latest) {
        return {
          status: 302,
          ok: false,
          headers: new Headers({ location: "https://down.evsign.cn/software/evsign_cli_v3.0.2.exe" }),
          body: { cancel: async () => {} },
        };
      }
      return {
        status: 200,
        ok: true,
        headers: new Headers(),
        arrayBuffer: async () => signedCli.buffer.slice(signedCli.byteOffset, signedCli.byteOffset + signedCli.byteLength),
      };
    },
  });
  assert.equal(fetched.sha256, digest);
  assert.equal(fetched.finalUrl, "https://down.evsign.cn/software/evsign_cli_v3.0.2.exe");
});
