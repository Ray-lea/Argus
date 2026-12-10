import { execFileSync } from "node:child_process";
import { readdir, readFile } from "node:fs/promises";
import { join } from "node:path";
import {
  readReleaseNotesFromRepo,
  renderScoopManifest,
  renderWingetManifests,
} from "../../scripts/lib/packages.mjs";
import { filenames, origin, repo } from "./release.mjs";
import { put } from "./paths.mjs";

// Keep installer mirrors and update feeds independent of the presentation layer.
export async function writeDistribution(root, dir, release) {
  const { tag, version, files } = release;
  const protect =
    "  Strict-Transport-Security: max-age=31536000; includeSubDomains\n  X-Content-Type-Options: nosniff\n  Referrer-Policy: strict-origin-when-cross-origin\n";
  await put(
    dir.updates,
    "_headers",
    `/*\n${protect}  Cache-Control: public, max-age=120, must-revalidate\n`,
  );
  await put(
    dir.downloads,
    "_headers",
    `/*\n${protect}  Cache-Control: public, max-age=31536000, immutable\n  Content-Disposition: attachment\n`,
  );
  const redirects = ["/ https://argustask.com/download/ 302"];
  const tags = execFileSync("git", ["tag", "--list", "v*"], {
    cwd: root,
    encoding: "utf8",
  })
    .trim()
    .split(/\r?\n/);
  for (const releaseTag of new Set([...tags, tag, "v" + release.beta])) {
    let names;
    try {
      names = filenames(releaseTag.slice(1), true);
    } catch {
      continue;
    }
    const actual = await readdir(join(dir.downloads, releaseTag)).catch(
      (error) => {
        if (error.code === "ENOENT") return [];
        throw error;
      },
    );
    for (const name of [...Object.values(names), "SHA256SUMS.txt"])
      if (!actual.includes(name)) {
        redirects.push(
          `/${releaseTag}/${name} ${repo}/releases/download/${releaseTag}/${name} 302`,
        );
      }
  }
  if (redirects.length > 2000)
    throw Error(
      "Static redirect limit reached; preserve versioned paths before deploying",
    );
  await put(dir.downloads, "_redirects", redirects.join("\n") + "\n");
  await put(
    dir.www,
    "index.html",
    '<!doctype html><title>Argus</title><a href="https://argustask.com/">Argus</a>',
  );
  await put(dir.www, "_redirects", "/* https://argustask.com/:splat 301\n");

  // Generate submission drafts outside the hosted assets using the shared
  // manifest renderer. Package managers use immutable upstream URLs.
  const metadata = JSON.parse(
    await readFile(join(root, "resources/app.json"), "utf8"),
  );
  const { notes, date } = readReleaseNotesFromRepo(root, version);
  const releaseDate =
    typeof release.published === "string" ? release.published.slice(0, 10) : date;
  const wingetFiles = renderWingetManifests({
    version,
    releaseDate,
    metadata,
    installers: {
      x64: { url: files.installer.upstream, sha256: files.installer.sha256 },
      ...(files.installerArm64
        ? {
            arm64: {
              url: files.installerArm64.upstream,
              sha256: files.installerArm64.sha256,
            },
          }
        : {}),
    },
    releaseNotes: notes,
    requireArm64: false,
    repo,
  });
  for (const [relPath, content] of Object.entries(wingetFiles)) {
    await put(dir.packages, `winget/${relPath}`, content);
  }
  await put(
    dir.packages,
    "scoop/argus.json",
    renderScoopManifest({
      version,
      portable: {
        x64: { url: files.portable.upstream, sha256: files.portable.sha256 },
        ...(files.portableArm64
          ? {
              arm64: {
                url: files.portableArm64.upstream,
                sha256: files.portableArm64.sha256,
              },
            }
          : {}),
      },
      requireArm64: false,
      repo,
      homepage: origin,
    }),
  );
}
