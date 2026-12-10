import assert from "node:assert/strict";
import test from "node:test";
import { windowWait, windowWaitKey } from "../../website/src/components/home/windowWait.ts";
import { languages, localized } from "../../website/src/lib/languages.ts";

// Runs the mark made before the first frame on a page at `path`, with or
// without Next.js started by the time the page has loaded.
function load(home, path, next) {
  const dataset = {};
  const loads = [];
  const timers = [];
  new Function("location", "document", "addEventListener", "setTimeout", "window", windowWait(home))(
    { pathname: path },
    { documentElement: { dataset } },
    (type, listener) => type === "load" && loads.push(listener),
    (callback, ms) => timers.push({ callback, ms }),
    { next },
  );
  const waiting = windowWaitKey in dataset;
  for (const listener of loads) listener();
  return { waiting, afterLoad: windowWaitKey in dataset, timers, dataset };
}

test("the demo window waits on the home page only", () => {
  for (const { id } of languages) {
    const home = localized(id, "/");
    assert.equal(load(home, home, {}).waiting, true, home);
    for (const elsewhere of ["/docs/", "/download/", localized(id, "/download/")])
      assert.equal(load(home, elsewhere, {}).waiting, false, `${home} at ${elsewhere}`);
  }
});

test("the demo window opens at load when the page's scripts never started", () => {
  const page = load("/", "/", undefined);
  assert.equal(page.afterLoad, false);
  assert.equal(page.timers.length, 0);
});

test("with the scripts started the window waits for hydration, at most twenty seconds past load", () => {
  const page = load("/", "/", { version: "test", appDir: true });
  assert.equal(page.afterLoad, true);
  assert.deepEqual(page.timers.map((timer) => timer.ms), [20000]);
  page.timers[0].callback();
  assert.equal(windowWaitKey in page.dataset, false);
});
