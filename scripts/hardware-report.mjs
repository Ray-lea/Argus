// Checks the hardware support reports of an issue: decodes the SMU table with the
// local layout, compares it with what the other sensors read at the same moment
// and lists the SMART attributes of the disks. How to go on from there:
// docs/development/hardware-support.md#核对报告.
//
//   node scripts/hardware-report.mjs 123                    the issue and its comments, through gh
//   node scripts/hardware-report.mjs report.md              a saved report
//   node scripts/hardware-report.mjs 123 --fixtures <dir>   also write the last frames as test data
//
// Reads only, except for --fixtures, which overwrites nothing.
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { parseArgs } from "node:util";
import { t } from "./lib/console-language.mjs";
import { fixtures, reportLines, reportsIn } from "./lib/hardware-report.mjs";

const root = resolve(import.meta.dirname, "..");
const layoutsDir = join(root, "crates/argus-service/vendor/cpu-layouts");
const readJson = (path) => JSON.parse(readFileSync(path, "utf8"));

function fail(message, code = 1) {
  console.error(message);
  process.exit(code);
}

/** The issue's text and its comments, one text each: a report never spans two. */
function issueTexts(number) {
  const gh = (path, ...rest) => execFileSync("gh", ["api", path, ...rest], { cwd: root, encoding: "utf8", maxBuffer: 64 << 20, stdio: ["ignore", "pipe", "inherit"] });
  const path = `repos/{owner}/{repo}/issues/${number}`;
  const comments = JSON.parse(gh(`${path}/comments?per_page=100`, "--paginate", "--slurp")).flat();
  return [JSON.parse(gh(path)), ...comments].map((each, index) => ({
    origin: index ? t(`评论 ${each.id}`, `comment ${each.id}`) : t("正文", "issue body"),
    text: each.body ?? "",
  }));
}

let options;
try {
  options = parseArgs({ allowPositionals: true, options: { fixtures: { type: "string" } } });
} catch (error) {
  options = { positionals: [], values: {}, error };
}
const [source, ...more] = options.positionals;
if (options.error || !source || more.length) fail(`${options.error ? `${options.error.message}\n` : ""}usage: node scripts/hardware-report.mjs <${t("Issue 编号|文件", "issue number|file")}> [--fixtures <${t("目录", "directory")}>]`, 2);

const reports = [];
const warn = (origin, error) => {
  console.error(`${origin}: ${error.message}`);
  process.exitCode = 1;
};
try {
  const texts = /^#?\d+$/.test(source) ? issueTexts(source.replace("#", "")) : [{ origin: t("文件", "file"), text: readFileSync(source, "utf8") }];
  for (const { origin, text } of texts) {
    const valid = reportsIn(text, (block, error) => warn(`${origin} · ${t("数据块", "block")} ${block}`, error));
    reports.push(...valid.map((report) => ({ origin, report })));
  }
} catch (error) {
  fail(error.message);
}
if (!reports.length) fail(t("没有找到硬件适配报告。", "No hardware support report found."));

const local = { layouts: readJson(join(layoutsDir, "amd-smu.json")), candidates: readJson(join(layoutsDir, "amd-smu-candidates.json")) };
reports.forEach(({ report, origin }, index) => {
  const label = `${origin} · ${t("报告", "Report")} ${index + 1} / ${reports.length}`;
  if (reports.length > 1) console.log(`${index ? "\n" : ""}=== ${label} ===`);
  try {
    console.log(reportLines(report, local).join("\n"));
  } catch (error) {
    warn(label, error);
  }
});

if (options.values.fixtures) {
  // The latest report counts: an earlier one was asked to be sent again.
  if (process.exitCode) fail(t("请先核对异常报告，未写入文件。", "Resolve report errors before exporting fixtures."));
  let files;
  try {
    files = fixtures(reports.at(-1).report, local);
  } catch (error) {
    fail(error.message);
  }
  if (!files.length) fail(t("最后一份报告没有采样数据，未写入文件。", "The last report has no sampled table: nothing written."));
  for (const { name } of files) {
    if (existsSync(join(options.values.fixtures, name))) fail(t(`${name} 已存在，未写入文件。`, `${name} exists: nothing written.`));
  }
  mkdirSync(options.values.fixtures, { recursive: true });
  console.log(`\n${t("已写入（manifest.json 中的校验值）", "Written (checksums for manifest.json)")}:`);
  for (const { name, data } of files) {
    try {
      writeFileSync(join(options.values.fixtures, name), data, { flag: "wx" });
    } catch (error) {
      fail(error.code === "EEXIST" ? t(`${name} 已存在，未覆盖。`, `${name} exists and was left alone.`) : error.message);
    }
    console.log(`  "${name}": "${createHash("sha256").update(data).digest("hex")}"`);
  }
}
