// node scripts/ci-scope.mjs <base> <head>
//
// Tells check.yml whether the files changed between two commits call for its
// Rust jobs: writes `rust=true` or `rust=false` to GITHUB_OUTPUT.
import { execFileSync } from "node:child_process";
import { appendFileSync } from "node:fs";
import { needsRust, readByRust } from "./lib/ci-scope.mjs";
import { t } from "./lib/console-language.mjs";

const [base, head] = process.argv.slice(2);
if (!base || !head) {
  console.error("usage: node scripts/ci-scope.mjs <base> <head>");
  process.exit(2);
}
// Without renames: a file moved out of a crate changes the crate as well.
const files = execFileSync("git", ["diff", "--name-only", "--no-renames", "-z", base, head], { encoding: "utf8", maxBuffer: 1 << 26 }).split("\0").filter(Boolean);
const rust = needsRust(files);
const cause = files.find(readByRust);
const because = cause ? ` (${cause})` : "";
console.log(rust ? t(`改动了 ${files.length} 个文件，运行 Rust 任务${because}`, `${files.length} changed files: the Rust jobs run${because}`) : t(`改动了 ${files.length} 个文件，跳过 Rust 任务`, `${files.length} changed files: the Rust jobs are skipped`));
if (process.env.GITHUB_OUTPUT) appendFileSync(process.env.GITHUB_OUTPUT, `rust=${rust}\n`);
