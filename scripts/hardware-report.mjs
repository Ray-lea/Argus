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
import { basename, join, resolve } from "node:path";
import { parseArgs } from "node:util";
import { t } from "./lib/console-language.mjs";
import { collectReports, fixtures, groupLines, reportIndex, reportLines } from "./lib/hardware-report.mjs";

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
  options = parseArgs({ allowPositionals: true, options: {
    fixtures: { type: "string" }, report: { type: "string" }, group: { type: "string" },
    list: { type: "boolean" }, index: { type: "boolean" }, code: { type: "string" },
  } });
} catch (error) {
  options = { positionals: [], values: {}, error };
}
const sources = options.positionals;
const opt = options.values;
if (options.error || !sources.length || (opt.index && (opt.fixtures || opt.list))) fail(`${options.error ? `${options.error.message}\n` : ""}usage: node scripts/hardware-report.mjs <${t("Issue 编号|文件", "issue number|file")}>... [--list | --index] [--code CODE] [--report N|all] [--group N] [--fixtures DIR]`, 2);
const id = (v) => /^[1-9]\d*$/.test(v) && Number.isSafeInteger(Number(v));
if ((opt.report !== undefined && opt.report !== "all" && !id(opt.report)) || (opt.group !== undefined && !id(opt.group)))
  fail(t("报告和组编号从 1 开始", "Report and group numbers start at 1"), 2);
let reports;
const warn = (origin, error) => {
  console.error(`${origin}: ${error.message}`);
  process.exitCode = 1;
};
try {
  const texts = sources.flatMap((source) => /^#?\d+$/.test(source)
    ? issueTexts(source.replace("#", "")).map((x) => ({ ...x, origin: "#" + source.replace("#", "") + " " + x.origin }))
    : [{ origin: basename(source), text: readFileSync(source, "utf8") }]);
  reports = collectReports(texts, (origin, block, error) => warn(`${origin} · ${t("数据块", "block")} ${block}`, error));
} catch (error) {
  fail(error.message);
}
if (!reports.length) fail(t("没有找到硬件适配报告。", "No hardware support report found."));

const selected = reports.filter(({ number, report }) =>
  (!opt.report || opt.report === "all" || number === Number(opt.report)) &&
  (!opt.code || report.items.some((i) => i.code.toLowerCase() === opt.code.toLowerCase())));
if (!selected.length) fail(t("没有匹配的报告", "No matching report"), 2);
const group = opt.group ? Number(opt.group) : undefined;
if (group && (opt.index || selected.some((r) => !r.report.samples[group - 1])))
  fail(t("组编号无效，请先用 --list 查看，再指定 --report 和 --group", "Invalid group. Use --list, then select --report and --group."), 2);
if (opt.index) {
  console.log(JSON.stringify(reportIndex(selected), null, 2));
} else {
  const local = { layouts: readJson(join(layoutsDir, "amd-smu.json")), candidates: readJson(join(layoutsDir, "amd-smu-candidates.json")) };
  selected.forEach(({ report, origins, number }, index) => {
    const origin = origins.map((r) => r.origin + ":" + r.block).join(", ");
    const label = `${origin} · ${t("报告", "Report")} ${number} / ${reports.length}`;
    console.log(`${index ? "\n" : ""}=== ${label} ===`);
    try {
      const samples = group ? [report.samples[group - 1]] : report.samples;
      if (opt.list) {
        console.log(report.cpu.name, report.items.map((i) => i.code).join(" / "));
        console.log(groupLines(samples).join("\n"));
      } else {
        console.log(reportLines({ ...report, samples }, local).join("\n"));
      }
    } catch (error) {
      warn(label, error);
    }
  });

  if (opt.fixtures) {
    // The latest report counts: an earlier one was asked to be sent again.
    if (process.exitCode) fail(t("请先核对异常报告，未写入文件。", "Resolve report errors before exporting fixtures."));
    let files;
    try {
      const all = opt.report === "all";
      const chosen = all ? selected : [selected.reduce((a, b) => a.lastSeen > b.lastSeen ? a : b)];
      if (!all && selected.length > 1)
        console.error(t(`默认仅导出报告 ${chosen[0].number}。可用 --report N 或 --report all。`, `Exporting only report ${chosen[0].number}. Use --report N or --report all.`));
      files = chosen.flatMap(({ report, number }) => fixtures(report, local, { group, prefix: all ? `r${number}-` : "" }));
    } catch (error) {
      fail(error.message);
    }
    if (!files.length) fail(t("所选报告没有采样数据，未写入文件。", "No sampled table in the selection: nothing written."));
    for (const { name } of files) {
      if (existsSync(join(opt.fixtures, name))) fail(t(`${name} 已存在，未写入文件。`, `${name} exists: nothing written.`));
    }
    mkdirSync(opt.fixtures, { recursive: true });
    console.log(`\n${t("已写入（manifest.json 中的校验值）", "Written (checksums for manifest.json)")}:`);
    for (const { name, data } of files) {
      try {
        writeFileSync(join(opt.fixtures, name), data, { flag: "wx" });
      } catch (error) {
        fail(error.code === "EEXIST" ? t(`${name} 已存在，未覆盖。`, `${name} exists and was left alone.`) : error.message);
      }
      console.log(`  "${name}": "${createHash("sha256").update(data).digest("hex")}"`);
    }
  }
}
