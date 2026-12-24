// Compares the AMD SMU power table layouts of the upstream projects, at the head
// of their default branches, with crates/argus-service/vendor/cpu-layouts. Run by
// hand before a release, so that a candidate is in place before a user reports
// the table: docs/development/hardware-support.md#核对上游布局.
//
//   node scripts/smu-upstream.mjs          list what differs
//   node scripts/smu-upstream.mjs --all    also list the accepted differences and why
//   node scripts/smu-upstream.mjs --json   the same data, in the form scripts/smu-upstream.json keeps
//
// Reports only: no layout is rewritten. Exits with 1 when a source cannot be
// fetched or parsed, whatever the others gave; differences alone exit with 0.
import { readFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { parseArgs } from "node:util";
import { t } from "./lib/console-language.mjs";
import { differences, reportLines, SOURCES, sortKnown } from "./lib/smu-upstream.mjs";

const root = resolve(import.meta.dirname, "..");
const layoutsDir = join(root, "crates/argus-service/vendor/cpu-layouts");
const readJson = (path) => JSON.parse(readFileSync(path, "utf8"));

// A generic client name and no token: nothing in a request tells who asks.
async function fetchText(url) {
  const response = await fetch(url, { headers: { "user-agent": "node" }, signal: AbortSignal.timeout(30_000) });
  if (!response.ok) throw new Error(`HTTP ${response.status} ${url}`);
  return response.text();
}

async function load({ name, repo, path, parse }) {
  try {
    // What `git ls-remote` reads: the API's anonymous quota is shared by a whole address and often spent.
    const commit = /([0-9a-f]{40}) HEAD\0/.exec(await fetchText(`https://github.com/${repo}/info/refs?service=git-upload-pack`))?.[1];
    if (!commit) throw new Error(t("GitHub 未返回提交号", "GitHub returned no commit id"));
    return { name, repo, path, commit, tables: parse(await fetchText(`https://raw.githubusercontent.com/${repo}/${commit}/${path}`)) };
  } catch (error) {
    throw new Error(`${name} (${repo}/${path}): ${error.message}${error.cause ? ` (${error.cause.message})` : ""}`);
  }
}

let options;
try {
  options = parseArgs({ options: { all: { type: "boolean" }, json: { type: "boolean" } } }).values;
} catch (error) {
  console.error(error.message);
  console.error("usage: node scripts/smu-upstream.mjs [--all] [--json]");
  process.exit(2);
}

const loaded = await Promise.allSettled(SOURCES.map(load));
const failed = loaded.filter((result) => result.status === "rejected");
if (failed.length) {
  for (const { reason } of failed) console.error(reason.message);
  console.error(t("比较未完成，不能据此判断有无差异。", "The comparison did not run: this says nothing about differences."));
  process.exitCode = 1;
} else {
  const sources = loaded.map((result) => result.value);
  const local = { layouts: readJson(join(layoutsDir, "amd-smu.json")), candidates: readJson(join(layoutsDir, "amd-smu-candidates.json")) };
  const result = sortKnown(differences(local, Object.fromEntries(sources.map(({ name, tables }) => [name, tables]))), readJson(join(root, "scripts/smu-upstream.json")));
  if (options.json) {
    console.log(JSON.stringify({ commits: Object.fromEntries(sources.map(({ name, commit }) => [name, commit])), ...result }, null, 2));
  } else {
    // The commits the local data was taken from, as manifest.json pins them.
    const pinned = readJson(join(layoutsDir, "manifest.json")).sources;
    for (const { name, repo, path, commit, tables } of sources) {
      const pins = pinned.flatMap((url) => (url.startsWith(`https://github.com/${repo}/blob/`) && url.endsWith(`/${path}`) ? [url.split("/")[6].slice(0, 12)] : []));
      const basis = pins.length ? t(`，本地数据取自 ${pins.join("、")}`, `, local data from ${pins.join(", ")}`) : "";
      console.log(t(`${name} ${commit}：${tables.size} 个版本`, `${name} ${commit}: ${tables.size} versions`) + basis);
    }
    console.log(`\n${reportLines(result, options.all).join("\n")}`);
  }
}
