// What scripts/fuzz.mjs reads: its arguments, and the fuzz targets a test
// program lists.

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

/** The fuzz targets (`fuzz_…`) a test program lists with `--list --format terse`. */
export function fuzzTargets(listed) {
  return [...listed.matchAll(/^((?:\w+::)*fuzz_\w+): test\r?$/gm)].map((match) => match[1]);
}
