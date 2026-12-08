// Capture the user guide's screenshots (docs/images/guide/) in both themes and
// both documentation languages (zh-CN and en-US) from the quick build and one
// frozen sample desktop, the README's. The window is 1280 x 800 at the
// display's scale; the steps are in scripts/lib/guide-shots.mjs.
//
//   node scripts/guide-shots.mjs [--language zh-CN|en-US] [--no-build]
import { spawnSync } from "node:child_process";
import { copyFileSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { resolve } from "node:path";
import { guideFixture, guideStepsFor } from "./lib/guide-shots.mjs";
import { previewFixture } from "./lib/readme-fixture.mjs";

process.chdir(resolve(import.meta.dirname, ".."));
const argv = process.argv.slice(2);
const noBuild = argv.includes("--no-build");
const langIndex = argv.indexOf("--language");
const requestedLanguage = langIndex !== -1 ? argv[langIndex + 1] : null;
const languages = requestedLanguage
  ? [{ code: requestedLanguage, suffix: requestedLanguage === "en-US" ? "-en" : "" }]
  : [
      { code: "zh-CN", suffix: "" },
      { code: "en-US", suffix: "-en" },
    ];

function run(program, args) {
  const result = spawnSync(program, args, { stdio: "inherit", windowsHide: true });
  if (result.error) throw result.error;
  if (result.status !== 0) process.exit(result.status ?? 1);
}
if (!noBuild) {
  run(process.execPath, ["scripts/build.mjs", "--quick"]);
  run("cargo", ["build", "--locked", "--release", "-p", "argus-window-probe", "--features", "capture"]);
}
const batch = `guide-${Date.now()}`;
const inputs = resolve("target/native-validation", batch);
mkdirSync(inputs, { recursive: true });
const captures = [];
for (const { code, suffix } of languages) {
  const fixture = resolve(inputs, `fixture-${code}.json`);
  const steps = resolve(inputs, `steps-${code}.json`);
  writeFileSync(fixture, JSON.stringify(guideFixture(previewFixture(code))));
  writeFileSync(steps, JSON.stringify(guideStepsFor(code), null, 2));
  for (const theme of ["light", "dark"]) {
    const label = `${batch}-${code.toLowerCase()}-${theme}`;
    run(process.execPath, [
      "scripts/ui-shots.mjs", label, steps,
      "--executable", "target/quick/argus.exe",
      "--fixture", fixture,
      "--theme", theme,
      "--language", code,
    ]);
    const output = resolve("target/native-validation", label);
    for (const name of JSON.parse(readFileSync(resolve(output, "results.json"), "utf8")).captures)
      captures.push([resolve(output, name), `docs/images/guide/${name.replace(/\.png$/, "")}${suffix}-${theme}.png`]);
  }
}
mkdirSync("docs/images/guide", { recursive: true });
for (const [capture, destination] of captures) copyFileSync(capture, destination);
