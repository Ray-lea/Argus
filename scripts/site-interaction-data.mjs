// Write the website's latency data from exported cohorts, one per machine:
//   node scripts/site-interaction-data.mjs idle=<label> busy=<label>
// Each label is a folder under target/interaction-validation that
// scripts/export-vm-bench.mjs has already exported.
import assert from "node:assert/strict";
import { readFileSync, readdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { t } from "./lib/console-language.mjs";
import { medians, siteDataset, siteInteraction } from "./lib/site-interaction.mjs";

const pairs = process.argv.slice(2).map(arg => /^([a-z]+)=([a-z0-9-]{1,80})$/.exec(arg));
if (!pairs.length || pairs.some(p => !p)) {
  console.error(t("用法：node scripts/site-interaction-data.mjs idle=<标签> busy=<标签>", "Usage: node scripts/site-interaction-data.mjs idle=<label> busy=<label>"));
  process.exit(2);
}
const datasets = pairs.map(([, id, label]) => {
  const folder = resolve("target/interaction-validation", label);
  const read = name => JSON.parse(readFileSync(join(folder, name), "utf8"));
  assert(read("finished.json").nativeSettingsRestored, `${label}: the cohort did not finish cleanup`);
  const environment = read("environment.json");
  const trials = readdirSync(folder).filter(f => /^(p0-)?r[12]-(argus|native)-[a-z]+\.json$/.test(f));
  return siteDataset(id, read("export.json"), environment.preRunCpuBusyPercent, trials.map(f => read(f).cpuBusyPercent));
});
const output = resolve("website/src/data/windows-interaction.json");
writeFileSync(output, JSON.stringify(siteInteraction(datasets), null, 2) + "\n");
for (const dataset of datasets) {
  const load = dataset.machine.cpuBusyPercent;
  console.log(`${dataset.id}: ${dataset.machine.cpu}, ${dataset.machine.displayScalePercent}%, CPU ${load.beforeRuns}% before, ${load.duringTrials.median}% median during trials`);
  for (const row of medians(dataset)) console.log(`  ${row.key.padEnd(17)} argus ${String(row.argus).padStart(5)}  native ${String(row.native).padStart(5)}  n=${row.samples.join("/")}`);
}
console.log(t(`已写入 ${output}`, `Wrote ${output}`));
