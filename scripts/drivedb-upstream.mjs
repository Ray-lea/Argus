// Compares smartmontools' drive database, at the head of its default branch, with
// the USB bridges in crates/argus-core/src/hardware/disk_details/usb_bridge.rs and
// with the state that the ATA models were last reviewed against. Run by hand
// before a release, or to look up a drive from a hardware support report:
// docs/development/hardware-support.md#核对-smartmontools-数据库.
//
//   node scripts/drivedb-upstream.mjs                             list what differs
//   node scripts/drivedb-upstream.mjs --all                       also list the accepted differences and why
//   node scripts/drivedb-upstream.mjs --model <m> --firmware <f>  what upstream knows of one drive
//
// Reports only. Once the families listed are dealt with, put the commit it names
// into scripts/drivedb-upstream.json. Exits with 1 when the database cannot be
// fetched or parsed; differences alone exit with 0.
import { readFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { parseArgs } from "node:util";
import { t } from "./lib/console-language.mjs";
import { bridgeDifferences, changes, localBridges, lookup, lookupLines, parseDrivedb, reportLines, SOURCE } from "./lib/drivedb-upstream.mjs";

const root = resolve(import.meta.dirname, "..");
const read = (path) => readFileSync(join(root, path), "utf8");

// A generic client name and no token: nothing in a request tells who asks.
async function fetchText(url) {
  const response = await fetch(url, { headers: { "user-agent": "node" }, signal: AbortSignal.timeout(30_000) });
  if (!response.ok) throw new Error(`HTTP ${response.status} ${url}`);
  return response.text();
}

const database = async (commit) => parseDrivedb(await fetchText(`https://raw.githubusercontent.com/${SOURCE.repo}/${commit}/${SOURCE.path}`));

let options;
try {
  options = parseArgs({ options: { all: { type: "boolean" }, model: { type: "string" }, firmware: { type: "string" } } }).values;
} catch (error) {
  console.error(error.message);
  console.error("usage: node scripts/drivedb-upstream.mjs [--all] | --model <model> [--firmware <firmware>]");
  process.exit(2);
}

try {
  // What `git ls-remote` reads: the API's anonymous quota is shared by a whole address and often spent.
  const head = /([0-9a-f]{40}) HEAD\0/.exec(await fetchText(`https://github.com/${SOURCE.repo}/info/refs?service=git-upload-pack`))?.[1];
  if (!head) throw new Error(t("GitHub 未返回提交号", "GitHub returned no commit id"));
  const reviewed = JSON.parse(read("scripts/drivedb-upstream.json"));
  const now = await database(head);
  console.log(`${SOURCE.repo} ${head}${t("：", ": ")}${t(`${now.version} 版，${now.entries.length} 个条目`, `version ${now.version}, ${now.entries.length} entries`)}\n`);
  if (options.model) {
    console.log(lookupLines(lookup(now, options.model.trim(), options.firmware?.trim()), `https://github.com/${SOURCE.repo}/blob/${head}/${SOURCE.path}`).join("\n"));
  } else {
    const bridges = bridgeDifferences(now.entries, localBridges(read("crates/argus-core/src/hardware/disk_details/usb_bridge.rs")), reviewed.bridges);
    const drives = head === reviewed.commit ? [] : changes((await database(reviewed.commit)).entries, now.entries);
    console.log(reportLines({ bridges, drives, reviewed }, options.all).join("\n"));
  }
} catch (error) {
  console.error(`${error.message}${error.cause ? ` (${error.cause.message})` : ""}`);
  console.error(t("比较未完成，不能据此判断有无差异。", "The comparison did not run: this says nothing about differences."));
  process.exitCode = 1;
}
