// Build from published GitHub assets and the public key used by installed Argus copies.
import { createHash, randomUUID } from "node:crypto";
import { execFileSync } from "node:child_process";
import { createReadStream, createWriteStream } from "node:fs";
import { copyFile, mkdir, readFile, rename, rm, stat, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { Readable, Transform } from "node:stream";
import { pipeline } from "node:stream/promises";
import { setTimeout as delay } from "node:timers/promises";

export const repo = "https://github.com/Ray-lea/Argus";
export const origin = "https://argustask.com";
export const downloadOrigin = "https://dl.argustask.com";
export const feedOrigin = "https://update.argustask.com";
export const assetLimit = 25 * 1024 * 1024;
const transferLimit = 256 * 1024 * 1024;
const versionPattern =
  /^(?:0|[1-9]\d*)\.(?:0|[1-9]\d*)\.(?:0|[1-9]\d*)(?:-[0-9A-Za-z]+(?:[.-][0-9A-Za-z]+)*)?$/;

export function filenames(version, hasArm64 = false) {
  if (!versionPattern.test(version))
    throw Error(`Invalid release version: ${version}`);
  const base = {
    installer: `Argus_${version}_x64-setup.exe`,
    portable: `Argus_${version}_x64.exe`,
  };
  if (!hasArm64) return base;
  return {
    ...base,
    installerArm64: `Argus_${version}_arm64-setup.exe`,
    portableArm64: `Argus_${version}_arm64.exe`,
  };
}

export function readChecksums(text, names) {
  const checksums = new Map();
  for (const line of text.trim().split(/\r?\n/)) {
    const match = /^([a-f0-9]{64}) [ *]([^/\\]+)$/i.exec(line);
    if (!match || checksums.has(match[2]))
      throw Error("Invalid or duplicate release checksum");
    checksums.set(match[2], match[1].toLowerCase());
  }
  for (const name of names)
    if (!checksums.has(name)) throw Error(`Missing checksum for ${name}`);
  return checksums;
}

// With `optional`, a 404 gives null instead of failing.
async function response(url, optional = false) {
  for (let attempt = 0; attempt < 3; attempt++) {
    let res;
    try {
      res = await fetch(url, {
        headers: { "user-agent": "argustask.com release builder", ...(new URL(url).origin === 'https://api.github.com' && process.env.GITHUB_TOKEN ? {authorization:`Bearer ${process.env.GITHUB_TOKEN}`} : {}) },
        signal: AbortSignal.timeout(120000),
      });
    } catch (error) {
      if (attempt === 2)
        throw Error(`Network error fetching ${url}`, { cause: error });
    }
    if (res?.ok) return res;
    if (res) {
      await res.body?.cancel();
      if (optional && res.status === 404) return null;
      if (attempt === 2 || (res.status !== 429 && res.status < 500))
        throw Error(`${res.status} fetching ${url}`);
    }
    await delay(500 * 2 ** attempt);
  }
}

// Null for a 404 when `optional`.
async function smallText(url, { limit = 2 * 1024 * 1024, optional = false } = {}) {
  const res = await response(url, optional);
  if (!res) return null;
  const parts = [];
  let length = 0;
  for await (const part of res.body) {
    length += part.length;
    if (length > limit) throw Error(`Metadata exceeds ${limit} bytes: ${url}`);
    parts.push(part);
  }
  return Buffer.concat(parts).toString("utf8");
}

// The app's own limit on a notes file (MAX_NOTES_FILE_BYTES in src-gpui/src/updater/notes.rs).
const notesFileLimit = 8 * 1024 * 1024;
const localePattern = /^[a-z]{2,3}-[A-Z]{2}$/;

async function artifact(url, path, expected) {
  try {
    const cached = await stat(path);
    if (cached.isFile() && cached.size <= transferLimit) {
      const hash = createHash("sha256");
      for await (const chunk of createReadStream(path)) hash.update(chunk);
      if (hash.digest("hex") === expected) return cached.size;
    }
  } catch (error) {
    if (error.code !== "ENOENT") throw error;
  }
  const res = await response(url);
  const hash = createHash("sha256");
  let size = 0;
  const temporary = `${path}.${randomUUID()}.part`;
  try {
    await pipeline(
      Readable.fromWeb(res.body),
      new Transform({
        transform(chunk, _, cb) {
          size += chunk.length;
          if (size > transferLimit)
            return cb(Error("Release file exceeds build transfer limit"));
          hash.update(chunk);
          cb(null, chunk);
        },
      }),
      createWriteStream(temporary, { flags: "wx" }),
    );
    if (hash.digest("hex") !== expected)
      throw Error(`Checksum mismatch: ${url}`);
    await rename(temporary, path);
    return size;
  } finally {
    await rm(temporary, { force: true });
  }
}

// Mirror a channel only if its signatures meet the client's policy.
function verify(root, version, path, signature, pqRequired) {
  execFileSync(
    process.execPath,
    [
      join(root, "scripts/release.mjs"),
      "check-signature",
      version,
      path,
      signature,
      ...(pqRequired ? [] : ["--pq-optional"]),
    ],
    { cwd: root, stdio: ["ignore", "pipe", "inherit"] },
  );
}

// Public figures of the repository for the home page: stars, forks, published
// releases and how often their executables were downloaded from GitHub.
export async function repositoryStats() {
  const [info, releases] = await Promise.all(
    ["", "/releases?per_page=100"].map(async (path) =>
      JSON.parse(await smallText("https://api.github.com/repos/Ray-lea/Argus" + path)),
    ),
  );
  const published = releases.filter((r) => !r.draft);
  const stats = {
    stars: info.stargazers_count,
    forks: info.forks_count,
    releases: published.filter((r) => !r.prerelease).length,
    downloads: published
      .flatMap((r) => r.assets)
      .filter((a) => a.name.endsWith(".exe"))
      .reduce((sum, a) => sum + a.download_count, 0),
    checked: new Date().toISOString(),
  };
  if (Object.values(stats).some((v) => v === undefined || Number.isNaN(v)))
    throw Error("Unexpected GitHub repository data");
  return stats;
}

export async function buildRelease(root, cache, downloads, feeds) {
  const { updater } = JSON.parse(await readFile(join(root, "resources/app.json"), "utf8"));
  const release = JSON.parse(
    await smallText(
      "https://api.github.com/repos/Ray-lea/Argus/releases/latest",
    ),
  );
  const tag = release.tag_name;
  const stableVersion = tag?.slice(1);
  if (
    !tag?.startsWith("v") ||
    !versionPattern.test(stableVersion) ||
    tag.includes("-") ||
    release.draft ||
    release.prerelease
  )
    throw Error("Invalid latest stable release");
  const manifests = Object.fromEntries(
    await Promise.all(
      ["latest", "beta"].map(async (channel) => [
        channel,
        JSON.parse(
          await smallText(`${repo}/releases/download/${tag}/${channel}.json`),
        ),
      ]),
    ),
  );
  if (manifests.latest.version !== stableVersion)
    throw Error("Stable release and manifest disagree");
  // The manifests 0.9.0 and later read, which list the notes by language
  // instead of carrying them; releases before 0.9.0 have none.
  const split = Object.fromEntries(
    await Promise.all(
      ["latest", "beta"].map(async (channel) => {
        const text = await smallText(`${repo}/releases/download/${tag}/${channel}-v2.json`, { optional: true });
        return [channel, text === null ? null : JSON.parse(text)];
      }),
    ),
  );
  const versions = new Map();
  for (const [channel, manifest] of Object.entries(manifests)) {
    const version = manifest.version;
    const hasArm64 = Boolean(
      manifest.platforms?.["windows-aarch64"] ||
        manifest.platforms?.["windows-aarch64-nsis"],
    );
    const names = filenames(version, hasArm64);
    const upstream = `${repo}/releases/download/v${version}`;
    const windowsX64 = ["windows-x86_64", "windows-x86_64-nsis"].map(
      (key) => manifest.platforms?.[key],
    );
    if (
      windowsX64.some(
        (p) => p?.url !== `${upstream}/${names.installer}` || !p.signature,
      )
    )
      throw Error(`Invalid x64 installer in ${channel} channel`);
    const windowsArm64 = hasArm64
      ? ["windows-aarch64", "windows-aarch64-nsis"].map(
          (key) => manifest.platforms?.[key],
        )
      : [];
    if (
      windowsArm64.some(
        (p) => p?.url !== `${upstream}/${names.installerArm64}` || !p.signature,
      )
    )
      throw Error(`Invalid arm64 installer in ${channel} channel`);
    const versionCache = join(cache, `v${version}`);
    const output = join(downloads, `v${version}`);
    await Promise.all([
      mkdir(versionCache, { recursive: true }),
      mkdir(output, { recursive: true }),
    ]);
    if (!versions.has(version)) {
      const sums = await smallText(`${upstream}/SHA256SUMS.txt`);
      const checksums = readChecksums(sums, Object.values(names));
      const files = Object.fromEntries(
        await Promise.all(
          Object.entries(names).map(async ([kind, name]) => {
            const path = join(versionCache, name);
            const sha256 = checksums.get(name);
            const size = await artifact(`${upstream}/${name}`, path, sha256);
            // Larger assets and older versions resolve to the original, versioned release.
            if (size <= assetLimit) await copyFile(path, join(output, name));
            return [
              kind,
              {
                name,
                size,
                sha256,
                url: `${downloadOrigin}/v${version}/${name}`,
                upstream: `${upstream}/${name}`,
              },
            ];
          }),
        ),
      );
      await writeFile(join(output, "SHA256SUMS.txt"), sums);
      versions.set(version, { version, files });
    }
    const sigPath = join(versionCache, `${channel}.sig`);
    // A file against one entry's signatures.
    const check = async (path, { signature, pqSignature }) => {
      if (pqSignature !== undefined && typeof pqSignature !== "string")
        throw Error(`Invalid post-quantum signature in ${channel} channel`);
      await writeFile(sigPath, signature);
      if (pqSignature === undefined) await rm(`${path}.pqsig`, { force: true });
      else await writeFile(`${path}.pqsig`, pqSignature);
      verify(root, version, path, sigPath, updater.pqRequired);
    };
    const distinct = (entries) => [
      ...new Map(entries.map((p) => [`${p.signature}\n${p.pqSignature}`, p])).values(),
    ];
    for (const p of distinct(windowsX64))
      await check(join(versionCache, names.installer), p);
    for (const p of distinct(windowsArm64))
      await check(join(versionCache, names.installerArm64), p);
    if (manifest.argus) {
      const { releaseNotes, signature, pqSignature } = manifest.argus;
      if (
        typeof releaseNotes !== "string" ||
        typeof signature !== "string" ||
        JSON.parse(releaseNotes).version !== version
      )
        throw Error("Invalid signed release notes");
      // Under the release workflow's name, which tells the check what the
      // post-quantum signature covers.
      const notesDir = join(versionCache, `${channel}-notes`);
      await mkdir(notesDir, { recursive: true });
      const notesPath = join(notesDir, "release-notes.json");
      await writeFile(notesPath, releaseNotes);
      await check(notesPath, { signature, pqSignature });
    }
    const v2 = split[channel];
    if (v2) {
      // Published with the manifest above: the same installers and signatures,
      // already checked, and the notes in files of their own, checked here.
      // Each written at its own moment, so pub_date may differ.
      const { notes, pub_date: _, ...rest } = v2;
      const { argus, pub_date: __, ...legacy } = manifest;
      if (JSON.stringify(rest) !== JSON.stringify(legacy))
        throw Error(`${channel}-v2.json does not match ${channel}.json`);
      if (!Array.isArray(notes) || !notes.length || notes.some((l) => !localePattern.test(l)) || new Set(notes).size !== notes.length)
        throw Error(`Invalid notes list in ${channel}-v2.json`);
      const notesDir = join(versionCache, `${channel}-notes-v2`);
      await mkdir(notesDir, { recursive: true });
      for (const locale of notes) {
        const name = `release-notes.${locale}.json`;
        const text = await smallText(`${upstream}/${name}`, { limit: notesFileLimit });
        const { releaseNotes, signature, pqSignature } = JSON.parse(text);
        if (typeof releaseNotes !== "string" || typeof signature !== "string")
          throw Error(`Invalid signed release notes: ${name}`);
        const payload = JSON.parse(releaseNotes);
        if (payload.version !== version || payload.locale !== locale)
          throw Error(`Release notes for another version or language: ${name}`);
        const notesPath = join(notesDir, name);
        await writeFile(notesPath, releaseNotes);
        await check(notesPath, { signature, pqSignature });
        // Served as it came, beside the installers.
        await writeFile(join(output, name), text);
      }
    }
    const builtFiles = versions.get(version).files;
    for (const p of windowsX64) p.url = builtFiles.installer.url;
    for (const p of windowsArm64) p.url = builtFiles.installerArm64.url;
    await writeFile(
      join(feeds, `${channel}.json`),
      JSON.stringify(manifest) + "\n",
    );
    if (v2)
      await writeFile(
        join(feeds, `${channel}-v2.json`),
        JSON.stringify({ ...manifest, pub_date: v2.pub_date, argus: undefined, notes: v2.notes }) + "\n",
      );
  }
  return {
    ...versions.get(stableVersion),
    tag,
    published: release.published_at,
    beta: manifests.beta.version,
    downloads: [...versions.values()],
  };
}
