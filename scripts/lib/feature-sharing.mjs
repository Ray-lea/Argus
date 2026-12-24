// Whether building one package resolves its dependencies to the features the
// whole workspace gives them (scripts/feature-sharing.mjs). Cargo unifies
// features over the packages a command selects: a dependency that only another
// member asks more of is compiled twice, with everything that uses it.
import { execFile } from "node:child_process";
import { promisify } from "node:util";

const run = promisify(execFile);

/** The packages that are built and tested on their own, and so held to the workspace's features. */
export const SELECTIONS = ["argus"];

/** The feature sets each package is built with, from `cargo tree --prefix none -f "{p}|{f}"`. */
export function featureSets(tree) {
  const packages = new Map();
  for (const line of tree.split(/\r?\n/)) {
    // "(*)" marks a subtree that was already printed.
    const text = line.replace(/ \(\*\)$/, "").trim();
    const bar = text.lastIndexOf("|");
    if (bar < 0) continue;
    const name = text.slice(0, bar).replace(/ \(proc-macro\)$/, "");
    if (!packages.has(name)) packages.set(name, new Set());
    packages.get(name).add(text.slice(bar + 1));
  }
  return packages;
}

/**
 * The packages `selection` builds with features no build of the workspace has,
 * and what each lacks compared with the closest set there.
 */
export function differences(workspace, selection) {
  const found = [];
  for (const [name, sets] of selection) {
    const shared = workspace.get(name) ?? new Set();
    for (const set of sets) {
      if (shared.has(set)) continue;
      const own = new Set(set.split(",").filter(Boolean));
      const gaps = [...shared].map((other) => {
        const features = other.split(",").filter(Boolean);
        return { missing: features.filter((f) => !own.has(f)), extra: [...own].filter((f) => !features.includes(f)) };
      });
      gaps.sort((a, b) => a.missing.length + a.extra.length - b.missing.length - b.extra.length);
      found.push({ name, ...(gaps[0] ?? { missing: [], extra: [...own] }) });
    }
  }
  return found.sort((a, b) => a.name.localeCompare(b.name));
}

async function tree(root, args) {
  const { stdout } = await run("cargo", ["tree", "--locked", "--offline", ...args, "-e", "normal,build,dev", "--prefix", "none", "-f", "{p}|{f}"], {
    cwd: root, encoding: "utf8", maxBuffer: 64 * 1024 * 1024, windowsHide: true,
  });
  return featureSets(stdout);
}

/** What each package in SELECTIONS does not share with a build of the workspace. */
export async function repositoryDifferences(root) {
  const [workspace, ...selections] = await Promise.all([tree(root, ["--workspace"]), ...SELECTIONS.map((name) => tree(root, ["-p", name]))]);
  return SELECTIONS.map((name, i) => ({ name, found: differences(workspace, selections[i]) }));
}
