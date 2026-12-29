import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdir, readFile, writeFile } from "node:fs/promises";
import { join } from "node:path";
import test from "node:test";
import { releaseFixture } from "./release-fixture.mjs";

test("only features updating the supported hardware list go into device support, in every language", async (t) => {
  const { root, run } = await releaseFixture(t);
  const list = "docs/guide/hardware-support/supported.md";
  const git = (...args) => execFileSync("git", args, { cwd: root, stdio: "pipe", windowsHide: true });
  const write = (file, text) => writeFile(join(root, file), text);
  await mkdir(join(root, "docs/guide/hardware-support"), { recursive: true });
  await mkdir(join(root, "app"));
  await write("Cargo.toml", '[workspace]\nmembers = ["app"]\n[workspace.package]\nversion = "1.2.3"\n');
  await write("app/Cargo.toml", '[package]\nname = "app"\nversion.workspace = true\n');
  await write("Cargo.lock", '[[package]]\nname = "app"\nversion = "1.2.3"\n');
  for (const file of ["resources/app.json", "package.json"])
    await write(file, JSON.stringify({ version: "1.2.3", type: "module" }, null, 2));
  git("init", "--quiet");
  const commit = async (path, message) => {
    await write(path, message);
    git("add", "--", path);
    git("-c", "user.name=Fixture", "-c", "user.email=fixture@example.invalid", "commit", "--no-gpg-sign", "-qm", message);
  };
  await commit(list, "feat: old-device");
  git("tag", "--no-sign", "v1.2.3");
  await commit(list, "feat(service): onboard-sensor");
  await commit(list, "fix(core): corrected-scale");
  await commit(list, "docs: wording");
  await commit("ui", "feat(ui): device-menu");
  const draft = run("bump", "--dry-run");
  const { sections, languages } = JSON.parse(await readFile(join(root, "resources/changelog.json"), "utf8"));
  assert.doesNotMatch(draft, /old-device|wording/);
  for (const { locale } of languages) {
    const notes = draft.split("changelog/" + locale + ".md").at(-1).split("changelog/")[0];
    const groups = notes.split(/^### /m);
    assert.match(groups[0], /1\.3\.0/);
    assert.equal(groups.length, 4);
    for (const [i, kind, subject] of [[1, "feature", "device-menu"], [2, "device", "onboard-sensor"], [3, "fix", "corrected-scale"]]) {
      assert.equal(groups[i].split("\n")[0], sections[kind][locale][0]);
      assert.equal(groups[i].match(/^- /gm)?.length, 1);
      assert.ok(groups[i].includes(subject), locale);
    }
  }
});
