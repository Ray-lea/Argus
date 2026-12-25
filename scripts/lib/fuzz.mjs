// What scripts/fuzz.mjs reads: its arguments, the test programs `cargo test`
// built and the fuzz targets in them.
import { dirname } from "node:path";

/** The arguments of scripts/fuzz.mjs; throws on one it does not know. */
export function parseArguments(argv, { processors, now }) {
  const options = { targets: [], seconds: 60, seed: now, jobs: Math.max(1, Math.min(8, Math.floor(processors / 2))), output: "target/fuzz", list: false };
  for (let i = 0; i < argv.length; i++) {
    const arg = argv[i];
    if (arg === "--list") options.list = true;
    else if (arg === "--output") options.output = argv[++i] ?? "";
    else if (["--seconds", "--seed", "--jobs"].includes(arg)) {
      const value = Number(argv[++i]);
      if (!Number.isSafeInteger(value) || value < (arg === "--seed" ? 0 : 1)) throw new Error(`${arg} takes a whole number`);
      options[arg.slice(2)] = value;
    } else if (arg.startsWith("-")) throw new Error(`unknown option ${arg}`);
    else options.targets.push(arg);
  }
  if (!options.output) throw new Error("--output takes a folder");
  return options;
}

/** The test programs in the output of `cargo test --no-run --message-format=json`, each with the folder `cargo test` runs it in. */
export function testPrograms(output) {
  const programs = new Map();
  for (const line of output.split(/\r?\n/)) {
    if (!line.startsWith("{")) continue;
    const message = JSON.parse(line);
    if (message.reason === "compiler-artifact" && message.profile.test && message.executable) programs.set(message.executable, dirname(message.manifest_path));
  }
  return [...programs].map(([program, folder]) => ({ program, folder }));
}

/** The fuzz targets (`fuzz_…`) a test program lists with `--list --format terse`. */
export function fuzzTargets(listed) {
  return [...listed.matchAll(/^((?:\w+::)*fuzz_\w+): test\r?$/gm)].map((match) => match[1]);
}
