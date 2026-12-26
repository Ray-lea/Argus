// node scripts/build-cache.mjs [--profile debug|check|quick|release] [--apply]
import { spawnSync } from "node:child_process";
import { constants, setPriority } from "node:os";
import { automaticAllowed, options, root, withWorker } from "./lib/build-cache.mjs";
import { t } from "./lib/console-language.mjs";

const size = (bytes) => `${(bytes / 1024 ** 3).toFixed(2)} GiB`;
try {
  const automatic = process.argv.length === 3 && process.argv[2] === "--auto";
  if (automatic) {
    if (!automaticAllowed(process.env)) process.exit(0);
    setPriority(0, constants.priority.PRIORITY_LOW);
  }
  const { apply, profiles } = options(automatic ? ["--apply"] : process.argv.slice(2));
  if (!apply) console.log(t("仅预览。使用 --apply 执行清理。", "Preview only. Pass --apply to reclaim space."));
  withWorker(false, (worker) => {
    for (const { name, bytes } of profiles) {
      const result = spawnSync(worker, [name, String(bytes), apply ? "apply" : "preview"], { cwd: root, encoding: "utf8", windowsHide: true });
      if (result.error || result.status !== 0) throw result.error ?? new Error(result.stderr);
      const text = result.stdout.trim();
      if (text === "busy" || text === "unavailable") {
        console.log(name, text === "busy" ? t("构建目录正忙，已跳过。", "Build directory busy, skipped.") : t("无可识别的缓存目录。", "No recognized cache directory."));
        continue;
      }
      const [total, units, deps, compiler, incremental, removed, freed, replaced, replacedBytes] = text.split(" ").map(Number);
      console.log(name, t(
        `缓存 ${size(total)}，预算 ${size(bytes)}，候选 ${units} 项（旧依赖 ${size(deps)}，旧工具链 ${size(compiler)}，增量缓存 ${size(incremental)}）。`,
        `Cache ${size(total)}, budget ${size(bytes)}, ${units} candidates (old dependencies ${size(deps)}, old compilers ${size(compiler)}, incremental ${size(incremental)}).`,
      ));
      if (replaced) console.log(t(
        `  另有 ${replaced} 项 Argus 自身的历史产物，${size(replacedBytes)}。仅统计，--apply 不会移除。`,
        `  Also ${replaced} superseded builds of Argus's own crates, ${size(replacedBytes)}. Reported only, --apply keeps them.`,
      ));
      if (apply) console.log(t(`已移除 ${removed} 项，${size(freed)}。`, `Removed ${removed} entries, ${size(freed)}.`));
    }
  });
} catch (error) {
  console.error(error.message);
  process.exitCode = 1;
}
