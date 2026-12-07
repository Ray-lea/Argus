// Capture the user guide's screenshots (docs/images/guide/) in both themes from
// the quick build and one frozen sample desktop, the README's. The window is
// 1280 x 800 at the display's scale; the steps are in scripts/lib/guide-shots.mjs.
import { spawnSync } from "node:child_process";
import { copyFileSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { resolve } from "node:path";
import { guideFixture, guideSteps } from "./lib/guide-shots.mjs";
import { previewFixture } from "./lib/readme-fixture.mjs";

process.chdir(resolve(import.meta.dirname, ".."));
function run(program, args) {
  const result = spawnSync(program, args, { stdio: "inherit", windowsHide: true });
  if (result.error) throw result.error;
  if (result.status !== 0) process.exit(result.status ?? 1);
}
run(process.execPath, ["scripts/build.mjs", "--quick"]);
run("cargo", ["build", "--locked", "--release", "-p", "argus-window-probe", "--features", "capture"]);
const batch = `guide-${Date.now()}`;
const inputs = resolve("target/native-validation", batch);
mkdirSync(inputs, { recursive: true });
const fixture = resolve(inputs, "fixture.json");
const steps = resolve(inputs, "steps.json");
writeFileSync(fixture, JSON.stringify(guideFixture(previewFixture("zh-CN"))));
writeFileSync(steps, JSON.stringify(guideSteps, null, 2));
const captures = [];
for (const theme of ["light", "dark"]) {
  const label = `${batch}-${theme}`;
  run(process.execPath, [
    "scripts/ui-shots.mjs", label, steps,
    "--executable", "target/quick/argus.exe",
    "--fixture", fixture,
    "--theme", theme,
    "--language", "zh-CN",
  ]);
  const output = resolve("target/native-validation", label);
  for (const name of JSON.parse(readFileSync(resolve(output, "results.json"), "utf8")).captures)
    captures.push([resolve(output, name), `docs/images/guide/${name.replace(/\.png$/, "")}-${theme}.png`]);
}
mkdirSync("docs/images/guide", { recursive: true });
for (const [capture, destination] of captures) copyFileSync(capture, destination);
