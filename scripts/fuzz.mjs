// Runs the fuzz targets (tests named `fuzz_…`) for a given time each: ordinary
// `cargo test` gives them only a few hundred cases. Each target is a process
// of its own, several at a time. What fails is printed with its smallest input,
// which is saved too. The nightly workflow runs it.
//
//   node scripts/fuzz.mjs [TARGET…] [--seconds 60] [--seed N] [--jobs N] [--output target/fuzz] [--list]
//
// TARGET is a part of a target's name; without one, all run. The seed is the
// time unless given: the same seed gives the same cases.
import { spawn, spawnSync } from "node:child_process";
import { createWriteStream, mkdirSync, readFileSync } from "node:fs";
import { availableParallelism } from "node:os";
import { join, resolve } from "node:path";
import assert from "node:assert/strict";
import { t } from "./lib/console-language.mjs";
import { fuzzTargets, parseArguments } from "./lib/fuzz.mjs";
import { builtPrograms } from "./lib/test-programs.mjs";

const root = resolve(import.meta.dirname, "..");
process.chdir(root);
const options = parseArguments(process.argv.slice(2), { processors: availableParallelism(), now: Math.floor(Date.now() / 1000) });
const output = resolve(options.output);

// The same selection as `cargo test --workspace`, whose programs it reuses.
const built = spawnSync("cargo", ["test", "--workspace", "--locked", "--no-run", "--message-format=json-render-diagnostics"], {
  encoding: "utf8",
  stdio: ["ignore", "pipe", "inherit"],
  windowsHide: true,
  maxBuffer: 256 * 1024 * 1024,
});
assert.equal(built.status, 0, t("测试程序构建失败", "the test programs did not build"));
const targets = builtPrograms(built.stdout).flatMap(({ executable, folder }) => {
  const listed = spawnSync(executable, ["--list", "--format", "terse"], { cwd: folder, encoding: "utf8", windowsHide: true });
  return fuzzTargets(listed.stdout ?? "").map((name) => ({ name, program: executable, folder }));
});
const chosen = targets.filter(({ name }) => !options.targets.length || options.targets.some((part) => name.includes(part)));
assert(chosen.length, t("没有符合名称的目标，--list 列出全部", "no target has that name; --list shows them all"));
if (options.list) {
  for (const { name } of chosen) console.log(name);
  process.exit(0);
}

mkdirSync(output, { recursive: true });
console.log(t(`${chosen.length} 个目标，每个 ${options.seconds} 秒，同时 ${options.jobs} 个，种子 ${options.seed}`, `${chosen.length} targets, ${options.seconds} s each, ${options.jobs} at a time, seed ${options.seed}`));
const failed = [];

/** Runs one target to its end; its output goes to a file of its own. */
function run({ name, program, folder }) {
  return new Promise((done) => {
    const file = join(output, `${name.replaceAll("::", ".")}.log`);
    const log = createWriteStream(file);
    const child = spawn(program, [name, "--exact", "--nocapture"], {
      cwd: folder,
      windowsHide: true,
      stdio: ["ignore", "pipe", "pipe"],
      env: { ...process.env, ARGUS_FUZZ_SECONDS: String(options.seconds), ARGUS_FUZZ_SEED: String(options.seed), ARGUS_FUZZ_OUT: output },
    });
    child.stdout.pipe(log, { end: false });
    child.stderr.pipe(log, { end: false });
    // A target ends itself when one of its cases does not return.
    const late = setTimeout(() => child.kill(), (options.seconds * 2 + 300) * 1000);
    child.on("error", (error) => log.write(`${error.message}\n`));
    child.on("close", (code) => {
      clearTimeout(late);
      log.end(() => {
        const text = readFileSync(file, "utf8");
        const summary = /^.*\bfuzz (.* runs in .*)$/m.exec(text)?.[1] ?? "";
        console.log(`${code === 0 ? t("通过", "passed") : t("失败", "FAILED")} ${name}  ${summary}`);
        if (code !== 0) {
          console.log(text.slice(-8000));
          failed.push({ name, file });
        }
        done();
      });
    });
  });
}

const waiting = [...chosen];
await Promise.all(
  Array.from({ length: options.jobs }, async () => {
    while (waiting.length) await run(waiting.shift());
  }),
);
if (failed.length) {
  console.error(t(`${failed.length} 个目标失败：`, `${failed.length} targets failed:`));
  for (const { name, file } of failed) console.error(`  ${name}  ${file}`);
  console.error(t("重现方法见 docs/development/README.md#模糊测试", "how to reproduce one: docs/development/README.md"));
  process.exitCode = 1;
}
