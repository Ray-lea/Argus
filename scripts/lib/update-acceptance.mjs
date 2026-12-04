// What scripts/update-acceptance.mjs decides: which published builds must
// accept a new release, and what their check reported. Pure, for its tests.

/** The command line flag of the check (src-gpui/src/update_check.rs). */
export const FLAG = "--argus-verify-update";

/**
 * The builds the update channels offer now, by their manifests (latest.json,
 * beta.json): each version once, leaving out the one being released.
 */
export function publishedVersions(manifests, releasing) {
  const versions = [];
  for (const manifest of manifests) {
    const version = typeof manifest?.version === "string" ? manifest.version.replace(/^v/, "") : null;
    if (version && version !== releasing && !versions.includes(version)) versions.push(version);
  }
  return versions;
}

/** The portable executable a release publishes for an architecture (x64, arm64). */
export const portableName = (version, arch) => `Argus_${version}_${arch}.exe`;

/** The last release without the check. Its prereleases come before it and lack it too. */
export const LAST_WITHOUT_CHECK = "0.7.0";

/**
 * Whether a published build has the check; builds before it would start the
 * app instead. Told by the version, not by looking for the flag in the
 * program: the compiler turns the comparison with it into immediate values,
 * so its text is not there. A version that cannot be read counts as having
 * the check, so it fails loudly instead of being skipped.
 */
export function hasCheck(version) {
  const core = (text) => /^(\d+)\.(\d+)\.(\d+)/.exec(text)?.slice(1, 4).map(Number);
  const [have, last] = [core(version), core(LAST_WITHOUT_CHECK)];
  if (!have) return true;
  for (let i = 0; i < 3; i++) if (have[i] !== last[i]) return have[i] > last[i];
  return false;
}

/** The expected SHA-256 of a file in a release's SHA256SUMS.txt. */
export function checksumOf(sums, name) {
  for (const line of sums.split(/\r?\n/)) {
    const match = /^([a-f0-9]{64}) [ *](.+)$/i.exec(line.trim());
    if (match && match[2] === name) return match[1].toLowerCase();
  }
  return null;
}

/** The check's JSON report (its last line of output), or an error saying why there is none. */
export function readReport(stdout) {
  const last = stdout.trim().split(/\r?\n/).pop() ?? "";
  try {
    const report = JSON.parse(last);
    if (typeof report.passed === "boolean") return report;
  } catch {}
  return { passed: false, error: `no report in the output: ${JSON.stringify(stdout.slice(-200))}` };
}
