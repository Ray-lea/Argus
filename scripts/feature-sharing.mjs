// Holds `cargo build -p argus` and `cargo test -p argus` to the dependency
// features of a workspace build, so that both use the same compiled
// dependencies. Reads the dependency graph only; nothing is compiled.
// Needs the crate sources locally (any build or `cargo fetch` downloads them).
//
//   node scripts/feature-sharing.mjs
//
// How the features are compared is in scripts/lib/feature-sharing.mjs.
import { resolve } from "node:path";
import { t } from "./lib/console-language.mjs";
import { repositoryDifferences } from "./lib/feature-sharing.mjs";

try {
  for (const { name, found } of await repositoryDifferences(resolve(import.meta.dirname, ".."))) {
    if (!found.length) {
      console.log(t(`${name}：依赖特性与整个工作区一致`, `${name}: dependency features match the workspace`));
      continue;
    }
    process.exitCode = 1;
    console.error(t(`${name}：${found.length} 个依赖的特性与整个工作区不同，会重复编译`, `${name}: ${found.length} dependencies resolve to other features than in the workspace and are compiled twice`));
    for (const { name: dependency, missing, extra } of found) {
      if (missing.length) console.error(t(`  ${dependency} 缺少 ${missing.join("、")}`, `  ${dependency} lacks ${missing.join(", ")}`));
      if (extra.length) console.error(t(`  ${dependency} 多出 ${extra.join("、")}`, `  ${dependency} adds ${extra.join(", ")}`));
    }
  }
  if (process.exitCode) console.error(t("处理办法见 docs/development/build.md#依赖特性对齐", "see docs/development/build.md"));
} catch (error) {
  console.error(error.stderr || error.message);
  process.exitCode = 1;
}
