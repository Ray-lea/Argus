import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { existsSync, mkdtempSync, readdirSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import {
  checksumOf,
  fetchPublished,
  installerEntry,
  portableName,
  publishedVersions,
  readPublishedChannels,
  readReport,
  readsSplitNotes,
} from "../lib/update-acceptance.mjs";
import { pqFixture, pqSign } from "./pq-test-key.mjs";
import { releaseFixture } from "./release-fixture.mjs";

test("each build the channels offer is checked once, never the release itself", () => {
  const stable = { version: "1.2.0" };
  assert.deepEqual(publishedVersions([stable, { version: "v1.3.0-beta.1" }], "1.3.0"), ["1.2.0", "1.3.0-beta.1"]);
  // Both channels on the stable release.
  assert.deepEqual(publishedVersions([stable, stable], "1.3.0"), ["1.2.0"]);
  // A rerun after the release went out does not check it against itself.
  assert.deepEqual(publishedVersions([{ version: "1.3.0" }], "1.3.0"), []);
  for (const invalid of [null, {}, { version: 5 }, { version: "" }, { version: "0.8.0?" }]) {
    assert.throws(() => publishedVersions([stable, invalid], "1.3.0"));
  }
});

test("neither channel may launch a build without the update verification command", () => {
  const stable = { version: "v0.8.0" };
  for (const version of ["0.6.0", "0.7.0", "v0.7.0-beta.2", "0.7.0+12.gabc"]) {
    assert.throws(() => publishedVersions([{ version }, stable], "1.0.0"), /latest\.json.*0\.8\.0/);
    assert.throws(() => publishedVersions([stable, { version }], "1.0.0"), /beta\.json.*0\.8\.0/);
  }
  assert.deepEqual(publishedVersions([stable, { version: "0.10.0" }], "1.0.0"), ["0.8.0", "0.10.0"]);
});

test("builds that read the notes by language are told apart by version", () => {
  for (const version of ["0.8.0", "0.8.0-beta.2", "0.8.0+12.gabc"]) assert(!readsSplitNotes(version), version);
  for (const version of ["0.9.0", "0.9.0-beta.1", "0.8.1", "1.0.0", "0.10.0"]) assert(readsSplitNotes(version), version);
  // An unreadable version is asked for more, so a broken channel fails instead of passing unchecked.
  assert(readsSplitNotes("latest"));
});

test("a portable executable is named by version and architecture", () => {
  assert.equal(portableName("1.2.0", "arm64"), "Argus_1.2.0_arm64.exe");
});

test("both channels require a complete version, including valid prerelease and build identifiers", () => {
  const stable = { version: "0.8.0" };
  for (const version of ["1.0", "01.2.3", "1.02.3", "1.2.03", "1.2.3-01", "1.2.3-rc..1", "1.2.3+", "1.2.3+sha/abc"]) {
    assert.throws(() => publishedVersions([{ version }, stable], "1.3.0"), /latest\.json/);
    assert.throws(() => publishedVersions([stable, { version }], "1.3.0"), /beta\.json/);
  }
  assert.deepEqual(publishedVersions([stable, { version: "v1.2.3-rc.1+build.01" }], "1.3.0"), ["0.8.0", "1.2.3-rc.1+build.01"]);
});

const releases = "https://github.com/example/argus/releases";
const list = "https://api.github.com/repos/example/argus/releases";
const missing = () => new Response(null, { status: 404 });
const stable = () => Response.json({ version: "0.8.0" });
// A 404 is read again after a pause; these tests do not wait.
const quick = { pause: async () => {} };

test("channel read errors identify the failed feed even when the other feed is valid", async () => {
  const failures = [
    [() => new Response(null, { status: 503 }), "503"],
    [() => new Response("{"), "JSON"],
    [() => { throw Error("offline"); }, "offline"],
    [missing, "404"],
  ];
  for (const name of ["latest.json", "beta.json"]) {
    for (const [failure, reason] of failures) {
      const request = url => url.endsWith(name) ? failure() : stable();
      await assert.rejects(readPublishedChannels(releases, list, request, quick),
        error => error.message.includes(name) && error.message.includes(reason));
    }
  }
});

test("a manifest missing for a moment, as while beta.json is replaced, is read again", async () => {
  const pauses = [];
  const options = { pause: async ms => pauses.push(ms) };
  let reads = 0;
  // beta.json is back on the third read.
  const back = url => (url.endsWith("beta.json") && ++reads < 3 ? missing() : stable());
  assert.deepEqual(await readPublishedChannels(releases, null, back, options), [{ version: "0.8.0" }, { version: "0.8.0" }]);
  assert.equal(reads, 3);
  assert.deepEqual(pauses, [2000, 2000]);
  // Three 404s in a row: the manifest is missing.
  reads = 0;
  const gone = url => (url.endsWith("beta.json") ? (reads++, missing()) : stable());
  await assert.rejects(readPublishedChannels(releases, null, gone, options), /beta\.json/);
  assert.equal(reads, 3);
});

test("two missing manifests require a successful list of releases with no published stable build", async () => {
  const read = response => readPublishedChannels(releases, list, url => url.startsWith(list) ? response() : missing(), quick);
  assert.deepEqual(await read(() => Response.json([])), []);
  assert.deepEqual(await read(() => Response.json([{ draft: true }, { prerelease: true }])), []);
  for (const response of [
    () => Response.json([{ draft: false, prerelease: false }]),
    () => Response.json({}),
    () => Response.json([{}]),
    () => new Response("{"),
    () => new Response(null, { status: 503 }),
    missing,
  ]) {
    await assert.rejects(read(response), error => error.message.includes("latest.json") && error.message.includes("beta.json"));
  }
  await assert.rejects(readPublishedChannels(releases, null, missing, quick));
});

test("a stable build on a later release-list page still requires both manifests", async () => {
  const pages = [];
  const read = readPublishedChannels(releases, list, url => {
    if (!url.startsWith(list)) return missing();
    pages.push(new URL(url).searchParams.get("page"));
    if (pages.length === 1) return Response.json([{ prerelease: true }], { headers: { Link: `<${list}?page=2>; rel="next"` } });
    return Response.json([{ draft: false, prerelease: false }]);
  }, quick);
  await assert.rejects(read, /404/);
  assert.deepEqual(pages, ["1", "2"]);
});

test("downloads are held to the release's checksums", () => {
  const sums = `${"a".repeat(64)}  Argus_1.2.0_x64.exe\n${"B".repeat(64)} *Argus_1.2.0_arm64.exe\n`;
  assert.equal(checksumOf(sums, "Argus_1.2.0_x64.exe"), "a".repeat(64));
  assert.equal(checksumOf(sums, "Argus_1.2.0_arm64.exe"), "b".repeat(64));
  assert.equal(checksumOf(sums, "Argus_1.2.0_x64-setup.exe"), null);
});

test("only a report that says so counts as passing", () => {
  assert.deepEqual(readReport('{"passed":true,"checked":["windows-x86_64"]}\n'), { passed: true, checked: ["windows-x86_64"] });
  assert.equal(readReport('log line\n{"passed":false,"error":"x"}').error, "x");
  for (const output of ["", "Argus started", '{"ok":true}']) assert.equal(readReport(output).passed, false);
});

// A program for a PE machine (x64 0x8664, ARM64 0xaa64), and an installer
// that holds it after a header, as the fake 7-Zip below reads it.
const program = (machine, text) => {
  const pe = Buffer.alloc(0x100);
  pe.writeUInt16LE(0x5a4d, 0);
  pe.writeUInt32LE(0x80, 0x3c);
  pe.writeUInt32LE(0x4550, 0x80);
  pe.writeUInt16LE(machine, 0x84);
  return Buffer.concat([pe, Buffer.from(text)]);
};
const HEADER = Buffer.from("installer fixture\n");
const installer = (inside) => Buffer.concat([HEADER, inside]);
const sums = (files) => Object.entries(files).map(([name, data]) => `${createHash("sha256").update(data).digest("hex")}  ${name}\n`).join("");

async function publication(t, { pq = false } = {}) {
  const f = await releaseFixture(t);
  await f.configure(pq ? { pqPubkeys: [pqFixture.publicKey] } : {});
  const folder = mkdtempSync(join(tmpdir(), "argus-acceptance-test-"));
  t.after(() => rmSync(folder, { recursive: true, force: true }));
  const genuine = program(0x8664, "the published 1.2.3");
  const files = { "Argus_1.2.3_x64.exe": genuine, "Argus_1.2.3_x64-setup.exe": installer(genuine) };
  files["SHA256SUMS.txt"] = Buffer.from(sums(files));
  const entry = { signature: f.minisign(files["Argus_1.2.3_x64-setup.exe"], "1.2.3"), url: "https://example.com/Argus_1.2.3_x64-setup.exe" };
  if (pq) entry.pqSignature = pqSign("windows-x86_64-installer", "1.2.3", files["Argus_1.2.3_x64-setup.exe"]);
  const manifests = [{ version: "1.2.3", platforms: { "windows-x86_64": entry } }];
  const downloads = [];
  const options = {
    manifests,
    folder,
    download: async (name) => {
      downloads.push(name);
      if (!files[name]) throw Error(`404 ${name}`);
      return files[name];
    },
    checkSignature: (version, setup) => f.run("check-signature", version, setup, `${setup}.sig`, "--pq-optional"),
    extract: (setup, limit) => {
      const inside = readFileSync(setup).subarray(HEADER.length);
      if (inside.length > limit) throw Error("larger than the portable program");
      return inside;
    },
  };
  const ran = () => readdirSync(folder).includes("Argus_1.2.3_x64.exe");
  return { f, files, entry, manifests, options, genuine, downloads, ran, folder };
}

test("a published portable build runs only as the program its signed installer holds", async (t) => {
  const p = await publication(t);
  const exe = await fetchPublished("1.2.3", "x64", p.options);
  assert.equal(exe, join(p.folder, "Argus_1.2.3_x64.exe"));
  assert.deepEqual(readFileSync(exe), p.genuine);
  assert.deepEqual(p.downloads.sort(), ["Argus_1.2.3_x64-setup.exe", "Argus_1.2.3_x64.exe", "SHA256SUMS.txt"]);
});

test("a portable build replaced together with SHA256SUMS.txt is refused before it runs", async (t) => {
  const p = await publication(t);
  // Whoever can replace release files can replace the checksums beside them,
  // but cannot sign an installer. Of the same size, so the bytes are compared.
  p.files["Argus_1.2.3_x64.exe"] = program(0x8664, "the replaced 1.2.3!");
  p.files["SHA256SUMS.txt"] = Buffer.from(sums({ "Argus_1.2.3_x64.exe": p.files["Argus_1.2.3_x64.exe"], "Argus_1.2.3_x64-setup.exe": p.files["Argus_1.2.3_x64-setup.exe"] }));
  const extract = p.options.extract;
  let compared = 0;
  p.options.extract = (...args) => (compared++, extract(...args));
  // The checksums and the installer's signature pass; the program inside differs.
  await assert.rejects(fetchPublished("1.2.3", "x64", p.options), (error) => !/check-signature/.test(error.message));
  assert.equal(compared, 1);
  assert(!p.ran());
  p.options.extract = extract;
  // So is an installer that holds the replacement but not a signature for it.
  p.files["Argus_1.2.3_x64-setup.exe"] = installer(p.files["Argus_1.2.3_x64.exe"]);
  await assert.rejects(fetchPublished("1.2.3", "x64", p.options), /check-signature/);
  assert(!p.ran());
});

test("the installer's signature must be for the published version and the program for the architecture", async (t) => {
  const p = await publication(t);
  // An older installer, signed for its own version, served as this one.
  p.entry.signature = p.f.minisign(p.files["Argus_1.2.3_x64-setup.exe"], "1.2.2");
  await assert.rejects(fetchPublished("1.2.3", "x64", p.options), /check-signature/);
  assert(!p.ran());
  // A genuine ARM64 build where the x64 one belongs.
  const arm64 = program(0xaa64, "the published 1.2.3 for ARM64");
  p.files["Argus_1.2.3_x64.exe"] = arm64;
  p.files["Argus_1.2.3_x64-setup.exe"] = installer(arm64);
  p.files["SHA256SUMS.txt"] = Buffer.from(sums({ "Argus_1.2.3_x64.exe": arm64 }));
  p.entry.signature = p.f.minisign(p.files["Argus_1.2.3_x64-setup.exe"], "1.2.3");
  await assert.rejects(fetchPublished("1.2.3", "x64", p.options), /PE machine/);
  assert(!p.ran());
  // No channel offers a signature for it.
  p.manifests[0].version = "1.2.4";
  await assert.rejects(fetchPublished("1.2.3", "x64", p.options), /1\.2\.3/);
  assert(!p.ran());
});

test("a published installer's post-quantum signature is checked when the channel carries one", async (t) => {
  const p = await publication(t, { pq: true });
  assert(existsSync(await fetchPublished("1.2.3", "x64", p.options)));
  rmSync(join(p.folder, "Argus_1.2.3_x64.exe"));
  p.entry.pqSignature = pqSign("windows-aarch64-installer", "1.2.3", p.files["Argus_1.2.3_x64-setup.exe"]);
  await assert.rejects(fetchPublished("1.2.3", "x64", p.options), /check-signature/);
  assert(!p.ran());
});

test("the installer signature comes from the platform entry the updater reads first", () => {
  // src-gpui/src/platform/windows.rs: the plain key, then the -nsis one.
  const platforms = { "windows-x86_64-nsis": { signature: "x64 nsis" }, "windows-x86_64": { signature: "x64" }, "windows-aarch64-nsis": { signature: "arm64 nsis" } };
  const manifests = [{ version: "1.2.3", platforms }];
  assert.equal(installerEntry(manifests, "1.2.3", "x64").signature, "x64");
  assert.equal(installerEntry(manifests, "1.2.3", "arm64").signature, "arm64 nsis");
});
