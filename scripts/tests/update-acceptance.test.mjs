import assert from "node:assert/strict";
import test from "node:test";
import { checksumOf, hasCheck, portableName, publishedVersions, readPublishedChannels, readReport } from "../lib/update-acceptance.mjs";

test("each build the channels offer is checked once, never the release itself", () => {
  const stable = { version: "1.2.0" };
  assert.deepEqual(publishedVersions([stable, { version: "v1.3.0-beta.1" }], "1.3.0"), ["1.2.0", "1.3.0-beta.1"]);
  // Both channels on the stable release.
  assert.deepEqual(publishedVersions([stable, stable], "1.3.0"), ["1.2.0"]);
  // A rerun after the release went out does not check it against itself.
  assert.deepEqual(publishedVersions([{ version: "1.3.0" }], "1.3.0"), []);
  for (const invalid of [null, {}, { version: 5 }, { version: "" }, { version: "0.7.0?" }]) {
    assert.throws(() => publishedVersions([stable, invalid], "1.3.0"));
  }
});

test("builds without the check are told apart by version, without running them", () => {
  for (const version of ["0.7.0", "0.7.0-beta.3", "0.6.1", "0.1.0"]) assert(!hasCheck(version), version);
  for (const version of ["0.7.1", "0.7.1-beta.1", "0.8.0-rc.1", "1.0.0", "0.10.0"]) assert(hasCheck(version), version);
  // An unreadable version is run, so a broken channel fails instead of passing unchecked.
  assert(hasCheck("latest"));
  assert.equal(portableName("1.2.0", "arm64"), "Argus_1.2.0_arm64.exe");
});

test("both channels require a complete version, including valid prerelease and build identifiers", () => {
  const stable = { version: "0.7.0" };
  for (const version of ["1.0", "01.2.3", "1.02.3", "1.2.03", "1.2.3-01", "1.2.3-rc..1", "1.2.3+", "1.2.3+sha/abc"]) {
    assert.throws(() => publishedVersions([{ version }, stable], "1.3.0"), /latest\.json/);
    assert.throws(() => publishedVersions([stable, { version }], "1.3.0"), /beta\.json/);
  }
  assert.deepEqual(publishedVersions([stable, { version: "v1.2.3-rc.1+build.01" }], "1.3.0"), ["0.7.0", "1.2.3-rc.1+build.01"]);
});

const releases = "https://github.com/example/argus/releases";
const list = "https://api.github.com/repos/example/argus/releases";
const missing = () => new Response(null, { status: 404 });
const stable = () => Response.json({ version: "0.7.0" });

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
      await assert.rejects(readPublishedChannels(releases, list, request),
        error => error.message.includes(name) && error.message.includes(reason));
    }
  }
});

test("two missing manifests require a successful list of releases with no published stable build", async () => {
  const read = response => readPublishedChannels(releases, list, url => url.startsWith(list) ? response() : missing());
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
  await assert.rejects(readPublishedChannels(releases, null, missing));
});

test("a stable build on a later release-list page still requires both manifests", async () => {
  const pages = [];
  const read = readPublishedChannels(releases, list, url => {
    if (!url.startsWith(list)) return missing();
    pages.push(new URL(url).searchParams.get("page"));
    if (pages.length === 1) return Response.json([{ prerelease: true }], { headers: { Link: `<${list}?page=2>; rel="next"` } });
    return Response.json([{ draft: false, prerelease: false }]);
  });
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
