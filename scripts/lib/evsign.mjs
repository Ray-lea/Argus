// Testable Authenticode PE verification, evsign CLI argument construction,
// output redaction, transient-network retry and download host enforcement.
// Never logs, persists or includes secret values in thrown errors.
import { createHash } from "node:crypto";
import { setTimeout as delay } from "node:timers/promises";
import { verifyPeArchitecture } from "./windows-target.mjs";

export const DEFAULT_CLI_URL = "https://down.evsign.cn/software/evsign_v3.0.0.exe";
const CLI_SHA256 = "5eb05d25b29474debc93d3b288e9a81431fd3692c08b2ae9e800dc6c476df445";
export const ALLOWED_CLI_HOSTS = new Set(["mc.evsign.cn", "down.evsign.cn"]);
const ALLOWED_TIMESTAMPS = new Set(["auto", "cloud", "digicert"]);
const ALLOWED_NETWORKS = new Set(["direct", "cdn"]);

export function sha256Hex(bytes) {
  return createHash("sha256").update(bytes).digest("hex");
}

export function signedArtifactPrefix(version, arch, commit, mode) {
  if (!/^[a-f0-9]{40}$/.test(commit ?? "")) throw new Error("A complete GitHub commit ID is required");
  if (mode === "--release-artifacts") return `Argus_${version}_${arch}`;
  if (mode === "--verification-artifacts") return `Argus_${version}_${commit.slice(0, 7)}_${arch}`;
  throw new Error("Unknown signed artifact mode");
}

export function peHeaders(data) {
  if (data.length < 0x40 || data.readUInt16LE(0) !== 0x5a4d) throw new Error("Not a PE file");
  const pe = data.readUInt32LE(0x3c);
  if (pe + 24 > data.length || data.readUInt32LE(pe) !== 0x4550) throw new Error("Invalid PE header");
  const optional = pe + 24;
  const magic = data.readUInt16LE(optional);
  const directories = magic === 0x20b ? optional + 112 : magic === 0x10b ? optional + 96 : 0;
  if (!directories || directories + 40 > data.length) throw new Error("Invalid optional PE header");
  const security = directories + 32;
  return {
    checksum: optional + 64,
    security,
    certificate: data.readUInt32LE(security),
    certificateSize: data.readUInt32LE(security + 4),
  };
}

// Signing may change only the PE checksum, certificate directory entry, 8-byte
// alignment zero-padding and appended PKCS #7 certificate table. Every byte of
// executable code and resources must remain untouched.
export function verifySignedPayload(original, signed) {
  const before = peHeaders(original);
  const after = peHeaders(signed);
  if (before.certificateSize !== 0) throw new Error("The input is already signed");
  if (
    before.security !== after.security ||
    after.certificateSize < 8 ||
    after.certificate % 8 !== 0 ||
    after.certificate < original.length ||
    after.certificate - original.length > 7 ||
    after.certificate + after.certificateSize !== signed.length
  ) {
    throw new Error("Invalid signed PE layout");
  }
  const left = Buffer.from(original);
  const right = Buffer.from(signed.subarray(0, original.length));
  for (const data of [left, right]) {
    data.fill(0, before.checksum, before.checksum + 4);
    data.fill(0, before.security, before.security + 8);
  }
  if (!left.equals(right) || signed.subarray(original.length, after.certificate).some((v) => v !== 0)) {
    throw new Error("Signing changed executable content");
  }
}

export function resolveSignConfig(env = process.env) {
  const rawKey = String(env.EVSIGN_KEY ?? "").replace(/[\r\n]+$/, "");
  const key = rawKey.trim();
  if (!key) throw new Error("Missing required EVSIGN_KEY secret");
  if (!/^[A-Za-z0-9][A-Za-z0-9_-]{7,127}$/.test(key)) {
    throw new Error("Invalid EVSIGN_KEY format (expected UUID or alphanumeric key token)");
  }

  const rawPassword = String(env.EVSIGN_PASSWORD ?? "").replace(/[\r\n]+$/, "");
  if (/[\x00-\x1f\x7f]/.test(rawPassword)) {
    throw new Error("Invalid EVSIGN_PASSWORD format (control characters are not allowed)");
  }

  const rawCert = String(env.EVSIGN_CERT_ID ?? "").trim();
  const certId = rawCert === "" ? "0" : rawCert;
  if (!/^\d+$/.test(certId)) {
    throw new Error("Invalid EVSIGN_CERT_ID variable (expected non-negative integer, or unset for 0)");
  }

  const timestamp = String(env.EVSIGN_TIMESTAMP ?? "").trim() || "auto";
  if (!ALLOWED_TIMESTAMPS.has(timestamp)) {
    throw new Error(`Unsupported EVSIGN_TIMESTAMP value "${timestamp}" (expected auto, cloud or digicert)`);
  }

  const explicitNetwork = String(env.EVSIGN_NETWORK ?? "").trim();
  if (explicitNetwork !== "" && !ALLOWED_NETWORKS.has(explicitNetwork)) {
    throw new Error(`Unsupported EVSIGN_NETWORK value "${explicitNetwork}" (expected direct or cdn)`);
  }
  const networks = explicitNetwork === "cdn" ? ["cdn", "cdn"] : explicitNetwork === "direct" ? ["direct", "direct"] : ["direct", "cdn", "cdn"];

  return {
    key,
    password: rawPassword,
    certId,
    timestamp,
    networks,
    rawSecrets: [rawKey, key, rawPassword, rawPassword.trim()].filter(Boolean),
  };
}

