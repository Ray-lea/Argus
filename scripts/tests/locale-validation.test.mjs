import assert from "node:assert/strict";
import test from "node:test";
import { markupError, maySpellCount, maySpellOne, sharedKeys, textErrors } from "../lib/locale-validation.mjs";

test("rich text requires properly nested and closed tags", () => {
  assert.equal(markupError("<link>a <u>{count}</u></link>"), null);
  for (const text of ["<link>a", "</link>", "<link><u>a</link></u>", "<u>a</link>"]) assert.ok(markupError(text));
  assert.equal(markupError("value < 1, path > 2"), null);
});
test("catalogs reject blank text and hidden direction or control characters", () => {
  assert.deepEqual(textErrors("source", " "), ["empty translation"]);
  for (const control of ["\0", "\u200b", "\u202e", "\u2066", "\ufeff"]) assert.ok(textErrors("source", `text${control}`).includes("invisible control character"));
  assert.ok(textErrors("first\n\nlast", "first\nQ\nlast").includes("translation marker on its own line"));
  assert.deepEqual(textErrors("source", "Français\n日本語\tРусский\u00a0"), []);
  assert.deepEqual(textErrors("", ""), []);
});
test("native and desktop catalogs cannot define the same key", () => {
  // The desktop's startup.json once had a top-level "unavailable" beside native.json's startup.unavailable.
  assert.deepEqual(sharedKeys(["startup.unavailable", "tray.quit"], ["startup.unavailable", "startup.stateUnavailable"]), ["startup.unavailable"]);
  assert.deepEqual(sharedKeys(["host.items.other"], ["host.items"]), ["host.items.other"]);
  assert.deepEqual(sharedKeys(["startup.changed", "startup.blocked.unavailable"], ["startup.changed.title", "startup.unavailable"]), []);
});
test("singular words cannot stand in for every French, Portuguese or Russian one count", () => {
  for (const locale of ["fr-FR", "pt-BR", "ru-RU", "ja-JP", "zh-CN"]) assert.equal(maySpellOne(locale), false);
  for (const locale of ["en-US", "de-DE", "es-ES", "it-IT", "tr-TR", "ar-SA"]) assert.equal(maySpellOne(locale), true);
});
test("Arabic may spell out the counts one, zero and two but no other form", () => {
  for (const form of ["zero", "one", "two"]) assert.equal(maySpellCount("ar-SA", form), true);
  for (const form of ["few", "many", "other"]) assert.equal(maySpellCount("ar-SA", form), false);
  assert.equal(maySpellCount("en-US", "one"), true);
  assert.equal(maySpellCount("en-US", "other"), false);
  assert.equal(maySpellCount("ru-RU", "one"), false);
});

test("recovery switches must match whole options, even next to localized punctuation", () => {
  const source = "Run --task-manager";
  for (const changed of ["--task-manager-extra", "--task-manager2", "---task-manager", "--task-manager_backup"]) {
    assert.deepEqual(textErrors(source, changed), ["technical identifier changed or missing: --task-manager"]);
  }
  assert.deepEqual(textErrors(source, "使用「--task-manager」。"), []);
  assert.deepEqual(textErrors(source, "--task-manager-extra, --task-manager."), []);
});

test("recovery instructions preserve registry values, JSON literals, paths and switches", () => {
  const source = "Debugger: argus-taskmgr-launcher.exe --task-manager; before.debugger in taskmgr-recovery.json is null";
  assert.deepEqual(textErrors(source, `説明：${source}`), []);
  for (const token of ["Debugger", "--task-manager", "before.debugger", "taskmgr-recovery.json", "null"]) {
    assert.ok(textErrors(source, source.replace(token, "translated")).some(error => error.includes(token)));
  }
  const path = "Program Files\\Argus Privileged\\setup";
  assert.ok(textErrors(path, "Programme\\Argus Privileged\\setup").some(error => error.includes(path)));
});
