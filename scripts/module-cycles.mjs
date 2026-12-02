// Dependency cycles between the top-level modules of each crate, against the
// baseline in scripts/module-cycles.json. A cycle may shrink or go; none may
// grow or appear (scripts/tests/module-cycles.test.mjs holds the repository
// to the baseline, so `pnpm test` and CI fail on a new one).
//
//   node scripts/module-cycles.mjs            list the cycles and what holds each together
//   node scripts/module-cycles.mjs --update   rewrite the baseline after removing a cycle
//
// How the cycles are read from the sources is in scripts/lib/module-cycles.mjs.
import { readFileSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { t } from "./lib/console-language.mjs";
import { difference, repositoryCycles, witnesses } from "./lib/module-cycles.mjs";

const root = resolve(import.meta.dirname, "..");
const baselinePath = join(root, "scripts/module-cycles.json");
const update = process.argv.includes("--update");

const { found, graphs } = repositoryCycles(root);
if (update) {
  writeFileSync(baselinePath, `${JSON.stringify(found, null, 2)}\n`);
  console.log(t(`已写入基线 ${baselinePath}`, `baseline written to ${baselinePath}`));
  process.exit(0);
}

const baseline = JSON.parse(readFileSync(baselinePath, "utf8"));
let grown = false;
let stale = false;
for (const [crate, groups] of Object.entries(found)) {
  const modules = graphs[crate].modules.length;
  console.log(t(`${crate}：${modules} 个模块，${groups.length} 个环`, `${crate}: ${modules} modules, ${groups.length} cycle(s)`));
  for (const group of groups) {
    console.log(`  [${group.length}] ${group.join(", ")}`);
    for (const line of witnesses(graphs[crate], group)) console.log(`      ${line}`);
  }
  const { added, removed } = difference(groups, baseline[crate] ?? []);
  if (added.length) {
    grown = true;
    console.error(t(`  新进入环的模块：${added.join("、")}`, `  modules newly in a cycle: ${added.join(", ")}`));
  }
  if (removed.length) console.log(t(`  已离开环的模块：${removed.join("、")}`, `  modules no longer in a cycle: ${removed.join(", ")}`));
  if (JSON.stringify(groups) !== JSON.stringify(baseline[crate] ?? [])) stale = true;
}
if (grown) {
  console.error(t("有模块新进入依赖环：按上面列出的引用解开，不要更新基线。", "a module joined a dependency cycle: undo the references listed above rather than updating the baseline."));
  process.exit(1);
}
if (stale) {
  console.error(t("环已减少：运行 node scripts/module-cycles.mjs --update 更新基线。", "the cycles shrank: run node scripts/module-cycles.mjs --update to record it."));
  process.exit(1);
}