export function buildSignArgs(files, config, network = config.networks[0]) {
  if (!Array.isArray(files) || files.length === 0) {
    throw new Error("At least one PE file path is required for signing");
  }
  const args = ["sign", ...files, "--key", config.key, "--cert", config.certId, "--alg", "sha256", "-t", config.timestamp, "--network", network];
  if (config.password !== "") {
    args.push("-p", config.password);
  }
  return args;
}

function escapeRegExp(value) {
  return value.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

// Scrubs any exact, trimmed or URL-encoded secret values as well as CLI flag or
// header patterns before child output can reach stdout, stderr or error logs.
export function redactSecrets(text, secrets = []) {
  let out = String(text ?? "");
  if (!out) return out;
  const candidates = new Set();
  for (const item of secrets) {
    const raw = String(item ?? "");
    if (!raw) continue;
    candidates.add(raw);
    if (raw.trim()) candidates.add(raw.trim());
    const encoded = encodeURIComponent(raw);
    if (encoded) candidates.add(encoded);
    if (raw.trim()) candidates.add(encodeURIComponent(raw.trim()));
  }
  const ordered = [...candidates].sort((a, b) => b.length - a.length);
  for (const token of ordered) {
    const flags = token.length >= 6 && /^[A-Za-z0-9_-]+$/.test(token) ? "gi" : "g";
    out = out.replace(new RegExp(escapeRegExp(token), flags), "[REDACTED]");
  }
  out = out.replace(/((?:^|[\s"'`])(?:--?key|--?password|-p))(?:\s+|=)(?:"[^"]*"|'[^']*'|[^\s"'`]+)/gi, "$1 [REDACTED]");
  out = out.replace(/((?:X-Key|X-Password)\s*:\s*)\S+/gi, "$1[REDACTED]");
  return out;
}

export function emitGitHubMasks(secrets, write = (line) => process.stdout.write(`${line}\n`), env = process.env) {
  if (env.GITHUB_ACTIONS !== "true") return;
  const seen = new Set();
  for (const secret of secrets) {
    for (const part of String(secret ?? "").split(/\r?\n/)) {
      for (const candidate of [part, part.trim()]) {
        if (candidate && !seen.has(candidate)) {
          seen.add(candidate);
          write(`::add-mask::${candidate}`);
        }
      }
    }
  }
}

export function transientSignFailure(sanitizedOutput) {
  const text = String(sanitizedOutput ?? "");
  if (
    /白名单|不在列表|可签文件|未授权|密钥错误|密钥无效|密码错误|证书无效|权限不足|余额|已过期|allowlist|whitelist|not in list|unauthorized|forbidden|invalid key|wrong password|permission denied/i.test(
      text,
    )
  ) {
    return false;
  }
  return /\b(?:timeout|timed out|ETIMEDOUT|ECONNRESET|ECONNREFUSED|EAI_AGAIN|ENETUNREACH|EHOSTUNREACH|EOF|502|503|504|520|522|524)\b|dial tcp|tls handshake|connection reset|network|超时|网络|连接失败/i.test(
    text,
  );
}

export async function signBatchWithRetry({
  files,
  config,
  prepareAttempt,
  invokeCli,
  verifyAttempt,
  wait = delay,
  log = (msg) => console.log(msg),
}) {
  const attempts = config.networks.length;
  for (let i = 0; i < attempts; i++) {
    const network = config.networks[i];
    prepareAttempt();
    const args = buildSignArgs(files, config, network);
    const raw = await invokeCli(args);
    const stdout = redactSecrets(raw.stdout, config.rawSecrets);
    const stderr = redactSecrets(raw.stderr, config.rawSecrets);
    const combined = [stdout.trim(), stderr.trim()].filter(Boolean).join("\n");
    if (raw.error) {
      const errText = redactSecrets(raw.error.message ?? String(raw.error), config.rawSecrets);
      if (i + 1 < attempts && transientSignFailure(errText)) {
        const pause = 3000 * (i + 1);
        log(`[evsign] Transient invocation error on ${network} channel; retrying in ${pause / 1000}s (${i + 2}/${attempts}).`);
        await wait(pause);
        continue;
      }
      throw new Error(`evsign CLI invocation failed (${network}): ${errText}`);
    }
    if (raw.status === 0) {
      verifyAttempt();
      if (stdout.trim()) log(stdout.trim());
      return { network, attempt: i + 1 };
    }
    if (i + 1 < attempts && transientSignFailure(combined)) {
      const pause = 3000 * (i + 1);
      log(`[evsign] Transient signing failure (exit ${raw.status}, channel ${network}); retrying in ${pause / 1000}s (${i + 2}/${attempts}).`);
      await wait(pause);
      continue;
    }
    const detail = combined ? `\n${combined}` : "";
    throw new Error(`evsign failed with exit code ${raw.status ?? "unknown"} (channel ${network})${detail}`);
  }
  throw new Error("evsign retry budget exhausted");
}

export function validateCliUrl(rawUrl) {
  let parsed;
  try {
    parsed = new URL(rawUrl);
  } catch {
    throw new Error("Invalid EVSIGN_CLI_URL");
  }
  if (parsed.protocol !== "https:" || !ALLOWED_CLI_HOSTS.has(parsed.hostname.toLowerCase())) {
    throw new Error(`Refusing untrusted evsign CLI download origin: ${parsed.origin}`);
  }
  return parsed.href;
}

export function verifyCliHash(bytes, expectedSha256 = CLI_SHA256) {
  const actualHash = sha256Hex(bytes);
  if (actualHash !== expectedSha256.toLowerCase()) {
    throw new Error(`evsign CLI SHA-256 mismatch: expected ${expectedSha256}, got ${actualHash}`);
  }
  return actualHash;
}

export async function fetchCliBinary({
  url = DEFAULT_CLI_URL,
  expectedSha256 = CLI_SHA256,
  fetchImpl = globalThis.fetch,
  wait = delay,
  attempts = 3,
} = {}) {
  const initialUrl = validateCliUrl(url);
  const normalizedHash = String(expectedSha256 ?? "").trim().toLowerCase();
  if (!/^[a-f0-9]{64}$/.test(normalizedHash)) {
    throw new Error("Invalid evsign client pin (expected 64-character hex SHA-256)");
  }

  let lastError;
  for (let attempt = 1; attempt <= attempts; attempt++) {
    try {
      let current = initialUrl;
      let response = null;
      for (let hop = 0; hop <= 5; hop++) {
        response = await fetchImpl(current, {
          redirect: "manual",
          signal: AbortSignal.timeout(60_000),
        });
        if ([301, 302, 303, 307, 308].includes(response.status)) {
          const location = response.headers.get("location");
          await response.body?.cancel();
          if (!location) throw new Error(`Redirect HTTP ${response.status} without Location header`);
          if (hop === 5) throw new Error("evsign CLI download exceeded redirect limit");
          current = validateCliUrl(new URL(location, current).href);
          continue;
        }
        break;
      }
      if (!response?.ok) {
        throw new Error(`evsign CLI download failed: HTTP ${response?.status ?? "unknown"}`);
      }
      const bytes = Buffer.from(await response.arrayBuffer());
      verifyPeArchitecture(bytes, "x64");
      const headers = peHeaders(bytes);
      if (headers.certificateSize === 0) {
        throw new Error("Downloaded evsign CLI binary lacks an embedded Authenticode signature");
      }
      const actualHash = verifyCliHash(bytes, normalizedHash);
      return { bytes, sha256: actualHash, finalUrl: current };
    } catch (error) {
      lastError = error;
      if (
        attempt === attempts ||
        /Refusing untrusted|Invalid EVSIGN_CLI|lacks an embedded|SHA-256 mismatch|Not a PE|Invalid .*PE|does not match expected/i.test(
          error.message,
        )
      ) {
        throw error;
      }
      await wait(3000 * attempt);
    }
  }
  throw lastError;
}
