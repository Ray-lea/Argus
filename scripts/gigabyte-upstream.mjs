// Compare a local LibreHardwareMonitor checkout with the embedded board list.
// Read both files from the same commit, including on a dirty checkout.
import { execFileSync } from "node:child_process";
import { readFileSync, writeFileSync } from "node:fs";
import { resolve } from "node:path";
import { parseArgs } from "node:util";
import { t } from "./lib/console-language.mjs";
import { boardGroups, differences } from "./lib/gigabyte-upstream.mjs";

try {
  const { positionals, values } = parseArgs({ allowPositionals: true, options: { output: { type: "string" } } });
  if (positionals.length !== 1) throw new Error("node scripts/gigabyte-upstream.mjs <LibreHardwareMonitor> [--output <file>]");
  const git = (...args) => execFileSync("git", ["-C", positionals[0], ...args], { encoding: "utf8", maxBuffer: 4 * 1024 * 1024 });
  const commit = git("rev-parse", "--verify", "HEAD^{commit}").trim();
  const read = (file) => git("show", commit + ":LibreHardwareMonitorLib/Hardware/Motherboard/" + file);
  const groups = boardGroups(read("Identification.cs"), read("SuperIOHardware.cs"));
  const local = resolve(import.meta.dirname, "../crates/argus-service/vendor/cpu-layouts/gigabyte-ite.json");
  const changes = differences(JSON.parse(readFileSync(local, "utf8")), groups);
  const count = groups.reduce((n, group) => n + group.models.length, 0);
  console.log("LibreHardwareMonitor " + commit);
  console.log(t("匹配的主板型号", "Matching models"), count, t("差异", "Differences"), changes.length);
  for (const [model, previous, current] of changes) console.log(model + "\t" + previous + " -> " + current);
  if (values.output) writeFileSync(values.output, JSON.stringify(groups, null, 2) + "\n", { flag: "wx" });
} catch (error) {
  console.error(error.message);
  process.exitCode = 1;
}
