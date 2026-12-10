import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { join, resolve } from "node:path";
import { installerLanguages, installerStrings, nsisText } from "../lib/installer-locales.mjs";

test("installer text escapes literals and expands only known NSIS variables", () => {
  assert.equal(nsisText('"$TEMP"\n{version} {installDir} {code}'), '$\\"$$TEMP$\\"$\\r$\\n${DISPLAYVERSION} $INSTDIR $0');
  assert.throws(() => nsisText("{unknown}"), /Unknown installer placeholder/);
});
test("every installer language includes pages, hooks and file replacement errors", () => {
  const text = installerStrings(resolve(import.meta.dirname, "../.."));
  for (const language of Object.values(installerLanguages)) {
    for (const key of ["ArgusFace", "ArgusInstall", "ArgusRemoveService", "ArgusCopyFailed", "appRunning"]) {
      assert.ok(text.includes(`LangString ${key} \${LANG_${language}} `), `${language}: ${key}`);
    }
  }
  assert.ok(!text.includes("{installDir}"));
});
test("the Chinese prompt to end a running Argus keeps the written register of the interface", () => {
  // AGENTS.md: "单击" or "按一下" rather than "点击" or "點擊", and the prompt states facts without exclaiming.
  for (const locale of ["zh-CN", "zh-TW"]) {
    const path = join(import.meta.dirname, "../../locales", locale, "installer.json");
    const value = JSON.parse(readFileSync(path, "utf8")).appRunningOkKill;
    assert.match(value, /\{product\}/u, locale);
    assert.match(value, /\n/u, locale);
    assert.doesNotMatch(value, /点击|點擊|[！!]/u, locale);
  }
});
